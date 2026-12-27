//! Настройки: %LOCALAPPDATA%\Assistant\settings.toml — тот же файл, что у Python-версии.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use toml_edit::{value, DocumentMut, Item, Table};

pub const DEFAULT: &str = r#"# Настройки «Киры». Всё это меняется в окне программы.

# Номер формата этого файла: по нему программа обновляет настройки прежних версий.
format = 3

# Имя, на которое откликается помощник.
name = "Кира"

[model]
# Адрес сервера модели. Пусто — найти самому: Strata, Magnitude, LM Studio или Ollama на этом компьютере.
url = ""
model = ""
# Модель Strata для обычных просьб. Пусто — любая загруженная.
easy = ""
# Модель для трудных задач: think — та же, но с размышлением; local:ФАЙЛ; strata:ИМЯ; claude-opus-5-6; off.
hard = "think"
# Своя модель для обычных просьб: on — работает, off — не используется, ask — предложить.
light = "ask"
# Её файл; пусто — Qwen3.5-4B в папке моделей.
light_file = ""
# Куда скачивать модели; пусто — папка, указанная для моделей в Strata.
light_dir = ""
# Ещё папки, где лежат файлы моделей.
folders = []
# Размер контекста для моделей, у которых он не выбран отдельно.
context = 16384
# Загружать модель Strata без вопроса.
autoload = false
# Модель по подписке: claude-haiku-5-5, claude-sonnet-5-6, claude-opus-5-6 — Claude, codex/ИМЯ — ChatGPT; пусто — не использовать.
cli = ""
# Сколько ChatGPT думает над обычной просьбой и над трудной: low, medium, high и другие, какие знает модель; пусто — medium.
cli_effort = ""
hard_effort = ""
# Fast: ChatGPT отвечает быстрее, но лимит подписки уходит примерно вдвое быстрее. Нет строки — для трудных задач включён, для обычных нет.
# cli_fast = false
# hard_fast = true
# Что выполняло команды до последней смены модели: по просьбе «верни прежнюю модель».
before = ""
# Поставщик по ключу для обычных просьб: openai, gemini, openrouter, … Ключи хранятся отдельно и зашифрованы.
api = ""
key_env = ""
# true разрешает адресу выше быть в интернете. На модели по подписке не влияет.
allow_remote = false

[voice]
microphone = ""
speak = true
# Голос: maria, anna, olga, elena — женские; maxim, pavel, andrei, ivan — мужские; f1 … f5 и dmitri — прежние.
voice = "maria"
# Голос для английских ответов: heart, bella, sarah, emma — женские; michael, fenrir, puck, george — мужские.
voice_en = "heart"
# На каком языке отвечать: auto — на каком обратились, ru, en.
lang = "auto"
# true — записывать в журнал слова просьб и ответов, чтобы разобраться в ошибке.
log_requests = false
speed = 1.0
# Сколько секунд после ответа можно говорить без имени.
follow_up_seconds = 8

[safety]
# Сколько секунд ждать «да». Без ответа действие не выполняется.
confirm_seconds = 20
# Останавливаться, если вы взяли мышь. Esc дважды и слово «отмена» работают всегда.
mouse_stops = true

[ui]
# Язык окна: ru или en.
lang = "ru"
theme = "auto"
# Кружок: top — поверх всех окон, auto — прячется при щелчке мимо, tray — только значок у часов.
orb = "top"
# Размер кружка: s, m, l.
orb_size = "m"
# Где стоит его середина на экране; пусто — справа внизу.
orb_at = []
# Текст ответа посередине экрана: auto — когда ответа не слышно, always — всегда, off — никогда.
caption = "auto"
# Где это окошко: top — вверху экрана, bottom — внизу, own — куда перетащили.
caption_at = "top"
# Куда перетащили: середина по ширине, верх и низ.
caption_spot = []
# Цвета текста и обложки, например решётка и ffffff; пусто — как у окна. Рядом — непрозрачность в процентах.
caption_ink = ""
caption_paper = ""
caption_ink_alpha = 100
caption_paper_alpha = 100

[extra]
# Включённые возможности: commands, reminders, game, memory, dictation, selection, files, sight, owner, undo.
on = []
# Папки с документами для вопросов по файлам.
documents = []
# Строгость узнавания голоса: s — мягко, m — обычно, l — строго.
owner_level = "m"
"#;

