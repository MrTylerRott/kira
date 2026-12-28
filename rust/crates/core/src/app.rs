//! Программа целиком, без окна: окно только показывает `state` и присылает команды в `call`.

use crate::brains::Brains;
use crate::catalog::{self, Build, Entry, Hub};
use crate::cloud::{self, Cloud};
use crate::chatgpt;
use crate::config::{self, Config, VOICES, VOICES_EN};
use crate::core::{Assistant, View, Voice};
use crate::download::{self, Stop};
use crate::engine::{Engine, State as RunState, Want};
use crate::extras::{self, owner, remind, sight, Extras};
use crate::guard::center::Guard;
use crate::guard::data::{of, Tag};
use crate::estimate::{self, Hardware, Place, CONTEXTS};
use crate::gguf::Profile;
use crate::library::{Library, Local};
use crate::light::{Is, Light, CTX, FILE, SUBDIR};
use crate::llm::{msg, Llm, Msg, Speed, CLAUDE, NOT_LOADED};
use crate::models;
use crate::monitor::{ram_speed, Monitor, Sensors};
use crate::ru::norm;
use crate::screen::Desktop;
use crate::speech::{self, Ears, Hearing, Listener, Recognizer, Speaker, Synth};
use crate::strata::Strata;
use crate::switch::{self, Ask, Choice, Found, To};
use crate::window::{Caption, How, Own};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Уведомление системы: заголовок и текст.
pub type Notify = Arc<dyn Fn(&str, &str) + Send + Sync>;
pub type Hotkey = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;
/// То, что даёт операционная система и окно.
pub struct Host {
    pub desktop: Arc<dyn Desktop>,
    pub sensors: Box<dyn FnOnce() -> Box<dyn Sensors> + Send>,
    /// зашифровать и прочитать ключ Claude
    pub seal: cloud::Seal,
    pub unseal: cloud::Seal,
    /// готовый движок для проверок; в программе скачивается сам
    pub engine: Option<PathBuf>,
    /// без микрофона и голоса — для проверок
    pub quiet: bool,
    pub changed: Arc<dyn Fn() + Send + Sync>,
    /// уведомление системы: заголовок и текст
    pub notify: Notify,
    /// занять сочетание клавиш аварийной остановки во всей системе; пустая строка — освободить
    pub hotkey: Hotkey,
    /// собственное окно: показать, спрятать, узнать, видно ли его
    pub frame: Arc<dyn Fn(Own) -> bool + Send + Sync>,
}

#[derive(Clone, Serialize)]
struct Line {
    who: &'static str,
    text: String,
    at: u64,
    /// файлы, из которых взят ответ
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<PathBuf>,
}

#[derive(Default)]
struct Shown {
    status: String,
    state: String,
    ask: Option<String>,
    /// команда, о которой спрашивают
    detail: String,
    /// кнопка-подсказка: что сделать, чтобы всё заработало
    offer: Option<(String, String)>,
    lines: Vec<Line>,
    files: Vec<PathBuf>,
}

struct Panel {
    s: Mutex<Shown>,
    /// ответ, показанный текстом поверх окон
    note: Mutex<Option<Caption>>,
    rev: AtomicU64,
    changed: Arc<dyn Fn() + Send + Sync>,
}

impl Panel {
    fn edit(&self, f: impl FnOnce(&mut Shown)) {
        f(&mut self.s.lock().unwrap());
        self.touch();
    }
    fn touch(&self) {
        self.rev.fetch_add(1, Ordering::SeqCst);
        (self.changed)();
    }
    fn line(&self, who: &'static str, text: &str) {
        self.edit(|s| {
            let files = if who == "kira" { std::mem::take(&mut s.files) } else { vec![] };
            s.lines.push(Line { who, text: text.into(), at: now(), files });
            let extra = s.lines.len().saturating_sub(200);
            s.lines.drain(..extra);
        });
    }
    fn offer(&self, text: &str, act: &str) {
        self.edit(|s| s.offer = Some((text.into(), act.into())));
    }
    fn no_offer(&self) {
        self.edit(|s| s.offer = None);
    }
}

impl View for Panel {
    fn status(&self, text: &str, state: &str) {
        self.edit(|s| (s.status, s.state) = (text.into(), state.into()));
    }
    fn heard(&self, text: &str) {
        *self.note.lock().unwrap() = None;
        self.line("me", text);
    }
    fn answer(&self, text: &str) {
        self.line("kira", text);
    }
    fn caption(&self, text: &str) {
        let id = self.rev.load(Ordering::SeqCst) + 1;
        *self.note.lock().unwrap() = (!text.trim().is_empty()).then(|| Caption::new(id, text, Instant::now()));
        self.touch();
    }
    fn clear(&self) {
        self.edit(|s| {
            s.lines.clear();
            s.files.clear();
        });
    }
    fn files(&self, paths: &[PathBuf]) {
        self.s.lock().unwrap().files = paths.to_vec();
    }
    fn detail(&self, text: &str) {
        self.edit(|s| s.detail = text.into());
    }
    fn ask(&self, q: Option<&str>) {
        self.edit(|s| {
            s.ask = q.map(String::from);
            if q.is_some() {
                (s.status, s.state) = ("Подтвердите".into(), "ask".into());
            }
        });
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Clone, Serialize)]
struct Job {
    id: u64,
    repo: String,
    title: String,
    quant: String,
    path: PathBuf,
    size: u64,
    got: u64,
    /// байт/с
    speed: f64,
    /// run | pause | check | done | fail
    state: &'static str,
    why: String,
    #[serde(skip)]
    rev: String,
    #[serde(skip)]
    build: Build,
    #[serde(skip)]
    stop: Arc<AtomicBool>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Seen {
    ctx: u32,
    read: f64,
    write: f64,
    /// сколько токенов было в контексте
    fill: u64,
    at: u64,
    /// целиком на карте: такие замеры уточняют оценку и других моделей
    gpu: bool,
}

/// Что программа запоминает о моделях между запусками.
#[derive(Default, Serialize, Deserialize)]
struct Memo {
    #[serde(default)]
    ctx: HashMap<String, u32>,
    #[serde(default)]
    seen: HashMap<String, Seen>,
    #[serde(default)]
    ram_speed: f64,
    /// для какого процессора и объёма памяти мерили
    #[serde(default)]
    pc: String,
}

#[derive(Default)]
struct Talk {
    log: Vec<Msg>,
    busy: bool,
    model: String,
    why: String,
    speed: Option<Speed>,
}

#[derive(Default)]
struct Sound {
    speaker: Option<Arc<Speaker>>,
    synth: Option<Arc<Synth>>,
    mic: Option<Arc<Listener>>,
    rec: Option<Arc<Recognizer>>,
}

#[derive(Clone, Default, Serialize)]
struct Row {
    what: String,
    ok: bool,
    note: String,
}

pub struct App {
    pub guard: Arc<Guard>,
    notify: Notify,
    hotkey: Hotkey,
    /// микрофон выключила защита: она же его и вернёт
    hushed: AtomicBool,
    pub cfg: Arc<RwLock<Config>>,
    host_seal: cloud::Seal,
    desktop: Arc<dyn Desktop>,
    panel: Arc<Panel>,
    pub monitor: Monitor,
    pub engine: Arc<Engine>,
    light: Arc<Light>,
    strata: Arc<Strata>,
    brains: Arc<Brains>,
    cloud: Arc<Cloud>,
    pub me: Arc<Assistant>,
    library: Arc<Library>,
    found: Mutex<Vec<Local>>,
    scanning: AtomicBool,
    hub: Hub,
    jobs: Mutex<Vec<Job>>,
    ids: AtomicU64,
    memo: Mutex<Memo>,
    talk: Mutex<Talk>,
    talk_stop: AtomicBool,
    sound: Mutex<Sound>,
    muted: AtomicBool,
    /// английский голос уже скачивается
    fetching: AtomicBool,
    /// Когда английский голос не скачался сам: повторять при каждой фразе незачем.
    missed: Mutex<Option<Instant>>,
    /// в окошке ответа — образец из настроек
    trying: AtomicBool,
    loading: Mutex<()>,
    told: Mutex<String>,
    checks: Mutex<(bool, Vec<Row>)>,
    hw: RwLock<Hardware>,
    quiet: bool,
    dir_hint: Mutex<String>,
    /// что вернуть после игры: модели на диске и модель Strata
    after_game: Mutex<(Vec<(PathBuf, u32)>, Option<String>)>,
    /// ход записи голоса, словами
    lesson: Mutex<String>,
    /// Микрофоны: список, тот, что по умолчанию, и когда спрашивали. Windows собирает его до нескольких секунд.
    /// растёт, когда меняются списки в настройках: окно их перечитывает
    lists: AtomicU64,
    /// английский голос просили послушать: о неудаче скачивания говорим прямо
    wish_en: AtomicBool,
    /// просьба окну рассказать, что в нём написано: номер и ответ
    look: (AtomicU64, Mutex<Option<(u64, String)>>),
    /// какую часть раздела защиты открыть
    page_ask: Mutex<String>,
    /// раздел, открытый в окне
    page: Mutex<String>,
    mics: Mutex<(Vec<String>, Option<String>, Option<Instant>)>,
}

#[path = "app_guard.rs"]
mod guarding;

/// Голос до запуска озвучки: молчит.
struct Later(Mutex<Option<Arc<Speaker>>>);
impl Voice for Later {
    fn say(&self, t: &str) {
        if let Some(s) = &*self.0.lock().unwrap() {
            s.say(t)
        }
    }
    fn tongue(&self, english: bool) {
        if let Some(s) = &*self.0.lock().unwrap() {
            s.tongue(english)
        }
    }
    fn hush(&self) {
        if let Some(s) = &*self.0.lock().unwrap() {
            s.hush()
        }
    }
    fn busy(&self) -> bool {
        self.0.lock().unwrap().as_ref().is_some_and(|s| s.busy())
    }
    fn chime(&self) {
        if let Some(s) = &*self.0.lock().unwrap() {
            s.chime()
        }
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(f).expect("поток");
}

impl App {
    pub fn start(cfg: Config, host: Host) -> Arc<App> {
        let home = cfg.home.clone();
        let panel = Arc::new(Panel { s: Default::default(), note: Default::default(), rev: AtomicU64::new(1), changed: host.changed.clone() });
        // Дверь ставим раньше всех, кто мог бы выйти в сеть.
        let guard = Guard::open(&home);
        let monitor = Monitor::start(host.sensors);
        let engine = Engine::new(home.clone(), host.engine);
        let library = Arc::new(Library::new(&home));
        let shared = Arc::new(RwLock::new(cfg.clone()));
        let strata = Arc::new(Strata::default());
        // Оценка железа нужна и модели для команд, а программа ещё не собрана: отдаём через общую ячейку.
        let cell: Arc<Mutex<std::sync::Weak<App>>> = Arc::new(Mutex::new(std::sync::Weak::new()));
        let (lib, c1) = (library.clone(), cell.clone());
        let look = Arc::new(move |p: &Path| lib.one(p).filter(|l| l.error.is_empty()).map(|l| l.profile));
        let hardware = Arc::new(move || c1.lock().unwrap().upgrade().map(|a| a.hardware()).unwrap_or_default());
        let mut light = Light::new(shared.clone(), engine.clone(), look, hardware);
        let s2 = strata.clone();
        light.ask_strata = Arc::new(move || s2.seen().or_else(|| s2.state(false).ok()).map(|s| s.folder).unwrap_or_default());
        let light = Arc::new(light);
        let brains = Brains::new(shared.clone(), Arc::new(Llm::new(&cfg)), strata.clone(), light.clone(), (host.seal, host.unseal));
        let sealed = std::fs::read(home.join("claude.key")).ok();
        *brains.key.lock().unwrap() = sealed.and_then(|b| (host.unseal)("claude", &b).ok()).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
        let cloud = Arc::new(Cloud::open(&home, host.seal, host.unseal));
        let c2 = cloud.clone();
        *brains.links.lock().unwrap() = Arc::new(move |id| c2.llm(id));
        let (notify, hotkey) = (host.notify, host.hotkey);
        let voice = Arc::new(Later(Mutex::new(None)));
        let me = Assistant::new(shared.clone(), host.desktop.clone(), voice.clone(), panel.clone(), brains.clone());
        *me.frame.lock().unwrap() = host.frame;
        host.desktop.mouse_stops(cfg.mouse_stops);
        let memo = std::fs::read(home.join("models.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let app = Arc::new(App {
            guard, notify, hotkey, hushed: AtomicBool::new(false), cfg: shared, host_seal: host.seal, desktop: host.desktop, panel, monitor, engine, light, strata, brains, cloud, me, library, found: Default::default(), scanning: AtomicBool::new(false), hub: Hub::default(),
            jobs: Default::default(), ids: AtomicU64::new(1), memo: Mutex::new(memo), talk: Default::default(), talk_stop: AtomicBool::new(false), sound: Default::default(), missed: Mutex::new(None), muted: AtomicBool::new(false), fetching: AtomicBool::new(false), trying: AtomicBool::new(false),
            loading: Mutex::new(()), told: Default::default(), checks: Default::default(), hw: Default::default(), quiet: host.quiet, dir_hint: Default::default(), after_game: Default::default(), lesson: Default::default(), mics: Default::default(), lists: AtomicU64::new(0), wish_en: Default::default(), look: (AtomicU64::new(0), Mutex::new(None)), page: Mutex::new("kira".into()), page_ask: Default::default(),
        });
        *cell.lock().unwrap() = Arc::downgrade(&app);
        app.wire();
        app.wire_guard();
        let a = app.clone();
        spawn("boot", move || a.boot(voice));
        app
    }

    fn wire(self: &Arc<Self>) {
        let w = || Arc::downgrade(self);
        let a = w();
        *self.engine.on_change.lock().unwrap() = Some(Arc::new(move || if let Some(a) = a.upgrade() { a.panel.touch() }));
        let a = w();
        *self.engine.on_speed.lock().unwrap() = Some(Arc::new(move |p, ctx, s| if let Some(a) = a.upgrade() { a.learn(p, ctx, s) }));
        let a = w();
        *self.me.on_name.lock().unwrap() = Arc::new(move |n| if let Some(a) = a.upgrade() { let _ = a.set("name", &json!(n)); });
        let a = w();
        *self.brains.on_key.lock().unwrap() = Arc::new(move || if let Some(a) = a.upgrade() { a.panel.offer("Добавить ключ Claude", "key") });
        let a = w();
        *self.light.warm.lock().unwrap() = Arc::new(move || a.upgrade().map(|a| vec![msg("system", a.me.agent.rules(a.brains.has_hard())), msg("user", "Привет")]).unwrap_or_default());
        let a = w();
        self.brains.cli.on_halt(Arc::new(move || a.upgrade().is_some_and(|a| a.me.busy() && a.me.halted().is_some())));
        let a = w();
        *self.me.agent.who.lock().unwrap() = Arc::new(move || a.upgrade().map(|a| a.who()).unwrap_or_default());
        let a = w();
        *self.me.about.lock().unwrap() = Arc::new(move || a.upgrade().map(|a| a.about()).unwrap_or_default());
        let a = w();
        *self.me.glance.lock().unwrap() = Arc::new(move || a.upgrade().and_then(|a| a.glance(Duration::from_secs(4))));
        let a = w();
        *self.me.agent.near.lock().unwrap() = Arc::new(move |opened| a.upgrade().map(|a| a.near(opened)).unwrap_or_default());
        let a = w();
        *self.me.on_model.lock().unwrap() = Arc::new(move |ask| a.upgrade()?.switch(ask));
        let a = w();
        *self.me.on_how.lock().unwrap() = Arc::new(move |h| a.upgrade().map(|a| a.answer_how(h)).unwrap_or_default());
        let a = w();
        *self.me.on_tongue.lock().unwrap() = Arc::new(move |l| if let Some(a) = a.upgrade() {
            if let Err(e) = a.set("talk_lang", &json!(l)) {
                log::warn!("язык разговора: {e}");
            }
        });
        let a = w();
        let news: Arc<dyn Fn() + Send + Sync> = Arc::new(move || if let Some(a) = a.upgrade() {
            a.lists.fetch_add(1, Ordering::SeqCst);
            a.told.lock().unwrap().clear();
            a.panel.touch();
        });
        *self.brains.cli.chatgpt.on_change.lock().unwrap() = news.clone();
        *self.brains.cli.helper.on_change.lock().unwrap() = news;
        let x = self.extras();
        let a = w();
        *x.on_change.lock().unwrap() = Arc::new(move || if let Some(a) = a.upgrade() { a.panel.touch() });
        let a = w();
        *x.on_game.lock().unwrap() = Arc::new(move |on| if let Some(a) = a.upgrade() { a.rest(on) });
        let a = w();
        *x.turn_on.lock().unwrap() = Arc::new(move |id| a.upgrade().ok_or("Программа закрывается.")?.turn_extra(id, true));
        let a = w();
        *x.on_refuse.lock().unwrap() = Arc::new(move |id| if let Some(a) = a.upgrade() {
            a.cfg.write().unwrap().declined.push(id.into());
            let all = a.cfg.read().unwrap().declined.clone();
            a.save("extra", "declined", toml_edit::Value::Array(all.into_iter().collect()));
        });
        let a = w();
        *x.on_cloud.lock().unwrap() = Arc::new(move |id| if let Some(a) = a.upgrade() {
            a.cfg.write().unwrap().cloud.push(id.into());
            let all = a.cfg.read().unwrap().cloud.clone();
            a.save("extra", "cloud", toml_edit::Value::Array(all.into_iter().collect()));
        });
        let a = w();
        *self.me.talking.lock().unwrap() = Arc::new(move || a.upgrade().and_then(|a| a.sound.lock().unwrap().mic.clone()).is_some_and(|m| m.talking()));
    }

