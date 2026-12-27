//! Связь с моделями по протоколу OpenAI: своя, Strata, Magnitude, LM Studio, Ollama — и с Claude.

use crate::requests;
use crate::config::Config;
use crate::ru::{caps, cut, is};
use crate::rx;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// Модель недоступна; причина словами для человека.
    Off(String),
    /// Ключа Claude нет, или он не подошёл.
    Key(String),
    /// Человек не разрешил.
    Refused,
    /// Не пустила защита подключений; причина словами.
    Guard(String),
}

impl Trouble {
    pub fn text(&self) -> String {
        match self {
            Trouble::Off(s) | Trouble::Key(s) | Trouble::Guard(s) => s.clone(),
            Trouble::Refused => "Хорошо, не буду.".into(),
        }
    }
}

pub fn off<T>(s: impl Into<String>) -> Result<T, Trouble> {
    Err(Trouble::Off(s.into()))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub role: &'static str,
    pub content: String,
    /// снимок для модели со зрением: data:image/jpeg;base64,…
    pub image: Option<Arc<str>>,
    pub pace: Pace,
    /// какие сведения внутри: для раздела «Передаваемые данные»
    pub tags: Vec<crate::guard::data::Tagged>,
    /// какая часть Киры просит
    pub who: &'static str,
}
pub fn msg(role: &'static str, content: impl Into<String>) -> Msg {
    Msg { role, content: content.into(), image: None, pace: Pace::Usual, tags: vec![], who: "" }
}
/// Как идёт просьба: обычно, долго (поиск, много шагов) или не получается.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pace {
    #[default]
    Usual,
    Long,
    Stuck,
}
impl Msg {
    pub fn tagged(mut self, who: &'static str, tags: impl Into<Vec<crate::guard::data::Tagged>>) -> Self {
        (self.who, self.tags) = (who, tags.into());
        self
    }
    fn json(&self) -> Value {
        match &self.image {
            None => json!({"role": self.role, "content": self.content}),
            Some(i) => json!({"role": self.role, "content": [{"type": "image_url", "image_url": {"url": &**i}}, {"type": "text", "text": self.content}]}),
        }
    }
}

pub type Pieces<'a> = Box<dyn Iterator<Item = Result<String, Trouble>> + Send + 'a>;

pub const NOT_FOUND: &str = "Чтобы Кира отвечала на вопросы, подключите ChatGPT или Claude либо скачайте модель: раздел «Модели».";
const SILENT: &str = "Сервер модели не отвечает. Запустите его или выберите другую модель в разделе «Модели».";
pub const NOT_LOADED: &str = "Strata открыта, но модель не загружена.";

pub fn local_app_data() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
}

/// Порт приложения Strata: из свежего журнала, из его настроек или обычный 47831.
pub fn strata_port() -> u16 {
    let home = local_app_data().join("Strata");
    let mut logs: Vec<_> = std::fs::read_dir(home.join("logs"))
        .map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("desktop-")).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect())
        .unwrap_or_default();
    logs.sort();
    if let Some((_, p)) = logs.last() {
        let mut head = Vec::new();
        if let Ok(f) = std::fs::File::open(p) {
            let _ = f.take(32_000).read_to_end(&mut head);
        }
        if let Some(m) = caps(rx!(r"strata host\W+http://127\.0\.0\.1:(\d+)"), &String::from_utf8_lossy(&head)) {
            if let Ok(p) = m[1].parse() {
                return p;
            }
        }
    }
    let prefs = std::fs::read_to_string(home.join("shell-prefs.json")).unwrap_or_default();
    let port = serde_json::from_str::<Value>(prefs.trim_start_matches('\u{feff}')).ok().and_then(|v| v["port"].as_u64());
    port.and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0).unwrap_or(47831)
}

/// Где может работать локальная модель, в порядке предпочтения.
pub fn places() -> Vec<(String, String)> {
    [
        ("Strata", format!("http://127.0.0.1:{}/v1", strata_port())),
        ("Strata", "http://127.0.0.1:8080/v1".into()),
        ("Magnitude", "http://127.0.0.1:10100/inference/v1".into()),
        ("LM Studio", "http://127.0.0.1:1234/v1".into()),
        ("Ollama", "http://127.0.0.1:11434/v1".into()),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b))
    .collect()
}

#[derive(Default)]
struct Found {
    base: String,
    /// сервер умеет не перечитывать начало запроса
    pins: bool,
    /// где считает эта модель: спрашивать об этом перед каждой просьбой незачем
    here: Option<(String, bool)>,
}