/// Настройка -> подпись и номер голоса внутри модели. Первые восемь — живые, с верными ударениями и интонацией.
pub const VOICES: [(&str, &str, i32); 14] = [
    ("maria", "Мария", 33), ("anna", "Анна", 18), ("olga", "Ольга", 53), ("elena", "Елена", 2),
    ("maxim", "Максим", 23), ("pavel", "Павел", 7), ("andrei", "Андрей", 12), ("ivan", "Иван", 25),
    ("f1", "Прежний женский 1", 0), ("f2", "Прежний женский 2", 1), ("f3", "Прежний женский 3", 2), ("f4", "Прежний женский 4", 3), ("f5", "Прежний женский 5", 4),
    ("dmitri", "Прежний мужской", 0),
];
pub fn man(voice: &str) -> bool {
    ["maxim", "pavel", "andrei", "ivan", "dmitri", "michael", "fenrir", "puck", "george"].contains(&voice)
}
/// Английские голоса: Kokoro. Последнее — британское ли произношение.
pub const VOICES_EN: [(&str, &str, i32, bool); 8] = [
    ("heart", "Heart", 3, false), ("bella", "Bella", 2, false), ("sarah", "Sarah", 9, false), ("emma", "Emma", 21, true),
    ("michael", "Michael", 16, false), ("fenrir", "Fenrir", 14, false), ("puck", "Puck", 18, false), ("george", "George", 26, true),
];
pub fn english(voice: &str) -> bool {
    VOICES_EN.iter().any(|v| v.0 == voice)
}
/// Голос из новой модели.
pub fn alive(voice: &str) -> bool {
    VOICES.iter().take(8).any(|v| v.0 == voice)
}

/// Прозрачнее этого текст ответа не бывает: иначе его не найти.
pub const INK_LEAST: f64 = 20.0;
/// Имя усилия: какие бывают, знает только сама модель, поэтому проверяем лишь вид.
pub fn effort(s: &str) -> String {
    Some(s).filter(|s| s.len() <= 16 && s.bytes().all(|b| b.is_ascii_lowercase())).unwrap_or_default().into()
}
/// Цвет «#1a2b3c»; другое не годится: строка попадает в оформление окошка.
pub fn color(s: &str) -> Option<String> {
    (s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())).then(|| s.to_lowercase())
}

/// Где показывать кружок и какого он размера.
pub const ORB: [&str; 3] = ["top", "auto", "tray"];
pub const ORB_SIZE: [&str; 3] = ["s", "m", "l"];

pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("ASSISTANT_HOME") {
        return p.into();
    }
    if cfg!(target_os = "macos") {
        return crate::files::home().join("Library/Application Support/Kira");
    }
    match std::env::var_os("LOCALAPPDATA") {
        Some(p) => PathBuf::from(p).join("Assistant"),
        None => std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| crate::files::home().join(".local/share")).join("kira"),
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Config {
    pub name: String,
    pub url: String,
    pub model: String,
    pub easy: String,
    pub hard: String,
    pub light: String,
    pub light_file: String,
    pub light_dir: String,
    pub folders: Vec<String>,
    pub context: u32,
    pub autoload: bool,
    /// модель для обычных просьб по подписке, Claude или codex/…; пусто — нет
    pub cli: String,
    /// усилие ChatGPT для обычных просьб и для трудных задач; пусто — обычное
    pub cli_effort: String,
    pub hard_effort: String,
    /// отвечать быстрее за счёт лимита; None — человек не выбирал
    pub cli_fast: Option<bool>,
    pub hard_fast: Option<bool>,
    /// поставщик в интернете для обычных просьб: openai, gemini, …; пусто — нет
    pub api: String,
    /// что выполняло команды до последней смены: local:файл, api:поставщик|модель, …
    pub before: String,
    pub key_env: String,
    pub allow_remote: bool,
    pub microphone: String,
    pub speak: bool,
    pub voice: String,
    pub voice_en: String,
    /// язык разговора: auto, ru, en
    pub talk_lang: String,
    /// язык окна: ru, en
    pub ui_lang: String,
    pub log_requests: bool,
    pub speed: f64,
    pub follow_up: f64,
    pub confirm_seconds: f64,
    pub mouse_stops: bool,
    pub theme: String,
    pub orb: String,
    pub orb_size: String,
    pub orb_at: Option<(i32, i32)>,
    /// когда показывать текст ответа поверх окон
    pub caption: String,
    pub caption_at: String,
    pub caption_spot: Option<(i32, i32, i32)>,
    /// цвета «#rrggbb» или пусто; непрозрачность в процентах
    pub caption_ink: String,
    pub caption_paper: String,
    pub caption_ink_alpha: u32,
    pub caption_paper_alpha: u32,
    /// включённые возможности
    pub extra: Vec<String>,
    /// от чего отказались: голосом больше не предлагать
    pub declined: Vec<String>,
    pub docs: Vec<String>,
    /// что человек разрешил отправлять в интернет без вопроса: files, selection, sight
    pub cloud: Vec<String>,
    pub owner_level: String,
    /// «Возможности» уже открывали
    pub toured: bool,
    #[serde(skip)]
    pub home: PathBuf,
}

