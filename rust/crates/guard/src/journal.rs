//! Журнал событий защиты. Адресов в интернете, слов просьб и ключей здесь нет: только что случилось, с кем и в какой стране.

use crate::keep::{ms, Store};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    On,
    Off,
    /// сменился путь в интернет
    Network,
    Ip,
    Country,
    VpnOn,
    VpnOff,
    Dns,
    /// появилась или пропала дорога IPv6
    Six,
    CheckStart,
    CheckOk,
    CheckFail,
    Paused,
    Prevented,
    Cancelled,
    Restored,
    /// сеть подходит, ждём согласия человека
    Waiting,
    /// аварийная остановка и её снятие
    Stop,
    Resume,
    /// защита приостановлена на время и вернулась
    NapOn,
    NapOff,
    Mode,
    Profile,
    /// подключение добавлено, удалено или изменено
    Link,
    ToLocal,
    ToCloud,
    Rules,
    Countries,
    /// имитации
    Test,
    Error,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Info,
    Notice,
    Alert,
}
impl Kind {
    pub fn level(self) -> Level {
        match self {
            Kind::Paused | Kind::Stop | Kind::VpnOff | Kind::Error | Kind::CheckFail => Level::Alert,
            Kind::Network | Kind::Ip | Kind::Country | Kind::Dns | Kind::Six | Kind::Prevented | Kind::Cancelled | Kind::Waiting | Kind::Off | Kind::NapOn | Kind::ToLocal => Level::Notice,
            _ => Level::Info,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// мс от 1970 года
    pub at: u64,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conns: Vec<String>,
    /// код страны, название режима или причина
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// почему: состояние подключения в этот миг
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// что сделано и чем кончилось
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub act: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub done: String,
    /// сколько таких же подряд
    #[serde(default = "one")]
    pub times: u32,
}
fn one() -> u32 {
    1
}
/// Больше не храним, каким бы ни был срок.
const MOST: usize = 3000;
/// Одинаковое за это время — одна строка со счётчиком.
const TOGETHER: u64 = 60_000;

pub struct Journal {
    disk: Store<Vec<Entry>>,
    now: Mutex<Vec<Entry>>,
    dirty: AtomicBool,
    saved: Mutex<Instant>,
}
impl Journal {
    pub fn open(home: &Path) -> Self {
        let disk: Store<Vec<Entry>> = Store::open(home, "guard-log.json");
        let now = disk.get();
        Journal { disk, now: Mutex::new(now), dirty: AtomicBool::new(false), saved: Mutex::new(Instant::now()) }
    }
    pub fn add(&self, kind: Kind, conns: &[&str], note: &str) {
        self.tell(kind, conns, note, "", "", "");
    }
    /// То же с причиной, действием и результатом.
    pub fn tell(&self, kind: Kind, conns: &[&str], note: &str, why: &str, act: &str, done: &str) {
        let mut l = self.now.lock().unwrap();
        let at = ms();
        let same = |e: &Entry| e.kind == kind && e.note == note && e.why == why && e.conns.iter().map(String::as_str).eq(conns.iter().copied());
        // Повторы SDK и нестабильная сеть не должны превращать журнал в сплошные одинаковые строки.
        let join = matches!(kind, Kind::Prevented | Kind::CheckFail | Kind::Error).then(|| l.iter().rposition(|e| at.saturating_sub(e.at) < TOGETHER && same(e))).flatten();
        match join {
            Some(i) => l[i].times += 1,
            None => l.push(Entry { at, kind, conns: conns.iter().map(|c| c.to_string()).collect(), note: note.into(), why: why.into(), act: act.into(), done: done.into(), times: 1 }),
        }
        let extra = l.len().saturating_sub(MOST);
        l.drain(..extra);
        self.dirty.store(true, Ordering::SeqCst);
    }
    /// Новые первыми.
    pub fn all(&self) -> Vec<Entry> {
        self.now.lock().unwrap().iter().rev().cloned().collect()
    }
    pub fn clear(&self) -> Result<(), String> {
        self.now.lock().unwrap().clear();
        self.dirty.store(false, Ordering::SeqCst);
        self.disk.edit(Vec::clear)
    }
    /// Убрать старое и записать, если пора. keep: хранить ли на диске; force — сейчас же.
    pub fn tend(&self, days: u32, keep: bool, force: bool) {
        let edge = ms().saturating_sub(days as u64 * 86_400_000);
        {
            let mut l = self.now.lock().unwrap();
            let was = l.len();
            l.retain(|e| e.at >= edge);
            if l.len() != was {
                self.dirty.store(true, Ordering::SeqCst);
            }
        }
        if !keep {
            if !self.disk.get().is_empty() {
                let _ = self.disk.edit(Vec::clear);
            }
            return;
        }
        let mut saved = self.saved.lock().unwrap();
        if (force || saved.elapsed().as_secs() >= 10) && self.dirty.swap(false, Ordering::SeqCst) {
            *saved = Instant::now();
            let all = self.now.lock().unwrap().clone();
            if let Err(e) = self.disk.edit(|d| *d = all) {
                log::warn!("журнал защиты: {e}");
            }
        }
    }
}

/// Таблица для Excel: точка с запятой внутри поля и формулы не ломают её и ничего не запускают.
pub fn csv(rows: &[Vec<String>]) -> String {
    let cell = |s: &String| {
        let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.clone() };
        format!("\"{}\"", s.replace('"', "\"\""))
    };
    "\u{feff}".to_string() + &rows.iter().map(|r| r.iter().map(cell).collect::<Vec<_>>().join(";") + "\r\n").collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_joins_and_forgets() {
        let d = tempfile::tempdir().unwrap();
        let j = Journal::open(d.path());
        j.add(Kind::Network, &[], "");
        for _ in 0..50 {
            j.add(Kind::Prevented, &["claude"], "RU");
        }
        j.add(Kind::Prevented, &["openai"], "RU");
        let a = j.all();
        assert_eq!((a.len(), a[1].times, a[0].conns.clone()), (3, 50, vec!["openai".to_string()]));
        j.tend(7, true, true);
        assert_eq!(Journal::open(d.path()).all().len(), 3, "после перезапуска журнал на месте");
        // Старше срока — удаляется.
        j.now.lock().unwrap()[0].at -= 8 * 86_400_000;
        j.tend(7, true, true);
        assert_eq!(Journal::open(d.path()).all().len(), 2);
        // Человек не хочет хранить историю: на диске пусто.
        j.tend(7, false, true);
        assert_eq!((Journal::open(d.path()).all().len(), j.all().len()), (0, 2));
        j.clear().unwrap();
        assert!(j.all().is_empty());
    }
    #[test]
    fn tables_are_safe() {
        assert_eq!(csv(&[vec!["a;\"b\"".into(), "=1+1".into()]]), "\u{feff}\"a;\"\"b\"\"\";\"'=1+1\"\r\n");
    }
}