/// Замер последнего ответа: его видно в окне и по нему уточняются оценки.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Speed {
    pub read_tps: f64,
    pub write_tps: f64,
    pub prompt: u64,
    pub written: u64,
    pub first_s: f64,
}

pub struct Llm {
    http: reqwest::blocking::Client,
    url: String,
    model: String,
    key: String,
    search: Arc<dyn Fn() -> Vec<(String, String)> + Send + Sync>,
    found: Mutex<Found>,
    /// свой llama-server: сообщает ход чтения и скорость по ходу ответа
    own: bool,
    /// поставщик в интернете
    cloud: Option<Cloud>,
    pub on_speed: Mutex<Option<Arc<dyn Fn(Speed) + Send + Sync>>>,
}

/// Всё, что нужно для запроса к поставщику: он уходит в отдельный поток, чтобы ожидание можно было прервать.
#[derive(Clone)]
struct Cloud {
    who: &'static str,
    /// подключение для защиты
    id: &'static str,
    /// для быстрых ответов и для размышления: различаются тем, сколько молчания терпят
    http: reqwest::blocking::Client,
    deep: reqwest::blocking::Client,
    url: String,
    model: String,
    key: String,
    /// чего поставщик в запросе не понял
    odd: Arc<Mutex<Vec<&'static str>>>,
    /// во столько раз меняется терпение; в проверках ждать по полминуты незачем
    calm: f64,
}

pub fn client(local: bool, read_s: u64) -> reqwest::blocking::Client {
    let b = reqwest::blocking::Client::builder().connect_timeout(Duration::from_secs(if local { 2 } else { 20 })).timeout(Duration::from_secs(read_s));
    // Системный прокси или VPN не должен перехватывать запросы к 127.0.0.1.
    let b = if local { b.no_proxy() } else { b };
    b.build().expect("HTTP")
}

/// Клиент подключения: за пределы компьютера — только через дверь защиты, хоть в интернет, хоть к серверу в домашней сети.
pub fn cloudy(id: &str, url: &str, read_s: u64) -> reqwest::blocking::Client {
    let local = url.is_empty() || crate::guard::links::place(url) == crate::guard::registry::Place::Device;
    let Some(way) = crate::guard::way(id).filter(|_| !local) else { return client(local || crate::config::home_url(url), read_s) };
    reqwest::blocking::Client::builder().connect_timeout(Duration::from_secs(20)).timeout(Duration::from_secs(read_s)).proxy(reqwest::Proxy::all(way).expect("дверь")).build().expect("HTTP")
}

impl Llm {
    pub fn new(cfg: &Config) -> Self {
        let key = if cfg.key_env.is_empty() { String::new() } else { std::env::var(&cfg.key_env).unwrap_or_default() };
        Llm { http: cloudy("server", &cfg.url, 600), url: cfg.url.clone(), model: cfg.model.clone(), key, search: Arc::new(places), found: Default::default(), own: false, cloud: None, on_speed: Default::default() }
    }
    /// Известный сервер с ключом: своя модель.
    pub fn at(url: String, key: String, model: String) -> Self {
        Llm { http: client(true, 600), url, model, key, search: Arc::new(Vec::new), found: Default::default(), own: true, cloud: None, on_speed: Default::default() }
    }
    /// Поставщик в интернете: адрес и модель известны, искать нечего.
    pub fn cloud(id: &str, who: &'static str, url: String, key: String, model: String) -> Self {
        // Предел клиента действует на каждое чтение, а не на весь ответ: длинный ответ не обрывается,
        // а умолкшая связь рвётся вскоре после того, как о молчании сказали, и повтору не мешает.
        let id = crate::guard::registry::id(id);
        let quiet = |s: u64| cloudy(id, &url, s + 5);
        let (http, deep) = (quiet(SILENCE.0), quiet(SILENCE.1));
        // Z.ai этих полей не знает, а в ответе об ошибке не называет, какое из них лишнее.
        let odd = if glm(&url) { vec!["max_completion_tokens", "stream_options"] } else { vec![] };
        let cloud = Cloud { who, id, http: http.clone(), deep, url: url.clone(), model: model.clone(), key: key.clone(), odd: Arc::new(Mutex::new(odd)), calm: 1.0 };
        Llm { http, url, model, key, search: Arc::new(Vec::new), found: Default::default(), own: false, cloud: Some(cloud), on_speed: Default::default() }
    }
    /// Ждать поставщика в k раз дольше или меньше обычного.
    pub fn calm(mut self, k: f64) -> Self {
        if let Some(c) = &mut self.cloud {
            c.calm = k;
        }
        self
    }
    /// Чужой сервер: полей llama.cpp он может не знать.
    pub fn as_foreign(mut self) -> Self {
        self.own = false;
        self
    }
    pub fn with_search(mut self, f: impl Fn() -> Vec<(String, String)> + Send + Sync + 'static) -> Self {
        self.search = Arc::new(f);
        self
    }