/// Этот компьютер или домашняя сеть без шифрования: в интернет такие просьбы не выходят.
pub fn home_url(url: &str) -> bool {
    let host = url.strip_prefix("http://").and_then(|u| u.split('/').next()).unwrap_or("");
    let name = host.rsplit_once(':').map_or(host, |x| x.0);
    local_url(url) || name.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback() || ip.is_private())
}
/// Ведёт ли адрес на этот же компьютер.
pub fn local_url(url: &str) -> bool {
    let host = url.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |x| x.1);
    let name = if host.starts_with('[') { host.split(']').next().unwrap_or("").trim_start_matches('[') } else { host.split(':').next().unwrap_or("") };
    ["127.0.0.1", "localhost", "::1"].contains(&name)
}

impl Config {
    /// Библиотека речи не открывает файлы по пути с кириллицей (C:\Users\Иван).
    pub fn speech_home(&self) -> PathBuf {
        if !cfg!(windows) || self.home.to_string_lossy().is_ascii() {
            return self.home.clone();
        }
        PathBuf::from(std::env::var_os("PUBLIC").unwrap_or_else(|| r"C:\Users\Public".into())).join("Assistant")
    }
    pub fn is_local(&self) -> bool {
        self.url.is_empty() || local_url(&self.url)
    }
    /// Включена ли возможность.
    pub fn has(&self, id: &str) -> bool {
        self.extra.iter().any(|e| e == id)
    }
    pub fn she(&self) -> bool {
        !man(&self.voice)
    }
}

fn read(path: &Path) -> Result<DocumentMut, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Не читается файл настроек {}: {e}", path.display()))?;
    // Блокнот может сохранить файл с BOM.
    text.trim_start_matches('\u{feff}').parse().map_err(|e| format!("Ошибка в файле настроек {}: {e}", path.display()))
}

