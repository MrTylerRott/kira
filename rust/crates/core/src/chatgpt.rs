//! ChatGPT по подписке: официальный «Вход через ChatGPT» (developers.openai.com/siwc). Ни программы Codex, ни ключа API не нужно.
//!
//! Вход идёт на странице OpenAI в браузере человека, ответ возвращается на 127.0.0.1. Дальше просьбы уходят прямо в OpenAI
//! (Responses API) и расходуют лимит подписки. Инструментов у модели нет: она только отвечает словами, а все действия
//! по-прежнему идут через защиту «Киры».

use crate::cli::{Halted, How, FIRST, THINK, USUAL, WHOLE};
use crate::cloud::Seal;
use crate::extras::store::now;
use crate::llm::{cloudy, off, Msg, Pieces, Speed, Trouble};
use crate::requests;
use crate::ru::cut;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine as _};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// Так модели подписки записаны в настройках: codex/gpt-6-luna. Приставка осталась от версии 1.4.0, где подписка шла через Codex.
pub const PRE: &str = "codex/";
pub const LOGIN: &str = "Кира не вошла в ваш ChatGPT. Откройте «Настройки», раздел «Модели по подписке», и нажмите «Войти».";
const OLD: &str = "Вход в ChatGPT устарел. Войдите ещё раз: «Настройки», раздел «Модели по подписке».";
const DENIED: &str = "Вы вошли, но не разрешили Кире пользоваться подпиской. Нажмите «Войти» ещё раз и оставьте это разрешение включённым.";
const PLAN: &str = "Этот план ChatGPT нельзя использовать в других программах. Подойдут Plus и Pro.";
const FULL: &str = "Лимит подписки ChatGPT исчерпан. Посмотреть и изменить его можно на странице chatgpt.com/settings/usage. Или выберите другую модель.";
const NO_NET: &str = "Нет связи с ChatGPT. Проверьте интернет.";
const NO_LIST: &str = "Нет связи с ChatGPT: список моделей не пришёл.";
const UNSURE: &str = "Вы вышли, но ChatGPT этого не подтвердил. Отключите Kira в настройках ChatGPT.";
const FAILED: &str = "Войти не получилось. Повторите.";

const AUTH: &str = "https://auth.openai.com";
const API: &str = "https://api.openai.com/v1";
/// С этим именем программа приходит в первый раз; своё ей выдают при входе.
const NEW_CLIENT: &str = "dynamic_agent_client";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
/// Разрешение расходовать подписку: человек может его и не дать.
const SHARE: &str = "chatgpt.tokens.use.direct";
/// Так быстрый ответ называется в протоколе.
const FAST: &str = "priority";
/// Модель, с которой начинают: быстрая и толковая. Нет её в подписке — первая в списке ChatGPT.
const BEST: &str = "gpt-6.2-sol";
/// Через сколько снова спрашивать о моделях, если список не пришёл.
const LATER: Duration = Duration::from_secs(300);
/// Сколько ждать, пока человек войдёт в браузере.
const PATIENCE: Duration = Duration::from_secs(900);

/// Модель с приставкой — это подписка ChatGPT.
pub fn mine(model: &str) -> Option<&str> {
    model.strip_prefix(PRE).filter(|m| !m.is_empty() && m.len() < 60 && m.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)))
}
/// gpt-6.3-astra -> GPT-6.3-Astra.
pub fn title(model: &str) -> String {
    let big = |w: &str| if w == "gpt" { "GPT".to_string() } else { let mut c = w.chars(); c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default() };
    model.trim_start_matches(PRE).split('-').map(big).collect::<Vec<_>>().join("-")
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// какие усилия она знает, от меньшего к большему
    pub efforts: Vec<String>,
    /// умеет ли отвечать быстрее за счёт лимита
    pub fast: bool,
    /// насколько многословна обычно; пусто — не настраивается
    #[serde(skip)]
    verbosity: String,
}

/// Что известно о подписке.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Seen {
    /// "" — ещё не спрашивали, out — не вошёл, in — вошёл
    pub state: &'static str,
    /// чей это аккаунт: почта из него
    pub who: String,
    pub models: Vec<Model>,
    /// человек сейчас входит в браузере
    pub waiting: bool,
    /// страница входа, пока ждём: браузер мог не открыться. В ней бывает пропуск с почтой, поэтому в окно она не уходит
    #[serde(skip)]
    pub url: String,
    /// есть ли страница, которую можно открыть ещё раз
    pub page: bool,
    pub why: String,
    /// последняя просьба упёрлась в предел подписки
    pub full: bool,
}

/// Вход на диске. Хранится зашифрованным, в журнал не попадает.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Account {
    /// имя этого компьютера для OpenAI: случайное, одно навсегда
    host: String,
    /// имя, выданное программе при первом входе
    client: String,
    sub: String,
    email: String,
    id_token: String,
    access: String,
    refresh: String,
    /// до какого времени годится access, секунды Unix
    until: i64,
}

/// Начатый вход.
struct Attempt {
    no: u64,
    gone: Arc<AtomicBool>,
}

pub struct ChatGpt {
    file: PathBuf,
    seal: Seal,
    auth: String,
    api: String,
    http: reqwest::blocking::Client,
    account: Mutex<Account>,
    seen: Mutex<Seen>,
    login: Mutex<Option<Attempt>>,
    tries: AtomicU64,
    /// сохранённое имя больше не годится: в следующий раз знакомимся заново. Просто так этого не делаем: в настройках ChatGPT
    /// копились бы лишние «Kira»
    anew: AtomicBool,
    /// сколько раз подряд со страницы входа никто не вернулся: возможно, ChatGPT показывает там ошибку о нашем имени
    silent: AtomicU64,
    /// отмена и сохранение входа друг за другом, а не вместе
    gate: Mutex<()>,
    /// OpenAI не принимает Fast по этой подписке
    slow: AtomicBool,
    /// когда снова спросить о моделях, если список не пришёл
    again: Mutex<Option<Instant>>,
    pub(crate) cuts: Arc<AtomicU64>,
    pub(crate) halted: Mutex<Halted>,
    /// вход выполнен, вышел, появились модели
    pub on_change: Mutex<Arc<dyn Fn() + Send + Sync>>,
    me: Weak<ChatGpt>,
}

