//! Программы Mac: из папок «Программы», с русскими названиями, как их видит человек.

use kira_core::ru::{norm, similar};
use kira_core::screen::App;
use objc2_foundation::{NSFileManager, NSString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// То, чего нет среди программ или что говорят иначе.
const SPECIAL: [(&str, &str); 24] = [
    ("проводник", "/System/Library/CoreServices/Finder.app"), ("файндер", "/System/Library/CoreServices/Finder.app"), ("мой компьютер", "/"), ("этот компьютер", "/"), ("загрузки", "~/Downloads"), ("документы", "~/Documents"),
    ("мои документы", "~/Documents"), ("рабочий стол", "~/Desktop"), ("изображения", "~/Pictures"), ("картинки", "~/Pictures"), ("видео", "~/Movies"), ("музыку", "/System/Applications/Music.app"), ("корзину", "~/.Trash"), ("корзина", "~/.Trash"),
    ("настройки", "x-apple.systempreferences:"), ("параметры", "x-apple.systempreferences:"), ("настройки звука", "x-apple.systempreferences:com.apple.Sound-Settings.extension"), ("настройки экрана", "x-apple.systempreferences:com.apple.Displays-Settings.extension"),
    ("настройки сети", "x-apple.systempreferences:com.apple.Network-Settings.extension"), ("настройки вайфай", "x-apple.systempreferences:com.apple.wifi-settings-extension"), ("настройки блютуз", "x-apple.systempreferences:com.apple.BluetoothSettings"),
    ("настройки bluetooth", "x-apple.systempreferences:com.apple.BluetoothSettings"), ("диспетчер задач", "/System/Applications/Utilities/Activity Monitor.app"), ("программы", "/Applications"),
];
const ALIASES: [(&str, &str); 33] = [
    ("хром", "google chrome"), ("гугл хром", "google chrome"), ("гугл", "google chrome"), ("браузер", "safari"), ("сафари", "safari"), ("ворд", "microsoft word"), ("эксель", "microsoft excel"), ("телега", "telegram"), ("телеграм", "telegram"),
    ("ватсап", "whatsapp"), ("вотсап", "whatsapp"), ("дискорд", "discord"), ("стим", "steam"), ("спотифай", "spotify"), ("калькулятор", "calculator"), ("блокнот", "textedit"), ("заметки", "notes"), ("фотошоп", "adobe photoshop"),
    ("вс код", "visual studio code"), ("яндекс", "yandex"), ("почту", "mail"), ("почта", "mail"), ("камеру", "photo booth"), ("погоду", "weather"), ("часы", "clock"), ("календарь", "calendar"), ("магазин", "app store"), ("терминал", "terminal"),
    ("сообщения", "messages"), ("фейстайм", "facetime"), ("карты", "maps"), ("напоминания", "reminders"), ("страничку", "pages"),
];

#[derive(Clone)]
struct One {
    /// русское имя и имя файла
    names: [String; 2],
    path: PathBuf,
}
type List = Arc<(Mutex<Option<Vec<One>>>, Condvar)>;
pub struct Apps(List);

pub fn home(p: &str) -> String {
    match p.strip_prefix('~') {
        Some(rest) => format!("{}{rest}", std::env::var("HOME").unwrap_or_default()),
        None => p.into(),
    }
}

fn scan(dir: &Path, deep: usize, out: &mut Vec<One>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(stem) = name.strip_suffix(".app") {
            let shown = NSFileManager::defaultManager().displayNameAtPath(&NSString::from_str(&path.to_string_lossy())).to_string();
            out.push(One { names: [shown.trim_end_matches(".app").to_string(), stem.to_string()], path });
        } else if deep > 0 && path.is_dir() && !name.starts_with('.') {
            scan(&path, deep - 1, out);
        }
    }
}

impl Apps {
    pub fn load() -> Self {
        let cell: List = Default::default();
        let c = cell.clone();
        std::thread::spawn(move || {
            let mut list = vec![];
            for d in ["/Applications", "/System/Applications", "/System/Cryptexes/App/System/Applications", "~/Applications"] {
                scan(Path::new(&home(d)), 1, &mut list);
            }
            log::info!("программ: {}", list.len());
            *c.0.lock().unwrap() = Some(list);
            c.1.notify_all();
        });
        Apps(cell)
    }
    fn wait(&self, s: u64) -> Vec<One> {
        let g = self.0 .0.lock().unwrap();
        self.0 .1.wait_timeout_while(g, Duration::from_secs(s), |l| l.is_none()).unwrap().0.clone().unwrap_or_default()
    }
    pub fn count(&self) -> usize {
        self.wait(20).len()
    }
    pub fn find(&self, name: &str) -> Option<App> {
        let want = norm(name);
        if let Some(s) = SPECIAL.iter().find(|s| s.0 == want) {
            return Some(App { name: name.into(), launch: home(s.1), window: 0 });
        }
        let alias = ALIASES.iter().find(|a| a.0 == want).map(|a| a.1);
        let mut best: Option<(f64, One)> = None;
        for a in self.wait(15) {
            let s = a.names.iter().map(|n| similar(&want, n).max(alias.map_or(0.0, |x| similar(x, n)))).fold(0.0, f64::max);
            if best.as_ref().is_none_or(|b| s > b.0 || (s == b.0 && a.names[0].chars().count() < b.1.names[0].chars().count())) {
                best = Some((s, a));
            }
        }
        let (_, a) = best.filter(|b| b.0 >= 0.72)?;
        let path = a.path.to_string_lossy().into_owned();
        let window = super::windows().into_iter().find(|w| super::bundle(w.pid) == path).map_or(0, |w| w.id as isize);
        Some(App { name: a.names[0].clone(), launch: path, window })
    }
}
