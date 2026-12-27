//! ChatGPT по подписке: вместо OpenAI — сервер на этом компьютере, который ведёт себя по описанию developers.openai.com/siwc.
//! Ключ passport.der сделан только для этой проверки.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine as _};
use kira_core::chatgpt::PRE;
use kira_core::cli::{Cli, How};
use kira_core::llm::{msg, Trouble};
use ring::signature::{RsaKeyPair, RsaPublicKeyComponents, RSA_PKCS1_SHA256};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Form = HashMap<String, String>;
fn form(q: &str) -> Form {
    reqwest::Url::parse(&format!("http://x/?{q}")).unwrap().query_pairs().into_owned().collect()
}

#[derive(Default)]
struct Rules {
    /// человек вошёл, но подписку не разрешил
    stingy: bool,
    /// пропуск подписан чужим ключом, просрочен, от другого входа
    forged: &'static str,
    /// пропуска живут столько секунд
    life: i64,
    /// обновить пропуск нельзя: от программы отказались в настройках ChatGPT
    revoked: bool,
    offline: bool,
    refuse_models: Option<(u16, &'static str)>,
    no_fast: bool,
    /// обмен кода идёт столько миллисекунд
    slow: u64,
    /// отзыв пропуска не удаётся
    deaf: bool,
    sub: &'static str,
}
struct Fake {
    url: String,
    key: RsaKeyPair,
    rules: Mutex<Rules>,
    /// код -> просьба о входе
    codes: Mutex<HashMap<String, Form>>,
    /// действующие пропуска
    access: Mutex<String>,
    refresh: Mutex<String>,
    log: Mutex<Vec<(String, Form)>>,
    bodies: Mutex<Vec<Value>>,
    n: Mutex<u64>,
}
impl Fake {
    fn start() -> Arc<Fake> {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let f = Arc::new(Fake { url, key: RsaKeyPair::from_der(include_bytes!("passport.der")).unwrap(), rules: Mutex::new(Rules { life: 3600, sub: "человек", ..Default::default() }), codes: Default::default(), access: Default::default(), refresh: Default::default(), log: Default::default(), bodies: Default::default(), n: Mutex::new(0) });
        let me = f.clone();
        std::thread::spawn(move || for s in l.incoming().flatten() {
            let me = me.clone();
            std::thread::spawn(move || me.serve(s));
        });
        f
    }
    fn next(&self) -> u64 {
        let mut n = self.n.lock().unwrap();
        *n += 1;
        *n
    }
    fn passport(&self, client: &str, nonce: &str) -> String {
        let r = self.rules.lock().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let head = B64.encode(json!({"alg": "RS256", "kid": "k1"}).to_string());
        let body = B64.encode(json!({"iss": self.url, "aud": if r.forged == "кому" { "другая программа" } else { client }, "sub": r.sub, "email": "me@example.com", "nonce": if r.forged == "вход" { "чужой" } else { nonce }, "exp": if r.forged == "срок" { now - 3600 } else { now + 3600 }}).to_string());
        let mut sign = vec![0; self.key.public().modulus_len()];
        self.key.sign(&RSA_PKCS1_SHA256, &ring::rand::SystemRandom::new(), format!("{head}.{body}").as_bytes(), &mut sign).unwrap();
        if r.forged == "подпись" {
            sign[9] ^= 1;
        }
        format!("{head}.{body}.{}", B64.encode(sign))
    }
    fn tokens(&self) -> Value {
        let n = self.next();
        *self.access.lock().unwrap() = format!("at-{n}");
        *self.refresh.lock().unwrap() = format!("rt-{n}");
        json!({"access_token": *self.access.lock().unwrap(), "refresh_token": *self.refresh.lock().unwrap(), "token_type": "Bearer", "expires_in": self.rules.lock().unwrap().life})
    }
    fn count(&self, path: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|l| l.0 == path).count()
    }
    fn last(&self, path: &str) -> Form {
        self.log.lock().unwrap().iter().rfind(|l| l.0 == path).map(|l| l.1.clone()).unwrap_or_default()
    }
    fn serve(&self, s: TcpStream) {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut first = String::new();
        r.read_line(&mut first).unwrap_or(0);
        let (mut len, mut bearer) = (0, String::new());
        loop {
            let mut h = String::new();
            if r.read_line(&mut h).unwrap_or(0) <= 2 {
                break;
            }
            let low = h.to_lowercase();
            if let Some(v) = low.strip_prefix("content-length:") {
                len = v.trim().parse().unwrap();
            }
            if low.starts_with("authorization:") {
                bearer = h[14..].trim().trim_start_matches("Bearer ").into();
            }
        }
        let mut body = vec![0; len];
        r.read_exact(&mut body).unwrap_or(());
        let body = String::from_utf8(body).unwrap();
        let full = first.split(' ').nth(1).unwrap_or("/").to_string();
        let (path, query) = full.split_once('?').unwrap_or((&full, ""));
        let f = if first.starts_with("POST") && !path.starts_with("/v1") { form(&body) } else { form(query) };
        self.log.lock().unwrap().push((path.into(), f.clone()));
        let mut s = s;
        let mut say = |code: u16, v: Value| {
            let b = v.to_string();
            let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
        };
        if self.rules.lock().unwrap().offline {
            return; // связь оборвалась
        }
        let g = |k: &str| f.get(k).cloned().unwrap_or_default();
        match path {
            "/.well-known/jwks.json" => {
                let p = RsaPublicKeyComponents::<Vec<u8>>::from(self.key.public());
                say(200, json!({"keys": [{"kid": "k1", "kty": "RSA", "alg": "RS256", "n": B64.encode(p.n), "e": B64.encode(p.e)}]}))
            }
            "/api/accounts/oauth/token" if g("grant_type") == "authorization_code" => {
                let Some(q) = self.codes.lock().unwrap().remove(&g("code")) else { return say(400, json!({"error": "invalid_grant"})) };
                assert_eq!(B64.encode(Sha256::digest(g("code_verifier"))), q["code_challenge"], "код обменял не тот, кто просил");
                assert_eq!((g("redirect_uri"), g("resource")), (q["redirect_uri"].clone(), "https://api.openai.com/v1".into()));
                assert!(g("client_id").starts_with("oaiapp_"));
                let slow = self.rules.lock().unwrap().slow;
                std::thread::sleep(Duration::from_millis(slow));
                let mut v = self.tokens();
                v["id_token"] = json!(self.passport(&g("client_id"), &q["nonce"]));
                v["scope"] = json!(if self.rules.lock().unwrap().stingy { "openid profile email" } else { &q["scope"] });
                say(200, v)
            }
            "/api/accounts/oauth/token" => {
                if self.rules.lock().unwrap().revoked || g("refresh_token") != *self.refresh.lock().unwrap() {
                    return say(400, json!({"error": "invalid_grant"}));
                }
                std::thread::sleep(Duration::from_millis(150));
                say(200, self.tokens())
            }
            "/api/accounts/oauth/revoke" => say(if self.rules.lock().unwrap().deaf { 400 } else { 200 }, json!({})),
            _ if bearer != *self.access.lock().unwrap() => say(401, json!({"detail": "no"})),
            "/v1/models" => {
                if let Some((c, b)) = self.rules.lock().unwrap().refuse_models {
                    return say(c, serde_json::from_str(b).unwrap());
                }
                let m = |id: &str, name: &str, efforts: &[&str], fast: bool, see: &str| json!({"slug": id, "display_name": name, "visibility": see, "supported_reasoning_levels": efforts.iter().map(|e| json!({"effort": e})).collect::<Vec<_>>(), "service_tiers": if fast { json!([{"id": "priority", "name": "Fast"}]) } else { json!([]) }, "support_verbosity": fast, "default_verbosity": "low"});
                say(200, json!({"models": [m("gpt-6-astra", "GPT-6-Astra", &["low", "medium", "high"], true, "list"), m("gpt-6-luna", "", &["low"], false, "list"), m("secret", "X", &[], false, "hide")]}))
            }
            "/v1/responses" => {
                let v: Value = serde_json::from_str(&body).unwrap();
                self.bodies.lock().unwrap().push(v.clone());
                assert!(v["store"] == false && v["stream"] == true && v["input"].is_array(), "{v}");
                for no in ["max_output_tokens", "temperature", "metadata", "previous_response_id", "user", "top_p"] {
                    assert!(v.get(no).is_none(), "{no} эта дорога не принимает");
                }
                let text = v["input"][0]["content"].as_array().unwrap().last().unwrap()["text"].as_str().unwrap().to_string();
                let bad = |c: &str, p: &str| json!({"error": {"code": c, "param": p, "message": "x"}});
                if v["service_tier"] == "priority" && self.rules.lock().unwrap().no_fast {
                    return say(400, bad("subscription_sharing_unsupported_capability", "service_tier"));
                }
                if text.contains("лимит сразу") {
                    return say(429, bad("subscription_sharing_usage_limit_exceeded", ""));
                }
                if text.contains("рано") && self.count("/v1/responses") % 2 == 1 {
                    return say(503, bad("subscription_sharing_usage_unavailable", ""));
                }
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
                let mut ev = |v: Value| write!(s, "event: {}\ndata: {v}\n\n", v["type"].as_str().unwrap()).and_then(|_| s.flush()).is_ok();
                ev(json!({"type": "response.created"}));
                ev(json!({"type": "response.output_item.added", "item": {"type": "reasoning", "id": "r"}}));
                let done = json!({"type": "response.completed", "response": {"output": [{"type": "message", "id": "a", "content": [{"type": "output_text", "text": "всё сразу"}]}], "usage": {"input_tokens": 900, "input_tokens_details": {"cached_tokens": 800}, "output_tokens": 12}}});
                if text.contains("лимит посреди") {
                    ev(json!({"type": "response.failed", "response": {"error": {"code": "subscription_sharing_usage_limit_exceeded", "message": "x"}}}));
                } else if text.contains("обрыв") {
                    ev(json!({"type": "response.output_text.delta", "item_id": "a", "delta": "нача"}));
                } else if text.contains("висит") {
                    while ev(json!({"type": "response.in_progress"})) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    self.log.lock().unwrap().push(("брошен".into(), Form::new()));
                } else if text.contains("целиком") {
                    ev(done);
                } else {
                    ev(json!({"type": "response.output_item.added", "item": {"type": "message", "id": "k", "phase": "commentary"}}));
                    ev(json!({"type": "response.output_text.delta", "item_id": "k", "delta": "думаю вслух"}));
                    ev(json!({"type": "response.output_item.added", "item": {"type": "message", "id": "a"}}));
                    for t in ["done \"Во", "семь.\""] {
                        ev(json!({"type": "response.output_text.delta", "item_id": "a", "delta": t}));
                    }
                    ev(done);
                }
            }
            _ => say(404, json!({"error": "нет такого"})),
        }
    }
    /// Человек в браузере: открыл страницу и согласился. Возвращает, что увидел.
    fn agree(&self, page: &str) -> String {
        let q = form(page.split_once('?').unwrap().1);
        let code = format!("c{}", self.next());
        self.codes.lock().unwrap().insert(code.clone(), q.clone());
        let id = if q["client_id"] == "dynamic_agent_client" { format!("&client_id=oaiapp_{}", self.next()) } else { String::new() };
        get(&format!("{}?code={code}&state={}{id}", q["redirect_uri"], q["state"]))
    }
}
fn get(url: &str) -> String {
    reqwest::blocking::Client::builder().no_proxy().build().unwrap().get(url).send().and_then(|r| r.text()).unwrap_or_default()
}

