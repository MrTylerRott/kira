//! Как звучит английский текст внутри русского ответа: одним русским голосом и двумя голосами.
//! `KIRA_WAVS=папка ./build.sh cargo test -p kira-core --release --test tongues -- --ignored --nocapture`
use kira_core::lang::by_tongue;
use kira_core::speech::*;

const ANSWERS: [&str; 6] = [
    "Вот стих Роберта Фроста.\nWhose woods these are I think I know.\nHis house is in the village though;\nHe will not see me stopping here\nTo watch his woods fill up with snow.",
    "Конечно! Уильям Блейк, «The Tyger»:\n\nTyger Tyger, burning bright,\nIn the forests of the night;\nWhat immortal hand or eye,\nCould frame thy fearful symmetry?\n\nХотите продолжение?",
    "Вот короткое стихотворение: «I wandered lonely as a cloud that floats on high over vales and hills». Это Вордсворт.",
    "I have a dream that one day this nation will rise up. We hold these truths to be self-evident.",
    "Открыла Google Chrome и нашла там Spotify. Версия Windows 11 у вас последняя.",
    "Фраза how are you doing today переводится как «как у тебя сегодня дела».",
];

fn words(t: &str) -> Vec<String> {
    t.to_lowercase().split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty()).map(Into::into).collect()
}

/// Доля английских слов, которые распознаватель услышал в том же порядке.
fn kept(want: &[String], got: &[String]) -> f64 {
    let mut row = vec![0usize; got.len() + 1];
    for w in want {
        let mut corner = 0;
        for (j, g) in got.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if w == g { corner + 1 } else { up.max(row[j]) };
            corner = up;
        }
    }
    row[got.len()] as f64 / want.len().max(1) as f64
}

#[test]
#[ignore = "нужны модели речи"]
fn english_inside_a_russian_answer() {
    let root = std::path::PathBuf::from(std::env::var("KIRA_SPEECH").unwrap());
    let rec = Recognizer::new(&root).unwrap();
    let (ru, en) = (Synth::new(&root, 1.0, "maria").unwrap(), Synth::new(&root, 1.0, "emma").unwrap());
    let out = std::env::var("KIRA_WAVS").ok();
    for (n, text) in ANSWERS.iter().enumerate() {
        println!("\n#{n}");
        let parts = by_tongue(sentences(text), false);
        for (way, two) in [("один голос", false), ("два голоса", true)] {
            let mut all: Vec<f32> = vec![];
            let mut heard = String::new();
            for (english, p) in &parts {
                let (a, r) = if two && *english { &en } else { &ru }.audio(p).unwrap();
                let a = resample(&a, r, RATE);
                heard += &format!("{} ", rec.text(&a));
                if two {
                    println!("  [{}] {p}", if *english { "англ" } else { "рус" });
                }
                all.extend(a);
                all.extend(vec![0.0; RATE / 5]);
            }
            println!("  {way}: {:.0}% английских слов; услышано: {heard}", 100.0 * kept(&words(text), &words(&heard)));
            if let Some(d) = &out {
                let size = all.len() as u32 * 2;
                let mut b = [b"RIFF" as &[u8], &(36 + size).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &1u16.to_le_bytes(), &1u16.to_le_bytes()].concat();
                b.extend([&(RATE as u32).to_le_bytes() as &[u8], &(RATE as u32 * 2).to_le_bytes(), &2u16.to_le_bytes(), &16u16.to_le_bytes(), b"data", &size.to_le_bytes()].concat());
                b.extend(all.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
                std::fs::write(format!("{d}/tongue-{n}-{}.wav", two as u8 + 1), b).unwrap();
            }
        }
    }
}
