//! Быстрые команды: русская грамматика, срабатывает до модели и без неё.
//!
//! Приём из Clover и Freefall (MIT): простое выполняется мгновенно, всё, что лишь похоже на команду
//! («открой почту и ответь Анне»), уходит модели.

use crate::actions::{Act, Action};
use crate::ru::{caps, is, norm, number, COUNT, NUM};
use crate::rx;
use fancy_regex::Regex;
use std::sync::LazyLock;

fn key(word: &str) -> Option<&'static str> {
    Some(match word {
        "энтер" | "ентер" | "enter" | "ввод" => "enter",
        "эскейп" | "escape" | "esc" | "эск" => "esc",
        "пробел" => "space",
        "таб" | "tab" => "tab",
        "бэкспейс" | "backspace" => "backspace",
        "делит" | "delete" => "delete",
        "контрол" | "контроль" | "ctrl" | "control" => "ctrl",
        "альт" | "alt" => "alt",
        "шифт" | "shift" => "shift",
        "вин" | "win" | "windows" => "win",
        "вверх" => "up",
        "вниз" => "down",
        "влево" => "left",
        "вправо" => "right",
        "хоум" | "home" => "home",
        "энд" | "end" => "end",
        _ => return None,
    })
}

fn letter(word: &str) -> Option<&'static str> {
    Some(match word {
        "а" => "a",
        "с" | "ц" | "це" | "си" => "c",
        "в" | "ви" | "вэ" => "v",
        "икс" => "x",
        "зет" | "зэт" => "z",
        "эс" => "s",
        "эф" => "f",
        "пэ" => "p",
        "тэ" => "t",
        "эн" => "n",
        _ => return None,
    })
}

static FIXED: LazyLock<Vec<(Regex, Act)>> = LazyLock::new(|| {
    let press = |k: &str| Act::Press(k.into());
    let vol = |op| Act::Volume { op, value: 0 };
    [
        (r"(?:сделай |поставь )?(?:по)?громче|(?:увеличь|прибавь|добавь) (?:громкость|звук)", vol("up")),
        (r"(?:сделай |поставь )?(?:по)?тише|(?:уменьши|убавь) (?:громкость|звук)", vol("down")),
        (r"(?:выключи|отключи|убери|включи|верни) звук", vol("mute")),
        (r"(?:поставь (?:на )?)?паузу?|останови (?:музыку|видео)|(?:продолжи|включи) (?:музыку|воспроизведение)|играй", Act::Media("playpause")),
        (r"(?:включи )?следующ(?:ий|ую) (?:трек|песн[яю]|композици[яю])", Act::Media("next")),
        (r"(?:включи )?предыдущ(?:ий|ую) (?:трек|песн[яю]|композици[яю])", Act::Media("prev")),
        (r"сверни (?:это )?окно|сверни", Act::Window("minimize")),
        (r"сверни вс[ея](?: окна)?|покажи рабочий стол", press("win+d")),
        (r"(?:разверни|раскрой)(?: (?:это )?окно)?|на весь экран", Act::Window("maximize")),
        (r"закрой (?:это |текущее )?(?:окно|программу|приложение)", Act::Window("close")),
        (r"(?:это )?окно (?:на)?лево|(?:перемести|поставь) окно (?:на)?лево", press("win+left")),
        (r"(?:это )?окно (?:на)?право|(?:перемести|поставь) окно (?:на)?право", press("win+right")),
        (r"(?:переключи|другое|предыдущее|смени) окно", press("alt+tab")),
        (r"(?:открой )?нов(?:ая|ую) вкладк[ау]", press("ctrl+t")),
        (r"закрой (?:эту )?в?кладку", press("ctrl+w")),
        (r"(?:верни|открой) закрытую вкладку", press("ctrl+shift+t")),
        (r"следующ(?:ая|ую) вкладк[ау]", press("ctrl+tab")),
        (r"предыдущ(?:ая|ую) вкладк[ау]", press("ctrl+shift+tab")),
        (r"обнови(?: страницу)?", press("f5")),
        (r"(?:вернись |иди )?назад", press("alt+left")),
        (r"вперед", press("alt+right")),
        (r"(?:увеличь|крупнее)(?: масштаб| страницу)?", press("ctrl+plus")),
        (r"(?:уменьши|мельче)(?: масштаб| страницу)?", press("ctrl+minus")),
        (r"(?:скопируй|копируй)(?: это)?", press("ctrl+c")),
        (r"вставь(?: это)?", press("ctrl+v")),
        (r"вырежи(?: это)?", press("ctrl+x")),
        (r"выдели вс[её]", press("ctrl+a")),
        (r"отмени(?: (?:это|последнее)(?: действие)?)?", press("ctrl+z")),
        (r"сохрани(?: (?:это|файл|документ))?", press("ctrl+s")),
        (r"(?:сделай |сними )?(?:скриншот|снимок экрана)", Act::Screenshot),
        (r"(?:лист\w*|прокрути|крути|промотай)?\s*(?:вниз|ниже)", Act::Scroll { up: false, pages: 0.6 }),
        (r"(?:лист\w*|прокрути|крути|промотай)?\s*(?:вверх|выше)", Act::Scroll { up: true, pages: 0.6 }),
        (r"(?:в )?(?:самое )?начало(?: страницы)?|в самый верх", press("ctrl+home")),
        (r"(?:в )?(?:самый )?конец(?: страницы)?|в самый низ", press("ctrl+end")),
        (r"(?:в )?(?:который|сколько) (?:сейчас )?(?:час|времени)|(?:скажи )?время", Act::Time),
        (r"какое сегодня число|какой сегодня день(?: недели)?|(?:какая )?(?:сегодня )?дата", Act::Date),
        (r"заблокируй (?:компьютер|экран|пк)", Act::Power("lock")),
        (r"выключи (?:компьютер|пк|комп)", Act::Power("shutdown")),
        (r"перезагрузи (?:компьютер|пк|комп)", Act::Power("restart")),
        (r"(?:усыпи|переведи в сон) (?:компьютер|пк|комп)|спящий режим", Act::Power("sleep")),
        (r"отмени (?:выключение|перезагрузку)", Act::Power("abort")),
    ]
    .into_iter()
    .map(|(r, a)| (Regex::new(&format!("^(?:{r})$")).unwrap(), a))
    .collect()
});