    /// Кто выполняет обычные просьбы: имя и где работает.
    fn engine_name(&self) -> (String, &'static str) {
        if let Some(n) = self.brains.away() {
            return (n, if self.brains.by_cli().is_some() { "по подписке, через интернет" } else { "через интернет" });
        }
        let on = |p: Option<Place>| match p { Some(Place::Gpu) => "на видеокарте этого компьютера", Some(Place::Mixed) => "на видеокарте и процессоре этого компьютера", _ => "на процессоре этого компьютера" };
        let slots = self.engine.slots();
        if self.brains.light_on() {
            let place = self.light.file().ok().and_then(|f| slots.iter().find(|s| s.path == f).and_then(|s| s.place));
            return (crate::me::plain(&self.light.name()), on(place));
        }
        if self.brains.big.load(Ordering::SeqCst) {
            let id = self.strata.seen().and_then(|s| s.loaded.first().map(|l| s.models.iter().find(|m| m.id == l.1).map_or(l.1.clone(), |m| m.name.clone())));
            return (crate::me::plain(&id.unwrap_or_else(|| "модель, загруженная в Strata".into())), "в программе Strata на этом компьютере");
        }
        match slots.iter().find(|s| s.state == RunState::Ready) {
            Some(s) => (crate::me::plain(&s.name), on(s.place)),
            None => (String::new(), ""),
        }
    }
    /// Строка в правилах: модель сама не знает, как её зовут, и берёт чужое название с экрана.
    fn who(&self) -> String {
        let name = self.cfg.read().unwrap().name.clone();
        // Модель для команд читает правила ещё при запуске: имя берём из настроек, чтобы потом они не изменились.
        let own = self.brains.away().is_none() && self.cfg.read().unwrap().light == "on";
        let (model, place) = if own { (crate::me::plain(&self.light.name()), "") } else { self.engine_name() };
        let model = if model.is_empty() { "без имени".into() } else { model };
        let away = if place.contains("интернет") { "через интернет" } else { "на этом компьютере" };
        format!("\nТебя зовут {name}, ты программа «Кира» для этого компьютера. Твои ответы пишет модель {model}, она работает {away}. Названия других программ, помощников и моделей, которые видны на экране, к тебе не относятся. Своё окно ты открываешь командой open \"{name}\". Другую модель тебе включают словами «переключись на …», сама ты её не меняешь.\n")
    }
    fn about(&self) -> String {
        let name = self.cfg.read().unwrap().name.clone();
        let (model, place) = self.engine_name();
        if model.is_empty() {
            return format!("Я {name}, голосовой помощник на вашем компьютере. Модель сейчас не запущена, работают только быстрые команды.");
        }
        let hard = if self.brains.has_hard() { let h = self.brains.hard_name(); if h == "размышление" { String::new() } else { format!(" Трудные задачи решает {}.", crate::me::plain(&h)) } } else { String::new() };
        format!("Я {name}, голосовой помощник на вашем компьютере. Сейчас мне отвечает модель {model}, она работает {place}.{hard}")
    }
    /// Попросить окно прислать свой текст.
    fn glance(&self, limit: Duration) -> Option<String> {
        let n = self.look.0.fetch_add(1, Ordering::SeqCst) + 1;
        self.panel.touch();
        let end = Instant::now() + limit;
        while Instant::now() < end {
            if let Some((_, t)) = self.look.1.lock().unwrap().take_if(|x| x.0 == n) {
                return Some(t);
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        None
    }

    /// Сообщение самой программы, а не ответ на просьбу: на языке окна.
    fn tell(&self, text: &str) {
        self.panel.answer(&self.ui(text));
    }
    pub fn ui(&self, text: &str) -> String {
        if self.cfg.read().unwrap().ui_lang == "en" { crate::lang::en(text) } else { text.into() }
    }

    fn ready_text(&self) -> String {
        format!("Скажите «{}»", self.cfg.read().unwrap().name)
    }
    fn idle(&self) {
        if !self.me.busy() {
            self.panel.status(&self.ready_text(), "idle");
        }
    }

    fn boot(self: Arc<Self>, voice: Arc<Later>) {
        self.panel.status("Запускаюсь", "busy");
        self.measure();
        let a = self.clone();
        spawn("scan", move || a.scan());
        let a = self.clone();
        spawn("models", move || a.watch());
        let a = self.clone();
        spawn("extras", move || a.tend_extras());
        if !self.quiet {
            if let Err(e) = self.boot_sound(&voice) {
                log::error!("речь не запустилась: {e}");
                self.tell(&format!("Голос и микрофон не запустились. {e}"));
                self.panel.offer("Повторить запуск голоса", "sound");
                self.panel.status("Без голоса: пишите в строку", "error");
                *self.dir_hint.lock().unwrap() = String::new();
                return;
            }
        }
        self.idle();
    }

    fn boot_sound(self: &Arc<Self>, voice: &Arc<Later>) -> Result<(), String> {
        let c = self.cfg.read().unwrap().clone();
        let home = c.speech_home();
        // Новый голос докачивается, пока помощник уже работает с прежним.
        let spare = models::spare(&home).filter(|_| !models::have(&home, &c.voice));
        let (later, first) = (spare.is_some(), spare.unwrap_or(&c.voice));
        let report = |t: &str| self.panel.status(t, "busy");
        // Живой голос не скачался — слушать и отвечать всё равно нужно: берём запасной, он в другом хранилище.
        let (root, first) = match models::ensure(&home, first, &report) {
            Ok(r) => (r, first),
            Err(e) if config::alive(first) => {
                log::warn!("живой голос не скачался: {e}");
                self.tell(&format!("Живой голос пока не скачался, говорю запасным. {e}"));
                (models::ensure(&home, "f1", &report)?, "f1")
            }
            Err(e) => return Err(e),
        };
        self.panel.status("Загружаю модели речи", "busy");
        let (r1, r2, r3) = (root.clone(), root.clone(), first.to_string());
        // Распознавание и голос грузятся одновременно: так запуск вдвое короче.
        let rec = std::thread::spawn(move || Recognizer::new(&r1));
        let synth = std::thread::spawn(move || Synth::new(&r2, c.speed, &r3));
        let hearing = Hearing::new(&root)?;
        let rec = Arc::new(rec.join().map_err(|_| "Распознавание речи не запустилось.")??);
        rec.expect(&c.name);
        let synth = Arc::new(synth.join().map_err(|_| "Голос не запустился.")??);
        let speaker = Speaker::new(c.speak.then(|| synth.clone()));
        let me = self.me.clone();
        *speaker.on_silent.lock().unwrap() = Arc::new(move || me.spoke());
        let a = Arc::downgrade(self);
        *speaker.on_english.lock().unwrap() = Arc::new(move |text: &str| {
            let a = a.upgrade()?;
            // Сам голос скачивается, когда разговор идёт по-английски или по-английски сказана целая фраза, а не ради названия в русской.
            let again = a.missed.lock().unwrap().is_none_or(|t| t.elapsed() > Duration::from_secs(1800));
            a.english_voice(again && (a.me.english() || text.split_whitespace().count() >= 5))
        });
        *voice.0.lock().unwrap() = Some(speaker.clone());
        self.me.speak_in(self.me.english());
        let (m1, m2) = (self.me.clone(), self.me.clone());
        let a = Arc::downgrade(self);
        let ears = Ears {
            on_text: Box::new(move |t, ago| m1.hear(t, ago)),
            on_over: Box::new(move |t, spoken| m2.over(t, spoken)),
            on_state: Box::new(move |t| {
                if let Some(a) = a.upgrade() {
                    a.tell(t);
                    if t.contains("недоступен") { a.panel.status(t, "error") } else { a.idle() }
                }
            }),
        };
        let mic = Listener::new(rec.clone(), speaker.clone(), &c.microphone, ears);
        mic.muted.store(self.muted.load(Ordering::SeqCst), Ordering::SeqCst);
        mic.start(hearing);
        self.look_at_mics();
        *self.sound.lock().unwrap() = Sound { speaker: Some(speaker), synth: Some(synth), mic: Some(mic), rec: Some(rec) };
        if c.has("owner") {
            let a = self.clone();
            spawn("owner", move || a.know_owner());
        }
        if later {
            let (a, v) = (self.clone(), c.voice);
            spawn("voice", move || a.change_voice(&v, false));
        }
        Ok(())
    }

    // -- железо и оценки --------------------------------------------------------------------

    fn measure(&self) {
        let s = self.monitor.first();
        let pc = format!("{} · {} ГБ", s.cpu_name, s.ram >> 30);
        let mut m = self.memo.lock().unwrap();
        if m.pc != pc || m.ram_speed <= 0.0 {
            m.ram_speed = ram_speed(s.cores);
            m.pc = pc;
        }
        drop(m);
        self.save_memo();
        let gpu = s.gpus.first().map(|g| g.name.clone()).unwrap_or_default();
        log::info!("компьютер: {}, ядер {}, ОЗУ {} ГБ, видеокарта «{gpu}», замеры: {:?}", s.cpu_name, s.cores, s.ram >> 30, estimate::card(&gpu));
        self.hardware();
    }

    fn save_memo(&self) {
        let path = self.cfg.read().unwrap().home.join("models.json");
        let tmp = path.with_extension("tmp");
        let b = serde_json::to_vec_pretty(&*self.memo.lock().unwrap()).unwrap_or_default();
        if let Err(e) = std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, &path)) {
            log::warn!("замеры не сохранились: {e}");
        }
    }

    /// Во сколько раз эта карта быстрее или медленнее оценки: по настоящим ответам.
    fn correction(&self) -> Option<f64> {
        let base = self.hw.read().unwrap().clone();
        let found = self.found.lock().unwrap().clone();
        let memo = self.memo.lock().unwrap();
        let mut k: Vec<f64> = memo.seen.iter().filter(|(_, s)| s.gpu && s.write > 0.0).filter_map(|(f, s)| {
            let l = found.iter().find(|l| key(&l.path) == *f)?;
            let free = Hardware { vram: 1e15, vram_free: 1e15, ..raw(&base) };
            let p = estimate::plan(&l.profile, &free, s.ctx);
            (p.write.is_finite() && p.write > 0.0).then(|| s.write / p.write)
        }).collect();
        k.sort_by(f64::total_cmp);
        (!k.is_empty()).then(|| k[k.len() / 2].clamp(0.25, 3.0))
    }

    pub fn hardware(&self) -> Hardware {
        let (s, _) = self.monitor.look();
        let g = s.gpus.first().cloned().unwrap_or_default();
        let memo = self.memo.lock().unwrap().ram_speed;
        let (read, write, source) = estimate::card(&g.name).map(|c| (c.0, c.1, c.2.to_string())).unwrap_or((0.0, 0.0, "нет данных".into()));
        // Модель, которую выгрузят перед запуском другой, место не занимает.
        let ours: f64 = self.engine.slots().iter().filter(|x| x.state == RunState::Ready && !self.is_light(&x.path)).filter_map(|x| self.library.one(&x.path).map(|l| (l, x.ctx, x.layers))).map(|(l, ctx, layers)| {
            let free = Hardware { vram: 1e15, vram_free: 1e15, ..Default::default() };
            let share = layers.map_or(0.0, |(a, b)| a as f64 / b.max(1) as f64);
            estimate::plan(&l.profile, &free, ctx).vram * share
        }).sum();
        let used = g.used.unwrap_or(0) as f64;
        let hw = Hardware {
            gpu: g.name, vram: g.vram as f64, vram_free: (g.vram as f64 - (used - ours).max(0.0)).max(0.0), gpu_read: read, gpu_write: write, gpu_source: source,
            ram: s.ram as f64, ram_free: s.ram.saturating_sub(s.ram_used) as f64, ram_speed: memo, cpu: s.cpu_name, cores: s.cores,
        };
        let hw = if hw.gpu.starts_with("Apple") { estimate::shared(hw) } else { hw };
        *self.hw.write().unwrap() = hw.clone();
        hw
    }

    /// Железо с поправкой по настоящим замерам.
    fn tuned(&self) -> (Hardware, bool) {
        let mut hw = self.hardware();
        match self.correction() {
            Some(k) => {
                hw.gpu_write *= k;
                (hw, true)
            }
            None => (hw, false),
        }
    }

    fn learn(&self, path: &Path, ctx: u32, s: Speed) {
        self.engine.note_speed(path, s.clone());
        if s.written < 24 || s.write_tps <= 0.0 {
            return; // короткий ответ меряется неточно
        }
        let gpu = self.engine.slot(path).is_some_and(|x| x.place == Some(Place::Gpu));
        self.memo.lock().unwrap().seen.insert(key(path), Seen { ctx, read: s.read_tps, write: s.write_tps, fill: s.prompt, at: now(), gpu });
        log::info!("замер {}: читает {:.0}, пишет {:.1} токенов/с, в контексте {}", key(path), s.read_tps, s.write_tps, s.prompt);
        self.save_memo();
    }

    /// Оценка модели при разных контекстах.
    fn forecast(&self, p: &Profile, hw: &Hardware, ctx: u32, file: Option<&str>) -> Value {
        let now = estimate::plan(p, hw, ctx);
        let top = if p.ctx_max > 0 { p.ctx_max } else { u32::MAX };
        let mut list: Vec<u32> = CONTEXTS.iter().copied().filter(|c| *c <= top).collect();
        if top != u32::MAX && !list.contains(&top) {
            list.push(top);
        }
        let seen = file.and_then(|f| self.memo.lock().unwrap().seen.get(f).cloned());
        json!({"now": now, "best": estimate::best_context(p, hw), "top": p.ctx_max, "seen": seen, "by": list.iter().map(|c| estimate::plan(p, hw, *c)).collect::<Vec<_>>()})
    }

    // -- модели на диске --------------------------------------------------------------------

    fn folders(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = vec![];
        let c = self.cfg.read().unwrap().clone();
        if let Ok(b) = self.light.base() {
            out.push(b);
        }
        out.extend(c.folders.iter().map(PathBuf::from));
        if let Some(d) = Path::new(&c.light_file).parent().filter(|d| !d.as_os_str().is_empty()) {
            out.push(d.into());
        }
        // Вложенные папки уже входят в свои верхние.
        let all = out.clone();
        let mut seen = vec![];
        out.retain(|p| !all.iter().any(|q| q != p && p.starts_with(q)) && !seen.contains(p) && { seen.push(p.clone()); true });
        out
    }

    fn scan(&self) {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return;
        }
        let list = self.library.scan(&self.folders());
        log::info!("моделей на диске: {}", list.len());
        *self.found.lock().unwrap() = list;
        self.scanning.store(false, Ordering::SeqCst);
        self.panel.touch();
    }

    fn is_light(&self, path: &Path) -> bool {
        self.light.file().is_ok_and(|f| f == path)
    }

    fn context_for(&self, l: &Local) -> u32 {
        let c = self.memo.lock().unwrap().ctx.get(&key(&l.path)).copied();
        c.unwrap_or_else(|| catalog::start_context(&l.profile, &self.hw.read().unwrap(), self.cfg.read().unwrap().context))
    }

    /// Модель на диске, которую знает программа: другие пути окно запускать не может.
    fn known(&self, path: &str) -> Result<Local, String> {
        let p = PathBuf::from(path);
        self.found.lock().unwrap().iter().find(|l| l.path == p).cloned().ok_or_else(|| "Этого файла больше нет. Обновите список.".into())
    }

