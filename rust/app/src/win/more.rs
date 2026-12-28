//! То, что нужно возможностям по желанию: выделенный текст, буфер обмена, снимок окна, громкость, место окна, игра.

use super::{code, exe, focus, hwnd, key, pid, reachable, send, text, Handle, BROWSERS, SHELL};
use kira_core::screen::{Game, Picked, Place, Res, Shot};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT;
use windows::Win32::UI::WindowsAndMessaging::*;

const UNICODE: u32 = 13;
/// Больше этого содержимое буфера не сохраняем: снимки и таблицы бывают огромными.
const KEEP: usize = 64 << 20;

/// Открытый буфер обмена. Ему нужен владелец, иначе после очистки Windows может не принять новое содержимое: заводим
/// невидимое окно на время работы.
struct Clip(HWND);
impl Clip {
    /// Буфер может быть занят другой программой: ждём до полсекунды.
    fn open() -> Res<Self> {
        let own = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, None, None) }.unwrap_or_default();
        for _ in 0..25 {
            if unsafe { OpenClipboard(own) }.is_ok() {
                return Ok(Clip(own));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        unsafe {
            let _ = DestroyWindow(own);
        }
        Err("Буфер обмена занят другой программой. Повторите.".into())
    }
}
impl Drop for Clip {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
            if !self.0.is_invalid() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

type Saved = Vec<(u32, Vec<u8>)>;

unsafe fn bytes(format: u32) -> Option<Vec<u8>> {
    let h = HGLOBAL(GetClipboardData(format).ok()?.0);
    let n = GlobalSize(h);
    if n == 0 || n > KEEP {
        return None;
    }
    let p = GlobalLock(h) as *const u8;
    if p.is_null() {
        return None;
    }
    let v = std::slice::from_raw_parts(p, n).to_vec();
    let _ = GlobalUnlock(h);
    Some(v)
}

fn save() -> Res<Saved> {
    let _c = Clip::open()?;
    let (mut out, mut f, mut size) = (vec![], 0, 0);
    loop {
        f = unsafe { EnumClipboardFormats(f) };
        if f == 0 {
            return Ok(out);
        }
        // Картинки и метафайлы хранятся не в памяти; рядом всегда есть такой же снимок в CF_DIB.
        if [2, 3, 9, 14, 0x80, 0x82, 0x83, 0x8E].contains(&f) || (0x200..0x400).contains(&f) {
            continue;
        }
        if let Some(b) = unsafe { bytes(f) } {
            size += b.len();
            if size > KEEP {
                return Ok(out);
            }
            out.push((f, b));
        }
    }
}

unsafe fn set(format: u32, b: &[u8]) -> bool {
    let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, b.len().max(1)) else { return false };
    let p = GlobalLock(h) as *mut u8;
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        let _ = GlobalUnlock(h);
        if SetClipboardData(format, HANDLE(h.0)).is_ok() {
            return true; // дальше память принадлежит Windows
        }
    }
    let _ = GlobalFree(h);
    false
}

/// passing — содержимое на мгновение: в журнал буфера (Win+V) и в облако ему не нужно.
fn write(all: &[(u32, Vec<u8>)], passing: bool) -> Res<()> {
    let _c = Clip::open()?;
    unsafe {
        EmptyClipboard().map_err(|_| "Буфер обмена не ответил.")?;
        let mut ok = all.is_empty();
        for (f, b) in all {
            ok |= set(*f, b);
        }
        if passing && !all.is_empty() {
            for name in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
                set(RegisterClipboardFormatW(name), &0u32.to_le_bytes());
            }
        }
        if ok { Ok(()) } else { Err("Буфер обмена не принял текст.".into()) }
    }
}
fn wide(t: &str) -> Vec<u8> {
    t.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}
fn read() -> Option<String> {
    let _c = Clip::open().ok()?;
    let b = unsafe { bytes(UNICODE) }?;
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&w).replace("\r\n", "\n"))
}

