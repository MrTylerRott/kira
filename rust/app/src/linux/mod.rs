//! Linux: окна читаются через AT-SPI, мышь, клавиши и окна — через X11, остальное — через D-Bus.
//!
//! В Wayland чужими окнами, мышью и клавишами система управлять не даёт никому. Там работает то, что умеет AT-SPI:
//! чтение окна, нажатие кнопок, вписывание текста в поля. На остальное Кира отвечает прямо, почему нельзя.

mod apps;
mod atspi;
mod guard;
mod pc;
pub mod sensors;
mod x11;

use atspi::{Focus, Node, Page};
use guard::Watch;
use kira_core::engine::{Hooks, HOOKS};
use kira_core::ru::cut;
use kira_core::safety::{outbound, terminal, Context};
use kira_core::screen::*;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
pub use x11::{wayland, WAYLAND};
use x11::x;
use zbus::blocking::Connection;

const BROWSERS: [&str; 13] = ["firefox", "chrome", "chromium", "brave", "opera", "vivaldi", "yandex", "edge", "epiphany", "librewolf", "falkon", "zen", "waterfox"];
fn browser(app: &str) -> bool {
    app.split(|c: char| !c.is_alphanumeric()).any(|w| BROWSERS.contains(&w))
}

/// Задать до первого потока и первого окна.
pub fn prepare() {
    // В Wayland окно не может ни встать на своё место, ни остаться поверх других: кружок был бы бесполезен. Через XWayland может.
    if wayland() && std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) && std::env::var_os("GDK_BACKEND").is_none() {
        std::env::set_var("GDK_BACKEND", "x11");
        OURS.store(true, Ordering::SeqCst);
    }
    // С драйвером NVIDIA новый способ рисования WebKit часто даёт пустое окно.
    if std::path::Path::new("/proc/driver/nvidia").exists() && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    let _ = HOOKS.set(Hooks { tie, vram_used: sensors::vram_used, prepare: clean, listening: |_| None });
}
/// GDK_BACKEND поставили мы сами: чужим программам он не нужен.
static OURS: AtomicBool = AtomicBool::new(false);

pub fn message(t: &str) {
    eprintln!("{t}");
    let tell = || -> zbus::Result<()> {
        let none: HashMap<&str, zbus::zvariant::Value> = HashMap::new();
        Connection::session()?.call_method(Some("org.freedesktop.Notifications"), "/org/freedesktop/Notifications", Some("org.freedesktop.Notifications"), "Notify", &("Кира", 0u32, "dialog-warning", "Кира", t, Vec::<&str>::new(), none, 0i32))?;
        Ok(())
    };
    let _ = tell();
}

/// AppImage подставляет программе свои библиотеки и настройки. Чужие программы с ними ломаются: убираем всё, что ведёт внутрь.
pub fn clean(c: &mut Command) {
    if OURS.load(Ordering::SeqCst) {
        c.env_remove("GDK_BACKEND");
    }
    let Some(dir) = std::env::var("APPDIR").ok().filter(|d| d.len() > 1) else { return };
    for (k, v) in std::env::vars().filter(|(k, v)| k != "APPDIR" && v.contains(&dir)) {
        let rest: Vec<&str> = v.split(':').filter(|p| !p.contains(&dir)).collect();
        if rest.is_empty() { c.env_remove(k) } else { c.env(k, rest.join(":")) };
    }
    c.env_remove("APPDIR").env_remove("APPIMAGE").env_remove("GTK_THEME");
}

/// Запустить чужую программу: она живёт сама по себе и после выхода Киры.
fn spawn(words: &[String]) -> Res<()> {
    let bad = || format!("Не удалось запустить {}.", words.first().map_or("программу", |w| w));
    let mut c = Command::new(words.first().ok_or_else(bad)?);
    clean(&mut c);
    let mut child = c.args(&words[1..]).current_dir(kira_core::files::home()).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| { log::warn!("запуск {words:?}: {e}"); bad() })?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Модель закрывается вместе с программой, даже после сбоя: за этим следит маленький сторож.
