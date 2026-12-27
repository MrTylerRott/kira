//! Защита целиком: настройки, цикл «событие → запрет → проверка → решение», журнал, счётчики и сообщения.
//!
//! Слов для человека здесь нет: наружу выходят коды и подключения, а говорит с человеком программа.

use super::geo::Geo;
use super::journal::{Journal, Kind};
use super::keep::{ms, Store};
use super::meter::Meter;
use super::policy::{Back, Family, Held, Mode, Net, Policy, Rules, Scope, Status, Verdict};
use super::probe::{self, Plan, Seen};
use super::profile::{self, Profile};
use super::registry::{self, Link, Place};
use super::state::State;
use super::tunnel::{Event, Tunnel};
use super::upstream::{self, Proxy};
use super::watch::{self, Hint, Print};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

/// Что считать сменой сети.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sense {
    /// любое сообщение системы
    High,
    /// сменился адрес, интерфейс, шлюз или прокси
    #[default]
    Normal,
    /// сменился сам интерфейс или шлюз
    Low,
}
/// О чём сообщать.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tell {
    /// сеть меняется, идёт проверка
    pub network: bool,
    pub stopped: bool,
    pub vpn: bool,
    pub back: bool,
    pub local: bool,
    /// проверить не вышло
    pub trouble: bool,
}
impl Default for Tell {
    fn default() -> Self {
        Tell { network: false, stopped: true, vpn: true, back: true, local: true, trouble: true }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub rules: Rules,
    /// включена ли была защита и в каком режиме до локального: к этому возвращаемся
    pub was: (bool, Mode),
    /// первую настройку уже показывали
    pub greeted: bool,
    pub profile: String,
    pub profiles: Vec<Profile>,
    pub at_start: bool,
    /// реагировать на события сети; выключено — остаётся только проверка по времени
    pub events: bool,
    pub sense: Sense,
    pub notify: bool,
    pub tell: Tell,
    pub sound: bool,
    pub voice: bool,
    /// на время запрета перестать слушать
    pub mute: bool,
    /// запасные модели на этом компьютере по порядку; пусто — какая есть
    pub locals: Vec<String>,
    /// как часто проверять без событий, секунд
    pub every_s: u32,
    /// сколько верить удачной проверке, секунд
    pub fresh_s: u32,
    pub limit_s: u32,
    /// быстрых повторов после неудачи
    pub tries: u32,
    /// сколько удачных проверок подряд нужно после смены сети
    pub need: u32,
    /// сколько ещё подождать перед возвращением, секунд
    pub delay_s: u32,
    pub v4: bool,
    pub v6: bool,
    /// спрашивать ли адрес у внешнего сайта вообще
    pub probe: bool,
    /// с какого сайта начинать: 0 — сам, дальше по списку
    pub site: usize,
    /// свой сайт, который отвечает адресом; пусто — общие
    pub endpoint: String,
    pub proxies: BTreeMap<String, String>,
    /// обновлять базу стран раз в месяц
    pub renew: bool,
    pub log: bool,
    pub days: u32,
    pub hide_ip: bool,
    pub hide_net: bool,
    /// сочетание клавиш аварийной остановки; пусто — нет
    pub key: String,
    /// подключения, которые защита уже видела
    pub known: Vec<String>,
    /// файл настроек был испорчен: правила заводские, и до слова человека всё закрыто
    pub lost: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            rules: Rules::default(), was: (false, Mode::Block), greeted: false, profile: "standard".into(), profiles: vec![], at_start: true, events: true, sense: Sense::Normal, notify: true, tell: Tell::default(), sound: false, voice: false, mute: false, locals: vec![],
            every_s: 300, fresh_s: 600, limit_s: 5, tries: 3, need: 1, delay_s: 0, v4: true, v6: true, probe: true, site: 0, endpoint: String::new(), proxies: Default::default(), renew: true, log: true, days: 7, hide_ip: true, hide_net: false, key: String::new(), known: vec![], lost: false,
        }
    }
}

/// О чём пора сказать человеку.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// сеть сменилась, проверяем
    Network,
    Stopped,
    Vpn,
    Trouble,
    Back,
    /// сеть подходит, нужно согласие
    Ask,
    /// нарушение есть, но человек просил только предупреждать
    Warn,
    /// сеть меняется слишком часто
    Shaky,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct News {
    pub topic: Topic,
    pub links: Vec<&'static str>,
    pub verdict: Option<Verdict>,
    pub back: Back,
}
/// То же сообщение не чаще.
const SAME: Duration = Duration::from_secs(60);
/// Больше трёх перемен за это время — сеть нестабильна: скажем об этом один раз.
const SHAKY: Duration = Duration::from_secs(300);