    fn auth(&self, r: reqwest::blocking::RequestBuilder) -> reqwest::blocking::RequestBuilder {
        r.bearer_auth(if self.key.is_empty() { "local" } else { &self.key })
    }

    /// Имена загруженных моделей; Ok(None) — по этому адресу никого нет.
    fn ask(&self, base: &str) -> Result<Option<Vec<String>>, Trouble> {
        if crate::engine::nobody(base) {
            return Ok(None);
        }
        let Ok(r) = self.auth(self.http.get(format!("{base}/models")).timeout(Duration::from_secs(3))).send() else { return Ok(None) };
        if [401, 403].contains(&r.status().as_u16()) {
            return off("Сервер модели требует ключ. Уберите ключ API в настройках Strata.");
        }
        if !r.status().is_success() {
            return Ok(None);
        }
        let Ok(v) = r.json::<Value>() else { return Ok(None) };
        let Some(rows) = v["data"].as_array() else { return Ok(None) };
        let up = |m: &&Value| m["status"]["value"].as_str().unwrap_or("loaded") == "loaded";
        Ok(Some(rows.iter().filter(up).filter_map(|m| m["id"].as_str().map(String::from)).collect()))
    }

    fn keep(&self, base: &str, pins: bool, names: &[String]) -> String {
        let mut f = self.found.lock().unwrap();
        if f.base != base { f.here = None }
        (f.base, f.pins) = (base.into(), pins);
        drop(f);
        if self.model.is_empty() { names[0].clone() } else { self.model.clone() }
    }

    /// Считает ли эта модель и правда на этом компьютере. Адрес 127.0.0.1 этого не обещает: у Ollama бывают облачные.
    pub fn near(&self, model: &str) -> bool {
        let (base, here) = { let f = self.found.lock().unwrap(); (if f.base.is_empty() { self.url.clone() } else { f.base.clone() }, f.here.clone()) };
        if let Some((_, h)) = here.filter(|h| h.0 == model) {
            return h;
        }
        let h = self.look_near(&base, model);
        self.found.lock().unwrap().here = Some((model.into(), h));
        h
    }
    fn look_near(&self, base: &str, model: &str) -> bool {
        // Встроенная модель — всегда здесь.
        if self.own {
            return true;
        }
        if !crate::config::local_url(base) {
            return false;
        }
        if model.ends_with("cloud") {
            return false;
        }
        if !base.contains(":11434") {
            return true;
        }
        let Ok(v) = self.http.get(format!("{}/api/tags", base.trim_end_matches("/v1"))).timeout(Duration::from_secs(3)).send().and_then(|r| r.json::<Value>()) else { return true };
        !v["models"].as_array().into_iter().flatten().any(|m| (m["name"] == model || m["model"] == model) && m["remote_host"].as_str().is_some_and(|h| !h.is_empty()))
    }

    /// Имя загруженной модели; сервер ищется заново, если прежний адрес перестал отвечать.
    pub fn name(&self) -> Result<String, Trouble> {
        if self.cloud.is_some() {
            return Ok(self.model.clone());
        }
        let (was, pins) = {
            let f = self.found.lock().unwrap();
            (f.base.clone(), f.pins)
        };
        if !self.url.is_empty() {
            return match self.ask(&self.url)? {
                Some(n) if !n.is_empty() => Ok(self.keep(&self.url, false, &n)),
                Some(_) => off(NOT_LOADED),
                None => off(SILENT),
            };
        }
        if !was.is_empty() {
            if let Some(n) = self.ask(&was)?.filter(|n| !n.is_empty()) {
                return Ok(self.keep(&was, pins, &n));
            }
        }
        // Закрытый порт в Windows отвечает не сразу, поэтому адреса спрашиваем одновременно.
        let order = (self.search)();
        let answers: Vec<_> = std::thread::scope(|s| {
            let jobs: Vec<_> = order.iter().map(|(_, u)| s.spawn(move || self.ask(u))).collect();
            jobs.into_iter().map(|j| j.join().unwrap_or(Ok(None))).collect()
        });
        self.found.lock().unwrap().base.clear();
        let mut open = false;
        for ((who, url), a) in order.iter().zip(answers) {
            match a? {
                Some(n) if n.is_empty() => {
                    open = true;
                    if who == "Strata" {
                        break; // Strata открыта и ждёт загрузки: молча уходить к чужой модели нельзя
                    }
                }
                Some(n) => return Ok(self.keep(url, who == "Strata", &n)),
                None => {}
            }
        }
        off(if open { NOT_LOADED } else { NOT_FOUND })
    }

