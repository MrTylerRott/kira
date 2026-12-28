//! Выполнение действий: найти цель -> проверить защитой -> спросить -> выполнить.

use crate::actions::{bare, Act, Action, Origin};
use crate::extras::undo::{field, opposite, Back, Journal};
use crate::files;
use crate::ru::{caps, cut, is, norm, plural, shown, similar, MONTHS};
use crate::rx;
use crate::safety::{self, Context, Verdict};
use crate::screen::{App, Desktop, Element, Res, Screen};
use chrono::{Datelike, Local, Timelike};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DAYS: [&str; 7] = ["понедельник", "вторник", "среда", "четверг", "пятница", "суббота", "воскресенье"];

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    /// что произнести; для модели — итог шага
    pub text: String,
    /// человек отказал: продолжать цепочку нельзя
    pub stopped: bool,
    /// результат проверен, а не предположен
    pub sure: bool,
}

pub(crate) fn yes(text: impl Into<String>) -> Outcome {
    Outcome { ok: true, text: text.into(), stopped: false, sure: false }
}
/// Сделано, и мы это увидели.
pub(crate) fn seen(text: impl Into<String>) -> Outcome {
    Outcome { sure: true, ..yes(text) }
}
pub(crate) fn no(text: impl Into<String>) -> Outcome {
    Outcome { ok: false, text: text.into(), stopped: false, sure: false }
}
pub(crate) fn halt(text: impl Into<String>) -> Outcome {
    Outcome { ok: false, text: text.into(), stopped: true, sure: false }
}

/// Имена, которые видит модель; одинаковые нумеруются: «Открыть [2]».
pub fn labels(items: &[Element]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut taken: HashSet<String> = HashSet::new();
    items
        .iter()
        .map(|e| {
            let name = shown(&e.name, 70);
            let mut mark = name.clone();
            let n = seen.entry(name.to_lowercase()).or_insert(0);
            loop {
                if *n > 0 && !taken.contains(&mark.to_lowercase()) {
                    break;
                }
                *n += 1;
                mark = if *n == 1 { name.clone() } else { format!("{name} [{n}]") };
            }
            taken.insert(mark.to_lowercase());
            mark
        })
        .collect()
}

/// Элемент по метке из списка — той же, что показана модели, без догадок.
pub fn by_label<'a>(items: &'a [Element], name: &str) -> Option<&'a Element> {
    let marks: Vec<String> = labels(items).iter().map(|m| m.to_lowercase()).collect();
    let said = shown(name, 200).to_lowercase();
    let short = |s: &str| {
        rx!(r"\s*\((?:кнопка|ссылка|поле|меню|вкладка|пункт|флажок|вариант|список|заголовок|текст)(?:, (?:включено|выключено))?\)$").replace(s, "").into_owned()
    };
    // Как сказано; без вида в скобках; без лишних кавычек вокруг имени.
    let plain = short(&said);
    for want in [said.clone(), plain.clone(), bare(&said).to_string(), bare(&plain).to_string(), short(bare(&said))] {
        for dots in [false, true] {
            let tidy = |m: &str| if dots { m.trim_end_matches(['…', '.']).to_string() } else { m.to_string() };
            if let Some(i) = marks.iter().position(|m| tidy(m) == tidy(&want)) {
                return Some(&items[i]);
            }
        }
    }
    None
}

