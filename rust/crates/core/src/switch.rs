//! Смена модели по просьбе: «переключись на Грок», «верни прежнюю модель», «включи модель на компьютере».

use crate::ru::{caps, is, latin, made, norm, number, ratio};
use crate::rx;

#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// та, что была до последней смены
    Before,
    /// своя, на этом компьютере
    Home,
    /// названа словами
    Named(String),
    /// просят сменить, но не говорят на какую, или спрашивают, какие есть
    List,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub to: To,
    /// для трудных задач, а не для команд
    pub hard: bool,
    /// слово «модель» прозвучало. Без него «переключись на хром» — это об окне, а не о модели.
    pub sure: bool,
}

pub fn parse(text: &str) -> Option<Ask> {
    if crate::brains::wants_hard(text).0 {
        return None; // «используй умную модель» — на одну просьбу
    }
    let s = crate::window::bare(text);
    let tail = rx!(r" для (?:голосовых |обычных )?(команд|просьб|трудных задач|сложных задач|трудного|сложного)(?!\w)");
    let hard = caps(tail, &s).is_some_and(|m| !["команд", "просьб"].contains(&&m[1]));
    let s = tail.replace(&s, "").into_owned();
    let ask = |to, sure| Some(Ask { to, hard, sure });
    const NOUN: &str = r"(?:модел\w+|нейросет\w+|нейронк\w+)";
    let verb = r"(?:переключи(?:сь|ть|ться)?|перей(?:ди|ти)|смени(?:ть)?|поменя(?:й|ть)|измени(?:ть)?|замени(?:ть)?|постав(?:ь|ить)|включи(?:ть)?|использ(?:уй|овать)|выб(?:ери|рать)|возьми|верни(?:сь)?|верн(?:уть|уться)|подключи(?:ть)?|запусти(?:ть)?|работа(?:й|ть)|переведи себя)";
    let re = |p: &str| made(&p.replace("{V}", verb).replace("{N}", NOUN));
    if is(rx!(r"^(?:какие|покажи|перечисли|назови)(?: у тебя| мне| все)?(?: есть| доступны| доступные)* (?:модели|нейросети)(?: (?:у тебя|у меня|есть|доступны|подключены|можно (?:выбрать|включить)|ты (?:знаешь|можешь включить)))*$"), &s)
        || is(&re(r"^{V}(?: свою| на)? (?:друг\w+ )?{N}$"), &s) && !is(rx!(r"^(?:верни|запусти|включи|подключи|поставь|возьми|используй) модель$"), &s)
    {
        return ask(To::List, true);
    }
    if is(&re(r"^{V}(?: обратно)?(?: на| к)? (?:предыдущ|прежн|прошл|стар)\w+ {N}$|^{V} {N} (?:на )?(?:предыдущую|прежнюю|прошлую|обратно|назад)$|^вернись (?:обратно )?к (?:предыдущей|прежней|прошлой)(?: {N})?$"), &s) {
        return ask(To::Before, true);
    }
    if is(&re(r"^{V}(?: обратно)?(?: на| к)? (?:локальн|домашн|сво|мо|компьютерн)\w+ (?:собственн\w+ |локальн\w+ )?{N}$|^{V}(?: обратно)?(?: на)? {N} (?:(?:на|с) (?:моем |этом |моего |этого )?(?:компьютер\w+|пк)|(?:на )?локальн\w+)$"), &s) {
        return ask(To::Home, true);
    }
    let named = |t: &str| Some(t.trim().to_string()).filter(|t| !t.is_empty() && t.split_whitespace().count() <= 7);
    if let Some(m) = caps(&re(r"^{V}(?: свою| мне)?(?: на)? {N} (?:на )?(.+)$"), &s) {
        return ask(To::Named(named(&m[1])?), true);
    }
    if let Some(m) = caps(&re(r"^{V}(?: на)? (.+?) {N}$"), &s) {
        return ask(To::Named(named(&m[1])?), true);
    }
    let m = caps(rx!(r"^(?:переключи(?:сь|ться)?|перей(?:ди|ти)|работай|вернись|вернуться|переведи себя) (?:обратно )?(?:на|через|к) (.+)$"), &s)?;
    ask(To::Named(named(&m[1])?), false)
}

/// Модель, на которую можно перейти.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    /// как её записать в настройки: local:путь, cli:имя, api:поставщик
    pub value: String,
    /// модель поставщика; пусто — та, что у него выбрана
    pub model: String,
    pub name: String,
    /// чья она: «Groq», «Strata»; пусто — файл на этом компьютере
    pub who: String,
}

