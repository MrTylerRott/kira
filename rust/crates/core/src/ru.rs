//! Русский текст: нормализация, числа словами, нечёткое сравнение.

use fancy_regex::{Captures, Regex};
use std::collections::HashMap;
use std::sync::LazyLock;

/// Выражение, собираемое один раз.
#[macro_export]
macro_rules! rx {
    ($s:expr) => {{
        static R: std::sync::LazyLock<fancy_regex::Regex> =
            std::sync::LazyLock::new(|| fancy_regex::Regex::new($s).expect("регулярное выражение"));
        &*R
    }};
}

/// Выражение, которое собирается на ходу, например с именем помощника: второй раз берётся готовым.
pub fn made(pattern: &str) -> std::sync::Arc<Regex> {
    static ALL: LazyLock<std::sync::Mutex<HashMap<String, std::sync::Arc<Regex>>>> = LazyLock::new(Default::default);
    let mut all = ALL.lock().unwrap();
    if let Some(r) = all.get(pattern) {
        return r.clone();
    }
    // Имя меняют редко, но копить старые незачем.
    if all.len() > 300 {
        all.clear();
    }
    let r = std::sync::Arc::new(Regex::new(pattern).expect("выражение"));
    all.insert(pattern.into(), r.clone());
    r
}

pub fn is(r: &Regex, s: &str) -> bool {
    r.is_match(s).unwrap_or(false)
}

pub fn caps<'t>(r: &Regex, s: &'t str) -> Option<Captures<'t>> {
    r.captures(s).ok().flatten()
}

fn sub(r: &Regex, s: &str, f: impl Fn(&Captures) -> String) -> String {
    r.replace_all(s, |c: &Captures| f(c)).into_owned()
}

const UNITS: [(&str, u32); 25] = [
    ("ноль", 0), ("один", 1), ("одну", 1), ("одна", 1), ("одного", 1), ("два", 2), ("две", 2), ("три", 3),
    ("четыре", 4), ("пять", 5), ("шесть", 6), ("семь", 7), ("восемь", 8), ("девять", 9), ("десять", 10),
    ("одиннадцать", 11), ("двенадцать", 12), ("тринадцать", 13), ("четырнадцать", 14), ("пятнадцать", 15),
    ("шестнадцать", 16), ("семнадцать", 17), ("восемнадцать", 18), ("девятнадцать", 19), ("", 1000),
];
const TENS: [(&str, u32); 9] = [
    ("двадцать", 20), ("тридцать", 30), ("сорок", 40), ("пятьдесят", 50), ("шестьдесят", 60), ("семьдесят", 70),
    ("восемьдесят", 80), ("девяносто", 90), ("сто", 100),
];