fn shut(_: &str, b: &[u8]) -> Result<Vec<u8>, String> {
    Ok(b.iter().map(|x| x ^ 0x5a).collect())
}

#[test]
fn chatgpt_needs_only_a_browser() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fake::start();
    // Один тест на файл: переменные окружения никто больше не читает.
    std::env::set_var("KIRA_CHATGPT", &f.url);
    let open = || Arc::new(Cli::new(dir.path(), shut, shut));
    let cli = open();
    let x = cli.chatgpt.clone();
    let model = |m: &str| format!("{PRE}{m}");
    let ask = |t: &str| -> Result<String, Trouble> { cli.stream(&[msg("system", "правила"), msg("user", t)], &model("gpt-6-luna"), "low")?.collect() };
    let fails = |t: &str, why: &str| match ask(t) {
        Err(Trouble::Off(e)) => assert!(e.contains(why), "{t}: {e}"),
        x => panic!("{t}: {x:?}"),
    };
    let settled = |want: &str| {
        let end = Instant::now() + Duration::from_secs(10);
        while (x.seen().waiting || x.seen().state != want) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!((x.seen().state, x.seen().waiting), (want, false), "{}", x.seen().why);
    };

    // Не вошёл: так и сказано, просьба никуда не ушла.
    assert!(x.due() && !cli.have(&model("gpt-6-luna")));
    fails("Сколько планет?", "не вошла в ваш ChatGPT");
    assert_eq!(f.log.lock().unwrap().len(), 0);

    // Первый вход: своего имени у программы ещё нет.
    let page = x.login().unwrap();
    let q = form(page.split_once('?').unwrap().1);
    assert!(page.starts_with(&format!("{}/api/accounts/authorize?", f.url)) && x.seen().waiting && x.seen().url == page);
    assert_eq!((q["client_id"].as_str(), q["agent_name_hint"].as_str(), q["code_challenge_method"].as_str(), q["resource"].as_str()), ("dynamic_agent_client", "Kira", "S256", "https://api.openai.com/v1"));
    assert!(q["ext_agent_host_id"].starts_with("urn:uuid:") && q["redirect_uri"].starts_with("http://127.0.0.1:") && q["redirect_uri"].ends_with("/auth/callback") && q["scope"].contains("chatgpt.tokens.use.direct"));
    // Чужая страница стучится без нашего слова: не слушаем и ждём дальше.
    assert!(get(&format!("{}?code=x&state=wrong&client_id=oaiapp_evil", q["redirect_uri"])).contains("Здесь ничего нет"));
    assert!(get(&q["redirect_uri"].replace("/auth/callback", "/")).contains("Здесь ничего нет") && x.seen().waiting);
    assert_eq!(f.count("/api/accounts/oauth/token"), 0);
    // Человек отказался.
    assert!(get(&format!("{}?error=access_denied&state={}", q["redirect_uri"], q["state"])).contains("Вход отменён"));
    while x.seen().waiting {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(x.seen().why.contains("не дали доступ") && !x.signed());

    // Пропуск с чужой подписью, не нам, просроченный или от другого входа не годится.
    for bad in ["подпись", "кому", "срок", "вход"] {
        f.rules.lock().unwrap().forged = bad;
        assert!(f.agree(&x.login().unwrap()).contains("Войти не получилось"), "{bad}");
        assert!(!x.signed(), "{bad}");
    }
    f.rules.lock().unwrap().forged = "";
    // Вошёл, но пользоваться подпиской не разрешил: об этом разрешении спросим снова.
    f.rules.lock().unwrap().stingy = true;
    f.agree(&x.login().unwrap());
    while x.seen().waiting {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(x.seen().why.contains("не разрешили Кире пользоваться подпиской") && !x.signed(), "{}", x.seen().why);
    f.rules.lock().unwrap().stingy = false;
    let page = x.login().unwrap();
    let q = form(page.split_once('?').unwrap().1);
    assert!(q["prompt"] == "consent" && q["client_id"].starts_with("oaiapp_") && !q.contains_key("agent_name_hint"));

    assert!(f.agree(&page).contains("Готово"));
    settled("in");
    let seen = x.seen();
    assert_eq!((seen.who.as_str(), seen.url.as_str(), seen.why.as_str()), ("me@example.com", "", ""));
    assert_eq!(seen.models.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect::<Vec<_>>(), [("gpt-6-astra", "GPT-6-Astra"), ("gpt-6-luna", "GPT-6-Luna")]);
    // На диске вход зашифрован.
    let raw = std::fs::read(dir.path().join("chatgpt.bin")).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("rt-") && String::from_utf8(shut("", &raw).unwrap()).unwrap().contains("rt-"));
    // Окну и журналу пропуска не показываем.
    assert!(!serde_json::to_string(&seen).unwrap().contains("at-"));

    assert_eq!(ask("Сколько планет?").unwrap(), "done \"Восемь.\"");
    let b = f.bodies.lock().unwrap().last().unwrap().clone();
    assert_eq!((b["model"].as_str(), b["instructions"].as_str(), b["reasoning"]["effort"].as_str(), b.get("service_tier"), b.get("text")), (Some("gpt-6-luna"), Some("правила"), Some("low"), None, None));
    assert_eq!(ask("целиком").unwrap(), "всё сразу");

    // Снимок и разговор из нескольких сообщений.
    let mut m = msg("user", "Что на снимке?");
    m.image = Some("data:image/jpeg;base64,QUJD".into());
    let _: String = cli.stream(&[msg("user", "Привет"), msg("assistant", "Здравствуйте"), m], &model("gpt-6-luna"), "low").unwrap().map(|p| p.unwrap()).collect();
    let b = f.bodies.lock().unwrap().last().unwrap()["input"][0]["content"].clone();
    assert!(b[0] == json!({"type": "input_image", "image_url": "data:image/jpeg;base64,QUJD"}) && b[1]["text"].as_str().unwrap().contains("Собеседник: Привет") && b[1]["text"].as_str().unwrap().contains("Ты: Здравствуйте"), "{b}");

    // Усилие и Fast — свои у каждой просьбы. Чего модель не умеет, не просим.
    let sent = |m: &str, effort: &str, fast: bool| -> (Value, Value) {
        let _: String = cli.stream(&[msg("user", "x")], &model(m), How { effort: effort.into(), fast }).unwrap().map(|p| p.unwrap()).collect();
        let b = f.bodies.lock().unwrap().last().unwrap().clone();
        (b["reasoning"]["effort"].clone(), b["service_tier"].clone())
    };
    assert_eq!(sent("gpt-6-astra", "high", true), (json!("high"), json!("priority")));
    assert_eq!(sent("gpt-6-astra", "medium", false), (json!("medium"), Value::Null));
    assert_eq!(sent("gpt-6-astra", "ultra", false), (json!("medium"), Value::Null));
    assert_eq!(sent("gpt-6-luna", "high", true), (Value::Null, Value::Null));
    assert_eq!((x.best().as_deref(), x.at_least(&model("gpt-6-astra"), "medium", "high").as_str(), x.at_least(&model("gpt-6-luna"), "low", "high").as_str()), (Some("gpt-6-astra"), "high", "low"));
    // Fast по этой подписке не приняли: ответ всё равно пришёл, и больше его не просим.
    f.rules.lock().unwrap().no_fast = true;
    let n = f.count("/v1/responses");
    assert_eq!(sent("gpt-6-astra", "high", true).1, Value::Null);
    assert_eq!(sent("gpt-6-astra", "high", true).1, Value::Null);
    assert_eq!(f.count("/v1/responses"), n + 3);

    // Пропуск отозвали раньше срока: берём новый, человек ничего не заметил.
    let n = f.count("/api/accounts/oauth/token");
    *f.access.lock().unwrap() = "другой".into();
    assert_eq!(ask("Сколько планет?").unwrap(), "done \"Восемь.\"");
    assert_eq!(f.count("/api/accounts/oauth/token"), n + 1);
    assert_eq!(f.last("/api/accounts/oauth/token")["grant_type"], "refresh_token");
    // Пропуск вот-вот кончится, а просят сразу несколько: обменять его можно только один раз.
    f.rules.lock().unwrap().life = 100;
    *f.access.lock().unwrap() = "другой".into();
    ask("Раз").unwrap();
    f.rules.lock().unwrap().life = 3600;
    let n = f.count("/api/accounts/oauth/token");
    std::thread::scope(|s| for _ in 0..4 {
        s.spawn(|| assert_eq!(ask("Сколько планет?").unwrap(), "done \"Восемь.\""));
    });
    assert_eq!(f.count("/api/accounts/oauth/token"), n + 1);
    // Открыли программу заново: вход на месте.
    drop(cli.clone());
    let again = open();
    assert!(again.chatgpt.signed() && again.chatgpt.look().state == "in");

    // Связь.
    f.rules.lock().unwrap().offline = true;
    fails("Без сети", "Нет связи с ChatGPT");
    let seen = x.look();
    assert!(seen.state.is_empty() && seen.why.contains("список моделей не пришёл") && seen.models.len() == 2 && !x.due() && x.signed(), "вход от пропавшей связи не теряется");
    f.rules.lock().unwrap().offline = false;
    assert_eq!(x.look().state, "in");
    fails("обрыв", "прервалась посреди ответа");
    if f.count("/v1/responses") % 2 == 1 {
        ask("для чёта").unwrap();
    }
    assert_eq!(ask("рано").unwrap(), "done \"Восемь.\"", "занят на секунду — подождали сами");

    // «Стоп» обрывает ответ, и связь закрывается: лимит дальше не тратится.
    let (c2, began) = (cli.clone(), Instant::now());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        c2.cut();
    });
    assert_eq!(ask("висит").unwrap(), "");
    assert!(began.elapsed() < Duration::from_secs(3));
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(f.count("брошен"), 1);

    // Предел: виден в окне, а с первым же ответом забывается.
    for t in ["лимит сразу", "лимит посреди"] {
        fails(t, "Лимит подписки ChatGPT исчерпан");
        assert!(cli.spent(&model("gpt-6-luna")) && !cli.spent("claude-haiku-5-5"));
        ask("Сколько планет?").unwrap();
        assert!(!cli.spent(&model("gpt-6-luna")));
    }

    // План не годится.
    f.rules.lock().unwrap().refuse_models = Some((403, r#"{"error":{"code":"subscription_sharing_user_not_eligible"}}"#));
    let seen = x.look();
    assert!(seen.state == "out" && seen.why.contains("Plus и Pro"));
    f.rules.lock().unwrap().refuse_models = None;
    assert_eq!(x.look().state, "in");

    // От программы отказались в настройках ChatGPT: просим войти, имя программы остаётся прежним.
    f.rules.lock().unwrap().revoked = true;
    *f.access.lock().unwrap() = "другой".into();
    fails("Сколько планет?", "Вход в ChatGPT устарел");
    assert!(x.seen().state == "out" && !x.signed());
    f.rules.lock().unwrap().revoked = false;
    let was = q["client_id"].clone();
    let page = x.login().unwrap();
    assert_eq!(form(page.split_once('?').unwrap().1)["client_id"], was);
    // Под этим именем вошёл другой человек: чужой вход не подменяем, а в следующий раз знакомимся заново.
    f.rules.lock().unwrap().sub = "другой человек";
    f.agree(&page);
    while x.seen().waiting {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(x.seen().why.contains("другой аккаунт"));
    let page = x.login().unwrap();
    assert_eq!(form(page.split_once('?').unwrap().1)["client_id"], "dynamic_agent_client");
    assert_eq!(form(page.split_once('?').unwrap().1)["ext_agent_host_id"], q["ext_agent_host_id"], "компьютер тот же");
    f.agree(&page);
    settled("in");

    // Два входа подряд: действует последний.
    let (first, second) = (x.login().unwrap(), x.login().unwrap());
    assert!(!f.agree(&first).contains("Готово"));
    assert!(f.agree(&second).contains("Готово"));
    settled("in");
    // Отменил: страница больше не действует, прежний вход цел.
    let page = x.login().unwrap();
    x.stop_login();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!f.agree(&page).contains("Готово") && x.signed() && x.seen().url.is_empty());

    // Отменил один раз — имя программы прежнее: лишние «Kira» в настройках ChatGPT не нужны.
    let name = |p: &str| form(p.split_once('?').unwrap().1)["client_id"].clone();
    let page = x.login().unwrap();
    assert!(name(&page).starts_with("oaiapp_"));
    assert!(!serde_json::to_string(&x.seen()).unwrap().contains("authorize") && x.seen().page, "адрес входа с пропуском в окно не уходит");
    // Отменил, пока шёл обмен кода: вход не сохраняется, и после перезапуска его тоже нет.
    let before = std::fs::read(dir.path().join("chatgpt.bin")).unwrap();
    f.rules.lock().unwrap().slow = 500;
    std::thread::scope(|s| {
        let t = s.spawn(|| f.agree(&page));
        std::thread::sleep(Duration::from_millis(250));
        x.stop_login();
        assert!(!t.join().unwrap().contains("Готово"));
    });
    f.rules.lock().unwrap().slow = 0;
    assert_eq!(std::fs::read(dir.path().join("chatgpt.bin")).unwrap(), before);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(f.last("/api/accounts/oauth/revoke")["token"], *f.refresh.lock().unwrap(), "выданный отменённому входу пропуск отозван");
    // Дважды подряд со страницы никто не вернулся: пробуем познакомиться заново, иначе человек застрял бы.
    for _ in 0..2 {
        x.login().unwrap();
        x.stop_login();
    }
    assert_eq!(name(&x.login().unwrap()), "dynamic_agent_client");
    x.stop_login();

    // Вышел: пропуск отозван, на диске его нет.
    let left = serde_json::from_slice::<Value>(&shut("", &before).unwrap()).unwrap()["refresh"].as_str().unwrap().to_string();
    x.logout();
    assert!(!x.signed() && x.seen().state == "out" && x.seen().models.is_empty());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(f.last("/api/accounts/oauth/revoke")["token"], left);
    let raw = shut("", &std::fs::read(dir.path().join("chatgpt.bin")).unwrap()).unwrap();
    assert!(!String::from_utf8(raw).unwrap().contains("rt-"));
    fails("Сколько планет?", "не вошла в ваш ChatGPT");
    // ChatGPT отзыв не подтвердил: человек об этом узнаёт.
    f.agree(&x.login().unwrap());
    settled("in");
    f.rules.lock().unwrap().deaf = true;
    x.logout();
    let end = Instant::now() + Duration::from_secs(15);
    while x.seen().why.is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(x.seen().why.contains("не подтвердил") && !x.signed(), "{}", x.seen().why);
}
