//! Диктовка: каждая услышанная фраза печатается туда, где стоит курсор.

use crate::instant;
use crate::ru::{is, norm};
use crate::rx;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub fn starts(raw: &str) -> bool {
    is(rx!(r"^(?:(?:начни|начинай|включи|начнем|давай|запусти|режим) )?(?:диктовк[ау]|диктовать)$|^(?:записывай|печатай|пиши) (?:под диктовку|за мной|что я говорю|то что я говорю)$|^я (?:буду )?диктую?(?: а ты (?:пиши|печатай|записывай))?$"), &norm(raw))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(String),
    /// перенос строки: один или два
    Line(u32),
    /// убрать последний напечатанный кусок
    Undo,
    /// убрать последнее слово
    Word,
    End,
}

/// Услышанная фраза -> что сделать.
pub fn pieces(text: &str) -> Vec<Piece> {
    let s = norm(text);
    if is(rx!(r"^(?:(?:конец|стоп|хватит|закончи(?:ть)?|останови(?:ть)?|заверши(?:ть)?|прекрати(?:ть)?|выключи(?:ть)?) (?:диктовк[аиу]|диктовать|печатать|записывать)|диктовка (?:окончена|закончена|все))$"), &s) || instant::stop(&s) {
        return vec![Piece::End];
    }
    if is(rx!(r"^(?:удали|убери|сотри|отмени) (?:последнее|последнюю фразу|последнее предложение|это|фразу|предложение)$"), &s) {
        return vec![Piece::Undo];
    }
    if is(rx!(r"^(?:удали|убери|сотри) (?:последнее )?слово$"), &s) {
        return vec![Piece::Word];
    }
    let mut out = vec![];
    let mut from = 0;
    // Знаки вокруг команды поставил распознаватель: «…готово. Новый абзац. Дальше…»
    for m in rx!(r"(?i)[\s,]*(?<!\w)(нов(?:ый|ого) абзац[а]?|с нового абзаца|с новой строки|нов(?:ая|ую) строк[ау])(?!\w)[\s,.:;!?-]*").captures_iter(text).flatten() {
        let all = m.get(0).unwrap();
        if from < all.start() {
            out.push(Piece::Text(text[from..all.start()].trim().into()));
        }
        out.push(Piece::Line(if m[1].to_lowercase().contains("абзац") { 2 } else { 1 }));
        from = all.end();
    }
    if from < text.len() {
        out.push(Piece::Text(text[from..].trim().into()));
    }
    out.retain(|p| !matches!(p, Piece::Text(t) if t.is_empty()));
    for p in &mut out {
        if let Piece::Text(t) = p {
            *t = marks(t);
        }
    }
    out
}

/// Знаки, названные словами в отдельной фразе: «Запятая.» -> «,».
fn marks(t: &str) -> String {
    match norm(t).as_str() {
        "точка" => ".",
        "запятая" => ",",
        "вопросительный знак" | "знак вопроса" => "?",
        "восклицательный знак" => "!",
        "двоеточие" => ":",
        "точка с запятой" => ";",
        "тире" => " —",
        _ => return t.into(),
    }
    .into()
}

pub struct Chunk {
    pub window: isize,
    pub text: String,
}

#[derive(Default)]
pub struct Dictation {
    on: AtomicBool,
    pub typed: Mutex<Vec<Chunk>>,
    heard: Mutex<Option<Instant>>,
}

const QUIET: Duration = Duration::from_secs(180);

impl Dictation {
    pub fn on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }
    pub fn set(&self, on: bool) -> bool {
        self.typed.lock().unwrap().clear();
        self.touch();
        self.on.swap(on, Ordering::SeqCst)
    }
    pub fn touch(&self) {
        *self.heard.lock().unwrap() = Some(Instant::now());
    }
    /// Долго молчат: диктовка забыта включённой.
    pub fn stale(&self) -> bool {
        self.on() && self.heard.lock().unwrap().is_some_and(|t| t.elapsed() > QUIET)
    }
    /// Текст с пробелом, если он продолжает строку. Знак препинания прилипает к слову.
    pub fn joined(&self, window: isize, t: &str) -> String {
        let all = self.typed.lock().unwrap();
        let glue = all.last().is_none_or(|c| c.window != window || c.text.ends_with('\n')) || t.starts_with(['.', ',', '?', '!', ':', ';', ' ']);
        if glue { t.into() } else { format!(" {t}") }
    }
}
