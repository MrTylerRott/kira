//! Управление компьютером: проигрыватели, радио, тема, яркость, брандмауэр, антивирус и системные команды.
//!
//! Ничего не обходим: брандмауэр меняет сама Windows после своего вопроса о правах, а антивирус — её страница
//! «Безопасность Windows», где человек видит переключатель.

use super::{exe, hwnd, open, pid, process, text, windows, Desk, NO_WINDOW};
use kira_core::ru::{cut, is, made, norm};
use kira_core::screen::{Desktop, Player, Res};
use kira_core::system::Ran;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::os::windows::io::AsRawHandle;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status};
use windows::Win32::Devices::Display::{DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::System::Registry::*;
use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, TerminateJobObject};
use windows::Win32::System::Threading::{GetExitCodeProcess, TerminateProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Служба Windows может не ответить: ждём ограниченно, а застрявший поток бросаем.
fn bounded<T: Send + 'static>(seconds: u64, f: impl FnOnce() -> windows::core::Result<T> + Send + 'static) -> Res<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || drop(tx.send(f())));
    match rx.recv_timeout(Duration::from_secs(seconds)) {
        Ok(r) => r.map_err(|e| format!("Windows не ответила: {}", e.message())),
        Err(_) => Err("Windows не ответила вовремя.".into()),
    }
}

// -- проигрыватели ---------------------------------------------------------------------------------

/// Имя программы для человека: в списке Windows бывают «SpotifyAB.SpotifyMusic_…!Spotify» и «308046B0AF4A39CB».
fn plain(id: &str) -> String {
    let low = id.to_lowercase();
    let known = [("spotify", "Spotify"), ("msedge", "Edge"), ("microsoftedge", "Edge"), ("308046b0af4a39cb", "Firefox"), ("firefox", "Firefox"), ("yandexmusic", "Яндекс Музыка"), ("яндекс музыка", "Яндекс Музыка"), ("yandex", "Яндекс Браузер"), ("chrome", "Chrome"), ("opera", "Opera"), ("zunemusic", "Медиаплеер"), ("zunevideo", "Кино и ТВ"), ("applemusic", "Apple Music"), ("vlc", "VLC"), ("telegram", "Telegram")];
    if let Some(k) = known.iter().find(|k| low.contains(k.0)) {
        return k.1.into();
    }
    let tail = id.rsplit(['!', '\\']).next().unwrap_or(id);
    tail.trim_end_matches(".exe").to_string()
}

fn sessions() -> windows::core::Result<Vec<(Session, String, bool)>> {
    let m = Manager::RequestAsync()?.get()?;
    let first = m.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).map(|s| s.to_string()).unwrap_or_default();
    let mut out = vec![];
    for s in m.GetSessions()? {
        let id = s.SourceAppUserModelId()?.to_string();
        let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|p| p == Status::Playing);
        out.push((s, id, playing));
    }
    // Та, которую Windows считает главной, идёт первой: её и продолжаем.
    out.sort_by_key(|x| x.1 != first);
    Ok(out)
}

pub fn players() -> Option<Vec<Player>> {
    let r = bounded(3, || {
        Ok(sessions()?.into_iter().map(|(s, id, playing)| {
            let p = s.TryGetMediaPropertiesAsync().and_then(|a| a.get()).ok();
            let text = |f: fn(&windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties) -> windows::core::Result<HSTRING>| p.as_ref().and_then(|p| f(p).ok()).map(|t| t.to_string()).unwrap_or_default();
            Player { app: plain(&id), title: text(|p| p.Title()), artist: text(|p| p.Artist()), id, playing }
        }).collect::<Vec<_>>())
    });
    match r {
        Ok(p) => Some(p),
        Err(e) => {
            log::warn!("список проигрывателей не получен: {e}"); // Windows старше 1809 или её версия N
            None
        }
    }
}

pub fn player(id: &str, op: &str) -> Res<()> {
    let (want, op) = (id.to_string(), op.to_string());
    let done = bounded(5, move || {
        let mut all: Vec<_> = sessions()?.into_iter().filter(|s| s.1 == want).collect();
        all.sort_by_key(|s| !s.2);
        let Some((s, ..)) = all.first() else { return Ok(false) };
        match op.as_str() {
            "pause" => s.TryPauseAsync()?.get(),
            "play" => s.TryPlayAsync()?.get(),
            "next" => s.TrySkipNextAsync()?.get(),
            _ => s.TrySkipPreviousAsync()?.get(),
        }
    })?;
    if done { Ok(()) } else { Err(format!("{} не принял команду.", plain(id))) }
}

