//! Узнавание голоса хозяина: чужие просьбы и телевизор пропускаются мимо ушей.
//!
//! Хранится только отпечаток — несколько сотен чисел, а не запись. Файл лежит на этом компьютере.

use super::store::{now, Store};
use crate::models;
use serde::{Deserialize, Serialize};
use sherpa_onnx::{SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub const NEED: usize = 6;
/// Меньше речи, чем здесь, — голос не узнать: слишком мало звука.
pub const SHORT: f64 = 0.2;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    model: String,
    #[serde(default)]
    prints: Vec<Vec<f32>>,
    #[serde(default)]
    at: i64,
}

pub struct Voices(SpeakerEmbeddingExtractor);

impl Voices {
    pub fn new(root: &Path) -> Result<Self, String> {
        let c = SpeakerEmbeddingExtractorConfig { model: Some(root.join(models::SPK).to_string_lossy().into_owned()), num_threads: 2, ..Default::default() };
        SpeakerEmbeddingExtractor::create(&c).map(Voices).ok_or_else(|| "Узнавание голоса не запустилось: файл модели повреждён.".into())
    }
    pub fn print(&self, audio: &[f32]) -> Option<Vec<f32>> {
        let st = self.0.create_stream()?;
        st.accept_waveform(crate::speech::RATE as i32, audio);
        st.input_finished();
        if !self.0.is_ready(&st) {
            return None;
        }
        let mut v = self.0.compute(&st)?;
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if !n.is_finite() || n <= 0.0 {
            return None;
        }
        v.iter_mut().for_each(|x| *x /= n);
        Some(v)
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Похожесть на образец: среднее с усреднённым отпечатком и с лучшей из записанных фраз.
pub fn score(prints: &[Vec<f32>], v: &[f32]) -> f32 {
    if prints.is_empty() {
        return 0.0;
    }
    let mut mean = vec![0f32; v.len()];
    for p in prints {
        mean.iter_mut().zip(p).for_each(|(m, x)| *m += x);
    }
    let n = dot(&mean, &mean).sqrt().max(1e-6);
    let best = prints.iter().map(|p| dot(p, v)).fold(f32::MIN, f32::max);
    (dot(&mean, v) / n + best) / 2.0
}

/// Сколько секунд в записи звучит речь. К фразе из микрофона прибавлена тишина по краям, поэтому длина записи о речи не говорит:
/// «Громче» — это 0,6 с речи в записи на 1,2 с.
pub fn spoken(audio: &[f32]) -> f64 {
    let n = crate::speech::RATE / 50;
    let loud: Vec<f32> = audio.chunks(n).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let top = loud.iter().copied().fold(0f32, f32::max);
    let on = |v: &f32| *v > top * 0.08;
    match (loud.iter().position(on), loud.iter().rposition(on)) {
        (Some(a), Some(b)) => (b + 1 - a) as f64 / 50.0,
        _ => 0.0,
    }
}

/// Порог для выбранной строгости. seconds — сколько звучит речь: одно короткое слово узнаётся хуже, и к нему порог чуть мягче.
/// Замер через путь микрофона, пять разных голосов синтезатора: при 0,41 на коротком проходило 3–6 % чужих, при этих порогах —
/// 9 из 1117, а хозяина на одном коротком слове просят повторить в 6 случаях из ста. Живых людей в проверке только трое.
pub fn bar(level: &str, seconds: f64) -> f32 {
    let base = match level {
        "s" => 0.38,
        "l" => 0.60,
        _ => 0.49,
    };
    if seconds < 0.62 { base - 0.02 } else { base }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Heard {
    pub score: f32,
    pub mine: bool,
    pub at: i64,
}

pub struct Owner {
    saved: Store<Saved>,
    voices: Mutex<Option<Arc<Voices>>>,
    learning: Mutex<Option<Vec<Vec<f32>>>>,
    last: Mutex<Option<Heard>>,
}

#[derive(Debug, PartialEq)]
pub enum Learn {
    Off,
    /// фраза не подошла: коротка или голос другой
    Bad(&'static str),
    More(usize),
    Done,
}

impl Owner {
    pub fn open(home: &Path) -> Self {
        Owner { saved: Store::open(home, "voice.json"), voices: Default::default(), learning: Default::default(), last: Default::default() }
    }
    pub fn load(&self, root: &Path) -> Result<(), String> {
        if self.voices.lock().unwrap().is_none() {
            *self.voices.lock().unwrap() = Some(Arc::new(Voices::new(root)?));
        }
        Ok(())
    }
    pub fn loaded(&self) -> bool {
        self.voices.lock().unwrap().is_some()
    }
    /// Записан ли голос этой моделью.
    pub fn known(&self) -> bool {
        let s = self.saved.get();
        s.model == models::SPK && !s.prints.is_empty()
    }
    pub fn at(&self) -> i64 {
        self.saved.get().at
    }
    pub fn last(&self) -> Option<Heard> {
        self.last.lock().unwrap().clone()
    }
    pub fn learned(&self) -> Option<usize> {
        self.learning.lock().unwrap().as_ref().map(Vec::len)
    }
    pub fn learn(&self, on: bool) {
        *self.learning.lock().unwrap() = on.then(Vec::new);
    }
    pub fn forget(&self) -> Result<(), String> {
        self.learn(false);
        *self.last.lock().unwrap() = None;
        self.saved.edit(|s| *s = Saved::default())
    }

    /// Фраза во время записи образца.
    pub fn teach(&self, audio: &[f32]) -> Learn {
        if self.learned().is_none() {
            return Learn::Off;
        }
        if audio.len() < crate::speech::RATE * 3 / 2 {
            return Learn::Bad("Слишком коротко. Прочитайте фразу целиком.");
        }
        let Some(v) = self.voices.lock().unwrap().clone().and_then(|m| m.print(audio)) else { return Learn::Bad("Не расслышал. Повторите.") };
        let mut l = self.learning.lock().unwrap();
        let Some(got) = l.as_mut() else { return Learn::Off };
        // Телевизор или другой человек испортил бы образец.
        if !got.is_empty() && score(got, &v) < 0.35 {
            return Learn::Bad("Этот голос не похож на прежние фразы. Повторите в тишине.");
        }
        got.push(v);
        if got.len() < NEED {
            return Learn::More(got.len());
        }
        let prints = l.take().unwrap_or_default();
        match self.saved.edit(|s| *s = Saved { model: models::SPK.into(), prints, at: now() }) {
            Ok(()) => Learn::Done,
            Err(_) => Learn::Bad("Не получилось сохранить образец."),
        }
    }

    /// Хозяин ли это сказал. None — судить нечем: нет образца или модель ещё не загружена.
    pub fn mine(&self, audio: &[f32], level: &str) -> Option<bool> {
        if !self.known() {
            return None;
        }
        let voices = self.voices.lock().unwrap().clone()?;
        let seconds = spoken(audio);
        // Слишком короткую фразу узнать нельзя, а короткое «разрешаю» из телевизора опаснее, чем лишний повтор.
        let s = if seconds < SHORT { 0.0 } else { voices.print(audio).map_or(0.0, |v| score(&self.saved.get().prints, &v)) };
        let mine = s >= bar(level, seconds);
        log::info!("голос: похожесть {s:.2}, {}", if mine { "ваш" } else { "чужой" });
        *self.last.lock().unwrap() = Some(Heard { score: s, mine, at: now() });
        Some(mine)
    }
}

/// Что прочитать, чтобы голос запомнился.
pub const READ_EN: [&str; NEED] = [
    "Today is a good day, and I am telling Kira what my voice sounds like.",
    "Please open the calculator and add twelve and thirty.",
    "Tomorrow morning I need to make a call, and in the evening check my mail.",
    "What will the weather be this week, and should I take an umbrella?",
    "Turn the music down a little and remind me about the tea in ten minutes.",
    "A fast car was racing along a wide road past the green hills.",
];
pub const READ: [&str; NEED] = [
    "Сегодня хороший день, и я рассказываю Кире, как звучит мой голос.",
    "Открой, пожалуйста, калькулятор и сложи двенадцать и тридцать.",
    "Завтра утром нужно позвонить, а вечером проверить почту.",
    "Какая погода будет на этой неделе и стоит ли брать зонт?",
    "Поставь музыку потише и напомни мне про чай через десять минут.",
    "Быстрая машина мчалась по широкой дороге мимо зелёных холмов.",
];
