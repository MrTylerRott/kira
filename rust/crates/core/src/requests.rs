//! Журнал запросов к моделям для «Монитора»: чем модель занята сейчас, последние запросы и итоги с запуска.
//! Набор показателей — как в мониторе Strata. Слова запросов сюда не попадают, только числа.

use serde::Serialize;
use std::collections::VecDeque;
use crate::guard::data::{self, Tag};
use crate::llm::Msg;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Request {
    pub id: u64,
    /// мс от 1970 года
    pub at: u64,
    pub model: String,
    /// reading | thinking | writing | done | stopped | max | error
    pub state: &'static str,
    /// всего токенов в запросе и сколько из них взято из прошлого разговора без перечитывания
    pub prompt: Option<u64>,
    pub reused: Option<u64>,
    /// сколько уже прочитано, пока идёт чтение
    pub read: Option<u64>,
    pub written: Option<u64>,
    pub limit: u64,
    pub read_tps: Option<f64>,
    pub write_tps: Option<f64>,
    pub first_s: Option<f64>,
    pub ms: u64,
    /// облачное подключение; пусто — модель на этом компьютере
    pub conn: &'static str,
    /// полезный размер просьбы, байт
    pub body: u64,
    /// сколько раз пришлось повторить
    pub again: u32,
    /// какая часть Киры просила
    pub who: &'static str,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Totals {
    pub requests: u64,
    pub prompt: u64,
    pub written: u64,
    pub reused: u64,
    /// запросов, где пригодилось прочитанное раньше
    pub reusing: u64,
    pub read_tps: Option<f64>,
    pub write_tps: Option<f64>,
    pub first_s: Option<f64>,
    #[serde(skip)]
    read_s: f64,
    #[serde(skip)]
    write_s: f64,
    #[serde(skip)]
    timed: (u64, u64),
    #[serde(skip)]
    firsts: (f64, u64),
}

#[derive(Default)]
struct Book {
    /// идущие облачные просьбы и их отметки об отмене
    live: Vec<(u64, &'static str, Arc<AtomicU8>)>,
    list: VecDeque<Request>,
    totals: Totals,
}
static BOOK: Mutex<Book> = Mutex::new(Book { live: Vec::new(), list: VecDeque::new(), totals: Totals { requests: 0, prompt: 0, written: 0, reused: 0, reusing: 0, read_tps: None, write_tps: None, first_s: None, read_s: 0.0, write_s: 0.0, timed: (0, 0), firsts: (0.0, 0) } });
static IDS: AtomicU64 = AtomicU64::new(1);
const KEEP: usize = 60;

pub fn active(state: &str) -> bool {
    matches!(state, "reading" | "thinking" | "writing")
}

/// Последние запросы, новые первыми, и итоги.
pub fn look() -> (Vec<Request>, Totals) {
    let b = BOOK.lock().unwrap();
    (b.list.iter().cloned().collect(), b.totals.clone())
}

/// Скорость прямо сейчас: пишет, читает.
pub fn pace() -> (Option<f64>, Option<f64>) {
    let b = BOOK.lock().unwrap();
    let of = |s: &str, f: fn(&Request) -> Option<f64>| b.list.iter().filter(|r| r.state == s).filter_map(f).reduce(|a, x| a + x);
    (of("writing", |r| r.write_tps).or(of("thinking", |r| r.write_tps)), of("reading", |r| r.read_tps))
}

/// Идущий запрос. Закрывается сам, даже если ответ бросили на полуслове.
pub struct Ticket {
    id: u64,
    began: Instant,
    end: &'static str,
    conn: &'static str,
    stop: Arc<AtomicU8>,
}
/// Отметки отмены: идёт, остановил человек, остановила защита.
const HUMAN: u8 = 1;
const GUARD: u8 = 2;

/// Просьба к облачной нейросети: чья, что в ней и сколько.
pub fn begin_to(conn: &'static str, model: &str, limit: u32, messages: &[Msg]) -> Ticket {
    let mut t = begin(model, limit);
    t.conn = conn;
    let mut tags = vec![];
    for m in messages {
        let size = m.content.len() as u32;
        match (m.tags.is_empty(), m.role) {
            (false, _) => tags.extend(m.tags.iter().copied()),
            (_, "system") => tags.push((Tag::System, size)),
            (_, "assistant") => tags.push((Tag::History, size)),
            _ => tags.push((Tag::Command, size)),
        }
        if let Some(i) = &m.image {
            tags.push((Tag::Screenshot, i.len() as u32));
        }
    }
    let body = messages.iter().map(|m| (m.content.len() + m.image.as_ref().map_or(0, |i| i.len())) as u64).sum();
    let who = messages.iter().rev().find_map(|m| Some(m.who).filter(|w| !w.is_empty())).unwrap_or("Просьба");
    t.edit(|r| (r.conn, r.body, r.who) = (conn, body, who));
    BOOK.lock().unwrap().live.push((t.id, conn, t.stop.clone()));
    if let Some(g) = crate::guard::center::here() {
        g.meter.gave(conn, &tags.iter().map(|t| (data::id(t.0), t.1)).collect::<Vec<_>>(), who);
    }
    t
}
/// Отменить просьбы подключений, которым больше нельзя. Чьи отменены.
pub fn cut(no: impl Fn(&str) -> bool) -> Vec<&'static str> {
    // Замок не держим, пока спрашиваем: решение берёт свои.
    let live = BOOK.lock().unwrap().live.clone();
    live.into_iter().filter(|l| no(l.1) && l.2.compare_exchange(0, GUARD, Ordering::SeqCst, Ordering::SeqCst).is_ok()).map(|l| l.1).collect()
}
/// Отменить одну просьбу по слову человека: чья она и последняя ли у этого подключения.
pub fn stop(id: u64) -> Option<(&'static str, bool)> {
    let b = BOOK.lock().unwrap();
    let l = b.live.iter().find(|l| l.0 == id)?;
    l.2.store(HUMAN, Ordering::SeqCst);
    Some((l.1, b.live.iter().filter(|x| x.1 == l.1).count() == 1))
}
/// Идущие облачные просьбы.
pub fn live(conn: &str) -> usize {
    BOOK.lock().unwrap().live.iter().filter(|l| l.1 == conn).count()
}

