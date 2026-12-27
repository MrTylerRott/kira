//! Память о человеке: только то, что он сам попросил запомнить.

use super::store::{capital, next_id, now, stems, Store};
use crate::ru::{caps, cut, is, norm};
use crate::rx;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fact {
    pub id: u64,
    pub text: String,
    pub at: i64,
}

#[derive(Debug, PartialEq)]
pub enum Ask {
    Add(String),
    /// «запомни» и больше ничего
    Empty,
    List,
    Clear,
    Forget(String),
}

const MOST: usize = 200;
/// Сколько знаков памяти уходит модели вместе с просьбой: больше — медленнее каждый ответ.
const TOLD: usize = 1200;

pub fn parse(raw: &str) -> Option<Ask> {
    let s = norm(raw);
    if is(rx!(r"^(?:а )?(?:что|чего) ты (?:(?:обо мне|про меня|уже) )*(?:помнишь|знаешь обо мне|знаешь про меня|запомнил|запомнила)(?: обо мне| про меня)?$|^(?:покажи|открой) (?:свою )?память$"), &s) {
        return Some(Ask::List);
    }
    if is(rx!(r"^(?:забудь|сотри|удали) (?:все(?: обо мне| про меня| что (?:ты )?(?:помнишь|знаешь|запомнила?))?|(?:обо мне|про меня) все|(?:всю )?память)$"), &s) {
        return Some(Ask::Clear);
    }
    if let Some(m) = caps(rx!(r"^забудь(?: что| про| о том что| об| обо| о)? (.+)$"), &s) {
        let q = m[1].trim();
        return (!is(rx!(r"^(?:это|этом|этого|него|нее|них|я .*|не надо.*|команд.*)$"), q)).then(|| Ask::Forget(q.into()));
    }
    let m = caps(rx!(r"(?is)^\s*(?:пожалуйста,? )?(?:запомни|запиши в память)(?:\s*[,:—-]*\s*(?:что|вот что)?\s*[,:—-]*\s+(.+))?[.!\s]*$"), raw)?;
    let said = m.get(1).map_or("", |x| x.as_str()).trim().trim_end_matches(['.', '!']).trim();
    Some(if said.is_empty() || is(rx!(r"^(?:это|пожалуйста|меня)$"), &norm(said)) { Ask::Empty } else { Ask::Add(said.into()) })
}

/// Файл памяти не зашифрован, и его содержимое читает модель: секретам там не место.
pub fn secret(text: &str) -> bool {
    is(rx!(r"(?i)парол|пин-?код|cvv|cvc|номер (?:моей )?карт|код (?:из смс|подтвержд)|password|секретн\w+ (?:код|ключ|слов)"), text)
}

pub struct Memory(Store<Vec<Fact>>);

impl Memory {
    pub fn open(home: &Path) -> Self {
        Memory(Store::open(home, "memory.json"))
    }
    pub fn all(&self) -> Vec<Fact> {
        self.0.get()
    }
    pub fn add(&self, text: &str) -> Result<u64, String> {
        let text = capital(&cut(text.trim(), 300));
        if text.is_empty() {
            return Err("Что запомнить?".into());
        }
        if secret(&text) {
            return Err("Пароли и коды я не запоминаю: файл памяти не зашифрован.".into());
        }
        self.0.edit(|v| {
            v.retain(|f| norm(&f.text) != norm(&text));
            let id = next_id(v.iter().map(|f| f.id));
            v.push(Fact { id, text, at: now() });
            let extra = v.len().saturating_sub(MOST);
            v.drain(..extra);
            id
        })
    }
    pub fn put_back(&self, back: Vec<Fact>) -> Result<(), String> {
        self.0.edit(|v| {
            for f in back {
                if !v.iter().any(|x| x.id == f.id) {
                    v.push(f);
                }
            }
            v.sort_by_key(|f| f.id);
        })
    }
    pub fn remove(&self, ids: &[u64]) -> Result<Vec<Fact>, String> {
        self.0.edit(|v| {
            let (gone, left) = v.drain(..).partition(|f| ids.contains(&f.id));
            *v = left;
            gone
        })
    }
    /// Записи, где есть все главные слова просьбы; нет таких — где их больше половины.
    pub fn find(&self, q: &str) -> Vec<Fact> {
        let want = stems(q);
        if want.is_empty() {
            return vec![];
        }
        let mut hits: Vec<(usize, Fact)> = self.all().into_iter().map(|f| (want.iter().filter(|w| stems(&f.text).contains(w)).count(), f)).filter(|h| h.0 * 2 > want.len()).collect();
        let top = hits.iter().map(|h| h.0).max().unwrap_or(0);
        hits.retain(|h| h.0 == top);
        hits.into_iter().map(|h| h.1).collect()
    }
    /// Что сказать модели: сначала то, что похоже на просьбу, затем самое новое.
    pub fn told(&self, request: &str) -> String {
        let want = stems(request);
        let mut all: Vec<(usize, Fact)> = self.all().into_iter().map(|f| (stems(&f.text).iter().filter(|w| want.contains(w)).count(), f)).collect();
        all.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.id.cmp(&a.1.id)));
        let mut out = String::new();
        for (_, f) in all {
            if out.chars().count() + f.text.chars().count() > TOLD {
                break;
            }
            out += &format!("- {}\n", f.text.replace('\n', " "));
        }
        out
    }
}
