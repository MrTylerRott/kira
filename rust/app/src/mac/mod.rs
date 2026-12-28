//! macOS: чтение окон через Универсальный доступ, настоящие мышь и клавиатура.
//!
//! Ядро говорит на языке Windows («ctrl+c», «win+left»): здесь это становится Command и раскладкой окон Mac, поэтому
//! защита и быстрые команды одни на обеих системах.

mod apps;
mod ax;
mod guard;
mod pc;
pub mod sensors;

use ax::Ax;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_graphics::display::CGDisplay;
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField, ScrollEventUnit};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use core_graphics::window::{copy_window_info, kCGNullWindowID, kCGWindowListExcludeDesktopElements, kCGWindowListOptionOnScreenOnly};
use guard::Watch;
use kira_core::engine::{Hooks, HOOKS};
use kira_core::ru::cut;
use kira_core::safety::{outbound, terminal, Context};
use kira_core::screen::*;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSArray, NSData, NSPoint, NSString};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BROWSERS: [&str; 13] = ["safari", "google chrome", "firefox", "microsoft edge", "brave browser", "opera", "vivaldi", "arc", "yandex", "chromium", "orion", "dia", "safari technology preview"];

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGEventSourceCounterForEventType(state: i32, kind: u32) -> u32;
}

pub fn prepare() {
    let _ = HOOKS.set(Hooks { tie, vram_used: sensors::vram_used, prepare: |_| {}, listening: |_| None });
}
pub fn message(t: &str) {
    let _ = Command::new("/usr/bin/osascript").args(["-e", "on run a", "-e", "display alert \"Кира\" message (item 1 of a)", "-e", "end run", t]).status();
}

/// Модель закрывается вместе с программой, даже после сбоя: за этим следит маленький сторож.
fn tie(c: &Child) -> Result<(), String> {
    let script = "while kill -0 \"$1\" 2>/dev/null && kill -0 \"$2\" 2>/dev/null; do sleep 1; done; kill \"$2\" 2>/dev/null";
    Command::new("/bin/sh").args(["-c", script, "kira-watch", &std::process::id().to_string(), &c.id().to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop).map_err(|e| format!("Не получилось привязать модель к программе: {e}"))
}

// -- окна ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Win {
    pub id: u32,
    pub pid: i32,
    layer: i64,
    /// слева, сверху, ширина, высота
    frame: [f64; 4],
}

/// Все видимые окна сверху вниз.
fn all_windows() -> Vec<Win> {
    let Some(list) = copy_window_info(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID) else { return vec![] };
    list.iter().filter_map(|p| {
        let d: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_get_rule(*p as _) };
        let get = |k: &str| d.find(CFString::new(k)).map(|v| v.clone());
        let num = |k: &str| get(k).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64());
        let b = get("kCGWindowBounds").map(|v| unsafe { CFDictionary::<CFString, CFType>::wrap_under_get_rule(v.as_CFTypeRef() as _) })?;
        let side = |k: &str| b.find(CFString::new(k)).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64()).unwrap_or(0.0);
        Some(Win { id: num("kCGWindowNumber")? as u32, pid: num("kCGWindowOwnerPID")? as i32, layer: num("kCGWindowLayer").unwrap_or(0.0) as i64, frame: [side("X"), side("Y"), side("Width"), side("Height")] })
    }).collect()
}
/// Обычные окна других программ сверху вниз.
pub fn windows() -> Vec<Win> {
    let me = std::process::id() as i32;
    all_windows().into_iter().filter(|w| w.layer == 0 && w.pid != me && w.frame[2] > 60.0 && w.frame[3] > 40.0).collect()
}

fn running_app(pid: i32) -> Option<Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
}
pub fn bundle(pid: i32) -> String {
    running_app(pid).and_then(|a| a.bundleURL()).and_then(|u| u.path()).map(|p| p.to_string()).unwrap_or_default()
}
/// Имя программы, как у её файла: от языка системы оно не зависит.
fn exe(pid: i32) -> String {
    running_app(pid).and_then(|a| a.executableURL()).and_then(|u| u.lastPathComponent()).map(|p| p.to_string().to_lowercase()).unwrap_or_default()
}

/// Программа, с которой человек работает прямо сейчас. NSWorkspace узнаёт об этом с опозданием, а без цикла событий — никогда,
/// поэтому сначала спрашиваем Универсальный доступ.
fn top_pid() -> i32 {
    match Ax::system().child("AXFocusedApplication").map(|a| a.pid()).filter(|p| *p > 0) {
        Some(p) => p,
        None => objc2::rc::autoreleasepool(|_| NSWorkspace::sharedWorkspace().frontmostApplication().map_or(0, |a| a.processIdentifier())),
    }
}

/// Окно человека: своё окно Киры пропускаем.
fn front() -> Option<Win> {
    let all = windows();
    let top = top_pid();
    all.iter().find(|w| w.pid == top).or(all.first()).cloned()
}
fn by_id(id: isize) -> Option<Win> {
    all_windows().into_iter().find(|w| w.id as isize == id)
}

/// Окно в Универсальном доступе. Программам на Electron и Chromium сначала говорим, что их читают: иначе дерево пустое.
fn ax_of(w: &Win) -> Option<Ax> {
    static TOLD: Mutex<Vec<i32>> = Mutex::new(vec![]);
    let app = Ax::app(w.pid);
    {
        let mut told = TOLD.lock().unwrap();
        if !told.contains(&w.pid) {
            told.push(w.pid);
            let a = app.set_flag("AXManualAccessibility", true);
            let b = BROWSERS.contains(&exe(w.pid).as_str()) && app.set_flag("AXEnhancedUserInterface", true);
            if a || b {
                std::thread::sleep(Duration::from_millis(350));
            }
        }
    }
    let all = app.windows();
    all.iter().find(|x| x.window_id() == w.id).cloned().or_else(|| app.child("AXFocusedWindow")).or_else(|| all.into_iter().next())
}

const NO_ACCESS: &str = "Mac не даёт мне читать окна и нажимать кнопки. Разрешите Кире «Универсальный доступ»: Системные настройки, Конфиденциальность и безопасность.";

fn allowed() -> Res<()> {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if ax::trusted(false) {
        return Ok(());
    }
    ax::trusted(!ASKED.swap(true, Ordering::SeqCst)); // системное окно с просьбой — один раз за запуск
    Err(NO_ACCESS.into())
}

fn focus(w: &Win) -> Res<()> {
    allowed()?;
    let top = || top_pid() == w.pid;
    let app = Ax::app(w.pid);
    if let Some(x) = ax_of(w) {
        if x.flag("AXMinimized") == Some(true) {
            x.set_flag("AXMinimized", false);
        }
        if top() && windows().first().is_some_and(|f| f.id == w.id) {
            return Ok(());
        }
        x.act("AXRaise");
    }
    app.set_flag("AXFrontmost", true);
    for _ in 0..25 {
        if top() {
            std::thread::sleep(Duration::from_millis(40));
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err("Mac не дал переключиться на это окно. Щёлкните по нему и повторите.".into())
}

// -- мышь и клавиатура ----------------------------------------------------------------------------------

fn source() -> Res<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::CombinedSessionState).map_err(|_| "Mac не принял ввод.".into())
}
pub fn cursor() -> (i32, i32) {
    source().ok().and_then(|s| CGEvent::new(s).ok()).map(|e| e.location()).map_or((0, 0), |p| (p.x as i32, p.y as i32))
}

