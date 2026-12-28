//! Действие — единственный язык между речью, моделью, защитой и Windows.
//!
//! Быстрые команды и ответы модели превращаются в одни и те же `Action`, поэтому проверка безопасности одна на всех.
//! Формат команд модели (одна команда на строку, выполняется сразу) — идея Freefall (MIT) и OpenUltron (Apache-2.0).

use crate::ru::{caps, is};
use crate::rx;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Open { name: String, loose: bool },
    Site(String),
    Search(String),
    Find { query: String, open: bool },
    Click { name: String, double: bool, right: bool },
    Type(String),
    Press(String),
    Scroll { up: bool, pages: f64 },
    Volume { op: &'static str, value: u32 },
    /// pause, play, next, prev, toggle, what; app — где, пусто — там, где играет
    Media { op: &'static str, app: String },
    /// найти песню по названию и включить
    Play { what: String, app: String },
    /// закрыть программу по имени
    Close { name: String, loose: bool },
    /// переключатель компьютера; «?» — спросить, как сейчас
    Set { what: &'static str, value: String },
    /// системная команда
    Run { about: String, script: String, admin: bool },
    Window(&'static str),
    Power(&'static str),
    Screenshot,
    Timer { seconds: u64, label: String },
    Time,
    Date,
    /// какие программы грузят процессор
    Load,
    /// сверить часы с интернетом
    Clock,
    Wait(u64),
    Say(String),
    Done(String),
    /// переспросить человека
    Ask(String),
    Hard,
}

/// Кто решил: человек прямой командой или модель.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    User,
    Model,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub act: Act,
    pub by: Origin,
}

impl Action {
    pub fn user(act: Act) -> Self {
        Action { act, by: Origin::User }
    }
    pub fn model(act: Act) -> Self {
        Action { act, by: Origin::Model }
    }
    pub fn kind(&self) -> &'static str {
        match self.act {
            Act::Open { .. } => "open",
            Act::Site(_) => "site",
            Act::Search(_) => "search",
            Act::Find { .. } => "find",
            Act::Click { .. } => "click",
            Act::Type(_) => "type",
            Act::Press(_) => "press",
            Act::Scroll { .. } => "scroll",
            Act::Volume { .. } => "volume",
            Act::Media { .. } => "media",
            Act::Play { .. } => "play",
            Act::Close { .. } => "close",
            Act::Set { .. } => "set",
            Act::Run { .. } => "run",
            Act::Window(_) => "window",
            Act::Power(_) => "power",
            Act::Screenshot => "screenshot",
            Act::Timer { .. } => "timer",
            Act::Time => "time",
            Act::Date => "date",
            Act::Load => "load",
            Act::Clock => "clock",
            Act::Wait(_) => "wait",
            Act::Say(_) => "say",
            Act::Done(_) => "done",
            Act::Ask(_) => "ask",
            Act::Hard => "hard",
        }
    }
    /// Для журнала: набранный текст не записывается, только его длина.
    pub fn safe(&self) -> String {
        match &self.act {
            Act::Type(t) => format!("({} симв.)", t.chars().count()),
            Act::Run { script, admin, .. } => format!("{}{}", crate::system::brief(script), if *admin { " (администратор)" } else { "" }),
            a => crate::ru::cut(&format!("{a:?}"), 160),
        }
    }
}

fn unescape(s: &str) -> String {
    s.replace("\\\"", "\"").replace("\\n", "\n").replace("\\\\", "\\")
}

fn unquote(rest: &str) -> Option<String> {
    if let Some(q) = caps(rx!(r#"(?s)"((?:[^"\\]|\\.)*)""#), rest) {
        return Some(unescape(&q[1]));
    }
    for (a, b) in [('«', '»'), ('“', '”')] {
        if rest.starts_with(a) {
            if let Some(end) = rest.rfind(b) {
                return Some(rest[a.len_utf8()..end].to_string());
            }
        }
    }
    None
}

/// Слова для человека: до последней кавычки. Внутри бывают названия в таких же кавычках: done "Фильм "Матрица" вышел в 1999 году."
fn speech(rest: &str) -> Option<String> {
    let q: Vec<usize> = quotes(rest).collect();
    if rest.starts_with('"') && q.len() > 2 { Some(unescape(&rest[1..q[q.len() - 1]])) } else { unquote(rest) }
}
/// Места кавычек без косой черты перед ними.
fn quotes(s: &str) -> impl Iterator<Item = usize> + '_ {
    let mut skip = false;
    s.char_indices().filter(move |(_, c)| {
        let hit = *c == '"' && !skip;
        skip = *c == '\\' && !skip;
        hit
    }).map(|x| x.0)
}

/// Модель иногда пишет имя в лишних кавычках: click "'Система'". Настоящее имя — внутри.
pub fn bare(name: &str) -> &str {
    let mut s = name.trim();
    for (a, b) in [('\'', '\''), ('"', '"'), ('«', '»'), ('“', '”'), ('‘', '’'), ('`', '`')] {
        if let Some(inner) = s.strip_prefix(a).and_then(|x| x.strip_suffix(b)) {
            if !inner.trim().is_empty() && !inner.contains(a) && !inner.contains(b) {
                s = inner.trim();
            }
        }
    }
    s
}

/// Все строки в кавычках по порядку.
fn strings(rest: &str) -> Vec<String> {
    let q: Vec<usize> = quotes(rest).collect();
    q.chunks(2).filter(|c| c.len() == 2).map(|c| unescape(&rest[c[0] + 1..c[1]]).trim().to_string()).filter(|s| !s.is_empty()).collect()
}
/// run [admin] "что делает" команда
fn run(rest: &str) -> Option<Act> {
    let m = caps(rx!(r#"(?is)^(admin\b\s*)?(?:"((?:[^"\\]|\\.)*)")?\s*(.*)$"#), rest.trim())?;
    let (about, script) = (m.get(2).map_or(String::new(), |x| unescape(x.as_str()).trim().to_string()), m[3].trim().trim_matches('`').trim().to_string());
    // Пояснение в одинарных кавычках или просто до двоеточия.
    let (about, script) = match about.is_empty().then(|| caps(rx!(r#"(?s)^(?:'([^']*[А-Яа-яЁё][^']*)'|([А-Яа-яЁё][^"'|;$:]{2,160}):)\s+(\S.*)$"#), &script)).flatten() {
        Some(m) => (m.get(1).or(m.get(2)).map_or(String::new(), |x| x.as_str().trim().to_string()), m[3].to_string()),
        None => (about, script),
    };
    // Слово из описания команды, которое модель переписала вместе с ней.
    let script = rx!(r"(?i)^(?:команда|command)\s*:?\s+").replace(&script, "").into_owned();
    // Команду целиком взяли в кавычки, а пояснения не дали.
    let (about, script) = if script.is_empty() { (String::new(), about) } else { (about, script) };
    (!script.is_empty()).then(|| Act::Run { about, script, admin: m.get(1).is_some() })
}

fn first_number(s: &str) -> Option<u64> {
    caps(rx!(r"\d+"), s).and_then(|m| m[0].parse().ok())
}

/// Одна строка модели -> Action; всё непонятное игнорируется.
pub fn parse_line(line: &str) -> Option<Action> {
    let line = line.trim().trim_matches('`').trim();
    // Переключатель без слова set: «brightness 0», «wifi off».
    if is(rx!(r"(?i)^(?:wi-?fi|bluetooth|airplane|firewall|antivirus|theme|brightness)\s+\S+$"), line) {
        return crate::system::parse_set(line).map(|(what, value)| Action::model(Act::Set { what, value }));
    }
    let m = caps(
        rx!(r"(?is)^(open|site|search|click|type|press|scroll|volume|timer|find|wait|say|done|hard|music|media|play|close|set|run|ask)\b\s*(.*)$"),
        line,
    )?;
    let (cmd, rest) = (m[1].to_lowercase(), m[2].trim());
    if cmd == "run" {
        return run(rest).map(Action::model);
    }
    let quoted = if matches!(cmd.as_str(), "say" | "done" | "ask") { speech(rest) } else { unquote(rest) };
    let text = match (&quoted, cmd.as_str()) {
        (q, "type") => q.clone().unwrap_or_default(),
        (Some(q), _) => q.trim().to_string(),
        (None, _) => rest.to_string(),
    };
    let tail = match (&quoted, rest.rfind('"')) {
        (Some(_), Some(i)) => rest[i + 1..].to_lowercase(),
        (Some(_), None) => rest.to_lowercase(),
        _ => String::new(),
    };
    let some = !text.is_empty();
    let act = match cmd.as_str() {
        "hard" => Act::Hard,
        "open" | "site" if some => {
            let text = bare(&text).to_string();
            if is(rx!(r"(?i)^(https?://\S+|[\w-]+(\.[\w-]+)+(/\S*)?)$"), &text) {
                Act::Site(text)
            } else {
                Act::Open { name: text, loose: false }
            }
        }
        "search" if some => Act::Search(text),
        "find" if some => Act::Find { query: text, open: false },
        "say" if some => Act::Say(text),
        "done" => Act::Done(text),
        "ask" if some => Act::Ask(text),
        "music" | "media" => {
            let word = rest.split(|c: char| !c.is_alphabetic()).find(|w| !w.is_empty()).unwrap_or("").to_lowercase();
            let op = match word.as_str() {
                "pause" | "stop" | "off" => "pause",
                "play" | "resume" | "on" | "continue" => "play",
                "next" | "skip" => "next",
                "prev" | "previous" | "back" => "prev",
                "toggle" | "playpause" => "toggle",
                "what" | "status" | "now" => "what",
                _ => return None,
            };
            Act::Media { op, app: quoted.map(|q| bare(&q).to_string()).unwrap_or_default() }
        }
        "play" if some => {
            let all = strings(rest);
            Act::Play { what: all.first().cloned().unwrap_or(text), app: all.get(1).cloned().unwrap_or_default() }
        }
        // Без названия — «включи что-нибудь»: продолжить то, что стояло.
        "play" => Act::Media { op: "play", app: strings(rest).into_iter().next().unwrap_or_default() },
        "close" if some => Act::Close { name: bare(&text).to_string(), loose: false },
        "set" => {
            let (what, value) = crate::system::parse_set(rest)?;
            Act::Set { what, value }
        }
        "click" if some => Act::Click { name: text, double: tail.contains("double"), right: tail.contains("right") },
        "type" if some => Act::Type(text),
        "press" => {
            let keys: String = text.to_lowercase().replace(' ', "");
            if keys.is_empty() {
                return None;
            }
            // Модели зовут клавиши громкости по-разному. Это не нажатие в чужом окне, а громкость компьютера.
            let audio = keys.replace(['_', '-'], "").replace("audio", "");
            let music = |op| Act::Media { op, app: String::new() };
            match audio.trim_start_matches("xf86") {
                "volumedown" | "lowervolume" => Act::Volume { op: "down", value: 0 },
                "volumeup" | "raisevolume" => Act::Volume { op: "up", value: 0 },
                "volumemute" | "mute" => Act::Volume { op: "mute", value: 0 },
                "mediaplaypause" | "playpause" | "mediaplay" | "play" => music("toggle"),
                "mediapause" | "mediastop" => music("pause"),
                "medianext" | "medianexttrack" | "nexttrack" => music("next"),
                "mediaprev" | "mediaprevious" | "mediaprevtrack" | "mediaprevioustrack" | "prevtrack" | "previoustrack" => music("prev"),
                _ => Act::Press(keys),
            }
        }
        "scroll" => Act::Scroll { up: rest.to_lowercase().contains("up"), pages: 1.0 },
        "wait" => Act::Wait(first_number(rest).unwrap_or(500).min(3000)),
        "volume" => {
            let (low, n) = (text.trim().to_lowercase(), first_number(&text).map(|n| n.min(100) as u32));
            let word = |all: &[&str]| low.split(|c: char| !c.is_alphabetic()).any(|x| all.contains(&x));
            match n {
                // «lower to 30», «down to 30» — не шаг, а уровень.
                Some(_) if word(&["to"]) => Act::Volume { op: "set", value: caps(rx!(r"\bto\D*(\d+)"), &low).and_then(|m| m[1].parse::<u32>().ok())?.min(100) },
                n if low.starts_with(['-', '−', '–']) || word(&["down", "lower", "decrease", "reduce", "quieter", "softer", "minus"]) => Act::Volume { op: "down", value: n.unwrap_or(0) },
                n if low.starts_with('+') || word(&["up", "raise", "increase", "louder", "higher", "plus"]) => Act::Volume { op: "up", value: n.unwrap_or(0) },
                None if word(&["unmute", "on"]) => Act::Volume { op: "on", value: 0 },
                None if word(&["mute", "off"]) => Act::Volume { op: "off", value: 0 },
                n => Act::Volume { op: "set", value: n? },
            }
        }
        "timer" => match first_number(rest)? {
            n @ 1..=86400 => Act::Timer { seconds: n, label: quoted.unwrap_or_default() },
            _ => return None,
        },
        _ => return None,
    };
    Some(Action::model(act))
}

/// Целые команды из потока кусочков; текст в кавычках может занимать несколько строк.
#[derive(Default)]
pub struct Lines {
    buf: String,
    held: String,
}

impl Lines {
    pub fn push(&mut self, piece: &str) -> Vec<String> {
        self.buf.push_str(piece);
        let mut out = vec![];
        while let Some(i) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=i).collect();
            self.held.push_str(&line[..line.len() - 1]);
            let start = self.held.trim_start().to_lowercase();
            // Ответ в несколько строк ещё не закончен, пока кавычки в нём непарные.
            let told = ["say", "done", "ask"].iter().any(|k| start.starts_with(k)) && quotes(&self.held).count() % 2 == 1;
            if told || start.starts_with("type") && is(rx!(r#"(?s)^\s*\w+\b[^"]*"(?:[^"\\]|\\.)*$"#), &self.held) {
                self.held.push('\n');
                continue;
            }
            let held = std::mem::take(&mut self.held);
            if !held.trim().is_empty() {
                out.push(held);
            }
        }
        out
    }
    pub fn end(&mut self) -> Option<String> {
        let all = std::mem::take(&mut self.held) + &std::mem::take(&mut self.buf);
        (!all.trim().is_empty()).then_some(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn volume_of_the_computer() {
        let a = |l: &str| parse_line(l).map(|x| x.act);
        let v = |op, value| Some(Act::Volume { op, value });
        for (line, want) in [("volume 40", v("set", 40)), ("volume -10", v("down", 10)), ("volume +15", v("up", 15)), ("volume down 10", v("down", 10)), ("volume up", v("up", 0)), ("volume mute", v("off", 0)), ("volume unmute", v("on", 0)), ("volume from 80 to 30", v("set", 30)), ("volume \"-10\"", v("down", 10)),
            ("press volumedown", v("down", 0)), ("press volume_up", v("up", 0)), ("press AudioLowerVolume", v("down", 0)), ("press XF86AudioRaiseVolume", v("up", 0)), ("press volumemute", v("mute", 0)), ("volume lower 10", v("down", 10)), ("volume decrease by 10", v("down", 10)), ("volume reduce 10", v("down", 10)), ("volume increase by 5", v("up", 5)), ("volume down to 30", v("set", 30)), ("press ctrl+t", Some(Act::Press("ctrl+t".into())))] {
            assert_eq!(a(line), want, "{line}");
        }
    }
    #[test]
    fn the_computer_itself() {
        let a = |l: &str| parse_line(l).map(|x| x.act);
        let music = |op, app: &str| Some(Act::Media { op, app: app.into() });
        let run = |about: &str, script: &str, admin| Some(Act::Run { about: about.into(), script: script.into(), admin });
        for (line, want) in [
            ("music pause", music("pause", "")), ("music pause \"Spotify\"", music("pause", "Spotify")), ("music next", music("next", "")), ("press media_play_pause", music("toggle", "")), ("press MediaNextTrack", music("next", "")), ("music dance", None),
            ("play \"Кино Группа крови\" \"Spotify\"", Some(Act::Play { what: "Кино Группа крови".into(), app: "Spotify".into() })), ("play \"\"", Some(Act::Media { op: "play", app: String::new() })), ("play \"\" \"Spotify\"", Some(Act::Media { op: "play", app: "Spotify".into() })), ("play \"Yesterday\"", Some(Act::Play { what: "Yesterday".into(), app: String::new() })),
            ("close \"Telegram\"", Some(Act::Close { name: "Telegram".into(), loose: false })), ("set firewall off", Some(Act::Set { what: "firewall", value: "off".into() })), ("set lamp off", None), ("brightness 0", Some(Act::Set { what: "brightness", value: "0".into() })), ("wifi off", Some(Act::Set { what: "wifi", value: "off".into() })), ("run \"Дата\" команда Get-Date", run("Дата", "Get-Date", false)),
            ("run \"Свободное место\" Get-PSDrive C | Select-Object @{n='a b';e={$_.Free}}", run("Свободное место", "Get-PSDrive C | Select-Object @{n='a b';e={$_.Free}}", false)),
            ("run admin \"Остановить печать\" Stop-Service \"Spooler\"", run("Остановить печать", "Stop-Service \"Spooler\"", true)), ("run 'Какая дата' Get-Date", run("Какая дата", "Get-Date", false)), ("run Узнать дату: Get-Date", run("Узнать дату", "Get-Date", false)), ("run Get-Date", run("", "Get-Date", false)), ("run \"Get-Date\"", run("", "Get-Date", false)), ("run", None),
            ("ask \"Где включить: в Spotify или на YouTube?\"", Some(Act::Ask("Где включить: в Spotify или на YouTube?".into()))),
        ] {
            assert_eq!(a(line), want, "{line}");
        }
    }
    fn told(answer: &str) -> Vec<String> {
        let mut l = Lines::default();
        let mut out: Vec<String> = answer.chars().collect::<Vec<_>>().chunks(5).flat_map(|c| l.push(&c.iter().collect::<String>())).collect();
        out.extend(l.end());
        out.iter().filter_map(|x| match parse_line(x)?.act { Act::Done(t) | Act::Say(t) => Some(t), a => Some(format!("{a:?}")) }).collect()
    }
    #[test]
    fn an_answer_is_not_cut_at_a_quote() {
        assert_eq!(told("done \"Фильм \"Матрица\" вышел в 1999 году.\""), ["Фильм \"Матрица\" вышел в 1999 году."]);
        assert_eq!(told("done \"Два фильма:\n1. \"Матрица\"\n2. \"Начало\"\nОба хорошие.\""), ["Два фильма:\n1. \"Матрица\"\n2. \"Начало\"\nОба хорошие."]);
        assert_eq!(told("done \"Он сказал \\\"да\\\" и ушёл.\""), ["Он сказал \"да\" и ушёл."]);
        assert_eq!(told("say \"Открываю.\"\ndone \"Готово.\""), ["Открываю.", "Готово."]);
        assert_eq!(told("done \"Да\""), ["Да"]);
    }
}