#[derive(Default)]
struct Told {
    /// правила, при которых сказано последнее
    rules: Option<Rules>,
    /// по каждому подключению: последнее решение
    last: HashMap<&'static str, Verdict>,
    /// о чьей остановке человеку сказали
    stopped: Vec<&'static str>,
    news: HashMap<String, Instant>,
    turns: Vec<Instant>,
    shaky: Option<Instant>,
    country: Option<String>,
    ip: Option<std::net::IpAddr>,
}
#[derive(Clone, Default)]
pub struct Last {
    pub seen: Seen,
    /// мс от 1970; 0 — ещё не удавалась
    pub at: u64,
    pub took_ms: f64,
    pub fails: u32,
    /// источники назвали разные страны
    pub split: bool,
}
/// Замеры последней смены сети: для отчёта и окна.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Pace {
    /// от сигнала системы до закрытого допуска и оборванных соединений
    pub shut_ms: f64,
    pub cut: usize,
    pub ip_ms: f64,
    pub geo_ms: f64,
    /// от сигнала до решения
    pub whole_ms: f64,
}
/// Общее состояние одним словом.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Protected,
    Checking,
    /// работает, но не всё: причины — рядом
    Limited,
    Blocked,
    Local,
    Disabled,
    Error,
}
type Hook<T> = Mutex<Arc<T>>;
#[derive(Default)]
struct Bell {
    hint: Option<(Hint, Instant)>,
    want: bool,
    close: bool,
}
type Cut = dyn Fn(&dyn Fn(&str) -> bool) -> Vec<&'static str> + Send + Sync;
pub struct Guard {
    /// с какого времени работает программа
    pub began: Instant,
    home: PathBuf,
    pub state: Arc<State>,
    pub door: Option<Arc<Tunnel>>,
    keep: Store<Settings>,
    /// остановка действует, хотя записать её на диск не вышло
    forced: AtomicBool,
    pub journal: Journal,
    pub meter: Meter,
    geo: RwLock<Option<Arc<Geo>>>,
    renewing: AtomicBool,
    /// сколько соединений оборвал последний запрет
    torn: AtomicUsize,
    /// система не дала событий: сеть смотрим раз в две секунды
    pub deaf: AtomicBool,
    pub last: Mutex<Last>,
    pub pace: Mutex<Pace>,
    print: Mutex<Print>,
    bell: (Mutex<Bell>, Condvar),
    told: Mutex<Told>,
    /// куда ходить за адресом вместо настоящих сайтов — для проверок
    pub sites: Mutex<Option<Vec<(String, String)>>>,
    /// сколько помнить перемены, решая, что сеть нестабильна
    pub shaky: Mutex<Duration>,
    /// отменить идущие просьбы подключений, которым больше нельзя; ответ — чьи отменены
    pub on_cut: Hook<Cut>,
    /// окну пора обновиться
    pub on_change: Hook<dyn Fn() + Send + Sync>,
    pub on_news: Hook<dyn Fn(&News) + Send + Sync>,
}
static HERE: OnceLock<std::sync::Weak<Guard>> = OnceLock::new();
/// Защита этой программы, если она запущена.
pub fn here() -> Option<Arc<Guard>> {
    HERE.get()?.upgrade()
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(f) {
        log::error!("защита: поток не запустился: {e}");
    }
}
/// Код состояния, как он пишется в журнал.
pub fn code(s: Status) -> String {
    serde_json::to_value(s).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}
