//! Реестр подключений: кто и куда может выходить в сеть. Наполняет его программа; ни одного названия сервиса здесь нет.
//!
//! Подключение, о котором реестр не знает, считается облачным ИИ в интернете: ошибка в списке закрывает доступ, а не открывает.

use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::sync::{Arc, RwLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// нейросеть: просьбы, вход, список моделей
    #[default]
    Ai,
    /// служебное: обновления, скачивание моделей. by_request — только когда попросил человек
    Service { by_request: bool },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Auth {
    /// вход по подписке
    Plan,
    Key,
    #[default]
    Open,
}
/// Где стоит сервер. Решает адрес, а не название.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// этот компьютер
    Device,
    /// домашняя или рабочая сеть
    Lan,
    #[default]
    Internet,
}
/// Насколько защита управляет подключением.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    /// все соединения идут через дверь: можно не пустить и оборвать
    #[default]
    Full,
    /// просьбу можно не отправить и отменить, но дальше в сеть ходит чужая программа сама
    Partial,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Link {
    pub id: &'static str,
    /// поставщик: у него может быть несколько подключений
    pub group: String,
    pub group_name: String,
    pub name: String,
    /// главный сервер
    pub host: String,
    pub kind: Kind,
    pub auth: Auth,
    pub place: Place,
    /// адрес задал человек: он может вести и в домашнюю сеть
    pub custom: bool,
    /// запросы делает отдельная программа, которую запускаем мы
    pub process: bool,
    pub control: Control,
}

static ALL: RwLock<Vec<Arc<Link>>> = RwLock::new(Vec::new());
static NAMES: RwLock<Vec<&'static str>> = RwLock::new(Vec::new());

/// Вечное имя. Имён столько, сколько подключений у человека, поэтому словарь не растёт.
pub fn id(name: &str) -> &'static str {
    if let Some(n) = NAMES.read().unwrap().iter().find(|n| **n == name) {
        return n;
    }
    let mut all = NAMES.write().unwrap();
    if let Some(n) = all.iter().find(|n| **n == name) {
        return n;
    }
    let n: &'static str = Box::leak(name.to_string().into_boxed_str());
    all.push(n);
    n
}
/// Имя, если оно уже встречалось: чужую строку в словарь не добавляем.
pub fn known(name: &str) -> Option<&'static str> {
    NAMES.read().unwrap().iter().find(|n| **n == name).copied()
}
/// Заменить список целиком.
pub fn set(links: Vec<Link>) {
    links.iter().for_each(|l| { id(l.id); });
    *ALL.write().unwrap() = links.into_iter().map(Arc::new).collect();
}
pub fn all() -> Vec<Arc<Link>> {
    ALL.read().unwrap().clone()
}
pub fn get(id: &str) -> Option<Arc<Link>> {
    ALL.read().unwrap().iter().find(|l| l.id == id).cloned()
}
pub fn place(id: &str) -> Place {
    ALL.read().unwrap().iter().find(|l| l.id == id).map_or(Place::Internet, |l| l.place)
}

/// Адрес внутри домашней или рабочей сети.
pub fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_link_local() || (a.octets()[0] == 100 && (64..128).contains(&a.octets()[1])),
        IpAddr::V6(a) => a.to_ipv4_mapped().map_or(a.segments()[0] & 0xfe00 == 0xfc00 || a.segments()[0] & 0xffc0 == 0xfe80, |a| private(IpAddr::V4(a))),
    }
}
/// Где стоит сервер с таким адресом или именем. Имя, о котором ничего не известно, — интернет: так безопаснее.
pub fn place_of(host: &str) -> Place {
    let h = host.trim().trim_matches(['[', ']']).trim_end_matches('.').to_lowercase();
    if let Ok(ip) = h.parse::<IpAddr>() {
        let ip = match ip { IpAddr::V6(a) => a.to_ipv4_mapped().map_or(ip, IpAddr::V4), _ => ip };
        return if ip.is_loopback() || ip.is_unspecified() { Place::Device } else if private(ip) { Place::Lan } else { Place::Internet };
    }
    if h == "localhost" || h.ends_with(".localhost") {
        Place::Device
    } else if !h.is_empty() && (!h.contains('.') || [".local", ".lan", ".home.arpa", ".internal"].iter().any(|s| h.ends_with(s))) {
        Place::Lan
    } else {
        Place::Internet
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_place_is_decided_by_the_address() {
        for (h, p) in [("127.0.0.1", Place::Device), ("[::1]", Place::Device), ("localhost", Place::Device), ("192.168.1.5", Place::Lan), ("10.8.0.1", Place::Lan), ("100.100.1.1", Place::Lan), ("fd00::1", Place::Lan), ("nas", Place::Lan), ("nas.local", Place::Lan), ("box.home.arpa", Place::Lan), ("8.8.8.8", Place::Internet), ("api.example.com", Place::Internet), ("192.168.1.5.example.com", Place::Internet), ("::ffff:127.0.0.1", Place::Device), ("", Place::Internet)] {
            assert_eq!(place_of(h), p, "{h}");
        }
    }
    #[test]
    fn names_live_forever_and_do_not_repeat() {
        let a = id("registry-test-x");
        assert!(std::ptr::eq(a, id(&String::from("registry-test-x"))) && known("registry-test-y").is_none());
        assert_eq!(place("registry-test-y"), Place::Internet);
    }
}