/// Как названия моделей звучат по-русски. Распознаватель пишет их то слитно, то раздельно.
const HEARD: [(&str, &str); 41] = [
    ("чат джи пи ти", "gpt"), ("джи пи ти", "gpt"), ("чат джипити", "gpt"), ("чат гпт", "gpt"), ("джипити", "gpt"), ("чатгпт", "gpt"), ("гпт", "gpt"), ("жпт", "gpt"), ("о эс эс", "oss"), ("оэсэс", "oss"), ("осс", "oss"),
    ("джи эл эм", "glm"), ("джиэлэм", "glm"), ("глм", "glm"), ("зет аи", "z ai"), ("зет ай", "z ai"), ("зет эй ай", "z ai"), ("опен роутер", "openrouter"), ("опенроутер", "openrouter"), ("оупен эй ай", "openai"), ("опен аи", "openai"), ("опенаи", "openai"), ("оупенэйай", "openai"),
    ("дип сик", "deepseek"), ("дипсик", "deepseek"), ("квен", "qwen"), ("квэн", "qwen"), ("куэн", "qwen"), ("грок", "grok"), ("джемини", "gemini"), ("гемини", "gemini"), ("джеминай", "gemini"), ("джемма", "gemma"), ("гемма", "gemma"),
    ("клод", "claude"), ("хайку", "haiku"), ("сонет", "sonnet"), ("опус", "opus"), ("мистрал", "mistral"), ("флеш", "flash"), ("гугл", "google"),
];

/// Слова просьбы так, как они записаны в названиях: «квен девять» -> qwen, 9.
fn spoken(said: &str) -> Vec<String> {
    let mut s = format!(" {} ", norm(said));
    for (a, b) in HEARD {
        // Окончание может быть любым: «квена», «на клоде».
        s = made(&format!(r"(?<!\w){a}[а-я]{{0,2}}(?!\w)")).replace_all(&s, b).into_owned();
    }
    let skip = ["модель", "модели", "нейросеть", "версию", "версия", "от", "из", "через", "по", "подписке", "на", "в", "и", "с", "интернет", "поставщика", "мой", "мою", "свой", "миллиардов", "миллиарда", "б", "b"];
    s.split_whitespace().filter(|w| !skip.contains(w)).flat_map(|w| number(w).map_or_else(|| parts(w), |n| vec![n.to_string()])).collect()
}
/// Без слова «модель» названия сайтов и поисковиков — это сайты: «перейди на гугл».
fn site(said: &str) -> bool {
    is(rx!(r"^(?:на )?(?:гугл\w{0,2}|google|сайт .*|страниц\w .*|вкладк\w .*)$"), &norm(said))
}
/// В сказанном есть слово, а не одна цифра: «перейди на 4» — не о модели.
pub fn telling(said: &str) -> bool {
    !site(said) && spoken(said).iter().any(|w| w.len() >= 3 && !w.as_bytes()[0].is_ascii_digit())
}
/// «Qwen3.5-4B» -> qwen, 3, 5, 4, b.
fn parts(name: &str) -> Vec<String> {
    let (mut out, mut last): (Vec<String>, u8) = (vec![], 0);
    for c in latin(name).chars() {
        let kind = if c.is_ascii_digit() { 1 } else if c.is_alphanumeric() { 2 } else { 0 };
        match out.last_mut().filter(|_| kind == last && kind != 0) {
            Some(w) => w.push(c),
            None if kind != 0 => out.push(c.to_string()),
            None => {}
        }
        last = kind;
    }
    out
}
fn same(a: &str, b: &str) -> bool {
    // Groq и Grok на слух одинаковы: какой подключён, тот и подойдёт.
    a == b || (["grok", "groq"].contains(&a) && ["grok", "groq"].contains(&b)) || (a.len() >= 4 && !a.as_bytes()[0].is_ascii_digit() && ratio(a, b) >= 0.8)
}
/// Сколько слов названия лишние, если все сказанные в нём нашлись.
fn fits(said: &[String], name: &str) -> Option<usize> {
    let mut left = parts(name);
    for w in said {
        let i = left.iter().position(|x| same(w, x))?;
        left.remove(i);
    }
    Some(left.iter().filter(|x| *x != "b").count())
}