/// Нижний регистр, ё→е, без знаков препинания (кроме точки, слеша, @ и : внутри адресов).
pub fn norm(text: &str) -> String {
    let s = text.to_lowercase().replace('ё', "е").replace('%', " процентов ");
    let s = rx!(r#"[«»"“”„'`()!?;,…]"#).replace_all(&s, " ").into_owned();
    let s = rx!(r"(?<!\w)[.:/-]+|[.:/-]+(?!\w)").replace_all(&s, " ").into_owned(); // «сайт ozon.ru.» -> «сайт ozon.ru»
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// «25», «двадцать пять», «сто» -> число; None, если это не целиком число 0..199.
pub fn number(words: &str) -> Option<u32> {
    let n = norm(words);
    let toks: Vec<&str> = n.split_whitespace().collect();
    if toks.len() == 1 && toks[0].len() <= 4 && toks[0].bytes().all(|b| b.is_ascii_digit()) {
        return toks[0].parse().ok();
    }
    if toks.is_empty() || toks.len() > 3 {
        return None;
    }
    let (mut total, mut last) = (0, 1000);
    for t in toks {
        let (v, size) = if let Some(&(_, v)) = TENS.iter().find(|x| x.0 == t) {
            (v, if v == 100 { 100 } else { 10 })
        } else if let Some(&(_, v)) = UNITS.iter().find(|x| x.0 == t) {
            (v, 1)
        } else {
            return None;
        };
        if size >= last || (last == 10 && v >= 10) {
            return None;
        }
        total += v;
        last = size;
    }
    Some(total)
}

/// Число цифрами или словами — кусок выражения для команд.
pub static NUM: LazyLock<String> = LazyLock::new(|| {
    let all: Vec<&str> = TENS.iter().chain(UNITS.iter()).map(|x| x.0).filter(|w| !w.is_empty()).collect();
    format!(r"(?:\d{{1,4}}|(?:(?:{})(?:\s+|$)){{1,3}})", all.join("|"))
});

/// То же число, но без пробела после себя: для выражений, где за ним идёт ещё слово.
pub static COUNT: LazyLock<String> = LazyLock::new(|| {
    let all: Vec<&str> = TENS.iter().chain(UNITS.iter()).map(|x| x.0).filter(|w| !w.is_empty()).collect();
    format!(r"(?:\d{{1,4}}|(?:{w})(?: (?:{w})){{0,2}})", w = all.join("|"))
});

pub fn latin(text: &str) -> String {
    let mut out = String::new();
    for c in norm(text).chars() {
        out.push_str(match c {
            'а' => "a", 'б' => "b", 'в' => "v", 'г' => "g", 'д' => "d", 'е' => "e", 'ж' => "zh", 'з' => "z",
            'и' | 'й' => "i", 'к' => "k", 'л' => "l", 'м' => "m", 'н' => "n", 'о' => "o", 'п' => "p", 'р' => "r",
            'с' => "s", 'т' => "t", 'у' => "u", 'ф' => "f", 'х' => "h", 'ц' => "c", 'ч' => "ch", 'ш' => "sh",
            'щ' => "sch", 'ъ' | 'ь' => "", 'ы' => "y", 'э' => "e", 'ю' => "yu", 'я' => "ya",
            other => {
                out.push(other);
                continue;
            }
        });
    }
    out
}

/// Доля совпадения, как difflib.SequenceMatcher.ratio: пороги подобраны под неё.
pub fn ratio(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut at: HashMap<char, Vec<usize>> = HashMap::new();
    for (j, c) in b.iter().enumerate() {
        at.entry(*c).or_default().push(j);
    }
    if b.len() >= 200 {
        let many = b.len() / 100 + 1;
        at.retain(|_, v| v.len() <= many); // difflib не считает слишком частые буквы
    }
    let mut same = 0;
    let mut todo = vec![(0, a.len(), 0, b.len())];
    while let Some((alo, ahi, blo, bhi)) = todo.pop() {
        let (mut bi, mut bj, mut best) = (alo, blo, 0usize);
        let mut run: HashMap<usize, usize> = HashMap::new();
        for (i, c) in a.iter().enumerate().take(ahi).skip(alo) {
            let mut next = HashMap::new();
            for &j in at.get(c).map(|v| v.as_slice()).unwrap_or(&[]) {
                if j < blo {
                    continue;
                }
                if j >= bhi {
                    break;
                }
                let k = if j > 0 { run.get(&(j - 1)).copied().unwrap_or(0) } else { 0 } + 1;
                next.insert(j, k);
                if k > best {
                    (bi, bj, best) = (i + 1 - k, j + 1 - k, k);
                }
            }
            run = next;
        }
        while bi > alo && bj > blo && a[bi - 1] == b[bj - 1] {
            (bi, bj, best) = (bi - 1, bj - 1, best + 1);
        }
        while bi + best < ahi && bj + best < bhi && a[bi + best] == b[bj + best] {
            best += 1;
        }
        if best > 0 {
            same += best;
            todo.push((alo, bi, blo, bj));
            todo.push((bi + best, ahi, bj + best, bhi));
        }
    }
    2.0 * same as f64 / (a.len() + b.len()) as f64
}

/// Есть ли целое слово (или слова) `x` внутри `y`.
pub fn has_word(y: &str, x: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    y.match_indices(x).any(|(i, _)| {
        !y[..i].chars().next_back().is_some_and(word) && !y[i + x.len()..].chars().next().is_some_and(word)
    })
}

/// Похожесть двух названий 0..1; русская запись сравнивается и с латинской («дискорд»~Discord).
pub fn similar(a: &str, b: &str) -> f64 {
    let (x, y) = (norm(a), norm(b));
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    if x == y {
        return 1.0;
    }
    let best = ratio(&x, &y).max(ratio(&latin(&x), &latin(&y)));
    // целое слово внутри: «word» в «microsoft word»
    if x.chars().count() >= 4 && has_word(&y, &x) { best.max(0.9) } else { best }
}

pub fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Имя с экрана в том виде, в каком его видит модель.
pub fn shown(text: &str, limit: usize) -> String {
    let s = text.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "'").replace('<', "(").replace('>', ")");
    if s.chars().count() <= limit { s } else { cut(&s, limit - 1).trim_end().to_string() + "…" }
}

pub fn plural<'a>(n: u64, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    match (n % 10, n % 100) {
        (1, h) if h != 11 => one,
        (2..=4, h) if !(12..=14).contains(&h) => few,
        _ => many,
    }
}

