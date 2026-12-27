//! Напоминания, будильники и таймеры: переживают перезапуск, понимают «завтра в девять» и «каждый день».

use super::store::{capital, next_id, stems, Store};
use crate::ru::{caps, is, norm, number, plural, MONTHS, NUM};
use crate::rx;
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Weekday};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    /// секунды Unix
    pub at: i64,
    pub text: String,
    /// "" | day | workday | week
    #[serde(default)]
    pub every: String,
    #[serde(default)]
    pub timer: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub at: NaiveDateTime,
    pub text: String,
    pub every: &'static str,
    pub timer: bool,
    /// сказали «через …», а не который час
    pub soon: bool,
}

#[derive(Debug, PartialEq)]
pub enum Ask {
    Set(New),
    /// просили напомнить, но не сказали когда
    When,
    List,
    Left,
    Cancel(String),
    CancelAll,
    Snooze(u64),
}

const DAYS: [(&str, Weekday); 7] = [("понедельник", Weekday::Mon), ("вторник", Weekday::Tue), ("сред", Weekday::Wed), ("четверг", Weekday::Thu), ("пятниц", Weekday::Fri), ("суббот", Weekday::Sat), ("воскресень", Weekday::Sun)];
/// Как говорят день недели: «в среду», «в среду».
const DAY_SAID: [&str; 7] = ["в понедельник", "во вторник", "в среду", "в четверг", "в пятницу", "в субботу", "в воскресенье"];
const ORDINALS: [&str; 31] = [
    "первого", "второго", "третьего", "четвертого", "пятого", "шестого", "седьмого", "восьмого", "девятого", "десятого", "одиннадцатого", "двенадцатого", "тринадцатого", "четырнадцатого", "пятнадцатого", "шестнадцатого",
    "семнадцатого", "восемнадцатого", "девятнадцатого", "двадцатого", "двадцать первого", "двадцать второго", "двадцать третьего", "двадцать четвертого", "двадцать пятого", "двадцать шестого", "двадцать седьмого",
    "двадцать восьмого", "двадцать девятого", "тридцатого", "тридцать первого",
];

fn weekday(w: &str) -> Option<Weekday> {
    DAYS.iter().find(|d| w.starts_with(d.0)).map(|d| d.1)
}

/// Час и минуты с начала строки: «девять тридцать вечера», «18:30», «7 утра». Возвращает и сколько слов заняли.
fn clock(toks: &[&str]) -> Option<(u32, u32, Option<&'static str>, usize)> {
    let part = |w: Option<&&str>| match w.copied() {
        Some("утра") => Some("утра"),
        Some("дня") => Some("дня"),
        Some("вечера") => Some("вечера"),
        Some("ночи") => Some("ночи"),
        _ => None,
    };
    let first = *toks.first()?;
    if let Some(m) = caps(rx!(r"^(\d{1,2})[:.](\d{2})$"), first) {
        let (h, n) = (m[1].parse().ok()?, m[2].parse().ok()?);
        let p = part(toks.get(1));
        return (h < 24 && n < 60).then_some((h, n, p, 1 + p.is_some() as usize));
    }
    match first {
        "полдень" => return Some((12, 0, Some("точно"), 1)),
        "полночь" => return Some((0, 0, Some("точно"), 1)),
        "час" => {
            let p = part(toks.get(1));
            return Some((1, 0, p, 1 + p.is_some() as usize));
        }
        "половине" | "половину" | "пол" => {
            let h = ORDINALS.iter().take(12).position(|o| toks.get(1) == Some(o))? as u32;
            let p = part(toks.get(2));
            return Some((h, 30, p, 2 + p.is_some() as usize));
        }
        _ => {}
    }
    // Число из одного или двух слов: «двадцать один», но не «девять тридцать».
    let take = |t: &[&str], most: u32| [2, 1].into_iter().filter(|n| t.len() >= *n).find_map(|n| number(&t[..n].join(" ")).filter(|v| *v <= most).map(|v| (v, n)));
    let (h, mut n) = take(toks, 24)?;
    let hours = matches!(toks.get(n), Some(&("час" | "часа" | "часов")));
    n += hours as usize;
    let mut min = 0;
    // «в 9 5 яиц» — не девять ноль пять: минуты без слова «минут» бывают только двузначными.
    if let Some((m, k)) = take(&toks[n..], 59) {
        let named = toks.get(n + k).is_some_and(|w| w.starts_with("минут"));
        let next = toks.get(n + k).copied();
        if named || (m >= 10 && !next.is_some_and(|w| MONTHS.contains(&w))) {
            (min, n) = (m, n + k + named as usize);
        }
    }
    let p = part(toks.get(n));
    if !hours && p.is_none() && MONTHS.contains(&toks.get(n).copied().unwrap_or("")) {
        return None; // «в 5 января» — это число
    }
    Some((h % 24, min, p, n + p.is_some() as usize))
}

