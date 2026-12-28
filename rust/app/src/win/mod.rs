//! Windows: чтение окон через UI Automation, настоящие мышь и клавиатура.
//!
//! Чтение дерева одним кэшированным запросом, фокусировка окна и остановка по Esc/мыши переработаны из OpenUltron
//! (Apache-2.0, © Open Ultron contributors); см. THIRD_PARTY.md.

mod amd;
mod apps;
mod guard;
mod more;
mod pc;
pub mod sensors;
mod uia;

use guard::Watch;
use kira_core::engine::{Hooks, HOOKS};
use kira_core::ru::cut;
use kira_core::safety::{outbound, terminal, Context};
use kira_core::screen::{App, Desktop, Element, Game, Guard, Picked, Place, Player, Res, Screen, Shot};
use kira_core::system::Ran;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_CLOAKED, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{CreateEllipticRgn, SetWindowRgn};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_BASIC_LISTENER, TCP_TABLE_OWNER_PID_LISTENER};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const NO_WINDOW: u32 = 0x0800_0000;
const BROWSERS: [&str; 9] = ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "browser", "yandex", "chromium"];
const SHELL: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

pub fn prepare() {
    // Координаты кнопок и мыши должны совпадать при любом масштабе экрана.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _ = HOOKS.set(Hooks { tie, vram_used: sensors::vram_used, prepare: |c: &mut Command| { c.creation_flags(NO_WINDOW); }, listening });
}

