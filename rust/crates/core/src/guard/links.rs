//! Подключения Киры для реестра защиты: нейросети, службы и сервер моделей. Названия поставщиков есть только здесь и в списке `cloud`.

use super::registry::{self, Auth, Control, Kind, Link, Place};
use std::sync::Mutex;

/// Нейросеть, как её называет человек: имя группы и слово.
pub const GROUPS: [(&str, &str); 12] = [("claude", "Claude"), ("openai", "OpenAI"), ("gemini", "Google Gemini"), ("groq", "Groq"), ("deepseek", "DeepSeek"), ("openrouter", "OpenRouter"), ("mistral", "Mistral"), ("xai", "xAI Grok"), ("zai", "Z.ai GLM"), ("own", "Свой сервер"), ("server", "Модель на сервере"), ("kira", "Кира")];
pub fn group_name(g: &str) -> &'static str {
    GROUPS.iter().find(|x| x.0 == g).map_or("Нейросеть", |x| x.1)
}
/// Служебные обращения самой Киры: имя, слова и делается ли это только по просьбе.
pub const SERVICES: [(&str, &str, &str, bool); 4] = [
    ("update", "Обновления Киры", "github.com", false),
    ("geo", "База стран", "download.db-ip.com", false),
    ("models", "Скачивание моделей и движков", "huggingface.co", true),
    ("site", "Проверка адреса сайта", "", true),
];
/// Подписка без ключа: имя подключения, группа, слова, главный сервер.
const PLANS: [(&str, &str, &str, &str); 2] = [("claude-plan", "claude", "Claude по подписке", "api.anthropic.com"), ("chatgpt", "openai", "ChatGPT по подписке", "api.openai.com")];

/// «openai.2» — второй ключ того же поставщика.
pub fn base(id: &str) -> &str {
    id.split('.').next().unwrap_or(id)
}
/// Группа подключения, даже если его сейчас нет: прошлые записи монитора тоже надо подписать.
pub fn group(id: &str) -> &str {
    PLANS.iter().find(|p| p.0 == id).map_or(base(id), |p| p.1)
}
/// Как назвать подключение человеку.
pub fn name(id: &str) -> String {
    if let Some(l) = registry::get(id) {
        return l.name.clone();
    }
    if let Some(p) = PLANS.iter().find(|p| p.0 == id) {
        return p.2.into();
    }
    if let Some(s) = SERVICES.iter().find(|s| s.0 == id) {
        return s.1.into();
    }
    group_name(base(id)).into()
}
/// Все нейросети из этих групп среди подключённых.
pub fn of_groups(groups: &[&str]) -> Vec<String> {
    registry::all().iter().filter(|l| l.kind == Kind::Ai && groups.contains(&l.group.as_str())).map(|l| l.id.to_string()).collect()
}
/// «Claude, OpenAI»: без повторов одной нейросети.
pub fn groups_of(ids: &[&str]) -> String {
    let mut n: Vec<&str> = vec![];
    for id in ids {
        let t = group_name(group(id));
        if !n.contains(&t) { n.push(t) }
    }
    n.join(", ")
}

fn host(url: &str) -> String {
    let h = url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or("");
    let h = h.rsplit_once('@').map_or(h, |x| x.1);
    if h.starts_with('[') { h.split(']').next().unwrap_or("").trim_start_matches('[').into() } else { h.split(':').next().unwrap_or("").into() }
}
pub fn place(url: &str) -> Place {
    registry::place_of(&host(url))
}
pub fn plan(id: &str) -> Link {
    let p = PLANS.iter().find(|p| p.0 == id).expect("подписка");
    Link { id: registry::id(id), group: p.1.into(), group_name: group_name(p.1).into(), name: p.2.into(), host: p.3.into(), auth: Auth::Plan, process: id == "claude-plan", ..Default::default() }
}
/// Подключение по ключу. label — как назвал его человек.
pub fn keyed(id: &str, url: &str, label: &str) -> Link {
    let g = base(id);
    let n = group_name(g);
    Link { id: registry::id(id), group: g.into(), group_name: n.into(), name: if !label.is_empty() { format!("{n}: {label}") } else if g == "own" { n.into() } else { format!("{n} по ключу") }, host: host(url), auth: Auth::Key, place: place(url), custom: g == "own", ..Default::default() }
}
/// Подключение ещё только проверяется: реестр должен знать, где стоит его сервер.
pub fn expect(id: &str, url: &str, label: &str) {
    let l = keyed(id, url, label);
    if let Some(g) = super::center::here().filter(|_| registry::get(id).is_none_or(|x| x.host != l.host)) {
        let mut all: Vec<Link> = registry::all().iter().filter(|x| x.id != l.id).map(|x| (**x).clone()).collect();
        all.push(l);
        g.sync(all);
    }
}
pub fn services() -> impl Iterator<Item = Link> {
    SERVICES.iter().map(|s| Link { id: registry::id(s.0), group: "kira".into(), group_name: group_name("kira").into(), name: s.1.into(), host: s.2.into(), kind: Kind::Service { by_request: s.3 }, ..Default::default() })
}

/// Сервер, который отвечает на просьбы вместо встроенной модели: Strata, LM Studio, Ollama или адрес человека.
static SERVER: Mutex<Option<Link>> = Mutex::new(None);
pub fn server() -> Option<Link> {
    SERVER.lock().unwrap().clone()
}
/// Записать, где на самом деле считает модель. here — на этом ли компьютере: адрес 127.0.0.1 этого не обещает.
/// Возвращает, уходит ли просьба за его пределы.
pub fn serve(url: &str, model: &str, here: bool) -> bool {
    let at = place(url);
    let aside = at == Place::Device && !here;
    let l = Link {
        id: registry::id("server"), group: "server".into(), group_name: group_name("server").into(), name: model.trim_start_matches("models/").into(), host: host(url), place: if aside { Place::Internet } else { at }, custom: true,
        // Облачной моделью Ollama управляет сама Ollama: просьбу можно не отправить, а её соединения отсюда не видны.
        control: if aside { Control::Partial } else { Control::Full }, ..Default::default()
    };
    let far = l.place != Place::Device;
    let mut s = SERVER.lock().unwrap();
    if s.as_ref() != Some(&l) {
        *s = Some(l.clone());
        drop(s);
        // Реестр узнаёт сразу, не дожидаясь окна: разрешение спросят в следующей строке.
        if let Some(g) = super::center::here() {
            let mut all: Vec<Link> = registry::all().iter().filter(|x| x.id != "server").map(|x| (**x).clone()).collect();
            all.push(l);
            g.sync(all);
        }
    }
    far
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accounts_and_places() {
        let a = keyed("openai.2", "https://api.openai.com/v1", "Работа");
        assert_eq!((a.group.as_str(), a.name.as_str(), a.host.as_str(), a.place), ("openai", "OpenAI: Работа", "api.openai.com", Place::Internet));
        assert_eq!(keyed("own", "http://192.168.1.5:8080/v1", "").place, Place::Lan);
        assert_eq!(keyed("own", "http://[::1]:8080/v1", "").place, Place::Device);
        assert_eq!((group("claude-plan"), name("chatgpt").as_str(), groups_of(&["claude", "claude-plan", "openai.3"]).as_str()), ("claude", "ChatGPT по подписке", "Claude, OpenAI"));
        assert!(GROUPS.iter().all(|g| super::super::super::cloud::ALL.iter().any(|p| p.id == g.0) || ["server", "kira"].contains(&g.0)));
        assert!(super::super::super::cloud::ALL.iter().all(|p| GROUPS.iter().any(|g| g.0 == p.id)));
    }
}