/// Программы с открытыми окнами: имена, а не заголовки — в заголовках бывает личное.
pub fn programs() -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for h in windows() {
        let name = match exe(h).as_str() {
            // Окна приложений Магазина: «отпуск.jpg - Фотографии». Имя — после последнего тире, до него бывает личное.
            "applicationframehost" => text(h).replace(['–', '—'], "-").rsplit(" - ").next().unwrap_or_default().trim_matches(['\u{200e}', '\u{200f}', ' ']).to_string(),
            "systemsettings" => "Параметры".into(),
            "explorer" => "Проводник".into(),
            e => e.to_string(),
        };
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

// -- переключатели -------------------------------------------------------------------------------------

fn radios(kind: Option<RadioKind>) -> Res<Vec<Radio>> {
    bounded(5, move || {
        let _ = Radio::RequestAccessAsync()?.get()?;
        let all: Vec<Radio> = Radio::GetRadiosAsync()?.get()?.into_iter().collect();
        Ok(all.into_iter().filter(|r| kind.is_none_or(|k| r.Kind().is_ok_and(|x| x == k))).collect())
    })
}
fn kind(what: &str) -> Option<RadioKind> {
    match what { "wifi" => Some(RadioKind::WiFi), "bluetooth" => Some(RadioKind::Bluetooth), _ => None }
}

fn number(root: HKEY, path: &str, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(root, &HSTRING::from(path), name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)) }.is_ok().then_some(v)
}

const LOOK: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

/// Короткая команда PowerShell, которая только смотрит.
fn ask(script: &str) -> Res<String> {
    let r = shell(&format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8;{script}"), false, 25, || false)?;
    Ok(r.1.trim_start_matches('\u{feff}').trim().to_string())
}

/// Мониторы, которые сами рассказывают о яркости и меняют её (DDC/CI).
fn monitors<T>(f: impl Fn(HANDLE) -> Option<T>) -> Vec<T> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<HMONITOR>)).push(m);
        TRUE
    }
    let (mut all, mut out): (Vec<HMONITOR>, Vec<T>) = (vec![], vec![]);
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut all as *mut _ as isize));
        for m in all {
            let mut n = 0;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut n).is_err() || n == 0 {
                continue;
            }
            let mut p = vec![PHYSICAL_MONITOR::default(); n as usize];
            if GetPhysicalMonitorsFromHMONITOR(m, &mut p).is_ok() {
                out.extend(p.iter().filter_map(|x| f(x.hPhysicalMonitor)));
                let _ = DestroyPhysicalMonitors(&p);
            }
        }
    }
    out
}
fn bright(h: HANDLE) -> Option<(u32, u32, u32)> {
    let (mut a, mut b, mut c) = (0, 0, 0);
    (unsafe { GetMonitorBrightness(h, &mut a, &mut b, &mut c) } != 0 && c > a).then_some((a, b, c))
}

const NO_LIGHT: &str = "Этот экран не даёт программам менять яркость. Её меняют кнопками на мониторе.";