pub fn load(home: &Path) -> Result<Config, String> {
    std::fs::create_dir_all(home).map_err(|e| format!("Нет доступа к папке {}: {e}", home.display()))?;
    let path = home.join("settings.toml");
    if !path.exists() {
        std::fs::write(&path, DEFAULT).map_err(|e| format!("Не записывается {}: {e}", path.display()))?;
    }
    let doc = read(&path)?;
    let at = |sec: &str, key: &str| if sec.is_empty() { doc.get(key) } else { doc.get(sec).and_then(|t| t.get(key)) };
    let text = |sec: &str, key: &str| at(sec, key).and_then(Item::as_str).unwrap_or("").trim().to_string();
    let flag = |sec: &str, key: &str, d: bool| at(sec, key).and_then(Item::as_bool).unwrap_or(d);
    let num = |sec: &str, key: &str, d: f64, lo: f64, hi: f64| {
        at(sec, key).and_then(|v| v.as_float().or(v.as_integer().map(|i| i as f64))).unwrap_or(d).clamp(lo, hi)
    };
    let list = |sec: &str, key: &str| -> Vec<String> { at(sec, key).and_then(Item::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default() };
    let or = |s: String, d: &str| if s.is_empty() { d.to_string() } else { s };
    let one_of = |s: String, all: &[&str], d: &str| if all.contains(&s.as_str()) { s } else { d.to_string() };
    let url = text("model", "url").trim_end_matches('/').to_string();
    let voice = text("voice", "voice");
    let light = text("model", "light");
    let c = Config {
        name: or(text("", "name"), "Кира"),
        // До версии 0.2.0 этот адрес записывался по умолчанию, но приложение Strata работает на другом порту.
        url: if url == "http://127.0.0.1:8080/v1" { String::new() } else { url },
        model: text("model", "model"),
        easy: text("model", "easy"),
        hard: at("model", "hard").map_or("think".into(), |_| or(text("model", "hard"), "off")),
        light: if ["on", "off"].contains(&light.as_str()) { light } else { "ask".into() },
        light_file: text("model", "light_file"),
        light_dir: text("model", "light_dir"),
        folders: list("model", "folders"),
        context: num("model", "context", 16384.0, 2048.0, 1_048_576.0) as u32,
        autoload: flag("model", "autoload", false),
        cli: Some(text("model", "cli")).filter(|m| crate::cli::name(m).is_some()).unwrap_or_default(),
        cli_effort: effort(&text("model", "cli_effort")),
        hard_effort: effort(&text("model", "hard_effort")),
        cli_fast: at("model", "cli_fast").and_then(Item::as_bool),
        hard_fast: at("model", "hard_fast").and_then(Item::as_bool),
        api: Some(text("model", "api")).filter(|id| crate::cloud::provider(id).is_some()).unwrap_or_default(),
        before: text("model", "before"),
        key_env: text("model", "key_env"),
        allow_remote: flag("model", "allow_remote", false),
        microphone: text("voice", "microphone"),
        speak: flag("voice", "speak", true),
        voice: if VOICES.iter().any(|v| v.0 == voice) { voice } else { "maria".into() },
        voice_en: Some(text("voice", "voice_en")).filter(|v| english(v)).unwrap_or_else(|| "heart".into()),
        talk_lang: one_of(text("voice", "lang"), &crate::lang::TALK, "auto"),
        ui_lang: one_of(text("ui", "lang"), &crate::lang::UI, "ru"),
        log_requests: flag("voice", "log_requests", false),
        speed: num("voice", "speed", 1.0, 0.5, 2.0),
        follow_up: num("voice", "follow_up_seconds", 8.0, 0.0, 60.0),
        confirm_seconds: num("safety", "confirm_seconds", 20.0, 5.0, 120.0),
        mouse_stops: flag("safety", "mouse_stops", true),
        theme: or(text("ui", "theme"), "auto"),
        orb: one_of(text("ui", "orb"), &ORB, "top"),
        orb_size: one_of(text("ui", "orb_size"), &ORB_SIZE, "m"),
        orb_at: at("ui", "orb_at").and_then(Item::as_array).filter(|a| a.len() == 2).and_then(|a| Some((a.get(0)?.as_integer()? as i32, a.get(1)?.as_integer()? as i32))),
        caption: one_of(text("ui", "caption"), &crate::window::CAPTION, "auto"),
        caption_at: one_of(text("ui", "caption_at"), &crate::window::CAPTION_AT, "top"),
        caption_spot: at("ui", "caption_spot").and_then(Item::as_array).filter(|a| a.len() == 3).and_then(|a| Some((a.get(0)?.as_integer()? as i32, a.get(1)?.as_integer()? as i32, a.get(2)?.as_integer()? as i32))),
        caption_ink: color(&text("ui", "caption_ink")).unwrap_or_default(),
        caption_paper: color(&text("ui", "caption_paper")).unwrap_or_default(),
        caption_ink_alpha: num("ui", "caption_ink_alpha", 100.0, INK_LEAST, 100.0) as u32,
        caption_paper_alpha: num("ui", "caption_paper_alpha", 100.0, 0.0, 100.0) as u32,
        extra: list("extra", "on").into_iter().filter(|e| crate::extras::info(e).is_some()).collect(),
        declined: list("extra", "declined"),
        docs: list("extra", "documents"),
        cloud: list("extra", "cloud"),
        owner_level: one_of(text("extra", "owner_level"), &["s", "m", "l"], "m"),
        toured: flag("extra", "toured", false),
        home: home.into(),
    };
    if !c.is_local() && !c.allow_remote {
        return Err(format!("Адрес модели {} находится не на этом компьютере. Чтобы разрешить это, поставьте allow_remote = true в настройках.", c.url));
    }
    Ok(c)
}

static WRITING: Mutex<()> = Mutex::new(());

/// Поменять одну настройку, не трогая комментарии и остальные строки.
pub fn save(home: &Path, section: &str, key: &str, new: impl Into<toml_edit::Value>) -> Result<(), String> {
    let _one = WRITING.lock().unwrap();
    let path = home.join("settings.toml");
    let mut doc = read(&path)?;
    let table = if section.is_empty() {
        doc.as_table_mut()
    } else {
        doc.entry(section).or_insert(Item::Table(Table::new())).as_table_mut().ok_or("Раздел настроек испорчен")?
    };
    let mut item = value(new);
    if let (Some(old), Some(v)) = (table.get(key).and_then(Item::as_value), item.as_value_mut()) {
        *v.decor_mut() = old.decor().clone();
    }
    table.insert(key, item);
    let tmp = path.with_extension("tmp");
    crate::extras::store::write(&tmp, &path, doc.to_string().as_bytes()).map_err(|e| format!("Настройка не сохранилась: {e}"))
}