macro_rules! with_num {
    ($name:ident, $s:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new(&$s.replace("{NUM}", &NUM)).unwrap());
    };
}
with_num!(VOLUME, r"^(?:сделай |поставь |установи )?(?:громкость|звук)(?: на)? ({NUM})(?:\s*процент\w*)?$");
/// Чья громкость. Программу здесь не называют: «сделай тише в Спотифай» понимает модель.
const WHOSE: &str = r"(?:(?:общую |системную )?(?:громкость|звук)(?: (?:(?:на |у )?(?:компьютер[аеу]?|комп[аеу]?|ноутбук[аеу]?|пк|винд\w*|мак[аеу]?)|системы|в системе|в колонках|колонок))?)";
static VOLUME_OF: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^(?:(?:сделай|поставь|установи|убавь|уменьши|снизь|понизь|опусти|сбавь|прибавь|увеличь|добавь|повысь|подними) )?{WHOSE}(?: (?:до|на|на уровень|на уровне))? ({})(?: процент\w*)?$", *COUNT)).unwrap());
static LOUDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(
    r"^(?:(?:сделай|поставь|пусть будет) )?(?:(?:чуть|немного|еще|слегка|чуть чуть) )*(?:({WHOSE}) )?(?:(?:чуть|немного|еще|слегка|чуть чуть) )*(?:на ({n})(?: процент\w*)? )?(?:(?:по)?(тише|громче)|(?:по)?(меньше|ниже|больше|выше))(?: ({WHOSE}))?(?: на ({n})(?: процент\w*)?)?$", n = *COUNT)).unwrap());
static MOVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^(?:(убавь|уменьши|снизь|понизь|опусти|сбавь)|прибавь|увеличь|добавь|повысь|подними)(?: (?:чуть|немного|еще|слегка|чуть чуть))* {WHOSE}(?: (?:чуть|немного|еще|слегка|чуть чуть))*(?: на ({})(?: процент\w*)?)?$", *COUNT)).unwrap());

