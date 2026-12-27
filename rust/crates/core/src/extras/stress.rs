//! Ударения, которые поправил человек: «ударение в слове поняла на последний слог», «говори понялА».
//! Распознанная речь ударения не показывает, поэтому голосом называют слог, а в чате можно выделить букву.

use super::store::Store;
use crate::live::{mark, place, vowel, vowels, OWN};
use crate::ru::{caps, is, norm};
use crate::rx;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, PartialEq)]
pub enum Ask {
    /// слово и номер ударной гласной, с нуля
    Set(String, usize),
    /// слово названо, а место ударения — нет
    Where(String),
    /// такого слога в слове нет
    Beyond(String),
    Drop(String),
    List,
}

/// Слово, в котором ударение показано большой буквой или знаком: «понялА», «поня́ла».
fn shown(word: &str) -> Option<(String, usize)> {
    let c: Vec<char> = word.chars().filter(|c| c.is_alphabetic() || *c == '\u{301}').collect();
    let low = |c: &char| c.to_lowercase().next().unwrap_or(*c);
    let plain: String = c.iter().filter(|c| **c != '\u{301}').map(low).collect();
    if vowels(&plain) < 2 {
        return None;
    }
    // Большая первая буква — начало фразы, а не ударение: «Яблоко». А «Оба» целиком из больших — крик.
    let hit = c.iter().position(|c| *c == '\u{301}').and_then(|i| i.checked_sub(1)).or_else(|| {
        let up: Vec<usize> = (0..c.len()).filter(|i| c[*i].is_uppercase()).collect();
        (up.len() == 1 && up[0] > 0).then(|| up[0])
    })?;
    vowel(low(&c[hit])).then(|| (plain, c[..hit].iter().filter(|c| vowel(low(c))).count()))
}

const ORDER: [&str; 8] = ["перв", "втор", "трет", "четверт", "пят", "шест", "седьм", "восьм"];