    pub fn stream(&self, messages: &[Msg], think: bool, max: u32) -> Result<Pieces<'static>, Trouble> {
        if let Some(c) = &self.cloud {
            return Ok(Box::new(c.clone().start(messages.to_vec(), think, max)));
        }
        let name = self.name()?;
        let began = Instant::now();
        let (base, pins) = {
            let f = self.found.lock().unwrap();
            (f.base.clone(), f.pins)
        };
        let max = if max > 0 { max } else if think { 8000 } else { 500 };
        let mut body = json!({
            "model": name,
            "messages": messages.iter().map(Msg::json).collect::<Vec<_>>(),
            "stream": true,
            "stream_options": {"include_usage": true},
            "temperature": 0.2,
            "max_tokens": max,
            // Обычной голосовой команде нужен быстрый ответ, трудной задаче — размышление.
            "reasoning_effort": if think { "medium" } else { "none" },
            "chat_template_kwargs": {"enable_thinking": think},
        });
        if self.own {
            body["return_progress"] = json!(true);
            body["timings_per_token"] = json!(true);
        }
        // Сервер на 127.0.0.1 ещё не значит «на этом компьютере»: у Ollama бывают облачные модели, а адрес человек мог задать любой.
        let far = !self.own && crate::guard::links::serve(&base, &name, self.near(&name));
        let mut ticket = if far { requests::begin_to("server", &name, max, messages) } else { requests::begin(&name, max) };
        if far {
            crate::guard::permit("server").inspect_err(|_| ticket.refused())?;
        }
        let mut pin = pins && !think && messages.len() > 1;
        let r = loop {
            // Strata: правила в начале запроса всегда одни и те же, перечитывать их каждый раз незачем.
            match pin {
                true => body["strata_prefix"] = json!({"messages": 1}),
                false => drop(body.as_object_mut().unwrap().shift_remove("strata_prefix")),
            }
            let Ok(r) = self.auth(self.http.post(format!("{base}/chat/completions"))).json(&body).send() else {
                ticket.ends("error");
                let e = ticket.cut().unwrap_or_else(|| crate::guard::broke(if far { "server" } else { "" }, "Связь с моделью прервалась. Проверьте, что она запущена."));
                ticket.stopped_by(&e);
                return Err(e);
            };
            if r.status().is_success() {
                self.found.lock().unwrap().pins = pin || (pins && (think || messages.len() < 2));
                break r;
            }
            if r.status().as_u16() == 400 && pin {
                pin = false;
                continue;
            }
            let code = r.status().as_u16();
            ticket.ends("error");
            return off(format!("Модель вернула ошибку {code}: {}", cut(&r.text().unwrap_or_default(), 200)));
        };
        let size: usize = messages.iter().map(|m| m.content.chars().count()).sum();
        Ok(Box::new(Sse { lines: BufReader::new(r), began, first: 0.0, size, done: false, tell: self.on_speed.lock().unwrap().clone(), speed: None, last: Instant::now(), ticket, cloud: None, thoughts: 0, why: String::new(), gone: Default::default() }))
    }
}

/// Сколько секунд поставщик может молчать: обычный ответ и размышление.
const SILENCE: (u64, u64) = (30, 60);

/// Z.ai и её китайский адрес: размышление у них включается своим полем.
pub(crate) fn glm(url: &str) -> bool {
    url.contains("api.z.ai/") || url.contains("bigmodel.cn/")
}

impl Cloud {
    /// Запрос в отдельном потоке: пока поставщик молчит, просьбу можно остановить, а слишком долгое молчание — назвать.
    fn start(self, messages: Vec<Msg>, think: bool, max: u32) -> Wait {
        let (tx, rx) = channel();
        let s = |n: f64| Duration::from_secs_f64(n * self.calm);
        let gone = Arc::new(AtomicBool::new(false));
        let w = Wait { rx, gone: gone.clone(), who: self.who, model: self.model.clone(), began: Instant::now(), last: Instant::now(), alive: false, spoke: false, end: false, first: s(if think { SILENCE.1 } else { SILENCE.0 } as f64), word: s(if think { 300.0 } else { 60.0 }) };
        std::thread::Builder::new().name("cloud".into()).spawn(move || match self.ask(&messages, think, max, &gone) {
            // Приёмник закрыт — просьбу отменили: связь рвётся на ближайшей строке или по сроку молчания.
            Ok(sse) => sse.map(|p| tx.send(p)).take_while(Result::is_ok).for_each(drop),
            Err(e) => drop(tx.send(Err(e))),
        }).expect("поток");
        w
    }

