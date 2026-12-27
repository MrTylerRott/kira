//! Запуск моделей: llama.cpp `llama-server` на этом компьютере, только для этого компьютера.

use crate::download::{fetch, gb, Stop};
use crate::estimate::{plan, Hardware, Place, GIB};
use crate::gguf::Profile;
use crate::llm::{client, Llm, Msg, Speed};
use crate::ru::{caps, cut};
use crate::rx;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const BUILD: &str = "b13665";
/// Файл выпуска, его сумма и программа внутри. Для Mac с Intel и 32-разрядной Windows llama.cpp готовых сборок не выпускает.
fn pack(os: &str, arch: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match (os, arch) {
        ("macos", "aarch64") => ("bin-macos-arm64.tar.gz", "14bbc8c4fb70ce519b6c3b6483284b8b55bf2faafe376ef278155960573b4fb7", "llama-server"),
        ("windows", "x86_64") => ("bin-win-vulkan-x64.zip", "c34fe372c6ff1917e379fdc6a6a1577e1fd833064efb4731f43ce807aa79ebd0", "llama-server.exe"),
        ("windows", "aarch64") => ("bin-win-vulkan-arm64.zip", "ad68a7477bc804dde11ba64782470ee9f752d7c444c05be62c65cbbbb8eb525a", "llama-server.exe"),
        // Без видеокарты и без Vulkan эта же сборка считает на процессоре.
        ("linux", "x86_64") => ("bin-ubuntu-vulkan-x64.tar.gz", "dfc8faf7ad3012a9581e442bfd2ec9c890e0038b8425d03b6dfe49b72a27b2cb", "llama-server"),
        ("linux", "aarch64") => ("bin-ubuntu-vulkan-arm64.tar.gz", "891b9b13a6c25fae33ffcfcdaf9db59d5dd46a530b85446e9bfbf71d51bf8eb0", "llama-server"),
        _ => return None,
    })
}
/// Почему здесь нет движка моделей. None — есть.
fn lacking() -> Option<String> {
    use std::env::consts::{ARCH, OS};
    if pack(OS, ARCH).is_none() {
        return Some("Модель на этом компьютере запустить нельзя: для его процессора нет движка. Выберите модель через интернет, Ollama или LM Studio.".into());
    }
    // Проверено по самим файлам: сборке для ARM нужна glibc 2.38, а в Ubuntu 22.04 она 2.35. Сборке для x64 хватает 2.34.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        let v = unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) }.to_string_lossy().into_owned();
        let minor = v.split('.').nth(1).and_then(|m| m.parse::<u32>().ok()).unwrap_or(0);
        if minor < if ARCH == "aarch64" { 38 } else { 34 } {
            return Some("Модель на этом компьютере запустить нельзя: движку нужна система новее, например Ubuntu 24.04. Выберите модель через интернет, Ollama или LM Studio.".into());
        }
    }
    None
}

/// То, что умеет только Windows: привязать процесс к программе и спросить занятую видеопамять.
pub struct Hooks {
    pub tie: fn(&Child) -> Result<(), String>,
    pub vram_used: fn() -> Option<u64>,
    pub prepare: fn(&mut Command),
    /// Слушает ли кто-нибудь этот порт. None — система не говорит, придётся стучаться.
    pub listening: fn(u16) -> Option<bool>,
}
pub static HOOKS: OnceLock<Hooks> = OnceLock::new();
fn hooks() -> &'static Hooks {
    HOOKS.get_or_init(|| Hooks { tie: |_| Ok(()), vram_used: || None, prepare: |_| {}, listening: |_| None })
}

#[derive(Clone, Debug, Serialize)]
pub struct Card {
    pub device: String,
    pub name: String,
    pub total: u64,
    pub free: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// целиком на видеокарте или никак
    Card,
    /// сколько поместится — на карту, остальное в ОЗУ
    Any,
    Cpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Starting,
    Ready,
    Stopping,
    Failed,
}

