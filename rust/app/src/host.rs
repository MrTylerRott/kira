//! Связь ядра с операционной системой и журнал.

use kira_core::app::Host;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Что делать с собственным окном.
pub type Frame = Arc<dyn Fn(kira_core::window::Own) -> bool + Send + Sync>;
/// Уведомление системы.
pub type Notify = Arc<dyn Fn(&str, &str) + Send + Sync>;
pub type Hotkey = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

struct Journal {
    path: std::path::PathBuf,
    file: Mutex<Option<std::fs::File>>,
}

impl log::Log for Journal {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn || m.target().starts_with("kira")
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if f.as_ref().and_then(|f| f.metadata().ok()).is_some_and(|m| m.len() > 700_000) {
            *f = None;
            let _ = std::fs::rename(&self.path, self.path.with_extension("txt.1"));
        }
        if f.is_none() {
            *f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).ok();
        }
        if let Some(f) = f.as_mut() {
            let _ = writeln!(f, "{} {} {}", kira_core::app::stamp(), r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

pub fn logging(home: &Path) {
    let j = Journal { path: home.join("log.txt"), file: Mutex::new(None) };
    if log::set_boxed_logger(Box::new(j)).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use crate::win;
    pub fn prepare() {
        win::prepare();
    }
    pub fn command_line() -> Option<i32> {
        std::env::args().any(|a| a == "--check").then(win::check)
    }
    pub fn tell(t: &str) {
        win::message(t);
    }
    /// В Windows особых разрешений не нужно.
    pub fn access() -> serde_json::Value {
        serde_json::Value::Null
    }
    pub fn ask_access(_: &str) {}
    fn handle(w: &tauri::WebviewWindow) -> Option<isize> {
        w.hwnd().ok().map(|h| h.0 as isize)
    }
    /// Показать или спрятать, не забирая фокус.
    pub fn reveal(w: &tauri::WebviewWindow, on: bool) {
        if let Some(h) = handle(w) {
            win::reveal(h, on);
        }
    }
    /// Окно без рамки и кнопок, даже когда по нему щёлкнули.
    pub fn bare(w: &tauri::WebviewWindow) {
        if let Some(h) = handle(w) {
            win::bare(h);
        }
    }
    /// Вести окно за мышью, пока держат кнопку, и не делать его передним.
    pub fn carry(w: &tauri::WebviewWindow, x: i32, y: i32) {
        if let Some(h) = handle(w) {
            win::carry(h, x, y);
        }
    }
    /// Углы вокруг кружка пропускают мышь к окнам под ним.
    pub fn round(w: &tauri::WebviewWindow, side: i32) {
        if let Some(h) = handle(w) {
            win::round(h, side);
        }
    }
    /// Пустые углы уже срезаны, окно под кружком мышь находит сама.
    pub fn hover(_: &tauri::WebviewWindow, _: &tauri::WebviewWindow) {}
    pub fn tint(w: &tauri::WebviewWindow, dark: bool) {
        if let Some(h) = handle(w) {
            win::tint(h, dark);
        }
    }
    /// Вернуть фокус окну, где человек работал, если его забрало одно из этих.
    pub fn hand_back(own: &[&tauri::WebviewWindow]) {
        // Окна одни и те же до выхода, а спрашивать о них приходится главный поток: хватит одного раза.
        static OWN: std::sync::OnceLock<Vec<isize>> = std::sync::OnceLock::new();
        win::hand_back(OWN.get_or_init(|| own.iter().filter_map(|w| handle(w)).collect()));
    }
    /// С прошлой проверки щёлкнули не по этим окнам.
    pub fn clicked_away(own: &[&tauri::WebviewWindow]) -> bool {
        win::clicked().is_some_and(|h| !own.iter().any(|w| handle(w) == Some(h)))
    }
    pub fn host(changed: Arc<dyn Fn() + Send + Sync>, notify: Notify, hotkey: Hotkey, frame: Frame) -> Host {
        Host { desktop: win::Desk::new(), sensors: Box::new(|| Box::new(win::sensors::Counters::new())), seal: win::seal, unseal: win::unseal, engine: std::env::var_os("KIRA_ENGINE").map(Into::into), quiet: false, changed, notify, hotkey, frame }
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::*;
    use crate::mac;
    use objc2_app_kit::NSWindow;
    use std::sync::atomic::Ordering;

    pub fn prepare() {
        mac::prepare();
    }
    pub fn command_line() -> Option<i32> {
        std::env::args().any(|a| a == "--check").then(mac::check)
    }
    pub fn tell(t: &str) {
        mac::message(t);
    }
    pub fn access() -> serde_json::Value {
        mac::access()
    }
    pub fn ask_access(what: &str) {
        mac::ask_access(what);
    }
    /// Показать или спрятать, не забирая фокус. С окнами Mac можно работать только из главного потока.
    pub fn reveal(w: &tauri::WebviewWindow, on: bool) {
        let me = w.clone();
        let _ = w.run_on_main_thread(move || {
            if let Ok(p) = me.ns_window() {
                let n = unsafe { &*(p as *const NSWindow) };
                if on { n.orderFrontRegardless() } else { n.orderOut(None) }
            }
        });
    }
    pub fn round(_: &tauri::WebviewWindow, _: i32) {}
    pub fn bare(_: &tauri::WebviewWindow) {}
    /// Здесь окно таскает сама система: страница зовёт её напрямую.
    pub fn carry(_: &tauri::WebviewWindow, _: i32, _: i32) {}
    /// Пустые углы вокруг кружка пропускают мышь к окнам под ним, и весь кружок — пока Кира щёлкает сама.
    pub fn hover(orb: &tauri::WebviewWindow, ask: &tauri::WebviewWindow) {
        static WAS: Mutex<(bool, bool)> = Mutex::new((false, false));
        let (Ok(p), Ok(s), Ok(k)) = (orb.outer_position(), orb.outer_size(), orb.scale_factor()) else { return };
        let (x, y) = mac::cursor();
        let r = s.width as f64 / k / 2.0;
        let (dx, dy) = (x as f64 - p.x as f64 / k - r, y as f64 - p.y as f64 / k - r);
        let through = mac::THROUGH.load(Ordering::SeqCst);
        let now = (through || (dx * dx + dy * dy).sqrt() > r * 0.8, through);
        let mut was = WAS.lock().unwrap();
        if was.0 != now.0 {
            let _ = orb.set_ignore_cursor_events(now.0);
        }
        if was.1 != now.1 {
            let _ = ask.set_ignore_cursor_events(now.1);
        }
        *was = now;
    }
    pub fn tint(w: &tauri::WebviewWindow, dark: bool) {
        let _ = w.set_theme(Some(if dark { tauri::Theme::Dark } else { tauri::Theme::Light }));
    }
    pub fn hand_back(_: &[&tauri::WebviewWindow]) {}
    pub fn clicked_away(_: &[&tauri::WebviewWindow]) -> bool {
        mac::clicked_away()
    }
    pub fn host(changed: Arc<dyn Fn() + Send + Sync>, notify: Notify, hotkey: Hotkey, frame: Frame) -> Host {
        Host { desktop: mac::Desk::new(), sensors: Box::new(|| Box::new(mac::sensors::Counters::new())), seal: mac::seal, unseal: mac::unseal, engine: std::env::var_os("KIRA_ENGINE").map(Into::into), quiet: false, changed, notify, hotkey, frame }
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::*;
    use crate::linux;
    use std::sync::atomic::Ordering;

    pub fn prepare() {
        linux::prepare();
    }
    pub fn command_line() -> Option<i32> {
        std::env::args().any(|a| a == "--check").then(linux::check)
    }
    pub fn tell(t: &str) {
        linux::message(t);
    }
    /// Особых разрешений система не спрашивает.
    pub fn access() -> serde_json::Value {
        serde_json::Value::Null
    }
    pub fn ask_access(_: &str) {}
    /// Сочетание клавиш на всю систему: в Wayland его занять нельзя, а библиотека об этом молчит.
    pub fn hotkeys() -> Result<(), String> {
        if linux::wayland() { Err(linux::WAYLAND.into()) } else { Ok(()) }
    }
    /// Показать или спрятать. Фокуса эти окна не берут: они созданы без него.
    pub fn reveal(w: &tauri::WebviewWindow, on: bool) {
        if on {
            let _ = w.show();
            return;
        }
        // Спрятанное окно забывает своё место, и система поставила бы его, куда хочет. Напоминаем сразу.
        let at = w.outer_position();
        let _ = w.hide();
        if let Ok(p) = at {
            let _ = w.set_position(p);
        }
    }
    pub fn round(_: &tauri::WebviewWindow, _: i32) {}
    pub fn bare(_: &tauri::WebviewWindow) {}
    /// Здесь окно таскает сама система: страница зовёт её напрямую.
    pub fn carry(_: &tauri::WebviewWindow, _: i32, _: i32) {}
    /// Пустые углы вокруг кружка пропускают мышь к окнам под ним, и весь кружок — пока Кира щёлкает сама.
    pub fn hover(orb: &tauri::WebviewWindow, ask: &tauri::WebviewWindow) {
        static WAS: Mutex<(bool, bool)> = Mutex::new((false, false));
        let Some((x, y)) = linux::cursor() else { return };
        let (Ok(p), Ok(s)) = (orb.outer_position(), orb.outer_size()) else { return };
        let r = s.width as f64 / 2.0;
        let (dx, dy) = ((x - p.x) as f64 - r, (y - p.y) as f64 - r);
        let through = linux::THROUGH.load(Ordering::SeqCst);
        let now = (through || (dx * dx + dy * dy).sqrt() > r * 0.8, through);
        let mut was = WAS.lock().unwrap();
        static CUT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if CUT.load(Ordering::SeqCst) != s.width && orb.is_visible().unwrap_or(false) && linux::round(s.width) {
            CUT.store(s.width, Ordering::SeqCst);
        }
        // Окну, которого ещё не показывали, это говорить нельзя: у него нет места на экране, и библиотека падает.
        if was.0 != now.0 && orb.is_visible().unwrap_or(false) {
            let _ = orb.set_ignore_cursor_events(now.0);
            was.0 = now.0;
        }
        if was.1 != now.1 && ask.is_visible().unwrap_or(false) {
            let _ = ask.set_ignore_cursor_events(now.1);
            was.1 = now.1;
        }
    }
    pub fn tint(w: &tauri::WebviewWindow, dark: bool) {
        let _ = w.set_theme(Some(if dark { tauri::Theme::Dark } else { tauri::Theme::Light }));
    }
    pub fn hand_back(_: &[&tauri::WebviewWindow]) {}
    pub fn clicked_away(_: &[&tauri::WebviewWindow]) -> bool {
        linux::clicked_away()
    }
    pub fn host(changed: Arc<dyn Fn() + Send + Sync>, notify: Notify, hotkey: Hotkey, frame: Frame) -> Host {
        Host { desktop: linux::Desk::new(), sensors: Box::new(|| Box::new(linux::sensors::Counters::new())), seal: linux::seal, unseal: linux::unseal, engine: std::env::var_os("KIRA_ENGINE").map(Into::into), quiet: false, changed, notify, hotkey, frame }
    }
}

pub use os::*;
