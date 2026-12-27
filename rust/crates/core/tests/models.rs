//! Файлы моделей, оценки, скачивание, настройки.
use kira_core::catalog::{advise, all, best_quant_is_known};
use kira_core::config;
use kira_core::download::{fetch, part, Stop};
use kira_core::estimate::{best_context, card, plan, Hardware, Place, GIB};
use kira_core::gguf::Profile;
use kira_core::library::Library;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Пример компьютера: RX 6700 10 ГБ, 32 ГБ ОЗУ.
fn pc() -> Hardware {
    let (r, w, s) = card("AMD Radeon RX 6700").unwrap();
    Hardware { gpu: "AMD Radeon RX 6700".into(), vram: 10224.0 * 1048576.0, vram_free: 9248.0 * 1048576.0, gpu_read: r, gpu_write: w, gpu_source: s.into(), ram: 32.0 * GIB, ram_free: 18.0 * GIB, ram_speed: 38e9, cpu: "Ryzen 5 5600X".into(), cores: 6 }
}
fn model(repo: &str, quant: &str) -> Profile {
    all().iter().find(|e| e.repo.ends_with(repo)).unwrap_or_else(|| panic!("{repo}")).builds.iter().find(|b| b.quant == quant).unwrap_or_else(|| panic!("{quant}")).profile.clone().unwrap()
}

#[test]
fn memory_is_what_the_engine_really_takes() {
    // Числа из журнала llama.cpp b13665: KV 256 МиБ при 8К и 1024 МиБ при 32К, состояние 50 МиБ.
    let p = model("Qwen3.5-4B-GGUF", "Q4_K_M");
    let mib = |c| kira_core::estimate::talk_bytes(&p, c) / 1048576.0;
    assert!((mib(8192) - 306.0).abs() < 8.0, "{}", mib(8192));
    assert!((mib(32768) - 1074.0).abs() < 8.0, "{}", mib(32768));
}

#[test]
fn context_costs_memory_and_speed() {
    let (p, hw) = (model("Qwen3.5-9B-GGUF", "Q4_K_M"), pc());
    let (a, b) = (plan(&p, &hw, 8192), plan(&p, &hw, 131_072));
    assert_eq!(a.place, Place::Gpu);
    assert!(b.talk > a.talk * 10.0 && b.write_full < b.write && a.write_full > b.write_full, "{a:?} {b:?}");
    let best = best_context(&p, &hw).unwrap();
    assert!(plan(&p, &hw, best).place == Place::Gpu && plan(&p, &hw, best * 2).place != Place::Gpu);
    assert!(plan(&p, &hw, 1 << 20).ctx <= p.ctx_max, "больше, чем умеет модель, не бывает");
}

#[test]
fn a_model_that_does_not_fit_is_slower_but_experts_help() {
    let hw = pc();
    let dense = plan(&model("Qwen3.8-27B-GGUF", "UD-Q4_K_M"), &hw, 16_384);
    let experts = plan(&model("Qwen4-35B-A3B-GGUF", "UD-Q4_K_M"), &hw, 16_384);
    assert!(dense.place == Place::Mixed && experts.place == Place::Mixed, "{dense:?} {experts:?}");
    assert!(experts.write > dense.write * 3.0, "{} против {}", experts.write, dense.write);
    assert!(experts.vram <= hw.vram_free && dense.vram <= hw.vram_free);
    let poor = Hardware { ram: 8.0 * GIB, ram_free: 4.0 * GIB, ..hw };
    assert_eq!(plan(&model("Qwen4-35B-A3B-GGUF", "UD-Q4_K_XL"), &poor, 16_384).place, Place::Disk);
}

#[test]
fn no_card_means_cpu_and_unknown_card_is_honest() {
    let hw = Hardware { vram: 0.0, vram_free: 0.0, gpu: String::new(), ..pc() };
    let p = plan(&model("Qwen3.5-4B-GGUF", "Q4_K_M"), &hw, 8192);
    assert!(p.place == Place::Cpu && p.vram == 0.0 && p.write > 3.0 && p.write < 20.0, "{p:?}");
    assert!(card("Moore Threads S80").is_none() && card("").is_none());
    assert_eq!(card("AMD Radeon RX 6700 XT").unwrap().2, "замер такой же карты");
    assert!(card("AMD Radeon RX 6700").unwrap().2.contains("пересчёт"));
    assert_eq!(card("NVIDIA GeForce RTX 4090").unwrap().1, card("Nvidia RTX 4090").unwrap().1);
    let unknown = Hardware { gpu_read: 0.0, gpu_write: 0.0, ..pc() };
    assert_eq!(plan(&model("Qwen3.5-4B-GGUF", "Q4_K_M"), &unknown, 8192).write, 0.0, "нет данных — нет и числа");
}

