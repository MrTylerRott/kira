//! Программы Linux: по файлам .desktop, с русскими названиями, как в меню системы.

use super::x11::{x, Win};
use kira_core::files::home;
use kira_core::ru::{norm, similar};
use kira_core::screen::App;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Папки человека: как говорят и ключ в user-dirs.dirs.
const FOLDERS: [(&str, &str); 12] = [
    ("загрузки", "DOWNLOAD"), ("документы", "DOCUMENTS"), ("мои документы", "DOCUMENTS"), ("рабочий стол", "DESKTOP"), ("изображения", "PICTURES"), ("картинки", "PICTURES"), ("видео", "VIDEOS"),
    ("музыку", "MUSIC"), ("проводник", ""), ("файлы", ""), ("мой компьютер", ""), ("этот компьютер", ""),
];
/// Настройки: раздел в GNOME и в KDE.
const SETTINGS: [(&str, &str, &str); 10] = [
    ("настройки", "", ""), ("параметры", "", ""), ("панель управления", "", ""), ("настройки звука", "sound", "kcm_pulseaudio"), ("настройки экрана", "display", "kcm_kscreen"), ("настройки сети", "network", "kcm_networkmanagement"),
    ("настройки вайфай", "wifi", "kcm_networkmanagement"), ("настройки wi-fi", "wifi", "kcm_networkmanagement"), ("настройки блютуз", "bluetooth", "kcm_bluetooth"), ("настройки bluetooth", "bluetooth", "kcm_bluetooth"),
];
const ALIASES: [(&str, &str); 34] = [
    ("хром", "google chrome"), ("гугл хром", "google chrome"), ("гугл", "google chrome"), ("хромиум", "chromium"), ("файрфокс", "firefox"), ("ворд", "libreoffice writer"), ("эксель", "libreoffice calc"), ("телега", "telegram"), ("телеграм", "telegram"),
    ("ватсап", "whatsapp"), ("вотсап", "whatsapp"), ("дискорд", "discord"), ("стим", "steam"), ("спотифай", "spotify"), ("калькулятор", "calculator"), ("блокнот", "text editor"), ("блокнот", "gedit"), ("блокнот", "kate"), ("блокнот", "mousepad"),
    ("фотошоп", "gimp"), ("вс код", "visual studio code"), ("яндекс", "yandex browser"), ("почту", "thunderbird"), ("почта", "thunderbird"), ("камеру", "cheese"), ("погоду", "weather"), ("часы", "clocks"), ("календарь", "calendar"),
    ("магазин", "ubuntu software"), ("терминал", "terminal"), ("терминал", "konsole"), ("диспетчер задач", "system monitor"), ("обс", "obs studio"), ("вэлэси", "vlc"),
];

#[derive(Clone, Debug, Default)]
pub struct One {
    /// имя файла без .desktop
    id: String,
    names: Vec<String>,
    path: PathBuf,
    exec: String,
    terminal: bool,
    /// как система называет окна этой программы
    class: String,
    pub game: bool,
}
type List = Arc<(Mutex<Option<Vec<One>>>, Condvar)>;
pub struct Apps(List);

/// Раздел [Desktop Entry]; None — это не программа или показывать её не просят.
fn parse(path: &Path) -> Option<One> {
    let text = std::fs::read_to_string(path).ok()?;
    let (mut a, mut inside, mut plain, mut ours) = (One { path: path.into(), id: path.file_stem()?.to_string_lossy().into_owned(), ..Default::default() }, false, false, String::new());
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            inside = l == "[Desktop Entry]";
            continue;
        }
        let Some((k, v)) = l.split_once('=').filter(|_| inside) else { continue };
        let v = v.trim();
        match k.trim() {
            "Type" => plain = v == "Application",
            "Name" => a.names.push(v.into()),
            "Name[ru]" => ours = v.into(),
            "Exec" => a.exec = v.into(),
            "Terminal" => a.terminal = v == "true",
            "StartupWMClass" => a.class = v.to_lowercase(),
            "Categories" => a.game = v.split(';').any(|c| c == "Game"),
            "NoDisplay" | "Hidden" if v == "true" => return None,
            _ => {}
        }
    }
    if !ours.is_empty() {
        a.names.insert(0, ours);
    }
    (plain && !a.names.is_empty() && !a.exec.is_empty()).then_some(a)
}

