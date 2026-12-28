//! Защита: разрешить, спросить или запретить — до выполнения любого действия.
//!
//! Правила собраны по OpenUltron (рискованные имена кнопок, Enter в полях сообщений, пароли) и Freefall (запрет печати
//! в терминал, имя элемента важнее мнения модели), дополнены русскими словами. Решает настоящее имя элемента на
//! экране, а не то, как его назвала модель.

use crate::actions::{Act, Action, Origin};
use crate::ru::{cut, is, norm};
use crate::rx;
use crate::system::Script;

fn risky(s: &str) -> bool {
    is(rx!(r"(?i)(?<!\w)(?:удал\w*|стереть|сотри\w*|очист\w*|отправ\w*|опублик\w*|оплат\w*|куп(?:ить|и)|покупк\w*|заказать|оформ\w*|перевести|перечисл\w*|перевод средств|установ\w*|деинсталл\w*|сброс\w*|форматир\w*|выйти|выход|заверш\w*|перезагруз\w*|выключ\w*|отключ\w*|разреш\w*|принять|приним\w*|соглас\w*|подтвер\w*|подпис\w*|заменить|перезаписать|запуст\w*|выполнить|снять задачу|не сохранять|ответить|поделиться|delete|remove|erase|format|uninstall|install|send|post|publish|submit|buy|pay|purchase|order|checkout|transfer|empty|reset|sign out|log ?out|shut ?down|restart|turn off|allow|grant|accept|agree|confirm|replace|overwrite|run|execute|end task|terminate|open anyway|keep anyway|don'?t save|reply|share|subscribe|unsubscribe|discard)(?!\w)"), s)
}
pub fn outbound(s: &str) -> bool {
    is(rx!(r"(?i)(?<!\w)(?:отправ\w*|опублик\w*|ответить|оплат\w*|send|post|publish|submit|reply|tweet|comment)(?!\w)"), s)
}
fn searchy(s: &str) -> bool {
    is(rx!(r"(?i)поиск|найти|искать|адрес|фильтр|search|address|find|filter|url|go to"), s)
}
fn secret_field(s: &str) -> bool {
    is(rx!(r"(?i)парол|пин-?код|cvv|cvc|номер карты|код из|password|passcode|\bpin\b|otp|card number"), s)
}
/// Имена, под которыми открывается командная строка или её аналог.
fn shell_name(s: &str) -> bool {
    is(rx!(r"(?i)powershell|(?<!\w)cmd(?!\w)|командн|терминал|terminal|(?<!\w)(?:wsl|bash|ubuntu|debian|regedit)(?!\w)|редактор реестра|registry|планировщик заданий|task scheduler|консоль|console"), s)
}
fn run_name(s: &str) -> bool {
    is(rx!(r"(?i)^(?:выполнить|run)$"), s)
}
fn address(s: &str) -> bool {
    is(rx!(r"(?i)адрес|address|url"), s)
}