pub fn message(t: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(t), w!("Кира"), MB_ICONWARNING);
    }
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut _)
}
pub fn text(h: HWND) -> String {
    let mut b = [0u16; 1024];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn class(h: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}

/// Показать без захвата фокуса: человек продолжает печатать там, где печатал.
pub fn reveal(h: isize, on: bool) {
    unsafe {
        let _ = ShowWindow(hwnd(h), if on { SW_SHOWNA } else { SW_HIDE });
    }
}
/// Кружку и вопросу рамка не нужна никакая. Окно со срезанными углами Windows рисует по-старому и при щелчке
/// добавляет заголовок с кнопками «свернуть, развернуть, закрыть». Вызывать из потока, где окно создано.
pub fn bare(h: isize) {
    unsafe extern "system" fn quiet(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        match m {
            WM_NCACTIVATE => LRESULT(1),
            // две последние — рисование заголовка и рамки в темах, в описаниях Windows их нет
            WM_NCPAINT | 0x00AE | 0x00AF => LRESULT(0),
            _ => DefSubclassProc(h, m, w, l),
        }
    }
    unsafe {
        let _ = SetWindowSubclass(hwnd(h), Some(quiet), 1, 0);
        let extra = (WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME).0 as i32;
        // Вид окна — 32 бита в любой Windows, а функций с Ptr в 32-разрядной нет.
        let style = GetWindowLongW(hwnd(h), GWL_STYLE);
        SetWindowLongW(hwnd(h), GWL_STYLE, (style & !extra) | WS_POPUP.0 as i32);
        let _ = SetWindowPos(hwnd(h), None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}

/// Вести окно за мышью, пока нажата кнопка. Перетаскивание самой Windows начинается с опозданием и делает окно
/// передним. x, y — место в окне, за которое взялись.
pub fn carry(h: isize, x: i32, y: i32) {
    std::thread::spawn(move || unsafe {
        // Кнопки могли поменять местами для левши, а состояние спрашивается у настоящей.
        let k = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        loop {
            let down = GetAsyncKeyState(k.0 as i32) < 0;
            // Сверяем с самим окном, а не с прошлым местом мыши: новый ответ мог переставить окошко прямо в руке.
            let (mut p, mut r) = (POINT::default(), RECT::default());
            if GetCursorPos(&mut p).is_ok() && GetWindowRect(hwnd(h), &mut r).is_ok() && (r.left, r.top) != (p.x - x, p.y - y) {
                let _ = SetWindowPos(hwnd(h), None, p.x - x, p.y - y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
            if !down || !IsWindowVisible(hwnd(h)).as_bool() {
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    });
}

/// Щелчок по кружку, вопросу или ответу делает их передними: так ведёт себя страница внутри окна. Как только кнопку
/// отпустили, возвращаем вперёд то окно, где человек работал. Звать часто: здесь же запоминается это окно.
pub fn hand_back(own: &[isize]) {
    static LAST: Mutex<(isize, u8)> = Mutex::new((0, 0));
    let mut l = LAST.lock().unwrap();
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return;
        }
        if !own.contains(&(fg.0 as isize)) {
            *l = (if SHELL.contains(&class(fg).as_str()) { 0 } else { fg.0 as isize }, 0);
            return;
        }
        let held = [VK_LBUTTON, VK_RBUTTON].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0);
        // Открытое меню кружка закрылось бы, уйди от него фокус.
        let mut g = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let menu = GetGUIThreadInfo(GetWindowThreadProcessId(fg, None), &mut g).is_ok() && (g.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE)).0 != 0;
        // Второй взгляд подряд: между щелчком правой кнопкой и самим меню проходит миг.
        l.1 = if held || menu { 0 } else { l.1 + 1 };
        if l.1 < 2 {
            return;
        }
        let h = hwnd(l.0);
        if l.0 != 0 && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
            let _ = focus(h);
        }
        // Не вышло — не настаиваем, пока человек сам не сменит окно.
        *l = (0, 0);
    }
}

/// Открыт ли порт на этом компьютере: по списку Windows, без стука и ожидания.
fn listening(port: u16) -> Option<bool> {
    let has = |family: u32, row: usize, at: usize| -> Option<bool> {
        let mut size = 0u32;
        unsafe { GetExtendedTcpTable(None, &mut size, false, family, TCP_TABLE_BASIC_LISTENER, 0) };
        let mut b = vec![0u32; size as usize / 4 + 1024];
        let mut size = b.len() as u32 * 4;
        if unsafe { GetExtendedTcpTable(Some(b.as_mut_ptr() as *mut _), &mut size, false, family, TCP_TABLE_BASIC_LISTENER, 0) } != 0 {
            return None;
        }
        // Сначала число строк, потом строки; порт записан старшим байтом вперёд.
        Some((0..b[0] as usize).any(|i| b.get(1 + i * row + at).is_some_and(|p| (*p as u16).swap_bytes() == port)))
    };
    // Строка IPv4: состояние, адрес, порт, чужой адрес, чужой порт.
    let four = has(AF_INET.0 as u32, 5, 2)?;
    // У IPv6 такого списка слушающих нет, берём с номером процесса: адрес (4), область, порт, адрес (4), область, порт, состояние, процесс.
    let six = || -> Option<bool> {
        let mut size = 0u32;
        unsafe { GetExtendedTcpTable(None, &mut size, false, AF_INET6.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        let mut b = vec![0u32; size as usize / 4 + 1024];
        let mut size = b.len() as u32 * 4;
        if unsafe { GetExtendedTcpTable(Some(b.as_mut_ptr() as *mut _), &mut size, false, AF_INET6.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) } != 0 {
            return None;
        }
        Some((0..b[0] as usize).any(|i| b.get(1 + i * 14 + 5).is_some_and(|p| (*p as u16).swap_bytes() == port)))
    };
    Some(four || six()?)
}

pub fn round(h: isize, side: i32) {
    unsafe {
        // Рисунок доходит до края окна только слабым свечением: срезаются одни пустые углы.
        SetWindowRgn(hwnd(h), CreateEllipticRgn(0, 0, side + 1, side + 1), true);
    }
}
/// Цвет заголовка: Windows 11 и новее, на десятке останется обычный.
pub fn tint(h: isize, dark: bool) {
    let set = |what, v: u32| unsafe {
        let _ = DwmSetWindowAttribute(hwnd(h), what, &v as *const _ as *const _, 4);
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
    // порядок байтов: синий, зелёный, красный; те же цвета, что --side и --ink в app.css
    set(DWMWA_CAPTION_COLOR, if dark { 0x201E1E } else { 0xEFECEC });
    set(DWMWA_TEXT_COLOR, if dark { 0xF7F5F5 } else { 0x1F1D1D });
}
/// Окно, по которому щёлкнули с прошлого вызова. Меню не считается.
pub fn clicked() -> Option<isize> {
    let hit = unsafe { [VK_LBUTTON, VK_RBUTTON].iter().fold(false, |a, k| GetAsyncKeyState(k.0 as i32) as u16 & 1 != 0 || a) };
    if !hit {
        return None;
    }
    let (x, y) = cursor();
    let top = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    (!top.is_invalid() && class(top) != "#32768").then_some(top.0 as isize)
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
fn process(p: u32) -> Option<Handle> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p) }.ok().map(Handle)
}

/// Имя программы без .exe.
fn exe(h: HWND) -> String {
    let Some(p) = process(pid(h)) else { return String::new() };
    let (mut b, mut n) = ([0u16; 1024], 1024);
    if unsafe { QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n) }.is_err() {
        return String::new();
    }
    let path = String::from_utf16_lossy(&b[..n as usize]).to_lowercase();
    path.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe").to_string()
}

/// Программа с правами администратора: Windows молча выбрасывает ввод в неё от обычных программ.
fn elevated(p: u32) -> bool {
    let Some(h) = process(p) else { return false };
    let mut t = HANDLE::default();
    if let Err(e) = unsafe { OpenProcessToken(h.0, TOKEN_QUERY, &mut t) } {
        return e.code() == E_ACCESSDENIED; // к токену администратора обычную программу не пускают
    }
    let t = Handle(t);
    let (mut v, mut n) = (TOKEN_ELEVATION::default(), 0);
    unsafe { GetTokenInformation(t.0, TokenElevation, Some(&mut v as *mut _ as *mut _), 4, &mut n) }.is_ok() && v.TokenIsElevated != 0
}

/// Окно числится видимым, но на экране его нет: фоновые приложения Магазина, другой рабочий стол.
fn cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut _ as *mut _, 4) }.is_ok() && v != 0
}