fn tie(c: &Child) -> Result<(), String> {
    let script = "while kill -0 \"$1\" 2>/dev/null && kill -0 \"$2\" 2>/dev/null; do sleep 1; done; kill \"$2\" 2>/dev/null";
    let s = Command::new("/bin/sh").args(["-c", script, "kira-watch", &std::process::id().to_string(), &c.id().to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let mut s = s.map_err(|e| format!("Не получилось привязать модель к программе: {e}"))?;
    std::thread::spawn(move || s.wait());
    Ok(())
}

pub fn open(target: &str) -> Res<()> {
    let bad = "Система не смогла это открыть.";
    let mut c = Command::new("xdg-open");
    clean(&mut c);
    let mut child = c.arg(target).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| { log::warn!("xdg-open: {e}"); bad })?;
    // Обычно он сразу выходит, но иногда ждёт саму открытую программу: столько не ждём.
    for _ in 0..50 {
        match child.try_wait() {
            Ok(Some(s)) => return if s.success() { Ok(()) } else { Err(bad.into()) },
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    std::thread::spawn(move || child.wait());
    Ok(())
}
fn run(program: &str, args: &[&str]) -> Option<String> {
    let mut c = Command::new(program);
    clean(&mut c);
    let o = c.args(args).env("LC_ALL", "C").stdin(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Адрес файла для D-Bus: file:///home/…
fn uri(path: &str) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
    path.bytes().fold("file://".into(), |a: String, b| if safe(b) { a + &(b as char).to_string() } else { format!("{a}%{b:02X}") })
}

// -- окно человека ---------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Front {
    id: isize,
    pid: u32,
    app: String,
    title: String,
    /// в Wayland окно известно только через AT-SPI
    node: Option<Node>,
}

/// Имя программы: как она назвала своё окно, а если никак — по файлу.
fn app_name(class: &str, pid: u32) -> String {
    if !class.is_empty() {
        return class.into();
    }
    exe(pid).rsplit('/').next().unwrap_or("").to_lowercase()
}
fn exe(pid: u32) -> String {
    std::fs::read_link(format!("/proc/{pid}/exe")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn front() -> Option<Front> {
    if let Ok(x) = x() {
        return x.front().map(|w| Front { id: w.id as isize, pid: w.pid, app: app_name(&w.class, w.pid), title: w.title, node: None });
    }
    // Перед человеком может быть окно самой Киры: тогда — то, с которым он работал до него.
    static LAST: Mutex<Option<Node>> = Mutex::new(None);
    let all: Vec<atspi::Win> = atspi::windows().into_iter().filter(|w| w.pid != std::process::id()).collect();
    let mut last = LAST.lock().unwrap();
    let w = all.iter().find(|w| w.active).or_else(|| all.iter().find(|w| Some(&w.node) == last.as_ref()))?;
    *last = Some(w.node.clone());
    let mut h = std::hash::DefaultHasher::new();
    w.node.hash(&mut h);
    Some(Front { id: (h.finish() >> 33) as isize | 1, pid: w.pid, app: w.app.clone(), title: w.title.clone(), node: Some(w.node.clone()) })
}
/// Это же окно в AT-SPI.
fn node_of(f: &Front) -> Option<Node> {
    if f.node.is_some() {
        return f.node.clone();
    }
    let all = atspi::windows();
    // У программ из Flatpak номер процесса внутри свой: тогда узнаём окно по заголовку.
    let best = all.iter().map(|w| ((w.pid == f.pid && f.pid != 0) as u8 * 4 + (w.title == f.title && !w.title.is_empty()) as u8 * 3 + w.active as u8, w)).max_by_key(|w| w.0)?;
    (best.0 >= 3).then(|| best.1.node.clone())
}
const NOTHING: &str = "Нет открытого окна.";

pub fn cursor() -> Option<(i32, i32)> {
    x().ok().map(|x| x.cursor())
}

/// Прочитанное последним: чтобы нажать элемент, нужно помнить, где он в дереве.
#[derive(Default)]
struct Last {
    window: isize,
    items: Vec<(Element, Node)>,
    focus: Option<Focus>,
}

pub struct Desk {
    apps: apps::Apps,
    watch: Mutex<Option<Arc<Watch>>>,
    mouse: AtomicBool,
    last: Mutex<Last>,
    /// номер отложенного выключения, 0 — его нет
    power: Arc<AtomicU64>,
}

impl Desk {
    pub fn new() -> Arc<Self> {
        log::info!("рабочий стол: {}, {}", std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(), if wayland() { "Wayland: мышь, клавиши и чужие окна недоступны" } else { "X11" });
        Arc::new(Desk { apps: apps::Apps::load(), watch: Mutex::new(None), mouse: AtomicBool::new(true), last: Default::default(), power: Default::default() })
    }
    fn guard_now(&self) -> Option<Arc<Watch>> {
        self.watch.lock().unwrap().clone()
    }
    fn halted(&self) -> bool {
        self.guard_now().is_some_and(|g| g.tripped().is_some())
    }

    fn read(&self, f: &Front) -> Page {
        let Some(n) = node_of(f) else {
            if !atspi::works() { log::warn!("нет службы AT-SPI (пакет at-spi2-core): окна не читаются") }
            return Page::default();
        };
        let mut p = atspi::read(&n, browser(&f.app));
        if let Some([x0, y0, w, _]) = x().ok().and_then(|x| x.inner(f.id as u32)) {
            // На экране с крупным масштабом программы считают в своих точках, а мышь — в настоящих.
            let k = if p.size.0 > 0 { (w as f64 / p.size.0 as f64).round().clamp(1.0, 4.0) as i32 } else { 1 };
            for (e, _) in &mut p.items {
                (e.x, e.y) = (x0 + e.x * k, y0 + e.y * k);
            }
        }
        *self.last.lock().unwrap() = Last { window: f.id, items: p.items.clone(), focus: p.focus.clone() };
        p
    }

    fn press_mouse(&self, x1: i32, y1: i32, double: bool, right: bool) -> Res<()> {
        let x = x()?;
        let g = self.guard_now();
        if let Some(g) = &g {
            g.moving(true);
        }
        let (x0, y0) = x.cursor();
        let go = || -> Res<()> {
            for i in 1..13 {
                // видно, куда идёт курсор
                let k = i as f64 / 12.0;
                let k = k * k * (3.0 - 2.0 * k);
                x.motion(x0 + ((x1 - x0) as f64 * k) as i32, y0 + ((y1 - y0) as f64 * k) as i32)?;
                std::thread::sleep(Duration::from_millis(12));
            }
            for _ in 0..if double { 2 } else { 1 } {
                x.button(if right { 3 } else { 1 })?;
                std::thread::sleep(Duration::from_millis(45));
            }
            Ok(())
        };
        let r = go();
        if let Some(g) = &g {
            g.moving(false);
        }
        r
    }
}

impl Desktop for Desk {
    fn screen(&self) -> Screen {
        let Some(f) = front() else { return Screen::default() };
        let p = self.read(&f);
        Screen { window: f.id, browser: browser(&f.app), title: f.title, app: f.app, items: p.items.into_iter().map(|i| i.0).collect(), texts: p.texts, ..Default::default() }
    }

    fn context(&self, screen: Option<&Screen>) -> Res<Context> {
        let given = screen.filter(|s| s.window != 0).and_then(|s| {
            let w = x().ok()?.win(s.window as u32)?;
            Some(Front { id: s.window, pid: w.pid, app: app_name(&w.class, w.pid), title: w.title, node: None })
        });
        let Some(f) = given.or_else(front) else { return Ok(Context::default()) };
        if let (None, Ok(x)) = (screen, x()) {
            x.focus(f.id as u32)?; // ввод пойдёт сюда, а не в строку помощника
        }
        let p = self.read(&f);
        let browser = browser(&f.app);
        // Не знаем, что в фокусе: Enter и печать по решению модели спросят разрешения.
        let (focus_name, focus_kind, password, console) = p.focus.map_or((String::new(), "Unknown".to_string(), false, false), |f| (f.name, f.kind.to_string(), f.password, f.terminal));
        let has_send = !browser && ["Edit", "Document"].contains(&focus_kind.as_str()) && {
            // Ничего не прочитали — считаем, что отправка возможна.
            p.items.is_empty() || p.items.iter().any(|(e, _)| !["Edit", "Document"].contains(&e.kind.as_str()) && outbound(&e.name))
        };
        let dialog = x().is_ok_and(|x| x.dialog(f.id as u32));
        Ok(Context { title: if f.title.is_empty() { f.app.clone() } else { f.title }, app: f.app, password, focus_name, focus_kind, browser, has_send, dialog, console, ..Default::default() })
    }

    fn find_app(&self, name: &str) -> Option<App> {
        self.apps.find(name)
    }
    fn app_count(&self) -> usize {
        self.apps.count()
    }
    fn launch(&self, a: &App) -> Res<()> {
        if let (true, Ok(x)) = (a.window != 0, x()) {
            if x.win(a.window as u32).is_some() {
                return x.focus(a.window as u32);
            }
        }
        let r = match a.launch.strip_prefix("cmd:") {
            Some(c) => spawn(&c.split(' ').map(String::from).collect::<Vec<_>>()),
            None => self.apps.run(&a.launch).unwrap_or_else(|| open(&a.launch)),
        };
        r.map_err(|_| format!("Не удалось запустить {}.", a.name))
    }

    fn click(&self, s: &Screen, e: &Element, double: bool, right: bool) -> Res<()> {
        if let Ok(x) = x() {
            x.win(s.window as u32).ok_or("Окно уже закрыто.")?;
            x.focus(s.window as u32)?;
        }
        if self.halted() {
            return Ok(());
        }
        let node = { let l = self.last.lock().unwrap(); if l.window == s.window { l.items.iter().find(|i| i.0 == *e).map(|i| i.1.clone()) } else { None } };
        // Кнопку нажимает сама программа: её не закроет другое окно. В строках списков щелчок и открытие — разное, там нужна мышь.
        let own = ["Button", "MenuItem", "TabItem", "CheckBox", "RadioButton", "Hyperlink", "ComboBox"].contains(&e.kind.as_str());
        if let Some(n) = node.filter(|_| !double && !right && (own || wayland())) {
            // У поля ввода «нажать» значит «ввод закончен», а нужен в нём курсор.
            let field = ["Edit", "Document"].contains(&e.kind.as_str());
            if (field && atspi::grab(&n)) || atspi::press(&n) || (wayland() && atspi::grab(&n)) {
                return Ok(());
            }
        }
        let x = x()?;
        // Кружок Киры прозрачен для щелчков по краям, но середина может закрыть кнопку: проверяем, кто сверху.
        let me = std::process::id();
        let hit = |w: &&x11::Win| !w.hidden && x.frame(w.id).is_some_and(|f| e.x >= f[0] && e.y >= f[1] && e.x < f[0] + f[2] && e.y < f[1] + f[3]);
        if let Some(top) = x.all().iter().find(hit) {
            if top.pid == me {
                THROUGH.store(true, Ordering::SeqCst); // окна Киры на миг пропускают мышь сквозь себя
                std::thread::sleep(Duration::from_millis(150));
            } else if top.id != s.window as u32 && x.win(s.window as u32).is_some_and(|w| w.pid != top.pid) {
                return Err(format!("Кнопку «{}» закрывает другое окно.", cut(&e.name, 40)));
            }
        }
        let r = self.press_mouse(e.x, e.y, double, right);
        THROUGH.store(false, Ordering::SeqCst);
        r
    }

    fn press(&self, keys: &str) -> Res<()> {
        if self.halted() {
            return Ok(());
        }
        let x = x()?;
        let side = |right: bool| -> Res<()> {
            let w = x.front().ok_or(NOTHING)?;
            let a = x.area(w.id);
            x.set_frame(w.id, [a[0] + if right { a[2] / 2 } else { 0 }, a[1], a[2] / 2, a[3]])
        };
        match keys {
            "win+left" => return side(false),
            "win+right" => return side(true),
            "win+up" => return self.window("maximize"),
            "win+down" => return self.window("minimize"),
            "win+d" => return x.desktop(),
            "win+printscreen" => {
                let dir = apps::folder("PICTURES").join("Снимки экрана");
                let save = || -> Option<()> {
                    let jpeg = kira_core::extras::sight::jpeg(&x.shot(None).ok()?).ok()?;
                    std::fs::create_dir_all(&dir).ok()?;
                    std::fs::write(dir.join(format!("Снимок экрана {}.jpg", kira_core::app::stamp().replace(':', "-"))), jpeg).ok()
                };
                return save().ok_or("Снимок экрана не получился.".into());
            }
            "esc" => {
                if let Some(g) = self.guard_now() {
                    g.own_escape();
                }
            }
            _ => {}
        }
        x.chord(keys)
    }

    fn type_text(&self, t: &str) -> Res<()> {
        let f = front().ok_or("Не вижу окна, куда печатать.")?;
        let Ok(x) = x() else {
            let focus = self.read(&f).focus.filter(|n| n.editable && !n.terminal);
            return if focus.is_some_and(|n| atspi::insert(&n.node, t)) { Ok(()) } else { Err(WAYLAND.into()) };
        };
        let id = f.id as u32;
        x.focus(id)?;
        x.print(t, &|| {
            if self.halted() {
                return Err("Остановился.".into());
            }
            if x.active() != id { Err("Окно сменилось, поэтому я перестал печатать.".into()) } else { Ok(()) }
        })
    }

    fn scroll(&self, up: bool, pages: f64) -> Res<()> {
        let x = x()?;
        if let Some(w) = x.front() {
            x.focus(w.id)?;
            let (cx, cy) = x.cursor();
            if let Some(f) = x.frame(w.id).filter(|f| cx < f[0] || cy < f[1] || cx >= f[0] + f[2] || cy >= f[1] + f[3]) {
                // Колесо крутит то, что под курсором: ставим его в середину окна.
                x.motion(f[0] + f[2] / 2, f[1] + f[3] / 2)?;
                if let Some(g) = self.guard_now() {
                    g.expect();
                }
            }
        }
        for _ in 0..(pages * 6.0).round().max(1.0) as u32 {
            if self.halted() {
                break;
            }
            x.button(if up { 4 } else { 5 })?;
            std::thread::sleep(Duration::from_millis(14));
        }
        Ok(())
    }

    fn volume(&self, op: &str, value: u32) -> Res<()> {
        // Не знаем, сколько сейчас, — не угадываем: было 90, стало бы 40.
        let now = || self.level().map(|l| l.0).ok_or("Не получилось узнать, какая сейчас громкость. Нужна программа wpctl или pactl.");
        let step = if value == 0 { 10 } else { value };
        let to = match op { "set" => value.min(100), "up" => (now()? + step).min(100), "mute" => 0, _ => now()?.saturating_sub(step) };
        let (part, pct) = (format!("{:.2}", to as f64 / 100.0), format!("{to}%"));
        let wp = |a: &[&str]| run("wpctl", a).is_some();
        let pa = |a: &[&str]| run("pactl", a).is_some();
        const W: &str = "@DEFAULT_AUDIO_SINK@";
        const P: &str = "@DEFAULT_SINK@";
        let ok = match op {
            "mute" => wp(&["set-mute", W, "toggle"]) || pa(&["set-sink-mute", P, "toggle"]),
            "set" | "up" => (wp(&["set-volume", W, &part]) && wp(&["set-mute", W, "0"])) || (pa(&["set-sink-volume", P, &pct]) && pa(&["set-sink-mute", P, "0"])),
            _ => wp(&["set-volume", W, &part]) || pa(&["set-sink-volume", P, &pct]),
        };
        if ok { Ok(()) } else { Err("Не получилось изменить громкость: система не ответила. Нужна программа wpctl или pactl.".into()) }
    }
    fn media(&self, op: &str) -> Res<()> {
        let go = || -> zbus::Result<bool> {
            let c = Connection::session()?;
            let names: Vec<String> = c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &())?.body().deserialize()?;
            let state = |n: &String| -> u8 {
                let v = c.call_method(Some(n.as_str()), "/org/mpris/MediaPlayer2", Some("org.freedesktop.DBus.Properties"), "Get", &("org.mpris.MediaPlayer2.Player", "PlaybackStatus"));
                match v.ok().and_then(|m| m.body().deserialize::<zbus::zvariant::OwnedValue>().ok()).and_then(|v| String::try_from(v).ok()).as_deref() { Some("Playing") => 2, Some("Paused") => 1, _ => 0 }
            };
            let Some(who) = names.iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")).max_by_key(|n| state(n)) else { return Ok(false) };
            c.call_method(Some(who.as_str()), "/org/mpris/MediaPlayer2", Some("org.mpris.MediaPlayer2.Player"), match op { "next" => "Next", "prev" => "Previous", _ => "PlayPause" }, &())?;
            Ok(true)
        };
        match go() {
            Ok(true) => Ok(()),
            Ok(false) => Err("Не вижу программы, которая играет музыку или видео.".into()),
            Err(e) => { log::warn!("музыка: {e}"); Err("Программа с музыкой не послушалась.".into()) }
        }
    }
    fn players(&self) -> Option<Vec<Player>> {
        pc::players()
    }
    fn player(&self, id: &str, op: &str) -> Res<()> {
        pc::player(id, op)
    }
    fn programs(&self) -> Vec<String> {
        pc::programs()
    }
    fn state(&self, what: &str) -> Res<String> {
        pc::state(what)
    }
    fn set(&self, what: &str, value: &str) -> Res<()> {
        pc::set(self, what, value)
    }
    fn run(&self, script: &str, admin: bool) -> Res<kira_core::system::Ran> {
        pc::run(self, script, admin)
    }
    fn window(&self, op: &str) -> Res<()> {
        let x = x()?;
        let w = x.front().ok_or(NOTHING)?.id;
        match op {
            "close" => x.close(w), // программа сама спросит о сохранении
            "minimize" => x.minimize(w),
            "maximize" => x.maximize(w, true),
            _ => x.maximize(w, false),
        }
    }
    fn power(&self, op: &str) -> Res<()> {
        const NO: &str = "Система отказалась это сделать.";
        fn ask<B: serde::Serialize + zbus::zvariant::DynamicType>(what: &str, body: &B) -> Res<zbus::Message> {
            let go = || Connection::system()?.call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), what, body);
            go().map_err(|e| { log::warn!("питание, {what}: {e}"); NO.into() })
        }
        let can = |what: &str| -> Res<()> {
            let said: String = ask(what, &())?.body().deserialize().map_err(|_| NO)?;
            if ["yes", "challenge"].contains(&said.as_str()) { Ok(()) } else { Err(NO.into()) }
        };
        // 0 — ничего не ждёт; иначе номер ожидающего выключения.
        let later = |what: &'static str| {
            static N: AtomicU64 = AtomicU64::new(0);
            let (p, mine) = (self.power.clone(), N.fetch_add(1, Ordering::SeqCst) + 1);
            p.store(mine, Ordering::SeqCst);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(30));
                if p.compare_exchange(mine, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    let _ = ask(what, &(true,)); // true — системе можно спросить пароль, если он нужен
                }
            });
            Ok(())
        };
        match op {
            "lock" => {
                let session = || Connection::system()?.call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1/session/auto", Some("org.freedesktop.login1.Session"), "Lock", &());
                let screen = || Connection::session()?.call_method(Some("org.freedesktop.ScreenSaver"), "/org/freedesktop/ScreenSaver", Some("org.freedesktop.ScreenSaver"), "Lock", &());
                session().or_else(|_| screen()).map(drop).map_err(|_| NO.into())
            }
            "sleep" => can("CanSuspend").and_then(|_| ask("Suspend", &(true,))).map(drop),
            "shutdown" => can("CanPowerOff").and_then(|_| later("PowerOff")),
            "restart" => can("CanReboot").and_then(|_| later("Reboot")),
            _ => if self.power.swap(0, Ordering::SeqCst) == 0 { Err("Нечего отменять.".into()) } else { Ok(()) },
        }
    }

    fn open_url(&self, url: &str) -> Res<()> {
        open(url)
    }
    fn open_file(&self, path: &str) -> Res<()> {
        // Программа из меню запускается, остальные файлы .desktop система откроет как текст.
        self.apps.run(path).unwrap_or_else(|| open(path)).map_err(|_| "Система не смогла открыть этот файл.".into())
    }
    fn reveal(&self, path: &str) -> Res<()> {
        let show = || Connection::session()?.call_method(Some("org.freedesktop.FileManager1"), "/org/freedesktop/FileManager1", Some("org.freedesktop.FileManager1"), "ShowItems", &(vec![uri(path)], ""));
        if show().is_ok() {
            return Ok(());
        }
        // Такой программы нет: открываем хотя бы папку.
        open(&std::path::Path::new(path).parent().map_or(path.into(), |p| p.to_string_lossy().into_owned())).map_err(|_| "Папка не открылась.".into())
    }
    fn guard(&self) -> Arc<dyn Guard> {
        let g = Watch::start(self.mouse.load(Ordering::SeqCst));
        *self.watch.lock().unwrap() = Some(g.clone());
        g
    }
    fn mouse_stops(&self, on: bool) {
        self.mouse.store(on, Ordering::SeqCst);
    }

    fn front(&self) -> isize {
        front().map_or(0, |f| f.id)
    }
    fn focus(&self, w: isize) -> Res<()> {
        let x = x()?;
        x.win(w as u32).ok_or("Этого окна уже нет.")?;
        x.focus(w as u32)
    }
    fn close(&self, w: isize) -> Res<()> {
        x()?.close(w as u32)
    }
    fn selection(&self) -> Res<Picked> {
        let f = front().ok_or(NOTHING)?;
        let c = self.context(None)?;
        if c.password {
            return Err("Это поле для пароля.".into());
        }
        let focus = self.last.lock().unwrap().focus.clone();
        let mut text = focus.as_ref().map(|n| atspi::selected(&n.node)).unwrap_or_default();
        if text.trim().is_empty() {
            if terminal(&c) {
                return Err("Из терминала выделенное не беру.".into());
            }
            text = copied(x()?)?;
        }
        Ok(Picked { text: text.replace("\r\n", "\n").replace('\r', "\n"), editable: focus.is_some_and(|n| n.editable), window: f.id })
    }
    fn paste(&self, t: &str) -> Res<()> {
        let f = front().ok_or(NOTHING)?;
        let Ok(x) = x() else { return self.type_text(t) };
        x.focus(f.id as u32)?;
        let was = save();
        copy(t)?;
        let r = x.chord("ctrl+v");
        // Программа читает буфер не сразу: раньше времени вернули бы ей прежнее содержимое.
        std::thread::sleep(Duration::from_millis(600));
        restore(was);
        r
    }
    fn copy(&self, t: &str) -> Res<()> {
        copy(t)
    }
    fn picture(&self) -> Res<Shot> {
        let x = x()?;
        picture(x, x.front().ok_or(NOTHING)?.id)
    }
    fn own_picture(&self) -> Res<Shot> {
        let x = x()?;
        picture(x, own(x).filter(|w| !w.hidden).ok_or("Моё окно закрыто.")?.id)
    }
    fn own_front(&self) -> bool {
        x().is_ok_and(|x| own(x).is_some_and(|w| x.active() == w.id))
    }
    fn level(&self) -> Option<(u32, bool)> {
        // «Volume: 0.40 [MUTED]»
        if let Some(t) = run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]) {
            let v: f64 = t.split_whitespace().nth(1)?.parse().ok()?;
            return Some(((v * 100.0).round() as u32, t.contains("MUTED")));
        }
        // «Volume: front-left: 26214 /  40% / -23.88 dB, …»
        let t = run("pactl", &["get-sink-volume", "@DEFAULT_SINK@"])?;
        let v = t.split('%').next()?.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
        Some((v, run("pactl", &["get-sink-mute", "@DEFAULT_SINK@"]).is_some_and(|t| t.ends_with("yes"))))
    }
    fn place(&self) -> Option<Place> {
        let x = x().ok()?;
        let w = x.front()?;
        let mut raw = x.frame(w.id)?.to_vec();
        raw.push(x.has(w.id, "_NET_WM_STATE_MAXIMIZED_VERT") as i32);
        // Закрытую программу открываем заново по её файлу .desktop: так же, как из меню.
        Some(Place { window: w.id as isize, exe: self.apps.of(&w).map(|a| a.path()).unwrap_or_default(), title: w.title, raw })
    }
    fn put_back(&self, p: &Place) -> Res<()> {
        let x = x()?;
        let [a, b, c, d, big]: [i32; 5] = p.raw.clone().try_into().map_err(|_| "Не помню, где стояло окно.")?;
        let w = p.window as u32;
        x.win(w).ok_or("Этого окна уже нет.")?;
        x.focus(w)?;
        if big == 1 { x.maximize(w, true) } else { x.set_frame(w, [a, b, c, d]) }
    }
    fn game(&self) -> Option<Game> {
        let x = x().ok()?;
        let w = x.front().filter(|w| w.id == x.active() && x.has(w.id, "_NET_WM_STATE_FULLSCREEN"))?;
        let game = w.class.starts_with("steam_app_") || exe(w.pid).contains("/steamapps/common/") || self.apps.of(&w).is_some_and(|a| a.game);
        game.then(|| Game { pid: w.pid, name: app_name(&w.class, w.pid) })
    }
    fn running(&self, p: u32) -> bool {
        std::path::Path::new(&format!("/proc/{p}")).exists()
    }
}