    fn launch(self: &Arc<Self>, path: &str, ctx: u32) -> Result<(), String> {
        let l = self.known(path)?;
        if !l.error.is_empty() {
            return Err(l.error);
        }
        if l.profile.foreign {
            return Err("Этот файл сделан для Ollama, напрямую он не запустится. Нажмите «Подготовить».".into());
        }
        if self.is_light(&l.path) {
            self.light.stop(Is::New, "", true);
            self.save("model", "light", "on");
            self.cfg.write().unwrap().light = "on".into();
            self.told.lock().unwrap().clear();
            return Ok(());
        }
        let top = if l.profile.ctx_max > 0 { l.profile.ctx_max } else { 1 << 20 };
        let ctx = ctx.clamp(1024, top.max(1024));
        self.memo.lock().unwrap().ctx.insert(key(&l.path), ctx);
        self.save_memo();
        self.extras().resting.store(false, Ordering::SeqCst); // модель просят прямо сейчас
        let a = self.clone();
        spawn("run", move || {
            // Как и Strata: новая большая модель занимает место прежней. Модель для команд остаётся.
            for s in a.engine.slots() {
                if s.path != l.path && !a.is_light(&s.path) {
                    a.engine.stop(&s.path);
                }
            }
            let hw = a.hardware();
            match a.engine.start(&l.path, &l.profile, &hw, ctx, Want::Any, &[]) {
                Ok(_) => a.tell(&format!("Модель {} запущена.", l.name)),
                Err(e) => a.tell(&format!("Модель {} не запустилась. {e}", l.name)),
            }
            a.told.lock().unwrap().clear();
        });
        Ok(())
    }

    // -- модель для команд и Strata ----------------------------------------------------------

