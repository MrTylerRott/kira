//! Модели в интернете по ключу: OpenAI, Google и другие, кто говорит на том же языке, и любой свой адрес.
//! Ключи шифрует Windows (или связка ключей Mac), в настройках их нет. Без явного выбора туда ничего не уходит.

use crate::extras::store::Store;
use crate::llm::{Llm, CLAUDE};
use crate::ru::cut;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    /// где взять ключ
    pub site: &'static str,
    /// с чего начинаются подходящие модели и чего в имени быть не должно: первая такая выбирается сама
    pub prefer: &'static str,
    /// есть в описании поставщика, но в список моделей он их не присылает
    pub more: &'static [&'static str],
}

pub const CLAUDE_ID: &str = "claude";
pub const OWN: &str = "own";
pub const ALL: [Provider; 10] = [
    Provider { id: CLAUDE_ID, name: "Claude", url: "https://api.anthropic.com/v1", site: "platform.claude.com/settings/keys", prefer: "", more: &[] },
    Provider { id: "openai", name: "OpenAI", url: "https://api.openai.com/v1", site: "platform.openai.com/api-keys", prefer: "gpt-", more: &[] },
    Provider { id: "gemini", name: "Google Gemini", url: "https://generativelanguage.googleapis.com/v1beta/openai", site: "aistudio.google.com/apikey", prefer: "gemini-", more: &[] },
    Provider { id: "openrouter", name: "OpenRouter", url: "https://openrouter.ai/api/v1", site: "openrouter.ai/settings/keys", prefer: "", more: &[] },
    Provider { id: "deepseek", name: "DeepSeek", url: "https://api.deepseek.com/v1", site: "platform.deepseek.com/api_keys", prefer: "deepseek-", more: &[] },
    Provider { id: "xai", name: "xAI Grok", url: "https://api.x.ai/v1", site: "console.x.ai", prefer: "grok-", more: &[] },
    Provider { id: "mistral", name: "Mistral", url: "https://api.mistral.ai/v1", site: "console.mistral.ai/api-keys", prefer: "mistral-", more: &[] },
    Provider { id: "groq", name: "Groq", url: "https://api.groq.com/openai/v1", site: "console.groq.com/keys", prefer: "", more: &[] },
    Provider { id: "zai", name: "Z.ai GLM", url: "https://api.z.ai/api/paas/v4", site: "z.ai/manage-apikey/apikey-list", prefer: "glm-", more: &["glm-4.7-flash", "glm-4.5-flash", "glm-4.6v-flash"] },
    Provider { id: OWN, name: "Свой сервер", url: "", site: "", prefer: "", more: &[] },
];

/// Дописать модели, о которых поставщик умолчал. У Z.ai это как раз бесплатные.
fn fill(p: &Provider, models: &mut Vec<String>) {
    for m in p.more {
        if !models.iter().any(|x| x == m) {
            models.push(m.to_string());
        }
    }
    models.sort();
}

/// Страницы из раздела «Помощь», кроме страниц с ключами. Окно присылает только имя: открыть что попало оно не может.
const PAGES: [(&str, &str); 6] = [("chatgpt", "chatgpt.com"), ("claude-plan", "claude.ai"), ("usage", "chatgpt.com/settings/usage"), ("strata", "github.com/Niko1221/Strata"), ("lmstudio", "lmstudio.ai/download"), ("ollama", "ollama.com/download")];
pub fn page(id: &str) -> Option<String> {
    let site = provider(id).map(|p| p.site).filter(|s| !s.is_empty()).or(PAGES.iter().find(|p| p.0 == id).map(|p| p.1))?;
    Some(format!("https://{site}"))
}

/// Поставщик подключения; у второго ключа («openai.2») он тот же.
pub fn provider(id: &str) -> Option<&'static Provider> {
    ALL.iter().find(|p| p.id == crate::guard::links::base(id))
}

/// Подключённый поставщик. Ключа здесь нет.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Link {
    pub id: String,
    /// как человек назвал этот аккаунт; у единственного имени нет
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub url: String,
    pub model: String,
    pub models: Vec<String>,
}

/// Зашифровать или прочитать. Первое — чей это ключ: на Mac у каждого своя запись в связке.
pub type Seal = fn(&str, &[u8]) -> Result<Vec<u8>, String>;

/// Стереть секрет. На Mac в файле только метка, а сам он в связке ключей: пустое значение удаляет и его.
pub fn wipe(seal: Seal, who: &str, file: &Path) -> Result<(), String> {
    match std::fs::read(file) {
        // Метка версий до 1.5.0: запись одна на все ключи, и нужна она может быть другому.
        Ok(b) if b == b"keychain" => {}
        Ok(_) => drop(seal(who, b"")?),
        Err(_) => return Ok(()),
    }
    std::fs::remove_file(file).map_err(|e| e.to_string())
}