/// «Сделай громкость компьютера на 10 % тише», «прибавь звук на двадцать», «громкость компьютера 30». Без числа шаг обычный.
fn volume(s: &str) -> Option<Act> {
    let step = |down: bool, n: Option<u32>| match n {
        Some(n) if n > 100 => None,
        n => Some(Act::Volume { op: if down { "down" } else { "up" }, value: n.unwrap_or(0) }),
    };
    if let Some(m) = caps(&MOVE, s) {
        return step(m.get(1).is_some(), m.get(2).and_then(|x| number(x.as_str())));
    }
    if let Some(m) = caps(&LOUDER, s) {
        let word = m.get(3).or(m.get(4))?.as_str();
        // «Ниже» и «меньше» сами по себе не про звук.
        if m.get(3).is_none() && m.get(1).is_none() && m.get(5).is_none() {
            return None;
        }
        return step(["тише", "меньше", "ниже"].contains(&word), m.get(2).or(m.get(6)).and_then(|x| number(x.as_str())));
    }
    let m = caps(&VOLUME_OF, s)?;
    number(&m[1]).filter(|v| *v <= 100).map(|value| Act::Volume { op: "set", value })
}
with_num!(TIMER, r"^(?:поставь |установи |запусти |заведи )?таймер(?: на)? (?:({NUM})\s*)?(полчаса|секунд\w*|минут\w*|час\w*)$");
with_num!(REMIND, r"^напомни(?: мне)? через (?:({NUM})\s*)?(полчаса|секунд\w*|минут\w*|час\w*)(?: что| о том что|)? (.+)$");

fn seconds(num: Option<&str>, unit: &str) -> Option<u64> {
    if unit == "полчаса" {
        return Some(1800);
    }
    let n = match num {
        Some(n) => number(n)?,
        None => 1,
    } as u64;
    let k = if unit.starts_with("сек") { 1 } else if unit.starts_with("мин") { 60 } else { 3600 };
    (n > 0).then_some(n * k)
}

/// «контрол шифт эс» / «Ctrl+S» -> «ctrl+shift+s»; None, если есть незнакомое слово.
pub fn combo(text: &str) -> Option<String> {
    let s = norm(text).replace(['+', '-'], " ").replace(" плюс ", " ");
    let mut out: Vec<String> = vec![];
    for word in s.split_whitespace() {
        let known = key(word).or_else(|| if out.is_empty() { None } else { letter(word) });
        out.push(match known {
            Some(k) => k.into(),
            None if is(rx!(r"^f([1-9]|1[0-2])$"), word) || (!out.is_empty() && is(rx!(r"^[a-z0-9]$"), word)) => word.into(),
            None => return None,
        });
    }
    (1..=4).contains(&out.len()).then(|| out.join("+"))
}

/// После этих слов фраза — задача для модели, а не имя программы.
fn tasky(s: &str) -> bool {
    is(rx!(r"(?<!\w)(?:и|а|потом|затем|чтобы|если|который|где|после|когда|там)(?!\w)"), s)
}

fn count(s: &str) -> usize {
    s.split_whitespace().count()
}