const TERMINALS: [&str; 50] = [
    "gnome-terminal", "gnome-terminal-server", "org.gnome.terminal", "org.gnome.console", "kgx", "org.gnome.ptyxis", "ptyxis", "konsole", "org.kde.konsole", "xfce4-terminal", "mate-terminal", "lxterminal", "qterminal", "terminator", "tilix", "xterm", "uxterm", "urxvt", "st-256color", "foot", "yakuake", "guake", "tilda", "org.wezfurlong.wezterm", "com.mitchellh.ghostty", "terminology", "deepin-terminal",
    "terminal", "iterm2", "warp", "stable", "ghostty", "kitty", "hyper",
    "cmd", "powershell", "pwsh", "powershell_ise", "windowsterminal", "wt", "conhost", "openconsole", "wsl", "bash", "ubuntu",
    "putty", "mintty", "alacritty", "wezterm-gui", "regedit",
];
/// Поиск «Пуск» и похожие строки запускают всё, что в них напечатано.
const LAUNCHERS: [&str; 26] = [
    "gnome-shell", "plasmashell", "krunner", "ulauncher", "rofi", "albert", "synapse", "xfce4-appfinder", "gnome-system-monitor", "org.gnome.systemmonitor", "org.kde.plasma-systemmonitor",
    "spotlight", "raycast", "alfred",
    "taskmgr", "mmc", "searchhost", "searchapp", "searchui", "startmenuexperiencehost", "shellexperiencehost",
    "powerlauncher", "powertoys.powerlauncher", "flow.launcher", "everything", "listary",
];
/// Здесь Enter отправляет сообщение, даже если кнопки «Отправить» не видно.
const MESSENGERS: [&str; 36] = [
    "telegramdesktop", "telegram-desktop", "org.telegram.desktop", "signal-desktop", "teams-for-linux", "vesktop", "nheko", "fractal", "org.gnome.fractal", "dino", "gajim", "pidgin", "element-desktop", "viberpc",
    "messages", "microsoft teams", "zoom.us", "facetime",
    "discord", "slack", "ms-teams", "teams", "telegram", "whatsapp", "whatsapp.root", "viber", "signal", "skype", "zoom",
    "element", "vk", "max", "messenger", "wechat", "line", "ayugram",
];
const TEXT_KINDS: [&str; 3] = ["Edit", "Document", "ComboBox"];
const PRESSABLE: [&str; 10] = [
    "Button", "Hyperlink", "MenuItem", "TabItem", "ListItem", "CheckBox", "RadioButton", "TreeItem", "SplitButton", "DataItem",
];
/// Куда можно печатать «12+30=» без поля ввода: так работает калькулятор. Флажок «+» бы включил.
const CALC_KINDS: [&str; 6] = ["", "Button", "Window", "Pane", "Custom", "Group"];
/// Модели без вопроса можно только это. Alt+Н — «Не сохранять», Ctrl+D — удалить: запретить всё опасное списком
/// нельзя, поэтому список разрешающий.
const SAFE_KEYS: [&str; 34] = [
    "esc", "tab", "shift+tab", "up", "down", "left", "right", "pageup", "pagedown", "home", "end", "alt+tab", "alt+left",
    "alt+right", "win+d", "win+left", "win+right", "win+up", "win+down", "ctrl+a", "ctrl+c", "ctrl+f", "ctrl+l", "ctrl+t",
    "ctrl+tab", "ctrl+home", "ctrl+end", "ctrl+plus", "ctrl+minus", "ctrl+=", "ctrl+-", "ctrl+shift+tab", "shift+home", "shift+end",
];
const SAFE_SELECT: [&str; 4] = ["shift+up", "shift+down", "shift+left", "shift+right"];
/// Правка текста; вне поля ввода те же клавиши переносят и удаляют файлы.
const EDIT_KEYS: [&str; 6] = ["backspace", "ctrl+backspace", "ctrl+v", "ctrl+x", "ctrl+z", "ctrl+y"];
const EXECUTABLE: [&str; 54] = [
    ".desktop", ".run", ".appimage", ".deb", ".rpm", ".flatpakref", ".flatpak", ".snap",
    ".app", ".command", ".sh", ".pkg", ".dmg", ".workflow", ".terminal", ".scpt", ".tool",
    ".exe", ".msi", ".bat", ".cmd", ".ps1", ".vbs", ".vbe", ".js", ".jse", ".wsf", ".wsh", ".scr", ".com", ".pif", ".reg",
    ".lnk", ".url", ".hta", ".cpl", ".msc", ".jar", ".py", ".pyw", ".appx", ".msix", ".appinstaller", ".iso", ".img", ".chm",
    ".docm", ".xlsm", ".pptm", ".sct", ".inf", ".msp", ".application", ".settingcontent-ms",
];

/// Куда попадёт действие — это сообщает Windows, а не модель.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    /// имя процесса без .exe
    pub app: String,
    pub title: String,
    /// настоящее имя найденной кнопки, программы или файла
    pub target: String,
    pub target_kind: String,
    pub password: bool,
    pub focus_name: String,
    pub focus_kind: String,
    pub browser: bool,
    /// в окне видна кнопка вроде «Отправить»
    pub has_send: bool,
    /// системный диалог (#32770)
    pub dialog: bool,
    /// окно консоли, какая бы программа в нём ни работала
    pub console: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Allow,
    Confirm(String),
    /// retry — модель может поправиться сама: выбрать поле и повторить
    Deny { why: String, retry: bool },
}

fn deny(why: &str) -> Verdict {
    Verdict::Deny { why: why.into(), retry: false }
}
fn ask(what: String) -> Verdict {
    Verdict::Confirm(what)
}

