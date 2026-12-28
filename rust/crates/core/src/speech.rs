//! Речь: микрофон -> Silero VAD -> GigaAM; ответ -> Supertonic или Piper -> колонки.
//!
//! Всё считается на процессоре: видеопамять нужна языковой модели. Звук живёт только в памяти и нигде не сохраняется.

use crate::config::{VOICES, VOICES_EN};
use crate::core::Voice;
use crate::instant;
use crate::models;
use crate::ru::{is, norm, spell};
use crate::rx;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sherpa_onnx::{
    GenerationConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig, OfflineTts, OfflineTtsConfig, OfflineTtsKokoroModelConfig, OfflineTtsSupertonicModelConfig, OfflineTtsVitsModelConfig, SileroVadModelConfig,
    VadModelConfig, VoiceActivityDetector,
};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const RATE: usize = 16_000;
const BLOCK: usize = 512;
const PREROLL: usize = RATE * 35 / 100;
const KEEP: usize = 25 * RATE; // фраза не длиннее 20 с
const TAIL: Duration = Duration::from_millis(350); // эхо собственной речи в комнате
const STUCK: Duration = Duration::from_secs(20); // столько без единого куска звука — значит, колонки зависли

fn file(dir: &Path, name: &str) -> Option<String> {
    Some(dir.join(name).to_string_lossy().into_owned())
}

/// Что подобрано замером (kira-dev hear), а не выведено из теории.
#[derive(Clone, Debug)]
pub struct Tune {
    /// насколько охотно в услышанном узнаётся имя: 0 — подсказки нет, с 2 распознаватель сам сочиняет «Кира Кира Кира»
    pub hint: f32,
    pub beam: i32,
    /// порог речи
    pub speech: f32,
    /// распознавать исходный звук, а не подтянутый по громкости на ходу
    pub plain: bool,
    /// срезать гул ниже голоса
    pub hum: bool,
}
impl Default for Tune {
    fn default() -> Self {
        Tune { hint: 0.5, beam: 4, speech: 0.5, plain: true, hum: true }
    }
}

pub struct Recognizer {
    rec: OfflineRecognizer,
    hint: f32,
    /// слова, которые ждём: имя помощника
    names: Mutex<String>,
}

/// Словарь для подсказок: в наборе модели его нет, но порядок частей слов в tokens.txt тот же.
fn vocabulary(d: &Path) -> Option<String> {
    let to = d.join("bpe.vocab");
    if !to.exists() {
        let rows: String = std::fs::read_to_string(d.join("tokens.txt")).ok()?.lines().filter_map(|l| l.rsplit_once(' ')).filter(|t| t.0 != "<blk>").map(|(t, i)| format!("{t}\t-{i}\n")).collect();
        let tmp = d.join("bpe.tmp");
        std::fs::write(&tmp, rows).and_then(|_| std::fs::rename(&tmp, &to)).ok()?;
    }
    Some(to.to_string_lossy().into_owned())
}

impl Recognizer {
    pub fn new(root: &Path) -> Result<Self, String> {
        Self::tuned(root, &Tune::default())
    }
    pub fn tuned(root: &Path, t: &Tune) -> Result<Self, String> {
        let d = root.join(models::ASR);
        let mut c = OfflineRecognizerConfig::default();
        c.model_config.transducer = OfflineTransducerModelConfig { encoder: file(&d, "encoder.int8.onnx"), decoder: file(&d, "decoder.onnx"), joiner: file(&d, "joiner.onnx") };
        c.model_config.tokens = file(&d, "tokens.txt");
        c.model_config.model_type = Some("nemo_transducer".into());
        c.model_config.num_threads = 4;
        c.decoding_method = Some("greedy_search".into());
        let words = if t.hint > 0.0 { vocabulary(&d) } else { None };
        let hint = if words.is_some() { t.hint } else { 0.0 };
        if words.is_some() {
            c.model_config.modeling_unit = Some("bpe".into());
            c.model_config.bpe_vocab = words;
            c.decoding_method = Some("modified_beam_search".into());
            c.max_active_paths = t.beam;
            c.hotwords_score = t.hint;
        }
        OfflineRecognizer::create(&c).map(|rec| Recognizer { rec, hint, names: Default::default() }).ok_or_else(|| "Распознавание речи не запустилось: файлы модели повреждены.".into())
    }
    /// Какое имя ждать.
    pub fn expect(&self, name: &str) {
        let mut c = name.chars();
        let big: String = c.next().map(|f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()).unwrap_or_default();
        // Только буквы: косая черта и двоеточие в списке подсказок — разделители.
        *self.names.lock().unwrap() = big.chars().filter(|c| c.is_alphabetic() || *c == ' ').collect();
    }
    pub fn text(&self, audio: &[f32]) -> String {
        let name = self.names.lock().unwrap().clone();
        self.text_with(audio, &name)
    }
    /// То же с другими подсказками: «слово/слово», после слова можно поставить свой вес « :1.5».
    pub fn text_with(&self, audio: &[f32], hints: &str) -> String {
        let st = if self.hint > 0.0 && !hints.is_empty() { self.rec.create_stream_with_hotwords(hints) } else { self.rec.create_stream() };
        let pad = vec![0f32; RATE / 5];
        st.accept_waveform(RATE as i32, &[&pad, audio, &pad].concat());
        self.rec.decode(&st);
        st.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default()
    }
}

/// Поток звука -> отдельные фразы.
pub struct Segmenter {
    vad: VoiceActivityDetector,
    total: usize,
    last_end: usize,
    past: Vec<f32>,
}

impl Segmenter {
    fn new(root: &Path, threshold: f32) -> Result<Self, String> {
        let c = VadModelConfig {
            silero_vad: SileroVadModelConfig { model: file(root, models::VAD), threshold, min_silence_duration: 0.55, min_speech_duration: 0.15, window_size: BLOCK as i32, max_speech_duration: 20.0 },
            sample_rate: RATE as i32,
            num_threads: 1,
            ..Default::default()
        };
        let vad = VoiceActivityDetector::create(&c, 40.0).ok_or("Определение речи не запустилось: файл повреждён.")?;
        Ok(Segmenter { vad, total: 0, last_end: 0, past: vec![] })
    }
    /// louder — для поиска речи, block — то, что пойдёт на распознавание.
    fn feed(&mut self, louder: &[f32], block: &[f32]) -> Vec<Vec<f32>> {
        self.vad.accept_waveform(louder);
        self.total += block.len();
        self.past.extend_from_slice(block);
        let extra = self.past.len().saturating_sub(KEEP);
        if extra > KEEP / 4 {
            self.past.drain(..extra);
        }
        self.ready()
    }
    /// Отдать начатую фразу, не дожидаясь тишины.
    fn flush(&mut self) -> Vec<Vec<f32>> {
        self.vad.flush();
        self.ready()
    }
    fn ready(&mut self) -> Vec<Vec<f32>> {
        let mut out = vec![];
        while !self.vad.is_empty() {
            let Some(seg) = self.vad.front() else { break };
            let (start, size) = (seg.start().max(0) as usize, seg.samples().len());
            drop(seg);
            self.vad.pop();
            // Детектор срабатывает с опозданием и съедает начало: «отмена» -> «смена».
            // Берём звук чуть раньше, но не заходя в предыдущую фразу.
            let first = self.total - self.past.len();
            let lo = start.saturating_sub(PREROLL).max(self.last_end).max(first) - first;
            let hi = (start + size + PREROLL / 2).min(self.total).saturating_sub(first);
            self.last_end = start + size;
            if lo < hi {
                out.push(self.past[lo..hi].to_vec());
            }
        }
        out
    }
    fn speaking(&self) -> bool {
        self.vad.detected()
    }
    fn reset(&mut self) {
        self.vad.reset();
        (self.total, self.last_end) = (0, 0);
        self.past.clear();
    }
}