pub fn clipboard() -> Option<String> {
    read()
}
pub fn copy(t: &str) -> Res<()> {
    write(&[(UNICODE, wide(t))], false)
}

fn chord(a: &str, b: &str) -> Res<()> {
    let (a, b) = (code(a).unwrap_or(0), code(b).unwrap_or(0));
    let all: Vec<INPUT> = vec![key(a, false), key(b, false), key(b, true), key(a, true)];
    send(&all)
}

/// Скопировать выделенное, вернув прежнее содержимое буфера.
fn copied() -> Res<String> {
    let was = save()?;
    let before = unsafe { GetClipboardSequenceNumber() };
    chord("ctrl", "c")?;
    let end = Instant::now() + Duration::from_millis(900);
    while Instant::now() < end && unsafe { GetClipboardSequenceNumber() } == before {
        std::thread::sleep(Duration::from_millis(15));
    }
    if unsafe { GetClipboardSequenceNumber() } == before {
        return Ok(String::new()); // ничего не выделено
    }
    std::thread::sleep(Duration::from_millis(40)); // программа дописывает остальные форматы
    let t = read().unwrap_or_default();
    write(&was, true)?;
    Ok(t)
}

pub fn selection(uia: &super::uia::Uia, h: HWND, terminal: bool) -> Res<Picked> {
    reachable(h)?;
    focus(h)?;
    let seen = uia.selected().unwrap_or_else(|e| {
        log::info!("выделенное не прочиталось напрямую: {e}");
        (String::new(), None)
    });
    let (mut t, editable) = seen;
    if t.trim().is_empty() {
        if terminal {
            return Err("Из командной строки выделенное не беру: Ctrl+C прервал бы её работу.".into());
        }
        t = copied()?;
    }
    Ok(Picked { text: t.replace("\r\n", "\n").replace('\r', "\n"), editable: editable.unwrap_or(false), window: h.0 as isize })
}

pub fn paste(t: &str) -> Res<()> {
    let was = save()?;
    write(&[(UNICODE, wide(t))], true)?;
    let r = chord("ctrl", "v");
    // Программа читает буфер не сразу: раньше времени вернули бы ей прежнее содержимое.
    std::thread::sleep(Duration::from_millis(600));
    write(&was, true)?;
    r
}

/// Окно, как оно видно на экране, вместе с открытыми поверх него диалогами.
pub fn picture(h: HWND) -> Res<Shot> {
    let bad = "Снимок окна не получился.";
    unsafe {
        if IsIconic(h).as_bool() {
            return Err("Окно свёрнуто.".into());
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, 16).is_err() {
            GetWindowRect(h, &mut r).map_err(|_| bad)?;
        }
        let (x0, y0) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (x1, y1) = (x0 + GetSystemMetrics(SM_CXVIRTUALSCREEN), y0 + GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let (left, top) = (r.left.max(x0), r.top.max(y0));
        let (w, hh) = (r.right.min(x1) - left, r.bottom.min(y1) - top);
        if w < 8 || hh < 8 {
            return Err(bad.into());
        }
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, hh);
        let old = SelectObject(mem, bmp);
        let ok = BitBlt(mem, 0, 0, w, hh, screen, left, top, SRCCOPY | CAPTUREBLT).is_ok();
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -hh, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * hh * 4) as usize];
        SelectObject(mem, old);
        let lines = GetDIBits(mem, bmp, 0, hh as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if !ok || lines == 0 {
            return Err(bad.into());
        }
        let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        // Защищённое видео и экран блокировки отдают сплошной чёрный цвет.
        if rgb.iter().all(|v| *v < 3) {
            return Err("Это окно не даёт себя снять.".into());
        }
        Ok(Shot { width: w as u32, height: hh as u32, rgb })
    }
}