    /// Ждать модели и сообщать, когда они появились или пропали: перезапускать программу не нужно.
    fn watch(self: Arc<Self>) {
        self.brains.cli.helper.tend();
        loop {
            self.tend_subs();
            self.guard.state.set_local(self.brains.has_local());
            self.sync_links();
            let now = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.look_at_models())).unwrap_or_default();
            {
                let mut told = self.told.lock().unwrap();
                if *told != now && !now.is_empty() && !self.me.busy() {
                    log::info!("{now}");
                    *told = now.clone();
                    drop(told);
                    self.suggest(&now);
                    self.panel.touch();
                }
            }
            for _ in 0..if now.starts_with("Готов") { 40 } else { 16 } {
                std::thread::sleep(Duration::from_millis(250));
                if self.engine.closing() {
                    return;
                }
                if self.told.lock().unwrap().is_empty() {
                    break; // просили посмотреть заново
                }
            }
        }
    }

    /// Узнать, выполнен ли вход в подписки.
    fn tend_subs(self: &Arc<Self>) {
        if self.brains.cli.chatgpt.due() {
            self.brains.cli.chatgpt.look();
        }
        if self.brains.cli.helper.due() {
            self.brains.cli.helper.look();
        }
    }
    /// Войти в подписку: страница откроется в браузере.
    fn sub_login(&self, who: &str) -> Result<(), String> {
        if who == "claude" {
            self.brains.cli.helper.login();
            return Ok(());
        }
        let url = self.brains.cli.chatgpt.login()?;
        self.desktop.open_url(&url).map_err(|e| {
            self.brains.cli.chatgpt.stop_login();
            format!("Не получилось открыть страницу: {e}")
        })
    }

    fn look_at_models(self: &Arc<Self>) -> String {
        if let Some(m) = self.brains.by_cli() {
            let name = crate::cli::name(&m).unwrap_or_default();
            if !self.brains.cli.have(&m) {
                let why = if chatgpt::mine(&m).is_some() { self.brains.cli.chatgpt.seen().why } else { self.brains.cli.helper.seen().why };
                return if why.is_empty() { crate::cli::missing(&m).into() } else { why };
            }
            self.brains.cli.warm(&m, self.brains.how(&m, false, &[]), &self.me.agent.rules(self.brains.has_hard()));
            return format!("Готов. Команды выполняет {name} по подписке.");
        }
        if let Some(name) = self.brains.away() {
            return format!("Готов. Команды выполняет {name} через интернет.");
        }
        if self.extras().resting.load(Ordering::SeqCst) {
            return "Игровой режим: модель выгружена, быстрые команды работают.".into();
        }
        let b = &self.brains;
        let (big, why) = match b.llm.name() {
            Ok(n) => (n, String::new()),
            Err(e) => (String::new(), e.text()),
        };
        b.big.store(!big.is_empty(), Ordering::SeqCst);
        b.open.store(!big.is_empty() || why == NOT_LOADED, Ordering::SeqCst);
        let ids = |s: Option<crate::strata::State>| s.map(|s| s.models).unwrap_or_default();
        let had = ids(self.strata.seen());
        if ids(self.strata.state(false).ok()) != had {
            self.lists.fetch_add(1, Ordering::SeqCst); // Strata открыли, закрыли или скачали в ней модель
            self.panel.touch();
        }
        self.tend_light(!big.is_empty());
        let light = self.light.name();
        match self.light.is() {
            Is::Gpu if b.light_on() => return format!("Готов. Команды выполняет {light} на видеокарте."),
            Is::Cpu if b.light_on() => return format!("Готов. Команды выполняет {light} на процессоре."),
            _ => {}
        }
        if !big.is_empty() {
            return format!("Готов. Команды выполняет {big}. {}", self.light.why()).trim().into();
        }
        if b.own() {
            return "Готов. Команды выполняет запущенная модель.".into();
        }
        if cfg!(target_os = "macos") && self.cfg.read().unwrap().light == "ask" && b.cli.helper.seen().state == "in" {
            return "Кира может отвечать через Claude по вашей подписке. Просьбы, текст открытого окна и память о вас будут уходить в Anthropic.".into();
        }
        ["Быстрые команды работают.", &self.light.why(), if self.cfg.read().unwrap().light == "on" { "" } else { &why }].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ")
    }

    /// Держать модель для команд запущенной, если её выбрали.
    fn tend_light(&self, big: bool) {
        let l = &self.light;
        l.check();
        if self.cfg.read().unwrap().light != "on" || self.me.busy() || self.extras().resting.load(Ordering::SeqCst) || self.brains.swapping.load(Ordering::SeqCst) || self.loading.try_lock().is_err() {
            return;
        }
        if l.is() == Is::Cpu && big {
            // в Strata появилась модель: процессор и память нужны ей
            if l.no_card() { l.stop(Is::Slow, "Модель для команд не пошла на видеокарте. Отвечает Strata.", false) } else { l.stop(Is::New, "", false) }
        }
        let again = matches!(l.is(), Is::New | Is::Fell) || (matches!(l.is(), Is::Full | Is::Slow) && !big) || (l.is() == Is::None && l.have());
        if again && l.have() && !self.strata_moves() {
            if !self.me.busy() {
                self.panel.status("Запускаю модель для команд", "busy");
            }
            l.start(big, false);
            self.idle();
        } else if l.is() == Is::New && !l.have() {
            l.start(big, false); // запомнит, что файла нет
        }
    }

    /// Модель уже загружают в самой Strata: видеопамять ещё не поделена.
    fn strata_moves(&self) -> bool {
        self.brains.open.load(Ordering::SeqCst) && self.strata.state(false).is_ok_and(|s| s.moving || s.job.is_some_and(|j| j["kind"] == "load"))
    }

    /// Кнопка-подсказка: что сделать, чтобы модель заработала.
    fn suggest(self: &Arc<Self>, now: &str) {
        let c = self.cfg.read().unwrap().clone();
        let (is, big, open) = (self.light.is(), self.brains.big.load(Ordering::SeqCst), self.brains.open.load(Ordering::SeqCst));
        if self.extras().resting.load(Ordering::SeqCst) {
            return self.panel.no_offer();
        }
        if self.jobs.lock().unwrap().iter().any(|j| ["run", "check"].contains(&j.state)) {
            return;
        }
        if !c.cli.is_empty() && !self.brains.cli.have(&c.cli) {
            let who = crate::cli::whose(&c.cli);
            return self.panel.offer(&format!("Войти в {}", who.1), &format!("login {}", who.0));
        }
        if !c.cli.is_empty() || !c.api.is_empty() {
            return self.panel.no_offer();
        }
        // На Mac вход в Claude уже выполнен, и модель качать не нужно.
        if cfg!(target_os = "macos") && c.light == "ask" && self.brains.cli.helper.seen().state == "in" {
            return self.panel.offer("Подключить Claude по подписке", "cli");
        }
        // Движка для этого компьютера нет: скачанная модель всё равно не запустилась бы.
        if self.engine.lacking().is_some() {
            return if now.starts_with("Готов") { self.panel.no_offer() } else { self.panel.offer("Выбрать модель", "models") };
        }
        if c.light != "off" && !self.light.have() {
            return self.panel.offer("Скачать модель для голосовых команд", "light");
        }
        if c.light == "ask" && self.light.have() {
            return self.panel.offer("Включить модель для голосовых команд", "light");
        }
        if is == Is::Full {
            return self.panel.offer("Освободить видеопамять для команд", "room");
        }
        if is == Is::Failed {
            return self.panel.offer("Запустить модель для команд снова", "light");
        }
        if c.autoload && open && !big {
            let ready: Vec<String> = self.strata.state(true).map(|s| s.models.into_iter().filter(|m| m.ready).map(|m| m.id).collect()).unwrap_or_default();
            if let Some(m) = ready.iter().find(|m| **m == c.easy).or(ready.first()) {
                return self.load_strata(m, true);
            }
        }
        if !now.starts_with("Готов") {
            return self.panel.offer("Выбрать модель", "models");
        }
        self.panel.no_offer();
    }

    /// Включить модель для команд; нет файла — скачать.
    fn turn_light_on(self: &Arc<Self>) -> Result<(), String> {
        if let Some(e) = self.engine.lacking() {
            return Err(e);
        }
        if !self.light.have() {
            let e = catalog::all().iter().find(|e| e.builds.iter().any(|b| b.parts.iter().any(|p| p.path == FILE))).ok_or("В каталоге нет модели для команд.")?;
            let b = e.builds.iter().find(|b| b.parts[0].path == FILE).cloned().ok_or("В каталоге нет модели для команд.")?;
            self.save("model", "light_file", "");
            self.cfg.write().unwrap().light_file.clear();
            self.download(&e.repo, &e.rev, &e.title, b)?;
        }
        self.save("model", "light", "on");
        self.cfg.write().unwrap().light = "on".into();
        self.panel.no_offer();
        self.light.stop(Is::New, "", true);
        self.told.lock().unwrap().clear();
        Ok(())
    }

    fn load_strata(self: &Arc<Self>, model: &str, only_if_empty: bool) {
        let (a, model) = (self.clone(), model.to_string());
        spawn("strata", move || {
            let Ok(_one) = a.loading.try_lock() else { return };
            let tell = |t: &str, p: Option<u32>| a.panel.status(&p.map_or(t.to_string(), |p| format!("{t}: {p}%")), "busy");
            tell("Загружаю модель в Strata", None);
            match a.brains.put(&model, &tell, only_if_empty) {
                Ok(()) => a.panel.no_offer(),
                Err(e) => a.tell(&e.text),
            }
            a.told.lock().unwrap().clear();
            a.idle();
        });
    }

    fn make_room(self: &Arc<Self>) {
        let a = self.clone();
        spawn("room", move || {
            let Ok(_one) = a.loading.try_lock() else { return };
            a.panel.no_offer();
            a.tell("Перезагружаю модель Strata, чтобы рядом поместилась модель для команд. Обычно это одна-две минуты.");
            let tell = |t: &str, p: Option<u32>| a.panel.status(&p.map_or(t.to_string(), |p| format!("{t}: {p}%")), "busy");
            if let Err(e) = a.brains.make_room(&tell) {
                a.tell(&e.text);
                a.panel.offer("Повторить: освободить видеопамять", "room");
            } else {
                a.told.lock().unwrap().clear();
            }
            a.idle();
        });
    }

    // -- скачивание -------------------------------------------------------------------------

    fn download(self: &Arc<Self>, repo: &str, rev: &str, title: &str, b: Build) -> Result<u64, String> {
        if let Some(e) = self.engine.lacking() {
            return Err(e);
        }
        let store = self.light.store()?;
        let light = b.parts.len() == 1 && b.parts[0].path == FILE;
        let eyes = b.quant == EYES;
        let dir = if eyes { self.light.file()?.parent().map(Path::to_path_buf).unwrap_or(store) } else if light { store } else { store.join(repo.rsplit('/').next().unwrap_or(repo).trim_end_matches("-GGUF")) };
        let path = dir.join(b.parts[0].local());
        let mut jobs = self.jobs.lock().unwrap();
        if let Some(j) = jobs.iter().find(|j| j.path == path && ["run", "check"].contains(&j.state)) {
            return Ok(j.id);
        }
        if path.is_file() && b.parts.iter().all(|p| dir.join(p.local()).is_file()) {
            return Err(if eyes { "Файл зрения уже скачан." } else { "Эта модель уже скачана." }.into());
        }
        jobs.retain(|j| j.path != path);
        let id = self.ids.fetch_add(1, Ordering::SeqCst);
        let stop = Arc::new(AtomicBool::new(false));
        jobs.push(Job { id, repo: repo.into(), title: title.into(), quant: b.quant.clone(), path, size: b.size, got: 0, speed: 0.0, state: "run", why: String::new(), rev: rev.into(), build: b.clone(), stop: stop.clone() });
        drop(jobs);
        self.panel.touch();
        let (a, url, rev) = (self.clone(), repo.to_string(), rev.to_string());
        spawn("download", move || a.fetch(id, &url, &rev, &dir, b, stop));
        Ok(id)
    }

    /// Сделать рядом исправленную копию файла из Ollama.
    fn prepare(self: &Arc<Self>, path: &str) -> Result<u64, String> {
        let l = self.known(path)?;
        if !l.profile.foreign {
            return Err("Этой модели подготовка не нужна.".into());
        }
        let to = crate::repair::copy_of(&l.path);
        if crate::monitor::free_space(&l.path).is_some_and(|f| f < l.size + (1 << 30)) {
            return Err(format!("На диске мало места: для исправленной копии нужно {} ГБ.", download::gb(l.size as f64)));
        }
        let mut jobs = self.jobs.lock().unwrap();
        if let Some(j) = jobs.iter().find(|j| j.path == to && j.state == "run") {
            return Ok(j.id);
        }
        jobs.retain(|j| j.path != to);
        let (id, stop) = (self.ids.fetch_add(1, Ordering::SeqCst), Arc::new(AtomicBool::new(false)));
        jobs.push(Job { id, repo: String::new(), title: l.name.clone(), quant: COPY.into(), path: to.clone(), size: l.size, got: 0, speed: 0.0, state: "run", why: String::new(), rev: String::new(), build: Build { quant: COPY.into(), file: l.name.clone(), size: l.size, parts: vec![], profile: None }, stop: stop.clone() });
        drop(jobs);
        self.panel.touch();
        let a = self.clone();
        spawn("repair", move || {
            let mark = Mutex::new(Instant::now());
            let began = Instant::now();
            let tell = |got: u64, all: u64| {
                let mut m = mark.lock().unwrap();
                if m.elapsed() > Duration::from_millis(300) || got >= all {
                    *m = Instant::now();
                    a.job(id, |j| (j.got, j.size, j.speed) = (got, all, got as f64 / began.elapsed().as_secs_f64().max(0.1)));
                    (a.panel.changed)();
                }
            };
            let r = crate::repair::repair(&l.path, &to, &tell, &|| stop.load(Ordering::SeqCst) || a.engine.closing());
            log::info!("исправленная копия {}: {r:?}", l.name);
            match r {
                Ok(()) => {
                    a.job(id, |j| (j.state, j.got, j.speed) = ("done", j.size, 0.0));
                    a.scan();
                    a.tell(&format!("Модель {} подготовлена, её можно запускать.", crate::me::plain(&l.name)));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => a.jobs.lock().unwrap().retain(|j| j.id != id),
                Err(e) => a.job(id, |j| (j.state, j.why, j.speed) = ("fail", format!("Копия не получилась: {e}"), 0.0)),
            }
            a.panel.touch();
        });
        Ok(id)
    }

    fn job(&self, id: u64, f: impl FnOnce(&mut Job)) {
        if let Some(j) = self.jobs.lock().unwrap().iter_mut().find(|j| j.id == id) {
            f(j);
        }
    }

    fn fetch(self: Arc<Self>, id: u64, repo: &str, rev: &str, dir: &Path, b: Build, stop: Arc<AtomicBool>) {
        let halted = || stop.load(Ordering::SeqCst) || self.engine.closing();
        let mut before = 0;
        let mut result = Ok(());
        for p in &b.parts {
            let to = dir.join(p.local());
            if std::fs::metadata(&to).is_ok_and(|m| m.len() == p.size) {
                before += p.size;
                continue;
            }
            let mark = Mutex::new((Instant::now(), None::<u64>));
            let tell = |got: u64, _: u64| {
                let mut m = mark.lock().unwrap();
                let since = m.0.elapsed().as_secs_f64();
                if m.1.is_some() && since < 0.5 && got < p.size {
                    return;
                }
                let fresh = m.1.map(|last| got.saturating_sub(last) as f64 / since.max(0.01));
                *m = (Instant::now(), Some(got));
                self.job(id, |j| {
                    j.got = before + got;
                    if let Some(f) = fresh {
                        j.speed = if j.speed > 0.0 { j.speed * 0.8 + f * 0.2 } else { f };
                    }
                    if got >= p.size {
                        j.state = "check";
                    }
                });
                (self.panel.changed)();
            };
            result = download::fetch(&self.hub.url(repo, rev, &p.path), &to, p.size, &p.sha, &tell, &halted);
            if result.is_err() {
                break;
            }
            before += p.size;
            self.job(id, |j| j.state = "run");
        }
        let done = result.is_ok();
        self.job(id, |j| {
            j.speed = 0.0;
            match &result {
                Ok(()) => (j.state, j.got) = ("done", j.size),
                Err(Stop::Paused) => j.state = "pause",
                Err(Stop::Failed(e)) => (j.state, j.why) = ("fail", e.clone()),
            }
        });
        log::info!("скачивание {}: {}", b.file, result.as_ref().map_or_else(Stop::text, |_| "готово".into()));
        self.panel.touch();
        if done && b.quant == EYES {
            self.tell("Файл зрения скачан. Перезапускаю модель для команд, чтобы она начала видеть.");
            self.light.stop(Is::New, "", false);
            self.told.lock().unwrap().clear();
        } else if done {
            self.tell(&format!("Модель {} скачана.", b.file));
            self.scan();
            self.told.lock().unwrap().clear();
        }
    }

    // -- настройки --------------------------------------------------------------------------

    fn save(&self, section: &str, k: &str, v: impl Into<toml_edit::Value>) {
        let home = self.cfg.read().unwrap().home.clone();
        if let Err(e) = config::save(&home, section, k, v) {
            log::error!("{e}");
            self.tell(&e);
        }
    }

    pub fn set(self: &Arc<Self>, k: &str, v: &Value) -> Result<(), String> {
        let text = || v.as_str().map(String::from).ok_or("Нужен текст");
        let flag = || v.as_bool().ok_or("Нужно да или нет");
        let sound = |f: &dyn Fn(&Sound)| f(&self.sound.lock().unwrap());
        let section = match k {
            "name" => {
                let n = norm(&text()?);
                if !crate::ru::is(crate::rx!(r"^[а-яa-z][а-яa-z -]{1,19}$"), &n) || !crate::core::can_be_name(&n) {
                    return Err("Имя — одно слово из букв, от трёх до двадцати. Короткие и служебные слова не подходят.".into());
                }
                let n = v.as_str().unwrap_or("").trim().to_string();
                self.cfg.write().unwrap().name = n.clone();
                sound(&|s| if let Some(r) = &s.rec { r.expect(&n) });
                self.save("", "name", n);
                self.idle();
                return Ok(());
            }
            "microphone" => {
                let m = text()?;
                self.cfg.write().unwrap().microphone = m.clone();
                sound(&|s| if let Some(mic) = &s.mic { mic.select(&m) });
                "voice"
            }
            "speak" => {
                let on = flag()?;
                self.cfg.write().unwrap().speak = on;
                sound(&|s| if let Some(sp) = &s.speaker { *sp.synth.lock().unwrap() = s.synth.clone().filter(|_| on) });
                "voice"
            }
            "voice" => {
                let id = text()?;
                if !VOICES.iter().any(|x| x.0 == id) {
                    return Err("Такого голоса нет".into());
                }
                self.cfg.write().unwrap().voice = id.clone();
                let a = self.clone();
                spawn("voice", move || a.change_voice(&id, true));
                "voice"
            }
            "voice_en" => {
                let id = text()?;
                if !config::english(&id) {
                    return Err("Такого голоса нет".into());
                }
                self.cfg.write().unwrap().voice_en = id.clone();
                let a = self.clone();
                spawn("voice", move || a.change_english(&id, true));
                "voice"
            }
            "talk_lang" => {
                let l = text()?;
                if !crate::lang::TALK.contains(&l.as_str()) {
                    return Err("Такого языка нет".into());
                }
                self.cfg.write().unwrap().talk_lang = l.clone();
                if l != "auto" {
                    self.me.speak_in(l == "en");
                }
                self.save("voice", "lang", l);
                self.panel.touch();
                return Ok(());
            }
            "ui_lang" => {
                let l = text()?;
                if !crate::lang::UI.contains(&l.as_str()) {
                    return Err("Такого языка нет".into());
                }
                self.cfg.write().unwrap().ui_lang = l.clone();
                self.save("ui", "lang", l);
                self.panel.touch();
                return Ok(());
            }
            // Цвет «#rrggbb»; пусто — как у окна.
            // Сколько ChatGPT думает и отвечает ли быстрее: отдельно для обычных просьб и для трудных задач.
            "cli_effort" | "hard_effort" => {
                let t = text()?;
                let e = config::effort(&t);
                if e != t {
                    return Err("Такого усилия нет".into());
                }
                let mut c = self.cfg.write().unwrap();
                *(if k == "cli_effort" { &mut c.cli_effort } else { &mut c.hard_effort }) = e;
                "model"
            }
            "cli_fast" | "hard_fast" => {
                let on = Some(flag()?);
                let mut c = self.cfg.write().unwrap();
                *(if k == "cli_fast" { &mut c.cli_fast } else { &mut c.hard_fast }) = on;
                "model"
            }
            "caption_ink" | "caption_paper" => {
                let t = text()?;
                if !t.is_empty() && config::color(&t).is_none() {
                    return Err("Такого цвета нет".into());
                }
                let t = config::color(&t).unwrap_or_default();
                let mut c = self.cfg.write().unwrap();
                *(if k == "caption_ink" { &mut c.caption_ink } else { &mut c.caption_paper }) = t.clone();
                drop(c);
                self.save("ui", k, t);
                self.panel.touch();
                return Ok(());
            }
            "caption_ink_alpha" | "caption_paper_alpha" => {
                let ink = k == "caption_ink_alpha";
                let n = v.as_f64().ok_or("Нужно число")?.clamp(if ink { config::INK_LEAST } else { 0.0 }, 100.0).round() as u32;
                let mut c = self.cfg.write().unwrap();
                *(if ink { &mut c.caption_ink_alpha } else { &mut c.caption_paper_alpha }) = n;
                drop(c);
                self.save("ui", k, n as i64);
                self.panel.touch();
                return Ok(());
            }
            "speed" => {
                let n = v.as_f64().ok_or("Нужно число")?.clamp(0.5, 2.0);
                self.cfg.write().unwrap().speed = n;
                sound(&|s| {
                    let en = s.speaker.as_ref().and_then(|sp| sp.english.lock().unwrap().clone());
                    for x in s.synth.iter().chain(&en) {
                        *x.speed.lock().unwrap() = n;
                    }
                });
                self.save("voice", "speed", n);
                return Ok(());
            }
            "log_requests" => {
                self.cfg.write().unwrap().log_requests = flag()?;
                "voice"
            }
            "mouse_stops" => {
                self.cfg.write().unwrap().mouse_stops = flag()?;
                self.desktop.mouse_stops(flag()?);
                "safety"
            }
            "owner_level" => {
                let l = text()?;
                if !["s", "m", "l"].contains(&l.as_str()) {
                    return Err("Такой строгости нет".into());
                }
                self.cfg.write().unwrap().owner_level = l;
                "extra"
            }
            // Забрать разрешения на отправку в интернет.
            "cloud" => {
                self.cfg.write().unwrap().cloud.clear();
                self.save("extra", "cloud", toml_edit::Value::Array(toml_edit::Array::new()));
                self.panel.touch();
                return Ok(());
            }
            "toured" => {
                self.cfg.write().unwrap().toured = flag()?;
                "extra"
            }
            "autoload" => {
                self.cfg.write().unwrap().autoload = flag()?;
                "model"
            }
            "orb" | "orb_size" => {
                let t = text()?;
                let mut c = self.cfg.write().unwrap();
                let (all, place) = if k == "orb" { (config::ORB, &mut c.orb) } else { (config::ORB_SIZE, &mut c.orb_size) };
                if !all.contains(&t.as_str()) {
                    return Err("Такого вида у кружка нет".into());
                }
                *place = t;
                "ui"
            }
            "theme" => {
                let t = text()?;
                if !["auto", "light", "dark"].contains(&t.as_str()) {
                    return Err("Такого оформления нет".into());
                }
                self.cfg.write().unwrap().theme = t;
                "ui"
            }
            "context" => {
                let n = v.as_u64().ok_or("Нужно число")?.clamp(2048, 1 << 20) as u32;
                self.cfg.write().unwrap().context = n;
                self.save("model", "context", n as i64);
                self.panel.touch();
                return Ok(());
            }
            "hard" => {
                let h = text()?;
                let ok = ["think", "off"].contains(&h.as_str()) || h.starts_with("strata:") || h.strip_prefix("api:").is_some_and(|id| self.cloud.link(id).is_some()) || CLAUDE.iter().any(|c| c.0 == h) || h.strip_prefix("cli:").is_some_and(|m| crate::cli::name(m).is_some()) || h.strip_prefix("local:").is_some_and(|p| self.known(p).is_ok());
                if !ok {
                    return Err("Такой модели нет".into());
                }
                self.cfg.write().unwrap().hard = h;
                "model"
            }
            // Кто выполняет голосовые команды: файл на диске, Strata или модель в интернете.
            "easy" => return self.noting(|| self.set_easy(&text()?)),
            "caption" => {
                let t = text()?;
                if !crate::window::CAPTION.contains(&t.as_str()) {
                    return Err("Такого вида у текста нет".into());
                }
                self.cfg.write().unwrap().caption = t;
                "ui"
            }
            "caption_at" => {
                let t = text()?;
                if !crate::window::CAPTION_AT.contains(&t.as_str()) {
                    return Err("Такого места у текста нет".into());
                }
                self.cfg.write().unwrap().caption_at = t;
                "ui"
            }
            _ => return Err("Нет такой настройки".into()),
        };
        match v {
            Value::Bool(b) => self.save(section, k, *b),
            _ => self.save(section, k, text()?),
        }
        log::info!("настройка {k} изменена");
        self.panel.touch();
        Ok(())
    }

    fn set_easy(self: &Arc<Self>, e: &str) -> Result<(), String> {
        let e = e.to_string();
        let cli = e.strip_prefix("cli:").unwrap_or("").to_string();
        if !cli.is_empty() && crate::cli::name(&cli).is_none() {
            return Err("Такой модели нет".into());
        }
        if !cli.is_empty() && !self.brains.cli.have(&cli) {
            return Err(crate::cli::missing(&cli).into());
        }
        let api = e.strip_prefix("api:").unwrap_or("").to_string();
        if !api.is_empty() {
            self.cloud.llm(&api)?;
        }
        {
            let mut c = self.cfg.write().unwrap();
            (c.cli, c.api) = (cli.clone(), api.clone());
        }
        self.save("model", "cli", cli.clone());
        self.save("model", "api", api);
        self.brains.cli.close();
        if let Some(p) = e.strip_prefix("local:") {
            let l = self.known(p)?;
            self.light.stop(Is::New, "", true);
            self.engine.stop(&l.path);
            self.cfg.write().unwrap().light_file = p.into();
            self.save("model", "light_file", p);
            self.turn_light_on()?;
        } else {
            self.cfg.write().unwrap().light = "off".into();
            self.save("model", "light", "off");
            if let Some(id) = e.strip_prefix("strata:") {
                self.cfg.write().unwrap().easy = id.into();
                self.save("model", "easy", id);
            }
            let a = self.clone();
            spawn("light", move || {
                a.light.stop(Is::Off, "", true);
                a.told.lock().unwrap().clear();
            });
        }
        self.panel.touch();
        Ok(())
    }

    /// Что выполняет команды сейчас, вместе с моделью поставщика: api:groq|openai/gpt-oss-120b.
    fn easy_now(&self) -> String {
        let c = self.cfg.read().unwrap().clone();
        if !c.api.is_empty() {
            format!("api:{}|{}", c.api, self.cloud.link(&c.api).map(|l| l.model).unwrap_or_default())
        } else if !c.cli.is_empty() {
            format!("cli:{}", c.cli)
        } else if c.light == "off" {
            format!("strata:{}", c.easy)
        } else {
            format!("local:{}", self.light.file().map(|f| f.display().to_string()).unwrap_or_default())
        }
    }
    /// Сменить модель для команд и запомнить прежнюю.
    fn noting(self: &Arc<Self>, f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let was = self.easy_now();
        f()?;
        if was != self.easy_now() && was != "local:" {
            self.cfg.write().unwrap().before = was.clone();
            self.save("model", "before", was);
        }
        self.lists.fetch_add(1, Ordering::SeqCst);
        self.panel.touch();
        Ok(())
    }
    /// Команды снова выполняет модель на этом компьютере.
    fn go_home(self: &Arc<Self>) -> Result<(), String> {
        self.noting(|| {
            {
                let mut c = self.cfg.write().unwrap();
                c.api.clear();
                c.cli.clear();
            }
            self.save("model", "api", "");
            self.save("model", "cli", "");
            self.brains.cli.close();
            if self.light.have() {
                self.turn_light_on()?;
            }
            self.told.lock().unwrap().clear();
            Ok(())
        })
    }
    /// Снять модель с задачи, ничего не удаляя. Ответ — кто выполняет её теперь.
    fn task_off(self: &Arc<Self>, what: &str) -> Result<String, String> {
        if what == "hard" {
            self.set("hard", &json!("think"))?;
            return Ok("Трудные задачи решает та же модель, что и команды, с размышлением.".into());
        }
        self.go_home()?;
        Ok(if self.light.have() { format!("Голосовые команды снова выполняет {} на этом компьютере.", crate::me::plain(&self.light.name())) } else { "На этом компьютере модели нет, работают только быстрые команды. Выберите модель в разделе «Модели».".into() })
    }

    /// На что можно перейти: файлы, Claude, Strata и все модели подключённых поставщиков.
    fn options(self: &Arc<Self>, hard: bool) -> Vec<Choice> {
        let all = self.choices();
        let links = self.cloud.all();
        let mut out = vec![];
        for x in all[if hard { "hard" } else { "easy" }].as_array().into_iter().flatten() {
            let id = x["id"].as_str().unwrap_or("");
            if id.starts_with("strata:") && self.strata.seen().is_none() {
                continue;
            }
            let plain = crate::ru::cut(x["name"].as_str().unwrap_or(""), 80);
            let (name, who) = if let Some(m) = id.strip_prefix("api:") {
                (links.iter().find(|l| l.id == m).map(|l| l.model.clone()).unwrap_or_default(), links.iter().find(|l| l.id == m).map(|l| l.who()).unwrap_or_default())
            } else if let Some(n) = crate::cli::name(id.trim_start_matches("cli:")) {
                (n, crate::cli::whose(id.trim_start_matches("cli:")).1.into())
            } else if id == "strata:" {
                ("Strata".into(), "Strata".to_string())
            } else if id.starts_with("strata:") {
                (crate::me::plain(plain.trim_start_matches("Strata: ")), "Strata".into())
            } else if id.starts_with("local:") {
                (crate::me::plain(plain.trim_end_matches(".gguf")), String::new())
            } else {
                continue; // «размышление» и «не использовать» — не модели
            };
            out.push(Choice { value: id.into(), model: String::new(), name, who });
        }
        for l in &links {
            let who = l.who();
            out.extend(l.models.iter().map(|m| Choice { value: format!("api:{}", l.id), model: m.clone(), name: m.trim_start_matches("models/").into(), who: who.clone() }));
        }
        out
    }

    /// Просьба сменить модель. None — просили не о модели.
    fn switch(self: &Arc<Self>, ask: &Ask) -> Option<Result<String, String>> {
        let all = self.options(ask.hard);
        let label = |c: &Choice| if c.who.is_empty() || c.who == c.name { c.name.clone() } else { format!("{} ({})", c.name.rsplit('/').next().unwrap_or(&c.name), c.who) };
        let main: Vec<String> = all.iter().filter(|c| c.model.is_empty()).map(label).collect();
        let have = || if main.is_empty() { "Других моделей пока нет: скачайте или подключите их в разделе «Модели».".to_string() } else { format!("Есть: {}{}.", main.iter().take(5).cloned().collect::<Vec<_>>().join(", "), if main.len() > 5 { " и другие, они в разделе «Модели»" } else { "" }) };
        let now = self.engine_name().0;
        let (value, model) = match &ask.to {
            To::List => {
                let said = if now.is_empty() { "Модель сейчас не запущена.".into() } else { format!("Сейчас мне отвечает {now}.") };
                // В пример — не та, что и так работает. У поставщика имя сейчас записано иначе: «Groq: модель».
                let value = self.easy_now();
                let other = all.iter().filter(|c| c.model.is_empty() && Some(c.value.as_str()) != value.split('|').next()).map(label).next();
                return Some(Ok(match other { Some(o) => format!("{said} {} Скажите, например: переключись на {o}.", have()), None => format!("{said} {}", have()) }));
            }
            To::Home => {
                if !self.light.have() {
                    return Some(Err("На этом компьютере нет скачанной модели. Скачайте её в разделе «Модели».".into()));
                }
                (format!("local:{}", self.light.file().ok()?.display()), String::new())
            }
            To::Before => {
                let b = self.cfg.read().unwrap().before.clone();
                if ask.hard || b.is_empty() {
                    return Some(Err(format!("Прежней модели я не помню. {}", have())));
                }
                if b.starts_with("strata:") && !self.brains.open.load(Ordering::SeqCst) {
                    return Some(Err(format!("Прежде отвечала модель из Strata, а Strata закрыта. {}", have())));
                }
                let (v, m) = b.split_once('|').unwrap_or((&b, ""));
                (v.to_string(), m.to_string())
            }
            To::Named(n) => match switch::find(n, &all) {
                Found::One(c) => (c.value.clone(), c.model.clone()),
                Found::Many(_) | Found::None if !ask.sure && !switch::telling(n) => return None,
                Found::Many(m) => return Some(Ok(format!("Подходит несколько: {}. Скажите точнее.", m.iter().take(4).map(|c| label(c)).collect::<Vec<_>>().join(", ")))),
                Found::None if !ask.sure => return None,
                Found::None => return Some(Err(format!("Модели «{n}» у меня нет. {}", have()))),
            },
        };
        if !ask.sure && matches!(&ask.to, To::Named(n) if !switch::telling(n)) {
            return None;
        }
        Some(self.take(&value, &model, ask.hard))
    }

    /// Перейти на модель. Если просьбы начнут уходить в интернет к новому поставщику, сначала спрашивает.
    fn take(self: &Arc<Self>, value: &str, model: &str, hard: bool) -> Result<String, String> {
        let c = self.cfg.read().unwrap().clone();
        let job = if hard { "Трудные задачи" } else { "Голосовые команды" };
        let id = value.strip_prefix("api:");
        let away = id.is_some() || value.starts_with("cli:") || value.starts_with("claude-");
        let link = id.map(|id| self.cloud.link(id).ok_or("Этот поставщик больше не подключён. Подключите его снова в разделе «Модели».")).transpose()?;
        let same_model = link.as_ref().is_none_or(|l| model.is_empty() || l.model == model);
        let now = self.easy_now();
        let on = if hard { c.hard == value } else { now.split('|').next() == Some(value) };
        let name = match (&link, value.strip_prefix("local:")) {
            (Some(l), _) => format!("{} ({})", (if model.is_empty() { &l.model } else { model }).trim_start_matches("models/").rsplit('/').next().unwrap_or(""), l.who()),
            (_, Some(p)) => crate::me::plain(&Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()),
            _ => crate::cli::name(value.trim_start_matches("cli:")).unwrap_or_else(|| "модель из Strata".to_string()),
        };
        if on && same_model {
            return Ok(format!("{job} и так выполняет {name}."));
        }
        // Другая модель у того же поставщика — ничего нового не уходит.
        if away && !on {
            let whom = link.as_ref().map_or_else(|| crate::cli::whose(value.trim_start_matches("cli:")).1.to_string(), |l| l.who());
            if !self.me.confirm(&format!("отправлять просьбы, текст открытых окон{} в {whom} через интернет", if c.has("memory") { " и память о вас" } else { "" })) {
                return Ok("Модель осталась прежней.".into());
            }
        }
        let go = || -> Result<(), String> {
            if let Some(id) = id.filter(|_| !same_model) {
                self.cloud.pick(id, model)?;
                self.told.lock().unwrap().clear();
            }
            if on { Ok(()) } else if hard { self.set("hard", &json!(value)) } else { self.set_easy(value) }
        };
        self.noting(go)?;
        log::info!("{job}: теперь {name}");
        Ok(if value.starts_with("local:") && !hard { format!("Включаю {name}. Она загрузится за несколько секунд.") } else { format!("{job} теперь выполняет {name}.") })
    }

    /// Отвечать вслух или текстом.
    fn answer_how(self: &Arc<Self>, h: How) -> String {
        let r = match h {
            How::Aloud(on) => self.set("speak", &json!(on)).and_then(|_| if !on && self.cfg.read().unwrap().caption == "off" { self.set("caption", &json!("auto")) } else { Ok(()) }),
            How::Text(on) => self.set("caption", &json!(if on { "always" } else { "off" })),
        };
        match (r, h) {
            (Err(e), _) => e,
            (_, How::Aloud(true)) => "Снова отвечаю вслух.".into(),
            (_, How::Aloud(false)) => "Отвечаю текстом. Чтобы вернуть голос, скажите: отвечай вслух.".into(),
            (_, How::Text(true)) => "Буду показывать текст каждого ответа.".into(),
            (_, How::Text(false)) => "Больше не показываю текст ответов.".into(),
        }
    }

    /// Её собственное окно словами, для модели. opened — модель сама его только что открыла.
    fn near(&self, opened: bool) -> String {
        let f = self.me.frame.lock().unwrap().clone();
        if !f(Own::Seen) && !self.desktop.own_front() {
            return String::new();
        }
        let page = self.page.lock().unwrap().clone();
        let title = crate::window::page_name(&page).unwrap_or("Кира");
        if !self.me.in_front() {
            return format!("Ещё открыто твоё собственное окно, в нём раздел «{title}».");
        }
        // Набранное в её окне — почти всегда о других программах.
        if !opened && !self.me.by_voice() {
            return String::new();
        }
        // Сам разговор модель и так помнит.
        let text = if page != "kira" { self.glance(Duration::from_millis(1200)) } else { None };
        let text = text.map(|t| format!(" В нём написано: {}", crate::ru::shown(t.split_once('\n').map_or("", |x| x.1), 900))).unwrap_or_default();
        format!("Поверх этого окна открыто твоё собственное, в нём раздел «{title}».{text}")
    }

    /// Текст ответа, который пора показать поверх окон.
    pub fn caption(&self) -> Option<(u64, String)> {
        let speaking = { let s = self.sound.lock().unwrap(); s.speaker.as_ref().is_some_and(|s| s.busy()) };
        let mut n = self.panel.note.lock().unwrap();
        let c = n.as_mut()?;
        if !c.alive(speaking, Instant::now()) {
            self.trying.store(false, Ordering::SeqCst);
            *n = None;
            return None;
        }
        let out = (c.id, c.text.clone());
        drop(n);
        // Человек смотрит на сам разговор: второй раз то же самое не нужно.
        let f = self.me.frame.lock().unwrap().clone();
        let on_talk = *self.page.lock().unwrap() == "kira";
        (!on_talk || self.trying.load(Ordering::SeqCst) || !f(Own::Front)).then_some(out)
    }

    fn change_voice(&self, voice: &str, sample: bool) {
        let c = self.cfg.read().unwrap().clone();
        let tell = |t: &str| if !self.me.busy() { self.panel.status(t, "idle") };
        let r = models::ensure(&c.speech_home(), voice, &tell).and_then(|root| Synth::new(&root, c.speed, voice));
        self.idle();
        match r {
            Err(e) => self.tell(&format!("Голос не сменился, говорю прежним. {e}")),
            Ok(s) if self.cfg.read().unwrap().voice == voice => {
                let s = Arc::new(s);
                {
                    let mut snd = self.sound.lock().unwrap();
                    snd.synth = Some(s.clone());
                    if let Some(sp) = &snd.speaker {
                        let mut now = sp.synth.lock().unwrap();
                        if now.is_some() || c.speak {
                            *now = Some(s);
                        }
                    }
                }
                if sample && c.speak {
                    self.try_voice();
                }
            }
            Ok(_) => {} // пока скачивали, выбрали другой
        }
    }

    /// Голос для английских фраз. Скачан — загрузить сейчас, нет — скачать в стороне, если fetch, а пока читать обычным.
    fn english_voice(self: &Arc<Self>, fetch: bool) -> Option<Arc<Synth>> {
        let c = self.cfg.read().unwrap().clone();
        let home = c.speech_home();
        if !models::have(&home, &c.voice_en) {
            if fetch && !self.fetching.swap(true, Ordering::SeqCst) {
                self.tell("Скачиваю английский голос, около 350 МБ. До тех пор английский текст звучит с русским акцентом.");
                let a = self.clone();
                spawn("voice", move || {
                    a.change_english(&c.voice_en, false);
                    *a.missed.lock().unwrap() = (!models::have(&c.speech_home(), &c.voice_en)).then(Instant::now);
                    a.fetching.store(false, Ordering::SeqCst);
                });
            }
            return None;
        }
        match Synth::new(&home.join("models"), c.speed, &c.voice_en) {
            Ok(s) => {
                let s = Arc::new(s);
                self.put_english(s.clone());
                Some(s)
            }
            Err(e) => {
                log::error!("английский голос: {e}");
                None
            }
        }
    }
    fn put_english(&self, s: Arc<Synth>) {
        let speaker = self.sound.lock().unwrap().speaker.clone();
        if let Some(sp) = speaker {
            *sp.english.lock().unwrap() = Some(s);
        }
    }
    fn change_english(self: &Arc<Self>, voice: &str, sample: bool) {
        let c = self.cfg.read().unwrap().clone();
        let tell = |t: &str| if !self.me.busy() { self.panel.status(t, "idle") };
        let r = models::ensure(&c.speech_home(), voice, &tell).and_then(|root| Synth::new(&root, c.speed, voice));
        self.idle();
        let sample = self.wish_en.swap(false, Ordering::SeqCst) || sample;
        match r {
            Err(e) if sample => self.tell(&format!("Английский голос не сменился. {e}")),
            // Скачивался сам: ответ на экране не заменяем.
            Err(e) => {
                log::warn!("английский голос не скачался: {e}");
                tell(&self.ui(&format!("Английский голос не сменился. {e}")));
            }
            Ok(s) if self.cfg.read().unwrap().voice_en == voice => {
                self.put_english(Arc::new(s));
                if sample {
                    self.try_english();
                }
            }
            Ok(_) => {} // пока скачивали, выбрали другой
        }
    }
    /// Показать английский голос, даже если озвучка выключена.
    fn try_english(self: &Arc<Self>) {
        let (sp, usual) = {
            let s = self.sound.lock().unwrap();
            (s.speaker.clone(), s.synth.clone())
        };
        let Some(sp) = sp else { return };
        let ready = sp.english.lock().unwrap().is_some() || self.english_voice(true).is_some();
        if !ready {
            self.wish_en.store(true, Ordering::SeqCst);
            return; // скачивается: об этом уже сказано
        }
        let speak = self.cfg.read().unwrap().speak;
        *sp.synth.lock().unwrap() = usual;
        sp.say(&format!("Hello. My name is {}, and this is how I will sound.", english_name(&self.cfg.read().unwrap().name)));
        if !speak {
            spawn("sample", move || {
                std::thread::sleep(Duration::from_secs(8));
                *sp.synth.lock().unwrap() = None;
            });
        }
    }

    fn try_voice(&self) {
        let (sp, synth, speak) = {
            let s = self.sound.lock().unwrap();
            (s.speaker.clone(), s.synth.clone(), self.cfg.read().unwrap().speak)
        };
        let Some(sp) = sp else { return };
        *sp.synth.lock().unwrap() = synth;
        sp.say(&format!("Здравствуйте. Я {}. Так я буду отвечать.", self.cfg.read().unwrap().name));
        if !speak {
            // озвучка выключена: вернуть как было, когда договорит
            spawn("sample", move || {
                std::thread::sleep(Duration::from_secs(8));
                *sp.synth.lock().unwrap() = None;
            });
        }
    }

    /// Сохранить ключ Claude, пустой — удалить.
    fn set_key(self: &Arc<Self>, k: &str) -> Result<(), String> {
        let path = self.cfg.read().unwrap().home.join("claude.key");
        if k.is_empty() {
            cloud::wipe(self.host_seal, "claude", &path).map_err(|e| format!("Ключ не удалился: {e}"))?;
            self.brains.key.lock().unwrap().clear();
            if self.cfg.read().unwrap().hard.starts_with("claude-") {
                self.set("hard", &json!("think"))?;
            }
            return Ok(());
        }
        if !k.starts_with("sk-ant-") || !k.is_ascii() || k.len() < 30 {
            return Err("Это не похоже на ключ Claude: он начинается с sk-ant-.".into());
        }
        std::fs::write(&path, (self.host_seal)("claude", k.as_bytes())?).map_err(|e| format!("Ключ не сохранился: {e}"))?;
        *self.brains.key.lock().unwrap() = k.into();
        self.panel.no_offer();
        Ok(())
    }

    /// Забыть поставщика и ключ. Кто им пользовался, возвращается к своей модели.
    fn drop_provider(self: &Arc<Self>, id: &str) -> Result<(), String> {
        if id == cloud::CLAUDE_ID {
            return self.set_key("");
        }
        self.cloud.forget(id)?;
        if self.cfg.read().unwrap().hard == format!("api:{id}") {
            self.set("hard", &json!("think"))?;
        }
        if self.cfg.read().unwrap().api == id {
            self.go_home()?;
        }
        // Вернуться к удалённой записи нельзя.
        if self.cfg.read().unwrap().before.starts_with(&format!("api:{id}|")) {
            self.cfg.write().unwrap().before.clear();
            self.save("model", "before", "");
        }
        Ok(())
    }

    // -- разговор с моделью без действий -----------------------------------------------------

    fn chat(self: &Arc<Self>, text: &str, think: bool) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Напишите сообщение.".into());
        }
        let slots = self.engine.slots();
        let ready = |light: bool| slots.iter().find(|s| s.run.is_some() && self.is_light(&s.path) == light);
        type Tell = Box<dyn Fn(&[Msg], bool) -> Result<crate::llm::Pieces<'static>, crate::llm::Trouble> + Send>;
        let local = |llm: Arc<Llm>| -> Tell { Box::new(move |m, think| llm.stream(m, think, 4096)) };
        let (llm, name): (Tell, String) = match (ready(false).or(ready(true)), self.brains.by_cli()) {
            (Some(s), _) => (local(s.run.as_ref().map(|r| r.llm.clone()).ok_or("Модель не запущена.")?), s.name.clone()),
            (None, Some(m)) => {
                let (cli, model) = (self.brains.cli.clone(), m.clone());
                let b = self.brains.clone();
                (Box::new(move |msgs, think| b.safe(Brains::conn_of(&model), msgs, think, 4096, || cli.stream(msgs, &model, if think && chatgpt::mine(&model).is_none() { "high".into() } else { b.how(&model, think, msgs) }))), crate::cli::name(&m).unwrap_or_default())
            }
            (None, None) if self.brains.by_api().is_some() => {
                let id = self.brains.by_api().unwrap_or_default();
                let (llm, name) = self.cloud.llm(&id)?;
                let (b, id) = (self.brains.clone(), crate::guard::registry::id(&id));
                (Box::new(move |m, think| b.safe(id, m, think, 4096, || llm.stream(m, think, 4096))), name)
            }
            (None, None) => { let b = self.brains.clone(); (Box::new(move |m, think| b.safe("server", m, think, 4096, || b.llm.stream(m, think, 4096))), self.brains.llm.name().map_err(|_| "Ни одна модель не запущена. Запустите её в разделе «Модели».")?) }
        };
        {
            let mut t = self.talk.lock().unwrap();
            if t.busy {
                return Err("Модель ещё отвечает.".into());
            }
            t.log.push(msg("user", text));
            t.log.push(msg("assistant", ""));
            (t.busy, t.model, t.why) = (true, name, String::new());
        }
        self.talk_stop.store(false, Ordering::SeqCst);
        self.panel.touch();
        let (a, asked) = (self.clone(), text.to_string());
        spawn("chat", move || {
            let mut ask = vec![msg("system", format!("Ты — помощник. Отвечай на языке собеседника, ясно и по делу. Ты модель {}, работаешь в программе «Кира».", crate::me::plain(&a.talk.lock().unwrap().model)))];
            {
                let t = a.talk.lock().unwrap();
                ask.extend(t.log[..t.log.len() - 1].iter().cloned());
            }
            let known = a.extras().known(&asked);
            if let Some(last) = ask.last_mut().filter(|_| !known.is_empty()) {
                last.content = format!("О собеседнике известно точно:\n{known}\n{}", last.content);
            }
            if let Some(last) = ask.last_mut() {
                (last.who, last.tags) = ("Чат", vec![of(Tag::Command, &asked), of(Tag::Memory, &known)]);
            }
            let n = ask.len();
            for m in ask[1..n - 1].iter_mut() {
                m.tags = vec![of(Tag::History, &m.content)];
            }
            let r = llm(&ask, think).and_then(|pieces| {
                for p in pieces {
                    let p = p?;
                    if a.talk_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    if p.is_empty() {
                        continue; // ещё ждём первого слова
                    }
                    if let Some(m) = a.talk.lock().unwrap().log.last_mut() {
                        m.content += &p;
                    }
                    a.panel.touch();
                }
                Ok(())
            });
            let mut t = a.talk.lock().unwrap();
            t.busy = false;
            t.speed = a.engine.slots().iter().find(|s| s.name == t.model).and_then(|s| s.speed.clone());
            if let Err(e) = r {
                t.why = e.text();
            }
            if t.log.last().is_some_and(|m| m.content.is_empty()) {
                t.log.pop();
                if t.why.is_empty() && !a.talk_stop.load(Ordering::SeqCst) {
                    t.why = "Модель ничего не ответила. Повторите.".into();
                }
            }
            drop(t);
            a.panel.touch();
        });
        Ok(())
    }

    // -- проверка ---------------------------------------------------------------------------

    fn check(self: &Arc<Self>) {
        {
            let mut c = self.checks.lock().unwrap();
            if c.0 {
                return;
            }
            *c = (true, vec![]);
        }
        let a = self.clone();
        spawn("check", move || {
            for (what, ok, note) in a.checks() {
                log::info!("проверка: {what} {} {note}", if ok { "ок" } else { "НЕТ" });
                a.checks.lock().unwrap().1.push(Row { what: what.into(), ok, note });
                a.panel.touch();
            }
            a.checks.lock().unwrap().0 = false;
            a.panel.touch();
        });
    }

    fn checks(&self) -> impl Iterator<Item = (&'static str, bool, String)> + '_ {
        let model = move || match self.brains.easy(&[msg("user", "Ответь одним словом: столица Франции?")]) {
            Ok(p) => {
                let t: String = p.filter_map(Result::ok).collect();
                (t.to_lowercase().contains("париж"), format!("ответ: {}", crate::ru::cut(t.trim(), 40)))
            }
            Err(e) => (false, e.text()),
        };
        let mic = move || {
            let Some(m) = self.sound.lock().unwrap().mic.clone() else { return (false, "ещё не запущен".into()) };
            if m.silent() {
                return (false, "Приходит полная тишина. Выберите другой микрофон.".into());
            }
            (true, if m.last().is_some() { "речь распознаётся".into() } else { "подключён. Скажите что-нибудь: услышанное видно в настройках".into() })
        };
        let out = || speech::default_speakers().map_or((false, "колонки не найдены".to_string()), |n| (true, n));
        let rec = move || {
            let (s, r) = {
                let s = self.sound.lock().unwrap();
                (s.synth.clone(), s.rec.clone())
            };
            let (Some(s), Some(r)) = (s, r) else { return (false, "ещё не запущено".into()) };
            match s.audio("Ассистент, открой калькулятор.") {
                Ok((a, rate)) => {
                    let t = r.text(&speech::resample(&a, rate, speech::RATE));
                    (t.to_lowercase().contains("калькулятор"), t)
                }
                Err(e) => (false, e),
            }
        };
        let win = move || {
            let s = self.desktop.screen();
            if s.title.is_empty() { (false, "Нет открытых окон. Откройте любую программу и повторите.".into()) } else { (!s.items.is_empty() || !s.texts.is_empty(), format!("«{}», элементов: {}", crate::ru::cut(&s.title, 40), s.items.len())) }
        };
        let apps = move || {
            let n = self.desktop.app_count();
            (n > 0, format!("найдено {n}"))
        };
        let gpu = move || {
            let (s, _) = self.monitor.look();
            s.gpus.first().map_or((false, "не видна".to_string()), |g| (g.used.is_some(), format!("{}, {} ГБ", g.name, g.vram >> 30)))
        };
        let steps: Vec<(&'static str, Box<dyn Fn() -> (bool, String) + '_>)> =
            vec![("Модель для команд", Box::new(model)), ("Микрофон", Box::new(mic)), ("Колонки", Box::new(out)), ("Распознавание", Box::new(rec)), ("Чтение окон", Box::new(win)), ("Программы", Box::new(apps)), ("Видеокарта", Box::new(gpu))];
        steps.into_iter().map(|(w, f)| {
            let (ok, note) = f();
            (w, ok, note)
        })
    }

    // -- окно ---------------------------------------------------------------------------------

    /// Всё, что меняется часто.
    fn state(&self) -> Value {
        let c = self.cfg.read().unwrap().clone();
        let s = self.panel.s.lock().unwrap();
        let shown = json!({"status": s.status, "state": s.state, "ask": s.ask, "detail": s.detail, "offer": s.offer.as_ref().map(|o| json!({"text": o.0, "act": o.1})), "lines": s.lines});
        drop(s);
        let slots = self.engine.slots();
        let light = if slots.is_empty() { None } else { self.light.file().ok() };
        let slots: Vec<Value> = slots.iter().map(|s| json!({"path": s.path, "name": s.name, "ctx": s.ctx, "state": s.state, "why": s.why, "since": s.since.elapsed().as_secs(), "place": s.place, "layers": s.layers, "speed": s.speed, "light": light.as_ref() == Some(&s.path)})).collect();
        let t = self.talk.lock().unwrap();
        let chat = json!({"log": t.log.iter().map(|m| json!({"who": m.role, "text": m.content})).collect::<Vec<_>>(), "busy": t.busy, "model": t.model, "why": t.why, "speed": t.speed});
        drop(t);
        let snd = self.sound.lock().unwrap();
        let mic = snd.mic.as_ref().map(|m| json!({"level": m.level(), "last": m.last().map(|t| json!({"named": crate::core::strip_name(&t, &c.name).is_some(), "text": t})), "silent": m.silent()}));
        drop(snd);
        let checks = self.checks.lock().unwrap().clone();
        json!({
            "rev": self.panel.rev.load(Ordering::SeqCst), "guard": self.guard_brief(), "lists": self.lists.load(Ordering::SeqCst), "version": env!("CARGO_PKG_VERSION"), "name": c.name, "busy": self.me.busy(), "missable": self.me.missable(), "muted": self.muted.load(Ordering::SeqCst), "shown": shown, "slots": slots,
            "jobs": *self.jobs.lock().unwrap(), "chat": chat, "mic": mic, "checks": {"busy": checks.0, "rows": checks.1}, "told": *self.told.lock().unwrap(), "os": std::env::consts::OS, "cli": self.brains.away().map(|n| json!({"name": n, "key": self.brains.by_api().is_some(), "limit": self.brains.by_cli().is_some_and(|m| self.brains.cli.spent(&m)), "out": self.brains.by_cli().is_some_and(|m| !self.brains.cli.have(&m)), "whose": self.brains.by_cli().map(|m| crate::cli::whose(&m).1)})), "look": self.look.0.load(Ordering::SeqCst), "light": {"on": c.light, "name": self.light.name(), "why": self.light.why()},
            "notices": *self.extras().notices.lock().unwrap(), "dictating": self.extras().dictation.on(), "resting": self.extras().resting.load(Ordering::SeqCst), "cfg": c, "strata": self.brains.open.load(Ordering::SeqCst) && self.strata.seen().is_some(), "scanning": self.scanning.load(Ordering::SeqCst), "found": self.found.lock().unwrap().len(),
        })
    }

    /// Куда человек перетащил кружок.
    pub fn orb_moved(&self, x: i32, y: i32) {
        self.cfg.write().unwrap().orb_at = Some((x, y));
        self.save("ui", "orb_at", toml_edit::Value::Array([x as i64, y as i64].into_iter().collect()));
    }

    /// Окошко с ответом тащат: пока держат и сразу после, исчезать оно не должно.
    pub fn caption_dragged(&self) {
        if let Some(c) = self.panel.note.lock().unwrap().as_mut() {
            c.stay(6, Instant::now());
        }
    }
    /// Куда человек перетащил окошко с ответом: середина по ширине, верх и низ.
    pub fn caption_moved(&self, x: i32, top: i32, bottom: i32) {
        {
            let mut c = self.cfg.write().unwrap();
            c.caption_spot = Some((x, top, bottom));
            c.caption_at = "own".into();
        }
        self.save("ui", "caption_spot", toml_edit::Value::Array([x as i64, top as i64, bottom as i64].into_iter().collect()));
        self.save("ui", "caption_at", "own");
        self.panel.touch();
    }

    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::SeqCst)
    }
    /// Пришло напоминание, и его ещё не закрыли.
    pub fn noticed(&self) -> bool {
        !self.extras().notices.lock().unwrap().is_empty()
    }
    /// Рядом с вопросом показана системная команда.
    pub fn asking_script(&self) -> bool {
        !self.panel.s.lock().unwrap().detail.is_empty()
    }
    pub fn asking(&self) -> bool {
        self.panel.s.lock().unwrap().ask.is_some()
    }

    /// Чем Кира занята, для кружка. mode: off | idle | listen | think | speak | ask; level — громкость голоса, её или вашего.
    pub fn orb(&self) -> (&'static str, [f32; 4]) {
        let (ask, broken) = {
            let s = self.panel.s.lock().unwrap();
            (s.ask.is_some(), s.state == "error" && s.status.contains("недоступен"))
        };
        let (voice, soon, mic) = {
            let s = self.sound.lock().unwrap();
            (s.speaker.as_ref().and_then(|s| s.sound()), s.speaker.as_ref().is_some_and(|s| s.pending()), s.mic.as_ref().map(|m| (m.level() * 6.0).min(1.0)))
        };
        let heard = |l: f32| [l, l * 0.8, l * 0.6, l * 0.3];
        match voice {
            Some(l) => ("speak", l),
            None if ask => ("ask", heard(mic.unwrap_or(0.0))),
            // Спрошенное текстом выполняется и при выключенном микрофоне.
            None if self.me.busy() || soon => ("think", [0.0; 4]),
            None if self.muted.load(Ordering::SeqCst) || broken || (mic.is_none() && !self.quiet) => ("off", [0.0; 4]),
            None if self.me.in_talk() || self.extras().dictation.on() => ("listen", heard(mic.unwrap_or(0.0))),
            None => ("idle", [0.0; 4]),
        }
    }

    /// Экран «Модели»: на диске, в каталоге, совет.
    fn models(&self) -> Value {
        let (hw, exact) = self.tuned();
        let ctx = self.cfg.read().unwrap().context;
        let (light, store) = (self.light.file().ok(), self.light.store());
        let locals: Vec<Value> = self.found.lock().unwrap().iter().map(|l| {
            let c = self.context_for(l);
            json!({"path": l.path, "name": l.name, "size": l.size, "error": l.error, "foreign": l.profile.foreign, "arch": l.profile.arch, "params": l.profile.params, "ctx": c, "light": light.as_ref() == Some(&l.path), "plan": self.forecast(&l.profile, &hw, c, Some(&key(&l.path)))})
        }).collect();
        let have: Vec<String> = self.found.lock().unwrap().iter().map(|l| l.name.clone()).collect();
        let shop: Vec<Value> = catalog::all().iter().map(|e| {
            let builds: Vec<Value> = e.builds.iter().filter_map(|b| b.profile.as_ref().map(|p| {
                let c = catalog::start_context(p, &hw, ctx);
                json!({"quant": b.quant, "file": b.file, "size": b.size, "have": have.contains(&b.file), "ctx": c, "plan": self.forecast(p, &hw, c, None)})
            })).collect();
            json!({"repo": e.repo, "title": e.title, "maker": e.maker, "about": e.about, "license": e.license, "good": e.good, "released": e.released, "builds": builds})
        }).collect();
        json!({"hw": hw, "exact": exact, "locals": locals, "shop": shop, "made": catalog::made(), "advice": catalog::advise(catalog::all(), &hw, ctx), "folders": self.folders(), "store": store.as_ref().ok(), "store_why": store.as_ref().err()})
    }

    pub fn call(self: &Arc<Self>, cmd: &str, a: &Value) -> Result<Value, String> {
        let s = |k: &str| a[k].as_str().unwrap_or("");
        let ok = Ok(Value::Null);
        match cmd {
            "state" => Ok(self.state()),
            "orb" => {
                let (mode, level) = self.orb();
                let s = self.panel.s.lock().unwrap();
                Ok(json!({"mode": mode, "level": level, "status": s.status, "ask": s.ask}))
            }
            c if c.starts_with("guard") => self.call_guard(c, a),
            "monitor" => {
                let (now, past) = self.monitor.look();
                let (requests, totals) = crate::requests::look();
                Ok(json!({"now": now, "past": past, "requests": requests, "totals": totals}))
            }
            "models" => Ok(self.models()),
            "plan" => {
                // Оценка при другом контексте — для файла на диске или варианта из каталога.
                let ctx = a["ctx"].as_u64().unwrap_or(16_384).clamp(1024, 1 << 21) as u32;
                let (hw, _) = self.tuned();
                if !s("path").is_empty() {
                    let l = self.known(s("path"))?;
                    self.memo.lock().unwrap().ctx.insert(key(&l.path), ctx);
                    self.save_memo();
                    return Ok(self.forecast(&l.profile, &hw, ctx, Some(&key(&l.path))));
                }
                let b = catalog::all().iter().filter(|e| e.repo == s("repo")).flat_map(|e| &e.builds).find(|b| b.quant == s("quant"));
                Ok(self.forecast(b.and_then(|b| b.profile.as_ref()).ok_or("Такой модели нет.")?, &hw, ctx, None))
            }
            "start" => self.launch(s("path"), a["ctx"].as_u64().unwrap_or(16_384).min(1 << 21) as u32).map(|_| Value::Null),
            "stop" => {
                let p = PathBuf::from(s("path"));
                let me = self.clone();
                spawn("stop", move || {
                    if me.is_light(&p) { me.light.stop(Is::Off, "Модель для команд выгружена.", false) } else { me.engine.stop(&p) }
                    me.told.lock().unwrap().clear();
                });
                ok
            }
            "forget" => {
                let p = PathBuf::from(s("path"));
                if self.engine.slot(&p).is_some_and(|x| x.state == RunState::Failed) {
                    self.engine.stop(&p);
                }
                ok
            }
            "download" => {
                let e: &Entry = catalog::all().iter().find(|e| e.repo == s("repo")).ok_or("Такой модели нет в каталоге.")?;
                let b = e.builds.iter().find(|b| b.quant == s("quant")).cloned().ok_or("Такого варианта нет.")?;
                self.download(&e.repo, &e.rev, &e.title, b).map(|id| json!(id))
            }
            "search" => self.hub.search(s("text")).map(|f| json!(f)),
            // Варианты найденной модели; оценка — для одного выбранного, по началу файла.
            "repo" => self.hub.builds(s("repo")).map(|(rev, b)| json!({"rev": rev, "builds": b})),
            "probe" => {
                let (rev, builds) = self.hub.builds(s("repo"))?;
                let b = builds.iter().find(|b| b.file == s("file")).ok_or("Такого варианта нет.")?;
                let p = self.hub.profile(s("repo"), &rev, b)?;
                let (hw, _) = self.tuned();
                let c = catalog::start_context(&p, &hw, self.cfg.read().unwrap().context);
                Ok(json!({"arch": p.arch, "ctx": c, "plan": self.forecast(&p, &hw, a["ctx"].as_u64().map_or(c, |x| x as u32), None)}))
            }
            "fetch" => {
                let (rev, builds) = self.hub.builds(s("repo"))?;
                let b = builds.into_iter().find(|b| b.file == s("file")).ok_or("Такого варианта нет.")?;
                let title = b.file.clone();
                self.download(s("repo"), &rev, &title, b).map(|id| json!(id))
            }
            "pause" => {
                self.job(a["id"].as_u64().unwrap_or(0), |j| j.stop.store(true, Ordering::SeqCst));
                ok
            }
            "resume" => {
                let j = self.jobs.lock().unwrap().iter().find(|j| j.id == a["id"].as_u64().unwrap_or(0)).cloned().ok_or("Этой загрузки уже нет.")?;
                self.download(&j.repo, &j.rev, &j.title, j.build).map(|id| json!(id))
            }
            // Убрать из списка; недокачанное удаляем, готовый файл — никогда.
            "drop" => {
                let mut jobs = self.jobs.lock().unwrap();
                if let Some(i) = jobs.iter().position(|j| Some(j.id) == a["id"].as_u64() && !["run", "check"].contains(&j.state)) {
                    let j = jobs.remove(i);
                    for p in &j.build.parts {
                        let _ = std::fs::remove_file(download::part(&j.path.with_file_name(p.local())));
                    }
                }
                drop(jobs);
                self.panel.touch();
                ok
            }
            "scan" => {
                let me = self.clone();
                spawn("scan", move || me.scan());
                ok
            }
            // Папку выбирает системное окно, путь приходит от него.
            "folder_add" => {
                let p = s("path");
                if !Path::new(p).is_dir() {
                    return Err("Такой папки нет.".into());
                }
                let mut f = self.cfg.read().unwrap().folders.clone();
                if !f.iter().any(|x| x == p) {
                    f.push(p.into());
                }
                self.set_folders(f)
            }
            "folder_drop" => {
                let mut f = self.cfg.read().unwrap().folders.clone();
                f.retain(|x| x != s("path"));
                self.set_folders(f)
            }
            "store" => {
                let p = s("path");
                if !Path::new(p).is_dir() {
                    return Err("Такой папки нет.".into());
                }
                if self.jobs.lock().unwrap().iter().any(|j| ["run", "check"].contains(&j.state)) {
                    return Err("Сначала дождитесь конца скачивания или остановите его.".into());
                }
                // Уже скачанные модели не теряются: прежняя папка остаётся в списке.
                if let Ok(old) = self.light.base() {
                    let old = old.to_string_lossy().into_owned();
                    let mut f = self.cfg.read().unwrap().folders.clone();
                    if old != p && !f.contains(&old) && self.found.lock().unwrap().iter().any(|l| l.path.starts_with(&old)) {
                        f.push(old);
                        self.set_folders(f)?;
                    }
                }
                let kept = self.light.file().ok().filter(|f| f.is_file());
                self.cfg.write().unwrap().light_dir = p.into();
                self.save("model", "light_dir", p);
                if let Some(f) = kept {
                    let f = f.to_string_lossy().into_owned();
                    self.cfg.write().unwrap().light_file = f.clone();
                    self.save("model", "light_file", f);
                }
                self.call("scan", &Value::Null)
            }
            "strata" => match self.strata.state(true) {
                Ok(st) => Ok(json!({"open": true, "models": st.models, "loaded": st.loaded.iter().map(|l| &l.1).collect::<Vec<_>>(), "job": st.job.as_ref().map(crate::strata::progress), "moving": st.moving})),
                Err(e) => Ok(json!({"open": false, "why": e.text})),
            },
            "strata_load" => {
                self.load_strata(s("id"), false);
                ok
            }
            "strata_drop" => {
                let me = self.clone();
                spawn("strata", move || {
                    if let Err(e) = me.brains.drop_strata() {
                        me.tell(&e.text);
                    }
                    me.told.lock().unwrap().clear();
                });
                ok
            }
            "offer" => {
                match self.panel.s.lock().unwrap().offer.clone().map(|o| o.1).as_deref() {
                    Some("light") => {}
                    Some("room") => {
                        self.make_room();
                        return ok;
                    }
                    Some("cli") => {
                        self.set("easy", &json!(format!("cli:{}", CLAUDE[2].0)))?;
                        self.set("hard", &json!(format!("cli:{}", CLAUDE[0].0)))?;
                        self.panel.no_offer();
                        return ok;
                    }
                    Some("guard_resume") => return self.call_guard("guard_resume", a),
                    Some("sound") => return Ok(json!("restart")),
                    Some(x) if x.starts_with("login ") => {
                        self.sub_login(&x[6..])?;
                        return ok;
                    }
                    Some(page) => return Ok(json!(page)), // открыть нужный раздел
                    None => return ok,
                }
                self.turn_light_on().map(|_| Value::Null)
            }
            "light_on" => self.turn_light_on().map(|_| Value::Null),
            "set" => self.set(s("key"), &a["value"]).map(|_| Value::Null),
            "providers" => Ok(self.cloud.show(!self.brains.key.lock().unwrap().is_empty())),
            "provider_add" => {
                if s("id") == cloud::CLAUDE_ID { self.set_key(s("key").trim())? } else { { let id = if a["more"] == true { self.cloud.another(s("id")) } else { s("id").into() }; drop(self.cloud.connect(&id, s("url"), s("key"), s("label"))?) } }
                self.sync_links();
                self.lists.fetch_add(1, Ordering::SeqCst);
                self.panel.touch();
                Ok(self.cloud.show(!self.brains.key.lock().unwrap().is_empty()))
            }
            "provider_model" => {
                self.noting(|| self.cloud.pick(s("id"), s("model")))?;
                self.told.lock().unwrap().clear();
                self.lists.fetch_add(1, Ordering::SeqCst);
                self.panel.touch();
                Ok(self.cloud.show(!self.brains.key.lock().unwrap().is_empty()))
            }
            "provider_drop" => {
                self.drop_provider(s("id"))?;
                self.sync_links();
                self.lists.fetch_add(1, Ordering::SeqCst);
                self.panel.touch();
                Ok(self.cloud.show(!self.brains.key.lock().unwrap().is_empty()))
            }
            // Страница поставщика в обычном браузере человека.
            "site" => {
                let url = cloud::page(s("id")).ok_or("Такой страницы нет.")?;
                self.desktop.open_url(&url).map(|_| Value::Null).map_err(|e| format!("Не получилось открыть страницу: {e}"))
            }
            // Снять модель с задачи, не удаляя ключ.
            "task_off" => self.task_off(s("what")).map(|t| json!(t)),
            "clear" => {
                if self.me.busy() {
                    return Err("Сначала дождитесь ответа или остановите меня.".into());
                }
                self.me.wipe();
                ok
            }
            "caption" => Ok(self.caption().map_or(Value::Null, |(id, text)| {
                let c = self.cfg.read().unwrap();
                json!({"id": id, "text": text, "theme": c.theme, "ink": c.caption_ink, "paper": c.caption_paper, "ink_alpha": c.caption_ink_alpha, "paper_alpha": c.caption_paper_alpha, "lang": c.ui_lang})
            })),
            // Показать окошко с ответом как есть: чтобы видеть цвета, которые выбирают.
            "caption_try" => {
                self.panel.caption(&self.ui("Так будет выглядеть текст ответа."));
                self.trying.store(true, Ordering::SeqCst);
                ok
            }
            // Перевод для окна. По-русски переводить нечего.
            "words" => Ok(if self.cfg.read().unwrap().ui_lang == "en" { serde_json::from_str(crate::lang::WORDS).unwrap_or_default() } else { json!([]) }),
            // Подписки: выполнен ли вход.
            "subs" => Ok(self.subs()),
            "sub_look" => {
                self.brains.cli.helper.search();
                self.brains.cli.helper.look();
                self.brains.cli.chatgpt.look();
                Ok(self.subs())
            }
            "sub_login" => {
                self.sub_login(s("who"))?;
                Ok(self.subs())
            }
            // Браузер не открылся сам: страница та же.
            "sub_page" => {
                let url = if s("who") == "claude" { self.brains.cli.helper.seen().url } else { self.brains.cli.chatgpt.seen().url };
                if url.is_empty() {
                    return Err("Страница входа уже закрыта. Нажмите «Войти» ещё раз.".into());
                }
                self.desktop.open_url(&url).map(|_| self.subs()).map_err(|e| format!("Не получилось открыть страницу: {e}"))
            }
            "sub_stop" => {
                if s("who") == "claude" { self.brains.cli.helper.stop() } else { self.brains.cli.chatgpt.stop_login() }
                Ok(self.subs())
            }
            // Долгий токен Claude из claude setup-token. Ни в журнал, ни в настройки он не попадает.
            "sub_token" => {
                self.brains.cli.helper.use_token(s("token"))?;
                self.brains.cli.close(); // открытое заранее держит прежний вход
                Ok(self.subs())
            }
            "sub_out" => {
                if s("who") == "claude" {
                    self.brains.cli.helper.forget()?;
                    self.brains.cli.close();
                } else {
                    self.brains.cli.chatgpt.logout();
                }
                Ok(self.subs())
            }
            "caption_hold" => {
                if let Some(c) = self.panel.note.lock().unwrap().as_mut() {
                    c.hold(a["on"].as_bool().unwrap_or(false), Instant::now());
                }
                ok
            }
            "caption_close" => {
                *self.panel.note.lock().unwrap() = None;
                self.panel.touch();
                ok
            }
            // Окно открыло другой раздел.
            "page" => {
                if let Some(id) = Some(s("id")).filter(|id| crate::window::page_name(id).is_some()) {
                    *self.page.lock().unwrap() = id.into();
                }
                ok
            }
            // Окно отвечает, что в нём сейчас написано.
            "looked" => {
                *self.look.1.lock().unwrap() = Some((a["id"].as_u64().unwrap_or(0), crate::ru::cut(s("text"), 6000)));
                ok
            }
            "prepare" => self.prepare(s("path")).map(|id| json!(id)),
            "key" => self.set_key(s("value").trim()).map(|_| Value::Null),
            "has_key" => Ok(json!(!self.brains.key.lock().unwrap().is_empty())),
            "choices" => Ok(self.choices()),
            "command" => {
                self.me.typed(s("text"));
                ok
            }
            "reply" => {
                self.me.reply(a["yes"].as_bool().unwrap_or(false));
                ok
            }
            "halt" => {
                self.me.stop();
                ok
            }
            "listen" => {
                self.me.called();
                ok
            }
            "mute" => {
                let on = a["on"].as_bool().unwrap_or(false);
                // Человек решил сам: возвращать микрофон за него защита не будет.
                self.hushed.store(false, Ordering::SeqCst);
                self.mute(on);
                ok
            }
            "chat" => self.chat(s("text"), a["think"].as_bool().unwrap_or(false)).map(|_| Value::Null),
            "chat_stop" => {
                self.talk_stop.store(true, Ordering::SeqCst);
                self.brains.cli.cut();
                ok
            }
            "chat_clear" => {
                let mut t = self.talk.lock().unwrap();
                if !t.busy {
                    *t = Talk::default();
                }
                drop(t);
                self.panel.touch();
                ok
            }
            "check" => {
                self.check();
                ok
            }
            "sample" => {
                if s("lang") == "en" { self.try_english() } else { self.try_voice() }
                ok
            }
            "reveal" => self.known(s("path")).and_then(|l| self.desktop.reveal(&l.path.to_string_lossy())).map(|_| Value::Null),
            // Показать, что приложим к обращению, и открыть страницу: отправляет человек сам.
            "report_log" => Ok(json!(crate::report::journal(&self.cfg.read().unwrap().home))),
            "report" => {
                let url = crate::report::page(s("what"), s("steps"), &crate::report::system())?;
                self.desktop.open_url(&url).map(|_| Value::Null).map_err(|e| format!("Не получилось открыть страницу: {e}"))
            }
            "releases" => self.desktop.open_url(&format!("https://github.com/{}/releases", crate::report::REPO)).map(|_| Value::Null),
            "open_log" => self.desktop.open_file(&self.cfg.read().unwrap().home.to_string_lossy()).map(|_| Value::Null),
            _ => self.call_extra(cmd, a),
        }
    }

    fn set_folders(self: &Arc<Self>, f: Vec<String>) -> Result<Value, String> {
        self.cfg.write().unwrap().folders = f.clone();
        self.save("model", "folders", toml_edit::Value::Array(f.into_iter().collect()));
        self.call("scan", &Value::Null)
    }

    /// Обновить список микрофонов в стороне: окно показывает прежний и не ждёт.
    fn look_at_mics(self: &Arc<Self>) {
        {
            let mut m = self.mics.lock().unwrap();
            if self.quiet || m.2.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                return;
            }
            m.2 = Some(Instant::now());
        }
        let a = self.clone();
        spawn("mics", move || {
            let (list, usual) = (speech::microphones(), speech::default_mic());
            let mut m = a.mics.lock().unwrap();
            let new = (m.0 != list || m.1 != usual).then(|| (m.0, m.1) = (list, usual)).is_some();
            drop(m);
            if new {
                a.lists.fetch_add(1, Ordering::SeqCst);
                a.panel.touch();
            }
        });
    }

    fn subs(&self) -> Value {
        let cli = &self.brains.cli;
        let mut x = serde_json::to_value(cli.chatgpt.seen()).unwrap_or_default();
        x["best"] = json!(cli.chatgpt.best());
        let mut c = serde_json::to_value(cli.helper.seen()).unwrap_or_default();
        c["limit"] = json!(cli.limit().map(crate::cli::opens));
        c["best"] = json!(CLAUDE[2].0);
        json!({"claude": c, "chatgpt": x})
    }

    /// Списки для настроек. Только то, что уже известно: раздел открывается сразу.
    fn choices(self: &Arc<Self>) -> Value {
        let c = self.cfg.read().unwrap().clone();
        let st = self.strata.seen();
        let one = |id: String, name: String| json!({"id": id, "name": name});
        let files: Vec<Local> = self.found.lock().unwrap().iter().filter(|l| l.error.is_empty() && !l.profile.foreign).cloned().collect();
        let mut easy: Vec<Value> = files.iter().filter(|l| l.size < 12_000_000_000).map(|l| one(format!("local:{}", l.path.display()), l.name.clone())).collect();
        // Strata — чужая программа, работать можно и без неё: видна, только пока открыта.
        if st.is_some() {
            easy.push(one("strata:".into(), "Та, что загружена в Strata".into()));
        } else if c.light == "off" {
            easy.push(one(format!("strata:{}", c.easy), if c.easy.is_empty() { "Не выбрана".into() } else { format!("Strata: {}", c.easy) }));
        }
        let paid = self.brains.cli.helper.ready();
        let cli: Vec<Value> = CLAUDE.iter().rev().filter(|_| paid).map(|(id, n)| one(format!("cli:{id}"), format!("{n} по подписке"))).collect();
        let chat: Vec<Value> = {
            let seen = self.brains.cli.chatgpt.seen();
            let mut v: Vec<Value> = seen.models.iter().map(|m| one(format!("cli:{}{}", chatgpt::PRE, m.id), format!("{} по подписке ChatGPT", m.name))).collect();
            // Выбранная раньше модель остаётся в списке, даже если ChatGPT её сейчас не показал.
            for id in [&c.cli, &c.hard.trim_start_matches("cli:").to_string()] {
                if let Some(m) = chatgpt::mine(id).filter(|m| !seen.models.iter().any(|x| x.id == *m)) {
                    v.push(one(format!("cli:{id}"), format!("{} по подписке ChatGPT", chatgpt::title(m))));
                }
            }
            v.dedup();
            v
        };
        // Для команд первой стоит самая лёгкая, для трудного — самая сильная.
        easy.splice(0..0, cli.iter().cloned().chain(chat.iter().rev().cloned()));
        let links: Vec<Value> = self.cloud.all().iter().map(|l| one(format!("api:{}", l.id), format!("{} (через интернет, по ключу)", l.name()))).collect();
        easy.extend(links.iter().cloned());
        let mut hard = vec![one("think".into(), if st.is_some() && c.cli.is_empty() && c.api.is_empty() { "Модель Strata с размышлением" } else if chatgpt::mine(&c.cli).is_some() { "Та же модель" } else { "Та же, с размышлением" }.into())];
        hard.extend(cli.iter().rev().cloned());
        hard.extend(chat.iter().cloned());
        hard.extend(files.iter().map(|l| one(format!("local:{}", l.path.display()), l.name.clone())));
        for m in st.iter().flat_map(|s| &s.models).filter(|m| m.ready) {
            easy.push(one(format!("strata:{}", m.id), format!("Strata: {}", m.name)));
            hard.push(one(format!("strata:{}", m.id), format!("Strata: {}", m.name)));
        }
        if let Some(id) = c.hard.strip_prefix("strata:").filter(|_| st.is_none()) {
            hard.push(one(c.hard.clone(), format!("Strata: {id}")));
        }
        hard.extend(links);
        let keyed = !self.brains.key.lock().unwrap().is_empty();
        hard.extend(CLAUDE.iter().filter(|(id, _)| keyed || c.hard == *id).map(|(id, n)| one(id.to_string(), format!("{n} (через интернет, по ключу)"))));
        hard.push(one("off".into(), "Не использовать".into()));
        let now = self.easy_now();
        let now = if c.api.is_empty() { now } else { format!("api:{}", c.api) };
        self.look_at_mics();
        let (mics, usual, _) = self.mics.lock().unwrap().clone();
        let mic = mics.iter().find(|m| speech::same_mic(&c.microphone, m)).cloned().unwrap_or_default();
        json!({"easy": easy, "easy_now": now, "hard": hard, "hard_now": c.hard, "mics": mics, "mic_now": mic, "mic_default": usual, "gpt": self.brains.cli.chatgpt.seen().models, "voices": VOICES.iter().map(|v| one(v.0.into(), format!("{}, {}", v.1, if config::man(v.0) { "мужской" } else { "женский" }))).collect::<Vec<_>>(), "voices_en": VOICES_EN.iter().map(|v| one(v.0.into(), format!("{}, {}, {}", v.1, if config::man(v.0) { "мужской" } else { "женский" }, if v.3 { "британский" } else { "американский" }))).collect::<Vec<_>>(), "en_have": models::have(&c.speech_home(), &c.voice_en), "light_ctx": CTX, "dir": SUBDIR})
    }

    pub fn close(&self) {
        log::info!("выход");
        self.guard.close();
        self.extras().docs.stop.store(true, Ordering::SeqCst);
        self.brains.cli.close();
        self.engine.close();
        let s = self.sound.lock().unwrap();
        if let Some(sp) = &s.speaker {
            sp.hush();
        }
        if let Some(m) = &s.mic {
            m.close();
        }
    }
}