pub struct Cloud {
    home: PathBuf,
    links: Store<Vec<Link>>,
    seal: Seal,
    unseal: Seal,
    /// готовые связи: ключ расшифровывается один раз, и сервер не приходится изучать заново
    ready: Mutex<HashMap<String, (Arc<Llm>, String)>>,
}

/// Имена, с которыми не поговоришь: картинки, звук, поиск по смыслу.
fn talks(id: &str) -> bool {
    let low = id.to_lowercase();
    !["embed", "whisper", "tts", "dall-e", "image", "audio", "realtime", "moderation", "transcribe", "sora", "imagen", "veo", "ocr", "rerank", "aqa", "guard", "davinci", "babbage", "video", "live", "speech", "music"].iter().any(|w| low.contains(w))
}

/// Ключ можно посылать только по защищённому адресу; без защиты — только на этот компьютер и в домашнюю сеть.
pub fn address(url: &str) -> Result<String, String> {
    let u = url.trim().trim_end_matches('/').trim_end_matches("/chat/completions").to_string();
    let host = u.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("");
    if host.is_empty() || host.contains(['@', ' ', '\\']) {
        return Err("Адрес должен выглядеть так: https://сервер/v1".into());
    }
    let name = host.trim_start_matches('[').split([':', ']']).next().unwrap_or("");
    let home = name == "localhost" || name.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback() || ip.is_private());
    if u.starts_with("https://") || (u.starts_with("http://") && home) { Ok(u) } else { Err("Без защиты (http) можно подключить только сервер в домашней сети. Для остальных нужен адрес https.".into()) }
}

/// Кончились деньги или долгий предел: повторять через пару секунд бесполезно.
pub fn spent(body: &str) -> bool {
    use crate::{ru::is, rx};
    let low = body.to_lowercase();
    // Groq и к минутному пределу приписывает ссылку на /settings/billing: деньги тут ни при чём.
    let brief = is(rx!(r"per (?:minute|second)|\b[tr]p[ms]\b"), &low) && !is(rx!(r"per day|\b[tr]pd\b"), &low);
    !brief && is(rx!(r"quota|billing|credit|balance|recharge|usage limit|limit exhausted|per day|\b[tr]pd\b|package|subscription"), &low)
}

/// Причина отказа словами.
pub fn why(code: u16, body: &str, who: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    let e = if v.is_array() { &v[0]["error"] } else { &v["error"] };
    let said = e["message"].as_str().or(e.as_str()).or(v["message"].as_str()).unwrap_or("");
    let low = said.to_lowercase();
    match code {
        400 if low.contains("api key") => format!("{who} не принял ключ. Проверьте, что он скопирован целиком."),
        401 => format!("{who} не принял ключ. Проверьте, что он скопирован целиком."),
        402 => format!("На счёте {who} закончились деньги."),
        403 => format!("{who} не пускает: у ключа нет доступа или сервис не работает в вашей стране."),
        404 => format!("{who} не нашёл эту модель. Выберите другую."),
        429 if low.contains("overloaded") => format!("{who} сейчас перегружен. Повторите чуть позже или выберите другую модель."),
        429 if spent(&low) => format!("На счёте {who} закончились деньги или исчерпан лимит."),
        429 => format!("{who} просит подождать: слишком много запросов."),
        500.. => format!("{who} сейчас не отвечает (ошибка {code}). Повторите позже."),
        _ if said.is_empty() => format!("{who} ответил ошибкой {code}."),
        _ => format!("{who} ответил ошибкой: {}", cut(said, 160)),
    }
}

/// Бесплатная модель, которая с этим ключом отвечает. Поставщик о них умалчивает, поэтому верить на слово нельзя: спрашиваем саму модель.
/// Занятая тоже годится, но сначала ищем ту, что ответила.
pub fn free(p: &Provider, id: &str, url: &str, key: &str) -> Option<String> {
    let http = crate::llm::cloudy(id, url, 10);
    let mut busy = None;
    for m in p.more {
        let mut body = json!({"model": m, "messages": [{"role": "user", "content": "Привет"}], "max_tokens": 16});
        // Спрашиваем так же, как потом в работе: без размышления.
        if crate::llm::glm(url) { body["thinking"] = json!({"type": "disabled"}) }
        let (code, said) = match http.post(format!("{url}/chat/completions")).bearer_auth(key).json(&body).send() {
            Ok(r) => (r.status().as_u16(), r.text().unwrap_or_default()),
            Err(_) => (0, String::new()), // не успела ответить
        };
        log::info!("{}: проба {m} — {}", p.name, if code == 0 { "нет ответа".into() } else { code.to_string() });
        match code {
            200..=299 => return Some(m.to_string()),
            0 | 429 | 500.. if !spent(&said) => busy = busy.or(Some(*m)),
            _ => {}
        }
    }
    busy.map(String::from)
}