fn unit(w: &str) -> i64 {
    match w {
        w if w.starts_with("сек") => 1,
        w if w.starts_with("мин") => 60,
        w if w.starts_with("час") => 3600,
        w if w.starts_with("недел") => 7 * 86_400,
        _ => 86_400,
    }
}

/// Разобрать просьбу о времени. now — местное время.
pub fn parse(raw: &str, now: NaiveDateTime) -> Option<Ask> {
    let s = norm(raw);
    if is(rx!(r"^(?:какие|что за|есть ли|покажи|перечисли|прочитай) (?:у меня )?(?:есть )?(?:мои )?(?:напоминани[яй]|таймеры|будильники)(?: у меня)?(?: есть)?$|^(?:что|о чем) ты (?:мне )?(?:должна? )?напомни(?:шь|ть)$"), &s) {
        return Some(Ask::List);
    }
    if is(rx!(r"^сколько (?:времени )?(?:там )?осталось(?: до (?:конца )?таймера| на таймере| по таймеру| таймеру| до напоминания)?$|^(?:что|сколько) (?:там )?(?:с|на) таймер(?:ом|е)$"), &s) {
        return Some(Ask::Left);
    }
    if is(rx!(r"^(?:отмени|удали|убери|сбрось|выключи|останови) все (?:напоминания|таймеры|будильники)$"), &s) {
        return Some(Ask::CancelAll);
    }
    if let Some(m) = caps(rx!(r"^(?:отмени|удали|убери|сбрось|выключи|останови) (?:это |мое |последнее )?(напоминание|таймер|будильник)(?: (?:про|о|об|на|что|насчет) (.+)| (.+))?$"), &s) {
        let q = m.get(2).or(m.get(3)).map_or(String::new(), |x| x.as_str().into());
        return Some(Ask::Cancel(if q.is_empty() { m[1].into() } else { q }));
    }
    static SNOOZE: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| fancy_regex::Regex::new(&format!(r"^(?:отложи|напомни (?:еще раз|позже|попозже|снова)|повтори)(?: это| напоминание)?(?: (?:на|через) (?:({NUM})\s*)?(полчаса|минут\w*|час\w*))?$", NUM = *NUM)).unwrap());
    if let Some(m) = caps(&SNOOZE, &s).filter(|_| s != "повтори") {
        let n = m.get(1).and_then(|x| number(x.as_str())).unwrap_or(1) as u64;
        return Some(Ask::Snooze(match m.get(2).map(|x| x.as_str()) {
            None => 600,
            Some("полчаса") => 1800,
            Some(u) => n.max(1) * unit(u) as u64,
        }));
    }
    // «Напомни, кто написал…» — это вопрос.
    if is(rx!(r"^(?:а |ну )?напомни(?: мне)?(?: пожалуйста)? (?:кто|что (?:такое|за|значит)|как|когда|где|куда|откуда|сколько|почему|зачем|чем|чей|чья|чье|какой|какая|какое|какие|о чем)(?!\w)"), &s) {
        return None;
    }
    let timer = is(rx!(r"(?<!\w)таймер(?!\w)"), &s);
    let wake = is(rx!(r"(?<!\w)(?:разбуди|будильник)(?!\w)"), &s);
    // Первые слова или «через час напомни»: «расскажи, как напоминать» сюда не относится.
    if !is(rx!(r"^(?:(?:пожалуйста|а|ну) )*(?:(?:через|завтра|послезавтра|сегодня|кажд\w+|в|во|по|ежедневно) .{0,60})?(?:напомни|напоминай|разбуди|(?:поставь|установи|запусти|заведи|создай|добавь|сделай|включи) (?:мне )?(?:на .{0,40})?(?:таймер|будильник|напоминание)|таймер|будильник|напоминание)(?!\w)"), &s) {
        return None;
    }
    let (new, rest) = when(&s, now);
    let text = rx!(r"(?<!\w)(?:пожалуйста|напомни|напоминай|разбуди|(?:поставь|установи|запусти|заведи|создай|добавь|сделай|включи)(?= (?:мне )?(?:таймер|будильник|напоминание))|таймер|будильник|напоминание)(?!\w)").replace_all(&rest, " ").into_owned();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = rx!(r"^(?:(?:мне|меня|нам|о том|что|чтобы|про то|на|и|пожалуйста)(?: |$))+").replace(&text, "").trim().to_string();
    let Some((at, every, soon)) = new else { return Some(Ask::When) };
    let text = if wake && text.is_empty() { "пора вставать".into() } else { text };
    Some(Ask::Set(New { at, text, every, timer: timer && every.is_empty(), soon }))
}