pub fn begin(model: &str, limit: u32) -> Ticket {
    let id = IDS.fetch_add(1, Ordering::SeqCst);
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let mut b = BOOK.lock().unwrap();
    b.list.push_front(Request { id, at, model: model.into(), state: "reading", limit: limit as u64, ..Default::default() });
    b.list.truncate(KEEP);
    Ticket { id, began: Instant::now(), end: "stopped", conn: "", stop: Default::default() }
}

impl Ticket {
    /// Почему ответ больше не нужен: отменил человек или защита.
    pub fn cut(&self) -> Option<crate::llm::Trouble> {
        use crate::llm::Trouble;
        match self.stop.load(Ordering::SeqCst) {
            0 => None,
            HUMAN => Some(Trouble::Off("Запрос отменён в разделе «Сетевая активность».".into())),
            _ => Some(Trouble::Guard(crate::guard::reason(self.conn).unwrap_or_else(|| "Сеть изменилась, и защита подключений остановила запрос. Повторите.".into()))),
        }
    }
    /// Не пустили до отправки: просьбы как бы и не было, её уже посчитали предотвращённой.
    pub fn refused(&mut self) {
        self.end = "error";
        self.conn = "";
        self.edit(|r| r.conn = "");
    }
    /// Дверь закрылась между разрешением и отправкой: это тоже предотвращённая просьба, а не ошибка.
    pub fn stopped_by(&mut self, e: &crate::llm::Trouble) {
        if matches!(e, crate::llm::Trouble::Guard(_)) && self.stop.load(Ordering::SeqCst) == 0 && !self.conn.is_empty() {
            if let (Some(g), Some(v)) = (crate::guard::center::here(), kira_guard::shut(self.conn)) {
                g.prevented(self.conn, &v);
            }
            self.refused();
        }
    }
    pub fn again(&self) {
        self.edit(|r| r.again += 1);
    }
    pub fn edit(&self, f: impl FnOnce(&mut Request)) {
        if let Some(r) = BOOK.lock().unwrap().list.iter_mut().find(|r| r.id == self.id) {
            f(r);
            r.ms = self.began.elapsed().as_millis() as u64;
        }
    }
    /// Сервер договорил, но причину конца не назвал.
    pub fn finished(&mut self) {
        if self.end == "stopped" {
            self.end = "done";
        }
    }
    /// Чем закончится: done | max | error. Без этого вызова — stopped.
    pub fn ends(&mut self, how: &'static str) {
        self.end = how;
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if self.stop.load(Ordering::SeqCst) != 0 {
            self.end = "stopped";
        }
        self.edit(|r| r.state = self.end);
        let mut b = BOOK.lock().unwrap();
        b.live.retain(|l| l.0 != self.id);
        let Some(r) = b.list.iter().find(|r| r.id == self.id).cloned() else { return };
        if let Some(g) = crate::guard::center::here().filter(|_| !r.conn.is_empty()) {
            g.meter.add(r.conn, |s| {
                s.asked += 1;
                match r.state { "done" | "max" => s.ok += 1, "stopped" => s.cancelled += 1, _ => s.failed += 1 }
                (s.retries, s.body) = (s.retries + r.again as u64, s.body + r.body);
                (s.tokens_in, s.tokens_out, s.tokens_cached) = (s.tokens_in + r.prompt.unwrap_or(0), s.tokens_out + r.written.unwrap_or(0), s.tokens_cached + r.reused.unwrap_or(0));
                s.counted += r.prompt.is_some() as u64;
                if let Some(f) = r.first_s {
                    (s.first_ms, s.firsts) = (s.first_ms + (f * 1000.0) as u64, s.firsts + 1);
                }
            });
        }
        let t = &mut b.totals;
        t.requests += 1;
        let (prompt, reused, written) = (r.prompt.unwrap_or(0), r.reused.unwrap_or(0), r.written.unwrap_or(0));
        t.prompt += prompt;
        t.reused += reused;
        t.reusing += (reused > 0) as u64;
        t.written += written;
        // Средние скорости — по времени работы, а не среднее из скоростей: короткий ответ не должен весить как длинный.
        if let Some(s) = r.read_tps.filter(|s| *s > 0.0) {
            let n = prompt.saturating_sub(reused);
            t.timed.0 += n;
            t.read_s += n as f64 / s;
        }
        if let Some(s) = r.write_tps.filter(|s| *s > 0.0) {
            t.timed.1 += written;
            t.write_s += written as f64 / s;
        }
        if let Some(f) = r.first_s {
            t.firsts = (t.firsts.0 + f, t.firsts.1 + 1);
        }
        let per = |n: u64, s: f64| (s > 0.0).then(|| n as f64 / s);
        (t.read_tps, t.write_tps) = (per(t.timed.0, t.read_s), per(t.timed.1, t.write_s));
        t.first_s = (t.firsts.1 > 0).then(|| t.firsts.0 / t.firsts.1 as f64);
    }
}
