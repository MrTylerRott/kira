//! Живой голос: Vosk TTS 0.10. Ударения — по словарю на два миллиона слов, омографы («за́мок» и «замо́к») и «ё» — по
//! смыслу фразы (RUAccent), интонация — от языковой модели, которая читает фразу целиком. Всё на процессоре, без сети.
//!
//! Порядок сборки входов повторяет пакет vosk-tts (Apache-2.0), выбор омографов — RUAccent (MIT).

use crate::ru::is;
use crate::rx;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{LazyLock, Mutex, RwLock};

pub const RATE: usize = 22_050;

fn bad(what: &str) -> impl Fn(ort::Error) -> String + '_ {
    move |e| format!("Голос: {what}: {e}")
}

/// Одна библиотека расчётов на программу — та же, что у распознавания речи.
fn runtime() -> Result<Environment, String> {
    static ONE: std::sync::OnceLock<Result<Environment, String>> = std::sync::OnceLock::new();
    ONE.get_or_init(|| {
        let name = if cfg!(windows) { "onnxruntime.dll" } else if cfg!(target_os = "macos") { "libonnxruntime.dylib" } else { "libonnxruntime.so" };
        // В Linux она уже загружена вместе с библиотекой речи: по имени система отдаст ту же самую, а по пути завела бы вторую.
        let near = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default();
        let file = [near.join(name), near.join("../Frameworks").join(name)].into_iter().find(|p| p.is_file() && !cfg!(target_os = "linux")).unwrap_or_else(|| name.into());
        let e = |e: String| format!("Не загрузилась библиотека расчётов: {e}");
        ort::init_from(&file).map_err(|x| e(x.to_string()))?.with_telemetry(false).build().map_err(|x| e(x.to_string()))
    }).clone()
}

fn session(path: &Path, threads: usize) -> Result<Mutex<Session>, String> {
    let e = |e: String| format!("Голос не запустился, файл {}: {e}", path.file_name().unwrap_or_default().to_string_lossy());
    let b = Session::builder(&runtime()?).map_err(|x| e(x.to_string()))?;
    let b = b.with_intra_threads(threads).map_err(|x| e(x.to_string()))?;
    let mut b = b.with_inter_threads(1).map_err(|x| e(x.to_string()))?;
    b.commit_from_file(path).map(Mutex::new).map_err(|x| e(x.to_string()))
}

// -- разбиение слов на части, как у BERT ------------------------------------------------------------------

struct Pieces {
    ids: HashMap<String, i64>,
}
struct Token {
    id: i64,
    /// начало слова или знак
    head: bool,
    mark: bool,
}

impl Pieces {
    fn open(path: &Path) -> Result<Self, String> {
        let t = std::fs::read_to_string(path).map_err(|e| format!("Голос: не читается {}: {e}", path.display()))?;
        Ok(Pieces { ids: t.lines().enumerate().map(|(i, w)| (w.to_string(), i as i64)).collect() })
    }
    /// Метки, которых нет в файле слов.
    fn with(mut self, more: &[(&str, i64)]) -> Self {
        self.ids.extend(more.iter().map(|(w, i)| (w.to_string(), *i)));
        self
    }
    fn id(&self, w: &str) -> i64 {
        self.ids.get(w).or(self.ids.get("[UNK]")).copied().unwrap_or(0)
    }
    fn cut(&self, text: &str) -> Vec<Token> {
        let mut out = vec![];
        // <w> и </w> — цельные метки, остальные знаки препинания стоят отдельно.
        for w in rx!(r"</?w>|\w+|[^\w\s]").find_iter(text).flatten() {
            let w = w.as_str();
            let one = !w.chars().next().is_some_and(char::is_alphanumeric);
            if let (Some(id), true) = (self.ids.get(w), one || self.ids.contains_key(w)) {
                out.push(Token { id: *id, head: true, mark: one });
                continue;
            }
            // «_» для BERT — знак, а не буква; в речи его не бывает.
            let c: Vec<char> = w.chars().collect();
            if c.len() > 100 {
                out.push(Token { id: self.id("[UNK]"), head: true, mark: false }); // не слово, а код или ссылка
                continue;
            }
            let (mut from, mut mine) = (0, vec![]);
            while from < c.len() {
                let hit = (from + 1..=c.len()).rev().find_map(|to| {
                    let s: String = c[from..to].iter().collect();
                    self.ids.get(&if from > 0 { format!("##{s}") } else { s }).map(|id| (*id, to))
                });
                let Some((id, to)) = hit else {
                    mine = vec![Token { id: self.id("[UNK]"), head: true, mark: false }];
                    break;
                };
                mine.push(Token { id, head: from == 0, mark: false });
                from = to;
            }
            out.append(&mut mine);
        }
        out
    }
}

