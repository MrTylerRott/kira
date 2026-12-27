//! Журнал своих действий: «верни как было».

use crate::ru::{is, norm};
use crate::rx;
use crate::screen::{App, Desktop, Place, Res};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub fn asked(raw: &str) -> bool {
    is(rx!(r"^(?:верни (?:все )?как было|верни (?:все )?(?:назад|обратно)|сделай как было|(?:отмени|верни) (?:свое |твое )?последнее(?: свое)? действие|отмени (?:то )?что (?:ты )?сделала?|верни (?:это|окно) (?:обратно|назад))$"), &norm(raw))
}

/// Как вернуть одно действие.
pub enum Back {
    Volume(u32, bool),
    /// клавиши в том же окне; 0 — в любом
    Keys(isize, String),
    /// стереть напечатанное, пока курсор в том же поле того же окна: окно, сколько знаков, поле
    Erase(isize, usize, String),
    Place(Place),
    /// закрыть программу, которую сами запустили
    Close(App),
    Reopen(Place),
    /// новая вкладка в браузере
    Tab,
    PowerOff,
    Do(Box<dyn FnOnce() -> Result<(), String> + Send>),
    /// этого вернуть нельзя
    Never,
}

struct Deed {
    what: String,
    back: Back,
}
#[derive(Default)]
struct Group {
    title: String,
    deeds: Vec<Deed>,
}

const DEEP: usize = 20;

#[derive(Default)]
pub struct Journal {
    pub on: AtomicBool,
    groups: Mutex<Vec<Group>>,
    fresh: AtomicBool,
}

impl Journal {
    pub fn on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }
    /// Новая просьба: её действия вернутся вместе.
    pub fn begin(&self, title: &str) {
        if !self.on() {
            return;
        }
        let mut g = self.groups.lock().unwrap();
        g.retain(|g| !g.deeds.is_empty());
        g.push(Group { title: title.into(), deeds: vec![] });
        let extra = g.len().saturating_sub(DEEP);
        g.drain(..extra);
        self.fresh.store(true, Ordering::SeqCst);
    }
    pub fn add(&self, what: impl Into<String>, back: Back) {
        if !self.on() {
            return;
        }
        let mut g = self.groups.lock().unwrap();
        if g.is_empty() {
            g.push(Group::default());
        }
        g.last_mut().unwrap().deeds.push(Deed { what: what.into(), back });
    }
    /// Часть напечатанного уже стёрта («удали последнее»): второй раз её стирать нельзя.
    pub fn erased(&self, window: isize, mut n: usize) {
        for g in self.groups.lock().unwrap().iter_mut().rev() {
            for d in g.deeds.iter_mut().rev() {
                if let Back::Erase(w, had, _) = &mut d.back {
                    if *w == window {
                        let k = n.min(*had);
                        (*had, n) = (*had - k, n - k);
                    }
                }
            }
            g.deeds.retain(|d| !matches!(d.back, Back::Erase(_, 0, _)));
            if n == 0 {
                return;
            }
        }
    }
    pub fn clear(&self) {
        self.groups.lock().unwrap().clear();
    }
    /// Что можно вернуть, новое сверху.
    pub fn list(&self) -> Vec<(String, Vec<String>)> {
        self.groups.lock().unwrap().iter().rev().filter(|g| !g.deeds.is_empty()).map(|g| (g.title.clone(), g.deeds.iter().map(|d| d.what.clone()).collect())).collect()
    }

    /// Вернуть последнюю просьбу целиком, действия — с конца.
    pub fn undo(&self, os: &Arc<dyn Desktop>) -> Option<String> {
        let g = {
            let mut all = self.groups.lock().unwrap();
            all.retain(|g| !g.deeds.is_empty());
            all.pop()?
        };
        let (mut did, mut not): (Vec<String>, Vec<String>) = (vec![], vec![]);
        for d in g.deeds.into_iter().rev() {
            match restore(os, d.back) {
                Ok(()) => did.push(d.what),
                Err(why) if why.is_empty() => not.push(d.what),
                Err(why) => not.push(format!("{} ({})", d.what, why.trim_end_matches('.').to_lowercase())),
            }
        }
        let mut out = String::new();
        if !did.is_empty() {
            out = format!("Вернул как было: {}.", did.join(", "));
        }
        if !not.is_empty() {
            out = format!("{out} Не получилось вернуть: {}.", not.join(", ")).trim().into();
        }
        Some(out)
    }
}

fn restore(os: &Arc<dyn Desktop>, b: Back) -> Res<()> {
    let here = |w: isize| -> Res<()> {
        if w == 0 { Ok(()) } else { os.focus(w).map_err(|_| "этого окна уже нет".to_string()) }
    };
    match b {
        Back::Volume(v, mute) => {
            os.volume("set", v)?;
            // «set» снимает беззвучный режим: возвращаем его, если был.
            if mute { os.volume("mute", 0) } else { Ok(()) }
        }
        Back::Keys(w, keys) => here(w).and_then(|_| os.press(&keys)),
        Back::Erase(w, n, field) => {
            if n > 3000 {
                return Err("слишком длинный текст".into());
            }
            here(w)?;
            // В другом поле те же клавиши стёрли бы чужой текст.
            if crate::extras::undo::field(os) != field {
                return Err("курсор уже в другом месте".into());
            }
            (0..n).try_for_each(|_| os.press("backspace"))
        }
        Back::Place(p) => os.put_back(&p),
        Back::Close(app) => match os.find_app(&app.name).filter(|a| a.window != 0) {
            Some(a) => os.close(a.window),
            None => Err("она уже закрыта".into()),
        },
        Back::Reopen(p) if p.exe.is_empty() => Err(String::new()),
        Back::Reopen(p) => os.open_file(&p.exe),
        Back::Tab => {
            if !os.screen().browser {
                return Err("браузер не на переднем плане".into());
            }
            os.press("ctrl+w")
        }
        Back::PowerOff => os.power("abort"),
        Back::Do(f) => f(),
        Back::Never => Err(String::new()),
    }
}

/// Поле, где стоит курсор.
pub fn field(os: &Arc<dyn Desktop>) -> String {
    os.context(None).map(|c| format!("{}/{}", c.focus_kind, c.focus_name)).unwrap_or_default()
}

/// Клавиша, которая возвращает действие клавиши.
pub fn opposite(keys: &str) -> Option<&'static str> {
    Some(match keys {
        "ctrl+x" | "ctrl+v" | "backspace" | "ctrl+backspace" | "delete" | "ctrl+delete" => "ctrl+z",
        "ctrl+z" => "ctrl+y",
        "ctrl+t" => "ctrl+w",
        "ctrl+w" => "ctrl+shift+t",
        "ctrl+shift+t" => "ctrl+w",
        "ctrl+tab" => "ctrl+shift+tab",
        "ctrl+shift+tab" => "ctrl+tab",
        "ctrl+plus" => "ctrl+minus",
        "ctrl+minus" => "ctrl+plus",
        "alt+left" => "alt+right",
        "alt+right" => "alt+left",
        "win+d" => "win+d",
        "alt+tab" => "alt+tab",
        _ => return None,
    })
}