/// Метка варианта «файл зрения» среди загрузок.
const EYES: &str = "mmproj";
/// Метка «исправленная копия» среди загрузок.
const COPY: &str = "copy";

// -- возможности по желанию ----------------------------------------------------------------------

impl App {
    pub fn extras(&self) -> &Arc<Extras> {
        &self.me.extras
    }

    /// Включить или выключить. Ответ — что сказать человеку; пусто — можно сразу выполнять просьбу.
    fn turn_extra(self: &Arc<Self>, id: &str, on: bool) -> Result<String, String> {
        let info = extras::info(id).ok_or("Такой возможности нет.")?;
        let x = self.extras();
        {
            let mut c = self.cfg.write().unwrap();
            c.extra.retain(|e| e != id);
            if on {
                c.extra.push(id.into());
                c.declined.retain(|e| e != id);
            }
        }
        let c = self.cfg.read().unwrap().clone();
        self.save("extra", "on", toml_edit::Value::Array(c.extra.iter().cloned().collect()));
        self.save("extra", "declined", toml_edit::Value::Array(c.declined.iter().cloned().collect()));
        log::info!("возможность «{}» {}", info.title, if on { "включена" } else { "выключена" });
        let said = match (id, on) {
            ("undo", _) => {
                x.journal.on.store(on, Ordering::SeqCst);
                x.journal.clear();
                "Готово. С этого момента я запоминаю свои действия и смогу вернуть всё как было."
            }
            ("dictation", false) => {
                self.me.end_dictation("Диктовка выключена.");
                ""
            }
            ("files", true) => {
                self.read_docs();
                if c.docs.is_empty() {
                    self.panel.offer("Выбрать папки с документами", "extras");
                    "Готово. Осталось выбрать папки с документами в разделе «Возможности»."
                } else {
                    "Готово. Читаю ваши файлы, спросите чуть позже."
                }
            }
            ("files", false) => {
                x.docs.forget();
                ""
            }
            ("sight", true) if self.brains.away().is_some() => "",
            ("sight", _) => {
                let ready = self.light.file().ok().and_then(|f| sight::beside(&f)).is_some();
                if ready {
                    self.light.stop(Is::New, "", false);
                    self.told.lock().unwrap().clear();
                }
                match on {
                    true if ready => "Готово. Перезапускаю модель, чтобы она начала видеть. Спросите через полминуты.",
                    // Сам ничего не скачивает: файл большой, решает человек.
                    true if self.eyes().is_some() => {
                        self.panel.offer("Загрузить файл зрения", "extras");
                        "Зрение включено. Осталось загрузить файл, около 0,7 ГБ: нажмите «Загрузить» в разделе «Возможности»."
                    }
                    true => "Зрение включено, но для этой модели команд файла зрения нет. Выберите для команд Qwen3.5-4B.",
                    false => "",
                }
            }
            ("owner", true) => {
                let a = self.clone();
                spawn("owner", move || a.know_owner());
                self.panel.offer("Записать мой голос", "extras");
                "Готово. Теперь откройте «Возможности» и прочитайте шесть фраз: так я запомню ваш голос."
            }
            ("owner", false) => {
                x.owner.learn(false);
                ""
            }
            ("game", false) => {
                self.rest(false);
                ""
            }
            _ => "",
        };
        self.panel.touch();
        Ok(said.into())
    }