fn scan(dir: &Path, deep: usize, seen: &mut HashSet<String>, out: &mut Vec<One>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        if path.is_dir() {
            if deep > 0 { scan(&path, deep - 1, seen, out) }
        } else if name.ends_with(".desktop") && seen.insert(name) {
            out.extend(parse(&path)); // первая папка главнее: так человек меняет системные ярлыки своими
        }
    }
}
fn places() -> Vec<PathBuf> {
    let mine = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"));
    let all = std::env::var("XDG_DATA_DIRS").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let more = [mine.join("flatpak/exports/share"), "/var/lib/flatpak/exports/share".into(), "/usr/local/share".into(), "/usr/share".into(), "/var/lib/snapd/desktop".into()];
    std::iter::once(mine).chain(all.split(':').map(PathBuf::from)).chain(more).map(|d| d.join("applications")).collect()
}

/// Папка человека: «Загрузки» могут зваться и лежать как угодно.
pub fn folder(key: &str) -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let said = text.lines().find_map(|l| l.trim().strip_prefix(&format!("XDG_{key}_DIR="))).map(|v| v.trim_matches('"').replace("$HOME", &home().to_string_lossy()));
    let plain = match key { "DOWNLOAD" => "Downloads", "DOCUMENTS" => "Documents", "DESKTOP" => "Desktop", "PICTURES" => "Pictures", "VIDEOS" => "Videos", "MUSIC" => "Music", _ => "" };
    said.map(PathBuf::from).unwrap_or_else(|| home().join(plain))
}
fn has(program: &str) -> bool {
    std::env::var_os("PATH").iter().flat_map(std::env::split_paths).any(|d| d.join(program).is_file())
}

/// Строка запуска -> слова. %f, %U и подобное — места для файлов, их не даём.
fn split(exec: &str) -> Vec<String> {
    let (mut out, mut now, mut quoted, mut any) = (vec![], String::new(), false, false);
    let mut all = exec.chars().peekable();
    while let Some(c) = all.next() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            '\\' if quoted => now.extend(all.next()),
            '%' => if let Some('%') = all.next() { now.push('%') },
            c if c.is_whitespace() && !quoted => {
                if any || !now.is_empty() { out.push(std::mem::take(&mut now)) }
                any = false;
            }
            c => now.push(c),
        }
    }
    if any || !now.is_empty() { out.push(now) }
    out
}

