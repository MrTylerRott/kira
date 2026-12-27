//! Игровой режим: когда заметить игру и когда считать, что она закончилась.

use crate::ru::{caps, norm};
use crate::rx;
use crate::screen::Game;
use std::time::{Duration, Instant};

/// Some(true) — включить, Some(false) — выключить.
pub fn parse(raw: &str) -> Option<bool> {
    let s = norm(raw);
    if crate::ru::is(rx!(r"^(?:верни|загрузи|запусти) модель(?: обратно| назад)?$|^я (?:доиграла?|закончила? играть|наигралс[ая]|наигралась)$"), &s) {
        return Some(false);
    }
    if crate::ru::is(rx!(r"^я (?:иду |буду |сажусь )?игра(?:ть|ю)$|^освободи видео(?:память|карту)$"), &s) {
        return Some(true);
    }
    let m = caps(rx!(r"^(включи|запусти|активируй|выключи|отключи|заверши|закончи) игровой режим$|^игровой режим( выключи| выключить)?$"), &s)?;
    Some(m.get(1).map_or(m.get(2).is_none(), |v| matches!(v.as_str(), "включи" | "запусти" | "активируй")))
}

/// Полноэкранное, но не игра.
pub const NOT_GAMES: [&str; 40] = [
    "chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "browser", "yandex", "chromium", "explorer", "vlc", "mpc-hc", "mpc-hc64", "mpc-be64", "potplayermini64", "kodi", "wmplayer", "video.ui", "movies & tv", "powerpnt", "winword",
    "excel", "acrobat", "acrord32", "foxitpdfreader", "obs64", "zoom", "teams", "ms-teams", "discord", "code", "devenv", "mstsc", "vmconnect", "virtualboxvm", "vmware", "photos", "applicationframehost", "lockapp", "strata",
];

const SURE: Duration = Duration::from_secs(8);
const GONE: Duration = Duration::from_secs(20);

/// Меню и заставки мелькают, поэтому игра должна продержаться на экране, а потом — точно закрыться.
#[derive(Default)]
pub struct Watch {
    seen: Option<(Game, Instant)>,
    pub playing: Option<Game>,
    away: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Same,
    Start(String),
    End,
}

impl Watch {
    /// now — полноэкранная игра в этот миг; alive — работает ли ещё процесс игры.
    pub fn step(&mut self, now: Option<Game>, alive: impl Fn(u32) -> bool, at: Instant) -> Step {
        if let Some(p) = &self.playing {
            // Свёрнутая игра — всё ещё игра: видеопамять занята.
            if alive(p.pid) {
                self.away = None;
                return Step::Same;
            }
            if at.duration_since(*self.away.get_or_insert(at)) >= GONE {
                (self.playing, self.away, self.seen) = (None, None, None);
                return Step::End;
            }
            return Step::Same;
        }
        let Some(g) = now.filter(|g| !NOT_GAMES.contains(&g.name.to_lowercase().as_str())) else {
            self.seen = None;
            return Step::Same;
        };
        match &self.seen {
            Some((s, since)) if s.pid == g.pid => {
                if at.duration_since(*since) >= SURE {
                    self.playing = Some(g.clone());
                    return Step::Start(g.name);
                }
            }
            _ => self.seen = Some((g, at)),
        }
        Step::Same
    }
}
