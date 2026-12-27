//! Замечания пользователей от 24.12.2026: поставщики моделей и файлы из Ollama.
use kira_core::cloud::{address, provider, why, Cloud, ALL};
use kira_core::gguf::header;
use kira_core::llm::{msg, Llm};
use kira_core::repair::{copy_of, repair};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

fn same(_: &str, b: &[u8]) -> Result<Vec<u8>, String> {
    Ok(b.iter().map(|x| x ^ 0x5a).collect())
}

#[test]
fn keys_go_only_to_safe_addresses() {
    assert_eq!(address(" https://api.example.com/v1/ ").unwrap(), "https://api.example.com/v1");
    assert_eq!(address("https://api.example.com/v1/chat/completions").unwrap(), "https://api.example.com/v1");
    for ok in ["http://127.0.0.1:1234/v1", "http://localhost:11434/v1", "http://192.168.1.20:8000/v1", "http://10.0.0.5/v1"] {
        assert!(address(ok).is_ok(), "{ok}");
    }
    for bad in ["http://api.example.com/v1", "api.example.com", "", "ftp://x/v1", "https://user@evil.com/v1", "http://8.8.8.8/v1", "http://127.0.0.1.evil.com/v1"] {
        assert!(address(bad).is_err(), "{bad}");
    }
    assert!(ALL.iter().filter(|p| !p.url.is_empty()).all(|p| address(p.url).as_deref() == Ok(p.url)));
    assert!(provider("openai").is_some() && provider("нет").is_none());
}

