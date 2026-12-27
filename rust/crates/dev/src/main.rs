mod catalog;
mod hear;
mod serve;

struct Out;
impl log::Log for Out {
    fn enabled(&self, m: &log::Metadata) -> bool { m.target().starts_with("kira") }
    fn log(&self, r: &log::Record) { if self.enabled(r.metadata()) { println!("{} {}", r.level(), r.args()) } }
    fn flush(&self) {}
}

/// Звук одним каналом в файл WAV.
pub fn riff(a: &[f32], rate: u32) -> Vec<u8> {
    let pcm: Vec<u8> = a.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut b = b"RIFF".to_vec();
    b.extend((36 + pcm.len() as u32).to_le_bytes());
    b.extend(b"WAVEfmt ");
    for x in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), rate.to_le_bytes().to_vec(), (rate * 2).to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] { b.extend(x) }
    b.extend(b"data");
    b.extend((pcm.len() as u32).to_le_bytes());
    b.extend(pcm);
    b
}

fn main() {
    let _ = log::set_logger(&Out).map(|_| log::set_max_level(log::LevelFilter::Info));
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        // База стран для вложения в программу: таблица DB-IP Lite Country и её месяц.
        ["geo", csv, month, out] => std::fs::write(out, kira_core::guard::geo::pack(std::io::BufReader::new(std::fs::File::open(csv).unwrap()), month).unwrap()).unwrap(),
        ["catalog", list, out] => catalog::run(list, out),
        ["repair", from, to] => {
            let last = std::sync::atomic::AtomicU64::new(0);
            kira_core::repair::repair(from.as_ref(), to.as_ref(), &|a, b| if a * 10 / b > last.swap(a * 10 / b, std::sync::atomic::Ordering::SeqCst) { println!("{a} из {b}") }, &|| false).unwrap();
            println!("{:?}", kira_core::gguf::read(to.as_ref()).unwrap().0);
        }
        ["serve", port, home, ui, engine, demo] => serve::run(port.parse().unwrap(), home.into(), ui.into(), engine.into(), demo == "demo"),
        ["voices", models, list, out] => hear::voices(models, list, out),
        ["hear", models, list, name] => hear::hear(models, list, name),
        ["say", models, text, out] => {
            let (a, rate) = kira_core::speech::Synth::new(models.as_ref(), 1.0, &std::env::var("KIRA_VOICE").unwrap_or("f2".into())).and_then(|s| s.audio(text)).unwrap();
            let a = kira_core::speech::resample(&a, rate, 48_000);
            let top = a.iter().fold(0f32, |m, v| m.max(v.abs()));
            std::fs::write(out, riff(&a.iter().map(|v| v / top * 0.6).collect::<Vec<_>>(), 48_000)).unwrap();
        }
        _ => eprintln!("kira-dev voices МОДЕЛИ ФРАЗЫ ПАПКА | hear МОДЕЛИ СПИСОК ИМЯ | catalog СПИСОК ВЫХОД | repair ИЗ В | serve ПОРТ ПАПКА ОКНО ДВИЖОК demo|real"),
    }
}