    // -- зрение

    /// Файл зрения для выбранной модели команд, если каталог его знает.
    fn eyes(&self) -> Option<(&'static Entry, Build)> {
        let model = self.light.file().ok()?;
        let file = key(&model);
        let same = |e: &&Entry| e.builds.iter().any(|b| b.parts.len() == 1 && b.parts[0].local() == file);
        // Другая сборка той же модели: зрение подходит, если совпадают вид, ширина, число слоёв и словарь.
        let shape = |p: &Profile| (p.arch.clone(), p.embd, p.layers, p.vocab);
        let mine = || self.library.one(&model).map(|l| shape(&l.profile)).filter(|s| s.1 > 0);
        let e = catalog::all().iter().find(same).or_else(|| mine().and_then(|m| catalog::all().iter().find(|e| e.eyes.is_some() && e.builds.iter().any(|b| b.profile.as_ref().is_some_and(|p| shape(p) == m)))))?;
        let mut p = e.eyes.clone()?;
        p.name = sight::name_for(&model);
        Some((e, Build { quant: EYES.into(), file: format!("Зрение для {}", e.title), size: p.size, parts: vec![p], profile: None }))
    }
    fn get_eyes(self: &Arc<Self>) -> Result<(), String> {
        let (e, b) = self.eyes().ok_or("Для выбранной модели команд нет файла зрения. Выберите для команд Qwen3.5-4B.")?;
        self.download(&e.repo, &e.rev, &b.file.clone(), b).map(drop)
    }