    /// Они говорят на одном языке, но с отличиями: чего сервер не понял, то убираем и помним.
    fn ask(&self, messages: &[Msg], think: bool, max: u32, gone: &Arc<AtomicBool>) -> Result<Sse, Trouble> {
        let (who, odd, began) = (self.who, &self.odd, Instant::now());
        let mut max = if think { 16_000 } else { max.max(4000) }; // размышление у них входит в предел ответа
        let far = crate::guard::links::place(&self.url) != crate::guard::registry::Place::Device;
        let mut ticket = if far { requests::begin_to(self.id, &self.model, max, messages) } else { requests::begin(&self.model, max) };
        let mut again = 2;
        loop {
            if gone.load(Ordering::SeqCst) {
                return off(""); // просьбу отменили, пока ждали: слушать уже некому
            }
            // Каждая попытка, и повторная тоже, спрашивает заново.
            if far {
                crate::guard::permit(self.id).inspect_err(|_| ticket.refused())?;
            }
            let not = odd.lock().unwrap().clone();
            let has = |k: &str| !not.contains(&k);
            let mut body = json!({"model": self.model, "messages": messages.iter().map(Msg::json).collect::<Vec<_>>(), "stream": true});
            if has("max_completion_tokens") { body["max_completion_tokens"] = json!(max) } else if has("max_tokens") { body["max_tokens"] = json!(max) }
            // У GLM размышление включено само, и без этого поля простая команда обдумывалась бы минутами.
            // С версии 5.3 оно не выключается: там помогает только степень усердия, а прежние версии её не знают.
            let new = is(rx!(r"^glm-(?:5\.[3-9]|[6-9])"), &self.model);
            if glm(&self.url) && (think || !new) { body["thinking"] = json!({"type": if think { "enabled" } else { "disabled" }}) }
            if has("reasoning_effort") && (!glm(&self.url) || new) { body["reasoning_effort"] = json!(if think { "high" } else { "low" }) }
            if has("stream_options") { body["stream_options"] = json!({"include_usage": true}) }
            let r = if think { &self.deep } else { &self.http }.post(format!("{}/chat/completions", self.url));
            let r = if self.key.is_empty() { r } else { r.bearer_auth(&self.key) };
            let Ok(r) = r.json(&body).send() else {
                ticket.ends("error");
                let e = ticket.cut().unwrap_or_else(|| crate::guard::broke(if far { self.id } else { "" }, format!("Нет связи с {who}. Проверьте интернет.")));
                ticket.stopped_by(&e);
                return Err(e);
            };
            let code = r.status().as_u16();
            if r.status().is_success() {
                let size: usize = messages.iter().map(|m| m.content.chars().count()).sum();
                return Ok(Sse { lines: BufReader::new(r), began, first: 0.0, size, done: false, tell: None, speed: None, last: Instant::now(), ticket, cloud: Some(who), thoughts: 0, why: String::new(), gone: gone.clone() });
            }
            let pause = r.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<f64>().ok()).unwrap_or(2.0);
            let said = r.text().unwrap_or_default();
            // Просят подождать пару секунд — подождём сами. Кончились деньги или суточный предел — ждать нечего.
            if code == 429 && again > 0 && pause <= 8.0 && !crate::cloud::spent(&said) {
                again -= 1;
                ticket.again();
                log::info!("{who} занят, повторяю через {pause:.0} с");
                std::thread::sleep(Duration::from_secs_f64(pause.max(1.0) * self.calm));
                continue;
            }
            if [400, 422].contains(&code) {
                let low = said.to_lowercase();
                let named = |w: &str| low.contains(w);
                // Предел больше, чем умеет модель: берём названный в ошибке, а не отказываемся от предела насовсем.
                if max > 4000 && (named("max_tokens") || named("max_completion_tokens")) && is(rx!(r"at most|exceed|too (?:large|high|big)|less than|maximum|up to|range|<="), &low) {
                    max = rx!(r"\d{4,6}").find_iter(&low).flatten().filter_map(|m| m.as_str().parse().ok()).filter(|n| (4000..max).contains(n)).max().unwrap_or(4000);
                    continue;
                }
                let bad = if has("reasoning_effort") && (named("reasoning") || named("effort") || named("thinking")) { Some("reasoning_effort") }
                    else if has("max_completion_tokens") && (named("max_completion_tokens") || named("max_tokens")) { Some("max_completion_tokens") }
                    else if has("max_tokens") && named("max_tokens") { Some("max_tokens") }
                    else if has("stream_options") && named("stream_options") { Some("stream_options") }
                    // Причина другая: убирать наугад нельзя, это запомнилось бы до перезапуска.
                    else { None };
                if let Some(b) = bad {
                    odd.lock().unwrap().push(b);
                    continue;
                }
            }
            ticket.ends("error");
            log::warn!("{who}: ошибка {code}");
            if [400, 404, 415, 422].contains(&code) && messages.iter().any(|m| m.image.is_some()) && (code != 404 || is(rx!(r"image|vision|multimodal"), &said.to_lowercase())) {
                return off(format!("{who} не принял снимок: похоже, модель {} не понимает картинки. Выберите в настройках другую.", self.model));
            }
            return off(crate::cloud::why(code, &said, who));
        }
    }
}