pub fn state(what: &str) -> Res<String> {
    let word = |on: bool| if on { "on" } else { "off" }.to_string();
    match what {
        "wifi" | "bluetooth" => {
            let r = radios(kind(what))?;
            if r.is_empty() {
                return Err(if what == "wifi" { "На этом компьютере не видно адаптера Wi-Fi." } else { "На этом компьютере не видно адаптера Bluetooth." }.into());
            }
            Ok(word(r.iter().any(|r| r.State().is_ok_and(|s| s == RadioState::On))))
        }
        "airplane" => {
            let r = radios(None)?;
            if r.is_empty() {
                return Err("На этом компьютере нет беспроводных адаптеров.".into());
            }
            Ok(word(r.iter().all(|r| r.State().is_ok_and(|s| s != RadioState::On))))
        }
        "theme" => Ok(if number(HKEY_CURRENT_USER, LOOK, w!("AppsUseLightTheme")) == Some(0) { "dark" } else { "light" }.into()),
        "brightness" => {
            if let Some((a, b, c)) = monitors(bright).first() {
                return Ok((((b - a) * 100 + (c - a) / 2) / (c - a)).to_string());
            }
            let s = ask("(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness -ErrorAction SilentlyContinue | Select-Object -First 1).CurrentBrightness")?;
            if s.parse::<u32>().is_ok() { Ok(s) } else { Err(NO_LIGHT.into()) }
        }
        "firewall" => {
            let on: Vec<bool> = ["DomainProfile", "StandardProfile", "PublicProfile"].iter().filter_map(|p| number(HKEY_LOCAL_MACHINE, &format!("SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\{p}"), w!("EnableFirewall"))).map(|v| v != 0).collect();
            match (on.iter().any(|x| *x), on.iter().all(|x| *x)) {
                _ if on.is_empty() => Err("Не получилось узнать состояние брандмауэра.".into()),
                (_, true) => Ok("on".into()),
                (true, _) => Ok("part".into()),
                _ => Ok("off".into()),
            }
        }
        "antivirus" => {
            let s = ask("$d=(Get-MpComputerStatus -ErrorAction SilentlyContinue).RealTimeProtectionEnabled; $o=@(Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct -ErrorAction SilentlyContinue | Where-Object { $_.displayName -notmatch 'Defender' } | ForEach-Object { $_.displayName }); if ($d) { 'on' } elseif ($o.Count) { 'other:' + $o[0] } elseif ($null -eq $d) { 'none' } else { 'off' }")?;
            match s.as_str() {
                "on" | "off" => Ok(s),
                s if s.starts_with("other:") => Err(format!("Компьютер защищает {}. Его включают и выключают в его собственном окне.", cut(&s[6..], 60))),
                _ => Err("Не вижу на этом компьютере антивируса Windows.".into()),
            }
        }
        _ => Err("Такого переключателя нет.".into()),
    }
}

pub fn set(d: &Desk, what: &str, value: &str) -> Res<()> {
    let on = value == "on";
    match what {
        "wifi" | "bluetooth" | "airplane" => {
            // Режим полёта — это «все радио выключены».
            let to = if on != (what == "airplane") { RadioState::On } else { RadioState::Off };
            let all = radios(kind(what))?;
            bounded(8, move || {
                for r in all {
                    r.SetStateAsync(to)?.get()?;
                }
                Ok(())
            })
        }
        "theme" => {
            let v = u32::from(value == "light");
            for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
                if unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(LOOK), name, REG_DWORD.0, Some(&v as *const _ as *const _), 4) }.is_err() {
                    return Err("Windows не дала сменить тему.".into());
                }
            }
            // Открытые программы узнают о смене темы из этого сообщения.
            let what: Vec<u16> = "ImmersiveColorSet\0".encode_utf16().collect();
            unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 300, None) };
            Ok(())
        }
        "brightness" => {
            let n: u32 = value.parse().map_err(|_| "Не понял, какую яркость поставить.")?;
            let n = n.min(100);
            let done = monitors(|h| bright(h).map(|(a, _, c)| unsafe { SetMonitorBrightness(h, a + (c - a) * n / 100) } != 0));
            if done.contains(&true) {
                return Ok(());
            }
            ask(&format!("Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods -ErrorAction Stop | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{Timeout=[uint32]1;Brightness=[byte]{n}}} | Out-Null")).map(drop)
        }
        "firewall" => {
            let r = elevated(d, "netsh.exe", &format!("advfirewall set allprofiles state {}", if on { "on" } else { "off" }), 60)?;
            if r == 0 { Ok(()) } else { Err("Windows не дала изменить брандмауэр. Возможно, им управляет организация или другая программа защиты.".into()) }
        }
        "antivirus" => shield(d, on),
        _ => Err("Такого переключателя нет.".into()),
    }
}

/// Страница «Безопасность Windows»: щёлкаем её переключатель, а разрешение спрашивает сама Windows.
fn shield(d: &Desk, on: bool) -> Res<()> {
    const HAND: &str = "Открыта страница «Безопасность Windows», но нажать переключатель я не могу. Переключите «Защита в режиме реального времени» сами.";
    open("windowsdefender://threatsettings").map_err(|_| "Страница «Безопасность Windows» не открылась.".to_string())?;
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(400));
        let s = d.screen();
        let ours = windows().into_iter().any(|h| h == hwnd(s.window)) && is(&made(r"(?i)безопасность windows|windows security"), &s.title);
        let Some(e) = s.items.iter().find(|e| ours && e.on.is_some() && is(&made(r"реального времени|реальном времени|real-?\s?time protection"), &norm(&e.name))) else { continue };
        if e.on == Some(on) {
            return Ok(());
        }
        // Сначала сам переключатель: мыши может мешать другое окно. Пока Windows ждёт ответа человека, он не отвечает — это не отказ.
        let pressed = d.uia.toggle(s.window, &e.name);
        if pressed.is_ok() {
            return Ok(());
        }
        return d.click(&s, e, false, false).map_err(|w| {
            log::warn!("переключатель антивируса: {pressed:?}, мышь: {w}");
            HAND.to_string()
        });
    }
    log::warn!("переключатель антивируса не найден");
    Err(HAND.into())
}

