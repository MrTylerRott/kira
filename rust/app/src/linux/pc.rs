//! Управление Linux: проигрыватели по MPRIS, Wi-Fi, Bluetooth, тема, яркость, брандмауэр и системные команды.

use super::{app_name, clean, x, Desk};
use crate::shell::{wait, LONGEST};
use kira_core::screen::{Guard, Player, Res};
use kira_core::system::Ran;
use std::collections::HashMap;
use std::process::Command;
use zbus::blocking::Connection;
use zbus::zvariant::OwnedValue;

const BUS: &str = "org.mpris.MediaPlayer2.";
const AT: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

fn ask(program: &str, args: &[&str]) -> Option<String> {
    let mut c = Command::new(program);
    clean(&mut c);
    c.args(args);
    wait(c, 8, || false).ok().filter(|r| r.ok).map(|r| r.out)
}

fn prop(c: &Connection, who: &str, face: &str, name: &str) -> Option<OwnedValue> {
    c.call_method(Some(who), AT, Some("org.freedesktop.DBus.Properties"), "Get", &(face, name)).ok()?.body().deserialize().ok()
}
pub fn players() -> Option<Vec<Player>> {
    let go = || -> zbus::Result<Vec<Player>> {
        let c = Connection::session()?;
        let names: Vec<String> = c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &())?.body().deserialize()?;
        let mut out: Vec<(u8, Player)> = names.into_iter().filter(|n| n.starts_with(BUS)).map(|n| {
            let state = prop(&c, &n, PLAYER, "PlaybackStatus").and_then(|v| String::try_from(v).ok()).unwrap_or_default();
            let meta: HashMap<String, OwnedValue> = prop(&c, &n, PLAYER, "Metadata").and_then(|v| v.try_into().ok()).unwrap_or_default();
            let app = prop(&c, &n, "org.mpris.MediaPlayer2", "Identity").and_then(|v| String::try_from(v).ok()).unwrap_or_else(|| n[BUS.len()..].split('.').next().unwrap_or_default().into());
            let title = meta.get("xesam:title").and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok()).unwrap_or_default();
            let artist = meta.get("xesam:artist").and_then(|v| v.try_clone().ok()).and_then(|v| Vec::<String>::try_from(v).ok()).unwrap_or_default().join(", ");
            (match state.as_str() { "Playing" => 0, "Paused" => 1, _ => 2 }, Player { id: n, app, title, artist, playing: state == "Playing" })
        }).collect();
        out.sort_by_key(|p| p.0);
        Ok(out.into_iter().map(|p| p.1).collect())
    };
    go().map_err(|e| log::warn!("проигрыватели: {e}")).ok()
}
pub fn player(id: &str, op: &str) -> Res<()> {
    let what = match op { "pause" => "Pause", "play" => "Play", "next" => "Next", _ => "Previous" };
    Connection::session().and_then(|c| c.call_method(Some(id), AT, Some(PLAYER), what, &())).map(drop).map_err(|e| {
        log::warn!("музыка, {what}: {e}");
        "Программа с музыкой не послушалась.".into()
    })
}
pub fn programs() -> Vec<String> {
    let mut out: Vec<String> = vec![];
    if let Ok(x) = x() {
        for n in x.windows().iter().map(|w| app_name(&w.class, w.pid)).filter(|n| !n.is_empty()) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// Папка подсветки экрана ноутбука.
fn light() -> Option<(u32, u32)> {
    let d = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().next()?.path();
    let n = |f: &str| std::fs::read_to_string(d.join(f)).ok()?.trim().parse::<u32>().ok();
    Some((n("brightness")?, n("max_brightness").filter(|m| *m > 0)?))
}
fn wall() -> Option<&'static str> {
    ["ufw", "firewalld"].into_iter().find(|s| ask("systemctl", &["cat", s]).is_some())
}

pub fn state(what: &str) -> Res<String> {
    let word = |on: bool| if on { "on" } else { "off" }.to_string();
    match what {
        "wifi" => ask("nmcli", &["-t", "radio", "wifi"]).map(|s| word(s.contains("enabled"))).ok_or("Не вижу управления Wi-Fi: нужна программа nmcli.".into()),
        "bluetooth" => ask("bluetoothctl", &["show"]).filter(|s| s.contains("Powered")).map(|s| word(s.contains("Powered: yes"))).ok_or("На этом компьютере не видно Bluetooth.".into()),
        "airplane" => ask("nmcli", &["-t", "radio", "all"]).map(|s| word(!s.lines().last().unwrap_or("").split(':').any(|x| x == "enabled"))).ok_or("Не вижу управления сетью: нужна программа nmcli.".into()),
        "theme" => ask("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"]).map(|s| if s.contains("dark") { "dark" } else { "light" }.to_string()).ok_or("Эта оболочка не даёт сменить тему.".into()),
        "brightness" => light().map(|(n, m)| ((n * 100 + m / 2) / m).to_string()).ok_or("Этот экран не даёт программам менять яркость.".into()),
        // Включён ли ufw, без прав видно только по его настройке: служба работает и при выключенном.
        "firewall" => match wall() {
            Some("ufw") => std::fs::read_to_string("/etc/ufw/ufw.conf").map(|s| word(s.lines().any(|l| l.trim() == "ENABLED=yes"))).map_err(|_| "Не получилось узнать состояние брандмауэра.".into()),
            Some(s) => Ok(word(ask("systemctl", &["is-active", s]).is_some())),
            None => Err("Не вижу на этом компьютере брандмауэра.".into()),
        },
        "antivirus" => Err("В Linux нет встроенного антивируса с выключателем.".into()),
        _ => Err("Такого переключателя нет.".into()),
    }
}
pub fn set(d: &Desk, what: &str, value: &str) -> Res<()> {
    let on = value == "on";
    let no = |x: Option<String>| x.map(drop).ok_or("Система отказалась это сделать.".to_string());
    match what {
        "wifi" => no(ask("nmcli", &["radio", "wifi", value])),
        "airplane" => no(ask("nmcli", &["radio", "all", if on { "off" } else { "on" }])),
        "bluetooth" => no(ask("bluetoothctl", &["power", value])),
        "theme" => no(ask("gsettings", &["set", "org.gnome.desktop.interface", "color-scheme", if value == "dark" { "prefer-dark" } else { "default" }])),
        "brightness" => ask("brightnessctl", &["set", &format!("{value}%")]).map(drop).ok_or("Чтобы менять яркость, нужна программа brightnessctl.".into()),
        "firewall" => {
            let how = match (wall(), on) { (Some("ufw"), true) => "ufw --force enable", (Some("ufw"), false) => "ufw disable", (_, true) => "systemctl start firewalld", _ => "systemctl stop firewalld" };
            if run(d, how, true)?.ok { Ok(()) } else { Err("Система не дала изменить брандмауэр.".into()) }
        }
        w => state(w).map(drop),
    }
}

pub fn run(d: &Desk, script: &str, admin: bool) -> Res<Ran> {
    let halted = || d.guard_now().is_some_and(|g| g.tripped().is_some());
    // Пароль спрашивает сама система (polkit); Кира его не видит.
    let mut c = Command::new(if admin { "pkexec" } else { "/bin/sh" });
    clean(&mut c);
    c.args(if admin { vec!["/bin/sh", "-c", script] } else { vec!["-c", script] });
    let r = wait(c, LONGEST, halted)?;
    if admin && !r.ok && (r.out.contains("Request dismissed") || r.out.contains("Not authorized")) {
        return Err("Вы не дали системе разрешение, поэтому ничего не изменилось.".into());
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
