//! Модели речи: скачиваются один раз, проверяются по SHA-256, работают без интернета.

use crate::download::fetch;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const BASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download";
pub const ASR: &str = "sherpa-onnx-nemo-transducer-punct-giga-am-v4-ru-en-2026-11-28";
pub const TTS: &str = "vits-piper-ru_RU-dmitri-medium";
pub const TTS_F: &str = "sherpa-onnx-supertonic-3-tts-int8-2026-05-11";
/// Английские голоса. Сжатый вариант (int8) втрое меньше весит, но втрое медленнее: 4,6 с на фразу против 1,5 на том же процессоре.
pub const TTS_EN: &str = "kokoro-multi-lang-v1_0";
pub const VAD: &str = "silero_vad.onnx";
/// Узнавание голоса хозяина; скачивается, только если его включили.
pub const SPK: &str = "wespeaker_en_voxceleb_resnet34_LM.onnx";

/// Живой голос: папка и её части. Имя папки меняется вместе с набором, поэтому новая версия докачает своё, не тронув прежнее.
pub const LIVE: &str = "kira-voice-1";
const HF: &str = "https://huggingface.co";
const VOSK: &str = "vlapky/vosk-tts-ru-0.10-webgpu-fp16/resolve/647c742e05330546bf483e3ae5f5b325f9902f05";
const ACC: &str = "ruaccent/accentuator/resolve/b78ae5ea1e62beaf138bed1865cd8c3b0b5ca855";
/// хранилище, путь в нём, имя у нас, размер, сумма
const PARTS: [(&str, &str, &str, u64, &str); 14] = [
    (VOSK, "part_a.onnx", "head.onnx", 907_169, "a965982f04ac1af29bd1ad5299fb433df0c696baa592c1071d8da89db0509865"),
    (VOSK, "part_b_fp16.onnx", "body.onnx", 115_690_308, "a9743405fa73c63f10422513ffd0b822ce2c6ef2a75fe55265b74a76685696ce"),
    (VOSK, "bert_u8.onnx", "bert.onnx", 164_195_802, "2ab1e19ada8d6eede456edbcd52c621096b2a255731e05eb98eafac2065d1f31"),
    (VOSK, "vocab.txt", "bert.txt", 1_780_720, "bbe5063cc3d7a314effd90e9c5099cf493b81f2b9552c155264e16eeab074237"),
    (VOSK, "dictionary.txt.gz", "dictionary.txt.gz", 15_704_397, "6a96066c09378e30449c1275bfa242313a463a4e2259ba00190dafb60afef340"),
    (ACC, "nn/nn_omograph/tiny2.1/model.onnx", "omograph.onnx", 41_532_080, "2f60ac3391b6ac2500792dc9125414c95767b6b3c49adb8472b7ab6574fe84e8"),
    (ACC, "nn/nn_omograph/tiny2.1/vocab.txt", "omograph.txt", 381_781, "5b82e9d5c28625805757557736f86188ed82346775f39f4c498abb01bf1da3e3"),
    (ACC, "nn/nn_yo_homograph_resolver/model.onnx", "yo.onnx", 14_332_169, "42cc85bf0c4b319dfe3d89fa17b162a92fd5e1c651a657cb3d5f44978d4e70ac"),
    (ACC, "nn/nn_yo_homograph_resolver/vocab.txt", "yo.txt", 48_576, "9276b81ff34cd9560563a476de6735abf5ed9a3871131644992230dc4e630056"),
    (ACC, "nn/nn_accent/model.onnx", "accent.onnx", 803_402, "4e393144e45626f6f1062a0784ef06f921b97321a8e7b87ac2a09a892286500a"),
    (ACC, "nn/nn_accent/vocab.txt", "accent.txt", 140, "242882b2f27800e49a6babf46867dabf6dc9b6535b600776a68815fe4d4f4382"),
    (ACC, "dictionary/omographs.json.gz", "omographs.json.gz", 219_047, "04a9e81c68d65f65ba493fe0110f99e79087548c2beeec3032e2b66e28706f36"),
    (ACC, "dictionary/yo_words.json.gz", "yo_words.json.gz", 548_914, "a19fa89a964a0691d9fe4ee384783e3934904891843d8f59a1c480d67947a82a"),
    (ACC, "dictionary/yo_homographs.json.gz", "yo_homographs.json.gz", 5_747, "c4ee777bbbab87f9eac838f370ad92974e079d02b21903e480c54b5f0c8c60d1"),
];

