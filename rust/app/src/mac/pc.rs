//! Управление Mac: Spotify и «Музыка», Wi-Fi, тема, брандмауэр и системные команды.

use super::{exe, windows, Desk};
use crate::shell::{ask, wait, LONGEST};
use kira_core::screen::{Guard, Player, Res};
use kira_core::system::Ran;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

/// Первый же вопрос к Spotify показывает окно «Кира хочет управлять…». Пока человек сам не попросил о музыке, не спрашиваем.
static ASKED: AtomicBool = AtomicBool::new(false);

fn say(line: &str) -> Option<String> {
    // Пока человек читает вопрос Mac о доступе, ответа нет: ждём с запасом.
    ask("osascript", &["-e", line], 45)
}
fn text(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Играющие программы, которые отвечают на вопросы. None — ни одна не запущена: про видео в браузере Mac не рассказывает.
pub fn players() -> Option<Vec<Player>> {
    let mut out = vec![];
    for app in ["Spotify", "Music"] {
        if ask("pgrep", &["-x", app], 3).is_none() {
            continue;
        }
        ASKED.store(true, Ordering::SeqCst);
        let r = say(&format!("tell application \"{app}\" to return (player state as string) & linefeed & (name of current track) & linefeed & (artist of current track)")).or_else(|| say(&format!("tell application \"{app}\" to return (player state as string)")))?;
        let mut l = r.lines();
        out.push(Player { id: app.into(), app: if app == "Music" { "Музыка".into() } else { app.into() }, playing: l.next() == Some("playing"), title: l.next().unwrap_or_default().into(), artist: l.next().unwrap_or_default().into() });
    }
    out.sort_by_key(|p| !p.playing);
    (!out.is_empty()).then_some(out)
}
pub fn heard() -> Option<Vec<Player>> {
    if ASKED.load(Ordering::SeqCst) { players() } else { None }
}
pub fn player(id: &str, op: &str) -> Res<()> {
    let word = match op { "pause" => "pause", "play" => "play", "next" => "next track", _ => "previous track" };
    say(&format!("tell application {} to {word}", text(id))).map(drop).ok_or_else(|| format!("{id} не послушался. Разрешите Кире управлять им: Системные настройки → Конфиденциальность и безопасность → Автоматизация."))
}
pub fn programs() -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for n in windows().iter().map(|w| exe(w.pid)).filter(|n| !n.is_empty()) {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// Порт Wi-Fi: обычно en0, но не всегда.
fn port() -> Option<String> {
    let all = ask("networksetup", &["-listallhardwareports"], 5)?;
    let at = all.find("Wi-Fi").or(all.find("AirPort"))?;
    all[at..].lines().find_map(|l| l.strip_prefix("Device: ")).map(|d| d.trim().to_string())
}
const WALL: &str = "/usr/libexec/ApplicationFirewall/socketfilterfw";

pub fn state(what: &str) -> Res<String> {
    let word = |on: bool| if on { "on" } else { "off" }.to_string();
    match what {
        "wifi" => {
            let p = port().ok_or("На этом Mac не видно Wi-Fi.")?;
            ask("networksetup", &["-getairportpower", &p], 5).map(|s| word(s.trim().ends_with("On"))).ok_or("Mac не ответил про Wi-Fi.".into())
        }
        "theme" => Ok(if ask("defaults", &["read", "-g", "AppleInterfaceStyle"], 5).is_some_and(|s| s.contains("Dark")) { "dark" } else { "light" }.into()),
        "firewall" => ask(WALL, &["--getglobalstate"], 5).map(|s| word(!s.contains("State = 0"))).ok_or("Mac не ответил про брандмауэр.".into()),
        "antivirus" => Err("Защита от вирусов встроена в macOS, отдельного выключателя у неё нет.".into()),
        "bluetooth" => Err("Mac не даёт программам переключать Bluetooth. Это делают в Пункте управления.".into()),
        "airplane" => Err("На Mac нет режима полёта. Могу выключить Wi-Fi.".into()),
        "brightness" => Err("Mac не даёт программам менять яркость. Её меняют клавишами или в Пункте управления.".into()),
        _ => Err("Такого переключателя нет.".into()),
    }
}
pub fn set(d: &Desk, what: &str, value: &str) -> Res<()> {
    let on = value == "on";
    match what {
        "wifi" => {
            let p = port().ok_or("На этом Mac не видно Wi-Fi.")?;
            ask("networksetup", &["-setairportpower", &p, value], 8).map(drop).ok_or("Mac не дал переключить Wi-Fi.".into())
        }
        "theme" => say(&format!("tell application \"System Events\" to tell appearance preferences to set dark mode to {}", value == "dark")).map(drop).ok_or("Mac не дал сменить тему. Разрешите Кире управлять System Events в разделе «Автоматизация».".into()),
        "firewall" => match run(d, &format!("{WALL} --setglobalstate {}", if on { "on" } else { "off" }), true)? {
            r if r.ok => Ok(()),
            _ => Err("Mac не дал изменить брандмауэр.".into()),
        },
        w => state(w).map(drop),
    }
}

pub fn run(d: &Desk, script: &str, admin: bool) -> Res<Ran> {
    let halted = || d.guard_now().is_some_and(|g| g.tripped().is_some());
    if !admin {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", script]);
        return wait(c, LONGEST, halted);
    }
    // Пароль спрашивает сам Mac; Кира его не видит.
    let mut c = Command::new("osascript");
    c.args(["-e", &format!("do shell script {} with administrator privileges", text(script))]);
    let r = wait(c, LONGEST, halted)?;
    if r.out.contains("-128") {
        return Err("Вы не дали Mac разрешение, поэтому ничего не изменилось.".into());
    }
    Ok(r)
}

pub fn check(d: &Desk) -> Vec<String> {
    let mut out = vec![format!("проигрыватели: {:?}", players()), format!("программы: {:?}", programs())];
    out.extend(kira_core::system::SWITCHES.iter().map(|s| format!("{}: {:?}", s.0, state(s.0))));
    out.push(kira_core::load::tell(&kira_core::load::measure()));
    out.push(format!("команда: {:?}", run(d, "df -h / | tail -1; echo \"два слова\"", false)));
    out
}