/// Какую модель выбрать сразу: самую новую обычную, без «мини» и пробных.
fn first(p: &Provider, rows: &[(String, u64)]) -> String {
    let plain = |id: &str| !["mini", "nano", "lite", "preview", "exp", "codex", "search", "instruct", "-pro", "chat-latest", "tiny", "vision", "coder"].iter().any(|w| id.contains(w));
    let name = |r: &&(String, u64)| r.0.trim_start_matches("models/").starts_with(p.prefer);
    let best = rows.iter().filter(name).filter(|r| plain(&r.0)).max_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    best.or(rows.iter().find(name)).or(rows.first()).map(|r| r.0.clone()).unwrap_or_default()
}

impl Cloud {
    pub fn open(home: &Path, seal: Seal, unseal: Seal) -> Self {
        let c = Cloud { home: home.into(), links: Store::open(home, "providers.json"), seal, unseal, ready: Default::default() };
        // Подключённым раньше тоже дописываем: заново вводить ключ не нужно.
        let short = |l: &Link| provider(&l.id).is_some_and(|p| p.more.iter().any(|m| !l.models.iter().any(|x| x == m)));
        if c.links.get().iter().any(short) {
            let r = c.links.edit(|all| all.iter_mut().for_each(|l| if let Some(p) = provider(&l.id).filter(|p| !p.more.is_empty()) { fill(p, &mut l.models) }));
            if let Err(e) = r {
                log::warn!("список моделей не дополнен: {e}");
            }
        }
        c
    }
    fn file(&self, id: &str) -> PathBuf {
        self.home.join(format!("key-{id}.bin"))
    }
    pub fn all(&self) -> Vec<Link> {
        self.links.get()
    }
    pub fn link(&self, id: &str) -> Option<Link> {
        self.links.get().into_iter().find(|l| l.id == id)
    }
    fn key(&self, id: &str) -> Result<String, String> {
        match std::fs::read(self.file(id)) {
            Ok(b) => (self.unseal)(id, &b).and_then(|b| String::from_utf8(b).map_err(|e| e.to_string())),
            Err(_) if crate::guard::links::base(id) == OWN => Ok(String::new()), // своему серверу ключ может быть не нужен
            Err(_) => Err("Ключ не сохранён. Подключите поставщика заново.".into()),
        }
    }

    /// Спросить список моделей: заодно видно, подходит ли ключ.
    fn ask(&self, p: &Provider, id: &str, url: &str, key: &str) -> Result<Vec<(String, u64)>, String> {
        crate::guard::permit(id).map_err(|e| e.text())?;
        let http = crate::llm::cloudy(id, url, 25);
        let get = |path: &str| -> Result<Value, String> {
            let r = http.get(format!("{url}{path}"));
            let r = if key.is_empty() { r } else { r.bearer_auth(key) };
            let r = r.timeout(Duration::from_secs(25)).send().map_err(|_| crate::guard::broke(id, format!("Нет связи с {}. Проверьте {}.", p.name, if p.id == OWN { "адрес" } else { "интернет" })).text())?;
            let code = r.status().as_u16();
            let body = r.text().unwrap_or_default();
            if code >= 300 {
                return Err(why(code, &body, p.name));
            }
            serde_json::from_str(&body).map_err(|_| format!("{} ответил непонятно. Проверьте адрес: обычно он кончается на /v1.", p.name))
        };
        if p.id == "openrouter" {
            get("/key")?; // список моделей у них открыт всем и ключ не проверяет
        }
        let v = get("/models")?;
        let mut rows: Vec<(String, u64)> = v["data"].as_array().or(v["models"].as_array()).into_iter().flatten().filter_map(|m| Some((m["id"].as_str().or(m["name"].as_str())?.to_string(), m["created"].as_u64().unwrap_or(0)))).filter(|r| talks(&r.0)).collect();
        rows.sort();
        rows.dedup_by(|a, b| a.0 == b.0);
        if rows.is_empty() { Err(format!("{} не прислал ни одной модели для разговора.", p.name)) } else { Ok(rows) }
    }

