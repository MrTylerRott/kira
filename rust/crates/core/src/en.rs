//! Английские просьбы. Вторая грамматика не нужна: известные обороты переводятся в русские, а дальше всё как обычно —
//! те же быстрые команды, напоминания, память и диктовка. Незнакомое остаётся как сказано, и его разбирает модель.

use crate::ru::{caps, is};
use crate::rx;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// Строчные буквы без знаков препинания; апостроф внутри слова остаётся, время и адреса — тоже.
pub fn clean(text: &str) -> String {
    let s = text.to_lowercase().replace(['’', '`'], "'").replace('%', " percent ");
    let s = rx!(r#"[«»"“”„()!?;,…]"#).replace_all(&s, " ").into_owned();
    let s = rx!(r"(?<!\w)[.:/'-]+|[.:/'-]+(?!\w)").replace_all(&s, " ").into_owned();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn has_russian(s: &str) -> bool {
    s.chars().any(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё'))
}

const ONES: [&str; 20] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
/// Громкость компьютера, а не отдельной программы.
const WHOSE: &str = r"(?:the )?(?:(?:computer|system|master|pc|laptop|mac)(?:'?s| s)? )?(?:volume|sound)(?: (?:on|of) (?:the|my) (?:computer|system|pc|laptop|mac))?";
/// Число цифрами или словами, до 199.
const N: &str = r"(?:\d{1,4}|(?:a |one )?hundred|(?:zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen|twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety)(?:[ -](?:one|two|three|four|five|six|seven|eight|nine))?|an?)";
const UNIT: &str = r"(?:seconds?|minutes?|mins?|hours?)";
/// Время: 9, 9:30, 9 30 pm, half past six, noon.
const T: &str = r"(?:noon|midnight|(?:half past|quarter past|quarter to) [a-z0-9]+|[a-z0-9]+(?::\d\d| (?:thirty|fifteen|forty[ -]five|oh five|ten|twenty|\d\d))?(?: o'clock)?(?: ?(?:a\.?m|p\.?m)\.?| in the (?:morning|afternoon|evening)| at night)?)";
const DAY: &str = r"(?:today|tonight|tomorrow(?: morning| evening| night)?|the day after tomorrow|(?:on |next )?(?:monday|tuesday|wednesday|thursday|friday|saturday|sunday)|every ?day|every (?:morning|evening|weekday|monday|tuesday|wednesday|thursday|friday|saturday|sunday)|on weekdays)";

pub fn number(s: &str) -> Option<u32> {
    let s = s.trim().replace('-', " ");
    if let Ok(n) = s.parse() {
        return Some(n);
    }
    let mut sum = 0;
    for w in s.split_whitespace() {
        sum += match w {
            "a" | "an" => 1,
            "hundred" => if sum == 0 { 100 } else { 99 },
            w => ONES.iter().position(|x| *x == w).map(|i| i as u32).or_else(|| TENS.iter().position(|x| *x == w).map(|i| i as u32 * 10 + 20))?,
        };
    }
    (!s.is_empty()).then_some(sum)
}
fn unit(u: &str) -> &'static str {
    if u.starts_with('s') { "секунд" } else if u.starts_with('m') { "минут" } else { "часов" }
}
/// «5 минут»; «half an hour» — «30 минут».
fn span(s: &str) -> Option<String> {
    if is(rx!(r"^(?:a )?half (?:an |a )?hour$"), s) {
        return Some("30 минут".into());
    }
    if is(rx!(r"^an? hour and a half$|^one and a half hours$"), s) {
        return Some("90 минут".into());
    }
    let m = caps(rx!(&format!(r"^({N})[ -]({UNIT})$")), s)?;
    Some(format!("{} {}", number(&m[1])?, unit(&m[2])))
}
/// «half past six» -> 6:30, «9 pm» -> 21:00. Без утра и вечера — как сказано: ближайшее выберет сама напоминалка.
fn clock(s: &str) -> Option<String> {
    let s = s.trim();
    match s {
        "noon" => return Some("12:00".into()),
        "midnight" => return Some("0:00".into()),
        _ => {}
    }
    if let Some(m) = caps(rx!(r"^(half past|quarter past|quarter to) ([a-z0-9]+)$"), s) {
        let h = number(&m[2]).filter(|h| (1..=12).contains(h))?;
        return Some(match &m[1] { "half past" => format!("{h}:30"), "quarter past" => format!("{h}:15"), _ => format!("{}:45", if h == 1 { 12 } else { h - 1 }) });
    }
    let m = caps(rx!(r"^([a-z0-9]+)(?::(\d\d)| (thirty|fifteen|forty[ -]five|oh five|ten|twenty|\d\d))?(?: o'clock)?(?: ?(a\.?m|p\.?m)\.?| in the (morning|afternoon|evening)| at (night))?$"), s)?;
    let mut h = number(&m[1]).filter(|h| *h < 24)?;
    let min = match (m.get(2), m.get(3).map(|x| x.as_str())) {
        (Some(x), _) => x.as_str().parse().ok()?,
        (_, Some("oh five")) => 5,
        (_, Some(w)) => number(w)?,
        _ => 0,
    };
    let part = m.get(4).or(m.get(5)).or(m.get(6)).map(|x| x.as_str().replace('.', ""));
    match part.as_deref() {
        Some("pm" | "afternoon" | "evening" | "night") if h < 12 => h += 12,
        Some("am" | "morning") if h == 12 => h = 0,
        Some("morning" | "am") => return (min < 60).then(|| format!("{h}:{min:02} утра")),
        _ => {}
    }
    (min < 60).then(|| format!("{h}:{min:02}"))
}
fn day(s: &str) -> Option<&'static str> {
    let s = s.trim_start_matches("on ").trim_start_matches("next ");
    Some(match s {
        "today" => "сегодня",
        "tonight" => "сегодня вечером",
        "tomorrow" => "завтра",
        "tomorrow morning" => "завтра утром",
        "tomorrow evening" | "tomorrow night" => "завтра вечером",
        "the day after tomorrow" => "послезавтра",
        "monday" => "в понедельник",
        "tuesday" => "во вторник",
        "wednesday" => "в среду",
        "thursday" => "в четверг",
        "friday" => "в пятницу",
        "saturday" => "в субботу",
        "sunday" => "в воскресенье",
        "every day" | "everyday" => "каждый день",
        "every morning" => "каждое утро",
        "every evening" => "каждый вечер",
        "every weekday" | "weekdays" => "по будням",
        "every monday" => "каждый понедельник",
        "every tuesday" => "каждый вторник",
        "every wednesday" => "каждую среду",
        "every thursday" => "каждый четверг",
        "every friday" => "каждую пятницу",
        "every saturday" => "каждую субботу",
        "every sunday" => "каждое воскресенье",
        _ => return None,
    })
}
/// «calculator» -> «калькулятор»: модель, отвечая по-английски, и программы называет по-английски.
pub fn local(s: &str) -> Option<&str> {
    Some(program(s)).filter(|p| *p != s)
}
/// Программы Windows, которые в русской системе зовутся иначе.
fn program(s: &str) -> &str {
    match s {
        "calculator" | "calc" => "калькулятор",
        "notepad" => "блокнот",
        "settings" => "настройки",
        "browser" => "браузер",
        "explorer" | "file explorer" | "files" => "проводник",
        "downloads" | "my downloads" => "загрузки",
        "documents" | "my documents" => "документы",
        "recycle bin" | "trash" => "корзина",
        "task manager" => "диспетчер задач",
        "control panel" => "панель управления",
        s => s,
    }
}

/// Фразы без изменяемых частей: английское выражение целиком -> русская просьба.
static FIXED: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"(?:make it |turn it )?louder|turn (?:it|(?:the )?(?:volume|sound|music)) up|turn up (?:the )?(?:volume|sound|music)|volume up|(?:increase|raise) (?:the )?volume", "громче"),
        (r"(?:make it |turn it )?quieter|turn (?:it|(?:the )?(?:volume|sound|music)) down|turn down (?:the )?(?:volume|sound|music)|volume down|(?:decrease|lower) (?:the )?volume", "тише"),
        (r"mute(?: (?:the )?(?:sound|volume|computer))?|turn off (?:the )?sound|turn (?:the )?sound off", "выключи звук"),
        (r"unmute(?: (?:the )?(?:sound|volume|computer))?|turn on (?:the )?sound|turn (?:the )?sound (?:back )?on", "включи звук"),
        (r"pause(?: it)?|(?:pause|stop|turn off) (?:the |this )?(?:music|video|song|track|playback)|turn (?:the )?music off", "поставь на паузу"),
        (r"play|(?:play|resume|continue|unpause|turn on) (?:the |my |some )?(?:music|video|song|track|playback)|resume|keep playing", "продолжи музыку"),
        (r"what(?:'s| is) (?:playing|this song|this track)(?: (?:right )?now)?|what song is (?:this|playing)|(?:name|which) (?:of )?(?:this |that )?song(?: is this)?", "что играет"),
        (r"(?:turn on |switch to |enable )?dark (?:mode|theme)", "включи темную тему"),
        (r"(?:turn on |switch to |enable )?light (?:mode|theme)", "включи светлую тему"),
        (r"(?:make (?:the )?screen |make it )?brighter|(?:increase|raise) (?:the )?(?:screen )?brightness", "сделай ярче"),
        (r"(?:make (?:the )?screen |make it )?(?:darker|dimmer)|dim (?:the )?screen|(?:decrease|lower|reduce) (?:the )?(?:screen )?brightness", "сделай темнее"),
        (r"that(?:'s| is| was) (?:wrong|not (?:it|right|what i (?:asked|wanted)(?: for)?))|(?:you did|that(?:'s| is)) the wrong thing|wrong", "ты сделала не то"),
        (r"(?:play |go to )?(?:the )?next (?:track|song)|skip (?:this |the )?(?:track|song)", "следующий трек"),
        (r"(?:play )?(?:the )?previous (?:track|song)", "предыдущий трек"),
        (r"minimize(?: (?:this|the|current) window| it| this)?", "сверни окно"),
        (r"minimize (?:all|everything|all (?:the )?windows)|show (?:the |my )?desktop|go to (?:the |my )?desktop", "покажи рабочий стол"),
        (r"maximize(?: (?:this|the|current) window| it| this)?|full ?screen", "разверни окно"),
        (r"close (?:(?:this|the|the current|current) )?(?:window|app|program|application)", "закрой окно"),
        (r"(?:move |snap )?(?:the |this )?window (?:to the )?left", "окно влево"),
        (r"(?:move |snap )?(?:the |this )?window (?:to the )?right", "окно вправо"),
        (r"(?:switch|change) (?:the )?windows?|(?:the )?(?:next|other|previous) window", "переключи окно"),
        (r"(?:open )?(?:a )?new tab", "новая вкладка"),
        (r"close (?:this |the |current )?tab", "закрой вкладку"),
        (r"(?:reopen|restore) (?:the )?(?:closed|last) tab", "верни закрытую вкладку"),
        (r"(?:the )?next tab", "следующая вкладка"),
        (r"(?:the )?previous tab", "предыдущая вкладка"),
        (r"(?:refresh|reload)(?: (?:the |this )?page| it)?", "обнови"),
        (r"(?:go )?back", "назад"),
        (r"(?:go )?forward", "вперед"),
        (r"zoom in", "увеличь масштаб"),
        (r"zoom out", "уменьши масштаб"),
        (r"copy(?: this| that| it)?", "скопируй"),
        (r"paste(?: this| that| it)?", "вставь"),
        (r"cut(?: this| that| it)?", "вырежи"),
        (r"select (?:all|everything)", "выдели все"),
        (r"undo", "отмени"),
        (r"save(?: this| it| (?:the |this )?(?:file|document))?", "сохрани"),
        (r"(?:take a |make a )?screenshot", "сделай скриншот"),
        (r"(?:scroll|page) down|(?:scroll )?lower", "вниз"),
        (r"(?:scroll|page) up|(?:scroll )?higher", "вверх"),
        (r"(?:scroll |go )?(?:to )?(?:the )?top(?: of the page)?", "в начало"),
        (r"(?:scroll |go )?(?:to )?(?:the )?(?:bottom|end)(?: of the page)?", "в конец"),
        (r"what time is it(?: now| right now| right)?|what(?:'s| is) the time(?: now)?|(?:tell me )?the time", "который час"),
        (r"what(?:'s| is) (?:the date|today's date|the date today)|what day is (?:it|today)(?: today)?|what date is it(?: today)?|(?:tell me )?(?:the|today's) date", "какое сегодня число"),
        (r"(?:(?:show|tell) (?:me )?)?(?:what(?:'s| is)?|(?:what|which) (?:programs?|apps?|applications?|process(?:es)?)(?: is| are)?) (?:using|loading|hogging|eating|taking|uses?|loads?|takes?|eats?)(?: up)?(?: (?:all|(?:the )?most)(?: of)?)?(?: (?:the|my))? (?:cpu|processor)(?: (?:the )?most)?(?: right)?(?: now)?", "что грузит процессор"),
        (r"(?:sync|synchronize|synchronise) (?:the |my )?(?:(?:computer|system|pc|windows)(?:'?s)? )?(?:time|clock)(?: (?:on|of) (?:the|my|this) (?:computer|pc))?(?: with (?:the )?(?:internet|time server))?", "синхронизируй время"),
        (r"lock (?:the |my )?(?:computer|screen|pc)", "заблокируй компьютер"),
        (r"(?:shut ?down|turn off|power off) (?:the |my )?(?:computer|pc)", "выключи компьютер"),
        (r"(?:restart|reboot) (?:the |my )?(?:computer|pc)", "перезагрузи компьютер"),
        (r"put (?:the |my )?(?:computer|pc) to sleep|sleep mode", "усыпи компьютер"),
        (r"(?:cancel|abort) (?:the )?(?:shut ?down|restart|reboot)", "отмени выключение"),
        // своё окно, разговор и как отвечать
        (r"show yourself|(?:open|show)(?: me)? your(?:self| window)|come back", "покажи свое окно"),
        (r"hide(?: yourself| your window)?|close your(?:self| window)", "спрячься"),
        (r"minimize your window", "сверни свое окно"),
        (r"(?:open|show)(?: me)? (?:your |the kira )(?:settings|preferences)", "открой свои настройки"),
        (r"(?:open|show)(?: me)? your models(?: page| section)?|open (?:the )?models (?:page|section)", "открой раздел модели"),
        (r"(?:open|show)(?: me)? your (?:features|skills|extras)|open (?:the )?(?:features|skills) (?:page|section)", "открой раздел возможности"),
        (r"(?:open|show)(?: me)? your help|open (?:the )?help (?:page|section)", "открой раздел помощь"),
        (r"(?:open|show)(?: me)? your donations?|open (?:the )?donations? (?:page|section)", "открой раздел донаты"),
        (r"(?:open|show)(?: me)? your monitor|open (?:the )?monitor (?:page|section)", "открой раздел монитор"),
        (r"clear (?:the |our |this )?(?:chat|conversation|history)|start (?:a )?new (?:chat|conversation)|start over", "очисти чат"),
        (r"(?:answer|reply|respond)(?: to)?(?: me)?(?: only)? (?:with|in|by) text|(?:don't|do not|stop) (?:speak|speaking|talk)(?:ing)? (?:out loud|aloud)|(?:answer|reply) silently", "отвечай текстом"),
        (r"(?:answer|reply|respond|speak)(?: to me)?(?: again)? (?:out loud|aloud|with (?:your )?voice)", "отвечай вслух"),
        (r"(?:show|turn on) (?:the )?(?:captions|subtitles)|(?:always )?show (?:the |your )?(?:text of (?:the |your )?answers|answers as text)", "показывай текст ответа"),
        (r"(?:hide|turn off) (?:the )?(?:captions|subtitles)|(?:don't|do not) show (?:the )?text", "не показывай текст"),
        (r"who are you|what are you", "кто ты"),
        (r"(?:what|which)(?: ai| language)? model (?:are you(?: (?:running|using|based))?(?: on)?|do you (?:use|run on|work on))|what do you run on", "на какой модели ты работаешь"),
        (r"(?:what|which) models (?:do you have|are (?:there|available)|can you use)|(?:list|show)(?: me)?(?: your| the| all)? models", "какие модели у тебя есть"),
        (r"(?:switch|go|change) back(?: to the (?:previous|last|old) model)?|(?:use|bring back|return) the (?:previous|last|old) model", "верни прежнюю модель"),
        (r"(?:switch to|use) (?:the |your |my )?(?:local|own) model|(?:switch to|use) (?:the |a )?model on (?:this|my|the) computer", "переключись на локальную модель"),
        // возможности
        (r"(?:turn on|enable|start|activate) (?:the )?gam(?:e|ing) mode", "включи игровой режим"),
        (r"(?:turn off|disable|stop|exit) (?:the )?gam(?:e|ing) mode", "выключи игровой режим"),
        (r"(?:bring|load|get) (?:the |your )?model(?: back)?|i(?:'m| am) done playing", "верни модель"),
        (r"what do you (?:know|remember)(?: about me)?", "что ты обо мне помнишь"),
        (r"forget everything(?: about me| you know about me)?|(?:clear|erase|wipe) (?:your |the )?memory", "забудь все"),
        (r"(?:start|begin|take|turn on) (?:a )?dictation|dictation(?: mode)?|write (?:down )?what i say", "начни диктовку"),
        (r"(?:stop|end|finish|turn off) (?:the )?dictation|dictation (?:off|over|done)", "конец диктовки"),
        (r"new paragraph", "новый абзац"),
        (r"new line|next line", "с новой строки"),
        (r"(?:delete|scratch|remove) (?:that|the last (?:phrase|sentence|part))", "удали последнее"),
        (r"(?:delete|remove) (?:the )?last word", "удали последнее слово"),
        (r"undo (?:that|it|this|(?:your |the )?last action|what you (?:just )?did|everything)|put (?:it|everything) back|revert(?: that| it)?", "верни как было"),
        (r"(?:learn|remember|recognize) my voice|(?:listen to|obey) only me|only listen to me", "узнавай мой голос"),
        (r"(?:what|which) reminders do i have|what are my reminders|(?:list|show|read)(?: me)? (?:all )?my (?:reminders|alarms|timers)", "какие у меня напоминания"),
        (r"(?:cancel|delete|remove|clear) all (?:my |the )?(?:reminders|alarms|timers)", "отмени все напоминания"),
        (r"(?:cancel|stop|delete|remove|turn off) (?:the |my )?timer", "отмени таймер"),
        (r"(?:cancel|stop|delete|remove|turn off) (?:the |my )?alarm", "отмени будильник"),
        (r"how (?:much time|long) (?:is )?(?:left|remaining)(?: on (?:the |my )?timer)?|how much (?:is left|longer)", "сколько осталось"),
        (r"(?:what are|list|show)(?: me)? my (?:own |custom )?commands|what commands do i have", "какие у меня команды"),
        (r"(?:fix|correct) (?:the |all )?(?:mistakes|errors|typos|grammar|spelling)(?: in (?:this|the text|it))?|proofread(?: this| it)?", "исправь ошибки"),
        (r"shorten(?: this| it| the text)?|make (?:this|it|the text) shorter", "сократи это"),
        (r"make (?:this|it|the text) (?:more )?polite(?:r)?", "сделай вежливее"),
        (r"make (?:this|it|the text) (?:more )?(?:formal|official)", "сделай официальнее"),
        (r"make (?:this|it|the text) (?:simpler|easier)|simplify(?: this| it)?", "сделай проще"),
        (r"rewrite(?: this| it| the text)?|rephrase(?: this| it)?", "перепиши это"),
        (r"(?:reply|answer|respond) politely", "ответь вежливо"),
        (r"read (?:this|it|the selection|the selected text)(?: to me)?(?: aloud| out loud)?", "прочитай это"),
        (r"translate(?: this| that| it| the (?:text|selection)| the selected text)?", "переведи это"),
        (r"open (?:this|that|the) (?:file|document)", "открой этот файл"),
        (r"describe (?:this |the |my )?(?:picture|image|photo|screen|screenshot)", "опиши картинку"),
    ]
    .into_iter()
    .map(|(r, to)| (Regex::new(&format!("^(?:{r})$")).unwrap(), to))
    .collect()
});

