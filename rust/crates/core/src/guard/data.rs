//! Какие сведения уходят нейросети. Помечается там, где собирается просьба; самого содержимого здесь нет — только вид и размер.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Tag {
    Command,
    History,
    System,
    Instructions,
    Memory,
    Os,
    Computer,
    User,
    Zone,
    Hardware,
    Programs,
    Window,
    Files,
    Paths,
    Results,
    Screenshot,
    Image,
    Voice,
    Selection,
    Clipboard,
    BrowserHistory,
    Tabs,
    Tools,
    Search,
}
/// Может ли Кира это отправить.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Can {
    /// такого кода в Кире нет
    Never,
    /// когда просьба этого требует
    Needed,
    /// добавляет чужая программа, и видеть этого мы не можем
    Unknown,
}
/// Имя для хранения, название для человека и может ли это уйти.
pub const ALL: [(Tag, &str, &str, Can); 24] = [
    (Tag::Command, "command", "Текст просьбы", Can::Needed),
    (Tag::History, "history", "История разговора", Can::Needed),
    (Tag::System, "system", "Правила для нейросети (системный промпт)", Can::Needed),
    (Tag::Tools, "tools", "Описание того, что Кира умеет", Can::Needed),
    (Tag::Instructions, "instructions", "Ваши указания: имя помощника и язык", Can::Needed),
    (Tag::Memory, "memory", "Память о вас", Can::Needed),
    (Tag::Window, "window", "Текст открытого окна", Can::Needed),
    (Tag::Programs, "programs", "Названия открытых окон, программ и играющей песни", Can::Needed),
    (Tag::Tabs, "tabs", "Заголовки вкладок браузера, видимые в окне", Can::Needed),
    (Tag::Results, "results", "Что уже сделано и чем закончилось", Can::Needed),
    (Tag::Selection, "selection", "Выделенный текст", Can::Needed),
    (Tag::Files, "files", "Отрывки ваших документов", Can::Needed),
    (Tag::Paths, "paths", "Названия файлов и папок", Can::Needed),
    (Tag::Screenshot, "screenshot", "Снимок экрана", Can::Needed),
    (Tag::Search, "search", "Поисковые запросы", Can::Needed),
    (Tag::Os, "os", "Операционная система", Can::Needed),
    (Tag::Image, "image", "Другие картинки", Can::Never),
    (Tag::Clipboard, "clipboard", "Буфер обмена", Can::Never),
    (Tag::Voice, "voice", "Запись микрофона", Can::Never),
    (Tag::Computer, "computer", "Имя компьютера", Can::Never),
    (Tag::User, "user", "Имя пользователя системы", Can::Never),
    (Tag::Zone, "zone", "Часовой пояс", Can::Never),
    (Tag::Hardware, "hardware", "Характеристики компьютера", Can::Never),
    (Tag::BrowserHistory, "browser_history", "История браузера", Can::Never),
];
/// Что может добавить от себя сама программа Claude Code.
const ALIEN: [Tag; 5] = [Tag::Os, Tag::Zone, Tag::User, Tag::Computer, Tag::Hardware];
pub fn can(conn: &str, t: Tag) -> Can {
    let c = ALL.iter().find(|x| x.0 == t).map_or(Can::Never, |x| x.3);
    if conn == "claude-plan" && ALIEN.contains(&t) { Can::Unknown } else { c }
}
pub fn id(t: Tag) -> &'static str {
    ALL.iter().find(|x| x.0 == t).map_or("", |x| x.1)
}
/// Метка с размером: вид и сколько байтов текста.
pub type Tagged = (Tag, u32);
pub fn of(t: Tag, text: &str) -> Tagged {
    (t, text.len() as u32)
}