    /// Имя для ещё одного ключа того же поставщика: «openai.2».
    pub fn another(&self, id: &str) -> String {
        let all = self.all();
        if !all.iter().any(|l| l.id == id) { return id.into() }
        (2..).map(|n| format!("{id}.{n}")).find(|n| !all.iter().any(|l| l.id == *n)).unwrap_or_else(|| id.into())
    }
    /// id — поставщик или уже подключённый аккаунт; label — как его назвать.
    pub fn connect(&self, id: &str, url: &str, key: &str, label: &str) -> Result<Link, String> {
        let p = provider(id).filter(|p| p.id != CLAUDE_ID).ok_or("Такого поставщика нет.")?;
        // Имя входит в путь файла с ключом.
        if id != p.id && !id.strip_prefix(p.id).and_then(|r| r.strip_prefix('.')).is_some_and(|n| n.parse::<u16>().is_ok()) {
            return Err("Такого подключения нет.".into());
        }
        let label: String = label.chars().filter(|c| !c.is_control()).take(40).collect::<String>().trim().into();
        let key = key.trim();
        if p.id != OWN && (key.len() < 12 || !key.is_ascii() || key.contains(char::is_whitespace)) {
            return Err("Вставьте ключ целиком, без пробелов.".into());
        }
        let url = if p.id == OWN { address(url)? } else { p.url.into() };
        // Защита должна знать, куда ведёт это подключение, раньше первого запроса.
        crate::guard::links::expect(id, &url, &label);
        let rows = self.ask(p, id, &url, key)?;
        if !key.is_empty() {
            std::fs::write(self.file(id), (self.seal)(id, key.as_bytes())?).map_err(|e| format!("Ключ не сохранился: {e}"))?;
        } else {
            let _ = wipe(self.seal, id, &self.file(id));
        }
        let mut models: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
        fill(p, &mut models);
        let was = self.link(id).map(|l| l.model).filter(|m| models.contains(m));
        // Бесплатная модель — первой, если она отвечает: платную человек выберет сам.
        let model = was.or_else(|| free(p, id, &url, key)).unwrap_or_else(|| first(p, &rows));
        let l = Link { id: id.into(), label, url, model, models };
        self.links.edit(|all| {
            all.retain(|x| x.id != l.id);
            all.push(l.clone());
        })?;
        self.ready.lock().unwrap().remove(id);
        Ok(l)
    }

    pub fn pick(&self, id: &str, model: &str) -> Result<(), String> {
        self.ready.lock().unwrap().remove(id);
        self.links.edit(|all| match all.iter_mut().find(|l| l.id == id && l.models.iter().any(|m| m == model)) {
            Some(l) => {
                l.model = model.into();
                Ok(())
            }
            None => Err("Такой модели у этого поставщика нет.".to_string()),
        })?
    }

    pub fn forget(&self, id: &str) -> Result<(), String> {
        provider(id).ok_or("Такого поставщика нет.")?; // имя входит в путь файла с ключом
        self.ready.lock().unwrap().remove(id);
        wipe(self.seal, id, &self.file(id)).map_err(|e| format!("Ключ не удалился: {e}"))?;
        self.links.edit(|all| all.retain(|l| l.id != id))
    }

    /// Готовая связь с выбранной моделью поставщика.
    pub fn llm(&self, id: &str) -> Result<(Arc<Llm>, String), String> {
        if let Some(x) = self.ready.lock().unwrap().get(id) {
            return Ok(x.clone());
        }
        let (l, p) = (self.link(id).ok_or("Этот поставщик больше не подключён. Выберите другую модель в настройках.")?, provider(id).ok_or("Такого поставщика нет.")?);
        let made = (Arc::new(Llm::cloud(id, p.name, l.url.clone(), self.key(id)?, l.model.clone())), l.name());
        self.ready.lock().unwrap().insert(id.into(), made.clone());
        Ok(made)
    }

    /// Для окна: кого можно подключить и кто уже подключён.
    pub fn show(&self, claude: bool) -> Value {
        json!({
            "all": ALL.iter().map(|p| json!({"id": p.id, "name": p.name, "site": p.site})).collect::<Vec<_>>(),
            "on": self.all().iter().map(|l| json!({"id": l.id, "name": l.who(), "label": l.label, "group": crate::guard::links::base(&l.id), "url": if crate::guard::links::base(&l.id) == OWN { &l.url } else { "" }, "model": l.model, "models": l.models}))
                .chain(claude.then(|| json!({"id": CLAUDE_ID, "name": "Claude", "url": "", "model": "", "models": [], "note": CLAUDE.map(|c| c.1).join(", ")}))).collect::<Vec<_>>(),
        })
    }
}

impl Link {
    /// «OpenAI» или «OpenAI (Работа)»
    pub fn who(&self) -> String {
        let n = provider(&self.id).map_or("Свой сервер", |p| p.name);
        if self.label.is_empty() { n.into() } else { format!("{n} ({})", self.label) }
    }
    /// «OpenAI: gpt-5»
    pub fn name(&self) -> String {
        format!("{}: {}", self.who(), self.model.trim_start_matches("models/"))
    }
}