// -- системные команды ---------------------------------------------------------------------------------

/// Дольше этого ни одна просьба не ждёт: установка программы — самое долгое.
const LONGEST: u64 = 300;

fn halted(d: &Desk) -> bool {
    d.guard_now().is_some_and(|g| kira_core::screen::Guard::tripped(&*g).is_some())
}

/// Запустить с правами администратора: Windows сама спросит человека. Вернёт код завершения.
fn elevated(d: &Desk, file: &str, args: &str, seconds: u64) -> Res<u32> {
    let (file, args) = (HSTRING::from(file), HSTRING::from(args));
    let mut i = SHELLEXECUTEINFOW { cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC, lpVerb: w!("runas"), lpFile: PCWSTR(file.as_ptr()), lpParameters: PCWSTR(args.as_ptr()), nShow: SW_HIDE.0, ..Default::default() };
    if let Err(e) = unsafe { ShellExecuteExW(&mut i) } {
        return Err(if e.code() == ERROR_CANCELLED.to_hresult() { "Вы не дали Windows разрешение, поэтому ничего не изменилось." } else { "Windows не запустила команду с правами администратора." }.into());
    }
    let p = super::Handle(i.hProcess);
    let end = Instant::now() + Duration::from_secs(seconds);
    while unsafe { WaitForSingleObject(p.0, 200) } == WAIT_TIMEOUT {
        if Instant::now() > end || halted(d) {
            let _ = unsafe { TerminateProcess(p.0, 1) }; // без прав администратора может и не выйти
            return Err(if halted(d) { "Остановился." } else { "Команда не закончилась вовремя." }.into());
        }
    }
    let mut code = 1;
    let _ = unsafe { GetExitCodeProcess(p.0, &mut code) };
    Ok(code)
}

/// PowerShell с пределом времени: удачно ли, вывод, ошибки. Прерываем его вместе со всем, что он запустил.
fn shell(full: &str, alone: bool, seconds: u64, halted: impl Fn() -> bool) -> Res<(bool, String, String)> {
    let mut c = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", full]).creation_flags(NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("PowerShell не запустился: {e}"))?;
    // Группа только для остановки: закрытие Киры не должно закрывать то, что человек попросил открыть.
    let group = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.ok().map(super::Handle);
    if let Some(g) = &group {
        let _ = unsafe { AssignProcessToJobObject(g.0, HANDLE(c.as_raw_handle())) };
    }
    type Said = (Arc<Mutex<Vec<u8>>>, Receiver<()>);
    fn read(r: Option<impl Read + Send + 'static>) -> Said {
        let (all, (tx, rx)) = (Arc::<Mutex<Vec<u8>>>::default(), channel());
        let a = all.clone();
        std::thread::spawn(move || {
            let mut b = [0u8; 8192];
            if let Some(mut r) = r {
                while let Ok(n @ 1..) = r.read(&mut b) {
                    let mut a = a.lock().unwrap();
                    if a.len() < 1 << 20 {
                        a.extend(&b[..n]);
                    }
                }
            }
            let _ = tx.send(());
        });
        (all, rx)
    }
    let (out, err) = (read(c.stdout.take()), read(c.stderr.take()));
    let end = Instant::now() + Duration::from_secs(seconds);
    let (mut look, mut shown) = (Instant::now() + Duration::from_secs(5), false);
    let ok = loop {
        // Команда открыла окно и ждёт, пока его закроют: установщик, Блокнот. Дальше дело за человеком, окно не трогаем.
        // Только если команда одна: иначе за окном осталось бы несделанное.
        if alone && Instant::now() > look {
            look = Instant::now() + Duration::from_secs(2);
            shown = group.as_ref().is_some_and(|g| windows().into_iter().any(|h| owned(h, g)));
        }
        match c.try_wait() {
            Ok(Some(s)) => break s.success(),
            _ if shown && !halted() => break true,
            _ if Instant::now() > end || halted() => {
                if let Some(g) = &group {
                    let _ = unsafe { TerminateJobObject(g.0, 1) };
                }
                let _ = c.kill();
                return Err(if halted() { "Остановился." } else { "Команда не закончилась вовремя, я её прервал." }.into());
            }
            _ => std::thread::sleep(Duration::from_millis(60)),
        }
    };
    // Открытая командой программа может держать вывод: её не ждём, берём уже сказанное.
    let text = |r: Said| {
        let _ = r.1.recv_timeout(Duration::from_millis(1200));
        let b = r.0.lock().unwrap();
        String::from_utf8_lossy(&b).into_owned()
    };
    let said = text(out);
    Ok((ok, if shown { format!("{said}\nКоманда открыла окно и ещё выполняется: дальше нужно в самом окне.") } else { said }, text(err)))
}