/// Ответ поставщика по мере прихода. Пустые куски — «ещё жду»: по ним видно, что пора проверить, не сказали ли «стоп».
struct Wait {
    rx: Receiver<Result<String, Trouble>>,
    /// ответ больше не нужен
    gone: Arc<AtomicBool>,
    who: &'static str,
    model: String,
    began: Instant,
    last: Instant,
    /// пришло хоть что-нибудь, пусть и размышление
    alive: bool,
    /// пришло слово ответа
    spoke: bool,
    end: bool,
    /// сколько ждать первого признака жизни и первого слова
    first: Duration,
    word: Duration,
}

impl Iterator for Wait {
    type Item = Result<String, Trouble>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.end {
            return None;
        }
        let got = self.rx.recv_timeout(Duration::from_millis(200));
        // Молчит совсем — или размышляет, но до слов никак не дойдёт.
        let silent = matches!(got, Err(RecvTimeoutError::Timeout)) && self.last.elapsed() > self.first;
        let wordless = !self.spoke && self.began.elapsed() > self.word && match &got { Ok(Ok(t)) => t.is_empty(), Ok(Err(_)) => false, Err(e) => *e == RecvTimeoutError::Timeout };
        if silent || wordless {
            self.end = true;
            let sec = self.began.elapsed().as_secs();
            log::warn!("{}: модель {} не ответила за {sec} с, {}", self.who, self.model, if self.spoke { "замолчала посреди ответа" } else if self.alive { "только размышляла" } else { "ни одного знака" });
            return Some(off(if self.spoke {
                format!("{} замолчал посреди ответа. Повторите.", self.who)
            } else if self.alive {
                format!("Модель {} слишком долго размышляет. Повторите или выберите другую.", self.model)
            } else {
                format!("{} не отвечает уже {sec} секунд: похоже, модель {} перегружена. Повторите или выберите другую.", self.who, self.model)
            }));
        }
        match got {
            Ok(p) => {
                (self.alive, self.last) = (true, Instant::now());
                match &p {
                    Ok(t) => self.spoke |= !t.is_empty(),
                    Err(_) => self.end = true,
                }
                Some(p)
            }
            Err(RecvTimeoutError::Timeout) => Some(Ok(String::new())),
            Err(RecvTimeoutError::Disconnected) => {
                self.end = true;
                None
            }
        }
    }
}

impl Drop for Wait {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::SeqCst);
    }
}

struct Sse {
    lines: BufReader<reqwest::blocking::Response>,
    began: Instant,
    first: f64,
    size: usize,
    done: bool,
    tell: Option<Arc<dyn Fn(Speed) + Send + Sync>>,
    speed: Option<Speed>,
    /// когда пришло последнее слово
    last: Instant,
    ticket: requests::Ticket,
    /// имя поставщика в интернете: ему можно подождать, поэтому о размышлении сообщаем
    cloud: Option<&'static str>,
    thoughts: usize,
    /// чем закончился ответ
    why: String,
    /// ответ больше не нужен
    gone: Arc<AtomicBool>,
}