const HUNDREDS: [&str; 10] =
    ["", "сто", "двести", "триста", "четыреста", "пятьсот", "шестьсот", "семьсот", "восемьсот", "девятьсот"];

fn say(n: u64) -> &'static str {
    let skip = ["одну", "одна", "одного", "две"];
    UNITS.iter().chain(TENS.iter()).find(|x| x.1 as u64 == n && !skip.contains(&x.0)).map_or("", |x| x.0)
}

fn below_1000(mut n: u64, female: bool, out: &mut Vec<&'static str>) {
    if n >= 100 {
        out.push(HUNDREDS[(n / 100) as usize]);
    }
    n %= 100;
    if n > 20 && n % 10 != 0 {
        out.push(say(n / 10 * 10));
        n %= 10;
    }
    match (n, female) {
        (0, _) => {}
        (1, true) => out.push("одна"),
        (2, true) => out.push("две"),
        _ => out.push(say(n)),
    }
}

/// 2026 -> «две тысячи двадцать шесть»; до миллиарда.
pub fn words(n: u64, female: bool) -> String {
    if n == 0 {
        return "ноль".into();
    }
    let mut out = vec![];
    let (m, t) = (n / 1_000_000, n / 1000 % 1000);
    if m > 0 {
        below_1000(m, false, &mut out);
        out.push(plural(m, "миллион", "миллиона", "миллионов"));
    }
    if t > 0 {
        below_1000(t, true, &mut out);
        out.push(plural(t, "тысяча", "тысячи", "тысяч"));
    }
    below_1000(n % 1000, female, &mut out);
    out.join(" ")
}

pub const MONTHS: [&str; 12] = [
    "января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря",
];

fn ord(n: u64) -> Option<&'static str> {
    Some(match n {
        1 => "перв", 2 => "втор", 3 => "трет", 4 => "четверт", 5 => "пят", 6 => "шест", 7 => "седьм", 8 => "восьм",
        9 => "девят", 10 => "десят", 11 => "одиннадцат", 12 => "двенадцат", 13 => "тринадцат", 14 => "четырнадцат",
        15 => "пятнадцат", 16 => "шестнадцат", 17 => "семнадцат", 18 => "восемнадцат", 19 => "девятнадцат",
        20 => "двадцат", 30 => "тридцат", 40 => "сороков", 50 => "пятидесят", 60 => "шестидесят", 70 => "семидесят",
        80 => "восьмидесят", 90 => "девяност", _ => return None,
    })
}

/// Порядковое 1..99: 26, «ьего», «ого» -> «двадцать шестого».
fn ordinal(n: u64, soft: &str, hard: &str) -> String {
    let last = if ord(n).is_some() { n } else { n % 10 };
    let head = if n != last { format!("{} ", say(n - last)) } else { String::new() };
    format!("{head}{}{}", ord(last).unwrap_or(""), if last == 3 { soft } else { hard })
}

/// 2026, «ьем», «ом» -> «две тысячи двадцать шестом».
fn year_said(year: u64, soft: &str, hard: &str) -> String {
    if year == 1900 || year == 2000 {
        return format!("{}{hard}", if year == 1900 { "тысяча девятисот" } else { "двухтысячн" });
    }
    if year % 100 == 0 {
        return words(year, false);
    }
    let century = words(year - year % 100, false);
    format!("{} {}", century.strip_prefix("одна ").unwrap_or(&century), ordinal(year % 100, soft, hard))
}

fn date_said(day: u64, month: u64, year: u64) -> String {
    format!("{} {} {} года", ordinal(day, "ье", "ое"), MONTHS[month as usize - 1], year_said(year, "ьего", "ого"))
}

fn int(s: &str) -> u64 {
    s.parse().unwrap_or(0)
}

/// Код или часть номера: ведущие нули слышны, «05» -> «ноль пять».
fn digits(d: &str) -> String {
    let rest = d.trim_start_matches('0');
    let mut out = vec!["ноль".to_string(); d.len() - rest.len()];
    if !rest.is_empty() {
        out.push(words(int(d), false));
    }
    out.join(" ")
}

static DAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)(?:(?<!\w)(с|со|до|от|после|около)\s+)?(?<![\d.,:-])([1-9]|[12]\d|3[01])\s+({})(?!\w)",
        MONTHS.join("|")
    ))
    .unwrap()
});

