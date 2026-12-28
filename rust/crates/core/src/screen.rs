//! То, что ядро знает об операционной системе. Настоящие реализации — в app/src/{win,mac,linux}, в тестах — поддельный компьютер.

use crate::safety::Context;
use crate::system::Ran;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub name: String,
    /// Button, Hyperlink, Edit, …
    pub kind: String,
    pub x: i32,
    pub y: i32,
    pub password: bool,
    /// у переключателя: включён ли он
    pub on: Option<bool>,
}

/// Программа, которая играет или держит на паузе музыку или видео.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    /// как её зовёт система
    pub id: String,
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// Окно, с которым работает пользователь: заголовок, элементы, видимый текст.
#[derive(Clone, Debug)]
pub struct Screen {
    pub window: isize,
    pub title: String,
    pub app: String,
    pub browser: bool,
    pub items: Vec<Element>,
    pub texts: Vec<String>,
    pub taken: Instant,
}

impl Default for Screen {
    fn default() -> Self {
        Screen { window: 0, title: String::new(), app: String::new(), browser: false, items: vec![], texts: vec![], taken: Instant::now() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    pub launch: String,
    /// уже открытое окно этой программы
    pub window: isize,
}

/// Понятная человеку причина, по которой действие не вышло.
pub type Res<T> = Result<T, String>;

/// Остановка по Esc и взятой мыши на время одной просьбы.
pub trait Guard: Send + Sync {
    fn tripped(&self) -> Option<String>;
    fn trip(&self, why: &str);
    /// Запомнить, где мы сами оставили мышь.
    fn expect(&self);
    /// Впереди долгое ожидание: мышь снова свободна.
    fn forget(&self);
    fn pause(&self);
    fn resume(&self);
    fn close(&self);
}

/// Место и размер окна, чтобы вернуть его как было. raw — то, что понимает только система.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub window: isize,
    pub title: String,
    /// полный путь программы: закрытое окно можно открыть заново
    pub exe: String,
    pub raw: Vec<i32>,
}

/// Выделенный текст.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    pub text: String,
    /// стоит в поле, где его можно заменить
    pub editable: bool,
    pub window: isize,
}

/// Снимок окна, по три байта на точку.
#[derive(Clone, Default)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// Программа, занявшая весь экран.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub pid: u32,
    pub name: String,
}

const NOT_HERE: &str = "На этом компьютере так не получится.";

pub trait Desktop: Send + Sync {
    fn screen(&self) -> Screen;
    fn context(&self, screen: Option<&Screen>) -> Res<Context>;
    fn find_app(&self, name: &str) -> Option<App>;
    fn app_count(&self) -> usize;
    fn launch(&self, app: &App) -> Res<()>;
    fn click(&self, screen: &Screen, el: &Element, double: bool, right: bool) -> Res<()>;
    fn press(&self, keys: &str) -> Res<()>;
    fn type_text(&self, text: &str) -> Res<()>;
    fn scroll(&self, up: bool, pages: f64) -> Res<()>;
    /// set — столько процентов; up и down — на столько, 0 — обычный шаг в 10 %; mute.
    fn volume(&self, op: &str, value: u32) -> Res<()>;
    fn media(&self, op: &str) -> Res<()>;
    fn window(&self, op: &str) -> Res<()>;
    fn power(&self, op: &str) -> Res<()>;
    fn open_url(&self, url: &str) -> Res<()>;
    fn open_file(&self, path: &str) -> Res<()>;
    fn reveal(&self, path: &str) -> Res<()>;
    fn guard(&self) -> Arc<dyn Guard>;
    fn mouse_stops(&self, on: bool);

    /// Кто сейчас играет или стоит на паузе. None — система этого не сообщает.
    fn players(&self) -> Option<Vec<Player>> {
        None
    }
    /// То же, но без вопросов системы человеку: Mac впервые спрашивает разрешение управлять проигрывателем.
    fn heard(&self) -> Option<Vec<Player>> {
        self.players()
    }
    /// pause, play, next, prev — именно этой программе.
    fn player(&self, _id: &str, _op: &str) -> Res<()> {
        Err(NOT_HERE.into())
    }
    /// Названия программ с открытыми окнами.
    fn programs(&self) -> Vec<String> {
        vec![]
    }
    /// Переключатель из `system::SWITCHES`: on, off, dark, light или число.
    fn state(&self, _what: &str) -> Res<String> {
        Err(NOT_HERE.into())
    }
    fn set(&self, _what: &str, _value: &str) -> Res<()> {
        Err(NOT_HERE.into())
    }
    /// Команда системы: PowerShell на Windows, sh на Mac и Linux.
    fn run(&self, _script: &str, _admin: bool) -> Res<Ran> {
        Err(NOT_HERE.into())
    }

    /// Программы и их доля процессора в процентах, самые тяжёлые впереди.
    fn load(&self) -> Vec<(String, f64)> {
        crate::load::measure()
    }

    // Нужно только возможностям по желанию.
    /// Окно, с которым работает человек; 0 — нет такого.
    fn front(&self) -> isize {
        self.screen().window
    }
    fn focus(&self, _window: isize) -> Res<()> {
        Err(NOT_HERE.into())
    }
    fn close(&self, _window: isize) -> Res<()> {
        Err(NOT_HERE.into())
    }
    fn selection(&self) -> Res<Picked> {
        Err(NOT_HERE.into())
    }
    /// Вставить вместо выделенного; буфер обмена остаётся прежним.
    fn paste(&self, _text: &str) -> Res<()> {
        Err(NOT_HERE.into())
    }
    fn copy(&self, _text: &str) -> Res<()> {
        Err(NOT_HERE.into())
    }
    fn picture(&self) -> Res<Shot> {
        Err(NOT_HERE.into())
    }
    /// Снимок окна самой программы.
    fn own_picture(&self) -> Res<Shot> {
        Err(NOT_HERE.into())
    }
    /// Перед человеком сейчас окно самой программы.
    fn own_front(&self) -> bool {
        false
    }
    /// Громкость в процентах и выключен ли звук.
    fn level(&self) -> Option<(u32, bool)> {
        None
    }
    fn place(&self) -> Option<Place> {
        None
    }
    fn put_back(&self, _place: &Place) -> Res<()> {
        Err(NOT_HERE.into())
    }
    fn game(&self) -> Option<Game> {
        None
    }
    fn running(&self, _pid: u32) -> bool {
        false
    }
}