/// Обычные видимые окна сверху вниз, кроме собственных.
pub fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let out = &mut *(l.0 as *mut Vec<HWND>);
        let tool = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        if IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 && !tool && pid(h) != std::process::id() && !cloaked(h) && !SHELL.contains(&class(h).as_str()) {
            out.push(h);
        }
        TRUE
    }
    let mut out: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Открытое главное окно самой программы.
fn own_window() -> Option<HWND> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        if pid(h) == std::process::id() && IsWindowVisible(h).as_bool() && ["Кира", "Kira"].contains(&text(h).as_str()) {
            *(l.0 as *mut Option<HWND>) = Some(h);
            return FALSE;
        }
        TRUE
    }
    let mut out: Option<HWND> = None;
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Окно пользователя: своё окно помощника пропускаем.
fn front() -> Option<HWND> {
    let fg = unsafe { GetForegroundWindow() };
    if !fg.is_invalid() && pid(fg) != std::process::id() && !text(fg).is_empty() && !SHELL.contains(&class(fg).as_str()) {
        return Some(fg);
    }
    windows().into_iter().find(|h| unsafe { !IsIconic(*h).as_bool() })
}

fn focus(h: HWND) -> Res<()> {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        if fg == h {
            return Ok(());
        }
        // Windows отдаёт фокус только потоку активного окна: на миг подключаемся к нему.
        let me = GetCurrentThreadId();
        let other = if fg.is_invalid() { 0 } else { GetWindowThreadProcessId(fg, None) };
        let joined = other != 0 && other != me && AttachThreadInput(me, other, true).as_bool();
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        if joined {
            let _ = AttachThreadInput(me, other, false);
        }
        for _ in 0..10 {
            if GetForegroundWindow() == h {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    Err("Windows не дала переключиться на это окно. Щёлкните по нему и повторите.".into())
}

fn reachable(h: HWND) -> Res<()> {
    if elevated(pid(h)) && !elevated(std::process::id()) {
        return Err("Это окно запущено от имени администратора, Windows не пускает меня в него.".into());
    }
    Ok(())
}

/// Окно, которое примет щелчок вместо нужного.
fn covering(h: HWND, x: i32, y: i32) -> Option<HWND> {
    unsafe {
        let top = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
        // само окно, его меню или диалог
        (!top.is_invalid() && top != h && GetAncestor(top, GA_ROOTOWNER) != h && pid(top) != pid(h)).then_some(top)
    }
}

fn send(events: &[INPUT]) -> Res<()> {
    if unsafe { SendInput(events, std::mem::size_of::<INPUT>() as i32) } as usize != events.len() {
        return Err("Windows не принял ввод. Возможно, окно запущено от имени администратора.".into());
    }
    Ok(())
}

fn key(vk: u16, up: bool) -> INPUT {
    let far = matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B | 0xAD..=0xB3);
    let flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) } | if far { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: flags, ..Default::default() } } }
}
fn letter(code: u16, up: bool) -> INPUT {
    let flags = KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wScan: code, dwFlags: flags, ..Default::default() } } }
}
fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, mouseData: data as u32, ..Default::default() } } }
}