fn secret() -> String {
    let mut b = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut b);
    B64.encode(b)
}
fn uuid() -> String {
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    (b[6], b[8]) = (b[6] & 0x0f | 0x40, b[8] & 0x3f | 0x80);
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// Ошибка просьбы словами.
fn why(status: u16, body: &str) -> Trouble {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    let e = if v["error"].is_object() { &v["error"] } else { &v };
    let code = e["code"].as_str().unwrap_or("");
    let said = e["message"].as_str().or(v["detail"].as_str()).unwrap_or("").trim();
    let low = said.to_lowercase();
    let text = match code {
        "subscription_sharing_usage_limit_exceeded" => FULL,
        "subscription_sharing_user_not_eligible" => PLAN,
        "subscription_sharing_invalid_user" => OLD,
        "context_length_exceeded" => "Для этой модели текст слишком длинный. Сократите его.",
        "model_not_found" => "Эта модель недоступна в вашей подписке ChatGPT. Выберите другую в настройках.",
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" | "server_error" | "server_is_overloaded" | "slow_down" => "ChatGPT перегружен. Повторите через минуту.",
        _ if status == 401 => OLD,
        _ if low.contains("model") && (low.contains("not supported") || low.contains("does not exist") || low.contains("not available")) => "Эта модель недоступна в вашей подписке ChatGPT. Выберите другую в настройках.",
        _ if status == 429 || status >= 500 => "ChatGPT перегружен. Повторите через минуту.",
        _ if status == 403 && said.is_empty() => "ChatGPT отказал в доступе. Возможно, он не работает в вашей стране.",
        _ if said.is_empty() => "ChatGPT не ответил. Повторите.",
        _ => return Trouble::Off(format!("ChatGPT ответил ошибкой: {}", cut(said, 160))),
    };
    Trouble::Off(text.into())
}

/// Проверить пропуск человека: подпись OpenAI, кому и до какого времени выдан.
fn verify(token: &str, keys: &Value, issuer: &str, client: &str, nonce: Option<&str>) -> Result<Value, String> {
    let part: Vec<&str> = token.split('.').collect();
    let [head, body, sign] = part[..] else { return Err("не похоже на пропуск".into()) };
    let open = |s: &str| B64.decode(s).map_err(|e| e.to_string());
    let read = |s: &str| open(s).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
    let (h, v) = (read(head)?, read(body)?);
    if h["alg"] != "RS256" {
        return Err(format!("незнакомая подпись {}", h["alg"]));
    }
    let k = keys["keys"].as_array().into_iter().flatten().find(|k| k["kid"] == h["kid"] && k["kty"] == "RSA").ok_or("нет такого ключа подписи")?;
    let (n, e) = (open(k["n"].as_str().unwrap_or(""))?, open(k["e"].as_str().unwrap_or(""))?);
    ring::signature::RsaPublicKeyComponents { n: &n, e: &e }
        .verify(&ring::signature::RSA_PKCS1_2048_8192_SHA256, format!("{head}.{body}").as_bytes(), &open(sign)?)
        .map_err(|_| "подпись не сошлась")?;
    let to_us = v["aud"] == client || v["aud"].as_array().is_some_and(|a| a.iter().any(|x| x == client));
    if v["iss"] != issuer || !to_us {
        return Err("выдан не нам".into());
    }
    if v["exp"].as_i64().is_none_or(|t| t < now() - 60) {
        return Err("просрочен".into());
    }
    if nonce.is_some_and(|n| v["nonce"] != n) {
        return Err("от другого входа".into());
    }
    if v["sub"].as_str().is_none_or(str::is_empty) {
        return Err("без имени".into());
    }
    Ok(v)
}

/// Просьба браузера к нам: только первая строка, остальное не нужно.
fn asked(s: &TcpStream) -> Option<String> {
    s.set_nonblocking(false).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut r = BufReader::new(s.take(32_768));
    let mut first = String::new();
    r.read_line(&mut first).ok()?;
    // Дочитываем заголовки: иначе браузер увидит обрыв связи вместо страницы.
    let mut line = String::new();
    while r.read_line(&mut line).is_ok_and(|n| n > 2) {
        line.clear();
    }
    first.strip_prefix("GET ")?.split(' ').next().map(String::from)
}
fn page(mut s: TcpStream, code: &str, ru: &str, en: &str) {
    let body = format!("<!doctype html><html lang=\"ru\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>Кира</title><style>body{{font:18px/1.5 system-ui,sans-serif;display:grid;place-items:center;min-height:90vh;margin:0;background:#f5f5f7;color:#1d1d1f;text-align:center}}p{{color:#6e6e73}}@media(prefers-color-scheme:dark){{body{{background:#1c1c1e;color:#f5f5f7}}}}</style><main><h1>{ru}</h1><p lang=\"en\">{en}</p></main></html>");
    let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = s.flush();
}

impl ChatGpt {
    pub fn new(home: &Path, seal: Seal, unseal: Seal) -> Arc<Self> {
        let file = home.join("chatgpt.bin");
        let account = std::fs::read(&file).ok().and_then(|b| unseal("chatgpt", &b).inspect_err(|e| log::warn!("вход в ChatGPT не прочитан: {e}")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // Проверки подставляют свой сервер. Чужой адрес сюда не поставить: ключ от подписки не должен уйти в сеть.
        let near = std::env::var("KIRA_CHATGPT").ok().filter(|u| u.starts_with("http://127.0.0.1:"));
        let (auth, api) = near.as_ref().map_or((AUTH.into(), API.into()), |u| (u.clone(), format!("{u}/v1")));
        Arc::new_cyclic(|me| ChatGpt {
            file, seal, auth, api, http: cloudy("chatgpt", if near.is_some() { "" } else { "https://chatgpt.com" }, THINK.as_secs() + 20), account: Mutex::new(account), seen: Default::default(), login: Default::default(), tries: Default::default(), anew: Default::default(), silent: Default::default(), gate: Default::default(), slow: Default::default(), again: Default::default(),
            cuts: Default::default(), halted: Mutex::new(Arc::new(|| false)), on_change: Mutex::new(Arc::new(|| {})), me: me.clone(),
        })
    }
    fn changed(&self) {
        let f = self.on_change.lock().unwrap().clone();
        f();
    }
    fn save(&self, a: &Account) -> Result<(), String> {
        let b = (self.seal)("chatgpt", &serde_json::to_vec(a).map_err(|e| e.to_string())?)?;
        let tmp = self.file.with_extension("tmp");
        crate::extras::store::write(&tmp, &self.file, &b).map_err(|e| format!("Не получилось сохранить: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.file, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
    /// Выполнен ли вход. Годен ли он ещё, скажет сам ChatGPT.
    pub fn signed(&self) -> bool {
        match self.seen.lock().unwrap().state {
            "in" => true,
            "out" => false,
            // Занято — значит, пропуск сейчас обновляют: вход есть, а ждать ответа сервера окну и защите незачем.
            _ => self.file.is_file() && self.account.try_lock().map_or(true, |a| !a.refresh.is_empty()),
        }
    }
    /// Пора ли самим спросить о моделях: ещё не спрашивали или прошлый раз не ответили, но уже давно.
    pub fn due(&self) -> bool {
        self.seen.lock().unwrap().state.is_empty() && self.again.lock().unwrap().is_none_or(|t| Instant::now() >= t)
    }
    pub fn seen(&self) -> Seen {
        let mut s = self.seen.lock().unwrap().clone();
        s.page = !s.url.is_empty();
        s
    }

    // -- вход ------------------------------------------------------------------------------

    /// Начать вход: вернёт страницу, которую нужно открыть в браузере человека.
    pub fn login(&self) -> Result<String, String> {
        self.drop_attempt();
        // Обычный порт может быть занят: тогда любой свободный, менять разрешено только его.
        let listener = TcpListener::bind("127.0.0.1:1455").or_else(|_| TcpListener::bind("127.0.0.1:0")).map_err(|e| format!("Не получилось начать вход: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| format!("Не получилось начать вход: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let back = format!("http://127.0.0.1:{port}/auth/callback");
        let (state, nonce, proof) = (secret(), secret(), secret());
        let old = {
            let mut a = self.account.lock().unwrap();
            if a.host.is_empty() {
                a.host = format!("urn:uuid:{}", uuid());
                self.save(&a)?;
            }
            a.clone()
        };
        let known = Some(old.client.clone()).filter(|c| !c.is_empty() && !self.anew.load(Ordering::SeqCst));
        let mut q = vec![
            ("client_id", known.clone().unwrap_or(NEW_CLIENT.into())), ("ext_agent_host_id", old.host.clone()), ("response_type", "code".into()), ("redirect_uri", back.clone()), ("scope", SCOPES.into()), ("resource", API.into()),
            ("state", state.clone()), ("nonce", nonce.clone()), ("code_challenge_method", "S256".into()), ("code_challenge", B64.encode(Sha256::digest(proof.as_bytes()))),
        ];
        match &known {
            None => q.push(("agent_name_hint", "Kira".into())),
            Some(_) => {
                // Слишком длинный адрес Windows не откроет: тогда подскажем только почту.
                if (1..1200).contains(&old.id_token.len()) {
                    q.push(("id_token_hint", old.id_token.clone()));
                } else if !old.email.is_empty() {
                    q.push(("login_hint", old.email.clone()));
                }
                // Разрешение на подписку в прошлый раз не дали: спросить о нём снова.
                if self.seen.lock().unwrap().why == DENIED {
                    q.push(("prompt", "consent".into()));
                }
            }
        }
        let url = reqwest::Url::parse_with_params(&format!("{}/api/accounts/authorize", self.auth), &q).map_err(|e| e.to_string())?.to_string();
        let (no, gone) = (self.tries.fetch_add(1, Ordering::SeqCst) + 1, Arc::new(AtomicBool::new(false)));
        *self.login.lock().unwrap() = Some(Attempt { no, gone: gone.clone() });
        {
            let mut n = self.seen.lock().unwrap();
            (n.waiting, n.why, n.url) = (true, String::new(), url.clone());
        }
        let me = self.me.upgrade().ok_or("Программа закрывается.")?;
        std::thread::Builder::new().name("chatgpt-login".into()).spawn(move || {
            let r = me.wait(&listener, &gone, &state, &nonce, &proof, &back, known.as_deref(), &old);
            drop(listener);
            {
                // Начали другой вход или отменили этот: здесь уже решать нечего.
                let mut l = me.login.lock().unwrap();
                let ours = l.as_ref().is_some_and(|a| a.no == no);
                if ours {
                    *l = None;
                } else if r.is_err() {
                    return;
                } else if l.is_some() {
                    // Этот вход успел сохраниться, а человек уже начал следующий: ждём его.
                    return;
                }
            }
            log::info!("вход в ChatGPT: {}", if r.is_ok() { "выполнен" } else { "не получился" });
            if r.is_ok() {
                me.anew.store(false, Ordering::SeqCst);
            }
            {
                let mut n = me.seen.lock().unwrap();
                (n.waiting, n.url) = (false, String::new());
                if let Err(e) = &r {
                    n.why = e.clone();
                }
            }
            if r.is_ok() { drop(me.look()) } else { me.changed() }
        }).map_err(|e| e.to_string())?;
        self.changed();
        Ok(url)
    }
    /// Со страницы никто не вернулся. Дважды подряд — пробуем познакомиться заново: иначе человек застрял бы навсегда.
    fn unanswered(&self) {
        if self.silent.fetch_add(1, Ordering::SeqCst) + 1 >= 2 {
            self.anew.store(true, Ordering::SeqCst);
        }
    }
    fn drop_attempt(&self) -> bool {
        let _one = self.gate.lock().unwrap();
        let was = self.login.lock().unwrap().take();
        if let Some(a) = &was {
            a.gone.store(true, Ordering::SeqCst);
        }
        was.is_some()
    }
    pub fn stop_login(&self) {
        if self.drop_attempt() {
            self.unanswered();
        }
        {
            let mut n = self.seen.lock().unwrap();
            (n.waiting, n.url) = (false, String::new());
        }
        self.changed();
    }

    #[allow(clippy::too_many_arguments)]
    fn wait(&self, l: &TcpListener, gone: &AtomicBool, state: &str, nonce: &str, proof: &str, back: &str, known: Option<&str>, old: &Account) -> Result<(), String> {
        let end = Instant::now() + PATIENCE;
        loop {
            if gone.load(Ordering::SeqCst) || Instant::now() > end {
                if !gone.load(Ordering::SeqCst) {
                    self.unanswered();
                }
                return Err("Вход не завершён. Нажмите «Войти» ещё раз.".into());
            }
            let Ok((s, _)) = l.accept() else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            let Some(path) = asked(&s) else { continue };
            let Ok(u) = reqwest::Url::parse(&format!("http://127.0.0.1{path}")) else { continue };
            let get = |k: &str| u.query_pairs().find(|p| p.0 == k).map(|p| p.1.into_owned()).unwrap_or_default();
            // Чужая страница могла постучаться сюда сама: без нашего слова не слушаем.
            if u.path() != "/auth/callback" || get("state") != state {
                page(s, "404 Not Found", "Здесь ничего нет", "Nothing here");
                continue;
            }
            self.silent.store(0, Ordering::SeqCst);
            if !get("error").is_empty() {
                log::warn!("вход в ChatGPT: {}", cut(&get("error"), 60));
                page(s, "200 OK", "Вход отменён. Вернитесь в Киру.", "Sign-in was cancelled. Go back to Kira.");
                return Err(if get("error") == "access_denied" { "Вы не дали доступ. Чтобы пользоваться подпиской, войдите ещё раз и нажмите «Разрешить».".into() } else { FAILED.into() });
            }
            let r = self.enter(&get("code"), &get("client_id"), nonce, proof, back, known, old, gone);
            match &r {
                Ok(()) => page(s, "200 OK", "Готово. Вернитесь в Киру.", "Done. Go back to Kira."),
                Err(e) => {
                    log::warn!("вход в ChatGPT: {e}");
                    page(s, "200 OK", "Войти не получилось. Причина — в окне Киры.", "Sign-in failed. The reason is in the Kira window.");
                }
            }
            return r;
        }
    }

    /// Обменять полученный код на вход.
    #[allow(clippy::too_many_arguments)]
    fn enter(&self, code: &str, issued: &str, nonce: &str, proof: &str, back: &str, known: Option<&str>, old: &Account, gone: &AtomicBool) -> Result<(), String> {
        let client = match known {
            Some(c) if issued.is_empty() || issued == c => c,
            None if !issued.is_empty() && issued != NEW_CLIENT => issued,
            _ => {
                self.anew.store(true, Ordering::SeqCst);
                return Err(FAILED.into());
            }
        };
        let v = self.token_call(&[("grant_type", "authorization_code"), ("client_id", client), ("code", code), ("code_verifier", proof), ("redirect_uri", back), ("resource", API)]).map_err(|e| e.1)?;
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let id = self.passport(&text("id_token"), client, Some(nonce)).map_err(|e| {
            log::warn!("пропуск ChatGPT не принят: {e}");
            FAILED.to_string()
        })?;
        let sub = id["sub"].as_str().unwrap_or("").to_string();
        if known.is_some() && !old.sub.is_empty() && old.sub != sub {
            self.anew.store(true, Ordering::SeqCst);
            return Err("Это другой аккаунт ChatGPT. Нажмите «Войти» ещё раз, чтобы подключить его.".into());
        }
        // Отменили или вышли, пока шёл обмен: такой вход не сохраняем.
        let _one = self.gate.lock().unwrap();
        if gone.load(Ordering::SeqCst) {
            // Пропуск уже выдан, хотя никому не нужен: пусть перестанет действовать.
            if let Some(me) = self.me.upgrade().filter(|_| !text("refresh_token").is_empty()) {
                let (refresh, client) = (text("refresh_token"), client.to_string());
                std::thread::spawn(move || me.revoke(&refresh, &client));
            }
            return Err("Вход не завершён. Нажмите «Войти» ещё раз.".into());
        }
        let shares = text("scope").split_whitespace().any(|s| s == SHARE);
        let mut a = self.account.lock().unwrap();
        let mut new = Account { host: a.host.clone(), client: client.into(), sub, email: id["email"].as_str().unwrap_or("").into(), id_token: text("id_token"), ..Default::default() };
        if shares {
            (new.access, new.refresh, new.until) = (text("access_token"), text("refresh_token"), now() + v["expires_in"].as_i64().unwrap_or(3600));
        }
        self.save(&new)?;
        *a = new;
        drop(a);
        self.slow.store(false, Ordering::SeqCst);
        if shares { Ok(()) } else { Err(DENIED.into()) }
    }
    fn passport(&self, token: &str, client: &str, nonce: Option<&str>) -> Result<Value, String> {
        let keys: Value = self.http.get(format!("{}/.well-known/jwks.json", self.auth)).timeout(Duration::from_secs(20)).send().and_then(|r| r.json()).map_err(|_| "ключи подписи не пришли")?;
        verify(token, &keys, &self.auth, client, nonce)
    }
    /// Вопрос серверу входа. Ошибка: насовсем ли вход потерян и слова для человека.
    fn token_call(&self, form: &[(&str, &str)]) -> Result<Value, (bool, String)> {
        crate::guard::permit("chatgpt").map_err(|e| (false, e.text()))?;
        let r = self.http.post(format!("{}/api/accounts/oauth/token", self.auth)).timeout(Duration::from_secs(30)).form(form).send().map_err(|_| (false, crate::guard::broke("chatgpt", NO_NET).text()))?;
        let code = r.status().as_u16();
        let v: Value = r.json().unwrap_or_default();
        if code == 200 {
            return Ok(v);
        }
        let e = v["error"].as_str().or(v["error"]["code"].as_str()).or(v["code"].as_str()).unwrap_or("").to_string();
        log::warn!("сервер входа ChatGPT: {code} {}", cut(&e, 60));
        if e == "invalid_client" {
            self.anew.store(true, Ordering::SeqCst);
        }
        let lost = ["invalid_grant", "invalid_refresh_token", "token_expired", "refresh_token_expired", "refresh_token_invalidated", "refresh_token_reused", "invalid_client"].contains(&e.as_str());
        Err((lost, if code >= 500 { "ChatGPT перегружен. Повторите через минуту.".into() } else { FAILED.into() }))
    }

    /// Действующий пропуск. Скоро кончится — берём новый; двое одновременно этого не делают: старый после обмена не годится.
    fn token(&self) -> Result<String, Trouble> {
        let mut a = self.account.lock().unwrap();
        if a.refresh.is_empty() {
            return off(LOGIN);
        }
        if a.until - now() > 300 {
            return Ok(a.access.clone());
        }
        match self.token_call(&[("grant_type", "refresh_token"), ("client_id", &a.client), ("refresh_token", &a.refresh), ("resource", API)]) {
            Ok(v) => {
                let mut new = a.clone();
                new.access = v["access_token"].as_str().unwrap_or("").into();
                if let Some(r) = v["refresh_token"].as_str().filter(|r| !r.is_empty()) {
                    new.refresh = r.into();
                }
                new.until = now() + v["expires_in"].as_i64().unwrap_or(3600);
                if new.access.is_empty() {
                    return off("ChatGPT не ответил. Повторите.");
                }
                // Не записалось — работаем до закрытия: старый пропуск уже не вернуть.
                if let Err(e) = self.save(&new) {
                    log::error!("вход в ChatGPT не сохранён: {e}");
                }
                *a = new;
                Ok(a.access.clone())
            }
            Err((true, _)) => {
                (a.access, a.refresh, a.id_token, a.until) = Default::default();
                let _ = self.save(&a);
                drop(a);
                self.lost(OLD);
                off(OLD)
            }
            Err((false, e)) => if a.until > now() + 5 { Ok(a.access.clone()) } else { off(e) },
        }
    }
    /// Вход больше не действует.
    fn lost(&self, why: &str) {
        {
            let mut n = self.seen.lock().unwrap();
            *n = Seen { state: "out", why: why.into(), waiting: n.waiting, url: std::mem::take(&mut n.url), ..Default::default() };
        }
        self.changed();
    }
    /// Пропуск не приняли раньше срока: в следующий раз взять новый.
    fn stale(&self, bad: &str) {
        let mut a = self.account.lock().unwrap();
        if a.access == bad {
            a.until = 0;
        }
    }

    /// Отозвать пропуск у OpenAI. false — подтверждения нет.
    fn revoke(&self, refresh: &str, client: &str) -> bool {
        for pause in [0, 2, 8] {
            std::thread::sleep(Duration::from_secs(pause));
            let r = self.http.post(format!("{}/api/accounts/oauth/revoke", self.auth)).timeout(Duration::from_secs(20)).form(&[("token", refresh), ("token_type_hint", "refresh_token"), ("client_id", client)]).send();
            if r.is_ok_and(|r| r.status().as_u16() == 200) {
                return true;
            }
        }
        log::warn!("ChatGPT не подтвердил отзыв пропуска");
        false
    }
    /// Выйти: пропуск отзывается и у OpenAI.
    pub fn logout(&self) {
        self.stop_login();
        let old = {
            let mut a = self.account.lock().unwrap();
            let old = a.clone();
            (a.access, a.refresh, a.id_token, a.email, a.until) = Default::default();
            if let Err(e) = self.save(&a) {
                log::error!("выход из ChatGPT не записан: {e}");
                let _ = std::fs::remove_file(&self.file);
            }
            old
        };
        self.lost("");
        if let Some(me) = self.me.upgrade().filter(|_| !old.refresh.is_empty()) {
            std::thread::spawn(move || {
                if !me.revoke(&old.refresh, &old.client) && !me.signed() && !me.seen().waiting {
                    me.lost(UNSURE);
                }
            });
        }
    }

    // -- модели ----------------------------------------------------------------------------

    /// Спросить, действует ли вход и какие есть модели.
    pub fn look(&self) -> Seen {
        let new = self.ask_about();
        *self.again.lock().unwrap() = new.state.is_empty().then(|| Instant::now() + LATER);
        let mut s = self.seen.lock().unwrap();
        // Причину неудачного входа держим, пока её не сменила другая.
        let why = if new.why.is_empty() && new.state == "out" && s.state != "in" { s.why.clone() } else { new.why.clone() };
        // Список не пришёл, а прежний известен: оставляем его.
        let models = if new.state.is_empty() { s.models.clone() } else { new.models.clone() };
        *s = Seen { waiting: s.waiting, url: s.url.clone(), full: s.full && new.state == "in", why, models, ..new };
        let out = s.clone();
        drop(s);
        self.changed();
        out
    }
    fn ask_about(&self) -> Seen {
        let who = {
            let a = self.account.lock().unwrap();
            if a.refresh.is_empty() {
                return Seen { state: "out", ..Default::default() };
            }
            a.email.clone()
        };
        let later = || Seen { state: "", why: NO_LIST.into(), who: who.clone(), ..Default::default() };
        for again in [true, false] {
            let key = match self.token() {
                Ok(k) => k,
                Err(e) => return if self.account.lock().unwrap().refresh.is_empty() { Seen { state: "out", why: e.text(), ..Default::default() } } else { later() },
            };
            let Ok(r) = self.http.get(format!("{}/models", self.api)).bearer_auth(&key).timeout(Duration::from_secs(30)).send() else { return later() };
            let code = r.status().as_u16();
            let body = r.text().unwrap_or_default();
            match code {
                200 => {
                    let v: Value = serde_json::from_str(&body).unwrap_or_default();
                    let models = models(&v);
                    return if models.is_empty() { later() } else { Seen { state: "in", who, models, ..Default::default() } };
                }
                401 if again => self.stale(&key),
                429 | 500.. => return later(),
                _ => return Seen { state: "out", why: why(code, &body).text(), who, ..Default::default() },
            }
        }
        later()
    }

    /// С какой модели начать.
    pub fn best(&self) -> Option<String> {
        let s = self.seen.lock().unwrap();
        s.models.iter().find(|m| m.id == BEST).or(s.models.first()).map(|m| m.id.clone())
    }
    /// Усилие не меньше least, если модель такое знает.
    pub fn at_least(&self, model: &str, now: &str, least: &str) -> String {
        let s = self.seen.lock().unwrap();
        let list = s.models.iter().find(|m| Some(m.id.as_str()) == mine(model)).map(|m| m.efforts.as_slice()).unwrap_or_default();
        let place = |e: &str| list.iter().position(|x| x == e);
        if place(least).is_some_and(|l| place(now).is_none_or(|n| n < l)) { least } else { now }.into()
    }

    // -- ответ -----------------------------------------------------------------------------

    /// Взять свежий пропуск заранее: первая просьба ответит быстрее.
    pub fn warm(&self) {
        let soon = self.account.try_lock().is_ok_and(|a| !a.refresh.is_empty() && a.until - now() < 600);
        if let Some(me) = self.me.upgrade().filter(|_| soon) {
            std::thread::spawn(move || drop(me.token()));
        }
    }

    /// Ответ по кусочкам.
    pub fn stream(&self, messages: &[Msg], model: &str, how: &How) -> Result<Pieces<'static>, Trouble> {
        let mut seen = self.seen();
        if seen.state.is_empty() {
            seen = self.look();
        }
        match seen.state {
            "in" => {}
            "" => return off(NO_LIST),
            _ => return off(if seen.why.is_empty() { LOGIN } else { &seen.why }),
        }
        let known = seen.models.iter().find(|m| m.id == model);
        // Выбранного усилия у этой модели может не быть: тогда среднее, а нет и его — какое она возьмёт сама.
        let effort = known.map_or(Some(how.effort.as_str()), |m| [how.effort.as_str(), USUAL].into_iter().find(|e| m.efforts.is_empty() || m.efforts.iter().any(|x| x == e)));
        let system = messages.iter().filter(|m| m.role == "system").map(|m| m.content.as_str()).collect::<Vec<_>>().join("\n");
        let mut body = json!({"model": model, "input": input(messages), "store": false, "stream": true});
        if !system.is_empty() {
            body["instructions"] = json!(system);
        }
        if let Some(e) = effort {
            body["reasoning"] = json!({"effort": e});
        }
        if let Some(m) = known.filter(|m| !m.verbosity.is_empty()) {
            body["text"] = json!({"verbosity": m.verbosity});
        }
        if how.fast && known.is_some_and(|m| m.fast) && !self.slow.load(Ordering::SeqCst) {
            body["service_tier"] = json!(FAST);
        }
        let me = self.me.upgrade().ok_or_else(|| why(0, ""))?;
        let (tx, rx) = channel();
        let gone = Arc::new(AtomicBool::new(false));
        let ticket = requests::begin_to("chatgpt", &known.map_or_else(|| title(model), |m| m.name.clone()), 0, messages);
        let size = messages.iter().map(|m| m.content.chars().count()).sum();
        let g = gone.clone();
        std::thread::Builder::new().name("chatgpt".into()).spawn(move || me.talk(body, &tx, &g)).map_err(|e| Trouble::Off(e.to_string()))?;
        let patience = if ["none", "minimal", "low", USUAL].contains(&how.effort.as_str()) { FIRST } else { THINK };
        Ok(Box::new(Answer { rx, gone, began: Instant::now(), first: 0.0, size, ticket, done: false, some: false, last: String::new(), patience, cuts: (self.cuts.clone(), self.cuts.load(Ordering::SeqCst)), halted: self.halted.lock().unwrap().clone() }))
    }

    /// Отдельный поток: спросить и пересказывать ответ. Слушать перестали — связь рвётся, и лимит дальше не тратится.
    fn talk(&self, mut body: Value, tx: &Sender<Event>, gone: &AtomicBool) {
        let fail = |t: Trouble| drop(tx.send(Event::Fail(t)));
        let (mut renewed, mut waited) = (false, 0);
        let r = loop {
            if gone.load(Ordering::SeqCst) {
                return;
            }
            // Каждая попытка, и повторная тоже, спрашивает защиту заново.
            if let Err(e) = crate::guard::permit("chatgpt") {
                return fail(e);
            }
            let key = match self.token() {
                Ok(k) => k,
                Err(e) => return fail(e),
            };
            let r = match self.http.post(format!("{}/responses", self.api)).bearer_auth(&key).header("accept", "text/event-stream").json(&body).send() {
                Ok(r) => r,
                // Просьба не дошла: спросим ещё раз. Если связь пропала позже, повтор мог бы истратить лимит дважды.
                Err(e) if e.is_connect() && waited == 0 => {
                    waited += 1;
                    std::thread::sleep(Duration::from_millis(700));
                    continue;
                }
                Err(_) => return fail(crate::guard::broke("chatgpt", NO_NET)),
            };
            let status = r.status().as_u16();
            if status == 200 {
                break r;
            }
            let said = r.text().unwrap_or_default();
            let v: Value = serde_json::from_str(&said).unwrap_or_default();
            let (code, param) = (v["error"]["code"].as_str().unwrap_or(""), v["error"]["param"].as_str().unwrap_or(""));
            log::warn!("ChatGPT: ошибка {status} {code} {param}");
            if status == 401 && !renewed {
                renewed = true;
                self.stale(&key);
                continue;
            }
            if status == 503 && waited < 2 {
                waited += 1;
                std::thread::sleep(Duration::from_secs(waited));
                continue;
            }
            if status == 400 {
                // Не принял добавку — спросим без неё.
                let named = |w: &str| param.contains(w) || (param.is_empty() && said.contains(w));
                let extra = if named("service_tier") { "service_tier" } else if named("verbosity") || param == "text" { "text" } else if named("reasoning") { "reasoning" } else { "" };
                if !extra.is_empty() && body.as_object_mut().is_some_and(|b| b.remove(extra).is_some()) {
                    if extra == "service_tier" {
                        self.slow.store(true, Ordering::SeqCst);
                    }
                    continue;
                }
            }
            return fail(self.note(status, &said));
        };
        let mut aside: Vec<String> = vec![];
        let mut spoke = false;
        for line in BufReader::new(r).lines() {
            if gone.load(Ordering::SeqCst) {
                return;
            }
            let Ok(line) = line else { return fail(Trouble::Off("Связь с ChatGPT прервалась посреди ответа. Повторите.".into())) };
            let Some(v) = line.strip_prefix("data:").and_then(|d| serde_json::from_str::<Value>(d.trim()).ok()) else { continue };
            let word = |v: &Value| v.as_str().unwrap_or("").to_string();
            let sent = match v["type"].as_str().unwrap_or("") {
                "response.output_item.added" => {
                    let i = &v["item"];
                    // Сообщения «между делом» в ответ не входят.
                    if i["type"] == "message" && i["phase"] == "commentary" {
                        aside.push(word(&i["id"]));
                    }
                    if i["type"] == "reasoning" { tx.send(Event::Thinks) } else { Ok(()) }
                }
                "response.output_text.delta" | "response.refusal.delta" => {
                    let item = word(&v["item_id"]);
                    let t = word(&v["delta"]);
                    if t.is_empty() || aside.contains(&item) {
                        Ok(())
                    } else {
                        spoke = true;
                        tx.send(Event::Piece(item, t))
                    }
                }
                "response.completed" => {
                    let r = &v["response"];
                    if !spoke {
                        // Пришло целиком, без кусочков.
                        for i in r["output"].as_array().into_iter().flatten().filter(|i| i["type"] == "message" && i["phase"] != "commentary") {
                            let t: String = i["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
                            if !t.is_empty() {
                                let _ = tx.send(Event::Piece(word(&i["id"]), t));
                            }
                        }
                    }
                    self.calm();
                    let _ = tx.send(Event::Done(r["usage"].clone()));
                    return;
                }
                "response.failed" => return fail(self.note(0, &json!({"error": v["response"]["error"]}).to_string())),
                "response.incomplete" => return fail(Trouble::Off("ChatGPT не закончил ответ. Повторите.".into())),
                "error" => return fail(self.note(0, &(if v["error"].is_object() { v.clone() } else { json!({"error": v}) }).to_string())),
                _ => Ok(()),
            };
            if sent.is_err() {
                return;
            }
        }
        fail(Trouble::Off("Связь с ChatGPT прервалась посреди ответа. Повторите.".into()));
    }
    /// Запомнить, что значит эта ошибка для подписки.
    fn note(&self, status: u16, said: &str) -> Trouble {
        let e = why(status, said);
        let t = e.text();
        if t == FULL && !std::mem::replace(&mut self.seen.lock().unwrap().full, true) {
            self.changed();
        }
        if t == PLAN {
            self.lost(PLAN);
        }
        e
    }
    /// Ответ пришёл: предел больше не мешает.
    fn calm(&self) {
        if std::mem::replace(&mut self.seen.lock().unwrap().full, false) {
            self.changed();
        }
    }
}

/// Модели из ответа ChatGPT; скрытые человеку не показываем.
fn models(v: &Value) -> Vec<Model> {
    v["models"].as_array().into_iter().flatten().filter(|m| m["visibility"] == "list").filter_map(|m| {
        let id = m["slug"].as_str()?.to_string();
        mine(&format!("{PRE}{id}"))?;
        let name = m["display_name"].as_str().filter(|n| !n.is_empty()).map_or_else(|| title(&id), String::from);
        let fast = m["service_tiers"].as_array().into_iter().flatten().any(|t| t["id"] == FAST);
        let verbosity = m["default_verbosity"].as_str().filter(|_| m["support_verbosity"] == true).unwrap_or("").into();
        Some(Model { name, id, fast, verbosity, efforts: m["supported_reasoning_levels"].as_array().into_iter().flatten().filter_map(|e| e["effort"].as_str().map(String::from)).collect() })
    }).collect()
}

/// Снимки и слова одним сообщением: разговор до этого уже внутри текста.
fn input(messages: &[Msg]) -> Value {
    let mut out: Vec<Value> = messages.iter().filter(|m| m.role != "system").filter_map(|m| m.image.as_deref()).map(|url| json!({"type": "input_image", "image_url": url})).collect();
    out.push(json!({"type": "input_text", "text": crate::cli::talk(messages)}));
    json!([{"role": "user", "content": out}])
}

enum Event {
    Thinks,
    Piece(String, String),
    Done(Value),
    Fail(Trouble),
}

struct Answer {
    rx: Receiver<Event>,
    gone: Arc<AtomicBool>,
    began: Instant,
    first: f64,
    size: usize,
    ticket: requests::Ticket,
    done: bool,
    some: bool,
    /// сообщение, которое сейчас пишется
    last: String,
    patience: Duration,
    cuts: (Arc<AtomicU64>, u64),
    halted: Halted,
}
impl Drop for Answer {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::SeqCst);
    }
}
impl Answer {
    fn end(&mut self, how: &'static str) {
        self.done = true;
        self.gone.store(true, Ordering::SeqCst);
        self.ticket.ends(how);
    }
    fn note(&mut self, u: &Value) {
        let (prompt, reused, wrote) = (u["input_tokens"].as_u64().unwrap_or(0), u["input_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0), u["output_tokens"].as_u64().unwrap_or(0));
        let gap = self.began.elapsed().as_secs_f64() - self.first;
        let s = Speed { write_tps: if self.some && wrote > 8 && gap > 0.05 { (wrote - 1) as f64 / gap } else { 0.0 }, prompt, written: wrote, first_s: self.first, ..Default::default() };
        self.ticket.edit(|r| {
            (r.prompt, r.reused, r.written) = (Some(prompt), Some(reused), Some(wrote));
            r.write_tps = Some(s.write_tps).filter(|x| *x > 0.0);
        });
    }
}
impl Iterator for Answer {
    type Item = Result<String, Trouble>;
    fn next(&mut self) -> Option<Self::Item> {
        while !self.done {
            if self.cuts.0.load(Ordering::SeqCst) != self.cuts.1 || (self.halted)() {
                self.end("stopped");
                return None;
            }
            if let Some(e) = self.ticket.cut() {
                self.end("stopped");
                return Some(Err(e));
            }
            match self.rx.recv_timeout(Duration::from_millis(200)) {
                Ok(Event::Thinks) => self.ticket.edit(|r| r.state = "thinking"),
                Ok(Event::Piece(item, t)) => {
                    // Второе сообщение начинается с новой строки.
                    let gap = self.some && self.last != item;
                    if !self.some {
                        (self.some, self.first) = (true, self.began.elapsed().as_secs_f64());
                        let first = self.first;
                        self.ticket.edit(|r| (r.state, r.first_s) = ("writing", Some(first)));
                    }
                    self.last = item;
                    return Some(Ok(if gap { format!("\n{t}") } else { t }));
                }
                Ok(Event::Done(u)) => {
                    self.note(&u);
                    self.end("done");
                    log::info!("ChatGPT по подписке: запрос {} знаков, первое слово через {:.1} с, всего {:.1} с", self.size, self.first, self.began.elapsed().as_secs_f64());
                    return (!self.some).then(|| off("ChatGPT не ответил. Повторите."));
                }
                Ok(Event::Fail(e)) => {
                    self.end("error");
                    return Some(Err(self.ticket.cut().unwrap_or(e)));
                }
                Err(RecvTimeoutError::Timeout) => {
                    let spent = self.began.elapsed();
                    if spent < WHOLE && (self.some || spent < self.patience) {
                        continue;
                    }
                    self.end("error");
                    return Some(off("ChatGPT не ответил вовремя. Повторите или проверьте интернет."));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.end("error");
                    return Some(off("ChatGPT не ответил. Повторите."));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_reasons() {
        assert_eq!(title("codex/gpt-6.3-astra"), "GPT-6.3-Astra");
        assert_eq!(mine("codex/gpt-6-luna"), Some("gpt-6-luna"));
        for bad in ["gpt-6-luna", "codex/", "codex/a b", "codex/x\"y", "claude-haiku-5-5"] {
            assert_eq!(mine(bad), None, "{bad}");
        }
        for (status, body, want) in [
            (429, r#"{"error":{"code":"subscription_sharing_usage_limit_exceeded","message":"x"}}"#, "Лимит подписки"),
            (403, r#"{"error":{"code":"subscription_sharing_user_not_eligible"}}"#, "Plus и Pro"),
            (401, r#"{"detail":"no"}"#, "устарел"),
            (503, "", "перегружен"),
            (0, r#"{"error":{"message":"Что-то странное"}}"#, "Что-то странное"),
            (403, "", "в вашей стране"),
        ] {
            assert!(why(status, body).text().contains(want), "{status} {body}: {}", why(status, body).text());
        }
        let u = uuid();
        assert!(u.len() == 36 && u.as_bytes()[14] == b'4' && b"89ab".contains(&u.as_bytes()[19]), "{u}");
    }
    #[test]
    fn a_passport_without_our_signature_is_refused() {
        let b = |v: Value| B64.encode(v.to_string());
        let t = format!("{}.{}.{}", b(json!({"alg": "none", "kid": "a"})), b(json!({"sub": "x"})), "");
        assert!(verify(&t, &json!({"keys": []}), AUTH, "c", None).is_err());
        let t = format!("{}.{}.{}", b(json!({"alg": "RS256", "kid": "a"})), b(json!({"sub": "x"})), B64.encode([0u8; 256]));
        let keys = json!({"keys": [{"kid": "a", "kty": "RSA", "n": B64.encode([0xffu8; 256]), "e": "AQAB"}]});
        assert_eq!(verify(&t, &keys, AUTH, "c", None).unwrap_err(), "подпись не сошлась");
    }
}