/// Скачать живой голос по частям; обрыв продолжится с того же места.
fn live(root: &Path, report: &dyn Fn(&str)) -> Result<(), String> {
    let (to, tmp) = (root.join(LIVE), root.join(format!("{LIVE}.tmp")));
    let all: u64 = PARTS.iter().map(|p| p.3).sum();
    let mut before = 0;
    for (repo, path, name, size, sha) in PARTS {
        let file = tmp.join(name);
        if !std::fs::metadata(&file).is_ok_and(|m| m.len() == size) {
            let last = std::cell::Cell::new(u64::MAX);
            fetch(&format!("{HF}/{repo}/{path}"), &file, size, sha, &|got, _| {
                let pct = (before + got) * 100 / all;
                if pct != last.replace(pct) {
                    report(&format!("Скачиваю живой голос: {pct}%"));
                }
            }, &|| false).map_err(|e| e.text())?;
        }
        before += size;
    }
    report("Готовлю словарь ударений");
    let unpack = || -> std::io::Result<()> {
        let mut from = flate2::read::GzDecoder::new(std::fs::File::open(tmp.join("dictionary.txt.gz"))?);
        std::io::copy(&mut from, &mut std::io::BufWriter::new(std::fs::File::create(tmp.join("dictionary.txt"))?))?;
        std::fs::remove_file(tmp.join("dictionary.txt.gz"))?;
        std::fs::rename(&tmp, &to)
    };
    unpack().map_err(|e| format!("Не получилось подготовить голос: {e}"))
}

/// Какие из запасных голосов уже скачаны: ими говорим, пока качается русский.
pub fn spare(home: &Path) -> Option<&'static str> {
    ["f1", "dmitri"].into_iter().find(|v| have(home, v))
}

pub fn voice_model(voice: &str) -> &'static str {
    if crate::config::english(voice) {
        return TTS_EN;
    }
    if crate::config::alive(voice) {
        return LIVE;
    }
    if voice == "dmitri" { TTS } else { TTS_F }
}

fn source(name: &str) -> (String, &'static str, &'static str) {
    let (dir, sha, label) = match name {
        ASR => ("asr-models", "e4221f872c942dd8b552df3c855eb7a7a01ab11893a0aceae7578bef2b5b2b23", "распознавание речи"),
        TTS => ("tts-models", "c86d0803737de13d441923ff3b3f309482fab8d7af3ec85949942809eb9a3660", "голос"),
        TTS_F => ("tts-models", "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427", "голос"),
        TTS_EN => ("tts-models", "554078e536e7f426be00f3bda601307dbc26b3baa3607af962abe61fe167c25c", "английский голос"),
        SPK => ("speaker-recongition-models", "ce2c5db3fb2c438f1d58de35577c951bc27ea0d41ef74968de4a480a1a59e39b", "узнавание голоса"),
        _ => ("asr-models", "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6", "определение речи"),
    };
    (format!("{BASE}/{dir}/{name}{}", if name.ends_with(".onnx") { "" } else { ".tar.bz2" }), sha, label)
}

static ONE: Mutex<()> = Mutex::new(()); // два скачивания писали бы в один файл

pub fn have(home: &Path, voice: &str) -> bool {
    [ASR, voice_model(voice), VAD].iter().all(|n| home.join("models").join(n).exists())
}

/// Один файл сверх обычного набора.
pub fn extra(home: &Path, name: &str, report: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let root = home.join("models");
    if !root.join(name).exists() {
        let _one = ONE.lock().unwrap();
        let (url, sha, label) = source(name);
        let last = std::cell::Cell::new(u64::MAX);
        fetch(&url, &root.join(name), 0, sha, &|got, total| {
            let pct = if total > 0 { got * 100 / total } else { 0 };
            if pct / 5 != last.replace(pct / 5) {
                report(&format!("Скачиваю {label}: {pct}%"));
            }
        }, &|| false).map_err(|e| e.text())?;
    }
    Ok(root)
}

/// Папка с моделями; недостающее скачивается один раз. Голос — только выбранный.
pub fn ensure(home: &Path, voice: &str, report: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let root = home.join("models");
    if have(home, voice) {
        return Ok(root); // всё на месте: чужого скачивания не ждём
    }
    let _one = ONE.lock().unwrap();
    for name in [ASR, voice_model(voice), VAD] {
        let to = root.join(name);
        if to.exists() {
            continue;
        }
        if name == LIVE {
            live(&root, report)?;
            continue;
        }
        let (url, sha, label) = source(name);
        let last = std::cell::Cell::new(u64::MAX);
        let tell = |got: u64, total: u64| {
            let pct = if total > 0 { got * 100 / total } else { 0 };
            if pct / 5 != last.get() {
                last.set(pct / 5);
                report(&format!("Скачиваю {label}: {pct}%"));
            }
        };
        if name == VAD {
            fetch(&url, &to, 0, sha, &tell, &|| false).map_err(|e| e.text())?;
            continue;
        }
        let pack = root.join(format!("{name}.tar.bz2"));
        fetch(&url, &pack, 0, sha, &tell, &|| false).map_err(|e| e.text())?;
        // Распаковка во временную папку и переименование: обрыв не оставит половину модели.
        report(&format!("Распаковываю {label}"));
        let tmp = root.join(format!("{name}.tmp"));
        let _ = std::fs::remove_dir_all(&tmp);
        let unpack = || -> std::io::Result<()> {
            tar::Archive::new(bzip2::read::BzDecoder::new(std::io::BufReader::new(std::fs::File::open(&pack)?))).unpack(&tmp)?;
            std::fs::rename(tmp.join(name), &to)
        };
        unpack().map_err(|e| format!("Не получилось распаковать {label}: {e}"))?;
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_file(&pack);
    }
    Ok(root)
}
