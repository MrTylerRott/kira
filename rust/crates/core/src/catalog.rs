//! Модели, которые можно скачать, и совет, какую взять под этот компьютер.

use crate::estimate::{best_context, plan, Hardware, Place, Plan};
use crate::gguf::{header, Header, Profile};
use crate::ru::caps;
use crate::rx;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read;
use std::sync::LazyLock;
use std::time::Duration;

const HF: &str = "https://huggingface.co";

/// Один вариант модели: чем меньше бит, тем меньше файл и тем грубее ответы.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Build {
    pub quant: String,
    pub file: String,
    /// размер всех частей
    pub size: u64,
    pub parts: Vec<Part>,
    #[serde(default)]
    pub profile: Option<Profile>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Part {
    pub path: String,
    pub size: u64,
    pub sha: String,
    /// под каким именем сохранить, если не под своим
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}
impl Part {
    pub fn local(&self) -> &str {
        if self.name.is_empty() { self.path.rsplit('/').next().unwrap_or(&self.path) } else { &self.name }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Entry {
    pub repo: String,
    /// версия хранилища, чтобы файл не подменили после проверки
    pub rev: String,
    pub title: String,
    pub maker: String,
    pub about: String,
    pub license: String,
    /// voice — команды голосом, chat — разговор и тексты, code — программы и трудные задачи
    pub good: Vec<String>,
    /// наша оценка качества ответов, 0..100: по размеру и поколению модели
    pub rank: u32,
    pub released: String,
    pub builds: Vec<Build>,
    /// файл зрения, общий для всех вариантов
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eyes: Option<Part>,
}

#[derive(Debug, Deserialize)]
struct File {
    made: String,
    models: Vec<Entry>,
}

static ALL: LazyLock<File> = LazyLock::new(|| serde_json::from_str(include_str!("../data/catalog.json")).expect("catalog.json"));

pub fn all() -> &'static [Entry] {
    &ALL.models
}
pub fn made() -> &'static str {
    &ALL.made
}

/// Насколько вариант теряет в качестве против исходного: 1 — почти ничего.
pub fn keeps(quant: &str) -> f64 {
    let q = quant.to_uppercase();
    let bits = caps(rx!(r"(?:IQ|Q|FP)(\d+)"), &q).and_then(|m| m[1].parse::<u32>().ok()).unwrap_or(4);
    match bits {
        0..=1 => 0.6,
        2 => 0.78,
        3 => 0.88,
        4 => 0.95,
        5 => 0.97,
        _ => 0.99,
    }
}