impl Apps {
    pub fn load() -> Self {
        let cell: List = Default::default();
        let c = cell.clone();
        std::thread::spawn(move || {
            let (mut list, mut seen) = (vec![], HashSet::new());
            for d in places() {
                scan(&d, 2, &mut seen, &mut list);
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
        let ready = |launch: String| Some(App { name: name.into(), launch, window: 0 });
        if let Some(f) = FOLDERS.iter().find(|f| f.0 == want) {
            return ready(if f.1.is_empty() { home() } else { folder(f.1) }.to_string_lossy().into_owned());
        }
        if want == "корзина" || want == "корзину" {
            return ready("trash:///".into());
        }
        let all = self.wait(15);
        if want == "браузер" {
            let said = Command::new("xdg-settings").args(["get", "default-web-browser"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
            if let Some(a) = all.iter().find(|a| !said.is_empty() && format!("{}.desktop", a.id) == said) {
                return Some(self.shown(a));
            }
        }
        if let Some(s) = SETTINGS.iter().find(|s| s.0 == want) {
            for (program, page) in [("gnome-control-center", s.1), ("systemsettings", s.2), ("systemsettings5", s.2), ("xfce4-settings-manager", ""), ("cinnamon-settings", ""), ("mate-control-center", "")] {
                if has(program) {
                    return ready(format!("cmd:{program} {page}").trim().into());
                }
            }
        }
        let other: Vec<&str> = ALIASES.iter().filter(|a| a.0 == want).map(|a| a.1).collect();
        let mut best: Option<(f64, &One)> = None;
        for a in &all {
            let s = a.names.iter().map(|n| other.iter().map(|x| similar(x, n)).fold(similar(&want, n), f64::max)).fold(0.0, f64::max);
            if best.is_none_or(|b| s > b.0 || (s == b.0 && a.names[0].chars().count() < b.1.names[0].chars().count())) {
                best = Some((s, a));
            }
        }
        best.filter(|b| b.0 >= 0.72).map(|(_, a)| self.shown(a))
    }
    fn shown(&self, a: &One) -> App {
        let window = x().ok().and_then(|x| x.windows().into_iter().find(|w| a.owns(&w.class))).map_or(0, |w| w.id as isize);
        App { name: a.names[0].clone(), launch: a.path.to_string_lossy().into_owned(), window }
    }
    /// Какой программе принадлежит окно.
    pub fn of(&self, w: &Win) -> Option<One> {
        self.wait(1).into_iter().find(|a| a.owns(&w.class))
    }
    /// Запустить по файлу .desktop. None — такой программы в меню нет.
    pub fn run(&self, path: &str) -> Option<Result<(), String>> {
        let a = self.wait(15).into_iter().find(|a| a.path.to_string_lossy() == path)?;
        let mut words = split(&a.exec);
        if a.terminal {
            let t = [("x-terminal-emulator", "-e"), ("gnome-terminal", "--"), ("konsole", "-e"), ("xterm", "-e")].into_iter().find(|t| has(t.0));
            let Some((t, key)) = t else { return Some(Err("Не удалось найти терминал, чтобы запустить эту программу.".into())) };
            words.splice(0..0, [t.to_string(), key.to_string()]);
        }
        Some(super::spawn(&words))
    }
}
impl One {
    pub fn path(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
    fn owns(&self, class: &str) -> bool {
        let id = self.id.to_lowercase();
        let program = split(&self.exec).into_iter().next().unwrap_or_default().rsplit('/').next().unwrap_or("").to_lowercase();
        !class.is_empty() && (self.class == class || id == class || id.rsplit('.').next() == Some(class) || (program == class && !["env", "flatpak", "snap", "sh", "bash", "python3"].contains(&program.as_str())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exec_line() {
        assert_eq!(split("env BAMF=1 /snap/bin/firefox %u"), ["env", "BAMF=1", "/snap/bin/firefox"]);
        assert_eq!(split(r#""/opt/My App/run" --name "a \"b\"" "" 100%% %F"#), ["/opt/My App/run", "--name", "a \"b\"", "", "100%"]);
    }
    #[test]
    fn desktop_file() {
        let d = std::env::temp_dir().join(format!("kira-desktop-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let put = |n: &str, t: &str| { let p = d.join(n); std::fs::write(&p, t).unwrap(); parse(&p) };
        let a = put("org.gnome.Calculator.desktop", "[Desktop Entry]\nType=Application\nName=Calculator\nName[ru]=Калькулятор\nExec=gnome-calculator\nCategories=GNOME;Utility;\n[Desktop Action x]\nName=New\nExec=bad\n").unwrap();
        assert_eq!((a.names, a.exec.as_str(), a.game), (vec!["Калькулятор".to_string(), "Calculator".into()], "gnome-calculator", false));
        assert!(put("hidden.desktop", "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n").is_none());
        assert!(put("link.desktop", "[Desktop Entry]\nType=Link\nName=X\nURL=x\n").is_none());
        let _ = std::fs::remove_dir_all(d);
    }
}