pub struct Run {
    pub path: PathBuf,
    pub name: String,
    pub ctx: u32,
    pub want: Want,
    pub url: String,
    pub llm: Arc<Llm>,
    pub key: String,
    /// понимает снимки
    pub sees: bool,
    child: Mutex<Option<Child>>,
    log: PathBuf,
}

impl Run {
    /// Код выхода, если движок закрылся сам.
    pub fn exited(&self) -> Option<i32> {
        match self.child.lock().unwrap().as_mut() {
            Some(c) => c.try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1)),
            None => Some(0),
        }
    }
    pub fn kill(&self) {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end && matches!(c.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(30));
            }
        }
    }
    /// «33 из 33 слоёв на видеокарте» — по словам самого движка.
    pub fn layers(&self) -> Option<(u32, u32)> {
        let text = std::fs::read(&self.log).unwrap_or_default();
        let text = String::from_utf8_lossy(&text).into_owned();
        rx!(r"offloaded (\d+)/(\d+) layers to GPU").captures_iter(&text).flatten().last().map(|m| (m[1].parse().unwrap_or(0), m[2].parse().unwrap_or(0)))
    }
    pub fn post(&self, body: Value) -> Result<Value, String> {
        let r = client(true, 600).post(format!("{}/chat/completions", self.url)).bearer_auth(&self.key).json(&body).send();
        r.and_then(|r| r.error_for_status()).and_then(|r| r.json()).map_err(|e| format!("Модель запустилась, но не отвечает: {e}"))
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Одна модель в списке запущенных — то, что видит окно.
#[derive(Clone)]
pub struct Slot {
    pub path: PathBuf,
    pub name: String,
    pub ctx: u32,
    pub state: State,
    pub why: String,
    pub since: Instant,
    pub run: Option<Arc<Run>>,
    pub place: Option<Place>,
    pub layers: Option<(u32, u32)>,
    pub speed: Option<Speed>,
    stop: Arc<AtomicBool>,
}

/// Файл зрения модели и поместится ли он на видеокарту вместе с ней.
#[derive(Clone, Debug)]
pub struct Eyes {
    pub file: PathBuf,
    pub card: bool,
}
impl Eyes {
    /// Сколько видеопамяти займёт: сам файл и место для расчёта.
    pub fn need(&self) -> f64 {
        std::fs::metadata(&self.file).map_or(0.0, |m| m.len() as f64) + 0.35 * GIB
    }
}

pub struct Engine {
    home: PathBuf,
    /// какой модели какой файл зрения дать при запуске
    pub eyes: Mutex<std::collections::HashMap<PathBuf, Eyes>>,
    /// готовый движок вместо скачанного — для проверок на другом компьютере
    given: Option<PathBuf>,
    slots: Mutex<Vec<Slot>>,
    getting: Mutex<()>,
    launching: Mutex<()>,
    closing: AtomicBool,
    pub on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// файл, контекст, замер
    pub on_speed: Mutex<Option<Arc<dyn Fn(&Path, u32, Speed) + Send + Sync>>>,
}

impl Engine {
    pub fn new(home: PathBuf, given: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Engine { home, eyes: Default::default(), given, slots: Default::default(), getting: Mutex::new(()), launching: Mutex::new(()), closing: AtomicBool::new(false), on_change: Default::default(), on_speed: Default::default() })
    }

    pub fn slots(&self) -> Vec<Slot> {
        self.slots.lock().unwrap().clone()
    }
    pub fn slot(&self, path: &Path) -> Option<Slot> {
        self.slots.lock().unwrap().iter().find(|s| s.path == path).cloned()
    }
    pub fn ready(&self, path: &Path) -> Option<Arc<Run>> {
        self.slot(path).filter(|s| s.state == State::Ready)?.run
    }
    fn changed(&self) {
        let f = self.on_change.lock().unwrap().clone();
        if let Some(f) = f {
            f();
        }
    }
    fn edit(&self, path: &Path, f: impl FnOnce(&mut Slot)) {
        if let Some(s) = self.slots.lock().unwrap().iter_mut().find(|s| s.path == path) {
            f(s);
        }
        self.changed();
    }

    /// Почему модель здесь не запустить; None — можно.
    pub fn lacking(&self) -> Option<String> {
        if self.given.is_some() { None } else { lacking() }
    }

    /// Программа движка; скачивается один раз, 30 МБ.
    pub fn exe(&self, stop: &dyn Fn() -> bool) -> Result<PathBuf, String> {
        if let Some(p) = &self.given {
            return Ok(p.clone());
        }
        let no = || lacking().unwrap_or_default();
        let (name, sum, inside) = pack(std::env::consts::OS, std::env::consts::ARCH).filter(|_| lacking().is_none()).ok_or_else(no)?;
        let _one = self.getting.lock().unwrap();
        let root = self.home.join(format!("llama-{BUILD}"));
        let exe = root.join(inside);
        if exe.is_file() {
            return Ok(exe);
        }
        let zip = self.home.join(format!("llama-{BUILD}.pack"));
        let url = format!("https://github.com/ggml-org/llama.cpp/releases/download/{BUILD}/llama-{BUILD}-{name}");
        fetch(&url, &zip, 0, sum, &|_, _| {}, stop).map_err(|e: Stop| e.text())?;
        let tmp = root.with_extension("tmp");
        let _ = std::fs::remove_dir_all(&tmp);
        let unpack = || -> std::io::Result<()> {
            if name.ends_with(".tar.gz") {
                // Внутри одна папка с программой и её библиотеками, часть из них — ссылки друг на друга.
                tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(&zip)?)).unpack(&tmp)?;
                let _ = std::fs::remove_dir_all(&root);
                std::fs::rename(tmp.join(format!("llama-{BUILD}")), &root)?;
                let _ = std::fs::remove_dir_all(&tmp);
                return Ok(());
            }
            let mut z = zip::ZipArchive::new(std::fs::File::open(&zip)?)?;
            for i in 0..z.len() {
                let mut f = z.by_index(i)?;
                let Some(name) = f.enclosed_name() else { continue };
                if f.is_dir() || (name.extension().is_some_and(|e| e == "exe") && name != Path::new("llama-server.exe")) {
                    continue;
                }
                let to = tmp.join(name);
                std::fs::create_dir_all(to.parent().unwrap_or(&tmp))?;
                std::io::copy(&mut f, &mut std::fs::File::create(to)?)?;
            }
            let _ = std::fs::remove_dir_all(&root);
            std::fs::rename(&tmp, &root)
        };
        let r = unpack().map_err(|e| format!("Не получилось распаковать движок моделей: {e}"));
        let _ = std::fs::remove_file(&zip);
        r.map(|_| exe)
    }

    fn command(&self, exe: &Path) -> Command {
        let mut c = Command::new(exe);
        c.current_dir(exe.parent().unwrap_or(Path::new("."))).stdin(Stdio::null());
        for (k, _) in std::env::vars_os() {
            if k.to_string_lossy().starts_with("LLAMA_") {
                c.env_remove(k);
            }
        }
        (hooks().prepare)(&mut c);
        c
    }

    /// Видеокарта и сколько на ней свободно. Ok(None) — карты с Vulkan нет.
    pub fn card(&self, exe: &Path) -> Result<Option<Card>, String> {
        let mut child = self.command(exe).arg("--list-devices").stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("Движок не запускается: {e}"))?;
        let mut out = child.stdout.take().ok_or("нет вывода")?;
        let reader = std::thread::spawn(move || {
            let mut b = vec![];
            let _ = std::io::Read::read_to_end(&mut out, &mut b);
            b
        });
        let end = Instant::now() + Duration::from_secs(60);
        let code = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s.code().unwrap_or(0),
                _ if Instant::now() > end => {
                    let _ = child.kill();
                    return Err("Видеокарта не ответила.".into());
                }
                _ => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        if let Some(why) = closed(code).filter(|_| code != 0) {
            return Err(why);
        }
        let said = String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned();
        let all = rx!(r"(?m)^\s*(\w+): (.+) \((\d+) MiB, (\d+) MiB free\)").captures_iter(&said).flatten();
        let best = all.map(|m| (m[1].to_string(), m[2].to_string(), m[3].parse::<u64>().unwrap_or(0) << 20, m[4].parse::<u64>().unwrap_or(0) << 20)).max_by_key(|c| c.2);
        Ok(best.map(|(device, name, total, free)| {
            // Драйвер называет долю этой программы, а занятое другими не вычитает: сверяемся со счётчиком Windows.
            let used = (hooks().vram_used)();
            log::info!("видеокарта {name}: всего {} МиБ, свободно по драйверу {}, занято по системе {:?}", total >> 20, free >> 20, used.map(|u| u >> 20));
            Card { device, name, total, free: used.map_or(free, |u| free.min(total.saturating_sub(u))) }
        }))
    }

    /// Запустить модель и дождаться готовности. warm — что прочитать заранее: первая просьба ответит сразу.
    /// Возвращает и скорость чтения, 0 — не мерили.
    pub fn start(&self, path: &Path, profile: &Profile, hw: &Hardware, ctx: u32, want: Want, warm: &[Msg]) -> Result<(Arc<Run>, f64), String> {
        if let Some(r) = self.ready(path) {
            if r.ctx == ctx && r.exited().is_none() {
                return Ok((r, 0.0));
            }
            self.stop(path);
        }
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut all = self.slots.lock().unwrap();
            if all.iter().any(|s| s.path == path && s.state == State::Starting) {
                return Err("Эта модель уже запускается.".into());
            }
            all.retain(|s| s.path != path);
            all.push(Slot {
                path: path.into(), name: title(path, profile), ctx, state: State::Starting, why: String::new(), since: Instant::now(), run: None, place: None, layers: None, speed: None, stop: stop.clone(),
            });
        }
        self.changed();
        // Две модели, загружаемые разом, не видят друг друга и вместе не помещаются.
        let _one = self.launching.lock().unwrap();
        let halted = || stop.load(Ordering::SeqCst) || self.closing.load(Ordering::SeqCst);
        let r = self.launch(path, profile, hw, ctx, want, warm, &halted);
        match &r {
            Ok((run, _)) => {
                let layers = run.layers();
                self.edit(path, |s| {
                    s.state = State::Ready;
                    s.run = Some(run.clone());
                    s.layers = layers;
                    s.place = Some(match layers {
                        Some((a, b)) if a >= b && b > 0 => Place::Gpu,
                        Some((a, _)) if a > 0 => Place::Mixed,
                        _ => Place::Cpu,
                    });
                });
            }
            Err(e) if halted() => {
                log::info!("запуск остановлен: {e}");
                self.slots.lock().unwrap().retain(|s| s.path != path);
                self.changed();
            }
            Err(e) => {
                log::warn!("модель {} не запустилась: {e}", path.display());
                self.edit(path, |s| {
                    s.state = State::Failed;
                    s.why = e.clone();
                });
            }
        }
        r
    }

    #[allow(clippy::too_many_arguments)]
    fn launch(&self, path: &Path, profile: &Profile, hw: &Hardware, ctx: u32, want: Want, warm: &[Msg], halted: &dyn Fn() -> bool) -> Result<(Arc<Run>, f64), String> {
        let exe = self.exe(halted)?;
        let card = if want == Want::Cpu { None } else { self.card(&exe)? };
        if want == Want::Card && card.is_none() {
            return Err("Не видно видеокарты с Vulkan.".into());
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
        let key: String = (0..32).map(|_| char::from_digit(rand::random::<u32>() % 16, 16).unwrap_or('0')).collect();
        let threads = (hw.cores.max(2) / if want == Want::Card { 2 } else { 1 }).max(1);
        let mut c = self.command(&exe);
        c.args(["-m".as_ref(), path.as_os_str()]);
        c.args(["--host", "127.0.0.1", "--port", &port.to_string(), "-c", &ctx.to_string(), "-np", "1", "-t", &threads.to_string()]);
        c.args(["--cache-ram", "1024", "--no-ui", "--no-slots", "--offline", "--alias", &title(path, profile)]);
        match &card {
            None => c.args(["--fit", "off", "-dev", "none", "-ngl", "0"]),
            Some(d) if want == Want::Card => c.args(["--fit", "off", "-dev", &d.device, "-ngl", "99"]),
            Some(d) => {
                // Движок сам раскладывает слои, но о чужих программах на карте не знает: называем ему запас вместе с ними.
                let taken = d.total.saturating_sub(d.free) >> 20;
                c.args(["--fit", "on", "--fit-target", &(1024 + taken).to_string(), "-dev", &d.device])
            }
        };
        let eyes = self.eyes.lock().unwrap().get(path).cloned().filter(|e| e.file.is_file());
        if let Some(e) = &eyes {
            c.arg("--mmproj").arg(&e.file);
            if !e.card || card.is_none() {
                c.arg("--no-mmproj-offload");
            }
        }
        c.env("LLAMA_API_KEY", &key); // чужие программы и сайты к модели не обратятся
        let log = self.home.join(format!("llama-{port}.txt"));
        self.sweep();
        let out = std::fs::File::create(&log).map_err(|e| format!("Нет доступа к папке программы: {e}"))?;
        c.stdout(out.try_clone().map_err(|e| e.to_string())?).stderr(out);
        let began = Instant::now();
        let child = c.spawn().map_err(|e| format!("Движок не запускается: {e}"))?;
        let url = format!("http://127.0.0.1:{port}/v1");
        let name = title(path, profile);
        let llm = Arc::new(Llm::at(url.clone(), key.clone(), name.clone()));
        let run = Arc::new(Run { path: path.into(), name, ctx, want, url, llm, key, sees: eyes.is_some(), child: Mutex::new(Some(child)), log });
        if let Some(c) = run.child.lock().unwrap().as_ref() {
            (hooks().tie)(c)?;
        }
        let http = client(true, 5);
        // Большая модель с жёсткого диска читается долго.
        let limit = Instant::now() + Duration::from_secs(900);
        loop {
            if let Some(code) = run.exited() {
                return Err(closed(code).unwrap_or_else(|| self.reason(&run.log, code)));
            }
            if halted() {
                return Err("Остановлено.".into());
            }
            if http.get(format!("http://127.0.0.1:{port}/health")).send().is_ok_and(|r| r.status().is_success()) {
                break;
            }
            if Instant::now() > limit {
                return Err("Модель слишком долго загружается.".into());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let speed = if warm.is_empty() { 0.0 } else { warm_up(&run, warm, want == Want::Card)? };
        {
            let (path, ctx) = (run.path.clone(), run.ctx);
            let tell = self.on_speed.lock().unwrap().clone();
            if let Some(tell) = tell {
                *run.llm.on_speed.lock().unwrap() = Some(Arc::new(move |s: Speed| tell(&path, ctx, s)));
            }
        }
        log::info!("модель {} запущена за {:.0} с, контекст {ctx}, слоёв на карте {:?}, читает {speed:.0} в секунду", run.name, began.elapsed().as_secs_f64(), run.layers());
        Ok((run, speed))
    }

    /// Старые журналы движка: оставляем только занятые.
    fn sweep(&self) {
        let busy: Vec<PathBuf> = self.slots.lock().unwrap().iter().filter_map(|s| s.run.as_ref().map(|r| r.log.clone())).collect();
        for e in std::fs::read_dir(&self.home).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("llama-") && n.ends_with(".txt") && !busy.contains(&e.path()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    /// Почему движок закрылся: словами по его журналу.
    fn reason(&self, log: &Path, code: i32) -> String {
        let text = String::from_utf8_lossy(&std::fs::read(log).unwrap_or_default()).into_owned();
        if let Some(m) = caps(rx!(r"unknown model architecture: '([^']+)'"), &text) {
            return format!("Движок пока не знает модели такого вида ({}).", &m[1]);
        }
        let low = text.to_lowercase();
        if ["out of device memory", "outofdevicememory", "failed to allocate", "unable to allocate", "bad_alloc", "insufficient memory"].iter().any(|w| low.contains(w)) {
            return "Не хватило памяти. Уменьшите контекст или закройте другую модель.".into();
        }
        if low.contains("tensor") && low.contains("not within the file bounds") || low.contains("failed to read magic") {
            return "Файл модели повреждён или скачан не до конца.".into();
        }
        if let Some(m) = caps(rx!(r"error loading model: (?:error loading model \w+: )?([^\n]+)"), &text) {
            return format!("Движок не смог открыть этот файл: {}", cut(m[1].trim(), 160));
        }
        let last = text.lines().rev().find(|l| l.to_lowercase().contains("error")).unwrap_or("").trim();
        format!("Движок закрылся с кодом {code}. {}", cut(last, 200)).trim().to_string()
    }

    pub fn stop(&self, path: &Path) {
        let run = {
            let mut all = self.slots.lock().unwrap();
            let Some(s) = all.iter_mut().find(|s| s.path == path) else { return };
            s.stop.store(true, Ordering::SeqCst);
            if s.state == State::Starting {
                return; // запуск сам уберёт свою строку
            }
            s.state = State::Stopping;
            s.run.take()
        };
        self.changed();
        if let Some(r) = run {
            r.kill();
        }
        self.slots.lock().unwrap().retain(|s| s.path != path);
        self.changed();
    }

    /// Кто закрылся сам: пометить и вернуть их файлы.
    pub fn check(&self) -> Vec<PathBuf> {
        let mut fallen = vec![];
        for s in self.slots() {
            if let Some(code) = s.run.as_ref().filter(|_| s.state == State::Ready).and_then(|r| r.exited()) {
                log::warn!("модель {} закрылась с кодом {code}", s.name);
                let why = s.run.as_ref().map(|r| closed(code).unwrap_or_else(|| self.reason(&r.log, code))).unwrap_or_default();
                self.edit(&s.path, |x| {
                    x.state = State::Failed;
                    x.run = None;
                    x.why = why;
                });
                fallen.push(s.path);
            }
        }
        fallen
    }

    pub fn note_speed(&self, path: &Path, v: Speed) {
        self.edit(path, |s| s.speed = Some(v));
    }

    pub fn close(&self) {
        self.closing.store(true, Ordering::SeqCst);
        for s in self.slots() {
            self.stop(&s.path);
        }
    }
    pub fn closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    /// Сколько видеопамяти нужно модели целиком, с запасом для соседей.
    pub fn need(profile: &Profile, hw: &Hardware, ctx: u32) -> f64 {
        let free = Hardware { vram: 1e15, vram_free: 1e15, ..hw.clone() };
        plan(profile, &free, ctx).vram + 0.3 * GIB
    }
}

fn closed(code: i32) -> Option<String> {
    match code as u32 {
        0xC0000135 if cfg!(target_arch = "aarch64") => Some("В Windows нет Microsoft Visual C++ 2015–2022 ARM64. Установите его с сайта Microsoft.".into()),
        0xC0000135 => Some("В Windows нет Microsoft Visual C++ 2015–2022 x64. Установите его с сайта Microsoft.".into()),
        127 if cfg!(target_os = "linux") => Some("Движку моделей не хватает библиотек системы. Установите пакеты libgomp1 и libssl3.".into()),
        _ => None,
    }
}

pub fn title(path: &Path, p: &Profile) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.name.clone());
    rx!(r"-\d{5}-of-\d{5}$").replace(&stem, "").into_owned()
}

/// Прочитать правила заранее. Первый замер на видеокарте портит её подготовка, поэтому читаем дважды.
fn warm_up(run: &Run, warm: &[Msg], twice: bool) -> Result<f64, String> {
    let ask = |messages: Vec<Msg>| -> Result<f64, String> {
        let began = Instant::now();
        let rows: Vec<Value> = messages.iter().map(|m| json!({"role": m.role, "content": m.content})).collect();
        let v = run.post(json!({"messages": rows, "max_tokens": 1, "chat_template_kwargs": {"enable_thinking": false}}))?;
        let n = v["timings"]["prompt_n"].as_f64().ok_or("Модель запустилась, но не отвечает.")?;
        // Считаем всё ожидание, а не только работу модели: человек ждёт ответа целиком.
        Ok(n / began.elapsed().as_secs_f64().max(0.001))
    };
    let mut best = 0f64;
    if twice {
        let mut other = warm.to_vec();
        other[0].content = format!("Проверка. {}", other[0].content);
        best = ask(other)?;
    }
    Ok(best.max(ask(warm.to_vec())?))
}

/// На этом компьютере по такому адресу точно никого нет. Windows отвечает на стук в закрытый порт две секунды,
/// поэтому сначала спрашиваем у неё список открытых.
pub fn nobody(url: &str) -> bool {
    let port = caps(rx!(r"^http://(?:127\.0\.0\.1|localhost):(\d+)"), url).and_then(|m| m[1].parse::<u16>().ok());
    port.is_some_and(|p| (hooks().listening)(p) == Some(false))
}

/// Настройки запуска чужой программы: в Windows — без чёрного окна.
pub fn quiet(c: &mut Command) {
    (hooks().prepare)(c);
}

pub fn short(n: f64) -> String {
    gb(n)
}

#[cfg(test)]
mod tests {
    use super::pack;
    #[test]
    fn every_supported_computer_has_an_engine_or_an_honest_no() {
        for (os, arch, name) in [("linux", "x86_64", "ubuntu-vulkan-x64"), ("linux", "aarch64", "ubuntu-vulkan-arm64"), ("windows", "x86_64", "win-vulkan-x64"), ("windows", "aarch64", "win-vulkan-arm64"), ("macos", "aarch64", "macos-arm64")] {
            let p = pack(os, arch).unwrap();
            assert!(p.0.contains(name) && p.1.len() == 64, "{os} {arch}");
        }
        assert!(pack("macos", "x86_64").is_none() && pack("windows", "x86").is_none());
    }
    /// Скачать движок этого компьютера и запустить: cargo test --lib engine_runs_here -- --ignored --nocapture. KIRA_GGUF — модель, чтобы и ответил.
    #[test]
    #[ignore]
    fn engine_runs_here() {
        let d = tempfile::tempdir().unwrap();
        let e = super::Engine::new(d.path().into(), None);
        if let Some(why) = e.lacking() {
            assert_eq!(e.exe(&|| false), Err(why.clone()));
            return println!("движка нет: {why}");
        }
        let exe = e.exe(&|| false).unwrap();
        println!("движок: {}, видеокарта: {:?}", exe.display(), e.card(&exe).unwrap());
        let Some(m) = std::env::var_os("KIRA_GGUF").map(std::path::PathBuf::from) else { return };
        let hw = super::Hardware { cores: 8, ..Default::default() };
        let (run, _) = e.start(&m, &crate::gguf::read(&m).unwrap().0, &hw, 2048, super::Want::Cpu, &[]).unwrap();
        let v = run.post(super::json!({"messages": [{"role": "user", "content": "Сколько будет два плюс три? Ответь одним числом."}], "max_tokens": 20, "chat_template_kwargs": {"enable_thinking": false}})).unwrap();
        println!("ответ: {}", v["choices"][0]["message"]["content"]);
        assert!(v["choices"][0]["message"]["content"].as_str().is_some_and(|t| t.contains('5')));
        e.close();
    }
}