/// Делает тихий микрофон громче: иначе у звуковой карты с убранным усилением теряется начало фразы, то есть имя.
#[derive(Default)]
struct Gain {
    /// последняя секунда: громкий щелчок быстро забывается
    peaks: VecDeque<f32>,
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |a, b| a.max(b.abs()))
}

impl Gain {
    fn apply(&mut self, x: &[f32], ours: bool) -> Vec<f32> {
        let now = peak(x);
        if !ours {
            // голос из колонок не должен глушить человека, который заговорит следом
            self.peaks.push_back(now);
            if self.peaks.len() > RATE / BLOCK {
                self.peaks.pop_front();
            }
        }
        let p = self.peaks.iter().copied().fold(now.max(1e-6), f32::max);
        // при 40 голос с пиком 0.003 после громкого ответа терялся; шум и при 200 не речь
        let k = if p <= 1.0 { (0.3 / p).clamp(1.0, 200.0) } else { 1.0 / p };
        x.iter().map(|v| v * k).collect()
    }
}

/// Вся фраза одной громкости.
fn even(mut a: Vec<f32>) -> Vec<f32> {
    let p = peak(&a);
    if p > 1e-5 {
        a.iter_mut().for_each(|v| *v *= (0.5 / p).min(400.0));
    }
    a
}

/// Гул сети и вентиляторов лежит ниже голоса: фильтр второго порядка, 80 Гц.
struct Hum {
    k: [f32; 5],
    z: [f32; 2],
}
impl Default for Hum {
    fn default() -> Self {
        let w = std::f32::consts::TAU * 80.0 / RATE as f32;
        let (c, a) = (w.cos(), w.sin() / std::f32::consts::SQRT_2);
        let n = 1.0 + a;
        Hum { k: [(1.0 + c) / 2.0 / n, -(1.0 + c) / n, (1.0 + c) / 2.0 / n, -2.0 * c / n, (1.0 - a) / n], z: [0.0; 2] }
    }
}
impl Hum {
    fn cut(&mut self, x: &[f32]) -> Vec<f32> {
        let [b0, b1, b2, a1, a2] = self.k;
        x.iter().map(|&v| {
            let y = b0 * v + self.z[0];
            self.z = [b1 * v - a1 * y + self.z[1], b2 * v - a2 * y];
            y
        }).collect()
    }
}

/// Английский текст для голоса. Числа, время и проценты он читает сам, а сокращения — по буквам; русские слова пишем латиницей.
pub fn spell_en(text: &str) -> String {
    let mut s = rx!(r"[а-яА-ЯёЁ]+").replace_all(text, |c: &fancy_regex::Captures| crate::ru::latin(&c[0])).into_owned();
    s = rx!(r"\$(\d+(?:[.,]\d+)?)").replace_all(&s, "$1 dollars").into_owned();
    for (r, to) in [(rx!(r"(?<=\d)\s*GB\b"), " gigabytes"), (rx!(r"(?<=\d)\s*MB\b"), " megabytes"), (rx!(r"(?<=\d)\s*°\s*C\b"), " degrees Celsius"), (rx!(r"(?<=\d)\s*km/h\b"), " kilometers per hour"), (rx!(r"[«»“”]"), ""), (rx!(r"\s+[–—]\s+"), ", ")] {
        s = r.replace_all(&s, to).into_owned();
    }
    s.trim().into()
}

enum Kind {
    Alive(crate::live::Live),
    /// Kokoro, а из запасных Supertonic и Piper
    Old(OfflineTts),
}

/// Голос помощника. Русские — Vosk с расстановкой ударений, английские — Kokoro, запасные — Supertonic и Piper.
pub struct Synth {
    tts: Kind,
    sid: i32,
    ru: bool,
    en: bool,
    pub speed: Mutex<f64>,
}

impl Synth {
    pub fn new(root: &Path, speed: f64, voice: &str) -> Result<Self, String> {
        let d = root.join(models::voice_model(voice));
        let sid = VOICES.iter().map(|v| (v.0, v.2)).chain(crate::config::SPARE).find(|v| v.0 == voice).map_or(0, |v| v.1);
        if crate::config::alive(voice) {
            return Ok(Synth { tts: Kind::Alive(crate::live::Live::open(&d)?), sid, ru: true, en: false, speed: Mutex::new(speed) });
        }
        if let Some(v) = VOICES_EN.iter().find(|v| v.0 == voice) {
            let mut c = OfflineTtsConfig::default();
            c.model.num_threads = 4;
            let (words, lang) = if v.3 { ("lexicon-gb-en.txt", "en-gb-x-rp") } else { ("lexicon-us-en.txt", "en-us") };
            c.model.kokoro = OfflineTtsKokoroModelConfig { model: file(&d, "model.onnx"), voices: file(&d, "voices.bin"), tokens: file(&d, "tokens.txt"), data_dir: file(&d, "espeak-ng-data"), lexicon: file(&d, words), lang: Some(lang.into()), ..Default::default() };
            let tts = OfflineTts::create(&c).ok_or("Английский голос не запустился: файлы модели повреждены.")?;
            return Ok(Synth { tts: Kind::Old(tts), sid: v.2, ru: false, en: true, speed: Mutex::new(speed) });
        }
        let ru = voice != "dmitri";
        let mut c = OfflineTtsConfig::default();
        c.model.num_threads = 4;
        if ru {
            c.model.supertonic = OfflineTtsSupertonicModelConfig {
                duration_predictor: file(&d, "duration_predictor.int8.onnx"),
                text_encoder: file(&d, "text_encoder.int8.onnx"),
                vector_estimator: file(&d, "vector_estimator.int8.onnx"),
                vocoder: file(&d, "vocoder.int8.onnx"),
                tts_json: file(&d, "tts.json"),
                unicode_indexer: file(&d, "unicode_indexer.bin"),
                voice_style: file(&d, "voice.bin"),
            };
        } else {
            c.model.vits = OfflineTtsVitsModelConfig { model: file(&d, "ru_RU-dmitri-medium.onnx"), tokens: file(&d, "tokens.txt"), data_dir: file(&d, "espeak-ng-data"), ..Default::default() };
        }
        let tts = OfflineTts::create(&c).ok_or("Голос не запустился: файлы модели повреждены.")?;
        Ok(Synth { tts: Kind::Old(tts), sid, ru, en: false, speed: Mutex::new(speed) })
    }
    pub fn audio(&self, text: &str) -> Result<(Vec<f32>, usize), String> {
        let tts = match &self.tts {
            Kind::Alive(l) => return l.audio(&spell(text), self.sid as i64, *self.speed.lock().unwrap()),
            Kind::Old(t) => t,
        };
        let mut g = GenerationConfig { sid: self.sid, speed: *self.speed.lock().unwrap() as f32, ..Default::default() };
        if self.ru {
            g.num_steps = 5;
            g.extra = Some([("lang".to_string(), serde_json::json!("ru"))].into());
        }
        let text = if self.en { spell_en(text) } else { spell(text) };
        let a = tts.generate_with_config(&text, &g, None::<fn(&[f32], f32) -> bool>).ok_or("Голос не прочитал эту фразу.")?;
        Ok((a.samples().to_vec(), a.sample_rate() as usize))
    }
}