/// Порог скорости ответа, при котором моделью удобно пользоваться, токенов/с.
fn enough(role: &str) -> f64 {
    match role {
        "voice" => 40.0,
        "chat" => 15.0,
        _ => 8.0,
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Pick {
    pub role: &'static str,
    pub repo: String,
    pub title: String,
    pub quant: String,
    pub plan: Plan,
    pub why: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Advice {
    /// 1..5
    pub stars: u32,
    pub text: String,
    pub picks: Vec<Pick>,
}

/// Лучший вариант модели для задачи: сначала качество, но не медленнее порога.
fn best(e: &Entry, role: &str, hw: &Hardware, ctx: u32, cap: f64) -> Option<(f64, Build, Plan)> {
    let mut top: Option<(f64, Build, Plan)> = None;
    // Для команд советуем только первый, проверенный вариант: здесь важнее скорость, чем последние доли качества.
    for b in e.builds.iter().take(if role == "voice" { 1 } else { usize::MAX }) {
        let Some(p) = &b.profile else { continue };
        if p.ctx_max > 0 && p.ctx_max < ctx {
            continue;
        }
        let pl = plan(p, hw, ctx);
        if pl.place == Place::Disk || pl.write_full < enough(role) * 0.6 || pl.write < enough(role) || pl.vram > cap {
            continue;
        }
        let score = e.rank as f64 * keeps(&b.quant);
        if top.as_ref().is_none_or(|t| score > t.0) {
            top = Some((score, b.clone(), pl));
        }
    }
    top
}

pub fn advise(models: &[Entry], hw: &Hardware, ctx: u32) -> Advice {
    let g = 1e9;
    let mut picks = vec![];
    for (role, need_ctx) in [("voice", crate::light::CTX), ("chat", ctx), ("code", ctx.max(32_768))] {
        // Модель для команд работает рядом с большой: больше 45% карты ей не отдаём.
        let cap = if role == "voice" && hw.vram > 0.0 { hw.vram * 0.45 } else { f64::INFINITY };
        let mut found: Option<(f64, &Entry, Build, Plan)> = None;
        for e in models.iter().filter(|e| e.good.iter().any(|g| g == role)) {
            if let Some((s, b, p)) = best(e, role, hw, need_ctx, cap) {
                if found.as_ref().is_none_or(|f| s > f.0) {
                    found = Some((s, e, b, p));
                }
            }
        }
        if let Some((_, e, b, p)) = found {
            let place = match p.place {
                Place::Gpu => "целиком на видеокарте",
                Place::Mixed => "часть на видеокарте, часть в ОЗУ",
                _ => "на процессоре",
            };
            picks.push(Pick { role, repo: e.repo.clone(), title: e.title.clone(), quant: b.quant.clone(), why: format!("{place}, примерно {:.0} токенов/с", p.write), plan: p });
        }
    }
    let gb = |n: f64| format!("{:.0}", n / g);
    let vram = hw.vram / 1024f64.powi(3);
    let (stars, size) = match vram {
        v if v >= 23.0 => (5, "модели до 30 млрд параметров целиком"),
        v if v >= 15.0 => (4, "модели до 20 млрд параметров целиком и большие с экспертами частично"),
        v if v >= 9.5 => (3, "модели до 9–12 млрд параметров целиком, а модели с экспертами (Qwen4-35B) вместе с ОЗУ"),
        v if v >= 5.5 => (2, "модели до 4–8 млрд параметров целиком"),
        v if v > 1.0 => (1, "только самые маленькие модели"),
        _ => (1, "видеокарта не найдена, модели будут работать на процессоре"),
    };
    let mut text = if hw.vram > 0.0 { format!("{}: {:.0} ГБ видеопамяти. Подходят {size}.", hw.gpu, vram.round()) } else { format!("Подходят маленькие модели: {size}.") };
    if hw.ram > 0.0 {
        text += &format!(" ОЗУ {} ГБ, скорость {} ГБ/с.", (hw.ram / 1024f64.powi(3)).round(), gb(hw.ram_speed));
    }
    Advice { stars, text, picks }
}

/// Контекст, который предложить для модели сразу.
pub fn start_context(p: &Profile, hw: &Hardware, usual: u32) -> u32 {
    let top = if p.ctx_max > 0 { p.ctx_max } else { usual };
    let whole = best_context(p, hw).unwrap_or(usual);
    usual.min(top).min(if whole >= 8192 { whole } else { usual })
}

// -- Hugging Face --------------------------------------------------------------------------

pub struct Hub {
    http: reqwest::blocking::Client,
    base: String,
}

impl Default for Hub {
    fn default() -> Self {
        let b = reqwest::blocking::Client::builder().timeout(Duration::from_secs(60)).user_agent("Kira/1.0");
        // Каталог — служебное обращение: в локальном режиме дверь его не пустит.
        let b = match crate::guard::way("models") { Some(w) => b.proxy(reqwest::Proxy::all(w).expect("дверь")), None => b };
        Hub { http: b.build().expect("HTTP"), base: HF.into() }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Found {
    pub repo: String,
    pub downloads: u64,
    pub arch: String,
    pub params: u64,
    pub ctx_max: u64,
}

/// Виды моделей, которые умеют отвечать текстом. Рисующие и говорящие в поиске только мешают.
fn talks(arch: &str) -> bool {
    !arch.is_empty() && !is_any(arch, &["image", "clip", "flux", "wan", "ltxv", "hyvid", "lumina", "tts", "controlvector", "bert", "embed", "sd3", "sdxl", "whisper", "strata-ple"])
}
fn is_any(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}

impl Hub {
    fn get(&self, path: &str) -> Result<Value, String> {
        let r = self.http.get(format!("{}{path}", self.base)).send().map_err(|_| crate::guard::broke("models", "Hugging Face не отвечает. Проверьте интернет.").text())?;
        match r.status().as_u16() {
            200..=299 => r.json().map_err(|_| "Hugging Face ответил непонятно. Повторите позже.".into()),
            401 | 403 => Err("Эта модель закрыта: её выдают только после заявки на сайте.".into()),
            404 => Err("Такой модели нет.".into()),
            429 => Err("Слишком много запросов к Hugging Face. Повторите через минуту.".into()),
            c => Err(format!("Hugging Face ответил ошибкой {c}.")),
        }
    }

    pub fn search(&self, query: &str) -> Result<Vec<Found>, String> {
        let v = self.get(&format!("/api/models?search={}&filter=gguf&sort=downloads&direction=-1&limit=30&expand[]=downloads&expand[]=gguf", crate::executor::encode(query)))?;
        let rows = v.as_array().cloned().unwrap_or_default();
        let one = |m: &Value| Found { repo: m["id"].as_str().unwrap_or("").into(), downloads: m["downloads"].as_u64().unwrap_or(0), arch: m["gguf"]["architecture"].as_str().unwrap_or("").into(), params: m["gguf"]["total"].as_u64().unwrap_or(0), ctx_max: m["gguf"]["context_length"].as_u64().unwrap_or(0) };
        Ok(rows.iter().map(one).filter(|f| talks(&f.arch)).collect())
    }

    /// Варианты модели в хранилище: размеры и контрольные суммы.
    pub fn builds(&self, repo: &str) -> Result<(String, Vec<Build>), String> {
        if !crate::ru::is(rx!(r"^[\w.-]+/[\w.-]+$"), repo) {
            return Err("Такой модели нет.".into());
        }
        let rev = self.get(&format!("/api/models/{repo}"))?["sha"].as_str().unwrap_or("main").to_string();
        let v = self.get(&format!("/api/models/{repo}/tree/{rev}?recursive=true"))?;
        let mut out: Vec<Build> = vec![];
        for f in v.as_array().into_iter().flatten() {
            let path = f["path"].as_str().unwrap_or("");
            let low = path.to_lowercase();
            let safe = !path.split('/').any(|p| p == ".." || p.is_empty()) && !path.contains(['\\', ':']);
            if !low.ends_with(".gguf") || !safe || is_any(&low, &["mmproj", "imatrix", "mtp-", "/mtp", "draft", "dflash"]) {
                continue;
            }
            let part = Part { path: path.into(), size: f["size"].as_u64().unwrap_or(0), sha: f["lfs"]["oid"].as_str().unwrap_or("").into(), name: String::new() };
            let name = path.rsplit('/').next().unwrap_or(path);
            let stem = rx!(r"(?i)(?:-\d{5}-of-\d{5})?\.gguf$").replace(name, "").into_owned();
            if let Some(b) = out.iter_mut().find(|b| b.file == stem) {
                b.size += part.size;
                b.parts.push(part);
                continue;
            }
            let quant = caps(rx!(r"(?i)((?:UD-)?(?:IQ|Q|TQ)\d\w*|BF16|F16|F32|FP8\w*)$"), &stem).map_or_else(|| stem.clone(), |m| m[1].to_uppercase());
            out.push(Build { quant, file: stem, size: part.size, parts: vec![part], profile: None });
        }
        out.iter_mut().for_each(|b| b.parts.sort_by(|x, y| x.path.cmp(&y.path)));
        out.sort_by_key(|b| b.size);
        Ok((rev, out))
    }

    pub fn url(&self, repo: &str, rev: &str, path: &str) -> String {
        format!("{}/{repo}/resolve/{rev}/{}", self.base, path.split('/').map(|p| crate::executor::encode(p).replace('+', "%20")).collect::<Vec<_>>().join("/"))
    }

    /// Начала всех частей: из них видно, сколько памяти нужно, ещё до скачивания.
    pub fn profile(&self, repo: &str, rev: &str, b: &Build) -> Result<Profile, String> {
        let mut heads: Vec<Header> = vec![];
        for p in &b.parts {
            // Читаем поток, пока не кончится заголовок, и обрываем: сам файл не скачивается.
            let r = self.http.get(self.url(repo, rev, &p.path)).send().and_then(|r| r.error_for_status()).map_err(|_| "Не получилось прочитать описание модели.")?;
            let h = header(std::io::BufReader::with_capacity(1 << 18, r.take(256 << 20)), p.size).map_err(|e| format!("Описание модели не читается: {e}"))?;
            heads.push(h);
        }
        let first = heads.remove(0);
        Ok(first.profile(&heads))
    }
}

/// Понимаем ли мы, насколько точен такой вариант.
pub fn best_quant_is_known(quant: &str) -> bool {
    crate::ru::is(rx!(r"(?:IQ|Q|F|FP)\d"), &quant.to_uppercase())
}
