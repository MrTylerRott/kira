//! «Ты сделала не то»: просьба и действия, которые не подошли. Лежат только на этом компьютере; показать, скопировать или
//! удалить их может только сам человек. По ним видно, какие просьбы Кира понимает плохо.

use crate::extras::store;
use crate::ru::{cut, is, norm};
use crate::rx;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const KEEP: usize = 200;

/// Последняя просьба: что сказали, что сделано, что ответила.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub said: String,
    pub did: Vec<String>,
    pub answer: String,
    /// на чём она работала
    pub model: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Miss {
    pub at: i64,
    pub version: String,
    #[serde(flatten)]
    pub turn: Turn,
    /// что нужно было сделать, если человек объяснил
    #[serde(default)]
    pub meant: String,
}

pub struct Misses {
    path: PathBuf,
    all: Mutex<Vec<Miss>>,
}

impl Misses {
    pub fn open(home: &Path) -> Self {
        let path = home.join("misses.json");
        let all = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Misses { path, all: Mutex::new(all) }
    }
    fn save(&self, all: &[Miss]) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(all).map_err(|e| e.to_string())?;
        store::write(&self.path.with_extension("tmp"), &self.path, &bytes).map_err(|e| format!("Запись не сохранилась: {e}"))
    }
    pub fn add(&self, turn: Turn) -> Result<(), String> {
        let mut all = self.all.lock().unwrap();
        // Кнопку нажали дважды или сказали то же голосом.
        if all.last().is_some_and(|m| m.turn == turn && store::now() - m.at < 600) {
            return Ok(());
        }
        all.push(Miss { at: store::now(), version: env!("CARGO_PKG_VERSION").into(), turn, meant: String::new() });
        let extra = all.len().saturating_sub(KEEP);
        all.drain(..extra);
        self.save(&all)
    }
    /// Человек объяснил последнюю неудачу другими словами.
    pub fn meant(&self, text: &str) {
        let mut all = self.all.lock().unwrap();
        if let Some(m) = all.last_mut().filter(|m| m.meant.is_empty()) {
            m.meant = cut(text, 400);
            if let Err(e) = self.save(&all) {
                log::warn!("{e}");
            }
        }
    }
    pub fn clear(&self) -> Result<(), String> {
        let mut all = self.all.lock().unwrap();
        all.clear();
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Записи не удалились: {e}")),
            _ => Ok(()),
        }
    }
    pub fn all(&self) -> Vec<Miss> {
        self.all.lock().unwrap().clone()
    }
    /// Всё одним текстом, чтобы скопировать.
    pub fn text(&self) -> String {
        self.all().iter().map(|m| {
            let did = if m.turn.did.is_empty() { "ничего".to_string() } else { m.turn.did.join("\n  ") };
            let meant = if m.meant.is_empty() { String::new() } else { format!("\nНужно было: {}", m.meant) };
            format!("Просьба: {}\nСделано:\n  {did}\nОтвет: {}{meant}\nКира {}. {}", m.turn.said, m.turn.answer, m.version, m.turn.model)
        }).collect::<Vec<_>>().join("\n\n")
    }
}

/// «Ты сделала не то», «неправильно», «я не это просил».
pub fn asked(text: &str) -> bool {
    is(rx!(r"^(?:нет )?(?:(?:кира )?(?:ты )?(?:опять |снова )?(?:сделал|понял|включил|открыл|выключил|нажал|закрыл|нашл|наш[её]л)а? (?:меня )?(?:не то|не ту|не так|неправильно|неверно|не это)|я (?:просила?|говорила?|сказала?) не (?:это|об этом|про это)|я не (?:это|об этом|то) (?:просила?|говорила?)|(?:это )?не то(?: что (?:нужно|надо|я просила?))?|(?:это )?неправильно|ты меня не (?:так|правильно) поняла?|ты меня неправильно поняла?)$"), &norm(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kept_here_and_erased_on_request() {
        let dir = tempfile::tempdir().unwrap();
        let m = Misses::open(dir.path());
        let t = Turn { said: "выключи музыку".into(), did: vec!["volume 0 -> ок".into()], answer: "Готово.".into(), model: "GPT-6-Luna".into() };
        m.add(t.clone()).unwrap();
        m.add(t).unwrap();
        m.meant("поставь Spotify на паузу");
        let again = Misses::open(dir.path());
        assert_eq!(again.all().len(), 1);
        let s = again.text();
        assert!(s.contains("Просьба: выключи музыку") && s.contains("volume 0 -> ок") && s.contains("Нужно было: поставь Spotify на паузу"), "{s}");
        again.clear().unwrap();
        assert!(Misses::open(dir.path()).all().is_empty() && !dir.path().join("misses.json").exists());
    }
    #[test]
    fn complaints() {
        for t in ["Ты сделала не то.", "не то", "Неправильно", "я не это просил", "Нет, ты поняла меня неправильно", "Ты меня неправильно поняла", "Кира, ты включила не ту"] {
            assert!(asked(t), "{t}");
        }
        for t in ["сделай не так громко", "что я сделала не то", "не то чтобы", "включи музыку", "почему неправильно"] {
            assert!(!asked(t), "{t}");
        }
    }
}