fn own(x: &x11::X) -> Option<x11::Win> {
    x.all().into_iter().find(|w| w.pid == std::process::id() && ["Кира", "Kira"].contains(&w.title.as_str()))
}
fn picture(x: &x11::X, w: u32) -> Res<Shot> {
    x.focus(w)?; // на снимке нужно само окно, а не то, что поверх него
    std::thread::sleep(Duration::from_millis(250));
    x.shot(Some(x.frame(w).ok_or("Снимок окна не получился.")?))
}

// -- буфер обмена -------------------------------------------------------------------------------------------

enum Saved {
    Text(String),
    Files(Vec<std::path::PathBuf>),
    Picture(arboard::ImageData<'static>),
    Nothing,
}
/// Буфер живёт, пока жив его хозяин, поэтому он один на всю программу.
fn board<T>(f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>) -> Res<T> {
    static ONE: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
    let mut b = ONE.lock().unwrap();
    if b.is_none() {
        *b = arboard::Clipboard::new().inspect_err(|e| log::warn!("буфер обмена: {e}")).ok();
    }
    f(b.as_mut().ok_or("Буфер обмена недоступен.")?).map_err(|e| { log::info!("буфер обмена: {e}"); "Буфер обмена не принял текст.".into() })
}
fn save() -> Saved {
    board(|b| b.get().file_list()).map(Saved::Files).or_else(|_| board(|b| b.get_image()).map(Saved::Picture)).or_else(|_| board(|b| b.get_text()).map(Saved::Text)).unwrap_or(Saved::Nothing)
}
fn restore(s: Saved) {
    let _ = board(|b| match s {
        Saved::Text(t) => b.set_text(t),
        Saved::Files(f) => b.set().file_list(&f),
        Saved::Picture(p) => b.set_image(p),
        Saved::Nothing => b.clear(),
    });
}
fn copy(t: &str) -> Res<()> {
    board(|b| b.set_text(t))
}
pub fn clipboard() -> String {
    board(|b| b.get_text()).unwrap_or_default()
}
fn copied(x: &x11::X) -> Res<String> {
    let was = save();
    let _ = board(|b| b.clear());
    x.chord("ctrl+c")?;
    let end = Instant::now() + Duration::from_millis(900);
    let mut t = String::new();
    while Instant::now() < end && t.is_empty() {
        std::thread::sleep(Duration::from_millis(30));
        t = clipboard();
    }
    restore(was);
    Ok(t)
}

// -- окна самой Киры -------------------------------------------------------------------------------------------

/// Кружок пропускает мышь сквозь себя: Кира щёлкает по кнопке под ним.
pub static THROUGH: AtomicBool = AtomicBool::new(false);

/// Срезать углы кружка, если система не умеет прозрачных окон. false — его ещё нет на экране.
pub fn round(side: u32) -> bool {
    let Ok(x) = x() else { return true };
    // Номер окна меняется вместе с рамкой, поэтому ищем его каждый раз по заголовку.
    let orb = x.all().into_iter().find(|w| w.pid == std::process::id() && w.title == "Кира — кружок");
    orb.is_some_and(|w| x.round(w.id, side as u16).is_ok())
}

/// С прошлого вызова щёлкнули мимо окон Киры. В Wayland о чужих щелчках узнать нельзя: там кружок сам не прячется.
pub fn clicked_away() -> bool {
    static SEEN: AtomicU32 = AtomicU32::new(0);
    static WAS: AtomicU32 = AtomicU32::new(0);
    static ON: std::sync::Once = std::sync::Once::new();
    ON.call_once(|| x11::on_click(|| { SEEN.fetch_add(1, Ordering::SeqCst); }));
    let now = SEEN.load(Ordering::SeqCst);
    if WAS.swap(now, Ordering::SeqCst) == now {
        return false;
    }
    let Ok(x) = x() else { return false };
    let (cx, cy) = x.cursor();
    x.all().iter().find(|w| !w.hidden && x.frame(w.id).is_some_and(|f| cx >= f[0] && cy >= f[1] && cx < f[0] + f[2] && cy < f[1] + f[3])).is_none_or(|w| w.pid != std::process::id())
}

// -- ключи и входы: связка ключей системы (Secret Service: GNOME Keyring, KWallet, KeePassXC) ------------------------

/// Метка в файле вместо ключа: сам ключ на диск открытым текстом не попадает никогда.
const KEPT: &[u8] = b"secret-service, own";
fn ring<T>(f: impl FnOnce(&secret_service::blocking::Collection) -> Result<T, secret_service::Error>) -> Result<T, String> {
    use secret_service::{blocking::SecretService, EncryptionType, Error};
    let go = || {
        let s = SecretService::connect(EncryptionType::Dh)?;
        let c = match s.get_default_collection() {
            Err(Error::NoResult) => s.create_collection("Kira", "default")?, // связки ещё нет: система спросит для неё пароль
            c => c?,
        };
        if c.is_locked()? {
            c.unlock()?;
        }
        f(&c)
    };
    go().map_err(|e| {
        log::warn!("связка ключей: {e}");
        match e {
            Error::NoResult => "В связке ключей нет этой записи. Введите ключ заново.".into(),
            Error::Locked | Error::Prompt => "Связка ключей закрыта. Откройте её паролем и повторите.".into(),
            _ => "В системе не работает связка ключей, а хранить ключ открытым текстом нельзя. Установите GNOME Keyring или включите KWallet и повторите.".to_string(),
        }
    })
}
fn who_is(who: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", "local.kira.assistant"), ("account", who)])
}
pub fn seal(who: &str, b: &[u8]) -> Result<Vec<u8>, String> {
    ring(|c| {
        // Пустое — стереть. Записи может уже и не быть: это не ошибка.
        if b.is_empty() {
            return c.search_items(who_is(who))?.iter().try_for_each(|i| i.delete());
        }
        c.create_item(&format!("Кира: {who}"), who_is(who), b, true, "application/octet-stream").map(drop)
    })?;
    Ok(KEPT.to_vec())
}
pub fn unseal(who: &str, _: &[u8]) -> Result<Vec<u8>, String> {
    ring(|c| c.search_items(who_is(who))?.first().ok_or(secret_service::Error::NoResult)?.get_secret())
}

// -- проверка для разработчика -----------------------------------------------------------------------------------

/// Настоящая работа в чужом окне: rust/tools/linux_window.py. Только по прямой просьбе разработчика.
fn try_input(d: &Arc<Desk>) -> Vec<String> {
    use kira_core::executor::by_voice;
    let mut out: Vec<String> = vec![];
    let mut say = |ok: bool, t: String| out.push(format!("{} {t}", if ok { "ДА " } else { "НЕТ" }));
    let nap = |ms| std::thread::sleep(Duration::from_millis(ms));
    let s = d.screen();
    say(s.title == "Проверка Киры", format!("окно «{}» ({}), элементы {:?}, тексты {:?}", s.title, s.app, s.items.iter().map(|e| format!("{} {} {},{}", e.kind, e.name, e.x, e.y)).collect::<Vec<_>>(), s.texts));
    let click = |name: &str, right: bool| { let s = d.screen(); by_voice(&s.items, name).cloned().map(|e| d.click(&s, &e, false, right)) };
    let r = click("Поздороваться", false);
    nap(400);
    let t = d.screen().texts;
    say(r == Some(Ok(())) && t.iter().any(|t| t == "Нажато: 1"), format!("кнопка нажата без мыши: {r:?}, {t:?}"));
    // То же самое мышью: элемент, которого в прочитанном нет, остаётся только щёлкнуть.
    let s = d.screen();
    let e = s.items.iter().find(|e| e.name == "Поздороваться").cloned().unwrap_or_default();
    *d.last.lock().unwrap() = Last::default();
    let r = d.click(&s, &e, false, false);
    nap(400);
    let t = d.screen().texts;
    say(r.is_ok() && t.iter().any(|t| t == "Нажато: 2") && cursor() == Some((e.x, e.y)), format!("щелчок мышью: {r:?}, {t:?}, курсор {:?}", cursor()));
    let r = click("Имя", false);
    nap(200);
    let c = d.context(None);
    say(r == Some(Ok(())) && c.as_ref().is_ok_and(|c| c.focus_kind == "Edit" && c.focus_name == "Имя" && !c.password), format!("поле в фокусе: {:?}", c.map(|c| (c.focus_kind, c.focus_name, c.password))));
    const LINE: &str = "Привет, мир! Ёж и 5 яиц — Hello, World №7 €";
    let r = d.type_text(LINE);
    nap(300);
    let got = d.press("ctrl+a").and_then(|_| { nap(200); d.selection() });
    say(r.is_ok() && got.as_ref().is_ok_and(|p| p.text == LINE && p.editable), format!("печать: {r:?}, выделено {got:?}"));
    let _ = copy("прежний буфер");
    let r = d.paste("Вставка");
    let got = d.press("ctrl+a").and_then(|_| { nap(200); d.selection() }).map(|p| p.text);
    say(r.is_ok() && got == Ok("Вставка".into()) && clipboard() == "прежний буфер", format!("вставка: {got:?}, буфер «{}»", clipboard()));
    let r = x().map(copied);
    say(r == Ok(Ok("Вставка".into())), format!("выделенное через буфер: {r:?}, буфер «{}»", clipboard()));
    let _ = click("Пароль", false);
    nap(200);
    say(d.context(None).is_ok_and(|c| c.password) && d.selection().is_err(), "поле пароля узнано".into());
    let at = |d: &Desk| { nap(700); d.place().map(|p| p.raw).unwrap_or_default() };
    let (first, place) = (at(d), d.place());
    let a = d.place().and_then(|p| Some(x().ok()?.area(p.window as u32))).unwrap_or_default();
    let r = d.press("win+left");
    let left = at(d);
    say(r.is_ok() && left[..2] == a[..2] && (left[2] - a[2] / 2).abs() < 12, format!("окно влево: {first:?} -> {left:?}, экран {a:?}"));
    let r = d.window("maximize");
    let big = at(d);
    say(r.is_ok() && big[4] == 1 && big[2] >= a[2] - 4, format!("развёрнуто: {big:?}"));
    let r = place.as_ref().map(|p| d.put_back(p));
    let back = at(d);
    say(r == Some(Ok(())) && back == first, format!("место возвращено: {r:?} {back:?}"));
    let id = d.front();
    let r = d.window("minimize");
    nap(600);
    say(r.is_ok() && d.front() != id, format!("свёрнуто: {r:?}"));
    let r = d.focus(id);
    say(r.is_ok() && d.front() == id, format!("возвращено вперёд: {r:?}"));
    let p = d.picture();
    say(p.as_ref().is_ok_and(|p| p.width as i32 == first[2] && p.rgb.iter().any(|b| *b != p.rgb[0])), format!("снимок окна: {:?}", p.map(|s| (s.width, s.height))));
    // Остановка: Esc дважды и мышь, взятая рукой. Нажимаем за человека.
    let g = d.guard();
    for _ in 0..2 { let _ = x().and_then(|x| x.hold_escape()); nap(120) }
    say(g.tripped().is_some_and(|w| w.contains("Esc")), format!("Esc дважды: {:?}", g.tripped()));
    g.close();
    let g = d.guard();
    g.expect();
    let _ = x().and_then(|x| { let (a, b) = x.cursor(); x.motion(if a > 600 { a - 500 } else { a + 500 }, b) });
    nap(600);
    say(g.tripped().is_some_and(|w| w.contains("мышь")), format!("мышь взяли: {:?}", g.tripped()));
    g.close();
    let r = d.close(id);
    nap(800);
    say(r.is_ok() && x().is_ok_and(|x| x.win(id as u32).is_none()), format!("окно закрыто: {r:?}"));
    out
}

/// Пройти живое окно Киры, запущенной отдельно, как это сделал бы человек. Снимки — в папку из последнего аргумента.
fn try_ui(d: &Arc<Desk>) {
    use kira_core::executor::by_voice;
    let dir = std::env::args().next_back().unwrap_or_default();
    let nap = |ms| std::thread::sleep(Duration::from_millis(ms));
    let shot = |n: &str| if let Ok(b) = x().and_then(|x| x.shot(None)).and_then(|s| kira_core::extras::sight::jpeg(&s)) { let _ = std::fs::write(format!("{dir}/{n}.jpg"), b); };
    // Печатаем сразу: зависшую проверку закроют снаружи, и должно быть видно, на чём она встала.
    let say = |ok: bool, t: String| println!("{} {t}", if ok { "ДА " } else { "НЕТ" });
    let kira = || x().ok().and_then(|x| x.all().into_iter().find(|w| ["Кира", "Kira"].contains(&w.title.as_str())));
    let show = || kira().is_some_and(|w| d.focus(w.id as isize).is_ok());
    let click = |name: &str| { let s = d.screen(); by_voice(&s.items, name).cloned().is_some_and(|e| d.click(&s, &e, false, false).is_ok()) };
    let see = |t: &str, sec: u32| (0..sec * 2).any(|_| {
        let s = d.screen();
        let hit = s.texts.iter().chain(s.items.iter().map(|e| &e.name)).any(|x| x.contains(t));
        if !hit { nap(500) }
        hit
    });
    say((0..60).any(|_| { nap(500); show() }), "окно Киры на экране".into());
    // Окно появляется раньше, чем страница в нём загрузится.
    let s = (0..40).map(|_| { nap(500); d.screen() }).find(|s| s.items.len() > 8).unwrap_or_default();
    say(s.items.len() > 8, format!("окно читается: элементов {}, текстов {}: {:?}", s.items.len(), s.texts.len(), s.items.iter().map(|e| e.name.clone()).take(20).collect::<Vec<_>>()));
    shot("01-main");
    let orb = x().ok().and_then(|x| x.all().into_iter().find(|w| w.title.contains("кружок")).and_then(|w| Some((x.frame(w.id)?, x.has(w.id, "_NET_WM_STATE_ABOVE")))));
    say(orb.is_some_and(|o| o.1 && o.0[0] > 0 && o.0[1] > 0), format!("кружок на экране и поверх окон: {orb:?}"));
    for (page, word) in [("Возможности", "Свои команды"), ("Модели", "Этот компьютер"), ("Монитор", "Скорость ответа"), ("Настройки", "Оформление")] {
        say(click(page) && see(word, 10), format!("раздел «{page}»"));
        nap(1200);
        shot(&format!("02-{page}"));
    }
    say(click("Тёмное"), "тёмное оформление".into());
    nap(1000);
    shot("03-dark");
    say(click("Кира"), "возврат к разговору".into());
    nap(800);
    let ask = |t: &str| show() && click("Напишите, если не хотите говорить") && { nap(300); d.type_text(t).is_ok() } && { nap(200); d.press("enter").is_ok() };
    say(ask("который час") && see("Сейчас", 15), "просьба выполнена".into());
    shot("04-answer");
    say(ask("выключи компьютер") && see("Выключить компьютер", 15), "опасное действие спрашивает разрешения".into());
    shot("05-ask");
    say(click("Нет"), "отказ принят".into());
    nap(1000);
    shot("06-end");
}

/// Проверка без окна, для разработчика: Kira --check. Пишет check.txt в папку программы.
pub fn check() -> i32 {
    use kira_core::monitor::Sensors;
    let d = Desk::new();
    if std::env::var_os("KIRA_CHECK_UI").is_some() {
        try_ui(&d);
        return 0;
    }
    // Нагрузка на чтение: столько раз подряд, и ни одно не должно застрять.
    if let Some(n) = std::env::var("KIRA_CHECK_READ").ok().and_then(|n| n.parse::<u32>().ok()) {
        let (began, mut worst, mut empty) = (Instant::now(), 0, 0);
        for _ in 0..n {
            let at = Instant::now();
            empty += d.screen().items.is_empty() as u32;
            worst = worst.max(at.elapsed().as_millis());
        }
        println!("чтений {n} за {:.1} с, самое долгое {worst} мс, пустых {empty}", began.elapsed().as_secs_f64());
        return 0;
    }
    let mut out = vec![format!("сеанс: {}, X11: {:?}, чтение окон: {}", if wayland() { "Wayland" } else { "X11" }, x().map(|_| "есть"), atspi::works())];
    out.push(format!("программ: {}, браузер: {:?}, настройки: {:?}, загрузки: {:?}", d.app_count(), d.find_app("браузер"), d.find_app("настройки"), d.find_app("загрузки").map(|a| a.launch)));
    let at = Instant::now();
    let s = d.screen();
    out.push(format!("окно: «{}» ({}), элементов {}, текстов {}, за {} мс", s.title, s.app, s.items.len(), s.texts.len(), at.elapsed().as_millis()));
    if std::env::var_os("KIRA_CHECK_INPUT").is_some() {
        out.extend(try_input(&d));
    }
    out.push(format!("громкость: {:?}, 30: {:?} -> {:?}", d.level(), d.volume("set", 30), d.level()));
    out.extend(pc::check(&d));
    out.push(format!("на 10 тише: {:?} -> {:?}", d.volume("down", 10), d.level()));
    out.push(format!("музыка: {:?}", d.media("next")));
    let mut c = sensors::Counters::new();
    let mut disks = vec![kira_core::monitor::Disk { name: "/".into(), ..Default::default() }];
    c.disks(&mut disks);
    std::thread::sleep(Duration::from_millis(1500));
    c.disks(&mut disks);
    out.push(format!("видеокарты: {:?}\nдиски: {disks:?}", c.gpus()));
    out.push(format!("микрофоны: {:?}, колонки: {:?}", kira_core::speech::microphones(), kira_core::speech::default_speakers()));
    let cli = Arc::new(kira_core::cli::Cli::new(&kira_core::config::data_dir(), seal, unseal));
    out.push(format!("claude: {:?}", cli.helper.exe()));
    // У каждого ключа своя запись; стёртое не читается, а соседнее цело; стереть дважды можно.
    let kept = seal("check-1", b"one").and_then(|a| Ok((a, seal("check-2", b"two")?))).and_then(|(a, b)| Ok((a == KEPT, unseal("check-1", &a)?, unseal("check-2", &b)?)));
    if kept.is_ok() {
        let gone = seal("check-1", b"").is_ok() && unseal("check-1", KEPT).is_err() && unseal("check-2", KEPT).is_ok() && seal("check-1", b"").is_ok() && seal("check-2", b"").is_ok() && unseal("check-2", KEPT).is_err();
        out.push(format!("связка ключей: {}, стирает: {gone}", kept == Ok((true, b"one".to_vec(), b"two".to_vec()))));
    } else {
        out.push(format!("связка ключей: {kept:?}"));
    }
    let home = kira_core::config::load(&kira_core::config::data_dir()).map(|c| c.speech_home()).unwrap_or_default();
    // Живой голос считает onnxruntime рядом с программой, остальное — библиотека речи.
    for (title, voice, line) in [("речь", "anna", "Кира, открой калькулятор."), ("английская речь", "heart", "There are eight planets in the solar system.")] {
        let at = Instant::now();
        let heard = kira_core::models::ensure(&home, voice, &|_| {}).and_then(|root| {
            let (a, r) = kira_core::speech::Synth::new(&root, 1.0, voice).and_then(|s| s.audio(line))?;
            Ok(kira_core::speech::Recognizer::new(&root)?.text(&kira_core::speech::resample(&a, r, 16_000)))
        });
        out.push(format!("{title}: {heard:?}, вместе с загрузкой за {} мс", at.elapsed().as_millis()));
    }
    let _ = std::fs::write(kira_core::config::data_dir().join("check.txt"), out.join("\n"));
    println!("{}", out.join("\n"));
    0
}

#[cfg(test)]
mod tests {
    #[test]
    fn file_address() {
        assert_eq!(super::uri("/home/я/a b.txt"), "file:///home/%D1%8F/a%20b.txt");
        assert!(super::browser("google-chrome") && super::browser("firefox_firefox") && super::browser("org.gnome.epiphany") && !super::browser("frozen"));
    }
}