fn speakers() -> windows::core::Result<IAudioEndpointVolume> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        e.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)
    }
}
/// Ровно на столько процентов, сразу и без окна громкости. Клавиши шагают по 2 % и срабатывают не сразу.
pub fn volume(op: &str, value: u32) -> windows::core::Result<()> {
    let s = speakers()?;
    let step = if value == 0 { 10 } else { value } as f32 / 100.0;
    unsafe {
        let to = |v: f32| s.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
        match op {
            "mute" => return s.SetMute(!s.GetMute()?.as_bool(), std::ptr::null()),
            "set" => to(value as f32 / 100.0)?,
            "up" => to(s.GetMasterVolumeLevelScalar()? + step)?,
            _ => return to(s.GetMasterVolumeLevelScalar()? - step),
        }
        // Просят громче, а звук выключен: включить.
        s.SetMute(false, std::ptr::null())
    }
}
pub fn level() -> Option<(u32, bool)> {
    let s = speakers().ok()?;
    unsafe { Some(((s.GetMasterVolumeLevelScalar().ok()? * 100.0).round() as u32, s.GetMute().ok()?.as_bool())) }
}

fn path_of(p: u32) -> String {
    let Some(h) = super::process(p) else { return String::new() };
    let (mut b, mut n) = ([0u16; 1024], 1024);
    match unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n) } {
        Ok(()) => String::from_utf16_lossy(&b[..n as usize]),
        Err(_) => String::new(),
    }
}

pub fn place(h: HWND) -> Option<Place> {
    let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(h, &mut p) }.ok()?;
    let (mut r, n) = (RECT::default(), p.rcNormalPosition);
    unsafe { GetWindowRect(h, &mut r) }.ok()?;
    let exe = path_of(pid(h));
    // Приложения Магазина живут внутри общего процесса: по его пути окно заново не открыть.
    let exe = if exe.to_lowercase().ends_with("applicationframehost.exe") { String::new() } else { exe };
    Some(Place { window: h.0 as isize, title: text(h), exe, raw: vec![p.showCmd as i32, n.left, n.top, n.right, n.bottom, r.left, r.top, r.right, r.bottom] })
}
pub fn put_back(p: &Place) -> Res<()> {
    let h = hwnd(p.window);
    let [show, l, t, r, b, rl, rt, rr, rb] = p.raw[..] else { return Err("Не помню, где стояло окно.".into()) };
    unsafe {
        if !IsWindow(h).as_bool() {
            return Err("Этого окна уже нет.".into());
        }
        let w = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, showCmd: show as u32, rcNormalPosition: RECT { left: l, top: t, right: r, bottom: b }, ..Default::default() };
        let placed = SetWindowPlacement(h, &w).is_ok();
        if !placed {
            let _ = ShowWindow(h, SHOW_WINDOW_CMD(show));
        }
        if show == SW_SHOWNORMAL.0 {
            // Прижатое к краю окно в «обычном месте» не числится: ставим туда, где его видели.
            SetWindowPos(h, None, rl, rt, rr - rl, rb - rt, SWP_NOZORDER | SWP_NOACTIVATE).map_err(|_| "Windows не дала вернуть окно.")?;
        }
    }
    let _ = focus(h);
    Ok(())
}

/// Программа, чьё окно закрывает весь монитор вместе с панелью задач.
pub fn game() -> Option<Game> {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_invalid() || pid(h) == std::process::id() || SHELL.contains(&super::class(h).as_str()) {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() {
            return None;
        }
        let s = m.rcMonitor;
        // Развёрнутое обычное окно оставляет место панели задач и имеет заголовок.
        let full = r.left <= s.left && r.top <= s.top && r.right >= s.right && r.bottom >= s.bottom;
        let framed = GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        let name = exe(h);
        if !full || framed || name.is_empty() || BROWSERS.contains(&name.as_str()) {
            return None;
        }
        Some(Game { pid: pid(h), name })
    }
}
pub fn running(p: u32) -> bool {
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, p) }) else { return false };
    let h = Handle(h);
    unsafe { WaitForSingleObject(h.0, 0) == WAIT_TIMEOUT }
}