pub fn canon_keys(keys: &str) -> String {
    let keys = keys.trim();
    let keys = match keys.strip_suffix("++") {
        Some(k) => format!("{k}+plus"), // «ctrl++»
        None => keys.to_string(),
    };
    let mods = ["ctrl", "shift", "alt", "win"];
    let mut parts: Vec<String> = vec![];
    for k in keys.split('+').map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()) {
        parts.push(match k.as_str() {
            "control" => "ctrl".into(),
            "del" => "delete".into(),
            "return" => "enter".into(),
            "escape" => "esc".into(),
            // Клавиши Mac: ядро говорит на языке Windows, слой macOS переводит обратно.
            "cmd" | "command" => "ctrl".into(),
            "option" => "alt".into(),
            _ => k,
        });
    }
    let mut out: Vec<String> = mods.iter().filter(|m| parts.iter().any(|p| p == *m)).map(|m| m.to_string()).collect();
    out.extend(parts.into_iter().filter(|p| !mods.contains(&p.as_str())));
    out.join("+")
}

/// Может ли Enter здесь что-то отправить: поле сообщения в браузере или рядом с «Отправить».
pub fn enter_sends(c: &Context) -> bool {
    if !["Edit", "Document", "Unknown"].contains(&c.focus_kind.as_str()) || searchy(&c.focus_name) {
        return false;
    }
    if c.focus_kind == "Document" && !c.focus_name.is_empty() && c.title.contains(&c.focus_name) {
        return false; // фокус на самой странице, а не в поле
    }
    c.focus_kind == "Unknown" || c.browser || c.has_send || MESSENGERS.contains(&c.app.as_str()) || c.app == "unigram"
}

/// Командная строка, в том числе встроенная: в VS Code поле называется «Terminal 1, powershell».
fn is_terminal(c: &Context) -> bool {
    c.console || TERMINALS.contains(&c.app.as_str()) || shell_name(&c.focus_name)
}

/// Место, где напечатанное запускается как программа: «Выполнить», поиск «Пуск», адрес Проводника.
fn is_launcher(c: &Context) -> bool {
    if LAUNCHERS.contains(&c.app.as_str()) || (c.app == "explorer" && (c.dialog || run_name(c.title.trim()))) {
        return true;
    }
    // Адресная строка есть и в окнах «Открыть»/«Сохранить» любой программы.
    (c.app == "explorer" || c.dialog) && address(&c.focus_name)
}

/// «setup.exe, 2 МБ, готово» — программа; ссылка «youtube.com» в браузере — нет.
fn executable(name: &str, browser: bool) -> bool {
    if is(rx!(r"(?i)\.(?:exe|msi|msix|appx|appinstaller|bat|cmd|ps1|vbs|scr|hta|reg|jar|lnk|iso|command|pkg|dmg|workflow|scpt)(?!\w)"), name) {
        return true;
    }
    let low = name.to_lowercase();
    let low = low.trim_end_matches([' ', '"', '»']);
    !browser && EXECUTABLE.iter().any(|e| low.ends_with(e))
}

/// В браузере фокус на странице, а не в поле: буквы сработают как горячие клавиши сайта.
fn on_page_itself(c: &Context) -> bool {
    c.browser && c.focus_kind == "Document" && (c.focus_name.is_empty() || c.title.contains(&c.focus_name))
}

/// Только печатные символы и перенос строки: табуляция увела бы фокус на другую кнопку.
pub fn printable(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\t', " ")
        .chars()
        .filter(|&c| c == '\n' || c == ' ' || !(c.is_control() || c.is_whitespace() || is_invisible(c)))
        .collect()
}

fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e000}'..='\u{f8ff}')
}

fn quoted(c: &str, n: usize) -> String {
    cut(c, n)
}

/// Части адреса: схема, пользователь, хост, порт годится, путь, есть ли параметры.
struct Url {
    scheme: String,
    user: bool,
    host: String,
    port_ok: bool,
    path: String,
    extra: bool,
}

fn split_url(url: &str) -> Url {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (net, tail) = rest.split_at(end);
    let (user, hostport) = match net.rsplit_once('@') {
        Some((_, h)) => (true, h),
        None => (false, net),
    };
    let (host, port_ok) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.is_empty() || p.parse::<u16>().is_ok_and(|p| p > 0)),
        None => (hostport, true),
    };
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let extra = tail[path_end..].trim_matches(['?', '#']).len() > 0;
    Url { scheme: scheme.to_lowercase(), user, host: host.to_lowercase(), port_ok, path: tail[..path_end].into(), extra }
}