/// Время в просьбе и всё, что осталось от неё без времени.
fn when(s: &str, now: NaiveDateTime) -> (Option<(NaiveDateTime, &'static str, bool)>, String) {
    static SPAN: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
        fancy_regex::Regex::new(&format!(r"(?<!\w)(?:через|на) (?:({NUM})\s*)?(полчаса|полтора часа|секунд\w*|минут\w*|час(?:а|ов)?(?!\w)|день|дня|дней|недел\w+)(?:(?: и)? ({NUM})\s*(минут\w*|секунд\w*)| с половиной)?(?!\w)", NUM = *NUM)).unwrap()
    });
    if let Some(m) = caps(&SPAN, s) {
        let n = m.get(1).map(|x| number(x.as_str()));
        let first = match (&m[2], n) {
            ("полчаса", _) => Some(1800),
            ("полтора часа", _) => Some(5400),
            (u, None) => Some(unit(u)),
            (u, Some(Some(n))) => Some(n as i64 * unit(u)),
            _ => None,
        };
        let more = match (m.get(3).and_then(|x| number(x.as_str())), m.get(4)) {
            (Some(n), Some(u)) => n as i64 * unit(u.as_str()),
            _ if m[0].ends_with("с половиной") => unit(&m[2]) / 2,
            _ => 0,
        };
        if let Some(sec) = first.map(|f| f + more).filter(|s| (1..=400 * 86_400).contains(s)) {
            let all = m.get(0).unwrap();
            return (Some((now + Duration::seconds(sec), "", true)), format!("{} {}", &s[..all.start()], &s[all.end()..]));
        }
    }
    let toks: Vec<&str> = s.split_whitespace().collect();
    let (mut date, mut time, mut every, mut soft): (Option<NaiveDate>, Option<(u32, u32, Option<&str>)>, &'static str, Option<u32>) = (None, None, "", None);
    let (mut named, mut day): (bool, Option<Weekday>) = (false, None);
    let mut keep: Vec<&str> = vec![];
    let mut i = 0;
    while i < toks.len() {
        let (w, next) = (toks[i], toks.get(i + 1).copied().unwrap_or(""));
        let took = match w {
            "сегодня" => { date = Some(now.date()); named = true; 1 }
            "завтра" => { date = Some(now.date() + Duration::days(1)); named = true; 1 }
            "послезавтра" => { date = Some(now.date() + Duration::days(2)); named = true; 1 }
            "ежедневно" => { every = "day"; 1 }
            "утром" => { soft = Some(9); 1 }
            "днем" => { soft = Some(13); 1 }
            "вечером" => { soft = Some(19); 1 }
            "по" if ["будням", "будним", "рабочим"].contains(&next) => { every = "workday"; if next == "будням" { 2 } else { 3 } }
            "по" if ["утрам", "вечерам"].contains(&next) => { every = "day"; soft = Some(if next == "утрам" { 9 } else { 19 }); 2 }
            "по" if next.ends_with("ам") && weekday(next).is_some() => { every = "week"; day = weekday(next); 2 }
            "каждый" | "каждую" | "каждое" => match next {
                "день" => { every = "day"; 2 }
                "утро" => { every = "day"; soft = Some(9); 2 }
                "вечер" => { every = "day"; soft = Some(19); 2 }
                n if weekday(n).is_some() => { every = "week"; day = weekday(n); 2 }
                "неделю" => { every = "week"; day = Some(now.date().weekday()); 2 }
                _ => 0,
            },
            "в" | "во" if weekday(next).is_some() => { day = weekday(next); 2 }
            "в" | "к" | "ко" | "на" | "во" => clock(&toks[i + 1..]).filter(|_| time.is_none()).map_or(0, |(h, m, p, n)| { time = Some((h, m, p)); 1 + n }),
            _ => {
                // «5 января», «пятого января», «двадцать пятого января»
                let one = [(2, format!("{w} {next}")), (1, w.to_string())].into_iter().find_map(|(n, t)| {
                    let d = ORDINALS.iter().position(|o| *o == t).map(|p| p as u32 + 1).or_else(|| (n == 1).then(|| number(w)).flatten())?;
                    let month = MONTHS.iter().position(|m| toks.get(i + n) == Some(m))? as u32 + 1;
                    Some((n + 1, d, month))
                });
                one.and_then(|(n, d, month)| {
                    let this = NaiveDate::from_ymd_opt(now.year(), month, d);
                    date = this.filter(|x| *x >= now.date()).or_else(|| NaiveDate::from_ymd_opt(now.year() + 1, month, d));
                    named = true;
                    date.map(|_| n)
                }).unwrap_or(0)
            }
        };
        if took == 0 {
            keep.push(w);
            i += 1;
        } else {
            i += took;
        }
    }
    let rest = keep.join(" ");
    if date.is_none() && time.is_none() && every.is_empty() && day.is_none() && soft.is_none() {
        return (None, rest);
    }
    // Дня недели нет в «сегодня»: ближайший такой день, но не раньше сейчас.
    let (h, m, sure) = match (time, soft) {
        (Some((h, m, p)), soft) => {
            let p = p.or(soft.map(|s| if s == 9 { "утра" } else if s == 13 { "дня" } else { "вечера" }));
            match p {
                Some("дня" | "вечера") if h < 12 => (h + 12, m, true),
                Some("ночи") if h == 12 => (0, m, true),
                Some(_) => (h, m, true),
                None => (h, m, h > 12 || h == 0),
            }
        }
        (None, Some(h)) => (h, 0, true),
        (None, None) => (9, 0, true),
    };
    let clock = |h: u32| NaiveTime::from_hms_opt(h, m, 0).unwrap_or_default();
    let mut on = date.unwrap_or(now.date());
    if let Some(d) = day {
        on = now.date() + Duration::days((d.num_days_from_monday() as i64 - now.date().weekday().num_days_from_monday() as i64).rem_euclid(7));
    }
    let mut at = on.and_time(clock(h));
    // «В восемь» вечером — это восемь вечера, а не прошедшее утро.
    if !sure && at <= now && on == now.date() && on.and_time(clock(h + 12)) > now {
        at = on.and_time(clock(h + 12));
    }
    if at <= now {
        at += Duration::days(if day.is_some() { 7 } else { 1 });
        if named && date == Some(now.date()) && every.is_empty() {
            // «сегодня в три», а уже четыре
            at = on.and_time(clock(h)) + Duration::days(1);
        }
    }
    if every == "workday" {
        while matches!(at.weekday(), Weekday::Sat | Weekday::Sun) {
            at += Duration::days(1);
        }
    }
    (Some((at, every, false)), rest)
}

