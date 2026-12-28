//! Два языка: на каком говорит человек и на каком написано окно.
//!
//! Внутри всё сказано по-русски. На английский переводим в последний миг — перед показом и озвучкой — по одной таблице
//! `data/en.json`: русская фраза, английская; `{}` — место, куда подставлено имя, число или другая фраза. Той же таблицей
//! пользуется окно. Новую фразу добавляют в таблицу руками: без строки в ней она останется русской. Целость таблицы проверяют
//! тесты здесь, видимые страницы окна — `tools/v14_flow.mjs`.

use crate::ru::{caps, is};
use crate::rx;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Язык разговора: auto — на каком обратились, ru и en — всегда этот.
pub const TALK: [&str; 3] = ["auto", "ru", "en"];
/// Язык окна.
pub const UI: [&str; 2] = ["ru", "en"];

fn russian(c: char) -> bool {
    matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
}
pub fn has_russian(t: &str) -> bool {
    t.chars().any(russian)
}
/// Слова латиницей.
fn words(t: &str) -> Vec<String> {
    t.split(|c: char| !(c.is_alphabetic() || c == '\'' || c == '’')).filter(|w| w.chars().any(|c| c.is_ascii_alphabetic())).map(|w| w.to_lowercase()).collect()
}

/// Слова, которыми по-английски просят и спрашивают. В названиях они почти не встречаются.
const TALKS: &str = " what what's whats how why when where who which is are am was were do does did don't can can't could would will won't should may please you your you're i i'm i'll i'd me my mine we us our it's its this that that's these those there there's tell than then because not isn't let's thanks thank goodbye bye ";
/// Обиходные английские слова в начале: дальше может идти что угодно, «Good night, Kira».
const SAYS: [&str; 20] = ["good morning", "good afternoon", "good evening", "good night", "good job", "great job", "well done", "never mind", "got it", "sorry kira", "weather in", "weather for", "weather today", "weather tomorrow", "volume up", "volume down", "volume to", "happy new year", "happy birthday", "merry christmas"];
/// Слова, с которых по-английски начинают просьбу: за ними может идти одно название — «Open Chrome».
const ASKS: &str = " open launch start run close quit exit play pause resume turn switch set show hide find search look go scroll type write press click minimize maximize take make create delete remove read say tell give mute unmute increase decrease raise lower next previous skip remind copy paste save translate explain describe check restart lock add ";
/// На каком языке сказано: Some(true) — по-английски. None — не понять, и разговор остаётся на прежнем языке: «Google Chrome»,
/// «Visual Studio Code» говорит и тот, кто говорит по-русски.
pub fn english(text: &str) -> Option<bool> {
    if has_russian(text) {
        return Some(false);
    }
    let mut w = words(text);
    // Обращение по имени о языке не говорит.
    if w.first().is_some_and(|x| x == "kira") {
        w.remove(0);
    }
    const SURE: [&str; 17] = ["hello", "hi", "hey", "stop", "yes", "no", "thanks", "cancel", "wait", "help", "repeat", "continue", "louder", "quieter", "undo", "translate", "goodbye"];
    match w.len() {
        0 => None,
        1 => SURE.contains(&w[0].as_str()).then_some(true),
        n => {
            let has = |list: &str, w: &str| list.contains(&format!(" {} ", w.replace('’', "'")));
            let all = w.join(" ");
            let says = SAYS.iter().any(|x| all.strip_prefix(x).is_some_and(|r| r.is_empty() || r.starts_with(' ')));
            let named = ["play market", "play store", "open office"].contains(&all.as_str());
            // Названия пишут с больших букв, речь — нет.
            let title = text.split_whitespace().filter(|x| x.chars().count() > 3).all(|x| !x.starts_with(|c: char| c.is_ascii_lowercase()));
            let sure = !named && (says || SURE.contains(&w[0].as_str()) || has(ASKS, &w[0]) || w.iter().any(|x| has(TALKS, x)) || (n > 3 && !title));
            sure.then_some(true)
        }
    }
}
/// Каким голосом читать: английским, если русских букв нет, а слов хотя бы три или разговор и так на английском.
/// В разговоре на английском русским может остаться название: «Opening Телеграм».
pub fn reads_english(text: &str, talk: bool) -> bool {
    let n = words(text).len();
    let ru = text.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().any(russian)).count();
    if talk { n > 0 && n >= ru } else { ru == 0 && n >= 3 }
}

