//! Вход в Claude: программа скачивается сама, руками ставить нечего. Вместо сайта Anthropic — сервер на этом компьютере.
#![cfg(all(unix, feature = "claude-token"))]
use kira_core::helper::Helper;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FAKE: &str = r#"#!/bin/bash
D=$FAKE_DIR; echo "$@" >> $D/args; env | grep -E "^(ANTHROPIC|CLAUDE)" >> $D/env
case "$1 $2" in
  "auth status") [ -e $D/odd ] && { cat $D/odd; exit 1; }; [ -e $D/in ] && echo '{"loggedIn": true, "authMethod": "claude.ai", "subscriptionType": "max"}' || { echo '{"loggedIn": false}'; exit 1; };;
  "auth login") echo "Opening browser to sign in…"; echo "If the browser didn't open, visit:"; echo "https://claude.ai/oauth/authorize?x=1"; for i in $(seq 100); do [ -e $D/agree ] && { touch $D/in; exit 0; }; [ -e $D/refuse ] && exit 1; sleep 0.1; done;;
  "-p --input-format") read -r l; echo "${CLAUDE_CODE_OAUTH_TOKEN:-нет}" >> $D/tokens
    case "$CLAUDE_CODE_OAUTH_TOKEN" in *slow*) for i in 1 2 3 4 5 6 7 8 9 10; do sleep 0.1; done; echo дождалась >> $D/tokens;; esac
    case "$CLAUDE_CODE_OAUTH_TOKEN" in
      *good*) echo '{"type":"result","is_error":false,"result":"да"}';;
      *limit*) echo '{"type":"result","is_error":true,"api_error_status":429,"result":"x"}'; exit 1;;
      *) echo '{"type":"result","is_error":true,"api_error_status":401,"result":"Failed to authenticate. API Error: 401 OAuth access token is invalid."}'; exit 1;;
    esac;;
