//! Остановка: Esc дважды или мышь, которую человек взял рукой.

use super::cursor;
use kira_core::screen::Guard;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

/// Рукой мышь уводят далеко и надолго. От толчка стола курсор дрожит возле прежнего места.
pub struct Hand {
    home: (i32, i32),
    far: f64,
    away: Option<Instant>,
    last: (i32, i32),
    still: Instant,
}

impl Hand {
    pub fn new(at: (i32, i32), scale: f64, now: Instant) -> Self {
        Hand { home: at, far: 300.0 * scale, away: None, last: at, still: now }
    }
    pub fn took(&mut self, at: (i32, i32), now: Instant) -> bool {
        if at != self.last {
            (self.last, self.still) = (at, now);
        }
        let (dx, dy) = ((at.0 - self.home.0) as f64, (at.1 - self.home.1) as f64);
        if dx * dx + dy * dy <= self.far * self.far {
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
        let it = me.clone();
        std::thread::spawn(move || {
            unsafe { GetAsyncKeyState(0x1B) };
            let (mut taps, mut was): (Vec<Instant>, bool) = (vec![], false);
            loop {
                std::thread::sleep(Duration::from_millis(20));
                let now = Instant::now();
                let down = unsafe { GetAsyncKeyState(0x1B) } as u16 & 0x8001 != 0;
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
                if mouse && !s.paused && s.why.is_none() && s.hand.as_mut().is_some_and(|h| h.took(cursor(), now)) {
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
        let scale = unsafe { GetDpiForSystem() } as f64 / 96.0;
        self.0.lock().unwrap().hand = Some(Hand::new(cursor(), scale, Instant::now()));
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