/// Убрать то, что вслух звучит плохо: разметку, длинные ссылки, эмодзи.
pub fn speakable(text: &str) -> String {
    let s = rx!(r"https?://(?:www\.)?([\w.-]+)\S*").replace_all(text, "$1").into_owned();
    let s = rx!(r"[*_#`>|\[\]{}<~^]").replace_all(&s, " ").into_owned();
    let s: String = s.chars().filter(|c| !matches!(*c, '\u{1F000}'..='\u{1FAFF}' | '\u{2600}'..='\u{27BF}' | '\u{FE0F}')).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Фразу длиннее этого голос готовил бы несколько секунд: делим у знака препинания.
const LONG: usize = 180;

/// Короткие куски: первая фраза звучит сразу, не дожидаясь всего ответа. Строка списка — тоже фраза, даже без точки в конце.
pub fn sentences(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for line in text.lines() {
        let s = speakable(line);
        let (mut from, mut cuts) = (0, vec![]);
        for m in rx!(r"(?<=[.!?…])\s+").find_iter(&s).flatten() {
            // «1. Откройте окно»: номер читается вместе со своей строкой.
            if !is(rx!(r"^\d{1,3}\.$"), &s[from..m.start()]) {
                cuts.push(&s[from..m.start()]);
                from = m.end();
            }
        }
        cuts.push(&s[from..]);
        out.extend(cuts.into_iter().flat_map(shorter));
    }
    out.retain(|p| p.chars().any(|c| c.is_alphanumeric()));
    out
}

fn shorter(mut s: &str) -> Vec<String> {
    let mut out = vec![];
    while s.chars().count() > LONG {
        let end = s.char_indices().nth(LONG).map_or(s.len(), |x| x.0);
        // Слишком короткое начало тоже плохо: пауза встала бы через пару слов.
        let least = s.char_indices().nth(LONG / 3).map_or(0, |x| x.0);
        let Some(m) = rx!(r"(?<=[,;:])\s+|\s+(?=[—–-]\s)").find_iter(&s[..end]).flatten().filter(|m| m.start() > least).last().map(|m| (m.start(), m.end())).or_else(|| s[..end].rfind(' ').filter(|i| *i > least).map(|i| (i, i + 1))) else { break };
        out.push(s[..m.0].to_string());
        s = &s[m.1..];
    }
    out.push(s.to_string());
    out
}

/// Что она произнесла за последнее время: по этому её эхо в микрофоне отличаем от человека.
/// Фраз, которые ещё ждут очереди, здесь нет: их никто не слышал.
#[derive(Default)]
pub struct Said(VecDeque<(String, Instant, f64)>);
impl Said {
    pub fn add(&mut self, text: &str, at: Instant, secs: f64) {
        self.0.push_back((norm(text), at, secs));
        while self.0.len() > 1 && self.0.front().is_some_and(|x| at.saturating_duration_since(x.1).as_secs_f64() > x.2 + 60.0) {
            self.0.pop_front();
        }
    }
    /// Слова за последние back секунд. Место слова во фразе известно примерно, поэтому берём с запасом.
    pub fn words(&self, now: Instant, back: f64) -> String {
        let mut out: Vec<&str> = vec![];
        for (text, at, secs) in &self.0 {
            if *at > now + Duration::from_secs(1) {
                continue; // ещё не звучало
            }
            let gone = now.saturating_duration_since(*at).as_secs_f64();
            let share = |t: f64| (t / secs.max(0.1) * text.len() as f64).max(0.0) as usize;
            let (from, to) = (share(gone - back - 1.0), share(gone + 1.0));
            let mut i = 0;
            for w in text.split(' ') {
                if i + w.len() >= from && i <= to && !w.is_empty() {
                    out.push(w);
                }
                i += w.len() + 1;
            }
        }
        out.join(" ")
    }
}

/// Её ли это слово. «Просто потому» без пробела — «простопотому»: распознаватель слышит в нём «стоп», хотя такого слова она не говорила.
pub fn hers(word: &str, spoken: &str) -> bool {
    let flat = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).map(|c| if c == 'й' { 'и' } else { c }).collect::<String>();
    spoken.split_whitespace().any(|x| x == word || crate::ru::ratio(x, word) >= 0.75) || flat(spoken).contains(&flat(word))
}

struct Playing {
    left: usize,
    quiet_since: Option<Instant>,
    beat: Instant,
    writing: bool,
    stuck: bool,
}

/// Что звучит прямо сейчас: по этому движется кружок.
struct Live {
    data: Arc<Vec<f32>>,
    at: Arc<AtomicUsize>,
    rate: usize,
    top: f32,
}

/// Громкость куска голоса и её доли: низкие, средние, высокие звуки. Всё от 0 до 1; top — самое громкое место фразы.
pub fn loudness(x: &[f32], rate: usize, top: f32) -> [f32; 4] {
    if x.is_empty() || top <= 1e-4 {
        return [0.0; 4];
    }
    let k = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate as f32).exp();
    let (k1, k2, mut a, mut b, mut sum) = (k(350.0), k(2200.0), 0.0, 0.0, [0f32; 4]);
    for v in x {
        a += k1 * (v - a);
        b += k2 * (v - b);
        for (s, p) in sum.iter_mut().zip([*v, a, b - a, v - b]) {
            *s += p * p;
        }
    }
    // Среднее по куску голоса обычно втрое тише пика.
    sum.map(|s| ((s / x.len() as f32).sqrt() / top * 3.0).min(1.0))
}