fn code(k: &str) -> Option<u16> {
    Some(match k {
        "a" => 0, "s" => 1, "d" => 2, "f" => 3, "h" => 4, "g" => 5, "z" => 6, "x" => 7, "c" => 8, "v" => 9, "b" => 11, "q" => 12, "w" => 13, "e" => 14, "r" => 15, "y" => 16, "t" => 17, "1" => 18, "2" => 19, "3" => 20, "4" => 21,
        "6" => 22, "5" => 23, "plus" | "=" => 24, "9" => 25, "7" => 26, "minus" | "-" => 27, "8" => 28, "0" => 29, "]" => 30, "o" => 31, "u" => 32, "[" => 33, "i" => 34, "p" => 35, "enter" => 36, "l" => 37, "j" => 38, "k" => 40, "n" => 45, "m" => 46,
        "tab" => 48, "space" => 49, "backspace" => 51, "esc" => 53, "f5" => 96, "f6" => 97, "f7" => 98, "f3" => 99, "f8" => 100, "f9" => 101, "f11" => 103, "f10" => 109, "f12" => 111, "home" => 115, "pageup" => 116, "delete" => 117, "f4" => 118, "end" => 119,
        "f2" => 120, "pagedown" => 121, "f1" => 122, "left" => 123, "right" => 124, "down" => 125, "up" => 126,
        _ => return None,
    })
}

/// Сочетание Windows -> сочетание Mac.
pub fn translate(keys: &str, app: &str) -> String {
    match keys {
        "ctrl+tab" | "ctrl+shift+tab" => return keys.into(),
        "alt+tab" => return "cmd+tab".into(),
        "alt+left" => return "cmd+[".into(),
        "alt+right" => return "cmd+]".into(),
        "alt+f4" => return "cmd+w".into(),
        "f5" => return "cmd+r".into(),
        "ctrl+y" => return "cmd+shift+z".into(),
        "win" | "win+s" | "win+q" | "ctrl+esc" => return "cmd+space".into(),
        "ctrl+backspace" => return "alt+backspace".into(),
        "delete" if app == "finder" => return "cmd+backspace".into(),
        _ => {}
    }
    // Home и End на Mac листают страницу, а начало строки — это Command со стрелкой.
    let mut out: Vec<String> = vec![];
    let whole = keys.contains("ctrl");
    for k in keys.split('+') {
        match k {
            "ctrl" | "win" => out.push("cmd".into()),
            "home" => out.extend(["cmd".into(), if whole { "up".into() } else { "left".into() }]),
            "end" => out.extend(["cmd".into(), if whole { "down".into() } else { "right".into() }]),
            k => out.push(k.into()),
        }
    }
    let mut seen = vec![];
    out.retain(|k| !seen.contains(k) && { seen.push(k.clone()); true });
    out.join("+")
}

fn chord(keys: &str) -> Res<()> {
    let (mut flags, mut main) = (CGEventFlags::CGEventFlagNull, None);
    for k in keys.split('+') {
        match k {
            "cmd" => flags |= CGEventFlags::CGEventFlagCommand,
            "shift" => flags |= CGEventFlags::CGEventFlagShift,
            "alt" => flags |= CGEventFlags::CGEventFlagAlternate,
            "ctrl" => flags |= CGEventFlags::CGEventFlagControl,
            k => main = Some(code(k).ok_or_else(|| format!("Не знаю клавишу «{k}»."))?),
        }
    }
    let main = main.ok_or("Нет самой клавиши.")?;
    // Стрелки и клавиши F приходят с настоящей клавиатуры с этой пометкой, и некоторые программы её ждут.
    if matches!(main, 96..=126) {
        flags |= CGEventFlags::CGEventFlagSecondaryFn;
    }
    for down in [true, false] {
        let e = CGEvent::new_keyboard_event(source()?, main, down).map_err(|_| "Mac не принял ввод.")?;
        e.set_flags(flags);
        e.post(CGEventTapLocation::HID);
        std::thread::sleep(Duration::from_millis(12));
    }
    Ok(())
}

fn mouse(kind: CGEventType, at: CGPoint, b: CGMouseButton, clicks: i64) -> Res<()> {
    let e = CGEvent::new_mouse_event(source()?, kind, at, b).map_err(|_| "Mac не принял ввод.")?;
    if clicks > 0 {
        e.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, clicks);
    }
    e.post(CGEventTapLocation::HID);
    Ok(())
}

/// Клавиши музыки: 16 — пауза, 17 — следующая, 18 — предыдущая.
fn media_key(key: isize) -> Res<()> {
    for state in [0xA, 0xB] {
        let e = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(NSEventType::SystemDefined, NSPoint::new(0.0, 0.0), NSEventModifierFlags(state << 8), 0.0, 0, None, 8, (key << 16) | ((state as isize) << 8), -1).ok_or("Mac не принял ввод.")?;
        let e = e.CGEvent().ok_or("Mac не принял ввод.")?;
        objc2_core_graphics::CGEvent::post(objc2_core_graphics::CGEventTapLocation::HIDEventTap, Some(&e));
    }
    Ok(())
}

// -- буфер обмена -----------------------------------------------------------------------------------------

type Saved = Vec<Vec<(Retained<NSString>, Retained<NSData>)>>;
fn board() -> Retained<NSPasteboard> {
    NSPasteboard::generalPasteboard()
}
fn save() -> Saved {
    let mut left = 64usize << 20; // огромные снимки не держим
    board().pasteboardItems().map(|all| all.iter().map(|i| i.types().iter().filter_map(|t| {
        let d = i.dataForType(&t)?;
        left = left.checked_sub(d.length())?;
        Some((t, d))
    }).collect()).collect()).unwrap_or_default()
}
fn restore(all: Saved) {
    let b = board();
    b.clearContents();
    let items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = all.into_iter().filter(|i| !i.is_empty()).map(|i| {
        let item = NSPasteboardItem::new();
        for (t, d) in i {
            item.setData_forType(&d, &t);
        }
        ProtocolObject::from_retained(item)
    }).collect();
    if !items.is_empty() {
        b.writeObjects(&NSArray::from_retained_slice(&items));
    }
}
fn copy(t: &str) -> Res<()> {
    let b = board();
    b.clearContents();
    if b.setString_forType(&NSString::from_str(t), unsafe { NSPasteboardTypeString }) { Ok(()) } else { Err("Буфер обмена не принял текст.".into()) }
}
pub fn clipboard() -> String {
    board().stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string()).unwrap_or_default()
}

fn copied() -> Res<String> {
    let (was, before) = (save(), board().changeCount());
    chord("cmd+c")?;
    let end = Instant::now() + Duration::from_millis(900);
    while Instant::now() < end && board().changeCount() == before {
        std::thread::sleep(Duration::from_millis(15));
    }
    if board().changeCount() == before {
        return Ok(String::new()); // ничего не выделено
    }
    std::thread::sleep(Duration::from_millis(40));
    let t = clipboard();
    restore(was);
    Ok(t)
}

