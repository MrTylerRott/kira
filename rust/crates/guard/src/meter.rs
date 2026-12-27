//! Счётчики монитора: сколько просили, сколько байтов ушло и пришло, что именно уходило. По десятиминуткам, не дольше 30 дней.
//!
//! Работает и при выключенной защите. Байты считает дверь — это весь обмен вместе с шифрованием; размер самой просьбы считаем отдельно.

use crate::keep::{ms, Store};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

pub const STEP: u64 = 600_000;
const KEEP: u64 = 30 * 86_400_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sum {
    /// просьбы к моделям
    pub asked: u64,
    pub ok: u64,
    pub failed: u64,
    /// отменил человек или защита
    pub cancelled: u64,
    /// просьбы, остановленные до отправки
    pub prevented: u64,
    /// попытки соединиться, которые не пустила дверь: одна просьба может пробовать много раз
    pub refused: u64,
    pub retries: u64,
    /// служебные обращения: вход, список моделей, проверка ключа
    pub service: u64,
    pub sent: u64,
    pub got: u64,
    /// полезный размер просьб
    pub body: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub tokens_cached: u64,
    /// по скольким просьбам нейросеть назвала число токенов
    pub counted: u64,
    pub first_ms: u64,
    pub firsts: u64,
}
impl Sum {
    fn add(&mut self, x: &Sum) {
        for (a, b) in [(&mut self.asked, x.asked), (&mut self.ok, x.ok), (&mut self.failed, x.failed), (&mut self.cancelled, x.cancelled), (&mut self.prevented, x.prevented), (&mut self.refused, x.refused), (&mut self.retries, x.retries), (&mut self.service, x.service), (&mut self.sent, x.sent), (&mut self.got, x.got), (&mut self.body, x.body), (&mut self.tokens_in, x.tokens_in), (&mut self.tokens_out, x.tokens_out), (&mut self.tokens_cached, x.tokens_cached), (&mut self.counted, x.counted), (&mut self.first_ms, x.first_ms), (&mut self.firsts, x.firsts)] {
            *a += b;
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Given {
    pub last: u64,
    pub times: u64,
    pub bytes: u64,
    /// какая часть Киры отправила в последний раз
    pub who: String,
}
type By<T> = BTreeMap<String, T>;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    /// начало десятиминутки (в шагах) → подключение → суммы
    steps: BTreeMap<u64, By<Sum>>,
    /// подключение → вид сведений → что ушло
    given: By<By<Given>>,
    last: By<u64>,
    hosts: By<Vec<String>>,
}
pub struct Meter {
    disk: Store<Book>,
    now: Mutex<Book>,
    session: Mutex<By<Sum>>,
    dirty: AtomicBool,
    saved: Mutex<Instant>,
}
impl Meter {
    pub fn open(home: &Path) -> Self {
        let disk: Store<Book> = Store::open(home, "guard-use.json");
        let now = disk.get();
        Meter { disk, now: Mutex::new(now), session: Default::default(), dirty: AtomicBool::new(false), saved: Mutex::new(Instant::now()) }
    }
    pub fn add(&self, conn: &str, f: impl Fn(&mut Sum)) {
        let at = ms();
        let mut b = self.now.lock().unwrap();
        f(b.steps.entry(at / STEP).or_default().entry(conn.into()).or_default());
        b.last.insert(conn.into(), at);
        f(self.session.lock().unwrap().entry(conn.into()).or_default());
        self.dirty.store(true, Ordering::SeqCst);
    }
    pub fn host(&self, conn: &str, host: &str) {
        let mut b = self.now.lock().unwrap();
        let l = b.hosts.entry(conn.into()).or_default();
        if !l.iter().any(|h| h == host) {
            l.push(host.into());
            l.sort();
            l.truncate(20);
            self.dirty.store(true, Ordering::SeqCst);
        }
    }
    pub fn gave(&self, conn: &str, tags: &[(&'static str, u32)], who: &str) {
        let mut b = self.now.lock().unwrap();
        let l = b.given.entry(conn.into()).or_default();
        let mut seen = vec![];
        for (t, n) in tags.iter().filter(|t| t.1 > 0) {
            let g = l.entry((*t).into()).or_default();
            (g.last, g.bytes, g.who) = (ms(), g.bytes + *n as u64, who.into());
            // Одна просьба — одна передача, сколько бы кусков этого вида в ней ни было.
            if !seen.contains(t) {
                g.times += 1;
                seen.push(*t);
            }
        }
        self.dirty.store(true, Ordering::SeqCst);
    }
    /// Суммы по подключениям за время [from, to), мс.
    pub fn over(&self, from: u64, to: u64) -> By<Sum> {
        let mut out = By::<Sum>::new();
        for (_, by) in self.now.lock().unwrap().steps.range(from / STEP..to.div_ceil(STEP).max(from / STEP + 1)) {
            by.iter().for_each(|(c, s)| out.entry(c.clone()).or_default().add(s));
        }
        out
    }
    pub fn session(&self) -> By<Sum> {
        self.session.lock().unwrap().clone()
    }
    /// Точки графика: начало отрезка, просьб, отправлено, получено.
    pub fn chart(&self, from: u64, to: u64, parts: u64) -> Vec<(u64, u64, u64, u64)> {
        let b = self.now.lock().unwrap();
        let wide = ((to.saturating_sub(from)) / parts.max(1)).max(STEP).next_multiple_of(STEP);
        let start = from / STEP * STEP;
        (0..(to.saturating_sub(start)).div_ceil(wide).min(400)).map(|i| {
            let a = start + i * wide;
            let mut s = Sum::default();
            b.steps.range(a / STEP..(a + wide) / STEP).flat_map(|x| x.1.values()).for_each(|x| s.add(x));
            (a, s.asked, s.sent, s.got)
        }).collect()
    }
    pub fn given(&self) -> By<By<Given>> {
        self.now.lock().unwrap().given.clone()
    }
    pub fn last(&self) -> By<u64> {
        self.now.lock().unwrap().last.clone()
    }
    pub fn hosts(&self) -> By<Vec<String>> {
        self.now.lock().unwrap().hosts.clone()
    }
    pub fn clear(&self) -> Result<(), String> {
        *self.now.lock().unwrap() = Book::default();
        self.session.lock().unwrap().clear();
        self.dirty.store(false, Ordering::SeqCst);
        self.disk.edit(|b| *b = Book::default())
    }
    pub fn tend(&self, force: bool) {
        let mut saved = self.saved.lock().unwrap();
        if (force || saved.elapsed().as_secs() >= 60) && self.dirty.swap(false, Ordering::SeqCst) {
            *saved = Instant::now();
            let all = {
                let mut b = self.now.lock().unwrap();
                let edge = ms().saturating_sub(KEEP) / STEP;
                b.steps = b.steps.split_off(&edge);
                b.clone()
            };
            if let Err(e) = self.disk.edit(|d| *d = all) {
                log::warn!("счётчики монитора: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums_periods_and_restart() {
        let d = tempfile::tempdir().unwrap();
        let m = Meter::open(d.path());
        m.add("openai", |s| { s.asked += 1; s.sent += 100; s.got += 900 });
        m.add("openai", |s| s.asked += 1);
        m.add("claude", |s| s.prevented += 3);
        m.gave("openai", &[("command", 10), ("command", 5), ("screenshot", 0)], "просьба");
        m.host("openai", "api.openai.com");
        m.host("openai", "api.openai.com");
        let now = ms();
        let s = m.over(now - 3_600_000, now);
        assert_eq!((s["openai"].asked, s["openai"].sent, s["claude"].prevented), (2, 100, 3));
        assert!(m.over(now - 7_200_000, now - 3_600_000).is_empty());
        let g = m.given();
        assert_eq!((g["openai"]["command"].times, g["openai"]["command"].bytes, g["openai"].len()), (1, 15, 1));
        let c = m.chart(now - 3_600_000, now, 6);
        assert_eq!((c.iter().map(|x| x.1).sum::<u64>(), c.iter().map(|x| x.3).sum::<u64>()), (2, 900), "{c:?}");
        m.tend(true);
        let again = Meter::open(d.path());
        assert_eq!(again.over(now - 1000, now)["openai"].asked, 2);
        assert!(again.session().is_empty() && again.hosts()["openai"] == ["api.openai.com"]);
        // Старше 30 дней не храним.
        again.now.lock().unwrap().steps.insert((now - KEEP) / STEP - 5, Default::default());
        again.add("openai", |s| s.asked += 1);
        again.tend(true);
        assert_eq!(Meter::open(d.path()).now.lock().unwrap().steps.len(), 1);
        again.clear().unwrap();
        assert!(Meter::open(d.path()).given().is_empty());
    }
}