pub fn unix(t: NaiveDateTime) -> i64 {
    // При переводе часов такого времени может не быть: берём ближайшее следующее.
    (0..=3).find_map(|h| Local.from_local_datetime(&(t + Duration::hours(h))).earliest()).map_or(0, |d| d.timestamp())
}
pub fn local(at: i64) -> NaiveDateTime {
    Local.timestamp_opt(at, 0).earliest().map(|d| d.naive_local()).unwrap_or_default()
}

/// «сегодня в 18:30», «завтра в 9:00», «5 января в 12:00».
pub fn said(at: NaiveDateTime, now: NaiveDateTime) -> String {
    let time = format!("в {}:{:02}", at.hour(), at.minute());
    let days = (at.date() - now.date()).num_days();
    let day = match days {
        0 => "сегодня".to_string(),
        1 => "завтра".into(),
        2 => "послезавтра".into(),
        3..=6 => DAY_SAID[at.weekday().num_days_from_monday() as usize].into(),
        _ => format!("{} {}", at.day(), MONTHS[at.month0() as usize]),
    };
    format!("{day} {time}")
}

pub fn span(sec: i64) -> String {
    let (h, m, s) = (sec / 3600, sec % 3600 / 60, sec % 60);
    let mut out = vec![];
    if h > 0 {
        out.push(format!("{h} {}", plural(h as u64, "час", "часа", "часов")));
    }
    if m > 0 {
        out.push(format!("{m} {}", plural(m as u64, "минуту", "минуты", "минут")));
    }
    if (s > 0 && h == 0 && m < 5) || out.is_empty() {
        out.push(format!("{s} {}", plural(s as u64, "секунду", "секунды", "секунд")));
    }
    out.join(" ")
}

