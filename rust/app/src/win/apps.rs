//! Программы из меню «Пуск», включая приложения из Магазина.

use super::{text, windows, NO_WINDOW};
use kira_core::ru::{norm, similar};
use kira_core::screen::App;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Имена, которых нет в меню «Пуск» или которые говорят иначе.
const SPECIAL: [(&str, &str); 27] = [
    ("проводник", "explorer.exe"), ("мой компьютер", "shell:MyComputerFolder"), ("этот компьютер", "shell:MyComputerFolder"), ("загрузки", "shell:Downloads"),
    ("документы", "shell:Personal"), ("мои документы", "shell:Personal"), ("рабочий стол", "shell:Desktop"), ("изображения", "shell:My Pictures"), ("картинки", "shell:My Pictures"),
    ("видео", "shell:My Video"), ("музыку", "shell:My Music"), ("корзину", "shell:RecycleBinFolder"), ("корзина", "shell:RecycleBinFolder"), ("параметры", "ms-settings:"),
    ("настройки", "ms-settings:"), ("настройки windows", "ms-settings:"), ("настройки звука", "ms-settings:sound"), ("настройки экрана", "ms-settings:display"),
    ("настройки сети", "ms-settings:network"), ("настройки wi-fi", "ms-settings:network-wifi"), ("настройки вайфай", "ms-settings:network-wifi"),
    ("настройки bluetooth", "ms-settings:bluetooth"), ("настройки блютуз", "ms-settings:bluetooth"), ("настройки микрофона", "ms-settings:privacy-microphone"),
    ("обновления windows", "ms-settings:windowsupdate"), ("диспетчер задач", "taskmgr.exe"), ("панель управления", "control.exe"),
];
const ALIASES: [(&str, &str); 31] = [
    ("хром", "google chrome"), ("гугл хром", "google chrome"), ("гугл", "google chrome"), ("браузер", "microsoft edge"), ("эдж", "microsoft edge"), ("ворд", "word"), ("эксель", "excel"),
    ("телега", "telegram"), ("телеграм", "telegram"), ("ватсап", "whatsapp"), ("вотсап", "whatsapp"), ("дискорд", "discord"), ("стим", "steam"), ("спотифай", "spotify"),
    ("калькулятор", "calculator"), ("блокнот", "notepad"), ("ножницы", "snipping tool"), ("фотошоп", "adobe photoshop"), ("вс код", "visual studio code"), ("яндекс", "яндекс браузер"),
    ("почту", "outlook"), ("почта", "outlook"), ("камеру", "camera"), ("погоду", "weather"), ("часы", "clock"), ("календарь", "calendar"), ("магазин", "microsoft store"),
    ("страта", "strata"), ("страту", "strata"), ("обс", "obs studio"), ("вэлэси", "vlc"),
];

type List = Arc<(Mutex<Option<Vec<(String, String)>>>, Condvar)>;
pub struct Apps(List);

impl Apps {
    pub fn load() -> Self {
        let cell: List = Default::default();
        let c = cell.clone();
        std::thread::spawn(move || {
            let list = start_menu();
            log::info!("программ в меню «Пуск»: {}", list.len());
            *c.0.lock().unwrap() = Some(list);
            c.1.notify_all();
        });
        Apps(cell)
    }
    fn wait(&self, s: u64) -> Vec<(String, String)> {
        let g = self.0 .0.lock().unwrap();
        self.0 .1.wait_timeout_while(g, Duration::from_secs(s), |l| l.is_none()).unwrap().0.clone().unwrap_or_default()
    }
    pub fn count(&self) -> usize {
        self.wait(60).len()
    }
    pub fn find(&self, name: &str) -> Option<App> {
        let want = norm(name);
        if let Some(s) = SPECIAL.iter().find(|s| s.0 == want) {
            return Some(App { name: name.into(), launch: s.1.into(), window: 0 });
        }
        // Страницы настроек, которые модель знает по именам: «ms-settings:display».
        let page = name.trim().to_lowercase();
        if kira_core::ru::is(&kira_core::ru::made(r"^ms-settings:[a-z-]*$"), &page) {
            return Some(App { name: "Параметры".into(), launch: page, window: 0 });
        }
        let alias = ALIASES.iter().find(|a| a.0 == want).map(|a| a.1);
        let list = self.wait(15);
        let mut best: Option<(f64, &(String, String))> = None;
        for a in &list {
            let s = similar(&want, &a.0).max(alias.map_or(0.0, |x| similar(x, &a.0)));
            if best.is_none_or(|b| s > b.0 || (s == b.0 && a.0.chars().count() < b.1 .0.chars().count())) {
                best = Some((s, a));
            }
        }
        let (_, (label, id)) = best.filter(|b| b.0 >= 0.72)?;
        Some(App { name: label.clone(), launch: format!("shell:AppsFolder\\{id}"), window: open_window(label) })
    }
}

/// Окно уже запущенной программы: её имя — весь заголовок или его конец после тире.
fn open_window(label: &str) -> isize {
    let want = norm(label);
    let hit = windows().into_iter().find(|h| {
        let t = text(*h);
        let tail = [" - ", " – ", " — "].iter().filter_map(|d| t.rfind(d).map(|i| i + d.len())).max().map_or("", |i| &t[i..]);
        // Spotify пишет в заголовке играющую песню, а не себя: тогда узнаём по имени файла.
        norm(&t) == want || (!tail.is_empty() && norm(tail) == want) || want.split(' ').next_back().is_some_and(|w| w.len() > 3 && super::exe(*h) == w)
    });
    hit.map_or(0, |h| h.0 as isize)
}

fn start_menu() -> Vec<(String, String)> {
    let script = "[Console]::OutputEncoding=[Text.Encoding]::UTF8;Get-StartApps | Select-Object Name,AppID | ConvertTo-Json -Compress";
    let Ok(o) = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script]).creation_flags(NO_WINDOW).output() else { return vec![] };
    let v: serde_json::Value = serde_json::from_str(String::from_utf8_lossy(&o.stdout).trim_start_matches('\u{feff}').trim()).unwrap_or_default();
    let rows = if v.is_object() { vec![v] } else { v.as_array().cloned().unwrap_or_default() };
    rows.iter().filter_map(|a| Some((a["Name"].as_str()?.to_string(), a["AppID"].as_str()?.to_string()))).collect()
}