/// Очередь озвучки. say() не блокирует, hush() обрывает немедленно.
type Fetch = dyn Fn(&str) -> Option<Arc<Synth>> + Send + Sync;
pub struct Speaker {
    pub synth: Mutex<Option<Arc<Synth>>>,
    /// голос для английских фраз; появляется, когда впервые понадобился
    pub english: Mutex<Option<Arc<Synth>>>,
    /// достать его: загрузить с диска или начать скачивать
    pub on_english: Mutex<Arc<Fetch>>,
    /// разговор сейчас на английском
    talk_en: AtomicBool,
    queue: Mutex<Sender<(usize, String, bool)>>,
    turn: AtomicUsize,
    st: Mutex<Playing>,
    /// произнесённое: его может вернуть микрофон
    said: Mutex<Said>,
    live: Mutex<Option<Live>>,
    /// когда голос звучал в последний раз
    voiced: Mutex<Option<Instant>>,
    pub on_silent: Mutex<Arc<dyn Fn() + Send + Sync>>,
}

const BEEP: &str = "\u{7}";
/// Сколько готовых фраз ждёт своей очереди.
const AHEAD: usize = 2;
struct Ready {
    turn: usize,
    text: String,
    sound: Result<Option<(Vec<f32>, usize)>, String>,
}

impl Speaker {
    pub fn new(synth: Option<Arc<Synth>>) -> Arc<Self> {
        let (tx, rx) = std::sync::mpsc::channel();
        let st = Playing { left: 0, quiet_since: None, beat: Instant::now(), writing: false, stuck: false };
        let me = Arc::new(Speaker { synth: Mutex::new(synth), english: Default::default(), on_english: Mutex::new(Arc::new(|_| None)), talk_en: AtomicBool::new(false), queue: Mutex::new(tx), turn: AtomicUsize::new(0), st: Mutex::new(st), said: Default::default(), live: Default::default(), voiced: Default::default(), on_silent: Mutex::new(Arc::new(|| {})) });
        let it = me.clone();
        let (done, ready) = sync_channel(AHEAD);
        std::thread::Builder::new().name("voice".into()).spawn(move || it.prepare(rx, done)).expect("поток");
        let it = me.clone();
        std::thread::Builder::new().name("speaker".into()).spawn(move || it.speak(ready)).expect("поток");
        me
    }
    /// Каким голосом читать фразу. None — озвучка выключена.
    fn pick(&self, text: &str, english: bool) -> Option<Arc<Synth>> {
        let usual = self.synth.lock().unwrap().clone()?;
        if !english {
            return Some(usual);
        }
        let ready = self.english.lock().unwrap().clone();
        let f = self.on_english.lock().unwrap().clone();
        ready.or_else(|| f(text)).or(Some(usual))
    }
    /// Громкость голоса в эту минуту. None — молчит; между фразами одного ответа — тишина, а не None.
    pub fn sound(&self) -> Option<[f32; 4]> {
        if let Some(l) = &*self.live.lock().unwrap() {
            // Чуть вперёд: пока окно это нарисует, звук как раз дойдёт до колонок.
            let from = (l.at.load(Ordering::SeqCst) + l.rate / 100).min(l.data.len());
            let to = (from + l.rate / 25).min(l.data.len());
            return Some(loudness(&l.data[from..to], l.rate, l.top));
        }
        let near = self.voiced.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
        (near && self.st.lock().unwrap().left > 0).then_some([0.0; 4])
    }
    /// Есть что сказать: фраза звучит или готовится.
    pub fn pending(&self) -> bool {
        self.st.lock().unwrap().left > 0
    }
    /// Что она произнесла за последние back секунд.
    pub fn spoken(&self, back: f64) -> String {
        self.said.lock().unwrap().words(Instant::now(), back)
    }
    fn beat(&self, writing: bool) {
        let mut s = self.st.lock().unwrap();
        (s.beat, s.stuck, s.writing) = (Instant::now(), false, writing);
    }
    /// Готовит фразы наперёд, пока звучат прежние: иначе перед каждой была бы пауза на её подготовку.
    fn prepare(&self, rx: Receiver<(usize, String, bool)>, tx: SyncSender<Ready>) {
        while let Ok((turn, text, english)) = rx.recv() {
            let sound = if turn != self.turn.load(Ordering::SeqCst) {
                Ok(None)
            } else if text == BEEP {
                Ok(Some((beep(), 22_050)))
            } else {
                self.pick(&text, english).map_or(Ok(None), |s| {
                    let began = Instant::now();
                    let (a, rate) = s.audio(&text)?;
                    log::info!("голос: фраза готова за {:.1} с, звучит {:.1} с{}", began.elapsed().as_secs_f64(), a.len() as f64 / rate as f64, if s.en { ", английский" } else if english { ", английская, но русским голосом" } else { "" });
                    Ok(Some((a, rate)))
                })
            };
            if tx.send(Ready { turn, text, sound }).is_err() {
                return;
            }
        }
    }
    fn speak(&self, rx: Receiver<Ready>) {
        let mut ended: Option<(usize, Instant)> = None;
        let (mut read, mut wait) = (0, 0f64); // фраз в этом ответе и самая долгая пауза между ними
        while let Ok(Ready { turn, text, sound }) = rx.recv() {
            let mine = || turn == self.turn.load(Ordering::SeqCst);
            match sound {
                Ok(Some((a, rate))) if mine() => {
                    if text != BEEP {
                        match ended {
                            Some((of, t)) if of == turn && read > 0 => wait = wait.max(t.elapsed().as_secs_f64()),
                            _ => (read, wait) = (0, 0.0),
                        }
                        read += 1;
                        self.said.lock().unwrap().add(&text, Instant::now(), a.len() as f64 / rate as f64);
                    }
                    let r = self.play(&a, rate, turn);
                    if self.live.lock().unwrap().take().is_some() && text != BEEP {
                        *self.voiced.lock().unwrap() = Some(Instant::now());
                    }
                    if let Err(e) = r {
                        log::error!("не удалось воспроизвести звук: {e}");
                    }
                    ended = Some((turn, Instant::now()));
                    if !mine() && text != BEEP {
                        log::info!("голос: чтение прервано, дальше оставалось фраз: {}", self.st.lock().unwrap().left.saturating_sub(1));
                    }
                }
                Err(e) => log::error!("фраза не прочитана: {e}"),
                _ => {}
            }
            let silent = {
                let mut s = self.st.lock().unwrap();
                s.writing = false;
                if text != BEEP {
                    s.left = s.left.saturating_sub(1);
                    if s.left == 0 {
                        s.quiet_since = Some(Instant::now());
                    }
                }
                s.left == 0
            };
            if silent {
                if read > 0 && mine() {
                    log::info!("голос: ответ дочитан, фраз {read}, самая долгая пауза {wait:.1} с");
                }
                (read, wait) = (0, 0.0);
                let f = self.on_silent.lock().unwrap().clone();
                f();
            }
        }
    }
    /// Наушники отключили или система сменила колонки: дочитываем фразу на новых, а не бросаем на полуслове.
    fn play(&self, audio: &[f32], rate: usize, turn: usize) -> Result<(), String> {
        let mut from = 0.0;
        for again in 0..4 {
            if again > 0 {
                std::thread::sleep(Duration::from_millis(300)); // системе нужно время выбрать другие колонки
                if turn != self.turn.load(Ordering::SeqCst) {
                    return Ok(());
                }
            }
            let at = (from * rate as f64) as usize;
            match self.play_from(&audio[at.min(audio.len())..], rate, turn) {
                Ok(None) => return Ok(()),
                Ok(Some(secs)) => from += secs,
                Err(e) if again == 3 || again == 0 => return Err(e),
                Err(e) => log::warn!("колонки: {e}"),
            }
            log::info!("голос: продолжаю фразу с {from:.1} с");
        }
        Err("колонки всё время отключаются".into())
    }
    /// Some — колонки пропали: сколько секунд успело прозвучать.
    fn play_from(&self, audio: &[f32], rate: usize, turn: usize) -> Result<Option<f64>, String> {
        let dev = cpal::default_host().default_output_device().ok_or("нет колонок")?;
        let c = dev.default_output_config().map_err(|e| e.to_string())?;
        let (own, channels) = (c.sample_rate().0 as usize, c.channels() as usize);
        let data = Arc::new(if own == rate { audio.to_vec() } else { resample(audio, rate, own) });
        let (at, wake) = (Arc::new(AtomicUsize::new(0)), Arc::new((Mutex::new(None::<bool>), Condvar::new())));
        self.beat(true);
        let (d, a, w) = (data.clone(), at.clone(), wake.clone());
        // Весь звук уже в памяти: обрыв речи — это просто остановка потока.
        let fill = move |out: &mut [f32]| {
            let mut i = a.load(Ordering::SeqCst);
            for frame in out.chunks_mut(channels) {
                frame.fill(d.get(i).copied().unwrap_or(0.0));
                i += 1;
            }
            a.store(i, Ordering::SeqCst);
            if i >= d.len() + own / 10 {
                w.0.lock().unwrap().get_or_insert(true);
                w.1.notify_all();
            }
        };
        let w2 = wake.clone();
        let broken = move |e: cpal::StreamError| {
            log::warn!("колонки: {e}");
            w2.0.lock().unwrap().get_or_insert(false);
            w2.1.notify_all();
        };
        let stream = out_stream(&dev, &c, fill, broken)?;
        stream.play().map_err(|e| e.to_string())?;
        let len = data.len();
        *self.live.lock().unwrap() = Some(Live { top: peak(&data), data, at: at.clone(), rate: own });
        let (mut seen, mut done) = (0, wake.0.lock().unwrap());
        while done.is_none() && turn == self.turn.load(Ordering::SeqCst) {
            done = wake.1.wait_timeout(done, Duration::from_millis(20)).unwrap().0;
            let now = at.load(Ordering::SeqCst);
            if now != seen {
                seen = now;
                self.beat(true);
            } else if self.st.lock().unwrap().beat.elapsed() > STUCK {
                return Err("колонки не отвечают".into());
            }
        }
        let lost = *done == Some(false) && at.load(Ordering::SeqCst) < len;
        Ok(lost.then(|| at.load(Ordering::SeqCst) as f64 / own as f64))
    }
}