type Row = (Vec<i64>, Vec<i64>, Vec<i64>);
fn feed(s: &Mutex<Session>, (ids, mask, kind): Row) -> Result<(Vec<i64>, Vec<f32>), String> {
    let n = ids.len();
    let t = |v: Vec<i64>| Tensor::from_array(([1usize, n], v)).map_err(bad("вход"));
    let mut s = s.lock().unwrap();
    let mut i: Vec<(&str, ort::session::SessionInputValue)> = vec![("input_ids", t(ids)?.into()), ("attention_mask", t(mask)?.into())];
    // Третий вход есть не у всех этих моделей.
    if s.inputs().iter().any(|x| x.name() == "token_type_ids") {
        i.push(("token_type_ids", t(kind)?.into()));
    }
    let o = s.run(i).map_err(bad("расчёт"))?;
    let (shape, v) = o[0].try_extract_tensor::<f32>().map_err(bad("ответ"))?;
    Ok((shape.iter().copied().collect(), v.to_vec()))
}

// -- словарь произношений -----------------------------------------------------------------------------------

/// Файл строк «слово<TAB>звуки» по алфавиту. Девяносто мегабайт в памяти не держим: ищем делением пополам на диске.
struct Dictionary(Mutex<std::fs::File>, u64);

impl Dictionary {
    fn open(path: &Path) -> Result<Self, String> {
        let f = std::fs::File::open(path).map_err(|e| format!("Голос: нет словаря: {e}"))?;
        let n = f.metadata().map_err(|e| e.to_string())?.len();
        Ok(Dictionary(Mutex::new(f), n))
    }
    fn find(&self, word: &str) -> Option<String> {
        let mut f = self.0.lock().unwrap();
        let (mut lo, mut hi) = (0u64, self.1);
        while lo < hi {
            let mid = (lo + hi) / 2;
            // Ближайшее начало строки не раньше mid: читаем с предыдущего знака, чтобы не пропустить строку,
            // которая начинается ровно здесь.
            let from = mid.saturating_sub(1);
            f.seek(SeekFrom::Start(from)).ok()?;
            let mut r = BufReader::with_capacity(512, &mut *f);
            let mut skip = vec![];
            let start = if mid == 0 { 0 } else { from + r.read_until(b'\n', &mut skip).ok()? as u64 };
            let mut line = vec![];
            let n = r.read_until(b'\n', &mut line).ok()? as u64;
            if n == 0 || start >= hi {
                hi = mid;
                continue;
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            let (w, sounds) = line.trim_end().split_once('\t')?;
            match w.as_bytes().cmp(word.as_bytes()) {
                std::cmp::Ordering::Equal => return Some(sounds.into()),
                std::cmp::Ordering::Less => lo = start + n,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }
}

/// Есть ли слово в словаре — для проверок.
pub fn lookup(file: &Path, words: &[&str]) -> Result<Vec<Option<String>>, String> {
    let d = Dictionary::open(file)?;
    Ok(words.iter().map(|w| d.find(w)).collect())
}

const VOWELS: &str = "аеёиоуыэюя";

/// Ударения, которые поправил человек: слово и номер ударной гласной. Они главнее словаря.
pub static OWN: LazyLock<RwLock<HashMap<String, usize>>> = LazyLock::new(Default::default);

pub fn vowel(c: char) -> bool {
    VOWELS.contains(c)
}
pub fn vowels(word: &str) -> usize {
    word.chars().filter(|c| vowel(*c)).count()
}
/// Номер ударной гласной: «пон+яла» -> 1.
pub fn place(marked: &str) -> Option<usize> {
    marked.find('+').map(|i| vowels(&marked[..i]))
}
/// Поставить ударение: («поняла», 2) -> «понял+а».
pub fn mark(word: &str, at: usize) -> String {
    match word.char_indices().filter(|x| vowel(x.1)).nth(at) {
        Some((i, _)) => format!("{}+{}", &word[..i], &word[i..]),
        None => word.into(),
    }
}
fn beat(p: &str) -> bool {
    p.len() == 2 && p.ends_with(['0', '1'])
}
/// Где ударение в записи словаря.
pub fn place_of(sounds: &str) -> Option<usize> {
    sounds.split_whitespace().filter(|p| beat(p)).position(|p| p.ends_with('1'))
}

/// Проверенные ударения: где ошибся словарь («+украины» вместо «укра+ины») или второе чтение в списке омографов выдумано
/// («пон+ял», «двер+и»). Собрано сверкой словаря с openrussian.org и прогоном сорока тысяч предложений, спорное просмотрено.
static KNOWN: LazyLock<HashMap<String, usize>> = LazyLock::new(|| include_str!("../data/stress.txt").lines().filter_map(|l| Some((l.replace('+', ""), place(l)?))).collect());

/// Звуки слова по буквам; ударная гласная отмечена плюсом перед ней.
pub fn sounds(word: &str) -> Vec<String> {
    let mut c: Vec<(char, u8)> = vec![('#', 0)];
    let mut hit = 0;
    for x in word.chars() {
        if x == '+' {
            hit = 1;
        } else {
            c.push((x, hit));
            hit = 0;
        }
    }
    c.push(('#', 0));
    let mut out: Vec<String> = vec![];
    for i in 1..c.len() - 1 {
        let (x, stress) = c[i];
        let (prev, next) = (c[i - 1].0, c[i + 1].0);
        let soft = "яёюиье".contains(next);
        let plain = match x {
            'б' => "b", 'в' => "v", 'г' => "g", 'д' => "d", 'з' => "z", 'к' => "k", 'л' => "l", 'м' => "m", 'н' => "n", 'п' => "p", 'р' => "r", 'с' => "s", 'т' => "t", 'ф' => "f", 'х' => "h",
            _ => "",
        };
        if !plain.is_empty() {
            out.push(format!("{plain}{}", if soft { "j" } else { "" }));
            continue;
        }
        let other = match x {
            'ж' => "zh", 'ц' => "c", 'ч' => "ch", 'ш' => "sh", 'щ' => "sch", 'й' => "j",
            _ => "",
        };
        if !other.is_empty() {
            out.push(other.into());
            continue;
        }
        let v = match x {
            'а' | 'я' => "a", 'у' | 'ю' => "u", 'о' | 'ё' => "o", 'э' | 'е' => "e", 'и' => "i", 'ы' => "y",
            _ => continue,
        };
        if "яюеё".contains(x) && "#ъьаяоёуюэеиы-".contains(prev) {
            out.push("j".into());
        }
        out.push(format!("{v}{stress}"));
    }
    out
}

/// Английские слова русскими буквами: частые — как их говорят, остальные — по правилам чтения.
pub fn russian(word: &str) -> String {
    const KNOWN: [(&str, &str); 52] = [
        ("windows", "в+индоус"), ("chrome", "хр+ом"), ("google", "г+угл"), ("telegram", "телегр+ам"), ("youtube", "ют+уб"), ("word", "в+орд"), ("excel", "экс+ель"), ("discord", "диск+орд"), ("steam", "ст+им"), ("claude", "кл+од"),
        ("whatsapp", "вотс+ап"), ("strata", "стр+ата"), ("microsoft", "майкрос+офт"), ("apple", "+эпл"), ("mac", "м+ак"), ("iphone", "айф+он"), ("wi-fi", "вай-ф+ай"), ("wifi", "вайф+ай"), ("wi", "в+ай"), ("fi", "ф+ай"), ("bluetooth", "блют+уз"), ("email", "им+ейл"),
        ("e-mail", "им+ейл"), ("gmail", "джим+ейл"), ("spotify", "спотиф+ай"), ("photoshop", "фотош+оп"), ("github", "гитх+аб"), ("python", "п+айтон"), ("office", "+офис"), ("outlook", "аутл+ук"), ("edge", "+эдж"), ("safari", "саф+ари"), ("firefox", "файрф+окс"),
        ("zoom", "з+ум"), ("teams", "т+имс"), ("skype", "ск+айп"), ("ok", "ок+ей"), ("online", "онл+айн"), ("pro", "пр+о"), ("max", "м+акс"), ("mini", "м+ини"), ("plus", "пл+юс"), ("home", "х+оум"), ("game", "г+ейм"), ("music", "м+юзик"), ("video", "в+идео"),
        ("opus", "+опус"), ("sonnet", "сонн+ет"), ("haiku", "х+айку"), ("kira", "к+ира"), ("explorer", "эксплор+ер"), ("calculator", "калькул+ятор"),
    ];
    // Сокращения читаются по буквам: PDF, USB.
    let caps = (2..=4).contains(&word.len()) && word.chars().all(|c| c.is_ascii_uppercase());
    let word = word.to_lowercase();
    let word = word.as_str();
    if let Some(k) = KNOWN.iter().find(|k| k.0 == word) {
        return k.1.into();
    }
    if caps || (word.len() <= 4 && !word.chars().any(|c| "aeiouy".contains(c))) {
        let names = [("a", "эй"), ("b", "би"), ("c", "си"), ("d", "ди"), ("e", "и"), ("f", "эф"), ("g", "джи"), ("h", "эйч"), ("i", "ай"), ("j", "джей"), ("k", "кей"), ("l", "эл"), ("m", "эм"), ("n", "эн"), ("o", "оу"), ("p", "пи"), ("q", "кью"), ("r", "ар"), ("s", "эс"), ("t", "ти"), ("u", "ю"), ("v", "ви"), ("w", "дабл ю"), ("x", "экс"), ("y", "уай"), ("z", "зет")];
        return word.chars().filter_map(|c| names.iter().find(|n| n.0.starts_with(c)).map(|n| n.1)).collect();
    }
    let mut s = word.to_string();
    for (a, b) in [("tion", "шн"), ("sch", "ш"), ("tch", "ч"), ("sh", "ш"), ("ch", "ч"), ("th", "т"), ("ph", "ф"), ("ck", "к"), ("oo", "у"), ("ee", "и"), ("ea", "и"), ("qu", "кв"), ("ou", "ау"), ("ow", "оу"), ("ay", "ей"), ("ai", "ей"), ("igh", "ай"), ("wh", "в"), ("x", "кс")] {
        s = s.replace(a, b);
    }
    if s.len() > 3 && s.ends_with('e') {
        s.pop();
    }
    s.chars().map(|c| match c {
        'a' => 'а', 'b' => 'б', 'c' => 'к', 'd' => 'д', 'e' => 'е', 'f' => 'ф', 'g' => 'г', 'h' => 'х', 'i' | 'y' => 'и', 'j' => 'ж', 'k' | 'q' => 'к', 'l' => 'л', 'm' => 'м', 'n' => 'н', 'o' => 'о', 'p' => 'п', 'r' => 'р', 's' => 'с', 't' => 'т', 'u' => 'у', 'v' | 'w' => 'в', 'z' => 'з',
        c => c,
    }).collect()
}

// -- ударения по смыслу ------------------------------------------------------------------------------------------

struct Accents {
    pieces: Pieces,
    model: Mutex<Session>,
    words: HashMap<String, Vec<String>>,
    yo: HashMap<String, String>,
    yo_maybe: HashMap<String, String>,
    yo_pieces: Pieces,
    yo_model: Mutex<Session>,
    letters: Pieces,
    guess: Mutex<Session>,
}

fn packed<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T, String> {
    let e = |e: String| format!("Голос: не читается {}: {e}", p.display());
    let f = std::fs::File::open(p).map_err(|x| e(x.to_string()))?;
    let mut t = String::new();
    flate2::read::GzDecoder::new(f).read_to_string(&mut t).map_err(|x| e(x.to_string()))?;
    serde_json::from_str(&t).map_err(|x| e(x.to_string()))
}

impl Accents {
    fn open(d: &Path) -> Result<Self, String> {
        let mut words: HashMap<String, Vec<String>> = packed(&d.join("omographs.json.gz"))?;
        words.insert("коса".into(), vec!["к+оса".into(), "кос+а".into()]);
        Ok(Accents {
            pieces: Pieces::open(&d.join("omograph.txt"))?.with(&[("<w>", 30_522), ("</w>", 30_523)]), model: session(&d.join("omograph.onnx"), 2)?, words, yo: packed(&d.join("yo_words.json.gz"))?, yo_maybe: packed(&d.join("yo_homographs.json.gz"))?,
            yo_pieces: Pieces::open(&d.join("yo.txt"))?, yo_model: session(&d.join("yo.onnx"), 2)?, letters: Pieces::open(&d.join("accent.txt"))?, guess: session(&d.join("accent.onnx"), 1)?,
        })
    }

    /// Расставить в строчной фразе «ё» и ударения там, где они зависят от смысла.
    fn mark(&self, text: &str, dictionary: &Dictionary) -> String {
        let spans: Vec<(usize, usize)> = rx!(r"\w+").find_iter(text).flatten().map(|m| (m.start(), m.end())).collect();
        let mut words: Vec<String> = spans.iter().map(|s| text[s.0..s.1].to_string()).collect();
        for w in &mut words {
            if let Some(y) = self.yo.get(w.as_str()) {
                *w = y.clone();
            }
        }
        if words.iter().any(|w| self.yo_maybe.contains_key(w)) {
            match self.with_yo(text) {
                Ok(yes) if yes.len() == words.len() => {
                    for (w, _) in words.iter_mut().zip(yes).filter(|x| x.1) {
                        if let Some(y) = self.yo_maybe.get(w.as_str()) {
                            *w = y.clone();
                        }
                    }
                }
                Ok(_) => {}
                Err(e) => log::warn!("{e}"),
            }
        }
        for i in 0..words.len() {
            let sure = OWN.read().unwrap().get(&words[i]).or_else(|| KNOWN.get(&words[i])).copied();
            if let Some(at) = sure {
                words[i] = mark(&words[i], at);
                continue;
            }
            let Some(all) = self.words.get(&words[i]) else { continue };
            // Словарное чтение должно быть среди вариантов. Нет его — список ошибся: «п+оняла» и «пон+яла» вместо «понял+а».
            if dictionary.find(&words[i]).and_then(|s| place_of(&s)).is_some_and(|at| !all.iter().any(|v| place(v) == Some(at))) {
                continue;
            }
            let join = |w: &[String]| {
                let (mut out, mut at) = (String::new(), 0);
                for (s, w) in spans.iter().zip(w) {
                    out += &text[at..s.0];
                    out += w;
                    at = s.1;
                }
                out + &text[at..]
            };
            let mut marked = words.clone();
            marked[i] = format!("<w>{}</w>", words[i]);
            let ask = join(&marked).replace('+', "");
            let best = all.iter().filter_map(|v| self.fits(&ask, v).map_err(|e| log::warn!("{e}")).ok().map(|p| (p, v))).max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, v)) = best {
                words[i] = v.clone();
            }
        }
        let (mut out, mut at) = (String::new(), 0);
        for (s, w) in spans.iter().zip(&words) {
            out += &text[at..s.0];
            out += w;
            at = s.1;
        }
        out + &text[at..]
    }

    /// Подходит ли фразе такое чтение слова.
    fn fits(&self, text: &str, variant: &str) -> Result<f32, String> {
        let p = &self.pieces;
        let (a, b) = (p.cut(text), p.cut(variant));
        let mut ids = vec![p.id("[CLS]")];
        ids.extend(a.iter().take(500).map(|t| t.id));
        ids.push(p.id("[SEP]"));
        let first = ids.len();
        ids.extend(b.iter().map(|t| t.id));
        ids.push(p.id("[SEP]"));
        let kind = (0..ids.len()).map(|i| (i >= first) as i64).collect();
        let (_, v) = feed(&self.model, (ids.clone(), vec![1; ids.len()], kind))?;
        let (no, yes) = (v.first().copied().unwrap_or(0.0), v.get(1).copied().unwrap_or(0.0));
        Ok(yes.exp() / (yes.exp() + no.exp()))
    }

    /// Для каждого слова: читается ли его «е» здесь как «ё».
    fn with_yo(&self, text: &str) -> Result<Vec<bool>, String> {
        let p = &self.yo_pieces;
        let toks = p.cut(text);
        let mut ids = vec![p.id("[CLS]")];
        ids.extend(toks.iter().map(|t| t.id));
        ids.push(p.id("[SEP]"));
        let (shape, v) = feed(&self.yo_model, (ids.clone(), vec![1; ids.len()], vec![0; ids.len()]))?;
        let k = *shape.last().unwrap_or(&3) as usize;
        // Среднее по частям слова; третий ответ — «ё».
        let mut out: Vec<[f32; 3]> = vec![];
        for (i, t) in toks.iter().enumerate().filter(|t| !t.1.mark) {
            let row = &v[(i + 1) * k..(i + 1) * k + 3];
            let top = row.iter().copied().fold(f32::MIN, f32::max);
            let e: Vec<f32> = row.iter().map(|x| (x - top).exp()).collect();
            let sum: f32 = e.iter().sum();
            if t.head {
                out.push([0.0; 3]);
            }
            if let Some(o) = out.last_mut() {
                (0..3).for_each(|j| o[j] += e[j] / sum);
            }
        }
        Ok(out.iter().map(|o| o[2] > o[0] && o[2] > o[1]).collect())
    }

    /// Ударение в незнакомом слове.
    fn guess(&self, word: &str) -> String {
        let n = word.chars().filter(|c| VOWELS.contains(*c)).count();
        if n <= 1 {
            return word.chars().flat_map(|c| if VOWELS.contains(c) { vec!['+', c] } else { vec![c] }).collect();
        }
        if let Some(i) = word.find('ё') {
            return format!("{}+{}", &word[..i], &word[i..]);
        }
        let mut ids = vec![2];
        ids.extend(word.chars().map(|c| self.letters.ids.get(&c.to_string()).copied().unwrap_or(1)));
        ids.push(3);
        let Ok((shape, v)) = feed(&self.guess, (ids.clone(), vec![1; ids.len()], vec![0; ids.len()])) else { return word.into() };
        let k = *shape.last().unwrap_or(&3) as usize;
        // Ровно одно ударение: на гласной, в которой модель увереннее всего.
        let best = word.char_indices().enumerate().filter(|(_, (_, c))| VOWELS.contains(*c)).max_by(|a, b| {
            let s = |i: usize| v[(i + 1) * k + 1] - v[(i + 1) * k];
            s(a.0).total_cmp(&s(b.0))
        });
        best.map_or(word.into(), |(_, (at, _))| format!("{}+{}", &word[..at], &word[at..]))
    }
}

// -- синтез -------------------------------------------------------------------------------------------------------

const PHONES: [&str; 63] = [
    "_", "^", "$", " ", "!", "'", "(", ")", ",", "-", ".", "...", ":", ";", "?", "a0", "a1", "b", "bj", "c", "ch", "d", "dj", "e0", "e1", "f", "fj", "g", "gj", "h", "hj", "i0", "i1", "j", "k", "kj", "l", "lj", "m", "mj", "n", "nj", "o0", "o1", "p", "pj",
    "r", "rj", "s", "sch", "sh", "sj", "t", "tj", "u0", "u1", "v", "vj", "y0", "y1", "z", "zh", "zj",
];
fn phone(p: &str) -> i64 {
    PHONES.iter().position(|x| *x == p).unwrap_or(0) as i64
}

pub struct Live {
    accents: Accents,
    dictionary: Dictionary,
    pieces: Pieces,
    bert: Mutex<Session>,
    head: Mutex<Session>,
    body: Mutex<Session>,
}

struct Sound {
    id: i64,
    marks: Vec<&'static str>,
    quote: bool,
    /// номер слова: от него — чтение фразы языковой моделью
    word: usize,
}

impl Live {
    pub fn open(dir: &Path) -> Result<Self, String> {
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 6);
        Ok(Live { accents: Accents::open(dir)?, dictionary: Dictionary::open(&dir.join("dictionary.txt"))?, pieces: Pieces::open(&dir.join("bert.txt"))?, bert: session(&dir.join("bert.onnx"), n)?, head: session(&dir.join("head.onnx"), 1)?, body: session(&dir.join("body.onnx"), n)? })
    }