/// Служебные английские слова: в названиях вроде «Google Chrome Remote Desktop» их нет, а в связной речи без них никак.
const GLUE: &str = " a an the and or but of in on at to for from with without by as into over under up down out off so no nor if than all some any his her their he she him they them been being had has have my your more most very just also never always one ";
/// Похоже ли на связную английскую речь, а не на название.
fn speech(run: &[String]) -> bool {
    run.len() >= 3 && run.iter().any(|w| [GLUE, TALKS].iter().any(|l| l.contains(&format!(" {} ", w.replace('’', "'")))))
}

/// Делит ответ на куски по языку: английский стих внутри русского ответа читает английский голос, а не русский с акцентом.
/// true — английским. Название из одного-двух слов остаётся в своей фразе: ради него голос не меняем.
pub fn by_tongue(phrases: Vec<String>, talk: bool) -> Vec<(bool, String)> {
    let (mut out, mut was): (Vec<(bool, String)>, bool) = (vec![], talk);
    for p in phrases {
        for (en, s) in parts(&p, talk, was) {
            was = en;
            out.push((en, s));
        }
    }
    out
}

/// Одна фраза. was — на каком языке кончилась прошлая: короткая строчка стиха «Little star» читается тем же голосом.
fn parts(p: &str, talk: bool, was: bool) -> Vec<(bool, String)> {
    let ru = p.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().any(russian)).count();
    let n = words(p).len();
    if n == 0 || ru == 0 {
        return vec![(reads_english(p, talk) || n > 0 && was, p.into())];
    }
    if talk && !reads_english(p, true) {
        return vec![(false, p.into())]; // в английском разговоре сказано по-русски: «Открываю свой Chrome»
    }
    // Слова одного языка подряд; числа и знаки — вместе с тем, что перед ними.
    let mut runs: Vec<(bool, usize, usize, Vec<String>)> = vec![];
    for m in rx!(r"[^\W\d_]+(?:['’-][^\W\d_]+)*").find_iter(p).flatten() {
        let en = !has_russian(m.as_str());
        match runs.last_mut() {
            Some(r) if r.0 == en => {
                r.2 = m.end();
                r.3.push(m.as_str().to_lowercase());
            },
            _ => runs.push((en, m.start(), m.end(), vec![m.as_str().to_lowercase()])),
        }
    }
    let whole = talk;
    // Отдельно читаем только связную речь на другом языке, чем вся фраза.
    let own = |r: &(bool, usize, usize, Vec<String>)| if talk { !r.0 && r.3.len() >= 2 } else { r.0 && speech(&r.3) };
    let (mut out, mut from): (Vec<(bool, String)>, usize) = (vec![], 0);
    let mut put = |en: bool, s: &str| {
        // Знаки и кавычки на стыке голосу не нужны, а точка в конце нужна.
        let s = s.trim_start_matches(|c: char| !c.is_alphanumeric()).trim_end_matches(|c: char| c.is_whitespace() || "«“„\"(—–-:".contains(c));
        if s.chars().any(char::is_alphanumeric) {
            out.push((en, s.to_string()));
        }
    };
    for r in runs.iter().filter(|r| own(r)) {
        put(whole, &p[from..r.1]);
        // Знак конца фразы уходит с ней.
        let tail = p[r.2..].chars().take_while(|c| ".!?…,;".contains(*c)).map(char::len_utf8).sum::<usize>();
        put(!whole, &p[r.1..r.2 + tail]);
        from = r.2 + tail;
    }
    if from == 0 {
        return vec![(whole, p.into())];
    }
    put(whole, &p[from..]);
    out
}