// -- команды системы ----------------------------------------------------------------------------------------

fn script(lines: &[&str]) -> Res<String> {
    let o = Command::new("/usr/bin/osascript").args(lines.iter().flat_map(|l| ["-e", l])).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().into()) } else { Err("Mac отказался это сделать.".into()) }
}
pub fn open(target: &str) -> Res<()> {
    match Command::new("/usr/bin/open").arg(target).stderr(Stdio::null()).status() {
        Ok(s) if s.success() => Ok(()),
        _ => Err("Mac не смог это открыть.".into()),
    }
}

pub struct Desk {
    apps: apps::Apps,
    watch: Mutex<Option<Arc<Watch>>>,
    mouse: AtomicBool,
    /// номер отложенного выключения, 0 — его нет
    power: Arc<AtomicU64>,
}

impl Desk {
    pub fn new() -> Arc<Self> {
        ax::Ax::system(); // общий предел ожидания: зависшая программа не держит чтение окна
        Arc::new(Desk { apps: apps::Apps::load(), watch: Mutex::new(None), mouse: AtomicBool::new(true), power: Default::default() })
    }
    fn guard_now(&self) -> Option<Arc<Watch>> {
        self.watch.lock().unwrap().clone()
    }
    fn halted(&self) -> bool {
        self.guard_now().is_some_and(|g| g.tripped().is_some())
    }
    fn press_mouse(&self, x: i32, y: i32, double: bool, right: bool) -> Res<()> {
        let g = self.guard_now();
        if let Some(g) = &g {
            g.moving(true);
        }
        let (x0, y0) = cursor();
        let at = CGPoint::new(x as f64, y as f64);
        let (b, down, up) = if right { (CGMouseButton::Right, CGEventType::RightMouseDown, CGEventType::RightMouseUp) } else { (CGMouseButton::Left, CGEventType::LeftMouseDown, CGEventType::LeftMouseUp) };
        let go = || -> Res<()> {
            for i in 1..13 {
                // видно, куда идёт курсор
                let k = i as f64 / 12.0;
                let k = k * k * (3.0 - 2.0 * k);
                mouse(CGEventType::MouseMoved, CGPoint::new(x0 as f64 + (x - x0) as f64 * k, y0 as f64 + (y - y0) as f64 * k), CGMouseButton::Left, 0)?;
                std::thread::sleep(Duration::from_millis(12));
            }
            for n in 1..=if double { 2 } else { 1 } {
                mouse(down, at, b, n)?;
                std::thread::sleep(Duration::from_millis(25));
                mouse(up, at, b, n)?;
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
        let Some(w) = front() else { return Screen::default() };
        let app = exe(w.pid);
        let browser = BROWSERS.contains(&app.as_str());
        if let Err(e) = allowed() {
            log::warn!("{e}");
            return Screen { window: w.id as isize, app, browser, ..Default::default() };
        }
        let Some(x) = ax_of(&w) else { return Screen { window: w.id as isize, app, browser, ..Default::default() } };
        let (items, texts) = ax::read(&x, browser);
        let title = Some(x.text("AXTitle")).filter(|t| !t.is_empty()).unwrap_or_else(|| running_app(w.pid).and_then(|a| a.localizedName()).map(|n| n.to_string()).unwrap_or_default());
        Screen { window: w.id as isize, title, app, browser, items, texts, ..Default::default() }
    }

    fn context(&self, screen: Option<&Screen>) -> Res<Context> {
        allowed()?;
        let given = screen.filter(|s| s.window != 0).and_then(|s| by_id(s.window));
        let Some(w) = given.or_else(front) else { return Ok(Context::default()) };
        if screen.is_none() {
            focus(&w)?; // ввод пойдёт сюда, а не в строку помощника
        }
        let app = exe(w.pid);
        let browser = BROWSERS.contains(&app.as_str());
        let x = ax_of(&w);
        // Не знаем, что в фокусе: Enter и печать по решению модели спросят разрешения.
        let f = Ax::system().child("AXFocusedUIElement").or_else(|| Ax::app(w.pid).child("AXFocusedUIElement"));
        let (focus_name, focus_kind, password) = f.map_or((String::new(), "Unknown".to_string(), false), |f| (f.name(), f.kind().to_string(), f.secret()));
        let mut has_send = false;
        if !browser && ["Edit", "Document"].contains(&focus_kind.as_str()) {
            let own;
            let items = match screen {
                Some(s) => &s.items,
                None => {
                    own = x.as_ref().map(|x| ax::read(x, false).0).unwrap_or_default();
                    &own
                }
            };
            // Ничего не прочитали — считаем, что отправка возможна.
            has_send = items.is_empty() || items.iter().any(|e| !["Edit", "Document"].contains(&e.kind.as_str()) && outbound(&e.name));
        }
        let (title, sub) = x.map_or(Default::default(), |x| (x.text("AXTitle"), x.text("AXSubrole")));
        Ok(Context { title: if title.is_empty() { app.clone() } else { title }, app, password, focus_name, focus_kind, browser, has_send, dialog: ["AXDialog", "AXSystemDialog"].contains(&sub.as_str()), ..Default::default() })
    }

    fn find_app(&self, name: &str) -> Option<App> {
        self.apps.find(name)
    }
    fn app_count(&self) -> usize {
        self.apps.count()
    }
    fn launch(&self, a: &App) -> Res<()> {
        open(&a.launch).map_err(|_| format!("Не удалось запустить {}.", a.name))
    }

    fn click(&self, s: &Screen, e: &Element, double: bool, right: bool) -> Res<()> {
        let w = by_id(s.window).ok_or("Окно уже закрыто.")?;
        focus(&w)?;
        if self.halted() {
            return Ok(());
        }
        // Кружок Киры прозрачен для щелчков по краям, но середина может закрыть кнопку: проверяем, кто сверху.
        let me = std::process::id() as i32;
        let hit = |w: &&Win| (e.x as f64) >= w.frame[0] && (e.y as f64) >= w.frame[1] && (e.x as f64) < w.frame[0] + w.frame[2] && (e.y as f64) < w.frame[1] + w.frame[3];
        if let Some(top) = all_windows().iter().find(hit) {
            if top.pid == me {
                THROUGH.store(true, Ordering::SeqCst); // окна Киры на миг пропускают мышь сквозь себя
                std::thread::sleep(Duration::from_millis(150));
            } else if top.pid != w.pid && top.layer < 20 {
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
        allowed()?;
        let w = front();
        let side = |f: fn([i32; 4]) -> [i32; 4]| -> Res<()> {
            let w = w.as_ref().ok_or("Нет открытого окна.")?;
            let x = ax_of(w).ok_or("Это окно не двигается.")?;
            if x.set_frame(f(area(w))) { Ok(()) } else { Err("Это окно не двигается.".into()) }
        };
        match keys {
            "win+left" => return side(|a| [a[0], a[1], a[2] / 2, a[3]]),
            "win+right" => return side(|a| [a[0] + a[2] / 2, a[1], a[2] / 2, a[3]]),
            "win+up" => return self.window("maximize"),
            "win+down" => return self.window("minimize"),
            "win+d" => return desktop(),
            "win+printscreen" => {
                let to = apps::home(&format!("~/Desktop/Снимок экрана {}.png", kira_core::app::stamp().replace(':', "-")));
                can_see()?;
                return match Command::new("/usr/sbin/screencapture").args(["-x", &to]).status() {
                    Ok(s) if s.success() => Ok(()),
                    _ => Err("Снимок экрана не получился.".into()),
                };
            }
            "esc" => {
                if let Some(g) = self.guard_now() {
                    g.own_escape();
                }
            }
            _ => {}
        }
        chord(&translate(keys, &w.map(|w| exe(w.pid)).unwrap_or_default()))
    }

    fn type_text(&self, t: &str) -> Res<()> {
        let target = front().ok_or("Не вижу окна, куда печатать.")?;
        focus(&target)?;
        for ch in t.chars() {
            if self.halted() {
                return Err("Остановился.".into());
            }
            if top_pid() != target.pid {
                return Err("Окно сменилось, поэтому я перестал печатать.".into());
            }
            if ch == '\n' {
                chord("enter")?;
                continue;
            }
            let s = ch.to_string();
            for down in [true, false] {
                let e = CGEvent::new_keyboard_event(source()?, 0, down).map_err(|_| "Mac не принял ввод.")?;
                e.set_flags(CGEventFlags::CGEventFlagNull); // зажатый человеком Command не должен превратить буквы в команды
                e.set_string(&s);
                e.post(CGEventTapLocation::HID);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    fn scroll(&self, up: bool, pages: f64) -> Res<()> {
        if let Some(w) = front() {
            focus(&w)?;
            let (x, y) = cursor();
            let inside = (x as f64) >= w.frame[0] && (y as f64) >= w.frame[1] && (x as f64) < w.frame[0] + w.frame[2] && (y as f64) < w.frame[1] + w.frame[3];
            if !inside {
                // Колесо крутит то, что под курсором: ставим его в середину окна.
                mouse(CGEventType::MouseMoved, CGPoint::new(w.frame[0] + w.frame[2] / 2.0, w.frame[1] + w.frame[3] / 2.0), CGMouseButton::Left, 0)?;
                if let Some(g) = self.guard_now() {
                    g.expect();
                }
            }
        }
        for _ in 0..(pages * 12.0).round().max(1.0) as u32 {
            if self.halted() {
                break;
            }
            CGEvent::new_scroll_event(source()?, ScrollEventUnit::LINE, 1, if up { 3 } else { -3 }, 0, 0).map_err(|_| "Mac не принял ввод.")?.post(CGEventTapLocation::HID);
            std::thread::sleep(Duration::from_millis(14));
        }
        Ok(())
    }

    fn volume(&self, op: &str, value: u32) -> Res<()> {
        // Не знаем, сколько сейчас, — не угадываем: было 90, стало бы 40.
        let now = || self.level().map(|l| l.0).ok_or("Не получилось узнать, какая сейчас громкость. Возможно, она меняется на самом устройстве.");
        let step = if value == 0 { 10 } else { value };
        match op {
            "set" => script(&[&format!("set volume output volume {value}"), "set volume output muted false"]),
            "mute" => script(&["set volume output muted (not (output muted of (get volume settings)))"]),
            "up" => script(&[&format!("set volume output volume {}", (now()? + step).min(100)), "set volume output muted false"]),
            _ => script(&[&format!("set volume output volume {}", now()?.saturating_sub(step))]),
        }.map(drop)
    }
    fn media(&self, op: &str) -> Res<()> {
        allowed()?;
        media_key(match op {
            "next" => 17,
            "prev" => 18,
            _ => 16,
        })
    }
    fn players(&self) -> Option<Vec<Player>> {
        pc::players()
    }
    fn heard(&self) -> Option<Vec<Player>> {
        pc::heard()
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
        allowed()?;
        let w = front().ok_or("Нет открытого окна.")?;
        let x = ax_of(&w).ok_or("Это окно не слушается.")?;
        let ok = match op {
            "close" => x.child("AXCloseButton").is_some_and(|b| b.act("AXPress")) || chord("cmd+w").is_ok(), // программа сама спросит о сохранении
            "minimize" => x.set_flag("AXMinimized", true),
            "maximize" => x.set_frame(area(&w)),
            _ => x.set_flag("AXMinimized", false),
        };
        if ok { Ok(()) } else { Err("Это окно не слушается.".into()) }
    }
    fn power(&self, op: &str) -> Res<()> {
        // 0 — ничего не ждёт; иначе номер ожидающего выключения.
        let later = |what: &'static str| {
            static N: AtomicU64 = AtomicU64::new(0);
            let (p, mine) = (self.power.clone(), N.fetch_add(1, Ordering::SeqCst) + 1);
            p.store(mine, Ordering::SeqCst);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(30));
                if p.compare_exchange(mine, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    if let Err(e) = script(&[&format!("tell application \"System Events\" to {what}")]) {
                        log::warn!("питание: {e}");
                    }
                }
            });
            Ok(())
        };
        match op {
            "lock" => chord("ctrl+cmd+q"),
            "sleep" => Command::new("/usr/bin/pmset").arg("sleepnow").status().map(drop).map_err(|_| "Mac отказался это сделать.".into()),
            "shutdown" => later("shut down"),
            "restart" => later("restart"),
            _ => {
                if self.power.swap(0, Ordering::SeqCst) == 0 { Err("Нечего отменять.".into()) } else { Ok(()) }
            }
        }
    }

    fn open_url(&self, url: &str) -> Res<()> {
        open(url)
    }
    fn open_file(&self, path: &str) -> Res<()> {
        open(path).map_err(|_| "Mac не смог открыть этот файл.".into())
    }
    fn reveal(&self, path: &str) -> Res<()> {
        Command::new("/usr/bin/open").args(["-R", path]).status().map(drop).map_err(|_| "Finder не открылся.".into())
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
        front().map_or(0, |w| w.id as isize)
    }
    fn focus(&self, w: isize) -> Res<()> {
        focus(&by_id(w).ok_or("Этого окна уже нет.")?)
    }
    fn close(&self, w: isize) -> Res<()> {
        let w = by_id(w).ok_or("Этого окна уже нет.")?;
        // Одно окно — закрываем программу: на Mac без окон она осталась бы работать.
        if windows().iter().filter(|x| x.pid == w.pid).count() <= 1 && exe(w.pid) != "finder" {
            return if running_app(w.pid).is_some_and(|a| a.terminate()) { Ok(()) } else { Err("Программа не закрылась.".into()) };
        }
        if ax_of(&w).and_then(|x| x.child("AXCloseButton")).is_some_and(|b| b.act("AXPress")) { Ok(()) } else { Err("Окно не закрылось.".into()) }
    }
    fn selection(&self) -> Res<Picked> {
        let w = front().ok_or("Нет открытого окна.")?;
        let c = self.context(None)?;
        if c.password {
            return Err("Это поле для пароля.".into());
        }
        let f = Ax::app(w.pid).child("AXFocusedUIElement");
        let editable = f.as_ref().is_some_and(|f| f.can_set("AXSelectedText") || (f.kind() == "Edit" && f.can_set("AXValue")));
        let mut text = f.map(|f| f.text("AXSelectedText")).unwrap_or_default();
        if text.trim().is_empty() {
            if terminal(&c) {
                return Err("Из терминала выделенное не беру.".into());
            }
            text = copied()?;
        }
        Ok(Picked { text: text.replace("\r\n", "\n").replace('\r', "\n"), editable, window: w.id as isize })
    }
    fn paste(&self, t: &str) -> Res<()> {
        focus(&front().ok_or("Нет открытого окна.")?)?;
        let was = save();
        copy(t)?;
        let r = chord("cmd+v");
        // Программа читает буфер не сразу: раньше времени вернули бы ей прежнее содержимое.
        std::thread::sleep(Duration::from_millis(600));
        restore(was);
        r
    }
    fn copy(&self, t: &str) -> Res<()> {
        copy(t)
    }
    fn picture(&self) -> Res<Shot> {
        can_see()?;
        let w = front().ok_or("Нет открытого окна.")?;
        let file = std::env::temp_dir().join(format!("kira-{}.jpg", std::process::id()));
        // Снимок снимает сама система; права на это — у Киры.
        let ok = Command::new("/usr/sbin/screencapture").args(["-x", "-o", "-t", "jpg", &format!("-l{}", w.id)]).arg(&file).status().is_ok_and(|s| s.success());
        let b = std::fs::read(&file);
        let _ = std::fs::remove_file(&file);
        let b = b.ok().filter(|_| ok).ok_or("Снимок окна не получился.")?;
        kira_core::extras::sight::open(&b)
    }
    fn level(&self) -> Option<(u32, bool)> {
        let s = script(&["set v to get volume settings", "(output volume of v as text) & \" \" & (output muted of v as text)"]).ok()?;
        let (v, m) = s.split_once(' ')?;
        Some((v.parse().ok()?, m == "true"))
    }
    fn place(&self) -> Option<Place> {
        let w = front()?;
        let x = ax_of(&w)?;
        Some(Place { window: w.id as isize, title: x.text("AXTitle"), exe: bundle(w.pid), raw: x.frame()?.to_vec() })
    }
    fn put_back(&self, p: &Place) -> Res<()> {
        let f: [i32; 4] = p.raw.clone().try_into().map_err(|_| "Не помню, где стояло окно.")?;
        // Свёрнутого окна нет среди видимых: ищем его в самой программе.
        let pid = NSWorkspace::sharedWorkspace().runningApplications().iter().find(|a| a.bundleURL().and_then(|u| u.path()).is_some_and(|x| x.to_string() == p.exe)).map(|a| a.processIdentifier()).ok_or("Этой программы уже нет.")?;
        let x = Ax::app(pid).windows().into_iter().find(|x| x.window_id() as isize == p.window).ok_or("Этого окна уже нет.")?;
        if x.flag("AXMinimized") == Some(true) {
            x.set_flag("AXMinimized", false);
            std::thread::sleep(Duration::from_millis(500));
        }
        let ok = x.set_frame(f);
        x.act("AXRaise");
        Ax::app(pid).set_flag("AXFrontmost", true);
        if ok { Ok(()) } else { Err("Это окно не двигается.".into()) }
    }
    fn game(&self) -> Option<Game> {
        // Вызывается каждые две секунды из долгого потока: без своей корзины объекты Mac копились бы в памяти.
        objc2::rc::autoreleasepool(|_| {
            let pid = top_pid();
            if pid == 0 || pid == std::process::id() as i32 {
                return None;
            }
            // На Mac во весь экран открывают что угодно, поэтому верим тому, чем программа себя назвала.
            let path = bundle(pid);
            let plist = std::fs::read(format!("{path}/Contents/Info.plist")).unwrap_or_default();
            let kind = b"public.app-category.";
            let said = plist.windows(kind.len()).position(|w| w == kind).is_some_and(|i| plist[i..(i + 50).min(plist.len())].split(|b| !(b.is_ascii_lowercase() || b"-.".contains(b))).next().is_some_and(|c| c.ends_with(b"games")));
            (path.contains("/steamapps/common/") || said).then(|| Game { pid: pid as u32, name: exe(pid) })
        })
    }
    fn running(&self, p: u32) -> bool {
        objc2::rc::autoreleasepool(|_| running_app(p as i32).is_some_and(|a| !a.isTerminated()))
    }
}

/// Доступная часть экрана: без строки меню и Dock.
fn area(w: &Win) -> [i32; 4] {
    let mid = CGPoint::new(w.frame[0] + w.frame[2] / 2.0, w.frame[1] + w.frame[3] / 2.0);
    let d = CGDisplay::displays_with_point(mid, 1).ok().and_then(|d| d.0.first().copied()).map(CGDisplay::new).unwrap_or(CGDisplay::main());
    let b = d.bounds();
    let mut a = [b.origin.x as i32, b.origin.y as i32, b.size.width as i32, b.size.height as i32];
    // Строка меню и Dock — тоже окна, на своих слоях: вычитаем их.
    for x in all_windows() {
        let f = x.frame.map(|v| v as i32);
        let on = f[0] >= a[0] && f[0] < b.origin.x as i32 + b.size.width as i32;
        if on && x.layer == 24 && f[1] <= b.origin.y as i32 && f[3] < 80 {
            let h = f[1] + f[3] - a[1];
            a = [a[0], a[1] + h, a[2], a[3] - h];
        }
    }
    a
}

fn can_see() -> Res<()> {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if unsafe { CGPreflightScreenCaptureAccess() } {
        return Ok(());
    }
    if !ASKED.swap(true, Ordering::SeqCst) {
        unsafe { CGRequestScreenCaptureAccess() };
    }
    Err("Mac не даёт мне снимать экран. Разрешите Кире «Запись экрана»: Системные настройки, Конфиденциальность и безопасность. Потом откройте Киру заново.".into())
}

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}

/// Что человек ответил о микрофоне: 0 — неизвестно, 2 — нет, 3 — да. Свой счёт нужен потому, что authorizationStatus внутри
/// работающей программы отвечает по-старому («не спрашивали»), хотя звук уже идёт: проверено на macOS 15 в сборке 52013693034.
static MIC_SAID: AtomicU32 = AtomicU32::new(0);
/// Разрешён ли микрофон: 3 — да, 0 — ещё не спрашивали, остальное — нет.
fn microphone() -> isize {
    // «soun» — код звука в AVFoundation
    let kind = NSString::from_str("soun");
    unsafe { objc2::msg_send![objc2::class!(AVCaptureDevice), authorizationStatusForMediaType: &*kind] }
}

/// Спросить о микрофоне. Уже разрешён — система ответит сама, без окна.
fn ask_microphone() {
    let kind = NSString::from_str("soun");
    let told = block2::RcBlock::new(|yes: objc2::runtime::Bool| {
        log::info!("микрофон: человек ответил {}", if yes.as_bool() { "«Разрешить»" } else { "«Не разрешать»" });
        MIC_SAID.store(if yes.as_bool() { 3 } else { 2 }, Ordering::SeqCst);
    });
    unsafe { objc2::msg_send![objc2::class!(AVCaptureDevice), requestAccessForMediaType: &*kind, completionHandler: &*told] }
}

/// Что Mac уже разрешил Кире. Без первых двух она не читает окна и не видит экран.
pub fn access() -> serde_json::Value {
    static WAS: AtomicU32 = AtomicU32::new(u32::MAX);
    let mic = microphone();
    if WAS.swap(mic as u32, Ordering::SeqCst) != mic as u32 {
        log::info!("микрофон: ответ системы {mic} (3 — разрешён)");
    }
    // О микрофоне система спрашивает сама, когда он открывается. Открылся — ответ уже есть, и второго окна не будет.
    static ASKED: AtomicU32 = AtomicU32::new(0);
    let opened = kira_core::speech::OPENED.load(Ordering::SeqCst) as u32;
    if mic == 0 && MIC_SAID.load(Ordering::SeqCst) != 3 && ASKED.swap(opened, Ordering::SeqCst) != opened {
        ask_microphone();
    }
    // refused — прежний ответ «нет» или запись от другой сборки: в настройках она выглядит включённой, а нам не годится.
    let said = MIC_SAID.load(Ordering::SeqCst);
    let (yes, no) = (mic == 3 || said == 3, mic == 2 || (mic == 0 && said == 2));
    serde_json::json!({"windows": ax::trusted(false), "screen": unsafe { CGPreflightScreenCaptureAccess() }, "microphone": yes, "refused": no})
}
/// Показать системную просьбу и нужный раздел настроек.
pub fn ask_access(what: &str) {
    let page = match what {
        "windows" => {
            ax::trusted(true);
            "Privacy_Accessibility"
        }
        "screen" => {
            unsafe { CGRequestScreenCaptureAccess() };
            "Privacy_ScreenCapture"
        }
        // Прежний ответ стираем. Спросит о микрофоне уже новый запуск.
        "again" => {
            let _ = Command::new("/usr/bin/tccutil").args(["reset", "Microphone", SERVICE]).status();
            return;
        }
        _ => {
            if microphone() != 2 && MIC_SAID.load(Ordering::SeqCst) != 2 {
                return ask_microphone();
            }
            "Privacy_Microphone"
        }
    };
    let _ = open(&format!("x-apple.systempreferences:com.apple.preference.security?{page}"));
}

/// Рабочий стол: прячем все программы.
fn desktop() -> Res<()> {
    for a in NSWorkspace::sharedWorkspace().runningApplications().iter() {
        if a.processIdentifier() != std::process::id() as i32 && windows().iter().any(|w| w.pid == a.processIdentifier()) {
            a.hide();
        }
    }
    Ok(())
}

// -- окна самой Киры -------------------------------------------------------------------------------------------

/// Кружок пропускает мышь сквозь себя: Кира щёлкает по кнопке под ним.
pub static THROUGH: AtomicBool = AtomicBool::new(false);

/// С прошлого вызова щёлкнули мимо окон Киры.
pub fn clicked_away() -> bool {
    static WAS: AtomicU32 = AtomicU32::new(u32::MAX);
    let now = unsafe { CGEventSourceCounterForEventType(1, 1).wrapping_add(CGEventSourceCounterForEventType(1, 3)) };
    let was = WAS.swap(now, Ordering::SeqCst);
    if was == u32::MAX || was == now {
        return false;
    }
    let (x, y) = cursor();
    let me = std::process::id() as i32;
    all_windows().iter().find(|w| (x as f64) >= w.frame[0] && (y as f64) >= w.frame[1] && (x as f64) < w.frame[0] + w.frame[2] && (y as f64) < w.frame[1] + w.frame[3]).is_none_or(|w| w.pid != me)
}

// -- ключи и входы: связка ключей Mac ----------------------------------------------------------------------------

const SERVICE: &str = "local.kira.assistant";
/// Метка в файле вместо ключа. До версии 1.5.0 она была другой, и все ключи лежали в одной записи «claude».
const KEPT: &[u8] = b"keychain, own";
pub fn seal(who: &str, b: &[u8]) -> Result<Vec<u8>, String> {
    // Пустое — стереть. Записи может уже и не быть: это не ошибка.
    if b.is_empty() {
        return match security_framework::passwords::delete_generic_password(SERVICE, who) {
            Err(e) if e.code() != -25300 => Err(format!("Связка ключей не стёрла запись: {e}")),
            _ => Ok(KEPT.to_vec()),
        };
    }
    security_framework::passwords::set_generic_password(SERVICE, who, b).map_err(|e| format!("Связка ключей не приняла ключ: {e}"))?;
    Ok(KEPT.to_vec())
}
pub fn unseal(who: &str, mark: &[u8]) -> Result<Vec<u8>, String> {
    security_framework::passwords::get_generic_password(SERVICE, if mark == KEPT { who } else { "claude" }).map_err(|e| format!("Связка ключей не отдала ключ: {e}"))
}

/// Настоящая работа в TextEdit: печать, выделение, вставка, отмена, место окна. Только по прямой просьбе разработчика.
fn try_input(d: &Arc<Desk>) -> Vec<String> {
    let mut out = vec![];
    let nap = |ms| std::thread::sleep(Duration::from_millis(ms));
    let app = d.find_app("текстовый редактор").or_else(|| d.find_app("textedit"));
    out.push(format!("открыть: {:?}", app.as_ref().map(|a| d.launch(a))));
    nap(4000);
    out.push(format!("новый документ: {:?}", d.press("ctrl+n")));
    nap(2000);
    let s = d.screen();
    out.push(format!("окно: «{}» ({}), элементов {}, текстов {}: {:?}", s.title, s.app, s.items.len(), s.texts.len(), s.items.iter().take(12).map(|e| format!("{} {}", e.kind, e.name)).collect::<Vec<_>>()));
    out.push(format!("фокус: {:?}", d.context(None).map(|c| (c.focus_kind, c.focus_name, c.password))));
    out.push(format!("печать: {:?}", d.type_text("Привет, мир! Ёж и 5 яиц.\nВторая строка")));
    nap(500);
    out.push(format!("выделить всё: {:?}, выделено: {:?}", d.press("ctrl+a"), { nap(300); d.selection() }));
    out.push(format!("вставка: {:?}", copy("прежний буфер").and_then(|_| d.paste("Hello, world"))));
    nap(300);
    let after = d.press("ctrl+a").and_then(|_| { nap(300); d.selection() }).map(|p| p.text);
    out.push(format!("теперь: {after:?}, буфер: {:?}", clipboard()));
    let back = d.press("ctrl+z").and_then(|_| { nap(400); d.press("ctrl+a") }).and_then(|_| { nap(300); d.selection() }).map(|p| p.text);
    out.push(format!("после отмены: {back:?}"));
    let place = d.place();
    out.push(format!("место: {:?}; влево: {:?}", place.as_ref().map(|p| p.raw.clone()), d.press("win+left")));
    nap(600);
    out.push(format!("слева: {:?}; развернуть: {:?}", d.place().map(|p| p.raw), d.window("maximize")));
    nap(600);
    out.push(format!("развёрнуто: {:?}; вернуть: {:?}", d.place().map(|p| p.raw), place.as_ref().map(|p| d.put_back(p))));
    nap(800);
    out.push(format!("снова: {:?}", d.place().map(|p| p.raw)));
    out.push(format!("снимок окна: {:?}", d.picture().map(|s| (s.width, s.height))));
    out.push(format!("громкость 30: {:?} -> {:?}", d.volume("set", 30), d.level()));
    out.push(format!("на 10 тише: {:?} -> {:?}", d.volume("down", 10), d.level()));
    let s = d.screen();
    if let Some(e) = s.items.iter().find(|e| e.kind == "Edit") {
        out.push(format!("щелчок по полю: {:?}, курсор: {:?}", d.click(&s, e, false, false), (cursor(), (e.x, e.y))));
    }
    out.push(format!("свернуть: {:?}, вернуть: {:?}", d.window("minimize"), { nap(1500); place.as_ref().map(|p| d.put_back(p)) }));
    nap(1000);
    out.push(format!("окно на месте: {:?}", d.place().map(|p| p.raw)));
    out
}

/// Число сразу после слов what.
fn after(line: &str, what: &str) -> Option<f64> {
    line.split_once(what)?.1.split([' ', ',']).next()?.parse().ok()
}

/// Самая долгая пауза, неизбежная при такой скорости компьютера: последние n фраз журнала готовятся по очереди, без простоев.
fn needed(log: &str, n: usize) -> f64 {
    let all: Vec<(f64, f64)> = log.lines().filter_map(|l| Some((after(l, "готова за ")?, after(l, "звучит ")?))).collect();
    let (mut ready, mut end, mut wait) = (0.0, None, 0f64);
    for (made, long) in &all[all.len().saturating_sub(n)..] {
        ready += made;
        let start = end.map_or(ready, |e: f64| e.max(ready));
        wait = wait.max(end.map_or(0.0, |e| start - e));
        end = Some(start + long);
    }
    wait
}

/// Пройти живое окно Киры, запущенной отдельно, как это сделал бы человек. Снимки — в папку из последнего аргумента.
fn try_ui(d: &Arc<Desk>) -> Vec<String> {
    use kira_core::executor::by_voice;
    let dir = std::env::args().last().unwrap_or_default();
    let nap = |ms| std::thread::sleep(Duration::from_millis(ms));
    let shot = |n: &str| drop(Command::new("/usr/sbin/screencapture").args(["-x", &format!("{dir}/{n}.png")]).status());
    let mut out: Vec<String> = vec![];
    let mut say = |ok: bool, t: String| out.push(format!("{} {t}", if ok { "ДА " } else { "НЕТ" }));
    let kira = || windows().into_iter().find(|w| exe(w.pid) == "kira" && w.frame[2] > 600.0);
    let show = || kira().is_some_and(|w| focus(&w).is_ok());
    let click = |name: &str| -> bool {
        let s = d.screen();
        by_voice(&s.items, name).cloned().is_some_and(|e| d.click(&s, &e, false, false).is_ok())
    };
    // Ждать, пока на экране появится этот текст.
    let see = |t: &str, sec: u32| (0..sec * 2).any(|_| {
        let s = d.screen();
        let hit = s.texts.iter().chain(s.items.iter().map(|e| &e.name)).any(|x| x.contains(t));
        if !hit {
            nap(500);
        }
        hit
    });
    say(show(), "окно Киры на экране".into());
    nap(800);
    let s = d.screen();
    say(s.items.len() > 8, format!("окно читается: элементов {}, текстов {}: {:?}", s.items.len(), s.texts.len(), s.items.iter().map(|e| e.name.clone()).take(20).collect::<Vec<_>>()));
    // Вход в ChatGPT: кнопка открывает настоящий браузер, и тот возвращает ответ Кире.
    say(see("Войти в ChatGPT", 30) && click("Войти в ChatGPT"), "на главной — кнопка входа в ChatGPT".into());
    nap(6000);
    shot("02-browser");
    // Защита подключений: предложение после первой облачной нейросети закрывает собой окно, поэтому оно первым.
    say((0..30).any(|_| show() && see("Когда нейросетям можно работать", 1)), "после входа — предложение включить защиту".into());
    shot("02-guard-first");
    let land = click("Добавить страну") && { nap(500); d.type_text("cu").is_ok() } && { nap(500); d.press("enter").is_ok() } && { nap(300); d.press("esc").is_ok() };
    nap(500);
    say(land && see("Куба", 5), "страна выбрана".into());
    say(click("Включить защиту") && see("AI Connection Guard", 5) && click("AI Connection Guard") && see("Защита работает, подключения доступны", 30), "защита включена, страна определена".into());
    // Настоящее обращение к защите: имитации через рабочий код и аварийная остановка кнопкой.
    say(click("Проверка защиты") && see("Проверить всё", 5) && click("Проверить всё") && see("Сработало 11 из 11", 30), "все имитации сработали".into());
    shot("02-guard-diag");
    say(click("Обзор") && see("Аварийная остановка", 5) && click("Аварийная остановка") && see("Вернуть подключения", 10), "аварийная остановка".into());
    say(click("Вернуть подключения") && see("Защита работает, подключения доступны", 20), "подключения возвращены".into());
    nap(1500);
    shot("02-guard");
    say(click("Кира") && see("GPT-6.2-Sol", 10) && !see("Войти в ChatGPT", 1), "вход в ChatGPT через браузер замечен".into());
    for (page, word) in [("Возможности", "Свои команды"), ("Модели", "Этот компьютер"), ("Монитор", "Скорость ответа"), ("Настройки", "Оформление"), ("Donations", "полностью бесплатная")] {
        say(click(page) && see(word, 10), format!("раздел «{page}»"));
        nap(1500);
        shot(&format!("03-{page}"));
    }
    say(see("TWTWcsfBA832pvJd1onKD3xeA4f1Ff2DNK", 3), "адрес для донатов на экране".into());
    say(click("Настройки") && click("Тёмное"), "тёмное оформление".into());
    nap(1200);
    shot("04-dark");
    // Язык окна: «English» на странице два, язык программы — первый.
    let first = |name: &str| {
        let s = d.screen();
        s.items.iter().find(|e| e.name == name).cloned().is_some_and(|e| d.click(&s, &e, false, false).is_ok())
    };
    say(click("Светлое") && first("English") && see("Settings", 20), "окно на английском".into());
    nap(1500);
    shot("04-english");
    say(first("Русский") && see("Оформление", 20), "и снова на русском".into());
    nap(1000);
    say(click("Кира"), "возврат к разговору".into());
    nap(800);
    let ask = |t: &str| show() && click("Напишите, если не хотите говорить") && { nap(300); d.type_text(t).is_ok() } && { nap(200); d.press("enter").is_ok() };
    say(ask("Сколько планет в Солнечной системе?") && see("восемь планет", 30), "просьба выполнена через ChatGPT".into());
    shot("05-answer");
    say(ask("How many planets are there?") && see("eight planets", 30), "на английский вопрос — английский ответ".into());
    shot("05-english-answer");
    // Длинный ответ: список без точек и кавычки внутри. Он должен прозвучать целиком и без долгих пауз.
    let log = || std::fs::read_to_string(kira_core::config::data_dir().join("log.txt")).unwrap_or_default();
    let before = log().matches("ответ дочитан").count();
    // Экран для нейросети отдаёт только короткие тексты, поэтому длинный ищем прямо в окне.
    fn holds(x: &Ax, t: &str, deep: usize) -> bool {
        (x.kind() == "Text" && x.text("AXValue").contains(t)) || (deep > 0 && x.list("AXChildren").iter().any(|c| holds(c, t, deep - 1)))
    }
    let whole = |t: &str| (0..60).any(|_| kira().and_then(|w| ax_of(&w)).is_some_and(|x| holds(&x, t, 40)) || { nap(500); false });
    say(ask("Объясни, почему небо голубое") && whole("секрет голубого неба"), "длинный ответ с кавычками на экране целиком".into());
    let read = (0..150).find_map(|_| {
        nap(500);
        let l = log();
        let at = l.match_indices("ответ дочитан").nth(before)?.0;
        Some(l[..l[at..].find('\n').map_or(l.len(), |n| at + n)].to_string())
    }).unwrap_or_default();
    let line = read.lines().last().unwrap_or("");
    let pause = after(line, "пауза ");
    // Медленный компьютер готовит фразу дольше, чем она звучит: такую паузу не убрать. Лишней не должно быть ни на каком.
    let sure = needed(&read, 9);
    say(line.contains("фраз 9,") && pause.is_some_and(|p| p < sure + 1.0), format!("прочитан вслух до конца: «{line}», неизбежная пауза {sure:.1} с"));
    let edit = d.find_app("textedit").map(|a| d.launch(&a));
    nap(3000);
    let _ = d.press("ctrl+n");
    nap(1500);
    say(edit == Some(Ok(())) && ask("напечатай Доброе утро, мир!"), "просьба напечатать".into());
    nap(5000);
    shot("06-typed");
    let typed = windows().into_iter().find(|w| exe(w.pid) == "textedit").and_then(|w| ax_of(&w)).map(|x| {
        fn all(x: &Ax, deep: usize) -> String {
            x.list("AXChildren").iter().map(|c| if c.kind() == "Edit" { c.text("AXValue") } else if deep > 0 { all(c, deep - 1) } else { String::new() }).collect()
        }
        all(&x, 4)
    });
    say(typed.as_deref().is_some_and(|t| t.contains("Доброе утро, мир!")), format!("напечатано в TextEdit: {typed:?}"));
    say(ask("выключи компьютер") && see("Выключить компьютер", 15), "опасное действие спрашивает разрешения".into());
    shot("07-ask");
    say(click("Нет"), "отказ принят".into());
    nap(1500);
    shot("08-end");
    out
}

/// Проверка без окна, для разработчика: Kira --check. Пишет check.txt в папку программы.
pub fn check() -> i32 {
    use kira_core::monitor::Sensors;
    if std::env::var_os("KIRA_CHECK_UI").is_some() {
        let out = try_ui(&Desk::new());
        println!("{}", out.join("\n"));
        return 0;
    }
    let mut out = vec![format!("права: универсальный доступ {}, запись экрана {}", ax::trusted(false), unsafe { CGPreflightScreenCaptureAccess() })];
    let d = Desk::new();
    out.push(format!("программ: {}, калькулятор: {:?}, настройки: {:?}", d.app_count(), d.find_app("калькулятор"), d.find_app("настройки")));
    let s = d.screen();
    out.push(format!("окно: «{}» ({}), элементов {}, текстов {}", s.title, s.app, s.items.len(), s.texts.len()));
    out.extend(s.items.iter().take(30).map(|e| format!("  {} «{}» {},{}", e.kind, e.name, e.x, e.y)));
    out.push(format!("громкость: {:?}", d.level()));
    out.extend(pc::check(&d));
    out.push(format!("место: {:?}", d.place()));
    out.push(format!("снимок: {:?}", d.picture().map(|s| (s.width, s.height))));
    let was = save();
    let _ = copy("проверка буфера");
    let said = clipboard();
    restore(was);
    out.push(format!("буфер: {said}"));
    out.push(format!("доступ: {}", access()));
    if std::env::var_os("KIRA_CHECK_INPUT").is_some() {
        out.extend(try_input(&d));
    }
    let mut c = sensors::Counters::new();
    let mut disks = vec![kira_core::monitor::Disk { name: "/".into(), ..Default::default() }];
    c.disks(&mut disks);
    std::thread::sleep(Duration::from_millis(3500));
    c.disks(&mut disks);
    out.push(format!("видеокарта: {:?}\nдиски: {disks:?}", c.gpus()));
    out.push(format!("клавиши: {} {} {} {}", translate("ctrl+c", ""), translate("ctrl+home", ""), translate("shift+end", ""), translate("delete", "finder")));
    out.push(format!("микрофоны: {:?}, колонки: {:?}", kira_core::speech::microphones(), kira_core::speech::default_speakers()));
    let cli = Arc::new(kira_core::cli::Cli::new(&kira_core::config::data_dir(), seal, unseal));
    out.push(format!("claude: {:?}", cli.helper.exe()));
    // У каждого ключа своя запись: раньше второй затирал первый.
    let kept = seal("check-1", b"one").and_then(|a| Ok((a, seal("check-2", b"two")?))).and_then(|(a, b)| Ok((unseal("check-1", &a)?, unseal("check-2", &b)?)));
    // Стёртое не читается, а соседнее цело; стереть дважды можно.
    let gone = seal("check-1", b"").is_ok() && unseal("check-1", KEPT).is_err() && unseal("check-2", KEPT).is_ok() && seal("check-1", b"").is_ok() && seal("check-2", b"").is_ok() && unseal("check-2", KEPT).is_err();
    out.push(format!("связка ключей: {}, стирает: {gone}", kept == Ok((b"one".to_vec(), b"two".to_vec()))));
    let home = kira_core::config::load(&kira_core::config::data_dir()).map(|c| c.speech_home()).unwrap_or_default();
    if let Ok(root) = kira_core::models::ensure(&home, "anna", &|_| {}) {
        let said = kira_core::speech::Synth::new(&root, 1.0, "anna").and_then(|s| s.audio("Кира, открой калькулятор."));
        let heard = said.and_then(|(a, r)| Ok(kira_core::speech::Recognizer::new(&root)?.text(&kira_core::speech::resample(&a, r, 16_000))));
        out.push(format!("речь: {heard:?}"));
    }
    // Английский голос: скачан, говорит, и сказанное им понятно.
    match kira_core::models::ensure(&home, "heart", &|_| {}) {
        Ok(root) => {
            let at = std::time::Instant::now();
            let said = kira_core::speech::Synth::new(&root, 1.0, "heart").and_then(|s| s.audio("There are eight planets in the solar system."));
            let took = at.elapsed().as_millis();
            let heard = said.and_then(|(a, r)| Ok(kira_core::speech::Recognizer::new(&root)?.text(&kira_core::speech::resample(&a, r, 16_000))));
            out.push(format!("английская речь: {heard:?}, загрузка и фраза за {took} мс"));
        }
        Err(e) => out.push(format!("английская речь: не скачалась: {e}")),
    }
    let _ = std::fs::write(kira_core::config::data_dir().join("check.txt"), out.join("\n"));
    println!("{}", out.join("\n"));
    0
}