    /// Фраза с расставленными «ё» и ударениями — для проверок.
    pub fn marked(&self, text: &str) -> String {
        self.accents.mark(&tidy(text), &self.dictionary)
    }
    /// Запись из словаря — для проверок.
    pub fn sounds_of(&self, word: &str) -> String {
        self.dictionary.find(word).unwrap_or_default()
    }
    /// То же, но ударения взяты и из словаря: «п+о понед+ельникам» — для проверок.
    pub fn stressed(&self, text: &str) -> String {
        rx!(r"[+\w-]+").replace_all(&self.marked(text), |m: &fancy_regex::Captures| if m[0].contains('+') { m[0].to_string() } else { place_of(&self.word(&m[0]).join(" ")).map_or(m[0].into(), |at| mark(&m[0], at)) }).into_owned()
    }

    fn word(&self, w: &str) -> Vec<String> {
        let want = place(w);
        if let Some(s) = self.dictionary.find(&w.replace('+', "")) {
            let mut p: Vec<String> = s.split_whitespace().map(String::from).collect();
            // Ударение другое, а звуки те же: переставляем только его.
            if let Some(at) = want {
                for (i, x) in p.iter_mut().filter(|x| beat(x)).enumerate() {
                    x.replace_range(1.., if i == at { "1" } else { "0" });
                }
            }
            if want.is_none() || place_of(&p.join(" ")) == want {
                return p;
            }
        }
        // «кто-то» и «вай-фай» — по частям, если целиком слова нет.
        if w.contains('-') {
            return w.split('-').filter(|p| !p.is_empty()).flat_map(|p| self.word(p)).collect();
        }
        if w.contains('+') { sounds(w) } else { sounds(&self.accents.guess(w)) }
    }

