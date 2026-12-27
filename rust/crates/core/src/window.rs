//! Собственное окно «Киры»: просьбы о нём и окошко с текстом ответа.
//!
//! Чужими окнами занимается `Desktop`, и своё он пропускает: иначе просьба, набранная в окне Киры, выполнялась бы в нём же.

use crate::ru::{caps, is, made, norm};
use crate::rx;
use std::time::{Duration, Instant};

/// Что сделать со своим окном или узнать о нём.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    Show,
    Hide,
    Minimize,
    Maximize,
    /// открыть раздел
    Page(&'static str),
    /// перед человеком ли оно
    Front,
    /// видно ли его вообще
    Seen,
}

/// Разделы: как их зовут в программе и как о них говорят.
const PAGES: [(&str, &str, &str); 11] = [
    ("kira", "Кира", r"разговор|главн\w+"),
    ("chat", "Чат с моделью", r"чат(?: с моделью)?"),
    ("extras", "Возможности", r"возможности"),
    ("models", "Модели", r"модели"),
    ("downloads", "Загрузки", r"загрузки"),
    ("monitor", "Монитор", r"монитор\w{0,2}"),
    ("guard", "AI Connection Guard", r"(?:ai )?connection guard|защит\w{1,2}(?: подключени\w)?|сетев\w+ активност\w"),
    ("settings", "Настройки", r"настройки"),
    ("help", "Помощь", r"помощь|справк\w|инструкци\w|подсказки"),
    ("update", "Обновление", r"обновлени\w"),
    ("donate", "Donations", r"donations?|донат\w{0,2}|пожертвовани\w"),
];
/// Просьба без «пожалуйста» и вводных слов.
pub fn bare(text: &str) -> String {
    let s = rx!(r"(?<!\w)пожалуйста(?!\w)").replace_all(&norm(text), " ").split_whitespace().collect::<Vec<_>>().join(" ");
    rx!(r"^(?:(?:а|ну|давай|можешь|ты можешь|теперь|больше)\s+)+").replace(&s, "").into_owned()
}
pub fn page_name(id: &str) -> Option<&'static str> {
    PAGES.iter().find(|p| p.0 == id).map(|p| p.1)
}

/// Имя помощника в любом падеже: «Кира», «Киру», «Киры».
pub fn called(name: &str) -> String {
    let stem = fancy_regex::escape(norm(name).trim_end_matches(['а', 'я', 'ы', 'и', 'у', 'ю', 'е'])).into_owned();
    // Окончания только из гласных: «Киров» — это город.
    format!(r"(?:(?:{stem}|кир)[аеиоуыюяйь]{{0,2}}|kira)")
}
const THING: &str = r"(?:окн\w*|окошк\w*|программ\w*|приложени\w*|интерфейс\w*)";

/// Это она сама: «Кира», «программу Кира», «своё окно». Так модель называет её, когда хочет открыть.
pub fn is_me(what: &str, name: &str) -> bool {
    let own = called(name);
    is(&made(&format!(r"^(?:{THING} )?{own}(?: {THING})?$|^(?:сво|тво)\w+ (?:собственн\w+ )?{THING}$|^себя$")), &norm(what))
}

/// Прямая просьба о своём окне. front — оно сейчас перед человеком, и сказано голосом: «сверни окно» тогда о нём.
pub fn asked(text: &str, name: &str, front: bool) -> Option<Own> {
    let s = bare(text);
    match s.as_str() {
        "покажись" | "откройся" | "появись" => return Some(Own::Show),
        "спрячься" | "скройся" | "закройся" | "свернись" => return Some(Own::Hide),
        _ => {}
    }
    let own = called(name);
    if let Some(m) = caps(rx!(r"^(открой|покажи|зайди в|перейди в|перейди на|переключись на) (?:(?:мне|свой|свои|твои|твой|свою) )?(?:(раздел|вкладку|страницу) )?(.+)$"), &s) {
        let mine = is(rx!(r"^(?:открой|покажи|зайди в|перейди в|перейди на|переключись на) (?:мне )?(?:сво|тво)\w+ "), &s);
        let tail = made(&format!(r" (?:(?:в|у) )?(?:{own}|себя|(?:сво|тво)\w+ {THING}|(?:в )?{THING} {own})$"));
        let (what, theirs) = (tail.replace(&m[3], "").into_owned(), is(&tail, &m[3]));
        // «Открой настройки» — это параметры Windows, пока не сказано, что её, или пока человек не смотрит на неё.
        if mine || theirs || front || m.get(2).is_some_and(|x| x.as_str() == "раздел") {
            if let Some(p) = PAGES.iter().find(|p| is(&made(&format!("^(?:{})$", p.2)), &what)) {
                return Some(Own::Page(p.0));
            }
        }
    }
    let (verb, rest) = s.split_once(' ')?;
    let (what, full) = rest.strip_suffix(" на весь экран").map_or((rest, false), |r| (r, true));
    if is_me(what, name) {
        return match verb {
            "разверни" | "раскрой" | "открой" | "покажи" if full => Some(Own::Maximize),
            "открой" | "покажи" | "разверни" | "раскрой" | "запусти" | "верни" | "выведи" => Some(Own::Show),
            "закрой" | "спрячь" | "скрой" | "убери" => Some(Own::Hide),
            "сверни" => Some(Own::Minimize),
            _ => None,
        };
    }
    None
}