/// Сколько осталось: до ближайшей минуты. Иначе через секунду после «через 20 минут» выходило бы 19.
pub fn left(sec: i64) -> String {
    span(if sec >= 300 { (sec + 30) / 60 * 60 } else { sec })
}

pub struct Reminders(Store<Vec<Item>>);

impl Reminders {
    pub fn open(home: &Path) -> Self {
        Reminders(Store::open(home, "reminders.json"))
    }
    pub fn all(&self) -> Vec<Item> {
        let mut v = self.0.get();
        v.sort_by_key(|i| i.at);
        v
    }
    pub fn add(&self, at: i64, text: &str, every: &str, timer: bool) -> Result<u64, String> {
        self.0.edit(|v| {
            let id = next_id(v.iter().map(|i| i.id));
            v.push(Item { id, at, text: text.into(), every: every.into(), timer });
            id
        })
    }
    pub fn remove(&self, ids: &[u64]) -> Result<Vec<Item>, String> {
        self.0.edit(|v| {
            let (gone, left) = v.drain(..).partition(|i| ids.contains(&i.id));
            *v = left;
            gone
        })
    }
    pub fn put_back(&self, back: Vec<Item>) -> Result<(), String> {
        self.0.edit(|v| {
            for mut i in back {
                if v.iter().any(|x| x.id == i.id) {
                    i.id = next_id(v.iter().map(|x| x.id)); // номер уже занят новой записью
                }
                v.push(i);
            }
        })
    }
    /// «про чай» -> нужные записи; «таймер» — все таймеры.
    pub fn find(&self, q: &str) -> Vec<Item> {
        let all = self.all();
        match q {
            "таймер" => return all.into_iter().filter(|i| i.timer).collect(),
            "напоминание" | "будильник" => return all.into_iter().filter(|i| !i.timer).collect(),
            _ => {}
        }
        let want = stems(q);
        all.into_iter().filter(|i| !want.is_empty() && want.iter().any(|w| stems(&i.text).contains(w))).collect()
    }
    /// Что пора сказать. Повторяющиеся переходят на следующий раз, остальные уходят из списка.
    pub fn due(&self, now: i64) -> Vec<Item> {
        if !self.0.get().iter().any(|i| i.at <= now) {
            return vec![];
        }
        self.0.edit(|v| {
            let due: Vec<Item> = v.iter().filter(|i| i.at <= now).cloned().collect();
            v.retain(|i| i.at > now || !i.every.is_empty());
            for i in v.iter_mut().filter(|i| i.at <= now) {
                let mut t = local(i.at);
                while unix(t) <= now || (i.every == "workday" && matches!(t.weekday(), Weekday::Sat | Weekday::Sun)) {
                    t += Duration::days(if i.every == "week" { 7 } else { 1 });
                }
                i.at = unix(t);
            }
            due
        }).unwrap_or_else(|e| {
            log::error!("напоминания: {e}");
            vec![]
        })
    }
}

/// Что произнести, когда пришло время. late — на сколько секунд опоздали.
pub fn call_out(i: &Item, late: i64) -> String {
    let what = if i.text.is_empty() { if i.timer { "Время вышло.".to_string() } else { "Вы просили напомнить.".into() } } else { format!("{}: {}.", if i.timer { "Время вышло" } else { "Напоминаю" }, i.text.trim_end_matches('.')) };
    if late > 300 { format!("Пока меня не было, пропущено напоминание. {what}") } else { what }
}

pub fn row(i: &Item, now: NaiveDateTime) -> String {
    let at = local(i.at);
    let when = match i.every.as_str() {
        "day" => format!("каждый день в {}:{:02}", at.hour(), at.minute()),
        "workday" => format!("по будням в {}:{:02}", at.hour(), at.minute()),
        "week" => format!("каждую неделю, {}", said(at, now)),
        _ if i.timer => format!("осталось {}", span((i.at - unix(now)).max(0))),
        _ => said(at, now),
    };
    let what = if i.text.is_empty() { if i.timer { "таймер" } else { "напоминание" } } else { &i.text };
    capital(&format!("{what} — {when}"))
}