esac
"#;
fn shut(_: &str, b: &[u8]) -> Result<Vec<u8>, String> {
    Ok(b.iter().map(|x| x ^ 0x5a).collect())
}
/// Отдельная подпись PGP, как у выпусков Anthropic, но своим ключом.
fn sign(text: &[u8]) -> String {
    use base64::Engine as _;
    let key = ring::signature::RsaKeyPair::from_der(include_bytes!("passport.der")).unwrap();
    let covered = [4u8, 0, 1, 10, 0, 0];
    let mut all = text.to_vec();
    all.extend(covered);
    all.extend([4, 0xff, 0, 0, 0, 6]);
    let mut s = vec![0; key.public().modulus_len()];
    key.sign(&ring::signature::RSA_PKCS1_SHA512, &ring::rand::SystemRandom::new(), &all, &mut s).unwrap();
    let mut p = covered.to_vec();
    p.extend([0, 0, 0, 0]);
    p.extend(((s.len() * 8) as u16).to_be_bytes());
    p.extend(s);
    let mut b = vec![0x89];
    b.extend((p.len() as u16).to_be_bytes());
    b.extend(p);
    format!("-----BEGIN PGP SIGNATURE-----\n\n{}\n=AAAA\n-----END PGP SIGNATURE-----\n", base64::engine::general_purpose::STANDARD.encode(b))
}
fn sum(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn claude_is_brought_and_signed_in() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_path_buf();
    let (say, stop) = (Arc::new(Mutex::new((String::from("2.1.9"), 200u16, true))), Arc::new(Mutex::new(vec![])));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    std::env::set_var("KIRA_CLAUDE_HOST", format!("http://127.0.0.1:{}", l.local_addr().unwrap().port()));
    std::env::set_var("KIRA_CLAUDE_KEY", {
        use base64::Engine as _;
        let key = ring::signature::RsaKeyPair::from_der(include_bytes!("passport.der")).unwrap();
        base64::engine::general_purpose::STANDARD.encode(ring::signature::RsaPublicKeyComponents::<Vec<u8>>::from(key.public()).n)
    });
    let forged = Arc::new(std::sync::atomic::AtomicBool::new(false));
    std::env::set_var("FAKE_DIR", &d);
    std::env::set_var("HOME", &d);
    std::env::set_var("PATH", "/usr/bin:/bin");
    std::env::set_var("ANTHROPIC_API_KEY", "sk-secret");
    let (rules, log, fake) = (say.clone(), stop.clone(), forged.clone());
    std::thread::spawn(move || for mut s in l.incoming().flatten() {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut first = String::new();
        r.read_line(&mut first).unwrap_or(0);
        let mut h = String::new();
        while r.read_line(&mut h).is_ok_and(|n| n > 2) {
            h.clear();
        }
        let path = first.split(' ').nth(1).unwrap_or("").to_string();
        log.lock().unwrap().push(path.clone());
        let (v, code, honest) = rules.lock().unwrap().clone();
        let zip = zstd::encode_all(FAKE.as_bytes(), 3).unwrap();
        let every = |c: String, n: usize| {
            let all: serde_json::Map<String, serde_json::Value> = ["darwin-arm64", "darwin-x64", "linux-x64", "linux-arm64"].iter().map(|p| (p.to_string(), json!({"checksum": c, "size": n}))).collect();
            json!({"version": v, "platforms": all}).to_string().into_bytes()
        };
        let list = |name: &str| if name.ends_with("manifest.json") { every(if honest { sum(FAKE.as_bytes()) } else { "0".repeat(64) }, FAKE.len()) } else { every(sum(&zip), zip.len()) };
        let body = if let Some(of) = path.strip_suffix(".sig") { let mut t = list(of); if fake.load(std::sync::atomic::Ordering::SeqCst) { t[5] ^= 1; } sign(&t).into_bytes() } else if path == "/latest" { v.clone().into_bytes() } else if path.ends_with(".json") { list(&path) } else { zip.clone() };
        let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).and_then(|_| s.write_all(&body));
    });
    let read = |f: &str| std::fs::read_to_string(d.join(f)).unwrap_or_default();
    let h = Helper::new(&d, shut, shut);
    let wait = |ok: &dyn Fn() -> bool, what: &str| {
        let end = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < end, "{what}: {:?}", h.seen());
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    h.look();
    assert!(h.seen().state == "out" && !h.seen().have && !h.ready() && h.seen().why.is_empty());

    // Сайт не отдаёт программу в этой стране; скачалось не то: ничего не запускаем.
    say.lock().unwrap().1 = 403;
    h.login();
    wait(&|| !h.seen().why.is_empty(), "отказ");
    assert!(h.seen().why.contains("не работает в вашей стране") && h.seen().load.is_none());
    (say.lock().unwrap().1, say.lock().unwrap().2) = (200, false);
    h.login();
    wait(&|| h.seen().why.contains("контрольной суммой"), "подмена");
    assert!(!h.seen().have && read("args").is_empty());

    // Файл и сумма сходятся, а подписи Anthropic нет: такое не запускаем.
    say.lock().unwrap().2 = true;
    forged.store(true, std::sync::atomic::Ordering::SeqCst);
    h.login();
    wait(&|| h.seen().why.contains("Подпись Anthropic не сошлась"), "чужая подпись");
    assert!(!h.seen().have && read("args").is_empty());
    forged.store(false, std::sync::atomic::Ordering::SeqCst);

    // Обычный путь: скачалась, открыла страницу, человек вошёл.
    say.lock().unwrap().2 = true;
    h.login();
    wait(&|| h.seen().waiting && !h.seen().url.is_empty(), "страница входа");
    assert_eq!(h.seen().url, "https://claude.ai/oauth/authorize?x=1");
    assert!(d.join("claude-code/2.1.9/claude").is_file() && !d.join("claude-code/2.1.9/claude.zst").exists());
    std::fs::write(d.join("agree"), "").unwrap();
    wait(&|| h.seen().state == "in" && h.seen().plan == "max", "вход");
    assert!(h.ready() && !h.seen().waiting && h.seen().url.is_empty());
    assert_eq!(read("env"), "", "ключ из окружения списал бы деньги мимо подписки");

    // Непонятный ответ и вход по платному ключу — не подписка.
    for odd in ["", r#"{"loggedIn": true, "authMethod": "api_key"}"#] {
        assert!(h.have_own());
        std::fs::write(d.join("odd"), odd).unwrap();
        h.look();
        assert_eq!(h.seen().state, "out", "{odd}");
    }
    assert!(h.seen().why.contains("платному ключу"));
    std::fs::remove_file(d.join("odd")).unwrap();
    // Своя программа человека слишком старая: берём ту, что скачала Кира.
    let old = d.join("old-claude");
    std::fs::write(&old, "#!/bin/bash\nexit 1\n").unwrap();
    std::fs::set_permissions(&old, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::env::set_var("KIRA_CLAUDE", &old);
    let x = Helper::new(&d, shut, shut);
    assert_eq!(x.exe(), Some(old));
    x.look();
    x.look();
    assert!(x.exe().unwrap().ends_with("2.1.9/claude") && x.seen().state == "in");
    std::env::remove_var("KIRA_CLAUDE");
    h.look();
    assert_eq!(h.seen().state, "in");
    // Отказался или передумал.
    std::fs::remove_file(d.join("agree")).unwrap();
    std::fs::remove_file(d.join("in")).unwrap();
    h.lost();
    assert!(h.seen().why.contains("устарел") && !h.ready());
    h.login();
    wait(&|| h.seen().waiting, "второй вход");
    h.stop();
    std::thread::sleep(Duration::from_millis(400));
    assert!(!h.seen().waiting && h.seen().why.is_empty() && h.seen().state == "out");
    std::fs::write(d.join("refuse"), "").unwrap();
    h.login();
    wait(&|| h.seen().why.contains("не получилось"), "отказ");

    // Долгий токен. Непохожее отвергается сразу, ключ API — с подсказкой, куда его вставить.
    std::fs::remove_file(d.join("refuse")).unwrap();
    assert!(h.use_token("привет").unwrap_err().contains("не похоже") && h.use_token(&format!("sk-ant-api03-{}", "a".repeat(60))).unwrap_err().contains("ключ API"));
    assert!(h.use_token("sk-ant-oat01-коротко").is_err() && !d.join("tokens").exists());
    let kept = d.join("claude-code/token.bin");
    let token = |w: &str| format!("sk-ant-oat01-{w}{}", "a".repeat(60));
    for (w, why) in [("bad", "не принял"), ("limit", "Лимит")] {
        h.use_token(&token(w)).unwrap();
        wait(&|| !h.seen().trying && h.seen().why.contains(why), w);
        assert!(!kept.exists() && !h.seen().token && !h.ready(), "непринятый токен не хранится");
    }
    // Скопирован из терминала, с переносом строки.
    let good = token("good");
    h.use_token(&format!("  {}\n{}\n", &good[..40], &good[40..])).unwrap();
    wait(&|| h.seen().state == "in", "токен принят");
    assert!(h.seen().token && h.ready() && h.seen().why.is_empty() && read("tokens").lines().last() == Some(&good));
    assert!(!String::from_utf8_lossy(&std::fs::read(&kept).unwrap()).contains("sk-ant") && !read("args").contains("sk-ant"), "на диске и в аргументах токена не видно");
    assert!(!format!("{:?}", h.seen()).contains("sk-ant"));
    // Неверный новый прежнего не портит; после перезапуска вход на месте.
    h.use_token(&token("bad")).unwrap();
    wait(&|| !h.seen().trying, "неверный поверх верного");
    let again = Helper::new(&d, shut, shut);
    again.look();
    assert!(h.ready() && again.ready() && again.seen().token);
    let mut c = std::process::Command::new("env");
    again.dress(&mut c, std::path::Path::new("/usr/bin/env"));
    assert!(String::from_utf8(c.output().unwrap().stdout).unwrap().contains(&format!("CLAUDE_CODE_OAUTH_TOKEN={good}")));
    // Токен отозвали: просим новый и сами себе не верим, пока он прежний.
    again.lost();
    again.look();
    assert!(!again.ready() && again.seen().why.contains("больше не действует"));
    // И после перезапуска он годным не кажется, а новый вставить можно.
    let third = Helper::new(&d, shut, shut);
    third.look();
    assert!(!third.ready() && third.seen().token && third.seen().why.contains("больше не действует"));
    third.use_token(&token("good2")).unwrap();
    wait(&|| third.ready() && !third.seen().trying, "новый вместо отвергнутого");
    assert!(Helper::new(&d, shut, shut).seen().why.is_empty());
    // «Отключить» во время проверки: токен не воскресает, программа проверки закрыта.
    let before = third.age();
    third.use_token(&token("slow-good")).unwrap();
    wait(&|| read("tokens").contains("slow-good"), "проверка началась");
    third.forget().unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!kept.exists() && !third.seen().token && !third.seen().trying && third.age() == before + 1 && !read("tokens").contains("дождалась"));
    // Отключили: на диске его нет, действует обычный вход.
    again.forget().unwrap();
    assert!(!kept.exists() && !again.seen().token && again.seen().state == "out");
    // Вход в браузере токен заменяет.
    h.use_token(&good).unwrap();
    wait(&|| kept.exists() && !h.seen().trying, "токен снова");
    std::fs::write(d.join("agree"), "").unwrap();
    h.login();
    wait(&|| h.seen().state == "in" && h.seen().plan == "max", "вход в браузере");
    assert!(!kept.exists() && !h.seen().token);

    // Раз в неделю — новая версия; старая убирается при следующем запуске.
    let n = stop.lock().unwrap().len();
    h.tend();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(stop.lock().unwrap().len(), n, "неделя ещё не прошла");
    say.lock().unwrap().0 = "2.1.10".into();
    std::fs::write(d.join("claude-code/checked"), "1").unwrap();
    h.tend();
    wait(&|| h.exe().is_some_and(|e| e.ends_with("2.1.10/claude")), "новая версия");
    Helper::new(&d, shut, shut).tend();
    assert!(!d.join("claude-code/2.1.9").exists() && d.join("claude-code/2.1.10/claude").is_file());
}