fn out_stream(dev: &cpal::Device, c: &cpal::SupportedStreamConfig, mut fill: impl FnMut(&mut [f32]) + Send + 'static, broken: impl FnMut(cpal::StreamError) + Send + 'static) -> Result<cpal::Stream, String> {
    let cfg = c.config();
    let r = match c.sample_format() {
        cpal::SampleFormat::F32 => dev.build_output_stream(&cfg, move |o: &mut [f32], _: &_| fill(o), broken, None),
        cpal::SampleFormat::I16 => {
            let mut b = vec![];
            dev.build_output_stream(&cfg, move |o: &mut [i16], _: &_| {
                b.resize(o.len(), 0.0);
                fill(&mut b);
                o.iter_mut().zip(&b).for_each(|(x, v)| *x = (v.clamp(-1.0, 1.0) * 32767.0) as i16);
            }, broken, None)
        }
        cpal::SampleFormat::I32 => {
            let mut b = vec![];
            dev.build_output_stream(&cfg, move |o: &mut [i32], _: &_| {
                b.resize(o.len(), 0.0);
                fill(&mut b);
                o.iter_mut().zip(&b).for_each(|(x, v)| *x = (v.clamp(-1.0, 1.0) as f64 * 2147483647.0) as i32);
            }, broken, None)
        }
        f => return Err(format!("незнакомый вид звука {f}")),
    };
    r.map_err(|e| e.to_string())
}

impl Voice for Speaker {
    /// Говорит сейчас или только что закончил: микрофон слышит нас самих.
    fn busy(&self) -> bool {
        let mut s = self.st.lock().unwrap();
        if s.left == 0 {
            return s.quiet_since.is_some_and(|q| q.elapsed() < TAIL);
        }
        if !s.writing || s.beat.elapsed() < STUCK {
            return true;
        }
        if !s.stuck {
            // иначе помощник вечно считал бы чужую речь своей и не слышал имени
            log::error!("колонки не отвечают, снова слушаю");
        }
        s.stuck = true;
        false
    }
    fn say(&self, text: &str) {
        if self.synth.lock().unwrap().is_none() {
            let f = self.on_silent.lock().unwrap().clone();
            f();
            return;
        }
        for s in crate::lang::by_tongue(sentences(text), self.talk_en.load(Ordering::SeqCst)) {
            self.st.lock().unwrap().left += 1; // до постановки в очередь: иначе есть миг, когда мы «молчим»
            let _ = self.queue.lock().unwrap().send((self.turn.load(Ordering::SeqCst), s.1, s.0));
        }
    }
    fn tongue(&self, english: bool) {
        self.talk_en.store(english, Ordering::SeqCst);
    }
    fn hush(&self) {
        self.turn.fetch_add(1, Ordering::SeqCst);
    }
    fn chime(&self) {
        let _ = self.queue.lock().unwrap().send((self.turn.load(Ordering::SeqCst), BEEP.into(), false));
    }
}

