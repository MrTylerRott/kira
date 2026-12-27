//! Остановка: Esc дважды или мышь, которую человек взял рукой. То же, что в Windows и на Mac, другими функциями системы.
//!
//! В Wayland система не говорит программам ни о клавишах, ни о месте мыши в чужих окнах, поэтому там этих двух
//! способов нет. Остаются голос, кнопка в окне Киры и меню у часов. Своего ввода в Wayland у Киры тоже нет, и
//! выхватывать у неё мышь не приходится.

use super::x11::x;
use kira_core::screen::Guard;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FAR: f64 = 300.0;

struct Hand {
    home: (i32, i32),
    away: Option<Instant>,
    last: (i32, i32),
    still: Instant,
}
impl Hand {
    fn took(&mut self, at: (i32, i32), now: Instant) -> bool {
        if at != self.last {
            (self.last, self.still) = (at, now);
        }
        let (dx, dy) = ((at.0 - self.home.0) as f64, (at.1 - self.home.1) as f64);
        if dx * dx + dy * dy <= FAR * FAR {
            self.away = None;
            if now - self.still > Duration::from_secs(1) {
                self.home = at; // сполз и замер: теперь это его место
            }
            return false;
        }
        now - *self.away.get_or_insert(now) >= Duration::from_millis(350)
    }
}

struct St {
    why: Option<String>,
    paused: bool,
    own_esc: Instant,
    hand: Option<Hand>,
    done: bool,
}
pub struct Watch(Mutex<St>);

impl Watch {
    pub fn start(mouse: bool) -> Arc<Self> {
        let me = Arc::new(Watch(Mutex::new(St { why: None, paused: false, own_esc: Instant::now(), hand: None, done: false })));
        let Ok(x) = x() else { return me };
        let it = me.clone();
        std::thread::spawn(move || {
            let (mut taps, mut was): (Vec<Instant>, bool) = (vec![], false);
            loop {
                std::thread::sleep(Duration::from_millis(15));
                let (now, down, at) = (Instant::now(), x.escape(), x.cursor());
                let mut s = it.0.lock().unwrap();
                if s.done {
                    return;
                }
                if down && !was && now > s.own_esc {
                    taps.retain(|t| now - *t < Duration::from_secs(1));
                    taps.push(now);
                    if taps.len() >= 2 && s.why.is_none() {
                        s.why = Some("Остановился: вы дважды нажали Esc.".into());
                    }
                }
                was = down;
                if mouse && !s.paused && s.why.is_none() && s.hand.as_mut().is_some_and(|h| h.took(at, now)) {
                    s.why = Some("Остановился: вы взяли мышь.".into());
                }
            }
        });
        me
    }
    pub fn moving(&self, on: bool) {
        self.0.lock().unwrap().paused = on;
        if !on {
            self.expect();
        }
    }
    pub fn own_escape(&self) {
        self.0.lock().unwrap().own_esc = Instant::now() + Duration::from_millis(400);
    }
}

impl Guard for Watch {
    fn tripped(&self) -> Option<String> {
        self.0.lock().unwrap().why.clone()
    }
    fn trip(&self, why: &str) {
        self.0.lock().unwrap().why.get_or_insert(why.into());
    }
    fn expect(&self) {
        let Ok(x) = x() else { return };
        let (at, now) = (x.cursor(), Instant::now());
        self.0.lock().unwrap().hand = Some(Hand { home: at, away: None, last: at, still: now });
    }
    fn forget(&self) {
        self.0.lock().unwrap().hand = None;
    }
    fn pause(&self) {
        self.0.lock().unwrap().paused = true;
    }
    fn resume(&self) {
        self.expect();
        self.0.lock().unwrap().paused = false;
    }
    fn close(&self) {
        self.0.lock().unwrap().done = true;
    }
}