/// Открыто ли окно программой из этой группы.
fn owned(h: HWND, group: &super::Handle) -> bool {
    let Some(p) = process(pid(h)) else { return false };
    let mut yes = BOOL(0);
    unsafe { IsProcessInJob(p.0, group.0, &mut yes) }.is_ok() && yes.as_bool()
}

/// Текст внутри одинарных кавычек PowerShell. Типографские одинарные он тоже считает кавычками.
fn inner(s: &str) -> String {
    s.chars().flat_map(|c| std::iter::repeat_n(c, if matches!(c, '\'' | '‘' | '’' | '‚' | '‛') { 2 } else { 1 })).collect()
}

/// Программы с окном: PowerShell ждал бы, пока человек их закроет. Открываем и идём дальше.
fn opened(script: &str) -> String {
    const WINDOWS: [&str; 25] = ["notepad", "taskmgr", "msconfig", "control", "regedit", "calc", "mspaint", "explorer", "winver", "cleanmgr", "dxdiag", "charmap", "magnify", "osk", "snippingtool", "msinfo32", "resmon", "perfmon", "eventvwr", "wordpad", "mstsc", "optionalfeatures", "systempropertiesadvanced", "sndvol", "chrome"];
    // Полное имя: рядом в PATH бывает файл «notepad» без расширения (его кладёт Git), и Windows спрашивает, чем его открыть.
    let exe = |n: &str| if WINDOWS.contains(&n) { format!("{n}.exe") } else { n.to_string() };
    // «cmd /c start x» держит вывод, пока x открыт; Start-Process делает то же без ожидания.
    let start = made(r#"(?i)^\s*(?:cmd(?:\.exe)?\s+/c\s+)["']?start\s+(?:""\s+)?([\w.:\\-]+)["']?\s*$"#);
    if let Some(m) = kira_core::ru::caps(&start, script) {
        return format!("Start-Process '{}'", exe(&m[1].to_lowercase()));
    }
    let word = script.trim().split_whitespace().next().unwrap_or("");
    let first = word.to_lowercase();
    let name = first.trim_end_matches(".exe");
    if script.contains([';', '|', '&', '\n', '$', '(']) || !(WINDOWS.contains(&name) || first.ends_with(".msc") || first.ends_with(".cpl")) {
        return script.into();
    }
    let rest = inner(script.trim()[word.len()..].trim());
    let first = exe(name);
    if rest.is_empty() { format!("Start-Process {first}") } else { format!("Start-Process {first} -ArgumentList '{rest}'") }
}

pub fn run(d: &Desk, script: &str, admin: bool) -> Res<Ran> {
    let script = &opened(script);
    if admin {
        return run_admin(d, script);
    }
    // Комментарий в конце команды не должен съесть скобку.
    let (code, out, err) = shell(&format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'; & {{ {script}\n}} | Out-String -Width 220"), !script.trim().contains([';', '|', '\n']), LONGEST, || halted(d))?;
    let (out, err) = (out.trim().to_string(), cut(err.trim(), 500));
    // Часть ошибок PowerShell не считает неудачей: папка без доступа среди сотни других.
    let ok = code && (err.is_empty() || !out.is_empty());
    Ok(Ran { ok, out: [out, err].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n") })
}

fn run_admin(d: &Desk, script: &str) -> Res<Ran> {
    let file = kira_core::config::data_dir().join(format!("run-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let to = inner(&file.to_string_lossy());
    let full = format!("$ProgressPreference='SilentlyContinue'; $e=0; $LASTEXITCODE=0; try {{ $a=@(& {{ {script}\n}} 2>&1); $a | Out-String -Width 220 | Out-File -Encoding utf8 '{to}'; $n=@($a | Where-Object {{ $_ -isnot [Management.Automation.ErrorRecord] }}).Count; if ($LASTEXITCODE -or ($a.Count -gt 0 -and $n -eq 0)) {{ $e=1 }} }} catch {{ $_.Exception.Message | Out-File -Encoding utf8 '{to}'; $e=1 }}; exit $e");
    let r = elevated(d, "powershell.exe", &format!("-NoProfile -NonInteractive -WindowStyle Hidden -Command {}", quote(&full)), LONGEST);
    let out = std::fs::read(&file).map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').trim().to_string()).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    Ok(Ran { ok: r? == 0, out })
}

/// Один аргумент командной строки по правилам Windows: косые перед кавычкой удваиваются.
fn quote(s: &str) -> String {
    let (mut out, mut back) = (String::from("\""), 0);
    for c in s.chars() {
        match c {
            '\\' => back += 1,
            '"' => {
                out.push_str(&"\\".repeat(back * 2 + 1));
                back = 0;
                out.push('"');
                continue;
            }
            _ => {
                out.push_str(&"\\".repeat(back));
                back = 0;
            }
        }
        if c != '\\' {
            out.push(c);
        }
    }
    out + &"\\".repeat(back * 2) + "\""
}

/// Для проверки на стенде: что из этого работает на самом деле.
pub fn check(d: &Desk) -> Vec<String> {
    let mut out = vec![format!("проигрыватели: {:?}", players()), format!("программы: {:?}", programs())];
    for s in kira_core::system::SWITCHES {
        out.push(format!("{}: {:?}", s.0, state(s.0)));
    }
    out.push(format!("команда: {:?}", run(d, "Get-PSDrive C | Select-Object @{n='Свободно';e={[math]::Round($_.Free/1GB)}} # проверка \"кавычек\"", false)));
    let at = Instant::now();
    out.push(format!("{} {:.1} с", kira_core::load::tell(&kira_core::load::measure()), at.elapsed().as_secs_f64()));
    out.push(format!("ошибка: {:?}", run(d, "Get-Item C:\\нет-такого", false).map(|r| r.ok)));
    // Меняет настройки: только по прямой просьбе разработчика, на стенде.
    if std::env::var_os("KIRA_CHECK_SWITCHES").is_some() {
        let at = Instant::now();
        let r = run(d, kira_core::system::clock(), true);
        out.push(format!("часы: {r:?}, {:.1} с", at.elapsed().as_secs_f64()));
        // Та же команда при закрытом порте времени: успеха быть не должно.
        let silent = format!("New-NetFirewallRule -DisplayName KiraCheck -Direction Outbound -Protocol UDP -RemotePort 123 -Action Block | Out-Null; w32tm /query /source; try {{ {} }} finally {{ Remove-NetFirewallRule -DisplayName KiraCheck }}", kira_core::system::clock());
        out.push(format!("часы, сервер молчит: {:?}", run(d, &silent, true)));
        for (what, to) in [("theme", "dark"), ("theme", "light"), ("firewall", "off"), ("firewall", "on"), ("antivirus", "off"), ("antivirus", "on")] {
            let r = set(d, what, to);
            std::thread::sleep(Duration::from_millis(if what == "antivirus" { 5000 } else { 500 }));
            out.push(format!("{what} {to}: {r:?}, стало {:?}", state(what)));
        }
        out.push(format!("администратор: {:?}", run(d, "[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators'); \"два слова\"", true)));
        out.push(format!("администратор, ошибка: {:?}", run(d, "Get-Item C:\\нет-такого", true).map(|r| r.ok)));
        for s in ["notepad", "Start-Process notepad.exe", "cmd /c start notepad"] {
            let at = Instant::now();
            let r = run(d, s, false).map(|r| r.ok);
            out.push(format!("открыть окно «{s}»: {r:?}, ждали {:.1} с", at.elapsed().as_secs_f32()));
        }
        for p in players().unwrap_or_default() {
            for op in ["pause", "play", "pause"] {
                let r = player(&p.id, op);
                std::thread::sleep(Duration::from_millis(700));
                out.push(format!("{} {op}: {r:?}, играет: {:?}", p.app, players().unwrap_or_default().iter().find(|x| x.id == p.id).map(|x| x.playing)));
            }
        }
    }
    out
}