/// Остаток исходной фразы, начиная с того же слова: буквы и знаки остаются как сказаны.
fn tail(raw: &str, words: usize) -> String {
    let mut at = rx!(r"\S+").find_iter(raw).flatten().skip(words);
    at.next().map_or("", |m| &raw[m.start()..]).trim().to_string()
}
/// После этих слов фраза — задача для модели, а не имя программы.
fn tasky(s: &str) -> bool {
    is(rx!(r"\b(?:and|then|if|so that|after|before|when|which|that)\b"), s)
}

/// Русская просьба с тем же смыслом. None — фраза русская или незнакомая.
pub fn to_ru(text: &str) -> Option<String> {
    if has_russian(text) || !text.bytes().any(|b| b.is_ascii_alphabetic()) || text.len() > 600 {
        return None;
    }
    let raw = rx!(r"(?i)^(?:(?:please|kindly|well|so|ok|okay|now|hey|can you|could you|would you|will you|i want you to|i'd like you to|let's)[\s,]+)+").replace(text.trim(), "").into_owned();
    let raw = rx!(r"(?i)[\s,]+(?:please|for me|now)(?=[\s.!?]*$)").replace(&raw, "").into_owned();
    // «Open the» на слух не отличить от «opened the», а рассказывать ей о сделанном с этого слова не начинают.
    let raw = rx!(r"(?i)^(open|launch|start|clear|close|pause|minimize|maximize|mute|translate|delete|remove)e?d (?=(?:the|my|this)\b)").replace(&raw, "$1 ").into_owned();
    let s = clean(&raw);
    let said = |t: &str| Some(t.to_string());
    if let Some((_, to)) = FIXED.iter().find(|(r, _)| is(r, &s)) {
        return said(to);
    }
    let c = |r: &'static Regex| caps(r, &s);
    if let Some(m) = c(rx!(&format!(r"^(?:set |turn |put |change )?(?:the )?(?:volume|sound)(?: to| at)? ({N})(?: percent)?$"))) {
        return Some(format!("громкость {}", number(&m[1])?));
    }
    let down = |w: &str| ["down", "quieter", "lower", "decrease", "reduce", "softer"].contains(&w);
    let step = |w: &str, n: &str| Some(format!("сделай звук на {} процентов {}", number(n)?, if down(w) { "тише" } else { "громче" }));
    if let Some(m) = c(rx!(&format!(r"^(?:turn |bring )?(?:{WHOSE}|it) (up|down)(?: by)? ({N})(?: percent)?$"))).or_else(|| c(rx!(&format!(r"^(?:turn |bring )(up|down) {WHOSE}(?: by)? ({N})(?: percent)?$")))).or_else(|| c(rx!(&format!(r"^(lower|decrease|reduce|raise|increase) {WHOSE}(?: by)? ({N})(?: percent)?$")))) {
        return step(&m[1], &m[2]);
    }
    if let Some(m) = c(rx!(&format!(r"^(?:make |turn |set )?(?:{WHOSE}|it) (?:by )?({N})(?: percent)? (quieter|louder|lower|higher|softer)$"))) {
        return step(&m[2], &m[1]);
    }
    if let Some(m) = c(rx!(&format!(r"^(?:set |turn |put |change )?{WHOSE}(?: to| at)? ({N})(?: percent)?$"))) {
        return Some(format!("громкость {}", number(&m[1])?));
    }
    // -- музыка в названной программе и переключатели компьютера
    if let Some(m) = c(rx!(r"^(pause|stop|turn off|play|resume|continue|next|skip|previous) ?(?:(?:the |this |my )?(?:music|song|track|video|playback) ?)?(?:in |on )?(spotify|youtube|chrome|(?:the |my )?browser|apple music|vlc)$")) {
        let app = if m[2].ends_with("browser") { "браузере" } else { &m[2] };
        return Some(match &m[1] { "pause" | "stop" | "turn off" => format!("поставь музыку на паузу в {app}"), "next" | "skip" => format!("следующий трек в {app}"), "previous" => format!("предыдущий трек в {app}"), _ => format!("продолжи музыку в {app}") });
    }
    let switch = |w: &str| match w.trim_start_matches("the ").trim_start_matches("my ").trim_start_matches("windows ") {
        "wifi" | "wi-fi" | "wireless" => Some("вайфай"),
        "bluetooth" => Some("блютуз"),
        "airplane mode" | "flight mode" => Some("режим полета"),
        "firewall" => Some("брандмауэр"),
        "antivirus" | "antivirus protection" | "virus protection" | "defender" | "real-time protection" => Some("антивирус"),
        _ => None,
    };
    if let Some(m) = c(rx!(r"^(turn on|enable|switch on|activate|turn off|disable|switch off|deactivate) (.+)$")) {
        if let Some(w) = switch(&m[2]) {
            return Some(format!("{} {w}", if ["turn on", "enable", "switch on", "activate"].contains(&&m[1]) { "включи" } else { "выключи" }));
        }
    }
    if let Some(m) = c(rx!(r"^turn (.+) (on|off)$")) {
        if let Some(w) = switch(&m[1]) {
            return Some(format!("{} {w}", if &m[2] == "on" { "включи" } else { "выключи" }));
        }
    }
    if let Some(m) = c(rx!(r"^(?:close|quit|exit) (?:the |my )?([\w.-]+(?: [\w.-]+){0,2})$")).filter(|m| !tasky(&m[1]) && !is(rx!(r"\b(?:window|windows|tab|tabs|file|files|door|everything|all|page|settings|browser)\b|^(?:this|it|that|yourself|kira)$"), &m[1])) {
        return Some(format!("закрой {}", program(&m[1])));
    }
    if let Some(m) = c(rx!(r"^is (.+?) (?:on|off|enabled|disabled|running|active)$")) {
        if let Some(w) = switch(&m[1]) {
            return Some(format!("включен ли {w}"));
        }
    }
    if let Some(m) = c(rx!(&format!(r"^(?:set |turn |change )?(?:the )?(?:screen )?brightness(?: to| at)? ({N})(?: percent)?$"))) {
        return Some(format!("яркость {}", number(&m[1])?));
    }
    // -- таймеры и напоминания
    if let Some(m) = c(rx!(&format!(r"^(?:(?:set|start|create|make|put) )?(?:a |the )?timer (?:for |to |on )?((?:a )?half (?:an |a )?hour|an? hour and a half|one and a half hours|{N}[ -]{UNIT})(?: (?:for|to|called) (.+))?$"))) {
        let what = m.get(2).map_or(String::new(), |x| format!(" {}", x.as_str()));
        return Some(format!("поставь таймер на {}{what}", span(&m[1])?));
    }
    if let Some(m) = c(rx!(&format!(r"^(?:(?:set|start|create) )?(?:a |an )?({N}[ -]{UNIT}|half[ -]hour) timer$"))) {
        return Some(format!("поставь таймер на {}", span(&m[1].replace("half-hour", "half hour"))?));
    }
    if let Some(m) = c(rx!(&format!(r"^snooze(?: (?:it|that))?(?: for ({N}[ -]{UNIT}))?$"))) {
        return Some(m.get(1).and_then(|x| span(x.as_str())).map_or("отложи".into(), |x| format!("отложи на {x}")));
    }
    if let Some(m) = c(rx!(&format!(r"^(?:wake me(?: up)?|set (?:an |the |my )?alarm|(?:an )?alarm)(?: (?:for )?({DAY}))?(?: (?:at|for|to) ({T}))?(?: ({DAY}))?$"))) {
        let on = m.get(1).or(m.get(3)).and_then(|x| day(x.as_str())).map(|d| format!("{d} ")).unwrap_or_default();
        return Some(format!("поставь будильник {on}на {}", clock(m.get(2)?.as_str())?));
    }
    if let Some(r) = remind(&s) {
        return Some(r);
    }
    if let Some(m) = c(rx!(r"^(?:cancel|delete|remove) (?:the |my )?reminder (?:about |to |for )?(.+)$")) {
        return Some(format!("отмени напоминание про {}", &m[1]));
    }
    // -- память и свои команды: слова человека остаются как есть
    if let Some(m) = caps(rx!(r"(?is)^(?:remember|memorize|keep in mind)(?: this)?[\s,:]+(?:that\s+)?(.+)$"), &raw) {
        return Some(format!("запомни, что {}", m[1].trim()));
    }
    if let Some(m) = c(rx!(r"^forget (?:about |that )?(?!it$|that$|this$)(.+)$")) {
        return Some(format!("забудь про {}", &m[1]));
    }
    if let Some(m) = caps(rx!(r#"(?is)^(?:(?:create|add|make) (?:a |my )?(?:new )?command[\s,:]+)?(?:when|if|whenever) i say[\s,:]*["“«]?(.+?)["”»]?[,:]?\s+(?:then\s+)?((?:open|launch|start|run|play|pause|close|set|turn|mute|go to|search|type|press|minimize|show)\b.+)$"#), &raw) {
        // Шаги идут подряд: «open Chrome and Telegram, then set volume to 30».
        let mut verb = String::new();
        let steps: Vec<String> = rx!(r"(?i)\s*,\s*(?:and\s+)?(?:then\s+)?|\s+(?:and\s+)?then\s+|\s+and\s+").split(m[2].trim().trim_end_matches('.')).flatten().filter(|p| !p.trim().is_empty()).map(|p| {
            let first = p.split_whitespace().next().unwrap_or("").to_lowercase();
            if ["open", "launch", "start", "run"].contains(&first.as_str()) {
                verb = first;
            } else if !verb.is_empty() && to_ru(p).is_none() {
                return to_ru(&format!("{verb} {p}")).unwrap_or_else(|| format!("открой {p}"));
            }
            to_ru(p).unwrap_or_else(|| p.to_string())
        }).collect();
        return Some(format!("когда я скажу «{}», {}", m[1].trim().trim_end_matches([',', '.']), steps.join(", ")));
    }
    if let Some(m) = c(rx!(r"^(?:delete|remove|forget) (?:my |the )?command (.+)$")) {
        return Some(format!("удали команду {}", &m[1]));
    }
    // -- выделенный текст и файлы
    if let Some(m) = c(rx!(r"^translate(?: this| that| it| the (?:text|selection)| the selected text)? (?:in)?to (english|russian|german|french|spanish|italian|portuguese|polish|turkish|chinese|japanese|korean|ukrainian|romanian|arabic|hebrew|hindi)$")) {
        let to = match &m[1] { "english" => "английский", "russian" => "русский", "german" => "немецкий", "french" => "французский", "spanish" => "испанский", "italian" => "итальянский", "portuguese" => "португальский", "polish" => "польский", "turkish" => "турецкий", "chinese" => "китайский", "japanese" => "японский", "korean" => "корейский", "ukrainian" => "украинский", "romanian" => "румынский", "arabic" => "арабский", "hebrew" => "иврит", _ => "хинди" };
        return Some(format!("переведи это на {to}"));
    }
    if let Some(m) = c(rx!(r"^(?:search|look|find|check)(?: (?:in|through))? my (?:documents|files|docs)(?: for| about)? (.+)$")).or_else(|| c(rx!(r"^find (.+) in my (?:documents|files|docs)$"))) {
        return Some(format!("найди в моих документах {}", &m[1]));
    }
    if let Some(m) = c(rx!(r"^((?:what|who|where|when|how|which|is|are|does|do)\b.*?) (?:in|from) my (?:documents|files|docs)\b ?(.*)$")) {
        return Some(format!("в моих документах {} {}", &m[1], &m[2]).trim().into());
    }
    if is(rx!(r"^(?:what(?:'s| is)|explain|describe)\b.*\bon (?:the |my |this )?screen$|^(?:look at|take a look at) (?:the |my |this )?(?:screen|picture|image|photo|screenshot|window)\b"), &s) {
        return said("посмотри на экран");
    }
    // -- программы, сайты, поиск, кнопки, печать
    if let Some(m) = c(rx!(r"^(?:open|go to|visit|show)(?: the)?(?: site| website)? ((?:[\w-]+\.)+[a-z]{2,}(?:/\S*)?)$")) {
        return Some(format!("открой сайт {}", &m[1]));
    }
    if let Some(m) = c(rx!(r"^(?:google (?!(?:chrome|drive|maps|docs|play|photos|meet|earth|calendar|sheets|translate|assistant)\b)(?=\S+ \S)|look up |search(?: (?:the )?(?:web|internet|google|online))?(?: for)? |find (?:on|in) (?:the )?(?:web|internet) )(.+)$")) {
        return Some(format!("найди в интернете {}", &m[1]));
    }
    if let Some(m) = c(rx!(r"^(find|search for|open) (?:the |a )?file (?:called |named )?(.+)$")) {
        return Some(format!("{} файл {}", if &m[1] == "open" { "открой" } else { "найди" }, &m[2]));
    }
    if let Some(m) = c(rx!(r"^(?:switch|change)(?: over)? to (?:the )?(?:model )?(.+?)( model)?$")) {
        let sure = m.get(2).is_some() || s.contains("to model") || s.contains("the model ");
        return Some(format!("переключись на {}{}", if sure { "модель " } else { "" }, &m[1]));
    }
    if let Some(m) = c(rx!(r"^(?:your (?:new )?name is(?: now)?|(?:i(?:'ll| will) )?call yourself|change your name to|i(?:'ll| will) call you) ([a-z]{3,20})$")) {
        return Some(format!("тебя зовут {}", &m[1]));
    }
    if let Some(m) = c(rx!(r"^(double[ -]click|click|press|hit|tap)(?: on)?(?: the)?(?: (?:button|link|key|keys|tab))? (.+?)(?: (button|link|key|tab))?$")) {
        if !tasky(&m[2]) && m[2].split_whitespace().count() <= 5 {
            let twice = if m[1].starts_with("double") { "дважды " } else { "" };
            return Some(format!("{twice}нажми {}{}", if m.get(3).is_some_and(|x| x.as_str() != "key") { "кнопку " } else { "" }, m[2].replace("control", "ctrl")));
        }
    }
    if let Some(m) = c(rx!(r"^type (?:in )?.+$")) {
        return Some(format!("напечатай {}", tail(&raw, if m[0].starts_with("type in ") { 2 } else { 1 })));
    }
    if let Some(m) = c(rx!(r"^(open|launch|start|run(?! anyway)|show)(?: up)?(?: me)?(?: the| my)?(?: (?:app|program|application|game|folder))? (.+?)(?: (?:app|program|application|folder))?$")) {
        if !tasky(&m[2]) && m[2].split_whitespace().count() <= 4 {
            return Some(format!("{} {}", if &m[1] == "show" { "покажи" } else { "открой" }, program(&m[2])));
        }
    }
    None
}

/// «Remind me tomorrow at nine to call mom» и другие порядки слов.
fn remind(s: &str) -> Option<String> {
    let body = caps(rx!(r"^(?:(.+?) )?(?:remind me|set a reminder|create a reminder|add a reminder)(?: (.+))?$"), s)?;
    let front = body.get(1).map(|x| x.as_str());
    let mut rest = body.get(2).map_or(String::new(), |x| x.as_str().to_string());
    let mut when: Vec<String> = vec![];
    // Время бывает до просьбы, сразу после неё и в самом конце.
    if let Some(f) = front {
        when.push(moment(f)?);
    }
    let lead = rx!(&format!(r"^(?:for )?(in (?:(?:a )?half (?:an |a )?hour|{N}[ -]{UNIT})|(?:{DAY} )?at {T}(?: {DAY})?|{DAY})(?= (?:to|about|that|of)\b|$)"));
    let end = rx!(&format!(r"^(?:.*?(?: |^))(in (?:(?:a )?half (?:an |a )?hour|{N}[ -]{UNIT})|(?:{DAY} )?at {T}(?: {DAY})?|{DAY})$"));
    if when.is_empty() {
        if let Some((m, len)) = caps(lead, &rest).map(|m| (m[1].to_string(), m[0].len())) {
            when.push(moment(&m)?);
            rest = rest[len..].trim().into();
        } else if let Some(m) = caps(end, &rest).map(|m| m[1].to_string()) {
            when.push(moment(&m)?);
            rest = rest[..rest.len() - m.len()].trim().into();
        }
    }
    let what = rx!(r"^(?:to|about|that|of)(?: |$)").replace(&rest, "").trim().to_string();
    if when.is_empty() {
        return Some(format!("напомни {what}").trim().into());
    }
    Some(format!("напомни {} {what}", when.join(" ")).trim().into())
}
fn moment(s: &str) -> Option<String> {
    if let Some(x) = s.strip_prefix("in ") {
        return Some(format!("через {}", span(x)?));
    }
    if let Some(d) = day(s) {
        return Some(d.into());
    }
    let m = caps(rx!(&format!(r"^(?:({DAY}) )?at ({T}?)(?: ({DAY}))?$")), s)?;
    let on = m.get(1).or(m.get(3)).map(|x| day(x.as_str())).unwrap_or(Some(""))?;
    Some(format!("{on} в {}", clock(&m[2])?).trim().into())
}

/// Слова, без которых разговор не работает: их понимают прямо там, где слушают.
pub fn stop(s: &str) -> bool {
    is(rx!(r"^(?:(?:ok|okay|please|kira|no) )*(?:stop|wait|hold on|hang on|cancel|enough|that s enough|never ?mind|abort|hush)(?: (?:it|that|please|now|talking|a (?:second|minute|moment)|kira))*$"), s)
}
pub fn halt_word(w: &str) -> bool {
    ["stop", "wait", "cancel", "enough"].contains(&w)
}
pub fn shush(s: &str) -> bool {
    is(rx!(r"^(?:quiet|be quiet|silence|shut up|hush)(?: please)?$"), s)
}
pub fn yes_voice(s: &str) -> bool {
    is(rx!(r"^(?:yes |yeah |ok |okay )?(?:i )?(?:confirm(?:ed)?|approved?|go ahead|do it)(?: it| please)?$"), s)
}
pub fn yes(s: &str) -> bool {
    yes_voice(s) || is(rx!(r"^(?:yes|yeah|yep|sure|ok|okay|of course)(?: please| do it)?$"), s)
}
pub fn no(s: &str) -> bool {
    is(rx!(r"^(?:no|nope|don t|do not|cancel|stop|not now|never ?mind)(?: .*)?$"), s)
}
pub fn bye(s: &str) -> bool {
    is(rx!(r"^(?:thanks|thank you|bye|goodbye|bye bye|that s all|that is all|that s it|that will be all)(?: (?:kira|a lot|very much|bye))?$"), s)
}
pub fn repeat(s: &str) -> bool {
    is(rx!(r"^(?:repeat|repeat that|say (?:that|it) again|what did you say|come again|once more)(?: please)?$"), s)
}
/// Каких слов остановки ждать поверх своей речи.
pub const HALT_HINTS: [&str; 4] = ["Stop", "Wait", "Cancel", "Enough"];
/// «Think carefully: …»
pub fn hard(text: &str) -> (bool, String) {
    let r = rx!(r"(?i)(?:^|[\s,.;:-]+)(?:think (?:hard|carefully|deeply|it through|twice)(?: about (?:it|this|that))?|use (?:the |a )?(?:smart|smarter|big|hard) model)(?=[\s,.!?;:-]|$)[\s,.;:-]*");
    let trim = |s: &str| s.trim_matches([' ', ',', '.', ';', ':', '-']).to_string();
    let rest = trim(&r.replacen(text, 1, " "));
    (rest != trim(text), if rest.is_empty() { text.into() } else { rest })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Act;
    use crate::instant;

    #[test]
    fn requests_become_russian() {
        for (en, ru) in [
            ("Open the calculator.", "открой калькулятор"), ("Can you open Google Chrome, please?", "открой google chrome"), ("launch Telegram", "открой telegram"), ("opened the calculator.", "открой калькулятор"), ("Closed the window", "закрой окно"), ("open settings", "открой настройки"),
            ("Set the volume to forty percent", "громкость 40"), ("volume 25%", "громкость 25"), ("What time is it?", "который час"), ("What's the time?", "который час"), ("What day is it today?", "какое сегодня число"),
            ("Set a timer for five minutes", "поставь таймер на 5 минут"), ("set a ten minute timer", "поставь таймер на 10 минут"), ("timer for half an hour", "поставь таймер на 30 минут"),
            ("Remind me in twenty minutes to check the oven", "напомни через 20 минут check the oven"), ("Remind me tomorrow at nine to call mom.", "напомни завтра в 9:00 call mom"), ("remind me to call mom at 6:30 pm", "напомни в 18:30 call mom"),
            ("Remind me to buy milk tomorrow", "напомни завтра buy milk"), ("every day at 6:30 pm remind me to exercise", "напомни каждый день в 18:30 exercise"), ("remind me on friday at noon to submit the report", "напомни в пятницу в 12:00 submit the report"),
            ("wake me up at seven", "поставь будильник на 7:00"), ("Set an alarm for 7:15 am", "поставь будильник на 7:15 утра"), ("set an alarm for tomorrow at half past six", "поставь будильник завтра на 6:30"),
            ("Remember that my work folder is on drive D.", "запомни, что my work folder is on drive D."), ("forget about the work folder", "забудь про the work folder"),
            ("Type Hello, World!", "напечатай Hello, World!"), ("press control S", "нажми ctrl s"), ("click the Save button", "нажми кнопку save"), ("go to youtube.com", "открой сайт youtube.com"),
            ("search for cat videos", "найди в интернете cat videos"), ("find the file report.pdf", "найди файл report.pdf"), ("translate this into German", "переведи это на немецкий"),
            ("Switch to the Groq model", "переключись на модель groq"), ("your name is Alice", "тебя зовут alice"), ("clear the chat", "очисти чат"), ("undo that", "верни как было"),
            ("Turn the volume down by 10 percent", "сделай звук на 10 процентов тише"), ("make it 20% louder", "сделай звук на 20 процентов громче"), ("lower the computer volume by ten", "сделай звук на 10 процентов тише"), ("reduce the volume 10%", "сделай звук на 10 процентов тише"), ("set the computer volume to 30", "громкость 30"),
            ("When I say \"start work\", open Chrome and Telegram", "когда я скажу «start work», открой chrome, открой telegram"),
            ("What does it say about warranty in my documents?", "в моих документах what does it say about warranty"), ("what's the error on my screen?", "посмотри на экран"),
        ] {
            assert_eq!(to_ru(en).as_deref(), Some(ru), "{en}");
        }
    }
    #[test]
    fn the_rest_goes_to_the_model() {
        for t in ["How many planets are there?", "Tell me a joke", "open the mail and answer Anna", "открой калькулятор", "", "12:30", "What do you think about cats?", "write a poem", "Let's talk about movies"] {
            assert_eq!(to_ru(t), None, "{t}");
        }
    }
    #[test]
    fn quick_commands_work_in_english() {
        let a = |t: &str| instant::match_(t).map(|a| a.act);
        assert_eq!(a("Set the volume to thirty percent."), Some(Act::Volume { op: "set", value: 30 }));
        assert_eq!((a("what time is it"), a("What time is it right now?")), (Some(Act::Time), Some(Act::Time)));
        assert_eq!(to_ru("move the window right now").as_deref(), Some("окно вправо"));
        assert_eq!(a("press enter"), Some(Act::Press("enter".into())));
        assert_eq!(a("Type Good morning!"), Some(Act::Type("Good morning!".into())));
        assert_eq!(a("set a timer for two hours"), Some(Act::Timer { seconds: 7200, label: String::new() }));
        assert!(matches!(a("open notepad"), Some(Act::Open { name, .. }) if name == "блокнот"));
        assert_eq!(a("tell me a story"), None);
    }
    #[test]
    fn times() {
        for (t, want) in [("nine", "9:00"), ("9 pm", "21:00"), ("nine thirty", "9:30"), ("9:05 am", "9:05 утра"), ("12 am", "0:00"), ("quarter to five", "4:45"), ("eight in the evening", "20:00"), ("noon", "12:00"), ("seven o'clock", "7:00")] {
            assert_eq!(clock(t).as_deref(), Some(want), "{t}");
        }
        assert!(clock("banana").is_none() && clock("29").is_none());
        assert_eq!(number("twenty-five"), Some(25));
        assert_eq!(number("a hundred"), Some(100));
        assert_eq!((local("calculator"), local("telegram")), (Some("калькулятор"), None));
    }
    #[test]
    fn words_of_the_talk() {
        use crate::ru::norm;
        for t in ["Stop.", "stop talking", "Wait a minute", "cancel that", "That's enough"] {
            assert!(instant::stop(&norm(t)), "{t}");
        }
        assert!(instant::yes_voice(&norm("I confirm.")) && instant::yes_voice(&norm("Yes, confirm")) && !instant::yes_voice(&norm("Yes")) && instant::yes(&norm("Yes")));
        assert!(instant::no(&norm("No, don't")) && instant::bye(&norm("Thank you!")) && instant::repeat(&norm("Say that again")));
        for t in ["stop the music", "wait for the download", "stopwatch"] {
            assert!(!instant::stop(&norm(t)), "{t}");
        }
        assert_eq!(hard("Think carefully: why is the sky blue?"), (true, "why is the sky blue?".into()));
    }
}