fn mode_code(r: &Rules) -> String {
    if !r.on { return "disabled".into() }
    serde_json::to_value(r.mode).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

impl Guard {
    pub fn open(home: &Path) -> Arc<Self> {
        let keep: Store<Settings> = Store::open(home, "guard.json");
        let s = keep.get();
        let broken = keep.broken;
        let state = State::new(Rules::default());
        let print = watch::print();
        state.set_roads(print.roads.clone());
        let door = Tunnel::start(state.clone(), upstream::dial()).inspect_err(|e| log::error!("дверь защиты: {e}")).ok();
        let g = Arc::new(Guard {
            began: Instant::now(), home: home.into(), state, door, keep, forced: AtomicBool::new(false), journal: Journal::open(home), meter: Meter::open(home), geo: RwLock::new(None), renewing: AtomicBool::new(false), torn: AtomicUsize::new(0), deaf: AtomicBool::new(false), last: Default::default(), pace: Default::default(), print: Mutex::new(print), bell: Default::default(), told: Default::default(),
            sites: Mutex::new(None), shaky: Mutex::new(SHAKY), on_cut: Mutex::new(Arc::new(|_| vec![])), on_change: Mutex::new(Arc::new(|| {})), on_news: Mutex::new(Arc::new(|_| {})),
        });
        g.apply(&s);
        if broken {
            // Какие были правила и не было ли остановки, уже не узнать: закрываем, пока человек не посмотрит.
            g.journal.add(Kind::Error, &[], "settings");
            let _ = g.stop_as(true, |s| (s.lost, s.greeted) = (true, true));
        }
        let w = Arc::downgrade(&g);
        *g.state.on_shut.lock().unwrap() = Arc::new(move || if let Some(g) = w.upgrade() { g.shut() });
        if let Some(d) = &g.door {
            let w = Arc::downgrade(&g);
            *d.on_event.lock().unwrap() = Arc::new(move |e| if let Some(g) = w.upgrade() { g.heard(e) });
        }
        super::install(g.door.clone());
        let _ = HERE.set(Arc::downgrade(&g));
        g
    }
    /// Начать следить за сетью.
    pub fn start(self: &Arc<Self>) {
        let w = Arc::downgrade(self);
        if let Err(e) = watch::listen(Arc::new(move |h| if let Some(g) = w.upgrade() { g.ring(h) })) {
            log::warn!("события сети недоступны, остаётся проверка раз в две секунды: {e}");
            self.deaf.store(true, Ordering::SeqCst);
            self.journal.add(Kind::Error, &[], "events");
        }
        self.state.beat();
        // Пока человек не включил защиту, никого о его адресе не спрашиваем.
        if self.keep.get().at_start && self.watching() {
            if self.asks() {
                let me = self.clone();
                spawn("guard-base", move || drop(me.geo())); // база читается, пока идёт ответ об адресе
            }
            self.bell.0.lock().unwrap().want = true;
        }
        let me = self.clone();
        spawn("guard-tend", move || me.tend());
    }
    pub fn close(&self) {
        self.bell.0.lock().unwrap().close = true;
        self.bell.1.notify_all();
        self.journal.tend(self.keep.get().days, self.keep.get().log, true);
        self.meter.tend(true);
    }
    pub fn settings(&self) -> Settings {
        let mut s = self.keep.get();
        s.rules.stop |= self.forced.load(Ordering::SeqCst);
        s
    }
    pub fn print(&self) -> Print {
        self.print.lock().unwrap().clone()
    }
    fn touch(&self) {
        let f = self.on_change.lock().unwrap().clone();
        f();
    }

    // -- подключения -------------------------------------------------------------------------

    /// Программа прислала нынешний список подключений: новые берём под защиту, перемены записываем и сразу учитываем.
    pub fn sync(self: &Arc<Self>, links: Vec<Link>) {
        let was = registry::all();
        if was.len() == links.len() && was.iter().zip(&links).all(|(a, b)| **a == *b) {
            return;
        }
        registry::set(links);
        let now = registry::all();
        let ai = |l: &&Arc<Link>| l.kind == registry::Kind::Ai && l.place != Place::Device;
        let gone: Vec<&'static str> = was.iter().filter(ai).filter(|l| !now.iter().any(|x| x.id == l.id)).map(|l| l.id).collect();
        let moved: Vec<&'static str> = now.iter().filter(ai).filter(|l| was.iter().any(|x| x.id == l.id && (x.host != l.host || x.place != l.place || x.auth != l.auth))).map(|l| l.id).collect();
        let known = self.keep.get().known;
        let new: Vec<&'static str> = now.iter().filter(ai).filter(|l| !known.iter().any(|k| k == l.id)).map(|l| l.id).collect();
        for (l, what) in [(&gone, "gone"), (&moved, "changed"), (&new, "new")] {
            if !l.is_empty() { self.journal.add(Kind::Link, l, what) }
        }
        if !new.is_empty() || !gone.is_empty() {
            let r = self.keep.edit(|s| {
                // Удалённое забываем вместе с правилами: подключённое снова начнёт с общих.
                s.known.retain(|k| !gone.iter().any(|g| g == k));
                s.rules.links.retain(|k| !gone.iter().any(|g| g == k));
                gone.iter().for_each(|g| { s.rules.each.remove(*g); s.proxies.remove(*g); });
                s.known.extend(new.iter().map(|n| n.to_string()));
                if s.rules.fresh { s.rules.links.extend(new.iter().map(|n| n.to_string())) }
                s.rules.tidy();
                s.clone()
            });
            match r { Ok(s) => self.apply(&s), Err(e) => log::warn!("защита: {e}") }
        }
        // Адрес подключения сменился — идущее по прежнему адресу пересматриваем.
        self.state.set_rules(|_| {});
        self.review();
        if self.watching() && !matches!(self.state.net(), Net::Known { .. }) { self.want() }
        self.touch();
    }
    /// Нейросети за пределами этого компьютера.
    pub fn away(&self) -> Vec<Arc<Link>> {
        registry::all().into_iter().filter(|l| l.kind == registry::Kind::Ai && l.place != Place::Device).collect()
    }
    fn present(&self) -> Vec<&'static str> {
        self.away().iter().map(|l| l.id).collect()
    }

    // -- настройки --------------------------------------------------------------------------

    fn apply(&self, s: &Settings) {
        upstream::set_own(s.proxies.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        *self.state.fresh.lock().unwrap() = Duration::from_secs(s.fresh_s.clamp(30, 3600) as u64);
        let mut r = s.rules.clone();
        r.stop |= self.forced.load(Ordering::SeqCst);
        let auto = r.back == Back::Auto && r.each.values().all(|r| r.back.is_none_or(|b| b == Back::Auto));
        self.state.set_rules(|x| *x = r);
        // Ждать больше некому: старый вопрос о смене сети снимается сам.
        if auto && self.state.held() == [Held::Network] {
            self.state.resume();
        }
    }
    /// Изменить настройки: сохраняются сразу и сразу действуют — на то, что уже идёт, тоже.
    pub fn edit(self: &Arc<Self>, f: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        self.edit_by(true, f)
    }
    /// follow: перемена руками — профиль решает, остался ли он собой.
    fn edit_by(self: &Arc<Self>, follow: bool, f: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        let was = self.keep.get();
        let now = self.keep.edit(|s| {
            f(s);
            s.rules.tidy();
            (s.every_s, s.fresh_s, s.limit_s, s.tries, s.days) = (s.every_s.clamp(60, 3600), s.fresh_s.clamp(60, 3600), s.limit_s.clamp(2, 20), s.tries.min(10), s.days.clamp(1, 90));
            (s.need, s.delay_s) = (s.need.clamp(1, 5), s.delay_s.min(300));
            if follow { profile::follow(s) }
            s.clone()
        })?;
        if now == was {
            return Ok(now);
        }
        let (a, b) = (&was.rules, &now.rules);
        if a.on != b.on {
            self.journal.add(if b.on { Kind::On } else { Kind::Off }, &[], "");
        }
        if b.stop && !a.stop {
            self.journal.tell(Kind::Stop, &[], "", "", "cut", "");
        } else if a.stop && !b.stop {
            self.journal.add(Kind::Resume, &[], "");
        }
        if a.nap != b.nap {
            let now = ms();
            if b.nap > now { self.journal.add(Kind::NapOn, &[], &((b.nap - now).div_ceil(60_000)).to_string()) } else { self.journal.add(Kind::NapOff, &[], "") }
        }
        if b.on && (a.mode != b.mode || !a.on) {
            self.journal.add(Kind::Mode, &[], &mode_code(b));
        }
        if was.profile != now.profile {
            self.journal.add(Kind::Profile, &[], if profile::READY.contains(&now.profile.as_str()) { &now.profile } else { "own" });
        }
        if a.blocked != b.blocked || a.allowed != b.allowed {
            self.journal.add(Kind::Countries, &[], &(if b.mode == Mode::Allow { &b.allowed } else { &b.blocked }).join(" "));
        }
        // Всё остальное, кроме уже записанного выше.
        let rest = |r: &Rules| Rules { on: false, mode: Mode::Block, blocked: vec![], allowed: vec![], stop: false, nap: 0, ..r.clone() };
        if (rest(a) != rest(b) || was.proxies != now.proxies) && was.greeted {
            self.journal.add(Kind::Rules, &[], "");
        }
        self.apply(&now);
        // Прокси другой — и страна за ним другая; после паузы и включения прежний ответ тоже не годится.
        if was.proxies != now.proxies || (a.nap > ms() && b.nap <= ms()) {
            self.state.changed();
        }
        self.review();
        if self.watching() && (!matches!(self.state.net(), Net::Known { .. }) || self.state.old() || (self.asks() && self.last.lock().unwrap().at == 0)) {
            self.want();
        }
        self.touch();
        Ok(now)
    }
    /// Включить или выключить защиту.
    pub fn turn(self: &Arc<Self>, on: bool) -> Result<Settings, String> {
        self.edit(|s| (s.greeted, s.rules.on, s.rules.nap) = (true, on, 0))
    }
    pub fn local_only(self: &Arc<Self>, on: bool) -> Result<Settings, String> {
        self.edit(|s| {
            let now = s.rules.on && s.rules.mode == Mode::LocalOnly;
            if on && !now {
                s.was = (s.rules.on, s.rules.mode);
                (s.rules.on, s.rules.mode, s.rules.nap) = (true, Mode::LocalOnly, 0);
            } else if !on && now {
                (s.rules.on, s.rules.mode) = if s.was.1 == Mode::LocalOnly { (false, Mode::Block) } else { s.was };
            }
        })
    }
    /// Аварийная остановка. Снимает её только человек, и перезапуск её не снимает.
    pub fn stop(self: &Arc<Self>, on: bool) -> Result<Settings, String> {
        self.stop_as(on, |_| {})
    }
    fn stop_as(self: &Arc<Self>, on: bool, more: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        // Действует раньше записи на диск и независимо от неё.
        if on {
            self.forced.store(true, Ordering::SeqCst);
            self.state.set_rules(|r| r.stop = true);
        }
        let r = self.edit(|s| {
            s.rules.stop = on;
            if !on { s.rules.stopped.clear(); s.lost = false }
            more(s);
        });
        if r.is_ok() {
            self.forced.store(false, Ordering::SeqCst);
            self.apply(&self.keep.get());
        } else if on {
            self.journal.tell(Kind::Stop, &[], "", "", "cut", "");
            self.touch();
        }
        r
    }
    /// Остановить или вернуть отдельные подключения.
    pub fn stop_some(self: &Arc<Self>, ids: &[String], on: bool) -> Result<Settings, String> {
        self.edit(|s| {
            s.rules.stopped.retain(|x| !ids.contains(x));
            if on { s.rules.stopped.extend(ids.iter().cloned()) }
        })
    }
    /// Приостановить саму защиту: на это время правила не действуют. 0 — вернуть сейчас.
    pub fn nap(self: &Arc<Self>, minutes: u32) -> Result<Settings, String> {
        let until = if minutes == 0 { 0 } else { ms() + minutes.min(24 * 60) as u64 * 60_000 };
        self.edit(|s| s.rules.nap = until)
    }
    /// Вернуться к внешним подключениям, когда это ждало согласия человека.
    pub fn resume(self: &Arc<Self>) {
        self.state.resume();
        self.review();
        self.touch();
    }
    /// Перейти на профиль, готовый или свой.
    pub fn choose(self: &Arc<Self>, name: &str) -> Result<Settings, String> {
        let mut done = Ok(());
        let r = self.edit_by(false, |s| {
            done = profile::choose(s, name);
            s.rules.on |= done.is_ok() && name == "local";
        });
        done.and(r)
    }
    /// Работа со списком профилей: сами правила от неё не меняются.
    pub fn profiles<R>(self: &Arc<Self>, f: impl FnOnce(&mut Settings) -> Result<R, String>) -> Result<R, String> {
        let r = self.keep.edit(f)??;
        self.touch();
        Ok(r)
    }
    /// Заводские настройки этого раздела. Свои профили и аварийная остановка остаются.
    pub fn reset(self: &Arc<Self>) -> Result<Settings, String> {
        self.edit_by(false, |s| {
            let x = std::mem::take(s);
            (s.greeted, s.known, s.profiles, s.rules.stop, s.lost) = (true, x.known, x.profiles, x.rules.stop, x.lost);
        })
    }

    // -- цикл -------------------------------------------------------------------------------

    fn guarded<T>(&self, f: impl Fn(&Policy) -> bool, all: impl Fn(Vec<&'static str>) -> T) -> T {
        let r = self.state.rules();
        all(self.away().iter().filter(|l| r.policy(l.id, Some(l), false).is_some_and(|p| f(&p))).map(|l| l.id).collect())
    }
    /// Нужны ли проверки: защита включена, условия есть и защищать есть что.
    pub fn watching(&self) -> bool {
        let r = self.state.rules();
        r.on && !r.stop && r.nap <= ms() && r.mode != Mode::LocalOnly && self.guarded(|p| !p.idle(), |l| !l.is_empty())
    }
    /// Нужен ли ответ из интернета: страну и внешний адрес иначе не узнать.
    pub fn asks(&self) -> bool {
        self.guarded(|p| p.asks(), |l| !l.is_empty())
    }
    /// Система сообщила о перемене в сети.
    pub fn ring(&self, h: Hint) {
        let mut b = self.bell.0.lock().unwrap();
        // Первый сигнал важнее следующих: от него меряем скорость. А «сменился шлюз» не забываем.
        b.hint = Some(match b.hint { Some((o, t)) => (if o == Hint::Gate { o } else { h }, t), None => (h, Instant::now()) });
        self.bell.1.notify_all();
    }
    /// Проверить подключение сейчас.
    pub fn want(&self) {
        self.bell.0.lock().unwrap().want = true;
        self.bell.1.notify_all();
    }

    fn tend(self: Arc<Self>) {
        let mut due: Option<Instant> = None;
        let mut quiet = Instant::now();
        let mut since = Instant::now();
        loop {
            let on = self.state.rules().on;
            let idle = Duration::from_secs(if on { 2 } else { 5 });
            let wait = due.map_or(idle, |d| d.saturating_duration_since(Instant::now()).min(idle));
            let (hint, want) = {
                let mut b = self.bell.0.lock().unwrap();
                if b.hint.is_none() && !b.want && !b.close && !wait.is_zero() {
                    b = self.bell.1.wait_timeout(b, wait).unwrap().0;
                }
                if b.close {
                    return;
                }
                (b.hint.take(), std::mem::take(&mut b.want))
            };
            let s = self.keep.get();
            if s.rules.nap != 0 && s.rules.nap <= ms() {
                // Пауза кончилась: защита возвращается сама и проверяет сеть заново.
                let _ = self.edit(|s| s.rules.nap = 0);
            }
            let slept = self.state.slept();
            let now = watch::print();
            let was = std::mem::replace(&mut *self.print.lock().unwrap(), now.clone());
            upstream::set_system(&now.system.proxy, &now.system.skip);
            let gate = now.gate != was.gate || hint.is_some_and(|h| h.0 == Hint::Gate);
            let faces = |p: &Print| [&p.roads.v4, &p.roads.v6].map(|w| w.as_ref().map(|w| w.face.name.clone()));
            let real = match s.sense {
                Sense::High => hint.is_some() || now != was,
                Sense::Normal => gate || now.moved(&was) || now.system != was.system,
                Sense::Low => gate || faces(&now) != faces(&was),
            };
            if s.events && (real || slept) {
                // Сначала запрет и обрыв, потом всё остальное.
                since = hint.map_or_else(Instant::now, |h| h.1);
                self.torn.store(0, Ordering::SeqCst);
                self.state.changed();
                *self.pace.lock().unwrap() = Pace { shut_ms: since.elapsed().as_secs_f64() * 1000.0, cut: self.torn.load(Ordering::SeqCst), ..Default::default() };
                self.last.lock().unwrap().fails = 0;
                log::info!("сеть изменилась{}: {} мс до запрета", if slept { " после сна" } else { "" }, since.elapsed().as_millis());
                let cut = self.torn.load(Ordering::SeqCst);
                self.journal.tell(Kind::Network, &[], if slept { "sleep" } else if now.roads.v4.is_none() && now.roads.v6.is_none() { "gone" } else if now.system != was.system { "proxy" } else { "" }, "", if self.watching() { "recheck" } else { "" }, &if cut > 0 { format!("cut {cut}") } else { String::new() });
                // Системы меняют сеть в несколько приёмов: чуть ждём, чтобы не спрашивать адрес на полпути.
                due = Some(Instant::now() + Duration::from_millis(200));
            } else if hint.is_some() && due.is_none() && quiet.elapsed() > Duration::from_secs(10) {
                // Путь прежний, но что-то произошло: запрещать не за что, а посмотреть стоит.
                quiet = Instant::now();
                due = Some(Instant::now() + Duration::from_secs(1));
            }
            if now.roads != was.roads {
                if now.vpn() != was.vpn() || now.roads.vpns != was.roads.vpns {
                    let up = now.vpn() || now.roads.vpns.len() > was.roads.vpns.len();
                    self.journal.add(if up { Kind::VpnOn } else { Kind::VpnOff }, &[], if now.vpn() { "" } else if up { "aside" } else { "" });
                }
                if now.roads.dns != was.roads.dns { self.journal.add(Kind::Dns, &[], "") }
                if now.roads.v6.is_some() != was.roads.v6.is_some() { self.journal.add(Kind::Six, &[], if now.roads.v6.is_some() { "on" } else { "off" }) }
                self.state.set_roads(now.roads.clone());
                self.review();
                self.touch();
            } else if s.events && (real || slept) {
                self.review();
                self.touch();
            }
            self.state.beat();
            let watching = self.watching();
            let ripe = due.is_some_and(|d| d <= Instant::now());
            let net = self.state.net();
            let asks = self.asks();
            let again = {
                let l = self.last.lock().unwrap();
                asks && l.fails > 0 && !matches!(net, Net::Known { v4: Family::In(_), .. } | Net::Known { v6: Family::In(_), .. }) && quiet.elapsed() >= Duration::from_secs(if l.fails <= s.tries { 1 << l.fails.min(4) } else { 60 })
            };
            // Без вопросов наружу перепроверять можно чаще: это ничего не стоит.
            let stale = if asks { matches!(net, Net::Known { .. }) && self.last.lock().unwrap().at + s.every_s as u64 * 1000 <= ms() } else { !matches!(net, Net::Known { .. }) || self.state.old() };
            if ripe {
                due = None;
            }
            if want || (watching && (ripe || (due.is_none() && (again || stale)))) {
                quiet = Instant::now();
                self.look(since, want);
            }
            self.journal.tend(s.days, s.log, false);
            self.meter.tend(false);
            if s.renew && watching && asks && self.state.ask("geo").0.allow {
                self.renew(false);
            }
        }
    }
    pub fn geo(&self) -> Arc<Geo> {
        if let Some(g) = &*self.geo.read().unwrap() {
            return g.clone();
        }
        let mut place = self.geo.write().unwrap();
        if let Some(g) = &*place {
            return g.clone(); // прочитал другой поток, пока мы ждали
        }
        let mine = std::fs::read(self.home.join("geo.bin")).ok().and_then(|b| Geo::read(&b).ok());
        let base = Geo::built_in();
        let g = Arc::new(match mine { Some(m) if m.better(&base) => m, _ => base });
        *place = Some(g.clone());
        g
    }
    /// Что спрашивать. ask: спрашивать ли наружу вообще.
    fn plan(&self, s: &Settings, ask: bool) -> Plan {
        let r = self.state.rules();
        let mut via: Vec<Proxy> = vec![];
        let mut plain = false;
        let guarded: Vec<Arc<Link>> = self.away().into_iter().filter(|l| l.place == Place::Internet && r.guarded(l.id, Some(l))).collect();
        for l in &guarded {
            match upstream::on_the_way(l.id, &l.host) {
                Some(p) if !via.contains(&p) => via.push(p),
                Some(_) => {}
                None => plain = true,
            }
        }
        // Человек проверяет сам, пока ничего не подключено: смотрим обычную дорогу.
        plain |= guarded.is_empty();
        let base = Plan { limit: Duration::from_secs(s.limit_s as u64), v4: s.v4, v6: s.v6, via, plain, first: s.site.saturating_sub(1), ask, ..Default::default() };
        if let Some(sites) = self.sites.lock().unwrap().clone() {
            return Plan { sites, ..base };
        }
        // Свой сайт — первый и единственный: человек выбрал его, чтобы не спрашивать чужих.
        if s.endpoint.is_empty() { base } else { Plan { sites: vec![(s.endpoint.clone(), s.endpoint.clone())], first: 0, ..base } }
    }
    /// Проверка в отдельном потоке: новое событие сети её не ждёт.
    fn look(self: &Arc<Self>, since: Instant, by_hand: bool) {
        let s = self.keep.get();
        // В полностью локальном режиме наружу спрашиваем, только если человек сам нажал «Проверить».
        if self.state.local_only() && !by_hand {
            return;
        }
        let ask = s.probe && (by_hand || self.asks());
        let Some(c) = self.state.check() else { return };
        let first = self.last.lock().unwrap().at == 0 || !matches!(self.state.net(), Net::Known { .. });
        let (me, plan, need, delay) = (self.clone(), self.plan(&s, ask), if first && ask { s.need } else { 1 }, if first && !by_hand { s.delay_s } else { 0 });
        if first || by_hand {
            self.journal.add(Kind::CheckStart, &[], if ask { "" } else { "local" });
        }
        self.touch();
        spawn("guard-look", move || {
            let t = Instant::now();
            let mut plan = plan;
            let (mut net, mut paths, mut seen) = probe::look(&plan, &|| me.geo());
            let mut split = false;
            for _ in 1..need {
                if c.stale() || !good(&net, &paths) {
                    break;
                }
                std::thread::sleep(Duration::from_secs(1));
                // Каждый раз у другого сайта: один и тот же повторил бы свою ошибку.
                plan.first += 1;
                let (n, p, s) = probe::look(&plan, &|| me.geo());
                let was = std::mem::replace(&mut net, n);
                split = land(&was, &paths) != land(&net, &p);
                (paths, seen) = (p, Seen { asked: seen.asked + s.asked, ..s });
                if split {
                    // Источники не сошлись: верить нельзя ни одному.
                    net = Net::Known { v4: Family::Unknown, v6: Family::Unknown };
                    paths.via.values_mut().for_each(|v| *v = (Family::Unknown, None));
                    (paths.ip4, paths.ip6) = (None, None);
                    break;
                }
            }
            let end = since + Duration::from_secs(delay as u64);
            while Instant::now() < end && !c.stale() {
                std::thread::sleep(Duration::from_millis(100).min(end - Instant::now()));
            }
            if c.stale() {
                return; // сеть сменилась посреди проверки: её ответ не считается
            }
            let ok = if ask { good(&net, &paths) } else { matches!(net, Net::Known { .. }) };
            let place = land(&net, &paths);
            {
                let mut l = me.last.lock().unwrap();
                l.fails = if ok { 0 } else { l.fails + 1 };
                if ok { l.at = ms() }
                (l.took_ms, l.split) = (t.elapsed().as_secs_f64() * 1000.0, split);
                if ask { l.seen = seen.clone() }
                let mut p = me.pace.lock().unwrap();
                (p.ip_ms, p.geo_ms, p.whole_ms) = (seen.ip_ms, seen.geo_ms, since.elapsed().as_secs_f64() * 1000.0);
            }
            let ip = paths.ip4.or(paths.ip6).or_else(|| paths.via.values().find_map(|v| v.1));
            if !c.finish_by(net.clone(), paths) {
                return;
            }
            if !ok {
                me.journal.tell(Kind::CheckFail, &[], if split { "split" } else if net == Net::Offline { "offline" } else { "unknown" }, "", "retry", "");
            } else if first || by_hand {
                me.journal.add(Kind::CheckOk, &[], place.as_deref().unwrap_or(""));
            }
            {
                let mut told = me.told.lock().unwrap();
                if let Some(ip) = ip {
                    let other = told.ip.replace(ip).is_some_and(|was| !super::road::same(was, ip) && was.is_ipv4() == ip.is_ipv4());
                    if other { me.journal.add(Kind::Ip, &[], "") }
                }
                if let Some(c) = place {
                    if told.country.as_ref() != Some(&c) {
                        told.country = Some(c.clone());
                        me.journal.add(Kind::Country, &[], &c);
                    }
                }
            }
            me.review();
            me.touch();
        });
    }

    // -- последствия ------------------------------------------------------------------------

    /// Сразу после запрета: оборвать соединения и отменить просьбы, которым больше нельзя.
    fn shut(&self) {
        if let Some(d) = &self.door {
            self.torn.fetch_add(d.sweep(), Ordering::SeqCst);
        }
        let f = self.on_cut.lock().unwrap().clone();
        let gone = f(&|c| self.state.cancels(&self.state.ask(c).0));
        for c in gone {
            self.journal.tell(Kind::Cancelled, &[c], "", &code(self.state.ask(c).0.status), "cut", "");
        }
    }
    fn heard(&self, e: Event) {
        match e {
            Event::Opened { conn, host, .. } => self.meter.host(conn, &host),
            Event::Refused { conn, verdict, .. } => {
                self.meter.add(conn, |s| s.refused += 1);
                self.write_down(conn, &verdict);
            }
            Event::Closed { conn, sent, got, .. } => self.meter.add(conn, |s| {
                s.sent += sent;
                s.got += got;
            }),
        }
    }
    fn write_down(&self, id: &str, v: &Verdict) {
        self.journal.tell(Kind::Prevented, &[id], v.country.as_deref().unwrap_or(""), &code(v.status), if v.local { "local" } else { "wait" }, "");
        self.touch();
    }
    /// Просьба остановлена до отправки.
    pub fn prevented(&self, id: &str, v: &Verdict) {
        self.meter.add(id, |s| s.prevented += 1);
        self.write_down(id, v);
    }
    /// Сравнить, что было можно и что стало: записать и, если пора, сказать человеку.
    pub fn review(&self) {
        let here = self.present();
        let set = self.keep.get();
        let r = &set.rules;
        let mut told = self.told.lock().unwrap();
        // Перемены от правки правил — воля человека, а не беспокойная сеть.
        if told.rules.as_ref() != Some(r) {
            told.rules = Some(r.clone());
            told.turns.clear();
            told.shaky = None;
            told.news.retain(|k, _| k.starts_with("Warn"));
        }
        let (mut down, mut up): (Vec<&'static str>, Vec<&'static str>) = (vec![], vec![]);
        for id in here.iter().copied() {
            let v = self.state.ask(id).0;
            let was = told.last.insert(id, v.clone());
            if !v.allow && was.as_ref().is_none_or(|w| w.allow || (w.status.busy() && !v.status.busy())) { down.push(id) }
            if v.allow && was.as_ref().is_some_and(|w| !w.allow) { up.push(id) }
        }
        told.last.retain(|k, _| here.contains(k));
        // Подключения с одной причиной — одной строкой.
        let mut left = down.clone();
        while let Some(v) = left.first().map(|i| told.last[i].clone()) {
            let (same, rest): (Vec<_>, Vec<_>) = left.iter().copied().partition(|i| told.last[i].status == v.status && told.last[i].country == v.country);
            let kind = if v.status == Status::Waiting { Kind::Waiting } else { Kind::Paused };
            self.journal.tell(kind, &same, v.country.as_deref().unwrap_or(""), &code(v.status), if v.status.busy() { "recheck" } else if v.local { "local" } else { "wait" }, "");
            left = rest;
        }
        if !up.is_empty() {
            self.journal.add(Kind::Restored, &up, "");
        }
        let mut news: Vec<News> = vec![];
        let loud = |id: &&'static str| !r.each.get(*id).is_some_and(|x| x.by == super::policy::Use::Own && x.quiet);
        let of = |told: &Told, f: &dyn Fn(&Verdict) -> bool| -> Vec<&'static str> { here.iter().copied().filter(|i| told.last.get(i).is_some_and(f)).filter(loud).collect() };
        let say = |topic, links: Vec<&'static str>, told: &Told| News { topic, verdict: links.first().and_then(|i| told.last.get(i).cloned()), links, back: r.back };
        let busy = of(&told, &|v| !v.allow && v.status.busy());
        if !busy.is_empty() && down.iter().any(|d| busy.contains(d)) && self.last.lock().unwrap().at > 0 {
            news.push(say(Topic::Network, busy, &told));
        }
        let failing = self.last.lock().unwrap().fails;
        // Человек сам нажал — рассказывать ему об этом незачем. Одна неудачная проверка — ещё не новость.
        let stopped = of(&told, &|v| !v.allow && (v.status.breach() || (failing > 1 && matches!(v.status, Status::UnknownLocation | Status::Error | Status::Offline))));
        let waiting = of(&told, &|v| v.status == Status::Waiting);
        if !stopped.is_empty() && stopped != told.stopped {
            let mut left = stopped.clone();
            while let Some(v) = left.first().map(|i| told.last[i].clone()) {
                let (same, rest): (Vec<_>, Vec<_>) = left.iter().copied().partition(|i| told.last[i].status == v.status && told.last[i].country == v.country);
                news.push(say(match v.status { Status::NoVpn => Topic::Vpn, s if s.breach() => Topic::Stopped, _ => Topic::Trouble }, same, &told));
                left = rest;
            }
            told.stopped = stopped;
        } else if stopped.is_empty() && !told.stopped.is_empty() && told.stopped.iter().all(|c| told.last.get(c).is_none_or(|l| l.allow)) {
            news.push(say(Topic::Back, told.stopped.clone(), &told));
            told.stopped.clear();
        }
        if !waiting.is_empty() && down.iter().any(|d| waiting.contains(d)) {
            if r.back != Back::Stay || told.last[waiting[0]].held != Some(Held::Network) { news.push(say(Topic::Ask, waiting, &told)) }
            told.stopped.clear();
        }
        // Режим «только предупредить»: нарушение есть, но ничего не остановлено.
        let warned = of(&told, &|v| v.allow && v.status.breach());
        if !warned.is_empty() {
            news.push(say(Topic::Warn, warned, &told));
        }
        let now = Instant::now();
        let shaky = *self.shaky.lock().unwrap();
        news.retain(|n| {
            let key = format!("{:?} {:?} {:?}", n.topic, n.links, n.verdict.as_ref().map(|v| (v.status, v.country.clone(), v.held)));
            let fresh = told.news.get(&key).is_none_or(|t| t.elapsed() > if n.topic == Topic::Warn { SHAKY * 12 } else { SAME.min(shaky.max(Duration::from_millis(1))) });
            if fresh { told.news.insert(key, now); }
            fresh
        });
        told.news.retain(|_, t| t.elapsed() < SHAKY * 13);
        // Предупреждения и вопросы человеку нестабильной сетью не считаются.
        let turns = |n: &News| matches!(n.topic, Topic::Stopped | Topic::Vpn | Topic::Back | Topic::Network);
        if news.iter().any(|n| matches!(n.topic, Topic::Stopped | Topic::Vpn | Topic::Back)) {
            told.turns.retain(|t| t.elapsed() < shaky);
            told.turns.push(now);
        }
        if told.turns.iter().filter(|t| t.elapsed() < shaky).count() > 3 && news.iter().any(turns) {
            // Одно сообщение вместо десяти.
            let said = told.shaky.is_some_and(|t| t.elapsed() < shaky);
            news.retain(|n| !turns(n));
            if !said {
                news.push(News { topic: Topic::Shaky, links: vec![], verdict: None, back: r.back });
                told.shaky = Some(now);
            }
        }
        drop(told);
        news.retain(|n| match n.topic { Topic::Network => set.tell.network, Topic::Stopped | Topic::Warn | Topic::Shaky => set.tell.stopped, Topic::Vpn => set.tell.vpn, Topic::Back => set.tell.back, Topic::Trouble => set.tell.trouble, Topic::Ask => true });
        let f = self.on_news.lock().unwrap().clone();
        news.iter().for_each(|n| f(n));
    }

    /// Общее состояние и почему оно неполное.
    pub fn level(&self) -> (Level, Vec<&'static str>) {
        let s = self.settings();
        let r = &s.rules;
        let v: Vec<Verdict> = self.present().iter().map(|i| self.state.ask(i).0).collect();
        if self.door.is_none() { return (Level::Error, vec!["door"]) }
        if r.stop { return (Level::Blocked, vec!["stop"]) }
        if !r.on { return (Level::Disabled, vec![]) }
        if r.mode == Mode::LocalOnly { return (Level::Local, vec![]) }
        if r.nap > ms() { return (Level::Limited, vec!["nap"]) }
        let shut: Vec<&Verdict> = v.iter().filter(|v| !v.allow).collect();
        if shut.iter().any(|v| v.status.busy()) { return (Level::Checking, vec![]) }
        if shut.iter().any(|v| matches!(v.status, Status::Error | Status::UnknownLocation)) { return (Level::Error, vec![if s.probe { "unknown" } else { "probe" }]) }
        if !shut.is_empty() { return (Level::Blocked, vec![]) }
        let mut why = vec![];
        if v.iter().any(|v| v.status.breach()) { why.push("warn") }
        if self.guarded(|_| true, |l| l.is_empty()) { why.push("nobody") } else if self.guarded(|p| !p.idle(), |l| l.is_empty()) { why.push("empty") }
        if r.fail_open { why.push("open") }
        if !r.cancel { why.push("cancel") }
        if !s.events || self.deaf.load(Ordering::SeqCst) { why.push("events") }
        if self.away().iter().any(|l| l.control == registry::Control::Partial && r.guarded(l.id, Some(l))) { why.push("partial") }
        if self.print.lock().unwrap().system.script { why.push("script") }
        (if why.is_empty() { Level::Protected } else { Level::Limited }, why)
    }
    /// Защитить все подключения или только отмеченные.
    pub fn cover(self: &Arc<Self>, scope: Scope, links: Vec<String>) -> Result<Settings, String> {
        self.edit(|s| (s.rules.scope, s.rules.links) = (scope, links))
    }

    // -- база стран -------------------------------------------------------------------------

    /// Новая база раз в месяц. Не вышло — работает прежняя.
    pub fn renew(self: &Arc<Self>, now: bool) {
        let mark = self.home.join("geo.tried");
        let fresh = |p: &Path, days: u64| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < Duration::from_secs(days * 86_400)));
        let month = chrono::Local::now().format("%Y-%m").to_string();
        if (!now && (self.geo().month >= month || fresh(&mark, 3))) || self.renewing.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = std::fs::write(&mark, "");
        let me = self.clone();
        spawn("guard-geo", move || {
            let r = super::geo::download(&month).and_then(|b| {
                let g = Geo::read(&b)?;
                if !g.better(&me.geo()) { return Err("скачанная база хуже прежней".into()) }
                super::keep::write(&me.home.join("geo.tmp"), &me.home.join("geo.bin"), &b).map_err(|e| e.to_string())?;
                *me.geo.write().unwrap() = Some(Arc::new(g));
                Ok(())
            });
            match r { Ok(()) => log::info!("база стран обновлена: {month}"), Err(e) => log::warn!("база стран не обновилась, работает прежняя: {e}") }
            me.renewing.store(false, Ordering::SeqCst);
            me.touch();
        });
    }

}
/// Проверка назвала хоть одну страну.
fn good(net: &Net, paths: &super::state::Paths) -> bool {
    land(net, paths).is_some()
}
fn land(net: &Net, paths: &super::state::Paths) -> Option<String> {
    country_of(net).or_else(|| paths.via.values().find_map(|f| match &f.0 { Family::In(c) => Some(c.clone()), _ => None }))
}
/// Страна обычной дороги: по IPv4, а нет его — по IPv6.
pub fn country_of(n: &Net) -> Option<String> {
    match n {
        Net::Known { v4: Family::In(c), .. } | Net::Known { v6: Family::In(c), .. } => Some(c.clone()),
        _ => None,
    }
}