/// Просьба сменить язык разговора: «говори со мной по-английски», «let's speak English». Some(true) — на английский.
pub fn asked(text: &str) -> Option<bool> {
    let s = crate::ru::norm(text).replace('-', " ");
    let s = rx!(r"^(?:(?:пожалуйста|а|ну|давай|давайте|теперь|кира|ты|слушай|хорошо|ладно|please|ok|okay|so|well|now|hey|kira)\s+)+|\s+(?:пожалуйста|please)$").replace_all(&s, "").into_owned();
    let ru = rx!(r"^(?:(?:можешь|можем|умеешь|сможешь|будем|будешь|хочу|я хочу|я хочу чтобы ты|хочу чтобы ты|попробуй|начни|продолжай|продолжим|всегда|дальше|только|отныне) )*(?:(?:говори(?:ть|шь|м|ла|л)?|поговори(?:ть|м)?|отвеча(?:й|ть|ешь)|ответь|разговарива(?:й|ть|ешь|ем)|общаться|общайся|пообщаемся|общаемся|болтать|поболтаем|переключись|переключайся|перейди|переходи|перейдем|переключимся)(?: (?:со мной|мне|теперь|дальше|всегда|только|сейчас|говорить|отвечать|общаться|разговаривать|снова|опять))* )?(?:на |по )?(английск|русск)\w*(?: язык\w*)?(?: (?:со мной|теперь|дальше|всегда|сейчас|снова|опять))*$");
    if let Some(m) = caps(ru, &s) {
        // «Английский» без глагола и предлога — не просьба.
        return is(rx!(r"^(?:на|по) |^.* (?:на|по)? ?(?:английск|русск)"), &s).then(|| &m[1] == "английск");
    }
    let en = rx!(r"^(?:(?:can|could|would|will|do) (?:you|we) |let s |i (?:want|would like|d like) (?:you )?to |from now on |always )*(?:please )?(?:(?:speak|talk|answer|reply|respond|communicate|chat|continue)(?: (?:to|with) me)?(?: only)?(?: in)?|(?:switch|change)(?: (?:back|over|the language|your language|language))* to|use) (?:the )?(english|russian)(?: language)?(?: (?:with me|to me|now|only|again|from now on|instead))*$");
    caps(en, &s).map(|m| &m[1] == "english")
}

struct Table {
    exact: HashMap<String, String>,
    /// куски русской фразы между подстановками и английская фраза; сначала самые определённые
    made: Vec<(Vec<String>, String)>,
}
pub const WORDS: &str = include_str!("../data/en.json");
static TABLE: LazyLock<Table> = LazyLock::new(|| {
    let rows: Vec<(String, String)> = serde_json::from_str(WORDS).expect("data/en.json");
    let (mut exact, mut made) = (HashMap::new(), vec![]);
    for (ru, en) in rows {
        if ru.contains("{}") { made.push((ru.split("{}").map(String::from).collect::<Vec<_>>(), en)) } else { drop(exact.insert(ru, en)) }
    }
    made.sort_by_key(|(p, _)| std::cmp::Reverse(p.iter().map(|x| x.chars().count()).sum::<usize>()));
    Table { exact, made }
});

/// Что подставлено на места `{}`; None — фраза не такая.
fn holes<'a>(parts: &[String], t: &'a str) -> Option<Vec<&'a str>> {
    let mut rest = t.strip_prefix(parts[0].as_str())?;
    let (mut out, last) = (vec![], parts.len() - 1);
    for (i, p) in parts.iter().enumerate().skip(1) {
        let at = if i == last { rest.len().checked_sub(p.len()).filter(|at| rest.is_char_boundary(*at) && &rest[*at..] == p.as_str())? } else { rest.find(p.as_str())? };
        if at == 0 {
            return None;
        }
        out.push(&rest[..at]);
        rest = &rest[at + p.len()..];
    }
    Some(out)
}