/// Попросили очистить разговор с ней.
pub fn clear(text: &str) -> bool {
    is(rx!(r"^(?:очисти|сотри|почисти|обнули) (?:(?:весь|всю|наш|нашу|этот|свой|свою) )*(?:чат|разговор|диалог|переписку с тобой|историю (?:чата|разговора|диалога|переписки))(?: с тобой)?$|^(?:начни|начнем) (?:новый (?:чат|разговор|диалог)|(?:чат|разговор|диалог) (?:заново|сначала|с чистого листа))$"), &bare(text))
}

/// Как отвечать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// вслух или молча, текстом
    Aloud(bool),
    /// показывать ли текст ответа всегда
    Text(bool),
}
pub fn how(text: &str) -> Option<How> {
    let s = bare(text);
    if is(rx!(r"^(?:отвечай|пиши|говори)(?: мне)? (?:только )?(?:текстом|молча|без голоса|письменно)$|^(?:не (?:говори|отвечай|озвучивай)|перестань (?:говорить|отвечать)) (?:ответы )?(?:вслух|голосом|ответы)$|^(?:выключи|отключи|убери) (?:свой |голос ответа|озвучку)(?:голос)?$"), &s) {
        return Some(How::Aloud(false));
    }
    if is(rx!(r"^(?:отвечай|говори)(?: мне)? (?:снова |опять )?(?:вслух|голосом)$|^(?:включи|верни) (?:свой |озвучку)(?:голос)?$|^(?:озвучивай|произноси) ответы$"), &s) {
        return Some(How::Aloud(true));
    }
    if is(rx!(r"^(?:всегда )?показывай (?:всегда )?(?:текст ответ\w+|ответы? текстом|ответы? на экране|текст на экране|субтитры)$|^включи субтитры$"), &s) {
        return Some(How::Text(true));
    }
    is(rx!(r"^не показывай (?:текст(?: ответ\w+)?|ответы? (?:текстом|на экране)|субтитры)$|^(?:выключи|убери) субтитры$"), &s).then_some(How::Text(false))
}

/// Когда показывать текст ответа: auto — если его не слышно, always — всегда, off — никогда.
pub const CAPTION: [&str; 3] = ["auto", "always", "off"];
/// Где это окошко стоит; own — там, куда его перетащили.
pub const CAPTION_AT: [&str; 3] = ["top", "bottom", "own"];

/// Верхний край окошка на экране высотой `tall`. Не у самой кромки: там заголовки, вкладки и адресная строка.
pub fn caption_y(at: &str, tall: f64, height: f64) -> f64 {
    let gap = (tall * 0.13).clamp(72.0, 170.0);
    (if at == "bottom" { tall - gap - height } else { gap }).clamp(0.0, (tall - height).max(0.0))
}
/// Прямоугольник на экране в его точках: левый край, верхний, ширина, высота.
pub type Area = (i32, i32, i32, i32);
/// Окошко там, куда его перетащили: spot — середина по ширине, верх и низ в ту минуту. Ответы разной длины, поэтому
/// в верхней половине экрана на месте остаётся верхний край, в нижней — нижний. За экран не вылезает.
pub fn caption_own(area: Area, spot: (i32, i32, i32), w: i32, h: i32) -> (i32, i32) {
    let (x, top, bottom) = spot;
    let y = if (top + bottom) / 2 > area.1 + area.3 / 2 { bottom - h } else { top };
    ((x - w / 2).clamp(area.0, (area.0 + area.2 - w).max(area.0)), y.clamp(area.1, (area.1 + area.3 - h).max(area.1)))
}
/// Нужен ли текст: aloud — отвечает ли вслух, sound — громкость и выключен ли звук; None — слушать не на чем.
pub fn wanted(mode: &str, aloud: bool, sound: impl FnOnce() -> Option<(u32, bool)>) -> bool {
    match mode {
        "off" => false,
        "always" => true,
        _ => !aloud || sound().is_none_or(|(v, mute)| mute || v == 0),
    }
}