fn whole(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

/// Числа, даты и время словами: голос читает цифры с ошибками.
pub fn spell(text: &str) -> String {
    let g = |m: &Captures, i: usize| m.get(i).map_or(String::new(), |x| x.as_str().to_string());
    let s = sub(
        rx!(r"(?<![\d+])(\+\d|8)[ \x{a0}(-]*(\d{3})[ \x{a0})-]*(\d{3})[ \x{a0}-]?(\d{2})[ \x{a0}-]?(\d{2})(?!\d)"),
        text,
        |m| {
            let head = if m[1].starts_with('+') { format!("плюс {}", words(int(&m[1][1..]), false)) } else { "восемь".into() };
            std::iter::once(head).chain((2..6).map(|i| digits(&m[i]))).collect::<Vec<_>>().join(", ")
        },
    );
    let s = sub(rx!(r"(?<![\d+])\+\d{1,3}(?:[ \x{a0}-]\d{2,4}){2,5}(?!\d)"), &s, |m| {
        let parts: Vec<String> = m[0].split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(digits).collect();
        format!("плюс {}", parts.join(", "))
    });
    let s = sub(rx!(r"(?<![\d.])(0?[1-9]|[12]\d|3[01])\.(0?[1-9]|1[0-2])\.((?:19|20)\d\d)(?!\.?\d)"), &s, |m| {
        date_said(int(&m[1]), int(&m[2]), int(&m[3]))
    });
    let s = sub(rx!(r"(?<![\d-])((?:19|20)\d\d)-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])(?!-?\d)"), &s, |m| {
        date_said(int(&m[3]), int(&m[2]), int(&m[1]))
    });
    let s = sub(rx!(r"(?<![\d:])([01]?\d|2[0-4]):([0-5]\d)(?::([0-5]\d))?(?![\d:])"), &s, |m| {
        if &m[2] == "00" && int(&m[1]) == 0 && m.get(3).is_none() {
            return "ноль ноль".into();
        }
        let mut out = vec![words(int(&m[1]), false)];
        for i in 2..4 {
            if let Some(x) = m.get(i) {
                out.push(if x.as_str() == "00" { "ноль ноль".into() } else { digits(x.as_str()) });
            }
        }
        out.join(" ")
    });
    // версии и адреса
    let s = sub(rx!(r"(?<![\w.])\d+(?:\.\d+){2,}"), &s, |m| m[0].replace('.', " точка "));
    let s = sub(rx!(r"(?<!\d)(?<!\d[ \x{a0}\x{202f}])[1-9]\d{0,2}(?:[ \x{a0}\x{202f}]\d{3})+(?!\d)"), &s, |m| {
        m[0].chars().filter(|c| c.is_ascii_digit()).collect()
    });
    let s = sub(rx!(r"(?<![\d,])\d{1,3}(?:(?:,000)+|(?:,\d{3}){2,})(?![\d,])"), &s, |m| m[0].replace(',', ""));
    let s = sub(rx!(r"(?<=\d)\s*руб\.(?=\s*$|\s+[А-ЯЁA-Z])"), &s, |_| "₽.".into());
    let s = sub(rx!(r"(?<=\d)\s*руб\.?(?!\w)"), &s, |_| "₽".into());
    let s = sub(rx!(r"(\d+(?:[.,]\d+)?)\s*%"), &s, |m| {
        let w = if whole(&m[1]) { plural(int(&m[1]), "процент", "процента", "процентов") } else { "процента" };
        format!("{} {w}", &m[1])
    });
    let s = sub(rx!(r"([$€])\s*(\d+(?:[.,]\d+)?)|(\d+(?:[.,]\d+)?)\s*([₽$€])"), &s, |m| {
        let n = m.get(2).or(m.get(3)).map_or("", |x| x.as_str());
        let (a, b, c) = match m.get(1).or(m.get(4)).map_or("", |x| x.as_str()) {
            "₽" => ("рубль", "рубля", "рублей"),
            "$" => ("доллар", "доллара", "долларов"),
            _ => ("евро", "евро", "евро"),
        };
        format!("{n} {}", if whole(n) { plural(int(n), a, b, c) } else { b })
    });
    let s = sub(&DAY, &s, |m| {
        let n = int(&m[2]);
        match m.get(1) {
            Some(p) => format!("{} {} {}", p.as_str(), ordinal(n, "ьего", "ого"), &m[3]),
            None => format!("{} {}", ordinal(n, "ье", "ое"), &m[3]),
        }
    });
    let s = sub(rx!(r"(?<![\d.,:-])((?:1[1-9]|20)\d\d)\s+(году|года)(?!\w)"), &s, |m| {
        let (soft, hard) = if &m[2] == "году" { ("ьем", "ом") } else { ("ьего", "ого") };
        format!("{} {}", year_said(int(&m[1]), soft, hard), &m[2])
    });
    // Существительные, при которых «один» и «два» меняют род.
    let s = sub(
        rx!(r"(?<![\d.,])(\d{1,9})(\s+)((?:минут|секунд|недел|тысяч|копеек|копейк|штук|страниц|программ|модел|кнопк|кнопок|строк|папк|папок|вкладк|вкладок|песн|песен|задач|ошибк|ошибок)\w{0,2})(?!\w)"),
        &s,
        |m| {
            let mut said = words(int(&m[1]), true);
            if said.ends_with("одна") {
                let end = m[3].chars().last().unwrap_or(' ');
                if "ую".contains(end) {
                    said = said.trim_end_matches('а').to_string() + "у"; // «через одну минуту»
                } else if "ыи".contains(end) {
                    said = said.trim_end_matches('а').to_string() + "ой"; // «до одной минуты»
                }
            }
            format!("{said}{}{}", &m[2], &m[3])
        },
    );
    let s = sub(
        rx!(r"(?<![\d.,])((?:\d{0,8}[02-9])?1)(\s+(?:окно|письмо|сообщение|слово|место|напоминание|обновление))(?!\w)"),
        &s,
        |m| {
            let w = words(int(&m[1]), false);
            format!("{}одно{}", w.strip_suffix("один").unwrap_or(&w), &m[2])
        },
    );
    let s = sub(rx!(r"(?<![\w)])[-−–](?=\d)"), &s, |_| "минус ".into());
    let s = sub(rx!(r"(?<![\w)+])\+(?=\d)"), &s, |_| "плюс ".into());
    let s = sub(rx!(r"(\d+(?:[.,]\d+)?)\s*°\s*[CcСс]?(?!\w)"), &s, |m| {
        let w = if whole(&m[1]) { plural(int(&m[1]), "градус", "градуса", "градусов") } else { "градуса" };
        format!("{} {w}", &m[1])
    });
    let s = sub(rx!(r"(?<=\d)[.,](?=\d)"), &s, |_| " и ".into());
    let s = sub(rx!(r"(?<=[^\W\d_])(?=\d)|(?<=\d)(?=[^\W\d_])"), &s, |_| " ".into()); // «v2», «5ГБ»
    sub(rx!(r"\d+"), &s, |m| {
        let d = g(m, 0);
        if d.len() > 9 {
            return d.chars().map(|c| words(c.to_digit(10).unwrap_or(0) as u64, false)).collect::<Vec<_>>().join(" ");
        }
        if d.starts_with('0') && d.len() > 1 { digits(&d) } else { words(int(&d), false) }
    })
}

/// «Нажал «Сохранить».» -> «Нажала…»: женским голосом помощник говорит о себе в женском роде. Чужое в кавычках не трогаем.
pub fn feminine(text: &str) -> String {
    let she = |m: &Captures| {
        let w = match m[2].to_lowercase().as_str() {
            "нашёл" => "нашла", "нажал" => "нажала", "напечатал" => "напечатала", "остановился" => "остановилась",
            "понял" => "поняла", "говорил" => "говорила", "открыл" => "открыла", "сделал" => "сделала", "перевёл" => "перевела",
            "запомнил" => "запомнила", "забыл" => "забыла", "вернул" => "вернула", "сократил" => "сократила", "исправил" => "исправила",
            "переписал" => "переписала", "отменил" => "отменила", "расслышал" => "расслышала",
            _ => "смогла",
        };
        let big = m[2].chars().next().is_some_and(char::is_uppercase);
        let mut c = w.chars();
        let first = c.next().unwrap_or(' ');
        let w = if big { first.to_uppercase().collect::<String>() + c.as_str() } else { w.to_string() };
        format!("{}{w}", &m[1])
    };
    // Слово о себе стоит в начале фразы или в её конце: «Не нашёл программу», «Файл «отчёт» не нашёл».
    let out = sub(
        rx!(r"(?i)((?:^|[.!?]\s+)(?:Я\s+)?(?:Не\s+)?)(нашёл|нажал|напечатал|остановился|понял|говорил|открыл|сделал|перевёл|запомнил|забыл|вернул|сократил|исправил|переписал|отменил|расслышал|смог)(?!\w)"),
        text,
        she,
    );
    sub(
        rx!(r"(?i)((?:^|\s)(?:не|я)\s+)(нашёл|нажал|напечатал|остановился|понял|говорил|открыл|сделал|перевёл|запомнил|забыл|вернул|сократил|исправил|переписал|отменил|расслышал|смог)(?=[.!?]|$)"),
        &out,
        she,
    )
}