/// Фраза программы по-английски. Незнакомое остаётся как есть.
pub fn en(text: &str) -> String {
    turn(text, 0)
}
fn turn(text: &str, deep: u8) -> String {
    let t = text.trim();
    if deep > 5 || !has_russian(t) {
        return text.into();
    }
    let around = |x: String| format!("{}{x}{}", &text[..text.len() - text.trim_start().len()], &text[text.trim_end().len()..]);
    if let Some(e) = TABLE.exact.get(t) {
        return around(e.clone());
    }
    // Длинная фраза могла совпасть с заготовкой случайно: «Страна: {}.» подходит и к двум предложениям. Осталось что-то
    // непереведённым — пробуем по частям, а это бережём на случай, если выйдет не лучше.
    let mut spare = None;
    for (p, e) in &TABLE.made {
        if let Some(h) = holes(p, t) {
            let mut h = h.into_iter();
            let mut out = String::new();
            // {1}, {2} — когда в английском порядок другой.
            let all: Vec<String> = h.by_ref().map(|x| turn(x, deep + 1)).collect();
            let (mut rest, mut i) = (e.as_str(), 0);
            while let Some(at) = rest.find('{') {
                out += &rest[..at];
                let end = at + rest[at..].find('}').unwrap_or(0);
                let n = rest[at + 1..end].parse::<usize>().map_or_else(|_| { i += 1; i - 1 }, |n| n - 1);
                out += all.get(n).map_or("", |x| x);
                rest = &rest[end + 1..];
            }
            let out = around(out + rest);
            if !has_russian(&out) {
                return out;
            }
            spare = Some(out);
            break;
        }
    }
    // Несколько предложений подряд складываются из готовых фраз, перечисление — из своих частей.
    for r in [rx!(r"(?<=[.!?…])\s+"), rx!(r", ")] {
        if !is(r, t) {
            continue;
        }
        let (mut out, mut from) = (String::new(), 0);
        for m in r.find_iter(t).flatten() {
            out += &turn(&t[from..m.start()], deep + 1);
            out += m.as_str();
            from = m.end();
        }
        out += &turn(&t[from..], deep + 1);
        let out = around(out);
        if !has_russian(&out) || (spare.is_none() && out != text) {
            return out;
        }
    }
    spare.unwrap_or_else(|| text.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn which_language() {
        for (t, want) in [("Открой Google Chrome", Some(false)), ("What time is it?", Some(true)), ("YouTube", None), ("Google Chrome", None), ("google chrome", None), ("Visual Studio Code.", None), ("visual studio code", None), ("Play Market", None), ("Adobe Photoshop", None), ("Counter Strike Global Offensive", None), ("Need for Speed", None), ("Good morning", Some(true)), ("Good morning, Kira", Some(true)), ("Kira, good evening", Some(true)), ("Good night", Some(true)), ("Sorry, Kira", Some(true)), ("Okay thanks", Some(true)), ("Got it", Some(true)), ("Never mind", Some(true)), ("Bye, Kira", Some(true)), ("Weather in London", Some(true)), ("Weather tomorrow", Some(true)), ("Happy New Year", Some(true)), ("Volume up", Some(true)), ("Good Omens", None), ("Weather Channel", None), ("Volume Mixer", None), ("Kira, open Chrome", Some(true)), ("Kira, stop", Some(true)), ("Kira, hello", Some(true)), ("Kira, Google Chrome", None), ("Kira", None), ("Never Alone", None), ("Microsoft Word", None), ("Open Chrome", Some(true)), ("Google Drive", None), ("thank you", Some(true)), ("Turn it up", Some(true)), ("Weather in London tomorrow morning", Some(true)), ("What’s up", Some(true)), ("hello", Some(true)), ("12:30", None), ("", None), ("Kira, how are you", Some(true))] {
            assert_eq!(english(t), want, "{t}");
        }
        let by = |p: &[&str], talk| by_tongue(p.iter().map(|x| x.to_string()).collect(), talk).into_iter().map(|(en, s)| format!("{}{s}", if en { "EN " } else { "" })).collect::<Vec<_>>();
        // Стих внутри русского ответа читает английский голос, вместе с короткими строчками.
        assert_eq!(by(&["Вот стих Фроста: «Two roads diverged in a yellow wood, and sorry I could not travel both.» Красиво?"], false), ["Вот стих Фроста", "EN Two roads diverged in a yellow wood, and sorry I could not travel both.", "Красиво?"]);
        assert_eq!(by(&["Конечно.", "Twinkle, twinkle, little star,", "How I wonder", "What you are!", "Little star.", "Понравилось?"], false), ["Конечно.", "EN Twinkle, twinkle, little star,", "EN How I wonder", "EN What you are!", "EN Little star.", "Понравилось?"]);
        assert_eq!(by(&["«The Road Not Taken» — это про выбор."], false), ["EN The Road Not Taken", "это про выбор."]);
        // Название со служебными словами тоже: пусть лучше сменится голос, чем будет акцент.
        assert_eq!(by(&["Вчера смотрел Lord of the Rings дома."], false), ["Вчера смотрел", "EN Lord of the Rings", "дома."]);
        // Названия остаются в своей фразе.
        for s in ["Открываю Google Chrome Remote Desktop.", "Скачай Visual Studio Code и Git.", "В Spotify играет Queen, 3 песни.", "Google Chrome."] {
            assert_eq!(by(&[s], false), [s]);
        }
        // И наоборот: русская фраза внутри английского разговора.
        assert_eq!(by(&["You say “добрый вечер” in the evening."], true), ["EN You say", "добрый вечер", "EN in the evening."]);
        assert_eq!(by(&["Opening Телеграм.", "Открываю свой Chrome."], true), ["EN Opening Телеграм.", "Открываю свой Chrome."]);
        assert!(reads_english("Opening the calculator.", false) && !reads_english("Google Chrome.", false) && reads_english("Done.", true) && reads_english("Opening Телеграм.", true) && !reads_english("Открываю свой Chrome.", true) && !reads_english("12:30", true));
    }
    #[test]
    fn asking_for_a_language() {
        for t in ["говори со мной по-английски", "Говори по английски.", "давай говорить по-английски", "отвечай на английском", "ты можешь говорить по-английски?", "ты говоришь по-английски?", "переключись на английский", "давай на английском", "перейди на английский язык", "поговори со мной на английском", "давай поговорим по-английски", "я хочу говорить по-английски", "Speak English", "Let's speak English.", "Can you speak English with me?", "Do you speak English?", "answer in English", "switch to English", "talk to me in English please"] {
            assert_eq!(asked(t), Some(true), "{t}");
        }
        for t in ["говори по-русски", "давай по-русски", "отвечай мне на русском", "speak Russian", "switch back to Russian"] {
            assert_eq!(asked(t), Some(false), "{t}");
        }
        for t in ["переведи на английский", "как будет кошка по-английски", "скажи привет по-английски", "расскажи сказку на английском", "открой английский", "английский", "переключись на модель", "translate this to English", "how do you say cat in Russian", "напиши письмо на английском", "английский словарь", "что такое английский язык"] {
            assert_eq!(asked(t), None, "{t}");
        }
    }
    #[test]
    fn phrases_are_translated_with_what_is_inside() {
        assert_eq!(en("Готово."), "Done.");
        assert_eq!(en("Открываю Хром."), "Opening Хром.");
        assert_eq!(en("Hello"), "Hello");
        assert_eq!(en("Совсем незнакомая фраза"), "Совсем незнакомая фраза");
        assert_eq!(en("Таймер на 2 минуты."), "Timer set for 2 minutes.");
        assert_eq!(en("Напомню завтра в 9:00: call mom."), "I’ll remind you tomorrow at 9:00: call mom.");
    }
    #[test]
    fn the_table_is_whole() {
        let rows: Vec<(String, String)> = serde_json::from_str(WORDS).unwrap();
        let mut seen = std::collections::HashSet::new();
        for (ru, en) in &rows {
            assert!(seen.insert(ru), "дважды: {ru}");
            assert!(!en.trim().is_empty() && !has_russian(en), "перевод: {ru} -> {en}");
            assert!(!ru.contains("{}{}"), "подстановки вплотную: {ru}");
            let (a, b) = (ru.matches("{}").count(), en.matches('{').count());
            assert_eq!(a, b, "подстановок не поровну: {ru} -> {en}");
        }
    }
}
