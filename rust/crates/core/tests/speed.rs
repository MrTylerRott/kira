//! Сколько времени занимает распознавание без подсказки имени и с ней. Запускается вручную:
//! `KIRA_WAVS=папка ./build.sh cargo test -p kira-core --release --test speed -- --ignored --nocapture`
//! В папке нужен list.txt: имена записей wav (16 бит, один канал) по одному в строке.
use kira_core::{instant, speech::*};

#[test]
#[ignore = "нужны записи и свободный процессор"]
fn hint_costs_time() {
    let (root, wavs) = (std::env::var("KIRA_SPEECH").unwrap(), std::env::var("KIRA_WAVS").unwrap());
    let list = std::fs::read_to_string(format!("{wavs}/list.txt")).unwrap();
    let plain = Recognizer::tuned(root.as_ref(), &Tune { hint: 0.0, ..Tune::default() }).unwrap();
    let hinted = Recognizer::new(root.as_ref()).unwrap();
    hinted.expect("Кира");
    let mut t: [Vec<f64>; 4] = Default::default();
    for (i, f) in list.lines().enumerate() {
        let b = std::fs::read(format!("{wavs}/{f}")).unwrap();
        let rate = u32::from_le_bytes(b[24..28].try_into().unwrap()) as usize;
        let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        let a: Vec<f32> = b[at..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
        let a = if rate == RATE { a } else { Resampler::new(rate, RATE).push(&a) };
        let tail = &a[a.len().saturating_sub(RATE * 24 / 10)..];
        // Порядок чередуется, первые записи не считаются: модель ещё разогревается.
        for k in if i % 2 == 0 { [0, 1, 2, 3] } else { [1, 0, 3, 2] } {
            let n = std::time::Instant::now();
            match k { 0 => plain.text(&a), 1 => hinted.text(&a), 2 => plain.text(tail), _ => hinted.text_with(tail, &instant::HALT_HINTS) };
            if i > 2 { t[k].push(n.elapsed().as_secs_f64() * 1000.0) }
        }
    }
    for (n, v) in ["фраза без подсказки", "фраза с подсказкой", "отрезок 2,4 с без подсказки", "отрезок 2,4 с с подсказкой"].iter().zip(&mut t) {
        v.sort_by(f64::total_cmp);
        println!("{n}: среднее {:.0} мс, p95 {:.0} мс, худшее {:.0} мс", v.iter().sum::<f64>() / v.len() as f64, v[v.len() * 95 / 100], v[v.len() - 1]);
    }
}