fn beep() -> Vec<f32> {
    let n = 22_050 * 12 / 100;
    let tone = |f: f32| (0..n).map(move |i| {
        let hann = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (n - 1) as f32).cos();
        (std::f32::consts::TAU * f * i as f32 / 22_050.0).sin() * hann * 0.18
    });
    tone(660.0).chain(tone(880.0)).collect()
}

/// Что слышно сейчас — для окна.
#[derive(Default)]
struct Heard {
    level: f32,
    sounded: Option<Instant>,
    last: Option<(Instant, String)>,
}

pub struct Ears {
    pub on_text: Box<dyn Fn(&str, f64) + Send + Sync>,
    /// сказано поверх речи помощника
    pub on_over: Box<dyn Fn(&str, &str) + Send + Sync>,
    pub on_state: Box<dyn Fn(&str) + Send + Sync>,
}

/// Сколько раз микрофон открывался. На Mac это происходит после ответа человека: пора переспросить, что он ответил.
pub static OPENED: AtomicUsize = AtomicUsize::new(0);

/// Микрофон в отдельном потоке; готовые фразы уходят в Ears.
pub struct Listener {
    pub rec: Arc<Recognizer>,
    speaker: Arc<Speaker>,
    ears: Ears,
    microphone: Mutex<String>,
    pub muted: AtomicBool,
    heard: Mutex<Heard>,
    talking: AtomicBool,
    /// номер выбранного микрофона: звук прежнего не должен попасть к новому
    turn: AtomicUsize,
    stop: AtomicBool,
    waiting: AtomicU64,
    /// чей это голос: false — фразу пропускаем. Второе — говорил ли в это время сам помощник.
    pub judge: Mutex<Option<Judge>>,
}
type Judge = Arc<dyn Fn(&[f32], bool) -> bool + Send + Sync>;

/// Разбор звука: отделён от микрофона, чтобы проверять его на записях.
pub struct Hearing {
    seg: Segmenter,
    gain: Gain,
    echo: bool,
    /// сколько звука прошло с прошлого поиска слова «стоп» в собственной речи
    since: usize,
    /// в прошлый раз слово остановки послышалось: ждём, повторится ли
    maybe: bool,
    /// последние две секунды микрофона как есть: усиление подняло бы её тихое эхо до громкости человека
    raw: Vec<f32>,
    ours: bool,
    hum: Option<Hum>,
    plain: bool,
}

impl Hearing {
    pub fn new(root: &Path) -> Result<Self, String> {
        Self::tuned(root, &Tune::default())
    }
    pub fn tuned(root: &Path, t: &Tune) -> Result<Self, String> {
        Ok(Hearing { seg: Segmenter::new(root, t.speech)?, gain: Gain::default(), echo: false, since: 0, maybe: false, raw: vec![], ours: false, hum: t.hum.then(Hum::default), plain: t.plain })
    }
    fn fresh(&mut self) {
        self.seg.reset();
        (self.echo, self.ours, self.maybe) = (false, false, false);
    }
}