    // -- голос хозяина

    /// Загрузить узнавание и поставить его на входе микрофона.
    fn know_owner(self: &Arc<Self>) {
        let home = self.cfg.read().unwrap().speech_home();
        let tell = |t: &str| {
            *self.lesson.lock().unwrap() = t.into();
            self.panel.touch();
        };
        if !self.extras().owner.loaded() {
            if let Err(e) = models::extra(&home, models::SPK, &tell).and_then(|root| self.extras().owner.load(&root)) {
                log::error!("узнавание голоса: {e}");
                return tell(&e);
            }
        }
        tell("");
        let a = Arc::downgrade(self);
        if let Some(m) = &self.sound.lock().unwrap().mic {
            *m.judge.lock().unwrap() = Some(Arc::new(move |audio, echo| a.upgrade().is_none_or(|a| a.is_owner(audio, echo))));
        }
    }

    /// Пропустить ли фразу дальше. Во время записи образца все фразы идут в образец.
    fn is_owner(&self, audio: &[f32], echo: bool) -> bool {
        let o = &self.extras().owner;
        if echo && o.learned().is_some() {
            return false;
        }
        let said = match o.teach(audio) {
            owner::Learn::Off => {
                let c = self.cfg.read().unwrap();
                return !c.has("owner") || o.mine(audio, &c.owner_level).unwrap_or(true);
            }
            owner::Learn::Bad(why) => why,
            owner::Learn::More(_) => "",
            owner::Learn::Done => {
                self.panel.no_offer();
                self.tell("Запомнил ваш голос. Теперь слушаюсь только вас.");
                self.chime();
                ""
            }
        };
        *self.lesson.lock().unwrap() = said.into();
        self.panel.touch();
        false
    }
    fn chime(&self) {
        if let Some(s) = &self.sound.lock().unwrap().speaker {
            s.chime();
        }
    }