    pub fn audio(&self, text: &str, speaker: i64, speed: f64) -> Result<(Vec<f32>, usize), String> {
        let text = tidy(text);
        if !text.chars().any(char::is_alphanumeric) {
            return Ok((vec![], RATE));
        }
        // Модель интонации читает не больше пятисот частей слов: длинное предложение делим у запятой или пробела.
        let mut out = vec![];
        for part in crate::extras::select::parts(&text, 600) {
            let at = part.trim();
            if at.chars().any(char::is_alphanumeric) {
                out.extend(self.phrase(at, speaker, speed)?);
            }
        }
        Ok((out, RATE))
    }

    fn phrase(&self, text: &str, speaker: i64, speed: f64) -> Result<Vec<f32>, String> {
        let marked = self.accents.mark(text, &self.dictionary);
        let mut all = vec![Sound { id: phone("^"), marks: vec![], quote: false, word: 0 }];
        let (mut marks, mut quote, mut n): (Vec<&'static str>, bool, usize) = (vec![], false, 1);
        let mut read = String::new(); // то же, что прочитает языковая модель: слово в слово
        for part in rx!(r#"\.\.\.|[ ,.?!;:"()]|(?:^|(?<= ))-(?= |$)|[^ ,.?!;:"()]+"#).find_iter(&marked).flatten() {
            match part.as_str() {
                "\"" => quote = !quote,
                " " => all.push(Sound { id: phone(" "), marks: std::mem::take(&mut marks), quote, word: n }),
                p @ ("..." | "," | "." | "?" | "!" | ";" | ":" | "(" | ")" | "-") => {
                    marks.push(PHONES[phone(p) as usize]);
                    read.push_str(p);
                }
                w => {
                    // Модель интонации считает слова сама, поэтому слово с дефисом отдаём ей слитно.
                    let clean: String = w.chars().filter(|c| c.is_alphanumeric()).collect();
                    if clean.is_empty() {
                        continue;
                    }
                    all.extend(self.word(w).iter().map(|p| Sound { id: phone(p), marks: vec![], quote, word: n }));
                    read.push(' ');
                    read.push_str(&clean);
                    marks.clear();
                    n += 1;
                }
            }
        }
        all.push(Sound { id: phone(" "), marks, quote, word: n });
        all.push(Sound { id: phone("$"), marks: vec![], quote: false, word: n });

        // Языковая модель: по одному вектору на слово, на начало и на конец фразы.
        let toks = self.pieces.cut(&read);
        let mut ids = vec![self.pieces.id("[CLS]")];
        ids.extend(toks.iter().map(|t| t.id));
        ids.push(self.pieces.id("[SEP]"));
        let len = ids.len();
        let (shape, v) = feed(&self.bert, (ids, vec![1; len], vec![0; len]))?;
        let wide = *shape.last().unwrap_or(&768) as usize;
        let mut rows = vec![0];
        rows.extend(toks.iter().enumerate().filter(|(_, t)| t.head && !t.mark).map(|(i, _)| i + 1));
        rows.push(len - 1);
        if rows.len() != n + 1 {
            return Err(format!("Голос: слов {}, а модель интонации увидела {}", n - 1, rows.len().saturating_sub(2)));
        }

        // Пять строк признаков: звук, знак после него, кавычки, ближайший знак впереди и знак конца предложения.
        let m = all.len();
        let mut input = vec![0i64; 5 * m];
        let mut bert = vec![0f32; wide * m];
        let (mut last, mut end) = (" ", " ");
        for (i, s) in all.iter().enumerate().rev() {
            if let Some(e) = ["...", ".", "!", "?", "-"].into_iter().find(|e| s.marks.contains(e)) {
                end = e;
            }
            let here = s.marks.first().copied();
            last = here.unwrap_or(last);
            for (row, x) in [s.id, phone(here.unwrap_or("_")), s.quote as i64, phone(last), phone(end)].into_iter().enumerate() {
                input[row * m + i] = x;
            }
            let from = rows[s.word] * wide;
            for k in 0..wide {
                bert[k * m + i] = v[from + k];
            }
        }
        let t3 = |v: Vec<f32>, a: usize| Tensor::from_array(([1usize, a, m], v)).map_err(bad("вход"));
        let i5 = || Tensor::from_array(([1usize, 5, m], input.clone())).map_err(bad("вход"));
        let mut head = self.head.lock().unwrap();
        let names: Vec<String> = head.outputs().iter().map(|o| o.name().to_string()).collect();
        let first = head.run(ort::inputs!["input" => i5()?, "bert" => t3(bert.clone(), wide)?]).map_err(bad("расчёт"))?;
        let mut feeds: Vec<(String, ort::session::SessionInputValue)> = vec![];
        for name in &names {
            let (shape, v) = first[name.as_str()].try_extract_tensor::<f32>().map_err(bad("ответ"))?;
            feeds.push((name.clone(), Tensor::from_array((shape.to_vec(), v.to_vec())).map_err(bad("вход"))?.into()));
        }
        feeds.push(("input".into(), i5()?.into()));
        feeds.push(("input_lengths".into(), Tensor::from_array(([1usize], vec![m as i64])).map_err(bad("вход"))?.into()));
        feeds.push(("scales".into(), Tensor::from_array(([3usize], vec![0.8f32, (1.0 / speed.clamp(0.5, 2.0)) as f32, 0.8])).map_err(bad("вход"))?.into()));
        feeds.push(("sid".into(), Tensor::from_array(([1usize], vec![speaker])).map_err(bad("вход"))?.into()));
        feeds.push(("bert".into(), t3(bert, wide)?.into()));
        let mut body = self.body.lock().unwrap();
        let want: Vec<String> = body.inputs().iter().map(|i| i.name().to_string()).collect();
        feeds.retain(|f| want.contains(&f.0));
        let o = body.run(feeds).map_err(bad("расчёт"))?;
        let (_, wav) = o["wav"].try_extract_tensor::<f32>().map_err(bad("ответ"))?;
        Ok(wav.iter().map(|x| x.clamp(-1.0, 1.0)).collect())
    }
}

/// Строчные буквы, одинаковые знаки, русские буквы вместо английских.
fn tidy(text: &str) -> String {
    let s = rx!(r"[A-Za-z]+(?:[-'][A-Za-z]+)*").replace_all(text, |m: &fancy_regex::Captures| russian(&m[0])).into_owned();
    let s = s.to_lowercase().replace(['—', '–'], "-").replace(['«', '»', '“', '”', '„'], "\"").replace('…', "...").replace('\n', ". ").replace('\u{301}', "").replace("и\u{306}", "й").replace("е\u{308}", "ё"); // имена файлов на Mac пишут «й» двумя знаками
    let s = rx!(r#"[^\w\s,.?!;:"()+-]"#).replace_all(&s, " ").into_owned();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    // Без точки в конце фраза обрывается на полуслове.
    if is(rx!(r#"[.?!]["()]*$"#), &s) { s } else { format!("{s}.") }
}