#[test]
fn advice_for_the_owner() {
    let a = advise(all(), &pc(), 16_384);
    let of = |r: &str| a.picks.iter().find(|p| p.role == r).unwrap_or_else(|| panic!("нет совета {r}"));
    assert_eq!((of("voice").title.as_str(), of("voice").quant.as_str()), ("Qwen3.5-4B", "Q4_K_M"));
    assert!(of("code").title.contains("Qwen4") && of("code").plan.write >= 8.0);
    assert!(a.picks.iter().all(|p| p.plan.place != Place::Disk) && a.stars == 3);
    let weak = Hardware { vram: 2.0 * GIB, vram_free: 1.8 * GIB, ram: 8.0 * GIB, ram_free: 5.0 * GIB, ..pc() };
    assert!(advise(all(), &weak, 8192).picks.iter().all(|p| !p.title.contains("Qwen4")));
}

#[test]
fn catalog_is_complete() {
    assert!(all().len() >= 12);
    for e in all() {
        assert!(!e.builds.is_empty() && e.rev.len() == 40 && !e.about.is_empty(), "{}", e.title);
        for b in &e.builds {
            assert!(b.parts.iter().all(|p| p.sha.len() == 64 && p.size > 0) && best_quant_is_known(&b.quant), "{} {}", e.title, b.quant);
            let p = b.profile.as_ref().unwrap();
            let sum = (p.dense + p.experts + p.input) as f64;
            assert!(p.layers > 10 && p.kv + p.kv_window > 0 && sum > b.size as f64 * 0.85 && sum < b.size as f64 * 1.45, "{} {}: {sum} и {}", e.title, b.quant, b.size);
        }
    }
}

/// Сервер, который умеет продолжать и обрывается на полпути.
fn files(data: Vec<u8>, cut: Option<usize>) -> (String, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/f.gguf", l.local_addr().unwrap());
    let hits: Arc<AtomicUsize> = Default::default();
    let h = hits.clone();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let n = h.fetch_add(1, Ordering::SeqCst);
            let (mut from, mut r) = (0, BufReader::new(s.try_clone().unwrap()));
            loop {
                let mut x = String::new();
                if r.read_line(&mut x).unwrap_or(0) < 3 {
                    break;
                }
                if let Some(v) = x.to_lowercase().strip_prefix("range: bytes=") {
                    from = v.trim().trim_end_matches('-').parse().unwrap();
                }
            }
            let body = &data[from..];
            let _ = write!(s, "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", if from > 0 { "206 Partial Content" } else { "200 OK" }, body.len());
            let _ = s.write_all(if n == 0 { &body[..cut.unwrap_or(body.len()).min(body.len())] } else { body });
        }
    });
    (url, hits)
}
fn sha(d: &[u8]) -> String {
    Sha256::digest(d).iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn download_resumes_and_checks() {
    let dir = tempfile::tempdir().unwrap();
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let to = dir.path().join("папка/модель.gguf");
    let (url, hits) = files(data.clone(), Some(1_200_000));
    assert!(fetch(&url, &to, data.len() as u64, &sha(&data), &|_, _| {}, &|| false).is_ok());
    assert!(std::fs::read(&to).unwrap() == data && hits.load(Ordering::SeqCst) == 2 && !part(&to).exists());
    // Остановка сохраняет скачанное.
    let to = dir.path().join("б.gguf");
    let (url, _) = files(data.clone(), None);
    let seen = std::cell::Cell::new(0);
    let r = fetch(&url, &to, data.len() as u64, &sha(&data), &|g, _| seen.set(g), &|| seen.get() > 0);
    assert!(matches!(r, Err(Stop::Paused)) && std::fs::metadata(part(&to)).unwrap().len() > 0 && !to.exists());
    // Испорченный файл не остаётся.
    let to = dir.path().join("в.gguf");
    let (url, _) = files(data.clone(), None);
    assert!(matches!(fetch(&url, &to, data.len() as u64, &"0".repeat(64), &|_, _| {}, &|| false), Err(Stop::Failed(_))));
    assert!(!to.exists() && !part(&to).exists());
    let huge = fetch(&url, &dir.path().join("г.gguf"), 1 << 60, "", &|_, _| {}, &|| false);
    assert!(matches!(huge, Err(Stop::Failed(e)) if e.contains("мало места")));
}

/// Самый маленький настоящий GGUF: два слоя внимания.
fn tiny(arch: &str) -> Vec<u8> {
    let mut b: Vec<u8> = b"GGUF".to_vec();
    let s = |b: &mut Vec<u8>, t: &str| { b.extend((t.len() as u64).to_le_bytes()); b.extend(t.as_bytes()) };
    let tensors = ["token_embd.weight", "blk.0.attn_k.weight", "blk.1.attn_k.weight", "blk.1.ffn_down_exps.weight"];
    b.extend(3u32.to_le_bytes());
    b.extend((tensors.len() as u64).to_le_bytes());
    b.extend(6u64.to_le_bytes());
    s(&mut b, "general.architecture"); b.extend(8u32.to_le_bytes()); s(&mut b, arch);
    for (k, v) in [("block_count", 2u32), ("embedding_length", 64), ("context_length", 4096), ("attention.head_count", 4), ("attention.head_count_kv", 2)] {
        s(&mut b, &format!("{arch}.{k}")); b.extend(4u32.to_le_bytes()); b.extend(v.to_le_bytes());
    }
    for (i, t) in tensors.iter().enumerate() {
        s(&mut b, t); b.extend(1u32.to_le_bytes()); b.extend(256u64.to_le_bytes()); b.extend(0u32.to_le_bytes()); b.extend((i as u64 * 1024).to_le_bytes());
    }
    b.resize(b.len().div_ceil(32) * 32 + 4096, 0);
    b
}

#[test]
fn library_finds_only_models() {
    let dir = tempfile::tempdir().unwrap();
    let put = |p: &str, d: &[u8]| { let p = dir.path().join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, d).unwrap() };
    put("models/глубоко/Моя модель.gguf", &tiny("llama"));
    put("big/x-00001-of-00002.gguf", &tiny("llama"));
    put("big/x-00002-of-00002.gguf", &tiny("llama"));
    put("mmproj-F16.gguf", &tiny("clip"));
    put("скачивается.gguf.part", b"GGUF");
    put("битый.gguf", b"GGUF\x03\0\0\0");
    let lib = Library::new(dir.path());
    let l = lib.scan(&[dir.path().into()]);
    let names: Vec<&str> = l.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["x", "битый", "Моя модель"]);
    assert!(l[1].error.contains("не читается") && l[0].size == l[2].size * 2);
    let p = &l[2].profile;
    assert_eq!((p.layers, p.kv, p.dense, p.experts, p.input), (2, 2 * 2 * 32 * 2, 1024 * 3, 1024, 1024), "{p:?}");
    std::fs::remove_file(dir.path().join("битый.gguf")).unwrap();
    assert_eq!(Library::new(dir.path()).scan(&[dir.path().into()]).len(), 2);
}