#[derive(Debug, PartialEq)]
pub enum Found<'a> {
    None,
    One(&'a Choice),
    /// подходит несколько: пусть человек уточнит
    Many(Vec<&'a Choice>),
}

pub fn find<'a>(said: &str, all: &'a [Choice]) -> Found<'a> {
    let said = spoken(said);
    if said.is_empty() {
        return Found::None;
    }
    // Назван только поставщик: его выбранная модель.
    let whose: Vec<&Choice> = all.iter().filter(|c| c.model.is_empty() && !c.who.is_empty() && fits(&said, &c.who).is_some()).collect();
    match whose.len() {
        0 => {}
        1 => return Found::One(whose[0]),
        _ => return Found::Many(whose),
    }
    let mut hits: Vec<(usize, &Choice)> = all.iter().filter_map(|c| {
        // «Квен на Groq»: слова могут быть и о модели, и о поставщике.
        let full = format!("{} {}", c.name, c.who);
        fits(&said, &c.name).or_else(|| fits(&said, &full)).map(|n| (n, c))
    }).collect();
    hits.sort_by_key(|h| h.0);
    let mut out: Vec<&Choice> = vec![];
    for (n, c) in &hits {
        // Названо полностью — вопросов нет. Та же модель может быть в списке дважды: ещё и как выбранная у поставщика.
        if (*n == 0 || hits[0].0 != 0) && !out.iter().any(|x| x.name == c.name && x.who == c.who) {
            out.push(c);
        }
    }
    match out.len() {
        0 => Found::None,
        1 => Found::One(out[0]),
        _ => Found::Many(out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all() -> Vec<Choice> {
        let c = |value: &str, model: &str, name: &str, who: &str| Choice { value: value.into(), model: model.into(), name: name.into(), who: who.into() };
        vec![
            c("local:a", "", "Qwen3.5-4B", ""), c("local:b", "", "Qwen3.5-9B-abliterated-vision", ""), c("cli:claude-haiku-5-5", "", "Claude Haiku 5.5", "Claude"), c("api:groq", "", "openai/gpt-oss-120b", "Groq"),
            c("api:groq", "openai/gpt-oss-120b", "openai/gpt-oss-120b", "Groq"), c("api:groq", "openai/gpt-oss-20b", "openai/gpt-oss-20b", "Groq"), c("api:groq", "qwen/qwen3.8-27b", "qwen/qwen3.8-27b", "Groq"),
            c("api:zai", "", "glm-5.4", "Z.ai GLM"), c("api:zai", "glm-5.4", "glm-5.4", "Z.ai GLM"), c("api:zai", "glm-4.7-flash", "glm-4.7-flash", "Z.ai GLM"),
        ]
    }
    #[test]
    fn understands_the_request() {
        let to = |t: &str| parse(t).map(|a| (a.to, a.sure));
        for t in ["Включи предыдущую модель", "верни прежнюю модель", "вернись к прошлой модели", "вернись к предыдущей", "переключись на предыдущую модель"] {
            assert_eq!(to(t), Some((To::Before, true)), "{t}");
        }
        for t in ["включи локальную модель", "переключись на свою модель", "используй модель на компьютере", "верни мою модель", "включи модель на моём компьютере"] {
            assert_eq!(to(t), Some((To::Home, true)), "{t}");
        }
        for t in ["смени модель", "поменяй модель", "можешь поменять модель?", "какие у тебя есть модели", "какие модели доступны", "переключись на другую модель", "покажи модели"] {
            assert!(to(t) == Some((To::List, true)), "{t}: {:?}", to(t));
        }
        for (t, name) in [("смени модель на квен", "квен"), ("переключи модель на Грок", "грок"), ("поставь модель Qwen3.5-9B", "qwen3.5-9b"), ("включи модель джемини", "джемини"), ("включи грок модель", "грок"), ("ты можешь поменять модель на грок?", "грок"), ("поменяй свою модель на клод хайку", "клод хайку")] {
            assert_eq!(to(t), Some((To::Named(name.into()), true)), "{t}");
        }
        assert_eq!(to("переключись на грок"), Some((To::Named("грок".into()), false)));
        assert_eq!(parse("поставь модель квен для трудных задач"), Some(Ask { to: To::Named("квен".into()), hard: true, sure: true }));
        assert_eq!(parse("смени модель для команд на квен").map(|a| (a.to, a.hard)), Some((To::Named("квен".into()), false)));
        for t in ["используй умную модель", "подключи большую модель и ответь", "верни модель", "какую модель ты посоветуешь", "какая у тебя модель", "открой хром", "смени обои", "какие модели машин самые надёжные", "включи музыку", "верни как было"] {
            assert_eq!(to(t), None, "{t}");
        }
    }
    #[test]
    fn a_site_is_not_a_model() {
        for t in ["гугл", "Google", "гугле", "4", "сайт клода", "страницу 9"] {
            assert!(!telling(t), "{t}");
        }
        for t in ["грок", "квен", "гугл джемини", "клод", "гпт осс 20"] {
            assert!(telling(t), "{t}");
        }
    }
    #[test]
    fn finds_the_named_model() {
        let all = all();
        let one = |t: &str| match find(t, &all) { Found::One(c) => format!("{}|{}", c.value, c.model), Found::Many(m) => format!("много {}", m.len()), Found::None => "нет".into() };
        for (t, want) in [
            ("грок", "api:groq|"), ("Groq", "api:groq|"), ("квен девять", "local:b|"), ("квен 4", "local:a|"), ("Qwen3.5-9B", "local:b|"), ("квен 27", "api:groq|qwen/qwen3.8-27b"), ("клод хайку", "cli:claude-haiku-5-5|"), ("клод", "cli:claude-haiku-5-5|"),
            ("джи пи ти 20", "api:groq|openai/gpt-oss-20b"), ("гпт осс 120", "api:groq|"), ("глм флеш", "api:zai|glm-4.7-flash"), ("glm 4.7 flash", "api:zai|glm-4.7-flash"), ("квен на грок", "api:groq|qwen/qwen3.8-27b"), ("зет аи", "api:zai|"),
            ("квен", "много 3"), ("глм 5 4", "api:zai|"), ("квен 3 5", "много 2"), ("хром", "нет"), ("вкладку", "нет"), ("сайт озон", "нет"), ("ютуб", "нет"), ("", "нет"),
        ] {
            assert_eq!(one(t), want, "{t}");
        }
    }
}