fn code(k: &str) -> Option<u16> {
    Some(match k {
        "ctrl" => 0x11, "shift" => 0x10, "alt" => 0x12, "win" => 0x5B, "enter" => 0x0D, "esc" => 0x1B, "tab" => 0x09, "space" => 0x20,
        "backspace" => 0x08, "delete" => 0x2E, "insert" => 0x2D, "up" => 0x26, "down" => 0x28, "left" => 0x25, "right" => 0x27, "pageup" => 0x21,
        "pagedown" => 0x22, "home" => 0x24, "end" => 0x23, "printscreen" => 0x2C, "plus" | "=" => 0xBB, "minus" | "-" => 0xBD,
        "volume_mute" => 0xAD, "volume_down" => 0xAE, "volume_up" => 0xAF, "media_next" => 0xB0, "media_prev" => 0xB1, "media_play" => 0xB3,
        _ => {
            if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=12).contains(n)) {
                return Some(0x6F + n);
            }
            let mut c = k.chars();
            return match (c.next(), c.next()) {
                (Some(x), None) if x.is_ascii_alphanumeric() => Some(x.to_ascii_uppercase() as u16),
                _ => None,
            };
        }
    })
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

pub fn open(target: &str) -> Res<()> {
    let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if r.0 as isize > 32 { Ok(()) } else { Err("Windows не смогла это открыть.".into()) }
}

pub struct Desk {
    uia: uia::Uia,
    apps: apps::Apps,
    watch: Mutex<Option<Arc<Watch>>>,
    mouse: AtomicBool,
}

impl Desk {
    pub fn new() -> Arc<Self> {
        Arc::new(Desk { uia: uia::Uia::new(), apps: apps::Apps::load(), watch: Mutex::new(None), mouse: AtomicBool::new(true) })
    }
    fn guard_now(&self) -> Option<Arc<Watch>> {
        self.watch.lock().unwrap().clone()
    }
    fn halted(&self) -> bool {
        self.guard_now().is_some_and(|g| g.tripped().is_some())
    }

    fn press_mouse(&self, e: &Element, double: bool, right: bool) -> Res<()> {
        let g = self.guard_now();
        if let Some(g) = &g {
            g.moving(true);
        }
        let (x0, y0) = cursor();
        for i in 1..13 {
            // видно, куда идёт курсор
            let k = i as f64 / 12.0;
            let k = k * k * (3.0 - 2.0 * k);
            unsafe {
                let _ = SetCursorPos(x0 + ((e.x - x0) as f64 * k) as i32, y0 + ((e.y - y0) as f64 * k) as i32);
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        let (down, up) = if right { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) } else { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) };
        let mut r = Ok(());
        for _ in 0..if double { 2 } else { 1 } {
            r = r.and_then(|_| send(&[mouse(down, 0), mouse(up, 0)]));
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Some(g) = &g {
            g.moving(false);
        }
        r
    }
}

impl Desktop for Desk {
    fn screen(&self) -> Screen {
        let Some(h) = front() else { return Screen::default() };
        let (app, title) = (exe(h), text(h));
        let browser = BROWSERS.contains(&app.as_str());
        let (items, texts) = self.uia.read(h.0 as isize, browser).unwrap_or_else(|e| {
            log::warn!("окно «{}» прочитано не полностью: {e}", cut(&title, 40)); // закрылось или зависло
            Default::default()
        });
        Screen { window: h.0 as isize, title, app, browser, items, texts, ..Default::default() }
    }