/// С настоящего сайта Anthropic: cargo test --test helper -- --ignored. Скачивает больше ста мегабайт.
#[test]
#[ignore]
fn the_real_one_comes_and_runs() {
    let dir = tempfile::tempdir().unwrap();
    std::env::remove_var("KIRA_CLAUDE_HOST");
    std::env::remove_var("KIRA_CLAUDE_KEY");
    std::env::set_var("HOME", dir.path());
    std::env::set_var("PATH", "/usr/bin:/bin");
    let h = Helper::new(dir.path(), shut, shut);
    h.login();
    let (end, mut most) = (Instant::now() + Duration::from_secs(400), 0);
    while h.seen().url.is_empty() && Instant::now() < end {
        most = most.max(h.seen().load.unwrap_or(0));
        assert!(h.seen().why.is_empty(), "{:?}", h.seen());
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("скачано до {most}%, {:?}, страница {}", h.exe(), h.seen().url.split('?').next().unwrap());
    assert!(h.seen().waiting && h.seen().url.starts_with("https://claude"));
    h.stop();
    // Выдуманный токен отвергает настоящий сервер Claude, а не наша догадка.
    h.use_token(&format!("sk-ant-oat01-{}", "A".repeat(95))).unwrap();
    while h.seen().trying && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("выдуманный токен: {}", h.seen().why);
    assert!(h.seen().why.contains("не принял этот токен") && !h.seen().token);
}