/// Элемент по названию, сказанному вслух: «нажми сохранить» -> «Сохранить (Ctrl+S)».
pub fn by_voice<'a>(items: &'a [Element], name: &str) -> Option<&'a Element> {
    let want = norm(name);
    if want.is_empty() {
        return None;
    }
    if let Some(e) = items.iter().find(|e| norm(&e.name) == want) {
        return Some(e);
    }
    let begins = |e: &&Element| {
        let n = norm(&e.name);
        let found = n.match_indices(&want).any(|(i, _)| !n[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_'));
        found
    };
    if let Some(e) = items.iter().filter(begins).min_by_key(|e| e.name.chars().count()) {
        return Some(e);
    }
    let mut best: Option<(f64, &Element)> = None;
    for e in items {
        let s = similar(&want, &e.name);
        if best.is_none_or(|b| s > b.0) {
            best = Some((s, e));
        }
    }
    best.filter(|b| b.0 >= 0.8).map(|b| b.1)
}

type Ask = Arc<dyn Fn(&str) -> bool + Send + Sync>;
type Tell = Arc<dyn Fn(&str) + Send + Sync>;

pub struct Executor {
    pub(crate) os: Arc<dyn Desktop>,
    pub confirm: Ask,
    pub remind: Tell,
    /// есть ли такой адрес в интернете: модель иногда выдумывает
    pub exists: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    pub roots: Arc<dyn Fn() -> Vec<PathBuf> + Send + Sync>,
    count: AtomicUsize,
    pub journal: Arc<Journal>,
    /// напоминания, которые переживут перезапуск; false — возможность выключена
    pub timer: Arc<dyn Fn(u64, &str) -> bool + Send + Sync>,
    /// это название самой «Киры»? true во втором — и открыть её окно
    pub own: Arc<dyn Fn(&str, bool) -> bool + Send + Sync>,
    /// можно ли управлять компьютером; если ещё не разрешали — спросит
    pub control: Arc<dyn Fn() -> bool + Send + Sync>,
    /// true — ждём ответа человека системе, мышь свободна
    pub hold: Arc<dyn Fn(bool) + Send + Sync>,
    /// показать рядом с вопросом саму команду; пусто — убрать
    pub detail: Tell,
    /// просьбу отменили
    pub stopped: Arc<dyn Fn() -> bool + Send + Sync>,
    /// во сколько раз дольше ждать: в тестах — меньше
    pub patience: f64,
    /// что сделано по последней просьбе: хранится только здесь, в памяти
    pub trace: Mutex<Vec<String>>,
}

impl Executor {
    pub fn new(os: Arc<dyn Desktop>, confirm: Ask, remind: Tell) -> Self {
        Executor { os, confirm, remind, exists: Arc::new(site_exists), roots: Arc::new(|| files::roots(&files::home())), count: AtomicUsize::new(0), journal: Default::default(), timer: Arc::new(|_, _| false), own: Arc::new(|_, _| false), control: Arc::new(|| false), hold: Arc::new(|_| {}), detail: Arc::new(|_| {}), stopped: Arc::new(|| false), patience: 1.0, trace: Default::default() }
    }

    /// Сколько действий начато.
    pub fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    pub fn run(&self, a: &Action, screen: Option<&Screen>) -> Outcome {
        let mut a = a.clone();
        if let Act::Type(t) = &a.act {
            a.act = Act::Type(safety::printable(t));
        }
        self.count.fetch_add(1, Ordering::SeqCst);
        log::info!("действие {}: {} {}", if a.by == Origin::Model { "model" } else { "user" }, a.kind(), a.safe());
        let back = if self.journal.on() { self.back(&a) } else { None };
        let r = self.perform(&a, screen).unwrap_or_else(no);
        if let Some((what, back)) = back.filter(|_| r.ok) {
            self.journal.add(what, back);
        }
        // Ни напечатанное, ни вывод системных команд, ни названия песен в журнал не попадают.
        let said = if matches!(a.act, Act::Type(_) | Act::Run { .. } | Act::Load | Act::Media { .. } | Act::Play { .. }) { String::new() } else { cut(&r.text, 120) };
        let what = if let Act::Run { script, .. } = &a.act { cut(script, 400) } else { a.safe() };
        let mut t = self.trace.lock().unwrap();
        if t.len() < 40 {
            t.push(format!("{} {what} -> {}{}", a.kind(), if r.ok { "ок" } else { "нет" }, if matches!(a.act, Act::Type(_)) { String::new() } else { format!(": {}", cut(&r.text, 200)) }));
        }
        drop(t);
        log::info!("итог: {} {said}", if r.ok { "ок" } else { "нет" });
        r
    }

    /// Как вернуть это действие: запоминается до того, как оно сделано.
    fn back(&self, a: &Action) -> Option<(String, Back)> {
        let os = &self.os;
        Some(match &a.act {
            Act::Open { name, .. } if (self.own)(name, false) => return None,
            Act::Open { name, .. } => match os.find_app(name)? {
                // Программа уже была открыта: возвращаем прежнее окно на передний план.
                app if app.window != 0 => (format!("окно «{}»", app.name), Back::Do({
                    let (os, w) = (os.clone(), os.front());
                    Box::new(move || os.focus(w))
                })),
                app => (format!("программа «{}»", app.name), Back::Close(app)),
            },
            Act::Site(_) | Act::Search(_) => ("вкладка браузера".into(), Back::Tab),
            Act::Click { name, .. } => (format!("щелчок «{}»", cut(name, 40)), Back::Never),
            Act::Type(t) => ("напечатанный текст".into(), Back::Erase(os.front(), t.chars().count(), field(os))),
            Act::Press(k) => {
                let k = safety::canon_keys(k);
                if ["win+left", "win+right", "win+up", "win+down"].contains(&k.as_str()) {
                    return Some(("место окна".into(), Back::Place(os.place()?)));
                }
                // В Проводнике Backspace — это «назад», и Ctrl+Z отменил бы чужую работу с файлами.
                if k.ends_with("backspace") && ["explorer", "finder"].contains(&os.context(None).map(|c| c.app).unwrap_or_default().as_str()) {
                    return None;
                }
                let back = opposite(&k)?;
                let any = k.starts_with("win+") || k.starts_with("alt+tab");
                (format!("клавиши {k}"), Back::Keys(if any { 0 } else { os.front() }, back.into()))
            }
            Act::Volume { .. } => {
                let (v, mute) = os.level()?;
                ("громкость".into(), Back::Volume(v, mute))
            }
            Act::Media { op: "what", .. } => return None,
            Act::Media { op, .. } => {
                let (os, op) = (os.clone(), *op);
                // Возвращаем тем же программам то, что было: играло — играет.
                match os.players() {
                    None => ("музыка".into(), Back::Do(Box::new(move || os.media(match op { "next" => "prev", "prev" => "next", _ => "playpause" })))),
                    Some(was) => ("музыка".into(), Back::Do(Box::new(move || {
                        if ["next", "prev"].contains(&op) {
                            return was.iter().find(|p| p.playing).or(was.first()).map_or(Ok(()), |p| os.player(&p.id, if op == "next" { "prev" } else { "next" }));
                        }
                        for p in os.players().unwrap_or_default() {
                            if let Some(w) = was.iter().find(|w| w.id == p.id && w.playing != p.playing) {
                                os.player(&w.id, if w.playing { "play" } else { "pause" })?;
                            }
                        }
                        Ok(())
                    }))),
                }
            }
            Act::Set { value, .. } if value == "?" => return None,
            Act::Set { what, .. } => {
                let (os, what, was) = (os.clone(), *what, os.state(what).ok()?);
                (crate::system::title(what).into(), Back::Do(Box::new(move || os.set(what, &was))))
            }
            Act::Close { name, .. } => {
                let app = os.find_app(name).filter(|a| a.window != 0)?;
                let (os, app) = (os.clone(), App { window: 0, ..app });
                (format!("программа «{}»", app.name), Back::Do(Box::new(move || os.launch(&app))))
            }
            Act::Run { about, .. } => (format!("команда «{}»", cut(about, 40)), Back::Never),
            Act::Clock => ("часы".into(), Back::Never),
            Act::Window("close") => {
                let p = os.place()?;
                (format!("окно «{}»", cut(&p.title, 40)), Back::Reopen(p))
            }
            Act::Window(_) => {
                let p = os.place()?;
                (format!("окно «{}»", cut(&p.title, 40)), Back::Place(p))
            }
            Act::Power("shutdown" | "restart") => ("выключение компьютера".into(), Back::PowerOff),
            _ => return None,
        })
    }

    /// Файл или папка, которые человек выбрал сам.
    pub fn open_path(&self, path: &str) -> Outcome {
        self.count.fetch_add(1, Ordering::SeqCst);
        let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.into());
        if !std::path::Path::new(path).exists() {
            return no(format!("«{name}» больше нет на месте."));
        }
        match self.os.open_file(path) {
            Ok(()) => yes(format!("Открываю {name}.")),
            Err(e) => no(e),
        }
    }

    /// None — можно; иначе готовый отказ. Второе — спрашивали ли человека.
    pub(crate) fn allowed(&self, a: &Action, c: &Context) -> (Option<Outcome>, bool) {
        match safety::judge(a, c) {
            Verdict::Allow => (None, false),
            Verdict::Deny { why, retry } => (Some(Outcome { ok: false, text: why, stopped: !retry, sure: false }), false),
            Verdict::Confirm(what) => ((!(self.confirm)(&what)).then(|| halt("Отменено.")), true),
        }
    }

    fn perform(&self, a: &Action, screen: Option<&Screen>) -> Res<Outcome> {
        let os = &self.os;
        let aimed = |target: &str| Context { target: target.into(), ..Default::default() };
        Ok(match &a.act {
            Act::Open { name, .. } if (self.own)(name, true) => yes("Открываю своё окно."),
            Act::Open { name, .. } => {
                // «открой браузер хром»
                let short = rx!(r"^(?:браузер|программ[уа]|приложение|игр[уа])\s+").replace(&norm(name), "").into_owned();
                let Some(app) = os.find_app(name).or_else(|| os.find_app(&short)).or_else(|| crate::en::local(&short).and_then(|n| os.find_app(n))) else {
                    return Ok(no(format!("Не нашёл программу «{name}».")));
                };
                if let (Some(r), _) = self.allowed(a, &aimed(&app.name)) {
                    return Ok(r);
                }
                os.launch(&app)?;
                yes(format!("Открываю {}.", app.name))
            }
            Act::Site(url) => {
                if let (Some(r), _) = self.allowed(a, &Context::default()) {
                    return Ok(r);
                }
                os.open_url(&safety::with_scheme(url))?;
                yes("Открываю сайт.")
            }
            Act::Search(q) => {
                os.open_url(&format!("https://www.google.com/search?q={}", encode(&cut(q, 200))))?;
                yes(format!("Ищу: {q}."))
            }
            Act::Find { query, open } => {
                let hits = files::search(query, &(self.roots)());
                let Some(best) = hits.first() else {
                    return Ok(no(format!("Файл «{query}» не нашёл.")));
                };
                let path = best.to_string_lossy();
                let name = best.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let (Some(r), _) = self.allowed(a, &aimed(&path)) {
                    return Ok(r);
                }
                if *open {
                    os.open_file(&path)?;
                    return Ok(yes(format!("Открываю {name}.")));
                }
                os.reveal(&path)?;
                let more = if hits.len() > 1 { format!(" Похожих ещё {}.", hits.len() - 1) } else { String::new() };
                yes(format!("Нашёл {name}.{more}"))
            }
            Act::Click { name, double, right } => return self.click(a, name, *double, *right, screen),
            Act::Type(t) => return self.input(a, || os.type_text(t), "Напечатал.".into()),
            Act::Press(k) => {
                let keys = safety::canon_keys(k);
                return self.input(a, || os.press(&keys), format!("Нажал {keys}."));
            }
            Act::Scroll { up, pages } => {
                os.scroll(*up, *pages)?;
                yes("")
            }
            // «Выключи звук» дважды не должно его включить: клавиша — переключатель, поэтому сначала смотрим.
            Act::Volume { op: op @ ("on" | "off"), .. } => {
                let mute = *op == "off";
                match os.level() {
                    Some((_, now)) if now == mute => {}
                    _ => os.volume("mute", 0)?,
                }
                seen(if a.by == Origin::Model { if mute { "Звук выключен." } else { "Звук включён." } } else { "" })
            }
            Act::Volume { op, value } => {
                os.volume(op, *value)?;
                // «На 10 % тише»: говорим, сколько стало. Без числа молчим: и так слышно.
                let now = if *op == "set" { Some((*value, false)) } else if *value > 0 { os.level() } else { None };
                seen(now.map_or(String::new(), |(v, off)| if off { format!("Громкость {v}%, но звук выключен.") } else { format!("Громкость {v}%.") }))
            }
            Act::Media { op, app } => return self.media(a, op, app),
            Act::Play { what, app } => return self.play(what, app),
            Act::Close { name, .. } if (self.own)(name, false) => no("Своё окно я закрываю по просьбе «закройся»."),
            Act::Close { name, loose } => return self.close_app(a, name, *loose),
            Act::Set { what, value } => return self.set(a, what, value),
            Act::Run { about, script, admin } => return self.script(a, about, script, *admin),
            Act::Window(op) => return self.input(a, || os.window(op), String::new()),
            Act::Power(op) => {
                if let (Some(r), _) = self.allowed(a, &Context::default()) {
                    return Ok(r);
                }
                os.power(op)?;
                yes(match *op {
                    "shutdown" => "Выключу через 30 секунд. Чтобы отменить, скажите: отмени выключение.",
                    "restart" => "Перезагружу через 30 секунд. Чтобы отменить, скажите: отмени перезагрузку.",
                    "abort" => "Отменил.",
                    _ => "",
                })
            }
            Act::Screenshot => {
                os.press("win+printscreen")?;
                yes(if cfg!(target_os = "macos") { "Снимок на рабочем столе." } else { "Снимок в папке «Снимки экрана»." })
            }
            Act::Timer { seconds, label } => {
                let (remind, sec, text) = (self.remind.clone(), *seconds, if label.is_empty() { "Время вышло.".into() } else { format!("Напоминаю: {label}.") });
                if !(self.timer)(sec, label) {
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(sec));
                        remind(&text);
                    });
                }
                let (n, w) = if sec % 3600 == 0 {
                    (sec / 3600, ("час", "часа", "часов"))
                } else if sec % 60 == 0 {
                    (sec / 60, ("минуту", "минуты", "минут"))
                } else {
                    (sec, ("секунду", "секунды", "секунд"))
                };
                let span = format!("{n} {}", plural(n, w.0, w.1, w.2));
                seen(if label.is_empty() { format!("Таймер на {span}.") } else { format!("Напомню через {span}.") })
            }
            Act::Time => {
                let n = Local::now();
                yes(format!("Сейчас {:02}:{:02}.", n.hour(), n.minute()))
            }
            Act::Date => {
                let n = Local::now();
                yes(format!("Сегодня {}, {} {}.", DAYS[n.weekday().num_days_from_monday() as usize], n.day(), MONTHS[n.month0() as usize]))
            }
            Act::Load => yes(crate::load::tell(&os.load())),
            Act::Clock => return self.clock(),
            Act::Wait(_) | Act::Say(_) | Act::Done(_) | Act::Ask(_) | Act::Hard => no("Не действие."),
        })
    }

    fn click(&self, a: &Action, name: &str, double: bool, right: bool, screen: Option<&Screen>) -> Res<Outcome> {
        let model = a.by == Origin::Model;
        let mut screen = screen.cloned().unwrap_or_else(|| self.os.screen());
        let found = if model { by_label(&screen.items, name) } else { by_voice(&screen.items, name) };
        let Some(mut el) = found.cloned() else {
            return Ok(no(format!("Не вижу «{name}» в этом окне.")));
        };
        if model && screen.taken.elapsed() > Duration::from_millis(700) {
            // Метка относится к экрану, который видела модель; пока она думала, он мог сдвинуться.
            match self.again(&screen, &el) {
                Some((s, e)) => (screen, el) = (s, e),
                None => return Ok(no(format!("«{name}» уже нет на экране."))),
            }
        }
        let c = Context { target: el.name.clone(), target_kind: el.kind.clone(), ..self.os.context(Some(&screen))? };
        let (refused, asked) = self.allowed(a, &c);
        if let Some(r) = refused {
            return Ok(r);
        }
        if asked {
            // Пока человек думал, окно могло измениться: ищем ту же кнопку заново.
            match self.again(&screen, &el) {
                Some((s, e)) => (screen, el) = (s, e),
                None => return Ok(halt("Окно изменилось, поэтому не нажимаю.")),
            }
        }
        self.os.click(&screen, &el, double, right)?;
        Ok(yes(format!("Нажал «{}».", cut(&el.name, 60))))
    }

    /// Тот же элемент на свежем экране: имя, вид и ближайшее место; None, если окно уже другое.
    fn again(&self, screen: &Screen, el: &Element) -> Option<(Screen, Element)> {
        let now = self.os.screen();
        if now.window != screen.window {
            return None;
        }
        let same = now.items.iter().filter(|e| e.name == el.name && e.kind == el.kind);
        let e = same.min_by_key(|e| (e.x - el.x).abs() + (e.y - el.y).abs())?.clone();
        Some((now, e))
    }

    fn input(&self, a: &Action, act: impl Fn() -> Res<()>, done: String) -> Res<Outcome> {
        let c = self.os.context(None)?;
        let (refused, asked) = self.allowed(a, &c);
        if let Some(r) = refused {
            return Ok(r);
        }
        if asked {
            let now = self.os.context(None)?;
            if (now.app, now.title, now.focus_name) != (c.app, c.title, c.focus_name) {
                return Ok(halt("Окно изменилось, поэтому не выполняю."));
            }
        }
        act()?;
        Ok(yes(done))
    }

    /// Адрес, который назвала модель: сказанный человеком или видимый на экране открываем, остальные сначала проверяем.
    /// Несуществующий превращается в поиск по словам просьбы.
    pub fn tame(&self, a: Action, request: &str, screen: &Screen) -> Action {
        let Act::Site(url) = &a.act else { return a };
        if a.by != Origin::Model {
            return a;
        }
        let plain = |s: &str| s.to_lowercase().replace("https://", "").replace("http://", "").replace("www.", "").trim_end_matches('/').to_string();
        let want = plain(url);
        let known = plain(request).contains(&want) || screen.texts.iter().chain(screen.items.iter().map(|e| &e.name)).any(|t| plain(t).contains(&want));
        let risky = !matches!(safety::judge(&a, &Context::default()), Verdict::Allow);
        if known || risky || (self.exists)(&safety::with_scheme(url)) {
            return a; // рискованный адрес ниже остановит защита, сами туда не обращаемся
        }
        log::info!("адреса {url} нет, ищу");
        Action::model(Act::Search(wish(request)))
    }
}