impl Listener {
    pub fn new(rec: Arc<Recognizer>, speaker: Arc<Speaker>, microphone: &str, ears: Ears) -> Arc<Self> {
        Arc::new(Listener { rec, speaker, ears, microphone: Mutex::new(microphone.into()), muted: AtomicBool::new(false), heard: Default::default(), talking: AtomicBool::new(false), turn: AtomicUsize::new(0), stop: AtomicBool::new(false), waiting: AtomicU64::new(0), judge: Default::default() })
    }
    pub fn start(self: &Arc<Self>, hearing: Hearing) {
        let (tx, rx) = sync_channel(400);
        let (a, b) = (self.clone(), self.clone());
        std::thread::Builder::new().name("mic".into()).spawn(move || a.capture(tx)).expect("поток");
        std::thread::Builder::new().name("asr".into()).spawn(move || b.process(rx, hearing)).expect("поток");
    }
    /// Переключиться на другой микрофон на ходу.
    pub fn select(&self, microphone: &str) {
        *self.microphone.lock().unwrap() = microphone.into();
        *self.heard.lock().unwrap() = Heard { sounded: Some(Instant::now()), ..Default::default() };
        self.turn.fetch_add(1, Ordering::SeqCst);
    }
    pub fn close(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
    pub fn talking(&self) -> bool {
        self.talking.load(Ordering::SeqCst)
    }
    pub fn level(&self) -> f32 {
        if self.muted.load(Ordering::SeqCst) { 0.0 } else { self.heard.lock().unwrap().level }
    }
    /// Последняя фраза, если она была только что.
    pub fn last(&self) -> Option<String> {
        let h = self.heard.lock().unwrap();
        h.last.as_ref().filter(|l| l.0.elapsed() < Duration::from_secs(12)).map(|l| l.1.clone())
    }
    /// Микрофон подключён, но четыре секунды присылает ровно ноль: так ведут себя виртуальные входы.
    pub fn silent(&self) -> bool {
        !self.muted.load(Ordering::SeqCst) && self.heard.lock().unwrap().sounded.is_some_and(|s| s.elapsed() > Duration::from_secs(4))
    }

    fn capture(self: Arc<Self>, tx: SyncSender<(Vec<f32>, bool, usize)>) {
        let mut warned = false;
        while !self.stop.load(Ordering::SeqCst) {
            let turn = self.turn.load(Ordering::SeqCst);
            let r = self.listen(turn, &tx, &mut warned);
            if let Err(e) = r {
                if !warned {
                    log::warn!("микрофон: {e}");
                    (self.ears.on_state)("Микрофон недоступен");
                }
                warned = true;
                for _ in 0..30 {
                    if self.turn.load(Ordering::SeqCst) != turn || self.stop.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }

    fn listen(self: &Arc<Self>, turn: usize, tx: &SyncSender<(Vec<f32>, bool, usize)>, warned: &mut bool) -> Result<(), String> {
        let dev = find_mic(&self.microphone.lock().unwrap().clone())?;
        // Общий режим Windows отдаёт звук в своём виде: берём все каналы, иначе микрофон во втором входе карты не слышен.
        let c = dev.default_input_config().map_err(|e| e.to_string())?;
        let (channels, rate) = (c.channels() as usize, c.sample_rate().0 as usize);
        let (me, tx) = (self.clone(), tx.clone());
        let mut mono: Vec<f32> = vec![];
        let size = BLOCK * rate / RATE;
        let (mut low, mut ready) = (Resampler::new(rate, RATE), Vec::<f32>::new());
        let mut take = move |all: &mut dyn Iterator<Item = f32>| {
            let mut n = 0;
            let mut sum = 0.0;
            for v in all {
                sum += v;
                n += 1;
                if n == channels {
                    mono.push(sum);
                    (n, sum) = (0, 0.0);
                }
            }
            // Уровень и тишину меряем по звуку как есть, пересчитываем частоту непрерывно, без швов между кусками.
            while mono.len() >= size {
                let x: Vec<f32> = mono.drain(..size).collect();
                let p = peak(&x);
                {
                    let mut h = me.heard.lock().unwrap();
                    h.level = p.max(h.level * 0.85);
                    if p > 1e-4 || h.sounded.is_none() {
                        h.sounded = Some(Instant::now());
                    }
                }
                ready.extend(low.push(&x));
                while ready.len() >= BLOCK {
                    match tx.try_send((ready.drain(..BLOCK).collect(), me.speaker.busy(), turn)) {
                        Ok(()) => drop(me.waiting.fetch_add(1, Ordering::SeqCst)),
                        Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {}
                    }
                }
            }
        };
        let gone = Arc::new(AtomicBool::new(false));
        let g = gone.clone();
        let broken = move |e: cpal::StreamError| {
            log::warn!("микрофон отключился: {e}");
            g.store(true, Ordering::SeqCst);
        };
        let cfg = c.config();
        let stream = match c.sample_format() {
            cpal::SampleFormat::F32 => dev.build_input_stream(&cfg, move |d: &[f32], _: &_| take(&mut d.iter().copied()), broken, None),
            cpal::SampleFormat::I16 => dev.build_input_stream(&cfg, move |d: &[i16], _: &_| take(&mut d.iter().map(|v| *v as f32 / 32768.0)), broken, None),
            cpal::SampleFormat::I32 => dev.build_input_stream(&cfg, move |d: &[i32], _: &_| take(&mut d.iter().map(|v| *v as f32 / 2147483648.0)), broken, None),
            f => return Err(format!("незнакомый вид звука {f}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        log::info!("микрофон открыт: каналов {channels}, {rate} Гц");
        OPENED.fetch_add(1, Ordering::SeqCst);
        if *warned {
            (self.ears.on_state)("Микрофон снова работает");
        }
        *warned = false;
        while !self.stop.load(Ordering::SeqCst) && self.turn.load(Ordering::SeqCst) == turn {
            if gone.load(Ordering::SeqCst) {
                return Err("отключился".into());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    }

    fn process(self: Arc<Self>, rx: Receiver<(Vec<f32>, bool, usize)>, mut h: Hearing) {
        let mut turn = self.turn.load(Ordering::SeqCst);
        while !self.stop.load(Ordering::SeqCst) {
            let (block, ours, of) = match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(x) => x,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(_) => return,
            };
            self.waiting.fetch_sub(1, Ordering::SeqCst);
            let now = self.turn.load(Ordering::SeqCst);
            if turn != now {
                turn = now;
                h.gain = Gain::default();
                h.fresh();
            }
            if of != turn {
                continue;
            }
            if self.muted.load(Ordering::SeqCst) {
                h.fresh();
                continue;
            }
            self.take(&mut h, &block, ours);
            if turn != self.turn.load(Ordering::SeqCst) {
                self.heard.lock().unwrap().last = None; // микрофон сменили, пока распознавалась фраза прежнего
            }
        }
    }

    /// Следующий кусок звука; ours — в это время говорил сам помощник.
    pub fn take(&self, h: &mut Hearing, block: &[f32], ours: bool) {
        if h.ours && !ours {
            // Помощник замолчал. Без этого быстрый ответ человека склеился бы с его последними словами и пропал.
            for a in h.seg.flush() {
                self.handle(&if h.plain { even(a) } else { a }, true); // «стоп» в самом конце его речи
            }
            h.fresh();
        }
        h.ours = ours;
        h.echo |= ours; // в текущей фразе звучал сам помощник
        let clean = h.hum.as_mut().map(|f| f.cut(block));
        let block = clean.as_deref().unwrap_or(block);
        let louder = h.gain.apply(block, ours);
        // Громкость на ходу меняется рывками: найти речь это помогает, а разобрать мешает.
        for a in h.seg.feed(&louder, if h.plain { block } else { &louder }) {
            self.handle(&if h.plain { even(a) } else { a }, h.echo);
        }
        let speaking = h.seg.speaking();
        // Пока она говорит, пауз в звуке нет и фраза не заканчивается: «стоп» дошёл бы только после её ответа.
        // Поэтому раз в полсекунды отдельно слушаем последние две секунды.
        h.raw.extend_from_slice(block);
        let old = h.raw.len().saturating_sub(RATE * 2);
        h.raw.drain(..old);
        h.since = if ours && speaking { h.since + block.len() } else { 0 };
        h.maybe &= h.since > 0; // переспрашиваем только подряд, без перерыва
        if h.since >= RATE / 2 && self.waiting.load(Ordering::SeqCst) < 12 {
            h.since = 0;
            // Её эхо намного тише человека у микрофона: всё, что тише шести процентов пика, срезаем.
            let top = peak(&h.raw).max(1e-4);
            let tail: Vec<f32> = h.raw.iter().map(|v| if v.abs() < top * 0.06 { 0.0 } else { v / top * 0.3 }).collect();
            if self.told_to_stop(&tail, &mut h.maybe) {
                self.speaker.hush();
                (self.ears.on_text)("стоп", 0.6);
                h.fresh();
                return;
            }
        }
        self.talking.store(!h.echo && speaking, Ordering::SeqCst);
        if !ours && !speaking {
            h.echo = false; // тишина: следующая фраза уже точно не наше эхо
        }
    }

    /// Есть ли среди только что услышанного слово остановки, которого сама она не говорила.
    /// Когда этому верить, решает `halts`.
    pub fn told_to_stop(&self, audio: &[f32], maybe: &mut bool) -> bool {
        let spoken = self.speaker.spoken(2.0);
        let new = |heard: &str| norm(heard).split_whitespace().any(|w| instant::halt_word(w) && !hers(w, &spoken));
        let now = new(&self.rec.text_with(audio, if self.speaker.talk_en.load(Ordering::SeqCst) { &instant::HALT_HINTS_EN } else { &instant::HALT_HINTS }));
        let hit = halts(now, maybe, || new(&self.rec.text(audio)));
        if hit {
            log::info!("остановка посреди своей речи");
        }
        hit
    }

    fn handle(&self, audio: &[f32], echo: bool) {
        let began = Instant::now();
        let text = self.rec.text(audio);
        let spent = began.elapsed().as_secs_f64();
        let long = audio.len() as f64 / RATE as f64;
        if text.is_empty() {
            log::info!("речь не разобрана: {long:.1} с");
            return;
        }
        // Сами слова в журнал не пишем: микрофон слышит всю комнату.
        let words = norm(&text);
        let words: Vec<&str> = words.split_whitespace().collect();
        log::info!("фраза{}: слов {}, распознана за {spent:.1} с, в очереди {}", if echo { " во время своей речи" } else { "" }, words.len(), self.waiting.load(Ordering::SeqCst));
        // «Стоп» слушаем от любого: остановить важнее, чем узнать голос.
        let halt = words.len() <= 3 && (instant::stop(&words.join(" ")) || instant::shush(&words.join(" ")) || instant::no(&words.join(" ")));
        let judge = self.judge.lock().unwrap().clone();
        if !halt && judge.is_some_and(|j| !j(audio, echo)) {
            log::info!("чужой голос или запись образца: пропускаю");
            return;
        }
        if !echo {
            self.heard.lock().unwrap().last = Some((Instant::now(), text.clone()));
            // и тишина, по которой видно, что фраза закончилась
            (self.ears.on_text)(&text, long + spent + 0.55);
            return;
        }
        // Пока помощник говорит, принимаем только остановку: иначе он ответит сам себе и подтвердит собственный вопрос.
        let last = words.last().copied().unwrap_or("");
        let tail = words[words.len().saturating_sub(2)..].join(" ");
        let spoken = self.speaker.spoken(long + spent);
        if words.is_empty() || words.len() > 4 || !(instant::stop(&tail) || instant::stop(last) || instant::shush(&tail)) {
            (self.ears.on_over)(&text, &spoken);
        } else if !hers(last, &spoken) {
            self.speaker.hush();
            (self.ears.on_text)(last, long + spent + 0.55);
        }
    }
}

/// Верить ли слову остановки, услышанному поверх её речи (now). Одному разу не верим: с подсказками она слышит «стой» и в своём
/// «восточная». Нужно, чтобы слово повторилось в следующей проверке (maybe) или нашлось и без подсказок (plain).
/// Замер — tests/own_voice.rs: прежний способ оборвал 13 ответов из 48, этот ни одного.
pub fn halts(now: bool, maybe: &mut bool, plain: impl FnOnce() -> bool) -> bool {
    let hit = now && (*maybe || plain());
    *maybe = now;
    hit
}

/// Прежние версии хранили имя с названием звуковой системы: «Focusrite, Windows WASAPI».
fn mic_name(saved: &str) -> &str {
    saved.strip_suffix(", Windows WASAPI").unwrap_or(saved).trim()
}

fn find_mic(name: &str) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    let want = mic_name(name);
    if want.is_empty() || want.bytes().all(|b| b.is_ascii_digit()) {
        return host.default_input_device().ok_or_else(|| if cfg!(target_os = "macos") { "на этом Mac нет ни одного микрофона".into() } else if cfg!(windows) { "в Windows нет ни одного микрофона".to_string() } else { "в системе нет ни одного микрофона".into() });
    }
    let all: Vec<(String, cpal::Device)> = host.input_devices().map_err(|e| e.to_string())?.filter_map(|d| Some((d.name().ok()?, d))).collect();
    let i = all.iter().position(|d| d.0 == want).or_else(|| all.iter().position(|d| d.0.contains(want) || want.contains(&d.0)));
    i.map(|i| all.into_iter().nth(i).unwrap().1).ok_or_else(|| format!("нет устройства «{want}»"))
}

pub fn microphones() -> Vec<String> {
    cpal::default_host().input_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}
pub fn same_mic(saved: &str, name: &str) -> bool {
    mic_name(saved) == name
}
pub fn default_mic() -> Option<String> {
    cpal::default_host().default_input_device()?.name().ok()
}
pub fn default_speakers() -> Option<String> {
    cpal::default_host().default_output_device()?.name().ok()
}

pub fn resample(x: &[f32], from: usize, to: usize) -> Vec<f32> {
    if x.is_empty() || from == to {
        return x.to_vec();
    }
    let n = ((x.len() * to) as f64 / from as f64).round().max(1.0) as usize;
    // Усреднение убирает высокие частоты до прореживания.
    let k = (from / to).max(1);
    let soft: Vec<f32> = if k > 1 {
        let half = k / 2;
        (0..x.len()).map(|i| {
            let w = &x[i.saturating_sub(half)..(i + k - half).min(x.len())];
            w.iter().sum::<f32>() / k as f32
        }).collect()
    } else {
        x.to_vec()
    };
    let step = if n > 1 { (x.len() - 1) as f64 / (n - 1) as f64 } else { 0.0 };
    (0..n).map(|i| {
        let at = i as f64 * step;
        let (j, f) = (at as usize, at.fract() as f32);
        soft[j] * (1.0 - f) + soft[(j + 1).min(soft.len() - 1)] * f
    }).collect()
}

/// Пересчёт частоты для микрофона: непрерывный и с настоящим фильтром. Усреднение соседних отсчётов
/// пропускало шипящие и свист выше восьми килогерц: они сворачивались вниз и ложились поверх голоса.
pub struct Resampler {
    up: usize,
    down: usize,
    half: usize,
    /// фильтр для каждого из `up` сдвигов
    taps: Vec<f32>,
    past: Vec<f32>,
    /// место следующего отсчёта в past, в долях 1/up
    at: usize,
}

impl Resampler {
    pub fn new(from: usize, to: usize) -> Self {
        let gcd = |mut a: usize, mut b: usize| {
            while b > 0 {
                (a, b) = (b, a % b);
            }
            a.max(1)
        };
        let g = gcd(from, to);
        let (up, down) = (to / g, from / g);
        // Полоса чуть уже половины меньшей частоты; длина — 24 периода её звука в каждую сторону.
        let cut = 0.46 * (to as f64 / from as f64).min(1.0);
        let half = (12.0 / cut).ceil() as usize;
        let mut taps = Vec::with_capacity(up * half * 2);
        for p in 0..up {
            let shift = p as f64 / up as f64;
            let row: Vec<f64> = (0..half * 2).map(|i| {
                let t = i as f64 - (half as f64 - 1.0) - shift;
                let x = 2.0 * cut * t;
                let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
                let w = (t / half as f64).clamp(-1.0, 1.0) * std::f64::consts::PI;
                sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
            }).collect();
            let sum: f64 = row.iter().sum();
            taps.extend(row.iter().map(|v| (v / sum) as f32));
        }
        Resampler { up, down, half, taps, past: vec![0.0; half - 1], at: 0 }
    }
    pub fn push(&mut self, x: &[f32]) -> Vec<f32> {
        if self.up == self.down {
            return x.to_vec();
        }
        self.past.extend_from_slice(x);
        let (n, mut out) = (self.half * 2, Vec::with_capacity(x.len() * self.up / self.down + 1));
        while self.at / self.up + n <= self.past.len() {
            let (i, p) = (self.at / self.up, self.at % self.up);
            out.push(self.past[i..i + n].iter().zip(&self.taps[p * n..(p + 1) * n]).map(|(a, b)| a * b).sum());
            self.at += self.down;
        }
        let gone = (self.at / self.up).min(self.past.len());
        self.past.drain(..gone);
        self.at -= gone * self.up;
        out
    }
}