impl Sse {
    /// Числа для монитора из очередного куска ответа.
    fn note(&mut self, v: &Value) {
        let n = |v: &Value| v.as_u64();
        let p = &v["prompt_progress"];
        if p.is_object() {
            let (total, cache, read, ms) = (n(&p["total"]), n(&p["cache"]), n(&p["processed"]), p["time_ms"].as_f64().unwrap_or(0.0));
            self.ticket.edit(|r| {
                (r.prompt, r.reused, r.read) = (total, cache, read);
                r.read_tps = (ms > 0.0).then(|| read.unwrap_or(0).saturating_sub(cache.unwrap_or(0)) as f64 / ms * 1000.0);
            });
        }
        if let Some(s) = &self.speed {
            let (s, cache) = (s.clone(), n(&v["timings"]["cache_n"]));
            self.ticket.edit(|r| {
                (r.prompt, r.written) = (Some(s.prompt), Some(s.written));
                r.reused = cache.or(r.reused);
                r.read_tps = Some(s.read_tps).filter(|x| *x > 0.0);
                r.write_tps = Some(s.write_tps).filter(|x| *x > 0.0 && s.written > 1).or(r.write_tps);
            });
        }
        // Strata и другие серверы присылают только итог; скорость ответа тогда меряется здесь.
        let u = &v["usage"];
        if u.is_object() && self.speed.is_none() {
            let wrote = self.last.duration_since(self.began).as_secs_f64() - self.first;
            self.ticket.edit(|r| {
                (r.prompt, r.written) = (n(&u["prompt_tokens"]), n(&u["completion_tokens"]));
                r.reused = n(&u["prompt_tokens_details"]["cached_tokens"]);
                r.write_tps = r.written.filter(|w| *w > 8 && wrote > 0.05).map(|w| (w - 1) as f64 / wrote);
            });
        }
        let d = &v["choices"][0];
        let has = |k: &str| d["delta"][k].as_str().is_some_and(|t| !t.is_empty());
        let (says, thinks) = (has("content"), has("reasoning_content") || has("reasoning"));
        if says || thinks {
            let first = self.began.elapsed().as_secs_f64();
            self.last = Instant::now();
            self.ticket.edit(|r| {
                r.state = if says { "writing" } else { "thinking" };
                r.first_s.get_or_insert(first);
            });
        }
        if let Some(why) = d["finish_reason"].as_str() {
            self.ticket.ends(if why == "length" { "max" } else { "done" });
        }
    }
}

impl Iterator for Sse {
    type Item = Result<String, Trouble>;
    fn next(&mut self) -> Option<Self::Item> {
        let mut line = String::new();
        while !self.done {
            line.clear();
            match self.lines.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {}
                Err(_) => {
                    self.done = true;
                    self.ticket.ends("error");
                    if let Some(e) = self.ticket.cut() {
                        return Some(Err(e));
                    }
                    return Some(off(match self.cloud {
                        Some(who) => format!("Связь с {who} прервалась посреди ответа. Проверьте интернет и повторите."),
                        None => "Связь с моделью прервалась. Проверьте, что она запущена.".into(),
                    }));
                }
            }
            // Служебные строки «ещё думаю» наружу не выходят, поэтому об отмене спрашиваем на каждой.
            if self.gone.load(Ordering::SeqCst) {
                self.done = true;
                return None;
            }
            let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
            if data == "[DONE]" {
                self.ticket.finished();
                break;
            }
            let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
            if let Some(t) = v["timings"].as_object() {
                let g = |k: &str| t.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                self.speed = Some(Speed { read_tps: g("prompt_per_second"), write_tps: g("predicted_per_second"), prompt: (g("prompt_n") + g("cache_n")) as u64, written: g("predicted_n") as u64, first_s: self.first });
            }
            self.note(&v);
            if let Some(who) = self.cloud.filter(|_| !v["error"].is_null()) {
                self.done = true;
                self.ticket.ends("error");
                log::warn!("{who}: ошибка посреди ответа");
                return Some(off(crate::cloud::why(0, data, who)));
            }
            if let Some(why) = v["choices"][0]["finish_reason"].as_str() {
                self.why = why.into();
            }
            if let Some(text) = v["choices"][0]["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
                if self.first == 0.0 {
                    self.first = self.began.elapsed().as_secs_f64();
                }
                return Some(Ok(text.to_string()));
            }
            let d = &v["choices"][0]["delta"];
            if let Some(t) = d["reasoning_content"].as_str().or(d["reasoning"].as_str()).filter(|t| !t.is_empty() && self.cloud.is_some()) {
                self.thoughts += t.chars().count();
                return Some(Ok(String::new()));
            }
        }
        // Ответ кончился, не начавшись: молча пропустить это нельзя, человек решит, что его не услышали.
        if let Some(who) = self.cloud.filter(|_| !self.done && self.first == 0.0) {
            self.done = true;
            return Some(off(match self.why.as_str() {
                "length" => format!("{who}: модель потратила весь ответ на размышления. Повторите или выберите другую."),
                "sensitive" | "content_filter" => format!("{who} не стал отвечать: сработал его фильтр. Скажите иначе."),
                _ => format!("{who} прислал пустой ответ. Повторите или выберите другую модель."),
            }));
        }
        self.done = true;
        None
    }
}