/// Быстрая команда или None (тогда фразу разбирает модель). Английскую просьбу сначала переводим.
pub fn match_(text: &str) -> Option<Action> {
    let ru = crate::en::to_ru(text);
    match_ru(ru.as_deref().unwrap_or(text))
}
fn match_ru(text: &str) -> Option<Action> {
    let raw = text.trim();
    // Печатаем ровно то, что сказано: регистр и знаки сохраняем. Распознаватель сам ставит кавычки, иногда вплотную.
    if let Some(m) = caps(rx!(r#"(?is)^(?:напечатай|введи|напиши текст|набери)(?:\s*:?\s+|\s*:?(?=["«“]))(.+)$"#), raw) {
        let mut body = m[1].trim().to_string();
        if let Some(q) = caps(rx!(r#"(?s)^["«“]([^"«»“”]*)["»”]([.!?]?)$"#), &body) {
            body = format!("{}{}", &q[1], if &q[2] == "." { "" } else { &q[2] });
        } else if body.contains(['"', '«', '“']) {
            return None; // «напечатай "привет" в блокноте» — уже задача
        }
        return Some(Action::user(Act::Type(body)));
    }
    let n = norm(raw);
    let s = rx!(r"^(?:(?:пожалуйста|слушай|давай|ну|а|эй|можешь|не мог бы ты|будь добр)\s+)+|\s+пожалуйста$").replace_all(&n, "").trim().to_string();
    if s.is_empty() || s.chars().count() > 200 {
        return None;
    }
    if let Some((_, act)) = FIXED.iter().find(|(r, _)| is(r, &s)) {
        return Some(Action::user(act.clone()));
    }
    let ok = |a| Some(Action::user(a));
    if let Some(m) = caps(&VOLUME, &s) {
        let v = number(&m[1])?;
        return if v <= 100 { ok(Act::Volume { op: "set", value: v }) } else { None };
    }
    if let Some(a) = volume(&s) {
        return ok(a);
    }
    if let Some(m) = caps(&TIMER, &s) {
        return ok(Act::Timer { seconds: seconds(m.get(1).map(|x| x.as_str()), &m[2])?, label: String::new() });
    }
    if let Some(m) = caps(&REMIND, &s) {
        return ok(Act::Timer { seconds: seconds(m.get(1).map(|x| x.as_str()), &m[2])?, label: m[3].to_string() });
    }
    if let Some(m) = caps(rx!(r"^(?:открой |зайди на |перейди на )(?:сайт )?((?:[\w-]+\.)+[a-zа-я]{2,}(?:/\S*)?)$"), &s) {
        return ok(Act::Site(m[1].to_string()));
    }
    if let Some(m) = caps(rx!(r"^(?:найди|поищи|ищи|посмотри) в (?:интернете|гугле|google|яндексе|сети)\s+(.+)$|^загугли\s+(.+)$"), &s) {
        return ok(Act::Search(m.get(1).or(m.get(2))?.as_str().to_string()));
    }
    if let Some(m) = caps(rx!(r"^(?:найди|поищи|открой) файл\s+(.+)$"), &s) {
        return ok(Act::Find { query: m[1].to_string(), open: s.starts_with("открой") });
    }
    if let Some(m) = caps(rx!(r"^нажми (?:на )?(?:клавишу |клавиши |кнопку клавиатуры )?(.+)$"), &s) {
        if let Some(keys) = combo(&m[1]) {
            return ok(Act::Press(keys));
        }
    }
    if let Some(m) = caps(
        rx!(r"^(?:(дважды|два раза) )?(?:нажми|кликни|щелкни|тыкни)(?: (дважды|два раза))?(?: на| по)?(?: кнопку| ссылку| вкладку| пункт)? (.+)$"),
        &s,
    ) {
        if !tasky(&m[3]) && count(&m[3]) <= 5 {
            return ok(Act::Click { name: m[3].to_string(), double: m.get(1).or(m.get(2)).is_some(), right: false });
        }
    }
    if let Some(m) = caps(rx!(r"^(?:открой|запусти|включи|покажи) (.+)$"), &s) {
        if !tasky(&m[1]) && count(&m[1]) <= 4 {
            let name = rx!(r"^(?:программу|приложение|игру|папку) ").replace(&m[1], "").into_owned();
            return ok(Act::Open { name, loose: !(s.starts_with("открой") || s.starts_with("запусти")) });
        }
    }
    None
}

/// «Стоп» — короткое слово, распознаватель слышит его и как «топ»/«соп»: принимаем с запасом.
pub fn stop(s: &str) -> bool {
    is(rx!(r"^(?:(?:ну|все|так|кира|пожалуйста) )*(?:(?:стоп|сток|топь?|соп|стой|постой|погоди|подожди|хватит|отмен[аеы]|остановись|остановитесь|становись|прекрати|перестань|отбой|отставить|замри|тормози)(?: |$))+(?:(?:пожалуйста|говорить|уже|все|секунд\w*|секундочку|минут\w*|немного)(?: |$))*$"), s) || crate::en::stop(s)
}
/// Каких слов остановки ждать поверх своей речи, для распознавателя. Вес 1 подобран замером: из 112 просьб слышно 102 вместо 91,
/// ложных 1 на 415 отрезков её речи и 9 на 415 чужой; «стоп» с весом 2 прибавляет 3 услышанных и 7 ложных.
pub static HALT_HINTS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    ["Стоп", "Стой", "Постой", "Погоди", "Подожди", "Хватит", "Остановись", "Прекрати", "Перестань", "Замолчи"].iter().flat_map(|w| [format!("{w} :1.0"), format!("{} :1.0", w.to_lowercase())]).collect::<Vec<_>>().join("/")
});
/// Те же слова для разговора на английском. По-русски их не ждём: лишняя подсказка — лишние ложные остановки.
pub static HALT_HINTS_EN: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::en::HALT_HINTS.iter().map(|w| format!("{w} :1.0/{} :1.0", w.to_lowercase())).chain([HALT_HINTS.clone()]).collect::<Vec<_>>().join("/"));
/// Слово остановки, которое ни с чем не спутать: по нему она замолкает посреди своей речи.
pub fn halt_word(w: &str) -> bool {
    is(rx!(r"^(?:стоп|стой|постой|погоди|подожди|хватит|отмена|остановись|прекрати|перестань|замолчи|помолчи|молчи)$"), w) || crate::en::halt_word(w)
}
pub fn shush(s: &str) -> bool {
    is(rx!(r"^(?:замолчи|молчи|тихо|помолчи)$"), s) || crate::en::shush(s)
}
pub fn yes(s: &str) -> bool {
    is(rx!(r"^(?:да|ага|подтверждаю|подтверждаем|подтвердить|разрешаю|конечно|выполняй|делай|давай)(?: (?:да|подтверждаю|выполняй|делай|давай|конечно))?$"), s) || crate::en::yes(s)
}
/// Голосом короткого «да» мало: распознаватель однажды принял за него «стоп».
pub fn yes_voice(s: &str) -> bool {
    is(rx!(r"^(?:да |ага |да да )?(?:подтвержда\w*|подтвердить|разрешаю|выполняй|выполнить)(?: (?:да|выполняй|подтверждаю))?$"), s) || crate::en::yes_voice(s)
}
pub fn no(s: &str) -> bool {
    is(rx!(r"^(?:нет|не надо|не нужно|не подтверждаю|отмен[аеиы]|стоп|отбой|не делай|нельзя|хватит)(?: .*)?$"), s) || crate::en::no(s)
}
pub fn bye(s: &str) -> bool {
    is(rx!(r"^(?:спасибо|пока|все|все спасибо|это все|достаточно|свободен)$"), s) || crate::en::bye(s)
}
pub fn repeat(s: &str) -> bool {
    is(rx!(r"^(?:повтори|что ты сказал|еще раз повтори)$"), s) || crate::en::repeat(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn volume_by_steps() {
        let v = |op, value| Some(Act::Volume { op, value });
        let a = |t: &str| match_(t).map(|x| x.act);
        for (say, want) in [
            ("Сделай громкость компьютера на 10% тише", v("down", 10)), ("Сделай громкость компьютера на десять процентов тише.", v("down", 10)), ("сделай на 10 процентов тише", v("down", 10)), ("Сделай тише на 10%", v("down", 10)),
            ("громкость компьютера на 10 процентов меньше", v("down", 10)), ("сделай звук на компьютере на 20 процентов громче", v("up", 20)), ("Убавь громкость на 10", v("down", 10)), ("убавь громкость компьютера на 10 процентов", v("down", 10)),
            ("прибавь звук на двадцать процентов", v("up", 20)), ("уменьши громкость компьютера", v("down", 0)), ("сделай громкость компьютера тише", v("down", 0)), ("сделай чуть тише", v("down", 0)), ("сделай звук потише", v("down", 0)), ("немного громче", v("up", 0)),
            ("громкость компьютера 30", v("set", 30)), ("сделай громкость компьютера на 30 процентов", v("set", 30)), ("убавь громкость до 20 процентов", v("set", 20)), ("подними громкость до 80", v("set", 80)), ("громкость 40", v("set", 40)), ("тише", v("down", 0)),
        ] {
            assert_eq!(a(say), want, "{say}");
        }
        // Не громкость компьютера или не про неё.
        for say in ["сделай тише в спотифай", "сделай громкость в спотифай на 10 процентов тише", "убавь громкость на 300", "меньше", "сделай на 10 процентов меньше", "говори тише и медленнее"] {
            assert!(!matches!(a(say), Some(Act::Volume { .. })), "{say}: {:?}", a(say));
        }
    }
}