    fn context(&self, screen: Option<&Screen>) -> Res<Context> {
        let given = screen.filter(|s| s.window != 0).map(|s| hwnd(s.window));
        let Some(h) = given.or_else(front) else { return Ok(Context::default()) };
        if screen.is_none() {
            focus(h)?; // ввод пойдёт сюда, а не в строку помощника
        }
        let app = exe(h);
        let browser = BROWSERS.contains(&app.as_str());
        let (focus_name, focus_kind, password) = self.uia.focused().unwrap_or_else(|e| {
            // Не знаем, что в фокусе: Enter и печать по решению модели спросят разрешения.
            log::warn!("фокус не определён: {e}");
            (String::new(), "Unknown".into(), false)
        });
        let mut has_send = false;
        if !browser && ["Edit", "Document"].contains(&focus_kind.as_str()) {
            let own;
            let items = match screen {
                Some(s) => &s.items,
                None => {
                    own = self.screen().items;
                    &own
                }
            };
            // Ничего не прочитали — считаем, что отправка возможна.
            has_send = items.is_empty() || items.iter().any(|e| !["Edit", "Document"].contains(&e.kind.as_str()) && outbound(&e.name));
        }
        let c = class(h);
        Ok(Context { app, title: text(h), password, focus_name, focus_kind, browser, has_send, dialog: c == "#32770", console: ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"].contains(&c.as_str()), ..Default::default() })
    }

    fn find_app(&self, name: &str) -> Option<App> {
        self.apps.find(name)
    }
    fn app_count(&self) -> usize {
        self.apps.count()
    }
    fn launch(&self, a: &App) -> Res<()> {
        let h = hwnd(a.window);
        if a.window != 0 && unsafe { IsWindow(h) }.as_bool() {
            return focus(h);
        }
        let bad = |_| format!("Не удалось запустить {}.", a.name);
        if a.launch.starts_with("ms-settings:") || a.launch.ends_with(".exe") {
            return open(&a.launch).map_err(bad);
        }
        Command::new("explorer.exe").arg(&a.launch).spawn().map(drop).map_err(|_| bad(String::new()))
    }

    fn click(&self, s: &Screen, e: &Element, double: bool, right: bool) -> Res<()> {
        let h = hwnd(s.window);
        reachable(h)?;
        focus(h)?;
        if self.halted() {
            return Ok(());
        }
        // Кружок помощника всегда сверху и может закрыть кнопку: на время щелчка убираем её.
        let mut top = covering(h, e.x, e.y);
        let mut hidden = None;
        if let Some(t) = top.filter(|t| pid(*t) == std::process::id()) {
            hidden = Some(t);
            unsafe {
                let _ = ShowWindow(t, SW_HIDE);
            }
            std::thread::sleep(Duration::from_millis(80));
            top = covering(h, e.x, e.y);
        }
        let r = if top.is_some() { Err(format!("Кнопку «{}» закрывает другое окно.", cut(&e.name, 40))) } else { self.press_mouse(e, double, right) };
        if let Some(t) = hidden {
            std::thread::sleep(Duration::from_millis(50));
            unsafe {
                let _ = ShowWindow(t, SW_SHOWNA); // показать, не забирая фокус
            }
        }
        r
    }

    fn press(&self, keys: &str) -> Res<()> {
        let codes = keys.split('+').map(|k| code(k).ok_or_else(|| format!("Не знаю клавишу «{k}»."))).collect::<Res<Vec<u16>>>()?;
        if self.halted() {
            return Ok(());
        }
        let fg = unsafe { GetForegroundWindow() };
        if !codes.iter().any(|c| (0xAD..=0xB3).contains(c)) && !fg.is_invalid() {
            reachable(fg)?;
        }
        if codes.contains(&0x1B) {
            if let Some(g) = self.guard_now() {
                g.own_escape();
            }
        }
        let all: Vec<INPUT> = codes.iter().map(|c| key(*c, false)).chain(codes.iter().rev().map(|c| key(*c, true))).collect();
        send(&all)
    }

    fn type_text(&self, t: &str) -> Res<()> {
        let target = unsafe { GetForegroundWindow() };
        if target.is_invalid() || pid(target) == std::process::id() {
            return Err("Не вижу окна, куда печатать.".into());
        }
        reachable(target)?;
        for ch in t.chars() {
            if self.halted() {
                return Err("Остановился.".into());
            }
            if unsafe { GetForegroundWindow() } != target {
                return Err("Окно сменилось, поэтому я перестал печатать.".into());
            }
            if ch == '\n' {
                self.press("enter")?;
                continue;
            }
            for c in ch.encode_utf16(&mut [0; 2]) {
                send(&[letter(*c, false), letter(*c, true)])?; // эмодзи — две половины
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Ok(())
    }

    fn scroll(&self, up: bool, pages: f64) -> Res<()> {
        if let Some(h) = front() {
            focus(h)?;
        }
        for _ in 0..(pages * 6.0).round().max(1.0) as u32 {
            if self.halted() {
                break;
            }
            send(&[mouse(MOUSEEVENTF_WHEEL, if up { 120 } else { -120 })])?;
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    fn volume(&self, op: &str, value: u32) -> Res<()> {
        let Err(e) = more::volume(op, value) else { return Ok(()) };
        // Устройство отвечает, но уровень не принял: клавиши после него изменили бы громкость второй раз.
        if more::level().is_some() {
            log::warn!("громкость: Windows не приняла новый уровень: {e}");
            return Err("Windows не дала изменить громкость.".into());
        }
        log::warn!("громкость напрямую не меняется, нажимаю клавиши: {e}");
        let many = |k: &str, n: u32| (0..n).try_for_each(|_| self.press(k));
        let step = if value == 0 { 5 } else { (value + 1) / 2 };
        match op {
            // один шаг клавиши — 2%
            "set" => many("volume_down", 50).and_then(|_| many("volume_up", (value + 1) / 2)),
            "mute" => self.press("volume_mute"),
            "up" => many("volume_up", step),
            _ => many("volume_down", step),
        }
    }
    fn media(&self, op: &str) -> Res<()> {
        self.press(match op {
            "next" => "media_next",
            "prev" => "media_prev",
            _ => "media_play",
        })
    }
    fn window(&self, op: &str) -> Res<()> {
        let h = front().ok_or("Нет открытого окна.")?;
        unsafe {
            let _ = match op {
                "close" => PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok(), // программа сама спросит о сохранении
                "minimize" => ShowWindow(h, SW_MINIMIZE).as_bool(),
                "maximize" => ShowWindow(h, SW_MAXIMIZE).as_bool(),
                _ => ShowWindow(h, SW_RESTORE).as_bool(),
            };
        }
        Ok(())
    }
    fn power(&self, op: &str) -> Res<()> {
        let args: &[&str] = match op {
            "lock" => return unsafe { LockWorkStation() }.map_err(|_| "Windows отказалась это сделать.".into()),
            "sleep" => {
                unsafe { SetSuspendState(false, false, false) };
                return Ok(());
            }
            "shutdown" => &["/s", "/t", "30"],
            "restart" => &["/r", "/t", "30"],
            _ => &["/a"],
        };
        match Command::new("shutdown.exe").args(args).creation_flags(NO_WINDOW).status() {
            Ok(s) if s.success() => Ok(()),
            _ => Err(if op == "abort" { "Нечего отменять." } else { "Windows отказалась это сделать." }.into()),
        }
    }

    fn open_url(&self, url: &str) -> Res<()> {
        open(url)
    }
    fn open_file(&self, path: &str) -> Res<()> {
        open(path).map_err(|_| "Windows не смогла открыть этот файл.".into())
    }
    fn reveal(&self, path: &str) -> Res<()> {
        Command::new("explorer.exe").raw_arg(format!("/select,\"{path}\"")).spawn().map(drop).map_err(|_| "Проводник не открылся.".into())
    }
    fn guard(&self) -> Arc<dyn Guard> {
        let g = Watch::start(self.mouse.load(Ordering::SeqCst));
        *self.watch.lock().unwrap() = Some(g.clone());
        g
    }
    fn mouse_stops(&self, on: bool) {
        self.mouse.store(on, Ordering::SeqCst);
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
    fn run(&self, script: &str, admin: bool) -> Res<Ran> {
        pc::run(self, script, admin)
    }

    fn front(&self) -> isize {
        front().map_or(0, |h| h.0 as isize)
    }
    fn focus(&self, w: isize) -> Res<()> {
        let h = hwnd(w);
        if w == 0 || !unsafe { IsWindow(h) }.as_bool() {
            return Err("Этого окна уже нет.".into());
        }
        focus(h)
    }
    fn close(&self, w: isize) -> Res<()> {
        unsafe { PostMessageW(hwnd(w), WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(|_| "Окно не закрылось.".into())
    }
    fn selection(&self) -> Res<Picked> {
        let h = front().ok_or("Нет открытого окна.")?;
        let c = self.context(None)?;
        if c.password {
            return Err("Это поле для пароля.".into());
        }
        more::selection(&self.uia, h, terminal(&c))
    }
    fn paste(&self, t: &str) -> Res<()> {
        let h = front().ok_or("Нет открытого окна.")?;
        reachable(h)?;
        focus(h)?;
        more::paste(t)
    }
    fn copy(&self, t: &str) -> Res<()> {
        more::copy(t)
    }
    fn picture(&self) -> Res<Shot> {
        let h = front().ok_or("Нет открытого окна.")?;
        // На снимке нужно окно человека, а не окно помощника поверх него.
        focus(h)?;
        std::thread::sleep(Duration::from_millis(250));
        more::picture(h)
    }
    fn own_picture(&self) -> Res<Shot> {
        let h = own_window().ok_or("Моё окно закрыто.")?;
        focus(h)?;
        std::thread::sleep(Duration::from_millis(250));
        more::picture(h)
    }
    fn own_front(&self) -> bool {
        let fg = unsafe { GetForegroundWindow() };
        !fg.is_invalid() && pid(fg) == std::process::id() && ["Кира", "Kira"].contains(&text(fg).as_str())
    }
    fn level(&self) -> Option<(u32, bool)> {
        more::level()
    }
    fn place(&self) -> Option<Place> {
        front().and_then(more::place)
    }
    fn put_back(&self, p: &Place) -> Res<()> {
        more::put_back(p)
    }
    fn game(&self) -> Option<Game> {
        more::game()
    }
    fn running(&self, p: u32) -> bool {
        more::running(p)
    }
}

// -- движок не переживает программу ----------------------------------------------------------

struct Job(HANDLE);
unsafe impl Send for Job {}
unsafe impl Sync for Job {}
/// Группа процессов, которую Windows закрывает вместе с программой, даже при сбое.
static JOB: OnceLock<Option<Job>> = OnceLock::new();

fn tie(c: &Child) -> Result<(), String> {
    let job = JOB.get_or_init(|| unsafe {
        let h = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(h, JobObjectExtendedLimitInformation, &i as *const _ as *const _, std::mem::size_of_val(&i) as u32).ok()?;
        Some(Job(h))
    });
    let bad = "Windows не дала привязать модель к программе.";
    let job = job.as_ref().ok_or(bad)?;
    unsafe { AssignProcessToJobObject(job.0, HANDLE(c.as_raw_handle())) }.map_err(|e| format!("{bad} {e}"))
}

// -- ключ Claude: шифрует Windows, прочитать может только этот пользователь --------------------

fn dpapi(data: &[u8], seal: bool) -> Result<Vec<u8>, String> {
    let src = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let r = if seal { CryptProtectData(&src, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) } else { CryptUnprotectData(&src, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) };
        r.map_err(|e| format!("Windows не смогла обработать ключ: {e}"))?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(out.pbData as *mut _));
        Ok(v)
    }
}
pub fn seal(_: &str, b: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(b, true)
}
pub fn unseal(_: &str, b: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(b, false)
}

/// Проверка без окна, для разработчика: Kira.exe --check. Пишет check.txt в папку программы.
pub fn check() -> i32 {
    use kira_core::monitor::Sensors;
    let mut out = vec![];
    let d = Desk::new();
    out.push(format!("программ: {}", d.app_count()));
    let s = d.screen();
    out.push(format!("окно: «{}» ({}), элементов {}, текстов {}", s.title, s.app, s.items.len(), s.texts.len()));
    for e in s.items.iter().take(40) {
        out.push(format!("  {} «{}» {},{}", e.kind, e.name, e.x, e.y));
    }
    out.push(format!("тексты: {:?}", s.texts));
    out.push(format!("фокус: {:?}", d.context(Some(&s)).map(|c| (c.focus_name, c.focus_kind, c.password))));
    let mut c = sensors::Counters::new();
    std::thread::sleep(Duration::from_millis(1100));
    out.push(format!("видеокарты: {:?}", c.gpus()));
    let mut disks = vec![kira_core::monitor::Disk { name: "C:".into(), ..Default::default() }];
    c.disks(&mut disks);
    out.push(format!("диски: {disks:?}"));
    out.push(format!("громкость: {:?}", d.level()));
    out.extend(pc::check(&d));
    let door = std::net::TcpListener::bind("127.0.0.1:0").ok();
    let port = door.as_ref().and_then(|d| d.local_addr().ok()).map_or(0, |a| a.port());
    let (open, at) = (listening(port), std::time::Instant::now());
    drop(door);
    out.push(format!("порт {port}: открыт {open:?}, закрыт {:?}, за {} мкс", listening(port), at.elapsed().as_micros()));
    // Печатает и вставляет в окно на переднем плане: только по прямой просьбе разработчика.
    if std::env::var_os("KIRA_CHECK_INPUT").is_some() {
        let place = d.place();
        out.push(format!("место окна: {place:?}, вернуть: {:?}", place.as_ref().map(|p| d.put_back(p))));
        out.push(format!("снимок: {:?}", d.picture().map(|s| (s.width, s.height, s.rgb.len()))));
        let _ = d.copy("прежний буфер");
        let (typed, picked) = (d.context(None).and_then(|_| d.press("end")).and_then(|_| d.type_text("Привет, мир")), d.press("shift+home").and_then(|_| d.selection()));
        out.push(format!("печать: {typed:?}, выделено: {picked:?}"));
        let pasted = d.paste("Hello, world");
        let after = d.press("shift+home").and_then(|_| d.selection()).map(|p| p.text);
        out.push(format!("вставка: {pasted:?}, теперь: {after:?}, буфер: {:?}", more::clipboard()));
    }
    out.push(format!("игра: {:?}, свой процесс жив: {}", d.game(), d.running(std::process::id())));
    let key = seal("check", b"sk-ant-test").and_then(|b| Ok((b.windows(6).any(|w| w == b"sk-ant"), unseal("check", &b)?)));
    out.push(format!("ключ: {:?}", key.map(|(open, b)| (open, b == b"sk-ant-test"))));
    out.push(format!("микрофоны: {:?}", kira_core::speech::microphones()));
    if let Ok(root) = kira_core::models::ensure(&kira_core::config::load(&kira_core::config::data_dir()).map(|c| c.speech_home()).unwrap_or_default(), "f1", &|_| {}) {
        let said = kira_core::speech::Synth::new(&root, 1.0, "f1").and_then(|s| s.audio("Кира, открой калькулятор."));
        let heard = said.and_then(|(a, r)| Ok(kira_core::speech::Recognizer::new(&root)?.text(&kira_core::speech::resample(&a, r, 16_000))));
        out.push(format!("речь: {heard:?}"));
    }
    // Английский голос: скачан, говорит, и сказанное им понятно.
    let home = kira_core::config::load(&kira_core::config::data_dir()).map(|c| c.speech_home()).unwrap_or_default();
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
    0
}