    // -- игра

    /// Освободить видеопамять на время игры или вернуть всё, что работало.
    pub fn rest(self: &Arc<Self>, on: bool) {
        if self.extras().resting.swap(on, Ordering::SeqCst) == on {
            return;
        }
        let a = self.clone();
        spawn("game", move || {
            let mut was = a.after_game.lock().unwrap(); // «верни модель» во время выгрузки подождёт её конца
            if a.extras().resting.load(Ordering::SeqCst) != on {
                return; // пока ждали очереди, передумали
            }
            if on {
                *was = Default::default();
                for s in a.engine.slots() {
                    if !a.is_light(&s.path) {
                        was.0.push((s.path.clone(), s.ctx));
                        a.engine.stop(&s.path);
                    }
                }
                a.light.stop(Is::New, "", false);
                was.1 = a.strata.state(true).ok().and_then(|s| s.loaded.first().map(|l| l.1.clone()));
                if was.1.is_some() {
                    if let Err(e) = a.brains.drop_strata() {
                        log::warn!("модель Strata не выгрузилась: {}", e.text);
                        was.1 = None;
                    }
                }
                log::info!("игровой режим: память освобождена");
                a.tell("Игровой режим: модель выгружена, видеопамять свободна. Быстрые команды работают.");
            } else {
                let (slots, strata) = std::mem::take(&mut *was);
                if let Some(id) = strata {
                    if let Err(e) = a.brains.put(&id, &|t, p| a.panel.status(&p.map_or(t.to_string(), |p| format!("{t}: {p}%")), "busy"), true) {
                        a.tell(&format!("Модель Strata не вернулась. {}", e.text));
                    }
                }
                for (path, ctx) in slots {
                    if let Err(e) = a.launch(&path.to_string_lossy(), ctx) {
                        a.tell(&e);
                    }
                }
                log::info!("игровой режим закончен");
                a.tell("Игровой режим закончен, модель возвращается.");
            }
            a.told.lock().unwrap().clear();
            a.idle();
        });
    }

    // -- по часам

    fn tend_extras(self: Arc<Self>) {
        let (mut watch, mut n) = (extras::game::Watch::default(), 0u64);
        self.read_docs();
        while !self.engine.closing() {
            std::thread::sleep(Duration::from_millis(500));
            n += 1;
            // Сбой в одном напоминании не должен заглушить остальные.
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.me.tick(extras::store::now()))).is_err() {
                log::error!("сбой в напоминаниях");
            }
            if n % 4 == 0 && self.cfg.read().unwrap().has("game") {
                let now = if watch.playing.is_some() { None } else { self.desktop.game() };
                match watch.step(now, |pid| self.desktop.running(pid), Instant::now()) {
                    extras::game::Step::Start(name) => {
                        log::info!("замечена игра: {name}");
                        self.rest(true);
                    }
                    extras::game::Step::End => self.rest(false),
                    extras::game::Step::Same => {}
                }
            }
            if n % 2400 == 0 && !self.extras().resting.load(Ordering::SeqCst) {
                self.read_docs(); // раз в двадцать минут: новые и изменённые файлы
            }
        }
    }

    fn read_docs(self: &Arc<Self>) {
        let ready = |a: &App| {
            let c = a.cfg.read().unwrap();
            (c.has("files") && !c.docs.is_empty()).then(|| c.docs.iter().map(PathBuf::from).collect::<Vec<_>>())
        };
        if ready(self).is_none() {
            return;
        }
        let a = self.clone();
        spawn("documents", move || loop {
            let Some(f) = ready(&a) else { return };
            a.extras().docs.refresh(&f);
            a.panel.touch();
            if !a.extras().docs.wants_more() {
                return;
            }
        });
    }

    fn set_docs(self: &Arc<Self>, f: Vec<String>) -> Result<Value, String> {
        self.cfg.write().unwrap().docs = f.clone();
        self.save("extra", "documents", toml_edit::Value::Array(f.iter().cloned().collect()));
        if f.is_empty() {
            self.extras().docs.forget();
        } else {
            self.panel.no_offer();
        }
        self.read_docs();
        self.panel.touch();
        Ok(Value::Null)
    }

    // -- окно

    fn show_extras(&self) -> Value {
        let (x, c) = (self.extras(), self.cfg.read().unwrap().clone());
        let model = self.light.file().ok();
        let have = model.as_ref().and_then(|f| sight::beside(f));
        let shop = self.eyes();
        let job = self.jobs.lock().unwrap().iter().find(|j| j.quant == EYES && j.state != "done").cloned();
        let now = remind::local(extras::store::now());
        json!({
            "list": extras::ALL.iter().map(|i| json!({"id": i.id, "icon": i.icon, "title": i.title, "about": if cfg!(target_os = "macos") { i.about.replace("Проводнике", "Finder") } else { i.about.into() }, "say": i.say, "needs": i.needs, "on": c.has(i.id)})).collect::<Vec<_>>(),
            "misses": self.me.misses.all().len(),
            "stress": x.stress.all().iter().map(|(w, a)| json!({"word": w, "look": extras::stress::look(w, *a)})).collect::<Vec<_>>(),
            "facts": x.memory.all(), "own": x.own.all(),
            "reminders": x.reminders.all().iter().map(|i| json!({"id": i.id, "text": remind::row(i, now)})).collect::<Vec<_>>(),
            "docs": {"folders": c.docs, "look": x.docs.look()},
            "sight": {"cloud": self.brains.away(), "model": self.light.name(), "have": have.is_some(), "works": self.light.run().is_some_and(|r| r.sees), "size": shop.as_ref().map(|s| s.1.size), "job": job},
            "owner": {"known": x.owner.known(), "at": x.owner.at(), "learned": x.owner.learned(), "need": owner::NEED, "read": owner::READ, "read_en": owner::READ_EN, "note": *self.lesson.lock().unwrap(), "last": x.owner.last(), "level": c.owner_level, "mic": self.sound.lock().unwrap().mic.is_some()},
            "game": {"resting": x.resting.load(Ordering::SeqCst)},
            "undo": x.journal.list(),
        })
    }

    fn call_extra(self: &Arc<Self>, cmd: &str, a: &Value) -> Result<Value, String> {
        let x = self.extras();
        let s = |k: &str| a[k].as_str().unwrap_or("");
        let id = a["id"].as_u64();
        let need = || id.ok_or_else(|| "Записи уже нет.".to_string());
        let r = match cmd {
            "extras" => return Ok(self.show_extras()),
            "miss" => return self.me.miss().map(|t| {
                let t = self.me.local(&t);
                self.panel.answer(&t);
                json!(t)
            }),
            "misses" => return Ok(json!({"n": self.me.misses.all().len(), "text": self.me.misses.text()})),
            "misses_clear" => self.me.misses.clear(),
            "extra" => return self.turn_extra(s("id"), a["on"].as_bool().unwrap_or(false)).map(|t| json!(t)),
            "fact_add" => x.memory.add(s("text")).map(drop),
            "fact_drop" => x.memory.remove(&[need()?]).map(drop),
            "own_save" => {
                let steps = serde_json::from_value(a["steps"].clone()).map_err(|_| "Шаги записаны неверно.")?;
                x.own.save(id, s("phrase"), steps).map(drop)
            }
            "stress_add" => x.stress.add(s("text")),
            "stress_drop" => x.stress.set(s("word"), None).map(drop),
            "own_drop" => x.own.remove(need()?).map(drop),
            "remind_add" => {
                // Можно писать и без слова «напомни»: «завтра в девять позвонить маме».
                let now = remind::local(extras::store::now());
                let ask = remind::parse(s("text"), now).filter(|r| matches!(r, remind::Ask::Set(_))).or_else(|| remind::parse(&format!("напомни {}", s("text")), now));
                match ask {
                    Some(remind::Ask::Set(n)) => x.reminders.add(remind::unix(n.at), &n.text, n.every, n.timer).map(drop),
                    _ => Err("Не понял время. Напишите, например: завтра в 9 позвонить маме.".into()),
                }
            }
            "remind_drop" => x.reminders.remove(&[need()?]).map(drop),
            "notice" => match a["snooze"].as_u64() {
                Some(sec) => return x.snooze(id, sec.clamp(60, 86_400)).map(|t| json!(t)),
                None => {
                    x.drop_notice(need()?);
                    Ok(())
                }
            },
            "docs_add" => {
                let p = s("path");
                if !Path::new(p).is_dir() {
                    return Err("Такой папки нет.".into());
                }
                let mut f = self.cfg.read().unwrap().docs.clone();
                if !f.iter().any(|x| x == p) {
                    f.push(p.into());
                }
                return self.set_docs(f);
            }
            "docs_drop" => {
                let mut f = self.cfg.read().unwrap().docs.clone();
                f.retain(|x| x != s("path"));
                return self.set_docs(f);
            }
            "docs_read" => {
                self.read_docs();
                Ok(())
            }
            "sight_get" => self.get_eyes(),
            "owner_learn" => {
                let on = a["on"].as_bool().unwrap_or(false);
                if on && self.sound.lock().unwrap().mic.is_none() {
                    return Err("Микрофон не запущен.".into());
                }
                if on && !x.owner.loaded() {
                    return Err("Узнавание голоса ещё загружается. Повторите через несколько секунд.".into());
                }
                if on && self.muted() {
                    self.call("mute", &json!({"on": false}))?;
                }
                self.lesson.lock().unwrap().clear();
                x.owner.learn(on);
                Ok(())
            }
            "owner_forget" => x.owner.forget(),
            "dictation" => {
                if a["on"].as_bool().unwrap_or(false) { x.dictation.set(true); } else { self.me.end_dictation("Диктовка закончена.") }
                Ok(())
            }
            "game" => {
                self.rest(a["on"].as_bool().unwrap_or(false));
                Ok(())
            }
            // Только файлы, на которые сама же сослалась.
            "file_open" | "file_show" => {
                let p = PathBuf::from(s("path"));
                if !self.panel.s.lock().unwrap().lines.iter().any(|l| l.files.contains(&p)) {
                    return Err("Этого файла нет в ответах.".into());
                }
                if cmd == "file_open" { self.desktop.open_file(s("path")) } else { self.desktop.reveal(s("path")) }
            }
            _ => Err(format!("Нет команды {cmd}")),
        };
        r?;
        self.panel.touch();
        Ok(Value::Null)
    }
}

/// Имя для английского голоса: «Кира» -> «Kira».
fn english_name(name: &str) -> String {
    let l = crate::ru::latin(name);
    let mut c = l.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn key(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn raw(hw: &Hardware) -> Hardware {
    let c = estimate::card(&hw.gpu).unwrap_or((0.0, 0.0, ""));
    Hardware { gpu_read: c.0, gpu_write: c.1, ..hw.clone() }
}

/// Время для журнала, местное: «2026-12-24 05:30:01».
pub fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}