impl Drop for Sse {
    fn drop(&mut self) {
        if self.first > 0.0 {
            let all = self.began.elapsed().as_secs_f64();
            log::info!("модель: запрос {} знаков, первое слово через {:.1} с, всего {all:.1} с", self.size, self.first);
            if let (Some(tell), Some(mut s)) = (&self.tell, self.speed.take()) {
                s.first_s = self.first;
                tell(s);
            }
        } else if let Some(who) = self.cloud {
            log::warn!("{who}: слов ответа нет, запрос {} знаков, ждали {:.1} с, размышления {} знаков, конец «{}»", self.size, self.began.elapsed().as_secs_f64(), self.thoughts, self.why);
        }
    }
}

// -- Claude --------------------------------------------------------------------------------

pub const CLAUDE: [(&str, &str); 3] =
    [("claude-opus-5-6", "Claude Opus 5.6"), ("claude-sonnet-5-6", "Claude Sonnet 5.6"), ("claude-haiku-5-5", "Claude Haiku 5.5")];

pub fn claude_name(id: &str) -> Option<&'static str> {
    CLAUDE.iter().find(|c| c.0 == id).map(|c| c.1)
}

pub fn claude(url: &str, key: &str, model: &str, messages: &[Msg]) -> Result<Pieces<'static>, Trouble> {
    let pick = |system: bool| messages.iter().filter(move |m| (m.role == "system") == system);
    let body = json!({
        "model": model,
        "max_tokens": 8000,
        "system": pick(true).map(|m| m.content.as_str()).collect::<Vec<_>>().join("\n"),
        "messages": pick(false).map(|m| json!({"role": m.role, "content": m.content})).collect::<Vec<_>>(),
        "output_config": {"effort": "medium"},
        "stream": true,
    });
    let near = url.starts_with("http://127.");
    if !near {
        crate::guard::permit("claude")?;
    }
    let mut ticket = if near { requests::begin(claude_name(model).unwrap_or(model), 8000) } else { requests::begin_to("claude", claude_name(model).unwrap_or(model), 8000, messages) };
    let began = Instant::now();
    ticket.ends("error");
    let r = cloudy("claude", url, 300).post(url).header("x-api-key", key).header("anthropic-version", "2023-06-01").json(&body).send();
    let Ok(r) = r else {
        let e = ticket.cut().unwrap_or_else(|| crate::guard::broke(if near { "" } else { "claude" }, "Нет связи с Claude. Проверьте интернет."));
        ticket.stopped_by(&e);
        return Err(e);
    };
    match r.status().as_u16() {
        200..=299 => {}
        401 => return Err(Trouble::Key("Claude не принял ключ. Замените его.".into())),
        403 => return off("Этому ключу Claude запрещён доступ."),
        429 => return off("Лимит Claude исчерпан. Повторите позже."),
        529 => return off("Claude перегружен. Повторите позже."),
        code => {
            let v: Value = r.json().unwrap_or_default();
            return off(match v["error"]["message"].as_str() {
                Some(m) => format!("Claude ответил ошибкой: {}", cut(m, 160)),
                None => format!("Claude ответил ошибкой {code}."),
            });
        }
    }
    ticket.ends("stopped");
    let mut lines = BufReader::new(r).lines();
    Ok(Box::new(std::iter::from_fn(move || loop {
        let line = match lines.next()? {
            Ok(l) => l,
            Err(_) => {
                ticket.ends("error");
                return Some(Err(ticket.cut().unwrap_or(Trouble::Off("Нет связи с Claude. Проверьте интернет.".into()))));
            }
        };
        let Some(v) = line.strip_prefix("data:").and_then(|d| serde_json::from_str::<Value>(d).ok()) else { continue };
        let n = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0);
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                let u = &v["message"]["usage"];
                ticket.edit(|r| (r.prompt, r.reused) = (Some(n(u, "input_tokens") + n(u, "cache_creation_input_tokens") + n(u, "cache_read_input_tokens")), Some(n(u, "cache_read_input_tokens"))));
            }
            "message_delta" => ticket.edit(|r| r.written = v["usage"]["output_tokens"].as_u64().or(r.written)),
            "message_stop" => ticket.ends("done"),
            _ => {}
        }
        if v["type"] == "content_block_delta" && v["delta"]["type"] == "text_delta" {
            ticket.edit(|r| {
                r.state = "writing";
                r.first_s.get_or_insert(began.elapsed().as_secs_f64());
            });
            return Some(Ok(v["delta"]["text"].as_str().unwrap_or("").into()));
        }
        if v["type"] == "error" {
            ticket.ends("error");
            return Some(off("Claude прервал ответ. Повторите позже."));
        }
    })))
}