/// Сколько держать текст: на чтение, около пятнадцати букв в секунду, с запасом.
pub fn reading(text: &str) -> Duration {
    Duration::from_secs_f64((3.5 + text.chars().count() as f64 * 0.066).clamp(5.0, 60.0))
}

/// Текст, который сейчас показан поверх окон.
#[derive(Clone, Debug)]
pub struct Caption {
    pub id: u64,
    pub text: String,
    until: Instant,
    /// на нём держат мышь
    held: bool,
}
impl Caption {
    pub fn new(id: u64, text: &str, now: Instant) -> Self {
        Caption { id, text: text.trim().into(), until: now + reading(text), held: false }
    }
    /// Держать, пока на нём мышь; отпустили — ещё немного.
    pub fn hold(&mut self, on: bool, now: Instant) {
        self.held = on;
        if !on {
            self.stay(3, now);
        }
    }
    /// Показывать ещё хотя бы столько секунд.
    pub fn stay(&mut self, secs: u64, now: Instant) {
        self.until = self.until.max(now + Duration::from_secs(secs));
    }
    /// Пора ли его ещё показывать. Пока она говорит, текст остаётся.
    pub fn alive(&mut self, speaking: bool, now: Instant) -> bool {
        if speaking {
            self.until = self.until.max(now + Duration::from_secs(2));
        }
        self.held || now < self.until
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn knows_itself_as_a_program() {
        for t in ["Кира", "киру", "Kira", "программу Кира", "окно Киры", "своё окно", "своё собственное окно", "твоё приложение", "себя"] {
            assert!(is_me(t, "Кира"), "{t}");
        }
        for t in ["Киров", "Кировский завод", "хром", "окно", "программу", "окно хрома", "Кира и Маша"] {
            assert!(!is_me(t, "Кира"), "{t}");
        }
        assert!(is_me("Алису", "Алиса") && is_me("Кира", "Алиса"));
    }
    #[test]
    fn own_window_requests() {
        let a = |t: &str| asked(t, "Кира", false);
        for (t, want) in [
            ("открой Киру", Own::Show), ("покажи своё окно", Own::Show), ("Открой, пожалуйста, программу Кира", Own::Show), ("покажись", Own::Show), ("разверни окно Киры", Own::Show),
            ("закрой своё окно", Own::Hide), ("спрячься", Own::Hide), ("закрой Киру", Own::Hide), ("сверни своё окно", Own::Minimize), ("разверни своё окно на весь экран", Own::Maximize),
            ("открой свои настройки", Own::Page("settings")), ("открой настройки Киры", Own::Page("settings")), ("открой раздел модели", Own::Page("models")), ("перейди в раздел монитор", Own::Page("monitor")),
            ("покажи свои возможности", Own::Page("extras")), ("открой вкладку модели в своём окне", Own::Page("models")), ("открой модели у себя", Own::Page("models")), ("открой раздел помощь", Own::Page("help")), ("покажи свою инструкцию", Own::Page("help")), ("открой раздел донаты", Own::Page("donate")), ("открой раздел обновление", Own::Page("update")),
        ] {
            assert_eq!(a(t), Some(want), "{t}");
        }
        // Чужое остаётся чужим.
        for t in ["открой настройки", "открой загрузки", "закрой окно", "сверни окно", "открой хром", "покажи рабочий стол", "открой вкладку настройки", "открой Киров на карте", "закрой Кировский завод", "открой модели", "открой раздел спорт", "перейди на сайт яндекса"] {
            assert_eq!(a(t), None, "{t}");
        }
        // Смотрят на неё и говорят голосом: разделы — её.
        assert_eq!(asked("открой настройки", "Кира", true), Some(Own::Page("settings")));
        assert_eq!(asked("открой хром", "Кира", true), None);
        assert!(PAGES.iter().all(|p| page_name(p.0) == Some(p.1)));
    }
    #[test]
    fn clearing_and_the_way_to_answer() {
        for t in ["очисти чат", "Очисти разговор", "сотри нашу историю разговора", "начни новый чат", "начнём разговор заново", "очисти, пожалуйста, чат"] {
            assert!(clear(t), "{t}");
        }
        for t in ["очисти корзину", "очисти историю браузера", "удали переписку с Анной", "очисти чат с Анной", "давай начнём разговор", "начни диалог", "начнём чат", "начни разговор с Анной"] {
            assert!(!clear(t), "{t}");
        }
        for t in ["отвечай текстом", "не говори вслух", "отвечай молча", "пожалуйста, отвечай текстом", "выключи озвучку", "выключи свой голос"] {
            assert_eq!(how(t), Some(How::Aloud(false)), "{t}");
        }
        for t in ["отвечай вслух", "говори голосом", "включи озвучку", "включи свой голос"] {
            assert_eq!(how(t), Some(How::Aloud(true)), "{t}");
        }
        assert_eq!(how("показывай текст ответа"), Some(How::Text(true)));
        assert_eq!(how("не показывай текст"), Some(How::Text(false)));
        for t in ["выключи звук", "ответь текстом Анне", "напиши текст", "покажи текст", "говори тише", "отвечай Анне вслух"] {
            assert_eq!(how(t), None, "{t}");
        }
    }
    #[test]
    fn when_the_text_is_shown_and_for_how_long() {
        let loud = || Some((40, false));
        assert!(!wanted("auto", true, loud) && wanted("auto", false, loud));
        assert!(wanted("auto", true, || Some((40, true))) && wanted("auto", true, || Some((0, false))) && wanted("auto", true, || None));
        assert!(wanted("always", true, loud) && !wanted("off", false, || None));
        assert_eq!(reading("Да."), Duration::from_secs(5));
        assert!(reading(&"а".repeat(300)) > Duration::from_secs(20) && reading(&"а".repeat(5000)) == Duration::from_secs(60));
        let t = Instant::now();
        let s = |n| Duration::from_secs(n);
        let mut c = Caption::new(1, " Да. ", t);
        assert_eq!(c.text, "Да.");
        assert!(c.alive(false, t + s(4)) && !c.alive(false, t + s(6)));
        let mut c = Caption::new(1, "Да.", t);
        assert!(c.alive(true, t + s(9)) && c.alive(false, t + s(10)) && !c.alive(false, t + s(12)));
        let mut c = Caption::new(1, "Да.", t);
        c.hold(true, t);
        assert!(c.alive(false, t + s(100)));
        c.hold(false, t + s(100));
        assert!(c.alive(false, t + s(102)) && !c.alive(false, t + s(104)));
        let mut c = Caption::new(1, "Да.", t);
        c.stay(6, t + s(4));
        assert!(c.alive(false, t + s(9)) && !c.alive(false, t + s(11)));
    }
    #[test]
    fn the_text_stays_where_it_was_dragged() {
        let a = (0, 0, 1920, 1040);
        // вверху держится верхний край, внизу — нижний, какой бы длины ни был ответ
        assert_eq!(caption_own(a, (500, 100, 200), 600, 100), (200, 100));
        assert_eq!(caption_own(a, (500, 100, 200), 600, 400), (200, 100));
        assert_eq!(caption_own(a, (500, 900, 1000), 600, 100), (200, 900));
        assert_eq!(caption_own(a, (500, 900, 1000), 600, 400), (200, 600));
        // край экрана не пускает дальше, второй монитор слева — свои координаты
        assert_eq!(caption_own(a, (10, -50, 50), 600, 100), (0, 0));
        assert_eq!(caption_own(a, (1900, 1000, 1100), 600, 100), (1320, 940));
        assert_eq!(caption_own((-1280, 200, 1280, 680), (-640, 300, 400), 600, 100), (-940, 300));
        // экран меньше окошка: видно начало
        assert_eq!(caption_own((0, 0, 500, 80), (250, 0, 100), 600, 100), (0, 0));
    }
}