/// «открой сайт документация ллама» -> «документация ллама».
fn wish(request: &str) -> String {
    let s = norm(request);
    match caps(rx!(r"^(?:(?:пожалуйста|открой|зайди|перейди|покажи|запусти|найди)\s+)*(?:(?:на|в|мне)\s+)?(?:(?:сайт|страницу)\s+)?(.+)$"), &s) {
        Some(m) => m[1].to_string(),
        None => s,
    }
}

/// Отвечает ли адрес. Сомнение — в пользу адреса: сайт может не пускать программы.
fn site_exists(url: &str) -> bool {
    if kira_guard::shut("site").is_some() {
        return true; // проверять нельзя: пусть решит браузер человека
    }
    let http = reqwest::blocking::Client::builder().timeout(Duration::from_secs(4)).user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    let http = match crate::guard::way("site").and_then(|w| reqwest::Proxy::all(w).ok()) { Some(p) => http.proxy(p), None => http }.build();
    let Ok(http) = http else { return true };
    // Дверь о несуществующем имени не расскажет: спросим сами, если до сайта не ведёт прокси.
    let host = reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
    if crate::guard::installed() && crate::guard::upstream::on_the_way("site", &host).is_none() {
        use std::net::ToSocketAddrs;
        return (host.as_str(), 443).to_socket_addrs().is_ok_and(|mut a| a.next().is_some()) && http.get(url).send().map_or(true, |r| ![404, 410].contains(&r.status().as_u16()));
    }
    match http.get(url).send() {
        Ok(r) => ![404, 410].contains(&r.status().as_u16()),
        Err(e) => !(e.is_connect() && is(rx!(r"(?i)dns|resolve|11001|11004|not known|no such host"), &format!("{e:?}"))),
    }
}

pub fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b' ' => "+".into(),
            b if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}
