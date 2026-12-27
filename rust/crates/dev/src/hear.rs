//! Замер слуха: записи проходят тот же путь, что и звук микрофона. Так видно, стало ли лучше.
//!
//! kira-dev voices МОДЕЛИ ФРАЗЫ ПАПКА — озвучить фразы всеми голосами; kira-dev hear МОДЕЛИ СПИСОК ИМЯ — что услышано.
use kira_core::config::VOICES;
use kira_core::core::strip_name;
use kira_core::speech::*;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub fn wav(p: &Path) -> (Vec<f32>, usize) {
    let b = std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let rate = u32::from_le_bytes(b[24..28].try_into().unwrap()) as usize;
    let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
    (b[at..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(), rate)
}

pub fn voices(models: &str, list: &str, out: &str) {
    std::fs::create_dir_all(out).unwrap();
    let phrases = std::fs::read_to_string(list).unwrap();
    let mut rows = String::new();
    for v in VOICES {
        let s = Synth::new(models.as_ref(), 1.0, v.0).unwrap();
        for (i, line) in phrases.lines().enumerate() {
            let (kind, text) = line.split_once('\t').unwrap();
            let file = format!("{out}/{}-{i}.wav", v.0);
            let (a, rate) = s.audio(text).unwrap();
            let top = a.iter().fold(0f32, |m, v| m.max(v.abs()));
            std::fs::write(&file, crate::riff(&a.iter().map(|v| v / top * 0.6).collect::<Vec<_>>(), rate as u32)).unwrap();
            rows += &format!("{file}\t{kind}\t{text}\n");
        }
        println!("{}", v.1);
    }
    std::fs::write(format!("{out}/list.tsv"), rows).unwrap();
}

/// Список: файл, вид, текст. Ответ: файл, вид, текст, услышано, услышано ли имя и что после него.
pub fn hear(models: &str, list: &str, name: &str) {
    // KIRA_TUNE="подсказка луч порог исходный гул", например "2 4 0.5 1 1"; old — прежний пересчёт частоты.
    let env = std::env::var("KIRA_TUNE").unwrap_or_default();
    let v: Vec<f32> = env.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    let tune = if v.len() == 5 { Tune { hint: v[0], beam: v[1] as i32, speech: v[2], plain: v[3] > 0.0, hum: v[4] > 0.0 } } else { Tune::default() };
    let old = env.contains("old");
    let rec = Arc::new(Recognizer::tuned(models.as_ref(), &tune).unwrap());
    rec.expect(name);
    println!("{tune:?} {}", if old { "прежний пересчёт" } else { "" });
    for line in std::fs::read_to_string(list).unwrap().lines() {
        let p: Vec<&str> = line.split('\t').collect();
        let (audio, rate) = wav(p[0].as_ref());
        let got: Arc<Mutex<Vec<String>>> = Default::default();
        let g = got.clone();
        let ears = Ears { on_text: Box::new(move |t, _| g.lock().unwrap().push(t.into())), on_over: Box::new(|_, _| {}), on_state: Box::new(|_| {}) };
        let l = Listener::new(rec.clone(), Speaker::new(None), "", ears);
        let mut h = Hearing::tuned(models.as_ref(), &tune).unwrap();
        let mut all = vec![0f32; rate / 2];
        all.extend(audio);
        all.extend(vec![0f32; rate * 3 / 2]);
        let (mut low, mut ready) = (Resampler::new(rate, RATE), vec![]);
        for c in all.chunks_exact(512 * rate / RATE) {
            ready.extend(if old && rate != RATE { resample(c, rate, RATE) } else { low.push(c) });
            while ready.len() >= 512 {
                l.take(&mut h, &ready.drain(..512).collect::<Vec<_>>(), false);
            }
        }
        let said = got.lock().unwrap().clone();
        let rest = said.iter().find_map(|t| strip_name(t, name));
        println!("ROW\t{}\t{}\t{}\t{}\t{}\t{}", p[0], p[1], p[2], said.join(" "), rest.is_some() as u8, rest.unwrap_or_default());
    }
}
