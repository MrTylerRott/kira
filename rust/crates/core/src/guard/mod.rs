//! AI Connection Guard в Кире. Сама защита — крейт `kira-guard`: он не знает ни названий нейросетей, ни языка окна.
//! Здесь то, что знает только Кира: какие у неё подключения (links), какие сведения уходят (data), просьбы голосом (voice) и слова.

pub use kira_guard::{center, door, dress, geo, install, installed, journal, keep, meter, policy, probe, profile, registry, road, sim, state, tunnel, upstream, watch, way};
pub mod data;
pub mod links;
pub mod voice;

use crate::llm::Trouble;
use policy::{Held, Status, Verdict, Whose};
use std::sync::LazyLock;

/// Можно ли начинать. Идёт проверка — немного подождём её. Ошибка — слова для человека.
pub fn permit(id: &str) -> Result<(), Trouble> {
    kira_guard::permit(id).map_err(|v| Trouble::Guard(words(&v, id)))
}
/// Почему подключение закрыто сейчас; None — открыто, и дело не в защите.
pub fn reason(id: &str) -> Option<String> {
    kira_guard::shut(id).map(|v| words(&v, id))
}
/// Связь оборвалась: по вине защиты или сама. other — слова на второй случай.
pub fn broke(id: &str, other: impl Into<String>) -> Trouble {
    if id.is_empty() {
        return Trouble::Off(other.into());
    }
    reason(id).map_or_else(|| Trouble::Off(other.into()), Trouble::Guard)
}

/// Страны: код, по-русски, по-английски.
pub static LANDS: LazyLock<Vec<(String, String, String)>> = LazyLock::new(|| serde_json::from_str(include_str!("../../data/countries.json")).expect("data/countries.json"));
/// Название страны по коду.
pub fn land(code: &str) -> String {
    LANDS.iter().find(|l| l.0 == code).map_or_else(|| code.to_string(), |l| l.1.clone())
}
/// Почему подключение не работает.
pub fn words(v: &Verdict, id: &str) -> String {
    let name = links::name(id);
    let stop = format!("{name}: приостановлено защитой подключений.");
    let place = || land(v.country.as_deref().unwrap_or(""));
    match v.status {
        Status::BlockedCountry => match v.whose {
            Some(Whose::Official) => format!("{name}: по сведениям поставщика, он не работает в стране вашего подключения: {}.", place()),
            Some(Whose::Empty) => format!("{stop} Список разрешённых стран пуст."),
            Some(Whose::NotAllowed) => format!("{stop} Страны подключения нет в списке разрешённых: {}.", place()),
            _ => format!("{stop} Страна подключения: {}.", place()),
        },
        Status::NoVpn => format!("{stop} Подключение идёт не через VPN."),
        Status::Untrusted => format!("{stop} Этой сети нет среди доверенных."),
        Status::BlockedIp => format!("{stop} Внешний адрес не подходит под ваши правила."),
        Status::BlockedDns => format!("{stop} Серверы DNS не из вашего списка."),
        Status::Waiting => format!("{stop} {} Чтобы продолжить, нажмите «Возобновить» в разделе AI Connection Guard или скажите «возобнови подключения».", waits(v.held)),
        Status::ManuallyPaused => format!("{name}: остановлено вами. Возобновить можно в разделе AI Connection Guard."),
        Status::LocalOnly => format!("{name}: недоступно, включён полностью локальный режим."),
        Status::Offline => "Нет интернета.".into(),
        Status::UnknownLocation | Status::Error => format!("{stop} Не удалось проверить сеть."),
        _ => format!("{stop} Проверяю сеть. Повторите через несколько секунд."),
    }
}
/// Чего ждём.
pub fn waits(h: Option<Held>) -> &'static str {
    match h {
        Some(Held::Ip) => "Сменился внешний адрес.",
        Some(Held::Country) => "Сменилась страна подключения.",
        Some(Held::Dns) => "Сменились серверы DNS.",
        _ => "Сеть сменилась и прошла проверку.",
    }
}