pub fn parse(raw: &str) -> Option<Ask> {
    let s = norm(raw);
    if is(rx!(r"^(?:какие|покажи|перечисли) (?:мои |свои |исправленные )?ударения(?: ты (?:помнишь|знаешь))?$"), &s) {
        return Some(Ask::List);
    }
    if let Some(m) = caps(rx!(r"^(?:забудь|убери|удали|сбрось) (?:мое |свое )?ударение (?:в|для|на) (?:слов[оеа] )?(\w+)$"), &s) {
        return Some(Ask::Drop(m[1].into()));
    }
    // Человек показал ударение сам. Просьба должна быть о речи: иначе это просто слово с большой буквой.
    if is(rx!(r"\b(?:ударени\w*|говори\w*|произнос\w+|произнеси|скажи|правильно|надо|нужно|читай|читается)\b"), &s) {
        // «Говори понялА, а не пОняла», «не говори пОняла, говори понялА»: нужное — последнее, перед которым нет «не».
        let words: Vec<&str> = raw.split_whitespace().collect();
        let hits: Vec<(bool, (String, usize))> = words.iter().enumerate().filter_map(|(i, w)| Some((i > 0 && ["не", "вместо"].contains(&norm(words[i - 1]).as_str()), shown(w)?))).collect();
        if let Some((_, (w, at))) = hits.into_iter().rfind(|h| !h.0) {
            return Some(Ask::Set(w, at));
        }
    }
    let low = raw.to_lowercase().replace('\u{301}', "");
    let m = caps(rx!(r#"ударени\w*\s+(?:\w+\s+){0,2}?(?:в|на|для)\s+слов[оеа]\s*[«"“:]*\s*([а-яё-]+)"#), &low).or_else(|| caps(rx!(r#"слов[оеау]\s*[«"“:]*\s*([а-яё-]+)[»"”]?[\s,.:—–-]*(?:\w+\s+){0,3}?ударени"#), &low))?;
    let word = m[1].trim_matches('-').to_string();
    let all = vowels(&word);
    if all < 2 {
        return None;
    }
    let rest = norm(&low[m.get(0).map_or(0, |x| x.end())..]);
    if let Some(n) = caps(rx!(r"(перв|втор|трет|четверт|пят|шест|седьм|восьм|предпоследн|последн)\w* (?:слог|гласн\w+)|(\d)(?:-?\w{1,2})? (?:слог|гласн\w+)"), &rest) {
        let at = match n.get(1).map(|x| x.as_str()) {
            Some("последн") => all.checked_sub(1),
            Some("предпоследн") => all.checked_sub(2),
            Some(x) => ORDER.iter().position(|o| *o == x),
            None => n[2].parse::<usize>().ok().and_then(|x| x.checked_sub(1)),
        };
        return Some(at.filter(|a| *a < all).map_or(Ask::Beyond(word.clone()), |a| Ask::Set(word, a)));
    }
    // «на букву а»: годится, если такая буква в слове одна; «на последнюю а» — последняя из них.
    if let Some(n) = caps(rx!(r"на (?:(перв|последн)\w+ )?(?:букв\w+ |гласн\w+ )?([аеиоуыэюя])$"), &rest) {
        let c = n[2].chars().next()?;
        let hits: Vec<usize> = word.replace('ё', "е").chars().filter(|x| vowel(*x)).enumerate().filter(|x| x.1 == c).map(|x| x.0).collect();
        let at = match (n.get(1).map(|x| x.as_str()), hits.len()) {
            (_, 0) => return Some(Ask::Beyond(word)),
            (Some("последн"), _) => hits.last(),
            (Some(_), _) | (None, 1) => hits.first(),
            _ => None,
        };
        return Some(at.map_or(Ask::Where(word.clone()), |a| Ask::Set(word, *a)));
    }
    Some(Ask::Where(word))
}

/// Как показать слово человеку: «поняла́».
pub fn look(word: &str, at: usize) -> String {
    let m = mark(word, at);
    let mut out = String::new();
    let mut hit = false;
    for c in m.chars() {
        if c == '+' {
            hit = true;
            continue;
        }
        out.push(c);
        if std::mem::take(&mut hit) {
            out.push('\u{301}');
        }
    }
    out
}

pub struct Stress(Store<BTreeMap<String, usize>>);

impl Stress {
    pub fn open(home: &Path) -> Self {
        let s = Stress(Store::open(home, "stress.json"));
        s.tell();
        s
    }
    /// Голос читает свою копию: ему незачем знать о файле.
    fn tell(&self) {
        *OWN.write().unwrap() = self.0.get().into_iter().filter(|(w, at)| *at < vowels(w)).collect();
    }
    pub fn all(&self) -> Vec<(String, usize)> {
        self.0.get().into_iter().collect()
    }
    /// Прежнее ударение — чтобы вернуть.
    pub fn set(&self, word: &str, at: Option<usize>) -> Result<Option<usize>, String> {
        let word = word.to_lowercase();
        if at.is_some_and(|a| a >= vowels(&word)) {
            return Err("В этом слове нет такого слога.".into());
        }
        let was = self.0.edit(|m| match at {
            Some(a) => m.insert(word, a),
            None => m.remove(&word),
        })?;
        self.tell();
        Ok(was)
    }
    /// Из окна: «понялА», «поня́ла» или «понял+а».
    pub fn add(&self, text: &str) -> Result<(), String> {
        let t = text.trim();
        let (w, at) = place(&t.to_lowercase()).map(|a| (t.to_lowercase().replace('+', ""), a)).or_else(|| shown(t)).ok_or("Выделите ударную букву большой, например: понялА.")?;
        if !w.chars().all(|c| matches!(c, 'а'..='я' | 'ё' | '-')) {
            return Err("Напишите одно русское слово.".into());
        }
        self.set(&w, Some(at)).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_person_corrects_the_stress() {
        let set = |w: &str, a| Some(Ask::Set(w.into(), a));
        for t in ["Ударение в слове поняла на последний слог.", "Ставь ударение в слове «поняла» на третий слог", "в слове поняла ударение на последний слог", "Ты неправильно ставишь ударение в слове поняла, нужно на последний слог", "ударение в слове поняла на 3 слог", "ударение в слове поняла на букву а", "Говори понялА", "говори понялА, а не пОняла", "Не пОняла, правильно понялА", "Правильно говорить поняла\u{301}", "Не говори пОняла, говори понялА"] {
            assert_eq!(parse(t), set("поняла", 2), "{t}");
        }
        assert_eq!(parse("ударение в слове договор на предпоследний слог"), set("договор", 1));
        assert_eq!(parse("ударение в слове молоко на последнюю о"), set("молоко", 2));
        assert_eq!(parse("ударение в слове молоко на букву о"), Some(Ask::Where("молоко".into())));
        assert_eq!(parse("Ты неправильно ставишь ударение в слове поняла"), Some(Ask::Where("поняла".into())));
        assert_eq!(parse("ударение в слове дом на первый слог"), None);
        assert_eq!(parse("ударение в слове вода на пятый слог"), Some(Ask::Beyond("вода".into())));
        assert_eq!(parse("забудь ударение в слове поняла"), Some(Ask::Drop("поняла".into())));
        assert_eq!(parse("какие ударения ты помнишь"), Some(Ask::List));
        for t in ["Открой Телеграм", "Скажи, что такое ударение", "Напиши Ивану: Правильно, приезжай", "Надо купить iPhone", "Скажи ПРИВЕТ громко", "Нужно открыть OneDrive", "говори по-английски", "запомни, что меня зовут Иван"] {
            assert_eq!(parse(t), None, "{t}");
        }
        assert_eq!(look("поняла", 2), "поняла\u{301}");
    }
}