/// Фокус на кнопке, в списке или на странице: буквы там — горячие клавиши, а не текст.
pub fn keys_only(c: &Context) -> bool {
    PRESSABLE.contains(&c.focus_kind.as_str()) || on_page_itself(c)
}

/// Программа, а не документ.
pub fn runs(path: &str) -> bool {
    executable(path, false)
}

/// «Выполнить», поиск «Пуск», адресная строка Проводника: напечатанное запускается.
pub fn launcher(c: &Context) -> bool {
    is_launcher(c)
}

/// Ctrl+C здесь прервёт работающую команду, а не скопирует.
pub fn terminal(c: &Context) -> bool {
    is_terminal(c)
}

pub fn with_scheme(url: &str) -> String {
    if url.contains("://") { url.into() } else { format!("https://{url}") }
}

fn judge_site(url: &str, model: bool) -> Verdict {
    let url = with_scheme(url);
    let u = split_url(&url);
    if !["http", "https"].contains(&u.scheme.as_str()) || !u.host.contains('.') || !u.port_ok || u.user || url.contains('\\') {
        return deny("Такие адреса я не открываю.");
    }
    // Текст со страницы мог подсказать модели адрес, который уносит данные в параметрах.
    let bare_ip = u.host.chars().all(|c| c.is_ascii_digit() || c == '.');
    if model && (bare_ip || u.extra || u.path.chars().count() > 60) {
        return ask(format!("открыть адрес {}", cut(&url, 100)));
    }
    Verdict::Allow
}