#[test]
fn refusals_are_explained() {
    assert!(why(401, "{}", "OpenAI").contains("не принял ключ"));
    assert!(why(400, r#"[{"error":{"message":"Please pass a valid API key"}}]"#, "Google Gemini").contains("не принял ключ"));
    assert!(why(400, r#"{"code":"invalid-argument","error":"Incorrect API key provided."}"#, "xAI Grok").contains("не принял ключ"));
    assert!(why(429, r#"{"error":{"message":"You exceeded your current quota"}}"#, "OpenAI").contains("деньги"));
    assert!(why(402, "{}", "DeepSeek").contains("деньги"));
    assert!(why(503, "нет", "Groq").contains("не отвечает"));
}

/// Поставщик из двадцати строк: запоминает запросы, не понимает reasoning_effort и max_completion_tokens.
fn server() -> (u16, Arc<Mutex<Vec<(String, Value)>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let seen: Arc<Mutex<Vec<(String, Value)>>> = Default::default();
    let s2 = seen.clone();
    std::thread::spawn(move || for s in l.incoming().flatten() {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let (mut first, mut len, mut key) = (String::new(), 0, String::new());
        r.read_line(&mut first).unwrap();
        loop {
            let mut h = String::new();
            if r.read_line(&mut h).unwrap_or(0) < 3 { break; }
            let low = h.to_lowercase();
            if let Some(n) = low.strip_prefix("content-length:") { len = n.trim().parse().unwrap(); }
            if low.starts_with("authorization:") { key = h[14..].trim().into(); }
        }
        let mut b = vec![0; len];
        r.read_exact(&mut b).unwrap();
        let v: Value = serde_json::from_slice(&b).unwrap_or_default();
        s2.lock().unwrap().push((key.clone(), v.clone()));
        let mut s = s;
        let mut send = |code: u16, t: String| drop(write!(s, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{t}", t.len()));
        if key != "Bearer good-key-123456" { send(401, json!({"error": {"message": "bad"}}).to_string()) }
        else if first.starts_with("GET") { send(200, json!({"data": [{"id": "b"}, {"id": "a"}, {"id": "text-embedding"}]}).to_string()) }
        else if !v["reasoning_effort"].is_null() { send(400, json!({"error": {"message": "Unrecognized argument: reasoning_effort"}}).to_string()) }
        else if !v["max_completion_tokens"].is_null() { send(422, json!({"error": {"message": "extra field max_completion_tokens"}}).to_string()) }
        else if v["max_tokens"].as_u64().is_some_and(|n| n > 8192) { send(400, json!({"error": {"message": "max_tokens must be at most 8192"}}).to_string()) }
        else if v["messages"][0]["content"].is_array() { send(400, json!({"error": {"message": "unknown variant image_url"}}).to_string()) }
        else { send(200, format!("data: {}\n\ndata: [DONE]\n\n", json!({"choices": [{"delta": {"content": "Привет"}}]}))) }
    });
    (port, seen)
}

#[test]
fn a_provider_is_connected_used_and_forgotten() {
    let (port, seen) = server();
    let dir = tempfile::tempdir().unwrap();
    let c = Cloud::open(dir.path(), same, same);
    let url = format!("http://127.0.0.1:{port}/v1");
    assert!(c.connect("own", &url, "wrong-key-123456", "").unwrap_err().contains("не принял ключ"));
    assert!(c.all().is_empty() && !dir.path().join("key-own.bin").exists(), "негодный ключ не сохраняется");
    let l = c.connect("own", &url, "good-key-123456", "").unwrap();
    assert_eq!(l.models, ["a", "b"]);
    for f in std::fs::read_dir(dir.path()).unwrap().flatten() {
        assert!(!String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).contains("good-key"), "ключ открытым текстом в {:?}", f.file_name());
    }
    assert!(!c.show(false).to_string().contains("good-key"));
    c.pick("own", "b").unwrap();
    assert!(c.pick("own", "нет такой").is_err());
    // Программу перезапустили: всё на месте.
    let c = Cloud::open(dir.path(), same, same);
    let (llm, name) = c.llm("own").unwrap();
    assert_eq!(name, "Свой сервер: b");
    let say = || llm.stream(&[msg("user", "привет")], false, 0).unwrap().map(|p| p.unwrap()).collect::<String>();
    let n = seen.lock().unwrap().len();
    assert_eq!(say(), "Привет");
    assert_eq!(seen.lock().unwrap().len() - n, 3, "два отказа и ответ");
    assert_eq!(say(), "Привет");
    let all = seen.lock().unwrap();
    assert_eq!(all.len() - n, 4, "чего сервер не понял, второй раз не посылаем");
    assert_eq!((&all.last().unwrap().1["model"], &all.last().unwrap().1["max_tokens"]), (&json!("b"), &json!(4000)));
    drop(all);
    // Долгое размышление: предел больше, чем умеет модель, — отвечает всё равно.
    let deep: String = llm.stream(&[msg("user", "подумай")], true, 0).unwrap().map(|p| p.unwrap()).collect();
    assert_eq!(deep, "Привет");
    assert_eq!(seen.lock().unwrap().last().unwrap().1["max_tokens"], 8192, "берём предел из ошибки");
    assert_eq!(say(), "Привет");
    assert_eq!(seen.lock().unwrap().last().unwrap().1["max_tokens"], 4000, "у обычных ответов предел остался");
    let mut pic = msg("user", "что тут?");
    pic.image = Some("data:image/jpeg;base64,AA".into());
    let refused = llm.stream(&[pic], false, 0).unwrap().find_map(Result::err).expect("отказ");
    assert!(refused.text().contains("не понимает картинки"));
    assert!(c.forget("own/../../x").is_err());
    c.forget("own").unwrap();
    assert!(c.all().is_empty() && !dir.path().join("key-own.bin").exists() && c.llm("own").is_err());
}

fn text(o: &mut Vec<u8>, s: &str) {
    o.extend((s.len() as u64).to_le_bytes());
    o.extend(s.as_bytes());
}
/// Маленький файл, устроенный как у Ollama: три части вместо четырёх, нули в головах, зрение и предсказание внутри.
fn ollama() -> Vec<u8> {
    let mut o = b"GGUF".to_vec();
    o.extend(3u32.to_le_bytes());
    let blocks: [(&str, u64); 6] = [("blk.0.ssm_dt", 5), ("blk.1.attn_k.weight", 16), ("mtp.fc.weight", 9), ("output.weight", 40), ("token_embd.weight", 33), ("v.blk.0.attn_k.weight", 64)];
    o.extend((blocks.len() as u64).to_le_bytes());
    o.extend(5u64.to_le_bytes());
    text(&mut o, "general.architecture"); o.extend(8u32.to_le_bytes()); text(&mut o, "qwen35");
    let nums = |o: &mut Vec<u8>, k: &str, v: &[u32]| { text(o, k); o.extend(9u32.to_le_bytes()); o.extend(5u32.to_le_bytes()); o.extend((v.len() as u64).to_le_bytes()); v.iter().for_each(|x| o.extend(x.to_le_bytes())) };
    nums(&mut o, "qwen35.rope.dimension_sections", &[11, 11, 10]);
    nums(&mut o, "qwen35.attention.head_count_kv", &[0, 4]);
    text(&mut o, "qwen35.vision.block_count"); o.extend(4u32.to_le_bytes()); o.extend(27u32.to_le_bytes());
    text(&mut o, "qwen35.block_count"); o.extend(4u32.to_le_bytes()); o.extend(2u32.to_le_bytes());
    let mut at = 0u64;
    for (n, size) in blocks {
        text(&mut o, n);
        o.extend(1u32.to_le_bytes());
        o.extend(size.to_le_bytes());
        o.extend(24u32.to_le_bytes()); // по байту на число
        o.extend(at.to_le_bytes());
        at += size.div_ceil(32) * 32;
    }
    o.resize(o.len().div_ceil(32) * 32, 0);
    for (i, (_, size)) in blocks.iter().enumerate() {
        let from = o.len();
        o.extend(vec![i as u8 + 1; *size as usize]);
        o.resize(from + size.div_ceil(32) as usize * 32, 0);
    }
    o
}

#[test]
fn ollama_file_becomes_a_usual_one() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("модель-Q4_K_M.gguf");
    let raw = ollama();
    std::fs::write(&from, &raw).unwrap();
    let h = header(&raw[..], raw.len() as u64).unwrap();
    let p = h.profile(&[]);
    assert!(p.foreign && p.params == 5 + 16 + 40 + 33, "зрение в размер модели не входит: {p:?}");
    let to = copy_of(&from);
    let last = Mutex::new((0, 0));
    repair(&from, &to, &|a, b| *last.lock().unwrap() = (a, b), &|| false).unwrap();
    assert_eq!(std::fs::read(&from).unwrap(), raw, "исходный файл не тронут");
    let new = std::fs::read(&to).unwrap();
    let h = header(&new[..], new.len() as u64).unwrap();
    let names: Vec<&str> = h.tensors.iter().map(|t| t.0.as_str()).collect();
    assert_eq!(names, ["blk.0.ssm_dt.bias", "blk.1.attn_k.weight", "output.weight", "token_embd.weight"]);
    assert!(!h.profile(&[]).foreign);
    assert_eq!(h.meta["qwen35.rope.dimension_sections"], kira_core::gguf::Val::Nums(vec![11.0, 11.0, 10.0, 0.0]));
    assert_eq!(h.meta["qwen35.attention.head_count_kv"], kira_core::gguf::Val::Num(4.0));
    assert!(!h.meta.contains_key("qwen35.vision.block_count"));
    // Содержимое блоков — те же байты, на своих местах.
    let body = new.len() - (32 + 32 + 64 + 64);
    assert!(new[body..body + 5] == [1; 5] && new[body + 32..body + 48] == [2; 16] && new[body + 64..body + 104] == [4; 40] && new[body + 128..body + 161] == [5; 33]);
    // Отменили — половины файла не остаётся.
    std::fs::remove_file(&to).unwrap();
    assert!(repair(&from, &to, &|_, _| {}, &|| true).is_err());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn free_models_missing_from_the_list_are_offered() {
    // Снимок окна 25.12: Z.ai присылает glm-4.5 … glm-5.4, а бесплатных в списке нет.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("providers.json"), json!([{"id": "zai", "url": "https://api.z.ai/api/paas/v4", "model": "glm-5.4", "models": ["glm-4.5", "glm-5.4"]}, {"id": "groq", "url": "https://api.groq.com/openai/v1", "model": "a", "models": ["a"]}]).to_string()).unwrap();
    let c = Cloud::open(dir.path(), same, same);
    let l = c.link("zai").unwrap();
    assert_eq!(l.models, ["glm-4.5", "glm-4.5-flash", "glm-4.6v-flash", "glm-4.7-flash", "glm-5.4"]);
    assert_eq!(l.model, "glm-5.4", "выбор человека не меняется");
    assert_eq!(c.link("groq").unwrap().models, ["a"]);
    c.pick("zai", "glm-4.7-flash").unwrap();
    assert_eq!(Cloud::open(dir.path(), same, same).link("zai").unwrap().model, "glm-4.7-flash");
}

/// Поставщик, который отвечает кусками с паузами: (сколько ждать, что прислать). Адрес с api.z.ai/ — как у Z.ai.
fn slow(plan: Vec<(u16, Vec<(u64, String)>)>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/api.z.ai/v4", l.local_addr().unwrap().port());
    let seen: Arc<Mutex<Vec<Value>>> = Default::default();
    let s2 = seen.clone();
    std::thread::spawn(move || for (s, (code, parts)) in l.incoming().flatten().zip(plan) {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut len = 0;
        loop {
            let mut h = String::new();
            if r.read_line(&mut h).unwrap_or(0) < 3 { break; }
            if let Some(n) = h.to_lowercase().strip_prefix("content-length:") { len = n.trim().parse().unwrap(); }
        }
        let mut b = vec![0; len];
        r.read_exact(&mut b).unwrap();
        s2.lock().unwrap().push(serde_json::from_slice(&b).unwrap());
        std::thread::spawn(move || {
            let mut s = s;
            let _ = write!(s, "HTTP/1.1 {code} X\r\nRetry-After: 1\r\nConnection: close\r\n\r\n");
            for (ms, t) in parts {
                std::thread::sleep(std::time::Duration::from_millis(ms));
                if s.write_all(t.as_bytes()).is_err() { return; }
            }
        });
    });
    (url, seen)
}
fn part(delta: Value) -> String {
    format!("data: {}\n\n", json!({"choices": [{"delta": delta}]}))
}
fn talk(url: &str, model: &str, think: bool) -> Result<String, String> {
    let l = Llm::cloud("zai", "Z.ai GLM", url.into(), "k".into(), model.into()).calm(0.05);
    let mut all = String::new();
    for p in l.stream(&[msg("user", "привет")], think, 0).map_err(|e| e.text())? {
        all += &p.map_err(|e| e.text())?;
    }
    Ok(all)
}

/// Владелец 25.12: бесплатные модели Z.ai не отвечали. Размышление у них включено само, выключает его только поле thinking.
#[test]
fn glm_answers_at_once_and_says_why_when_it_cannot() {
    let end = || "data: [DONE]\n\n".to_string();
    let good = || (200, vec![(0, part(json!({"content": "Привет"}))), (0, end())]);
    let (url, seen) = slow(vec![good(), good(), good(), good()]);
    assert_eq!(talk(&url, "glm-4.7-flash", false).unwrap(), "Привет");
    talk(&url, "glm-4.7-flash", true).unwrap();
    talk(&url, "glm-5.4", false).unwrap();
    let s = seen.lock().unwrap().clone();
    assert_eq!((&s[0]["thinking"]["type"], &s[1]["thinking"]["type"]), (&json!("disabled"), &json!("enabled")));
    assert!(s[0]["max_tokens"].is_u64() && ["max_completion_tokens", "stream_options", "reasoning_effort"].iter().all(|k| s[0][k].is_null()), "лишние поля Z.ai отвергает, не называя их: {}", s[0]);
    assert!(s[2]["thinking"].is_null() && s[2]["reasoning_effort"] == "low", "у новых размышление не выключается: {}", s[2]);
    // Остальных поставщиков это не касается.
    let (port, other) = server();
    let _ = Llm::cloud("own", "X", format!("http://127.0.0.1:{port}/v1"), "good-key-123456".into(), "a".into()).stream(&[msg("user", "x")], false, 0).unwrap().count();
    assert!(other.lock().unwrap().iter().all(|r| r.1["thinking"].is_null()));

    let think = |ms: u64| (ms, part(json!({"reasoning_content": "хм…"})));
    // Молчит; только размышляет; замолчал посреди слова; прислал пустоту; ошибка посреди ответа.
    let (url, _) = slow(vec![
        (200, vec![(5000, end())]), (200, (0..100).map(|_| think(100)).collect()), (200, vec![(0, part(json!({"content": "Нач"}))), (5000, end())]), (200, vec![think(0), (0, end())]),
        (200, vec![(0, format!("data: {}\n\n", json!({"error": {"code": "1305", "message": "The service may be temporarily overloaded"}})))]),
        (200, vec![think(0), (0, format!("data: {}\n\n", json!({"choices": [{"delta": {}, "finish_reason": "length"}]}))), (0, end())]),
    ]);
    for (n, want) in ["не отвечает уже", "слишком долго размышляет", "замолчал посреди", "пустой ответ", "ответил ошибкой", "на размышления"].iter().enumerate() {
        let began = std::time::Instant::now();
        let e = talk(&url, "glm-4.7-flash", false).unwrap_err();
        println!("{:.1} с: {e}", began.elapsed().as_secs_f64());
        assert!(e.contains(want), "{n}: {e}");
        assert!(began.elapsed().as_secs_f64() < 4.5, "{n}: ждали слишком долго");
    }
}

/// Пока модель размышляет, просьбу можно остановить: пустые куски приходят всё время.
#[test]
fn waiting_for_a_cloud_model_can_be_stopped() {
    let (url, _) = slow(vec![(200, vec![(20_000, "data: [DONE]\n\n".into())])]);
    let l = Llm::cloud("zai", "Z.ai GLM", url, "k".into(), "glm-4.7-flash".into());
    let began = std::time::Instant::now();
    let n = l.stream(&[msg("user", "x")], false, 0).unwrap().take(5).filter(|p| p.as_deref() == Ok("")).count();
    assert!(n == 5 && began.elapsed().as_secs_f64() < 2.0);
}

/// Бесплатную модель выбираем не на веру: первую ответившую, иначе занятую, а если таких нет — никакую.
#[test]
fn a_free_model_is_chosen_only_if_it_answers() {
    use kira_core::cloud::free;
    let zai = provider("zai").unwrap();
    let said = |code: u16, t: &str| (code, vec![(0, t.to_string())]);
    let none = || said(400, r#"{"error":{"code":"1211","message":"Unknown Model, please check the model code."}}"#);
    let busy = || said(429, r#"{"error":{"code":"1305","message":"The service may be temporarily overloaded, please try again later"}}"#);
    let paid = || said(429, r#"{"error":{"code":"1113","message":"Insufficient balance or no resource package. Please recharge."}}"#);
    let good = || said(200, "{}");
    for (plan, want) in [(vec![good()], Some("glm-4.7-flash")), (vec![none(), good()], Some("glm-4.5-flash")), (vec![busy(), good()], Some("glm-4.5-flash")), (vec![none(), busy(), paid()], Some("glm-4.5-flash")), (vec![none(), paid(), none()], None)] {
        let (url, seen) = slow(plan);
        assert_eq!(free(zai, "zai", &url, "k").as_deref(), want);
        assert!(seen.lock().unwrap().iter().all(|b| b["thinking"]["type"] == "disabled"));
    }
}

/// Просьбу отменили, пока поставщик просил подождать: второй запрос не уходит.
#[test]
fn a_cancelled_request_is_not_repeated() {
    let ok = (200, vec![(0, "data: [DONE]\n\n".to_string())]);
    let (url, seen) = slow(vec![(429, vec![(0, r#"{"error":{"message":"Rate limit reached: requests per minute"}}"#.into())]), ok]);
    let l = Llm::cloud("zai", "Z.ai GLM", url, "k".into(), "glm-4.7-flash".into());
    assert_eq!(l.stream(&[msg("user", "x")], false, 0).unwrap().take(2).count(), 2);
    std::thread::sleep(std::time::Duration::from_millis(2500));
    assert_eq!(seen.lock().unwrap().len(), 1);
}

/// OpenRouter, пока модель занята, шлёт служебные строки. Отменённый запрос не должен висеть, пока они идут.
#[test]
fn a_cancelled_request_ends_among_service_lines() {
    let (url, _) = slow(vec![(200, (0..80).map(|_| (100, ": OPENROUTER PROCESSING\n\n".to_string())).collect())]);
    let l = Llm::cloud("openrouter", "OpenRouter", url, "k".into(), "service-lines".into());
    let state = || kira_core::requests::look().0.into_iter().find(|r| r.model == "service-lines").map(|r| r.state);
    let mut s = l.stream(&[msg("user", "x")], false, 0).unwrap();
    assert_eq!(s.by_ref().take(3).filter(|p| p.is_ok()).count(), 3);
    assert_eq!(state(), Some("reading"));
    drop(s);
    std::thread::sleep(std::time::Duration::from_millis(700));
    assert_eq!(state(), Some("stopped"));
}

/// Минутный предел Groq — не кончившиеся деньги: подождать и повторить. Суточный повторять незачем.
#[test]
fn a_short_limit_is_waited_out() {
    use kira_core::cloud::spent;
    let minute = r#"{"error":{"message":"Rate limit reached for model `x` on tokens per minute (TPM): Limit 8000, Used 7000. Please try again in 1.6s. Need more tokens? Upgrade to Dev Tier today at https://console.groq.com/settings/billing"}}"#;
    assert!(!spent(minute) && why(429, minute, "Groq").contains("подождать"), "{}", why(429, minute, "Groq"));
    for day in [r#"{"error":{"message":"Rate limit reached on tokens per day (TPD): Limit 200000. Please try again in 7m"}}"#, r#"{"error":{"code":"1113","message":"Insufficient balance or no resource package. Please recharge."}}"#] {
        assert!(spent(day) && why(429, day, "X").contains("лимит"), "{day}");
    }
    assert!(why(429, r#"{"error":{"code":"1305","message":"The service may be temporarily overloaded, please try again later"}}"#, "Z.ai GLM").contains("перегружен"));
    let ok = (200, vec![(0, part(json!({"content": "Да"}))), (0, "data: [DONE]\n\n".into())]);
    let (url, seen) = slow(vec![(429, vec![(0, minute.into())]), ok]);
    assert_eq!(talk(&url, "glm-4.7-flash", false).unwrap(), "Да");
    assert_eq!(seen.lock().unwrap().len(), 2);
}

/// Владелец: плашка с текстом мешала вверху. Она ниже заголовков и вкладок, а внизу не закрывает панель задач.
#[test]
fn the_caption_stands_clear_of_the_edges() {
    use kira_core::window::caption_y;
    assert_eq!(caption_y("top", 1040.0, 80.0).round(), 135.0);
    assert!(caption_y("top", 700.0, 80.0) >= 72.0 && caption_y("top", 2100.0, 80.0) <= 170.0);
    assert_eq!(caption_y("bottom", 1040.0, 80.0).round(), 825.0);
    assert!(caption_y("top", 100.0, 90.0) <= 10.0 && caption_y("bottom", 100.0, 90.0) >= 0.0, "маленький экран");
}

/// Из «Помощи» открываются только известные страницы.
#[test]
fn help_opens_only_known_pages() {
    use kira_core::cloud::page;
    for p in ALL.iter().filter(|p| p.id != "own") {
        assert_eq!(page(p.id), Some(format!("https://{}", p.site)));
    }
    assert!(page("ollama").is_some() && page("own").is_none() && page("evil.com").is_none() && page("").is_none());
}