#[test]
fn settings_of_the_python_version_survive() {
    let dir = tempfile::tempdir().unwrap();
    let old = "\u{feff}# мой файл\nname = \"Кира\"\n\n[model]\nurl = \"http://127.0.0.1:8080/v1\"  # старый адрес\nhard = \"think\"\nlight = \"on\"\nlight_dir = 'X:\\Strata\\Models'\n\n[voice]\nmicrophone = \"Focusrite, Windows WASAPI\"\nspeed = 1\n";
    std::fs::write(dir.path().join("settings.toml"), old).unwrap();
    let c = config::load(dir.path()).unwrap();
    assert!(c.name == "Кира" && c.url.is_empty() && c.light == "on" && c.light_dir == "X:\\Strata\\Models" && c.speed == 1.0 && c.context == 16_384 && c.orb == "top" && c.orb_size == "m" && c.orb_at.is_none());
    assert!(kira_core::speech::same_mic(&c.microphone, "Focusrite"));
    config::save(dir.path(), "model", "context", 32_768i64).unwrap();
    config::save(dir.path(), "ui", "theme", "dark").unwrap();
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("# мой файл") && text.contains("# старый адрес"));
    let c = config::load(dir.path()).unwrap();
    assert!(c.context == 32_768 && c.theme == "dark" && c.name == "Кира");
    // кружок: место запоминается, неизвестный вид не ломает запуск
    config::save(dir.path(), "ui", "orb", "auto").unwrap();
    config::save(dir.path(), "ui", "orb_size", "огромный").unwrap();
    config::save(dir.path(), "ui", "orb_at", toml_edit::Value::Array([-300i64, 40].into_iter().collect())).unwrap();
    let c = config::load(dir.path()).unwrap();
    assert!(c.orb == "auto" && c.orb_size == "m" && c.orb_at == Some((-300, 40)));
    // окошко с ответом: перетащили — место переживает перезапуск, испорченное не мешает
    assert!(c.caption_at == "top" && c.caption_spot.is_none());
    config::save(dir.path(), "ui", "caption_at", "own").unwrap();
    config::save(dir.path(), "ui", "caption_spot", toml_edit::Value::Array([-640i64, 300, 400].into_iter().collect())).unwrap();
    let c = config::load(dir.path()).unwrap();
    assert!(c.caption_at == "own" && c.caption_spot == Some((-640, 300, 400)));
    config::save(dir.path(), "ui", "caption_spot", toml_edit::Value::Array([5i64].into_iter().collect())).unwrap();
    assert!(config::load(dir.path()).unwrap().caption_spot.is_none());
    std::fs::write(dir.path().join("settings.toml"), "[model]\nurl = \"https://example.com/v1\"\n").unwrap();
    assert!(config::load(dir.path()).unwrap_err().contains("allow_remote"));
    std::fs::write(dir.path().join("settings.toml"), "[model]\nurl = \"http://127.0.0.1@evil.com/v1\"\n").unwrap();
    assert!(config::load(dir.path()).is_err(), "имя перед @ — не адрес");
}
