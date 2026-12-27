//! Свои команды: одна фраза запускает несколько шагов.

use super::store::{next_id, Store};
use crate::instant;
use crate::ru::{caps, cut, is, norm, ratio};
use crate::rx;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// say — фраза, как если бы её сказали; path — файл или папка, выбранные в окне
    pub kind: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Own {
    pub id: u64,
    pub phrase: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, PartialEq)]
pub enum Ask {
    Make(String, Vec<Step>),
    /// просили команду, но шагов не разобрать
    Unclear,
    List,
    Drop(String),
}

const VERBS: &str = r"открой|открывай|запусти|запускай|включи|включай|выключи|поставь|сделай|закрой|сверни|разверни|нажми|найди|зайди|перейди|напечатай|покажи|громкость|пауза|паузу|таймер|напомни|прочитай|скажи|перейди|обнови";

/// «открой хром, телеграм и поставь громкость 30» -> три шага; без глагола шаг берёт прежний.
pub fn steps(text: &str) -> Vec<Step> {
    let starts = |s: &str| caps(rx!(&format!(r"^(?:{VERBS})(?!\w)")), &norm(s)).map(|m| m[0].to_string());
    let mut out: Vec<Step> = vec![];
    let mut verb = String::from("открой");
    for part in rx!(r"(?i)\s*[,;]\s*(?:а |и )?(?:потом |затем |после этого )?|\s+(?:и|а)?\s*(?:потом|затем)\s+|\s+и\s+").split(text).flatten() {
        let part = part.trim().trim_end_matches(['.', '!']).trim();
        if part.is_empty() {
            continue;
        }
        let said = match starts(part) {
            Some(v) => {
                verb = v;
                part.to_string()
            }
            None if out.is_empty() => return vec![],
            None => format!("{verb} {part}"),
        };
        out.push(Step { kind: "say".into(), text: said });
    }
    out
}

pub fn parse(raw: &str) -> Option<Ask> {
    let s = norm(raw);
    if is(rx!(r"^(?:какие|что за) (?:у (?:меня|тебя) )?(?:есть )?(?:мои |свои |мои свои )?команды(?: есть| у (?:меня|тебя))?$|^(?:покажи|перечисли) (?:мои|свои) команды$"), &s) {
        return Some(Ask::List);
    }
    if let Some(m) = caps(rx!(r"^(?:забудь|удали|убери) (?:мою |свою )?команду (.+)$"), &s) {
        return Some(Ask::Drop(m[1].into()));
    }
    let m = caps(rx!(r"(?is)^\s*(?:(?:запомни|добавь|создай|сделай|новая)\s+(?:мою |свою |новую )?команд[ауы][:,]?\s*)?(?:когда|если)\s+(?:я\s+)?(?:скажу|говорю|говорят)\s*[:,]?\s*(.+)$"), raw)
        .or_else(|| caps(rx!(r"(?is)^\s*(?:запомни|добавь|создай|новая)\s+(?:мою |свою |новую )?команд[ауы]\s*[:,]?\s*(.+)$"), raw))?;
    let rest = m[1].trim();
    // Граница фразы: кавычки, запятая или первый глагол-действие.
    let cut_at = caps(rx!(r#"(?s)^["«“]([^"»”]+)["»”]\s*[,:—–-]*\s*(?:то |тогда )?(.+)$"#), rest)
        .or_else(|| caps(rx!(r"(?s)^(.+?)\s*[,:—–-]+\s+(?:то |тогда )?(.+)$"), rest))
        .or_else(|| caps(rx!(&format!(r"(?is)^(.+?)\s+(?:то |тогда )?((?:{VERBS})\s.+)$")), rest));
    let Some(c) = cut_at else { return Some(Ask::Unclear) };
    let steps = steps(&c[2]);
    Some(if steps.is_empty() { Ask::Unclear } else { Ask::Make(c[1].trim().into(), steps) })
}

/// Годится ли фраза: служебные слова должны работать всегда.
pub fn fit(phrase: &str) -> Result<(), String> {
    let p = norm(phrase);
    if p.chars().count() < 4 {
        return Err("Фраза слишком короткая: нужно хотя бы четыре буквы.".into());
    }
    if p.chars().count() > 80 {
        return Err("Фраза слишком длинная.".into());
    }
    if instant::stop(&p) || instant::shush(&p) || instant::yes(&p) || instant::yes_voice(&p) || instant::no(&p) || instant::bye(&p) || instant::repeat(&p) {
        return Err("Это служебное слово: оно должно работать всегда. Выберите другую фразу.".into());
    }
    Ok(())
}

pub struct Commands(Store<Vec<Own>>);

impl Commands {
    pub fn open(home: &Path) -> Self {
        Commands(Store::open(home, "commands.json"))
    }
    pub fn all(&self) -> Vec<Own> {
        self.0.get()
    }
    /// Команда по сказанной фразе; распознаватель может ошибиться в букве.
    pub fn find(&self, said: &str) -> Option<Own> {
        let s = norm(said);
        let all = self.all();
        let words = s.split_whitespace().count();
        all.iter().find(|o| norm(&o.phrase) == s).or_else(|| all.iter().find(|o| {
            let p = norm(&o.phrase);
            p.chars().count() >= 7 && p.split_whitespace().count() == words && ratio(&p, &s) >= 0.88
        })).cloned()
    }
    pub fn save(&self, id: Option<u64>, phrase: &str, steps: Vec<Step>) -> Result<u64, String> {
        fit(phrase)?;
        let steps: Vec<Step> = steps.into_iter().filter(|s| !s.text.trim().is_empty()).map(|s| Step { kind: if s.kind == "path" { "path".into() } else { "say".into() }, text: cut(s.text.trim(), 400) }).take(20).collect();
        if steps.is_empty() {
            return Err("Добавьте хотя бы один шаг.".into());
        }
        let phrase = phrase.trim().trim_end_matches(['.', ',', '!']).to_string();
        if self.all().iter().any(|o| Some(o.id) != id && norm(&o.phrase) == norm(&phrase)) {
            return Err(format!("Команда «{phrase}» уже есть."));
        }
        self.0.edit(|v| match id.and_then(|i| v.iter().position(|o| o.id == i)) {
            Some(i) => {
                (v[i].phrase, v[i].steps) = (phrase, steps);
                v[i].id
            }
            None => {
                let id = next_id(v.iter().map(|o| o.id));
                v.push(Own { id, phrase, steps });
                id
            }
        })
    }
    pub fn remove(&self, id: u64) -> Result<Option<Own>, String> {
        self.0.edit(|v| v.iter().position(|o| o.id == id).map(|i| v.remove(i)))
    }
    pub fn put_back(&self, o: Own) -> Result<(), String> {
        self.0.edit(|v| if !v.iter().any(|x| x.id == o.id) { v.push(o) })
    }
}