/// target для Open и Find — найденная программа или файл, для Click — элемент; их кладёт в Context исполнитель.
pub fn judge(a: &Action, c: &Context) -> Verdict {
    let model = a.by == Origin::Model;
    let title = quoted(&c.title, 40);
    let text_field = |k: &str| TEXT_KINDS.contains(&k);
    match &a.act {
        Act::Power(op) => match *op {
            "shutdown" => ask("выключить компьютер".into()),
            "restart" => ask("перезагрузить компьютер".into()),
            "sleep" => ask("усыпить компьютер".into()),
            _ => Verdict::Allow,
        },
        Act::Type(text) => {
            if c.password || secret_field(&c.focus_name) {
                return deny("Это поле для пароля или платёжных данных. Введите его сами.");
            }
            if model && is_launcher(c) {
                return deny("Здесь текст запускается как команда, поэтому сам я сюда не печатаю.");
            }
            if is_terminal(c) {
                return if model {
                    deny("В командную строку я по решению модели не печатаю.")
                } else {
                    ask(format!("напечатать в командной строке: {}", cut(text, 80)))
                };
            }
            if model && c.focus_kind == "Unknown" {
                return ask(format!("напечатать «{}»: не вижу, куда попадёт текст", cut(text, 60)));
            }
            let calc = CALC_KINDS.contains(&c.focus_kind.as_str()) && is(rx!(r"^[\d+\-*/=.,%()]+$"), text) && !text.ends_with('\n');
            if model && (!text_field(&c.focus_kind) || on_page_itself(c)) && !calc {
                // Вне поля ввода буква — это клавиша: «д» в диалоге нажимает «Да», пробел — кнопку в фокусе.
                return Verdict::Deny { why: "Курсор не в поле ввода. Сначала нужно нажать на поле.".into(), retry: true };
            }
            if text.contains(char::is_whitespace) && PRESSABLE.contains(&c.focus_kind.as_str()) && risky(&norm(&c.focus_name)) {
                return ask(format!("нажать «{}»", cut(&c.focus_name, 60)));
            }
            if model && c.browser && address(&c.focus_name) {
                let t = text.trim();
                if is(rx!(r"(?i)^[a-z][a-z0-9+.-]*:(?!\s)"), t) && !is(rx!(r"(?i)^https?://"), t) {
                    return deny("Такие адреса я не открываю.");
                }
                if is(rx!(r"^\S+\.\S+$"), t) {
                    return judge_site(t, true);
                }
            }
            if text.contains('\n') && enter_sends(c) {
                return ask("напечатать текст с переносами строк: он может отправиться".into());
            }
            Verdict::Allow
        }
        Act::Press(keys) => {
            let keys = canon_keys(keys);
            let k = keys.as_str();
            if model && ["win", "win+r", "win+x", "win+s", "win+q", "ctrl+esc", "ctrl+shift+esc"].contains(&k) {
                return deny("Это окно запуска программ, модели туда нельзя.");
            }
            if model && k != "esc" && is_launcher(c) {
                return deny("Здесь клавиши могут запустить программу, поэтому сам я их не нажимаю.");
            }
            if model && k != "esc" && is_terminal(c) {
                return ask(format!("нажать {k} в командной строке"));
            }
            if k == "space" || k.ends_with("enter") {
                if is_terminal(c) {
                    return ask(format!("нажать {k} в командной строке"));
                }
                if k.ends_with("enter") && enter_sends(c) && (model || k != "shift+enter") {
                    return ask(format!("нажать {k} в «{title}»: сообщение может отправиться"));
                }
                if !["Edit", "Document"].contains(&c.focus_kind.as_str()) && (risky(&norm(&c.focus_name)) || executable(&c.focus_name, c.browser)) {
                    return ask(format!("нажать «{}»", cut(&c.focus_name, 60)));
                }
                // Enter в диалоге жмёт кнопку по умолчанию, в Проводнике — запускает выделенный файл.
                if model && (c.dialog || c.app == "explorer" || !["enter", "space"].contains(&k)) {
                    return ask(format!("нажать {k} в «{title}»"));
                }
                return Verdict::Allow;
            }
            if model {
                // в редакторе кода F5 запускает программу
                let f5 = k == "f5" && (c.browser || c.app == "explorer");
                let safe = SAFE_KEYS.contains(&k) || SAFE_SELECT.contains(&k);
                if f5 || safe || (EDIT_KEYS.contains(&k) && text_field(&c.focus_kind)) {
                    return Verdict::Allow;
                }
                return ask(format!("нажать {k} в «{title}»"));
            }
            if k.contains("delete") { ask(format!("нажать {k} в «{title}»")) } else { Verdict::Allow }
        }
        Act::Click { double, right, .. } => {
            if !text_field(&c.target_kind) && risky(&norm(&c.target)) {
                return ask(format!("нажать «{}» в «{title}»", cut(&c.target, 60)));
            }
            if executable(&c.target, c.browser) || (model && (*double || *right) && c.app == "explorer") {
                return ask(format!("открыть «{}»", cut(&c.target, 60)));
            }
            Verdict::Allow
        }
        Act::Window(op) => {
            if *op == "close" && model { ask(format!("закрыть «{title}»")) } else { Verdict::Allow }
        }
        Act::Open { name, .. } => {
            if model && run_name(&norm(&c.target)) {
                return deny("Это окно запуска команд, модели туда нельзя.");
            }
            if risky(&norm(&c.target)) {
                return ask(format!("запустить «{}»", cut(&c.target, 60)));
            }
            if model && shell_name(&format!("{name} {}", c.target)) {
                return ask(format!("открыть «{}»", cut(&c.target, 60)));
            }
            Verdict::Allow
        }
        Act::Find { open, .. } => {
            let file = c.target.rsplit(['/', '\\']).next().unwrap_or("");
            let ext = file.rfind('.').filter(|&i| i > 0).map(|i| file[i..].to_lowercase()).unwrap_or_default();
            if *open && EXECUTABLE.contains(&ext.as_str()) { ask(format!("запустить файл {file}")) } else { Verdict::Allow }
        }
        Act::Site(url) => judge_site(url, model),
        // Программа сама спросит о несохранённом, но вкладки и заполненные формы браузер забудет молча.
        Act::Close { .. } => if model && is(rx!(r"(?i)chrome|edge|firefox|opera|brave|vivaldi|browser|браузер|safari"), &c.target) { ask(format!("закрыть «{}»", cut(&c.target, 40))) } else { Verdict::Allow },
        Act::Set { what, value } => crate::system::danger(what, value).map_or(Verdict::Allow, |d| ask(d.into())),
        Act::Run { about, script, admin } => match crate::system::judge_here(script, *admin) {
            Script::Read => Verdict::Allow,
            Script::Never(why) => Verdict::Deny { why: why.into(), retry: true },
            Script::Change(why) => {
                // Что команда делает на самом деле, решают её слова, а не пояснение модели; сама она видна рядом с вопросом.
                let what = if about.is_empty() { "без описания".to_string() } else { cut(about, 120).trim_end_matches(['.', '?', '!']).to_string() };
                ask(if why.is_empty() { format!("выполнить команду, она на экране: {what}") } else { format!("осторожно: {}. Выполнить: {what}", why.join(", ")) })
            }
        },
        _ => Verdict::Allow,
    }
}
