//! Все облачные подключения Киры ходят через дверь. Запрет — и до серверов не доходит ничего; что дошло, видит сторона, где они были бы.
//! Один тест на файл: дверь в программе одна.
#![cfg(unix)]
use kira_core::cloud::{Cloud, ALL, OWN};
use kira_core::guard::policy::{Family, Net, Rules};
use kira_core::guard::state::State;
use kira_core::guard::tunnel::{Dial, Tunnel};
use kira_core::guard::{install, permit, way};
use kira_core::helper::Helper;
use kira_core::llm::{msg, Llm};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn plain(_: &str, b: &[u8]) -> Result<Vec<u8>, String> {
    Ok(b.to_vec())
}

#[test]
fn every_cloud_connection_uses_the_door() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_path_buf();
    // Вместо интернета — запись: какое подключение и к какому серверу пришло бы.
    let came = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let c = came.clone();
    let dial: Dial = Arc::new(move |conn, host, port, _, _| {
        assert_eq!(port, 443);
        c.lock().unwrap().push((conn.into(), host.into()));
        Err(std::io::ErrorKind::ConnectionRefused.into())
    });
    let every: Vec<String> = ALL.iter().map(|p| p.id).chain(["claude-plan", "chatgpt", "models"]).map(String::from).collect();
    let state = State::new(Rules { on: true, blocked: vec!["RU".into()], ..Default::default() });
    let door = Tunnel::start(state.clone(), dial).unwrap();
    door.follow();
    assert!(way("openai").is_none() && permit("openai").is_ok(), "без двери отдельные части работают как прежде");
    install(Some(door));

    // Подставной Claude Code пишет, каким путём ему велено ходить.
    let exe = d.join("claude-fake");
    std::fs::write(&exe, format!("#!/bin/bash\nenv | grep -i proxy | sort > {0}/env; [ \"$1\" = auth ] && echo '{{\"loggedIn\":true,\"authMethod\":\"claude.ai\"}}'\nexec curl -s -m 5 https://api.anthropic.com/v1/messages\n", d.display())).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("NO_PROXY", "*");
    let hosts = |id: &str| came.lock().unwrap().iter().filter(|x| x.0 == id).map(|x| x.1.clone()).collect::<Vec<_>>();

    // Каждое подключение пробует всё, что умеет.
    let go = |round: &str| {
        let home = d.join(round);
        std::fs::create_dir_all(&home).unwrap();
        let cloud = Cloud::open(&home, plain, plain);
        let mut said = vec![];
        for p in ALL.iter().filter(|p| p.id != "claude") {
            let url = if p.id == OWN { "https://models.example.com/v1" } else { p.url };
            let l = Llm::cloud(p.id, p.name, url.into(), "key-0123456789".into(), "m".into()).calm(0.05);
            said.push(l.stream(&[msg("user", "Привет")], false, 0).and_then(|s| s.collect::<Result<String, _>>()).unwrap_err().text());
            said.push(cloud.connect(p.id, url, "key-0123456789", "").unwrap_err());
        }
        said.push(kira_core::llm::claude("https://api.anthropic.com/v1/messages", "k", "claude-opus-5-6", &[msg("user", "x")]).err().unwrap().text());
        // Вход в ChatGPT на диске есть, но устарел: надо и обновить его, и спросить о моделях.
        std::fs::write(home.join("chatgpt.bin"), r#"{"host":"urn:uuid:1","client":"oaiapp_1","refresh":"rt","access":"at","until":1}"#).unwrap();
        let x = kira_core::chatgpt::ChatGpt::new(&home, plain, plain);
        x.look();
        x.logout();
        // Программы Claude нет: скачивается.
        std::env::set_var("HOME", &home);
        std::env::set_var("PATH", "/usr/bin:/bin");
        std::env::remove_var("KIRA_CLAUDE");
        let h = Helper::new(&home, plain, plain);
        h.login();
        let end = Instant::now() + Duration::from_secs(20);
        while h.seen().why.is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        said.push(h.seen().why);
        // Программа есть: и вопрос о входе, и просьба.
        std::env::set_var("KIRA_CLAUDE", &exe);
        Helper::new(&home, plain, plain).look();
        std::thread::sleep(Duration::from_millis(300));
        // Служебное: скачивание моделей и каталог.
        said.push(kira_core::download::fetch("https://huggingface.co/x/y.gguf", &home.join("y"), 10, "", &|_, _| {}, &|| came.lock().unwrap().iter().any(|x| x.0 == "models")).unwrap_err().text());
        said
    };

    state.check().unwrap().finish(Net::Known { v4: Family::In("RU".into()), v6: Family::Absent });
    let said = go("ru");
    assert_eq!(*came.lock().unwrap(), vec![], "при запрете до серверов что-то дошло");
    assert!(said.iter().all(|t| t.contains("приостановлено защитой подключений") && t.contains("Россия")), "{said:#?}");
    // Программа Claude получила путь через дверь и никаких исключений.
    let env = std::fs::read_to_string(d.join("env")).unwrap();
    assert!(env.contains("HTTPS_PROXY=http://claude-plan:") && env.contains("@127.0.0.1:") && !env.to_lowercase().contains("no_proxy"), "{env}");

    state.changed();
    state.check().unwrap().finish(Net::Known { v4: Family::In("DE".into()), v6: Family::Absent });
    let said = go("de");
    assert!(!said.iter().any(|t| t.contains("защитой")), "{said:#?}");
    std::thread::sleep(Duration::from_millis(300));
    for p in ALL.iter().filter(|p| p.id != OWN && p.id != "claude") {
        let want = reqwest::Url::parse(p.url).unwrap().host_str().unwrap().to_string();
        let h = hosts(p.id);
        assert!(h.len() >= 2 && h.iter().all(|x| *x == want), "{}: {h:?}", p.id);
    }
    assert!(hosts("own").contains(&"models.example.com".into()) && hosts("claude") == ["api.anthropic.com"]);
    assert!(hosts("chatgpt").contains(&"auth.openai.com".into()), "{:?}", hosts("chatgpt"));
    let h = hosts("claude-plan");
    assert!(h.contains(&"downloads.claude.ai".into()) && h.contains(&"api.anthropic.com".into()), "{h:?}");
    let seen: std::collections::HashSet<String> = came.lock().unwrap().iter().map(|x| x.0.clone()).collect();
    assert_eq!(seen, every.into_iter().collect(), "каждое подключение из списка проверено");

    // Сервер на 127.0.0.1, а модель у него облачная: полностью локальный режим её не пускает, каким бы путём ни просили.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let posts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n = posts.clone();
    std::thread::spawn(move || for mut s in l.incoming().flatten() {
        use std::io::{Read, Write};
        let mut b = [0; 8192];
        let k = s.read(&mut b).unwrap_or(0);
        if b[..k].starts_with(b"POST") { n.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }
        let t = r#"{"data":[{"id":"gpt-oss:120b-cloud"}]}"#;
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{t}", t.len());
    });
    let far = Llm::new(&kira_core::config::Config { url: format!("http://127.0.0.1:{port}/v1"), ..kira_core::config::load(&d).unwrap() });
    assert!(far.name().unwrap() == "gpt-oss:120b-cloud" && !far.near("gpt-oss:120b-cloud"));
    state.set_rules(|r| r.mode = kira_core::guard::policy::Mode::LocalOnly);
    let e = far.stream(&[msg("user", "секрет")], false, 0).err().unwrap().text();
    assert!(e.contains("локальный режим"), "{e}");
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 0, "просьба ушла облачной модели через Ollama");
    state.set_rules(|r| (r.on, r.mode) = (false, Default::default()));
    let _ = far.stream(&[msg("user", "привет")], false, 0);
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 1);
}
