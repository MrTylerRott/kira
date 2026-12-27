//! Правила: можно ли подключению работать при таком состоянии сети. Ни сети, ни часов, ни названий сервисов здесь нет — только решение.
//!
//! Порядок один для всех: локальный режим → остановлено человеком → не под защитой → состояние проверки → нарушение →
//! неизвестность → ждём согласия. Чем раньше причина, тем она главнее.

use super::registry::{Kind, Link, Place};
use super::road::{among, tidy as ranges, Roads, Trust, Way, Wire};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::IpAddr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// только через VPN
    Vpn,
    /// везде, кроме выбранных стран
    #[default]
    Block,
    /// только из выбранных стран
    Allow,
    /// только из доверенных сетей
    Trusted,
    /// только с указанных адресов
    IpLock,
    /// никаких внешних подключений
    LocalOnly,
    /// человек сам собирает условия
    Custom,
}
/// Условия, которые проверяются. Режим включает своё, остальные человек добавляет сам.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checks {
    pub vpn: bool,
    pub block: bool,
    pub allow: bool,
    pub nets: bool,
    pub ips: bool,
    /// учитывать, где работает сам поставщик
    pub official: bool,
    /// сменился внешний адрес — ждать согласия
    pub ip_change: bool,
    pub country_change: bool,
    /// доверенные DNS; список пуст — ждать согласия при любой смене
    pub dns: bool,
}
impl Checks {
    pub fn of(m: Mode) -> Checks {
        let c = Checks::default();
        match m {
            Mode::Vpn => Checks { vpn: true, ..c },
            Mode::Block => Checks { block: true, ..c },
            Mode::Allow => Checks { allow: true, ..c },
            Mode::Trusted => Checks { nets: true, ..c },
            Mode::IpLock => Checks { ips: true, ..c },
            Mode::LocalOnly | Mode::Custom => c,
        }
    }
    pub fn and(self, b: Checks) -> Checks {
        Checks { vpn: self.vpn | b.vpn, block: self.block | b.block, allow: self.allow | b.allow, nets: self.nets | b.nets, ips: self.ips | b.ips, official: self.official | b.official, ip_change: self.ip_change | b.ip_change, country_change: self.country_change | b.country_change, dns: self.dns | b.dns }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// остановить и ответить локальной моделью
    Local,
    /// остановить и ждать
    Wait,
    /// не останавливать, только сказать
    Warn,
}
/// Что делать, когда подключение снова можно использовать.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Back {
    /// вернуться само, как только проверка прошла
    #[default]
    Auto,
    /// спросить
    Ask,
    /// ждать, пока человек сам не вернёт
    Stay,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// все облачные нейросети, и новые тоже
    #[default]
    All,
    /// только отмеченные
    Chosen,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    #[default]
    Common,
    Own,
    /// без защиты
    Off,
    /// никогда не выходить в сеть
    Never,
}
/// Свои правила одного подключения. Действуют при Use::Own; доверенные сети, адреса и DNS — общие на всех.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub by: Use,
    pub checks: Checks,
    pub blocked: Vec<String>,
    pub allowed: Vec<String>,
    pub fail_open: Option<bool>,
    pub on_blocked: Option<Action>,
    pub back: Option<Back>,
    /// какая модель отвечает вместо этого подключения
    pub local: Option<String>,
    /// не сообщать о нём
    pub quiet: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub on: bool,
    pub mode: Mode,
    /// дополнительные условия при любом режиме, а в Custom — единственные
    pub also: Checks,
    pub blocked: Vec<String>,
    pub allowed: Vec<String>,
    /// каким VPN доверяем; пусто — любому
    pub vpns: Vec<String>,
    pub nets: Vec<Trust>,
    pub ips_ok: Vec<String>,
    pub ips_no: Vec<String>,
    pub dns: Vec<String>,
    pub scope: Scope,
    /// отмеченные подключения при Scope::Chosen
    pub links: Vec<String>,
    /// новые подключения отмечать сразу
    pub fresh: bool,
    pub each: BTreeMap<String, Own>,
    /// None — перейти на локальную модель, если она есть, иначе ждать
    pub action: Option<Action>,
    /// состояние сети неизвестно — пропускать
    pub fail_open: bool,
    /// обрывать то, что уже идёт
    pub cancel: bool,
    pub back: Back,
    /// в локальном режиме пускать к серверам домашней сети
    pub lan: bool,
    /// в локальном режиме пускать к сайтам по просьбе человека: поиск, скачивание моделей
    pub web: bool,
    /// служебные обращения без просьбы человека: обновления и база стран
    pub service: bool,
    /// аварийная остановка: сама не снимается и переживает перезапуск
    pub stop: bool,
    /// остановлены по отдельности
    pub stopped: Vec<String>,
    /// защита приостановлена человеком до этого времени, мс от 1970
    pub nap: u64,
}
impl Default for Rules {
    fn default() -> Self {
        Rules {
            on: false, mode: Mode::Block, also: Checks::default(), blocked: vec![], allowed: vec![], vpns: vec![], nets: vec![], ips_ok: vec![], ips_no: vec![], dns: vec![], scope: Scope::All, links: vec![], fresh: true, each: Default::default(),
            action: None, fail_open: false, cancel: true, back: Back::Auto, lan: false, web: false, service: true, stop: false, stopped: vec![], nap: 0,
        }
    }
}

/// Что известно об одном виде адресов.
#[derive(Clone, Debug, PartialEq)]
pub enum Family {
    /// этим видом компьютер в интернет не ходит
    Absent,
    /// ходит, но откуда — узнать не вышло или не спрашивали
    Unknown,
    In(String),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Net {
    /// программа только запустилась
    New,
    /// сеть изменилась, проверка ещё не началась
    Changed,
    Checking,
    Offline,
    Known { v4: Family, v6: Family },
    /// проверка сломалась
    Failed,
}
/// Одна из двух дорог: страна и адрес за ней, интерфейс.
#[derive(Clone, Debug, PartialEq)]
pub struct Side<'a> {
    pub family: Family,
    pub ip: Option<IpAddr>,
    pub way: Option<&'a Way>,
}
/// Чего ждём от человека.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    Network,
    Ip,
    Country,
    Dns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Status {
    /// защита это подключение не проверяет
    Disabled,
    Initializing,
    Checking,
    NetworkChanged,
    Allowed,
    BlockedCountry,
    NoVpn,
    Untrusted,
    BlockedIp,
    BlockedDns,
    UnknownLocation,
    Offline,
    /// сеть подходит, но человек просил без него не возвращаться
    Waiting,
    LocalOnly,
    ManuallyPaused,
    Error,
}
impl Status {
    /// Проверка ещё идёт: решение вот-вот будет.
    pub fn busy(self) -> bool {
        matches!(self, Status::Initializing | Status::Checking | Status::NetworkChanged)
    }
    /// Сеть нарушает правило, и это известно точно.
    pub fn breach(self) -> bool {
        matches!(self, Status::BlockedCountry | Status::NoVpn | Status::Untrusted | Status::BlockedIp | Status::BlockedDns)
    }
}
/// Чьё правило о стране не пустило.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Whose {
    Blocked,
    NotAllowed,
    /// список разрешённых стран пуст
    Empty,
    /// поставщик сам не работает в этой стране
    Official,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Verdict {
    pub status: Status,
    pub allow: bool,
    /// по каким видам адресов можно соединяться
    pub v4: bool,
    pub v6: bool,
    pub country: Option<String>,
    pub whose: Option<Whose>,
    pub held: Option<Held>,
    /// остановлено, и отвечать должна локальная модель
    pub local: bool,
}
impl Verdict {
    pub fn yes(status: Status) -> Self {
        Verdict { status, allow: true, v4: true, v6: true, country: None, whose: None, held: None, local: false }
    }
    pub fn no(status: Status, local: bool) -> Self {
        Verdict { status, allow: false, v4: false, v6: false, country: None, whose: None, held: None, local }
    }
}

/// Действующие правила одного подключения: общие, свои и главные сведены в одно. Это и показывается человеку.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Policy<'a> {
    pub checks: Checks,
    pub blocked: &'a [String],
    pub allowed: &'a [String],
    pub vpns: &'a [String],
    pub nets: &'a [Trust],
    pub ips_ok: &'a [String],
    pub ips_no: &'a [String],
    pub dns: &'a [String],
    pub fail_open: bool,
    pub action: Action,
    pub back: Back,
}
impl Policy<'_> {
    /// Нужен ли ответ из интернета: страну и внешний адрес на месте не узнать.
    pub fn asks(&self) -> bool {
        let c = self.checks;
        c.allow || c.ips || c.official || c.ip_change || c.country_change || (c.block && !self.blocked.is_empty()) || !self.ips_no.is_empty()
    }
    /// Условий нет: защищать по сути нечем.
    pub fn idle(&self) -> bool {
        let c = self.checks;
        !(c.vpn || c.allow || c.nets || c.ips || c.official || c.ip_change || c.country_change || c.dns || (c.block && !self.blocked.is_empty()) || !self.ips_no.is_empty())
    }
    /// Чем эта дорога нарушает правила. None — ничем.
    fn against(&self, s: &Side, dns: &[IpAddr], official: Option<&[String]>) -> Option<(Status, Option<Whose>)> {
        let c = self.checks;
        if c.vpn && !s.way.is_some_and(|w| w.face.kind == Wire::Vpn && (self.vpns.is_empty() || self.vpns.contains(&w.face.name))) {
            return Some((Status::NoVpn, None));
        }
        if c.nets && !s.way.is_some_and(|w| self.nets.iter().any(|t| t.fits(w))) {
            return Some((Status::Untrusted, None));
        }
        if c.dns && !self.dns.is_empty() && !(!dns.is_empty() && dns.iter().all(|d| among(self.dns, *d))) {
            return Some((Status::BlockedDns, None));
        }
        if let Family::In(at) = &s.family {
            if c.block && self.blocked.contains(at) {
                return Some((Status::BlockedCountry, Some(Whose::Blocked)));
            }
            if c.allow && !self.allowed.contains(at) {
                return Some((Status::BlockedCountry, Some(if self.allowed.is_empty() { Whose::Empty } else { Whose::NotAllowed })));
            }
            if c.official && official.is_some_and(|o| !o.contains(at)) {
                return Some((Status::BlockedCountry, Some(Whose::Official)));
            }
        }
        if let Some(ip) = s.ip {
            if among(self.ips_no, ip) || (c.ips && !among(self.ips_ok, ip)) {
                return Some((Status::BlockedIp, None));
            }
        }
        let lands = c.allow || c.official || c.country_change || (c.block && !self.blocked.is_empty());
        let ips = c.ips || c.ip_change || !self.ips_no.is_empty();
        ((lands && !matches!(s.family, Family::In(_))) || (ips && s.ip.is_none())).then_some((Status::UnknownLocation, None))
    }
}

impl Rules {
    /// Правила, общие для всех, без главных запретов.
    fn common(&self, has_local: bool) -> Policy<'_> {
        Policy {
            checks: Checks::of(self.mode).and(self.also), blocked: &self.blocked, allowed: &self.allowed, vpns: &self.vpns, nets: &self.nets, ips_ok: &self.ips_ok, ips_no: &self.ips_no, dns: &self.dns,
            fail_open: self.fail_open, action: self.action.unwrap_or(if has_local { Action::Local } else { Action::Wait }), back: self.back,
        }
    }
    /// Какие правила действуют для подключения. None — защита его не проверяет.
    pub fn policy(&self, id: &str, link: Option<&Link>, has_local: bool) -> Option<Policy<'_>> {
        if !self.on || self.mode == Mode::LocalOnly {
            return None;
        }
        let own = self.each.get(id);
        let common = self.common(has_local);
        match own.map_or(Use::Common, |r| r.by) {
            Use::Off | Use::Never => None,
            Use::Own => own.map(|r| Policy { checks: r.checks, blocked: &r.blocked, allowed: &r.allowed, fail_open: r.fail_open.unwrap_or(common.fail_open), action: r.on_blocked.unwrap_or(common.action), back: r.back.unwrap_or(common.back), ..common }),
            Use::Common => {
                // Обычные условия — о выходе в интернет. Сервер дома и служебные обращения под них попадают, только если человек задал им свои.
                let ai = link.is_none_or(|l| l.kind == Kind::Ai && l.place == Place::Internet);
                (ai && (self.scope == Scope::All || self.links.iter().any(|x| x == id))).then_some(common)
            }
        }
    }
    pub fn guarded(&self, id: &str, link: Option<&Link>) -> bool {
        self.policy(id, link, false).is_some()
    }
    /// Главные запреты: им не помешает ни одно разрешение.
    fn above(&self, id: &str, link: Option<&Link>, has_local: bool) -> Option<Verdict> {
        let (place, kind) = link.map_or((Place::Internet, Kind::Ai), |l| (l.place, l.kind));
        if place == Place::Device {
            return Some(Verdict::yes(Status::Disabled)); // за пределы компьютера ничего не уходит
        }
        if self.on && self.mode == Mode::LocalOnly {
            let may = match kind { Kind::Service { by_request } => by_request && self.web, Kind::Ai => place == Place::Lan && self.lan };
            return Some(if may { Verdict::yes(Status::Disabled) } else { Verdict::no(Status::LocalOnly, true) });
        }
        if self.each.get(id).is_some_and(|r| r.by == Use::Never) {
            return Some(Verdict::no(Status::LocalOnly, true));
        }
        if matches!(kind, Kind::Service { by_request: false }) && (self.stop || !self.service) {
            return Some(Verdict::no(Status::ManuallyPaused, false));
        }
        (kind == Kind::Ai && (self.stop || self.stopped.iter().any(|x| x == id))).then(|| Verdict::no(Status::ManuallyPaused, has_local))
    }
    /// Решение. sides — дороги IPv4 и IPv6; official — где поставщик работает по его словам; awake — защита не на паузе.
    #[allow(clippy::too_many_arguments)]
    pub fn decide(&self, id: &str, link: Option<&Link>, net: &Net, sides: [Side; 2], dns: &[IpAddr], official: Option<&[String]>, has_local: bool, awake: bool) -> Verdict {
        if let Some(v) = self.above(id, link, has_local) {
            return v;
        }
        let Some(p) = self.policy(id, link, has_local).filter(|_| awake) else { return Verdict::yes(Status::Disabled) };
        if p.idle() {
            return Verdict::yes(Status::Allowed);
        }
        let local = p.action == Action::Local || (p.action == Action::Warn && has_local);
        // «Только предупредить» — о нарушении. Работать вслепую разрешает отдельная настройка.
        let blind = |s: Status| if p.fail_open { Verdict::yes(s) } else { Verdict::no(s, local) };
        match net {
            Net::New => return blind(Status::Initializing),
            Net::Changed => return blind(Status::NetworkChanged),
            Net::Checking => return blind(Status::Checking),
            Net::Failed => return blind(Status::Error),
            // Без интернета запрос и так не уйдёт, но сеть может появиться раньше проверки.
            Net::Offline => return blind(Status::Offline),
            Net::Known { .. } => {}
        }
        let real = |s: &Side| s.family != Family::Absent;
        let bad = |s: &Side| p.against(s, dns, official);
        let [a, b] = &sides;
        let (x, y) = (bad(a), bad(b));
        let (ok4, ok6) = (real(a) && x.is_none(), real(b) && y.is_none());
        if ok4 || ok6 {
            // Второй вид адресов под запретом или не проверен: соединяемся только по первому.
            return Verdict { v4: ok4, v6: ok6, ..Verdict::yes(Status::Allowed) };
        }
        if !real(a) && !real(b) {
            return blind(Status::Offline);
        }
        let found = [(a, x), (b, y)].into_iter().filter(|(s, _)| real(s)).filter_map(|(s, r)| r.map(|r| (s, r))).collect::<Vec<_>>();
        let Some((s, (status, whose))) = found.iter().find(|f| f.1 .0.breach()) else {
            // При Fail Open неизвестная дорога открыта, обе разом.
            return blind(Status::UnknownLocation);
        };
        let country = match &s.family { Family::In(c) if *status == Status::BlockedCountry => Some(c.clone()), _ => None };
        let v = if p.action == Action::Warn { Verdict::yes(*status) } else { Verdict::no(*status, local) };
        Verdict { country, whose: *whose, ..v }
    }
    /// Нужны ли подключению проверки адреса в интернете.
    pub fn asks(&self, id: &str, link: Option<&Link>) -> bool {
        self.policy(id, link, false).is_some_and(|p| p.asks())
    }
    /// Привести списки в порядок.
    pub fn tidy(&mut self) {
        (self.blocked, self.allowed) = (tidy(&self.blocked), tidy(&self.allowed));
        for r in self.each.values_mut() {
            (r.blocked, r.allowed) = (tidy(&r.blocked), tidy(&r.allowed));
        }
        for l in [&mut self.ips_ok, &mut self.ips_no, &mut self.dns] {
            *l = ranges(l);
        }
        for l in [&mut self.links, &mut self.stopped, &mut self.vpns] {
            let mut seen = vec![];
            l.retain(|x| !x.is_empty() && !seen.contains(x) && { seen.push(x.clone()); true });
        }
    }
}
/// Обе дороги из того, что известно.
pub fn sides<'a>(net: &Net, ips: (Option<IpAddr>, Option<IpAddr>), roads: &'a Roads) -> [Side<'a>; 2] {
    let (a, b) = match net { Net::Known { v4, v6 } => (v4.clone(), v6.clone()), _ => (Family::Unknown, Family::Unknown) };
    [Side { family: a, ip: ips.0, way: roads.v4.as_ref() }, Side { family: b, ip: ips.1, way: roads.v6.as_ref() }]
}

/// Коды стран в порядок: большие буквы, без повторов, только похожее на код.
pub fn tidy(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for c in list.iter().map(|c| c.trim().to_uppercase()) {
        if c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase()) && c != "ZZ" && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::registry::Auth;
    use super::super::road::Face;
    use super::*;
    fn list(l: &[&str]) -> Vec<String> {
        l.iter().map(|x| x.to_string()).collect()
    }
    fn block(l: &[&str]) -> Rules {
        Rules { on: true, blocked: list(l), ..Default::default() }
    }
    fn at(c: &str) -> Net {
        Net::Known { v4: Family::In(c.into()), v6: Family::Absent }
    }
    fn way(kind: Wire, name: &str, addr: &str) -> Way {
        Way { addr: addr.parse().unwrap(), face: Face { name: name.into(), title: name.into(), kind }, gate: None, mac: String::new() }
    }
    fn home() -> Roads {
        Roads { v4: Some(way(Wire::Wifi, "wlan0", "192.168.1.7")), ..Default::default() }
    }
    fn link(kind: Kind, place: Place) -> Link {
        Link { id: "x", auth: Auth::Key, kind, place, ..Default::default() }
    }
    /// Решение для облачного подключения без записи в реестре.
    fn ask(r: &Rules, n: &Net, ips: (&str, &str), roads: &Roads, id: &str) -> Verdict {
        let ip = |s: &str| s.parse().ok();
        r.decide(id, None, n, sides(n, (ip(ips.0), ip(ips.1)), roads), &roads.dns, None, false, true)
    }
    fn say(r: &Rules, n: &Net, id: &str) -> (Status, bool) {
        let v = ask(r, n, ("8.8.8.8", ""), &home(), id);
        assert_eq!(v.allow, v.v4 || v.v6);
        (v.status, v.allow)
    }
    #[test]
    fn nothing_is_chosen_for_the_human() {
        let r = Rules::default();
        assert!(!r.on && r.blocked.is_empty() && r.allowed.is_empty() && !r.fail_open && r.scope == Scope::All);
        assert_eq!(say(&r, &at("RU"), "a"), (Status::Disabled, true));
    }
    #[test]
    fn countries_both_ways() {
        let r = block(&["RU", "CN"]);
        assert_eq!(say(&r, &at("RU"), "a"), (Status::BlockedCountry, false));
        assert!(say(&r, &at("DE"), "a").1 && !say(&r, &at("CN"), "b").1);
        assert!(say(&block(&[]), &Net::Changed, "a").1, "условий нет — ждать нечего");
        let r = Rules { on: true, mode: Mode::Allow, allowed: list(&["DE"]), ..Default::default() };
        assert!(say(&r, &at("DE"), "a").1 && !say(&r, &at("FR"), "a").1);
        let empty = Rules { allowed: vec![], ..r };
        let v = ask(&empty, &at("DE"), ("8.8.8.8", ""), &home(), "a");
        assert!(!v.allow && v.whose == Some(Whose::Empty), "пустой список разрешённых не открывает всё");
    }
    #[test]
    fn until_proven_nothing_goes_unless_asked() {
        let r = block(&["RU"]);
        let blind = Net::Known { v4: Family::Unknown, v6: Family::Absent };
        for (n, want) in [(Net::New, Status::Initializing), (Net::Changed, Status::NetworkChanged), (Net::Checking, Status::Checking), (Net::Offline, Status::Offline), (Net::Failed, Status::Error), (blind, Status::UnknownLocation)] {
            assert_eq!(say(&r, &n, "a"), (want, false));
            assert_eq!(say(&Rules { fail_open: true, ..r.clone() }, &n, "a"), (want, true));
        }
        assert!(!say(&Rules { fail_open: true, ..r }, &at("RU"), "a").1, "известное нарушение Fail Open не прощает");
    }
    #[test]
    fn vpn_is_the_road_not_the_name() {
        let r = Rules { on: true, mode: Mode::Vpn, ..Default::default() };
        let n = Net::Known { v4: Family::Unknown, v6: Family::Unknown };
        let vpn = |v6: Option<Way>| Roads { v4: Some(way(Wire::Vpn, "tun0", "10.8.0.2")), v6, vpns: vec![], dns: vec![] };
        assert_eq!(ask(&r, &n, ("", ""), &home(), "a").status, Status::NoVpn);
        // VPN поднят, но дорога идёт мимо него.
        let aside = Roads { vpns: vec![Face { name: "tun0".into(), title: String::new(), kind: Wire::Vpn }], ..home() };
        assert!(!ask(&r, &n, ("", ""), &aside, "a").allow);
        let v = ask(&r, &n, ("", ""), &vpn(Some(way(Wire::Wifi, "wlan0", "2a00::5"))), "a");
        assert!(v.allow && v.v4 && !v.v6, "IPv6 мимо VPN закрыт");
        assert!(!r.policy("a", None, false).unwrap().asks(), "адрес спрашивать незачем");
        let other = Rules { vpns: list(&["wg-work"]), ..r };
        assert_eq!(ask(&other, &n, ("", ""), &vpn(None), "a").status, Status::NoVpn);
    }
    #[test]
    fn networks_addresses_and_dns() {
        let n = at("DE");
        let r = Rules { on: true, mode: Mode::Trusted, nets: vec![Trust { range: "192.168.1.0/24".into(), ..Default::default() }], ..Default::default() };
        assert!(ask(&r, &n, ("", ""), &home(), "a").allow);
        let cafe = Roads { v4: Some(way(Wire::Wifi, "wlan0", "172.16.0.4")), ..Default::default() };
        assert_eq!(ask(&r, &n, ("", ""), &cafe, "a").status, Status::Untrusted);
        assert_eq!(ask(&Rules { nets: vec![], ..r }, &n, ("", ""), &home(), "a").status, Status::Untrusted, "сетей нет — не пускаем");
        let r = Rules { on: true, mode: Mode::IpLock, ips_ok: list(&["8.8.8.0/24", "2a00:1::/32"]), ..Default::default() };
        assert!(ask(&r, &n, ("8.8.8.8", ""), &home(), "a").allow);
        assert_eq!(ask(&r, &n, ("9.9.9.9", ""), &home(), "a").status, Status::BlockedIp);
        assert_eq!(ask(&r, &n, ("", ""), &home(), "a").status, Status::UnknownLocation);
        let r = Rules { ips_no: list(&["8.8.8.8"]), ..block(&[]) };
        assert!(!ask(&r, &n, ("8.8.8.8", ""), &home(), "a").allow && ask(&r, &n, ("8.8.4.4", ""), &home(), "a").allow);
        let r = Rules { also: Checks { dns: true, ..Default::default() }, dns: list(&["10.0.0.53"]), ..block(&[]) };
        let with = |d: &[&str]| Roads { dns: d.iter().map(|x| x.parse().unwrap()).collect(), ..home() };
        assert!(ask(&r, &n, ("", ""), &with(&["10.0.0.53"]), "a").allow);
        for d in [&["10.0.0.53", "8.8.8.8"][..], &[]] { assert_eq!(ask(&r, &n, ("", ""), &with(d), "a").status, Status::BlockedDns) }
    }
    #[test]
    fn two_kinds_of_addresses() {
        let r = block(&["RU"]);
        let c = |x: &str| Family::In(x.into());
        let both = Roads { v6: Some(way(Wire::Cable, "eth0", "2a00::5")), ..home() };
        let n = |a: Family, b: Family| ask(&r, &Net::Known { v4: a, v6: b }, ("8.8.8.8", "2a00::1"), &both, "a");
        let v = n(c("DE"), c("RU"));
        assert!(v.allow && v.v4 && !v.v6);
        let v = n(Family::Unknown, c("DE"));
        assert!(v.allow && !v.v4 && v.v6);
        assert_eq!((n(Family::Unknown, c("RU")).status, n(Family::Absent, Family::Absent).status), (Status::BlockedCountry, Status::Offline));
    }
    #[test]
    fn own_rules_accounts_and_scope() {
        let mut r = block(&["RU"]);
        r.each.insert("a.2".into(), Own { by: Use::Own, checks: Checks { block: true, ..Default::default() }, blocked: list(&["CN"]), on_blocked: Some(Action::Local), ..Default::default() });
        r.each.insert("b".into(), Own { by: Use::Off, ..Default::default() });
        r.each.insert("c".into(), Own { by: Use::Never, ..Default::default() });
        assert!(!say(&r, &at("RU"), "a").1 && say(&r, &at("RU"), "a.2").1, "два аккаунта одного поставщика — разные правила");
        let v = ask(&r, &at("CN"), ("", ""), &home(), "a.2");
        assert!(!v.allow && v.local && v.country.as_deref() == Some("CN"));
        assert!(say(&r, &at("RU"), "b").1 && !say(&r, &at("DE"), "c").1);
        let r = Rules { scope: Scope::Chosen, links: list(&["a"]), ..block(&["RU"]) };
        assert!(!say(&r, &at("RU"), "a").1 && say(&r, &at("RU"), "d").1);
        // «Только предупредить» — о нарушении, а не о неизвестности.
        let r = Rules { action: Some(Action::Warn), ..block(&["RU"]) };
        assert_eq!(say(&r, &at("RU"), "a"), (Status::BlockedCountry, true));
        assert!(!say(&r, &Net::Changed, "a").1);
    }
    #[test]
    fn the_human_is_above_rules() {
        let ask = |r: &Rules, l: &Link| r.decide(l.id, Some(l), &at("DE"), sides(&at("DE"), (None, None), &home()), &[], None, true, true);
        let (ai, lan, device) = (link(Kind::Ai, Place::Internet), link(Kind::Ai, Place::Lan), link(Kind::Ai, Place::Device));
        let (auto, asked) = (link(Kind::Service { by_request: false }, Place::Internet), link(Kind::Service { by_request: true }, Place::Internet));
        for on in [false, true] {
            let r = Rules { on, stop: true, ..Default::default() };
            assert_eq!((ask(&r, &ai).status, ask(&r, &ai).local), (Status::ManuallyPaused, true));
            assert!(!ask(&r, &lan).allow && ask(&r, &device).allow && !ask(&r, &auto).allow && ask(&r, &asked).allow);
        }
        let mut r = Rules { on: true, mode: Mode::LocalOnly, ..Default::default() };
        r.each.insert("x".into(), Own { by: Use::Off, ..Default::default() });
        for l in [&ai, &lan, &auto, &asked] { assert_eq!(ask(&r, l).status, Status::LocalOnly, "личное разрешение слабее локального режима") }
        assert!(ask(&r, &device).allow);
        let r = Rules { lan: true, web: true, ..r };
        assert!(ask(&r, &lan).allow && ask(&r, &asked).allow && !ask(&r, &auto).allow && !ask(&r, &ai).allow);
        let r = Rules { service: false, ..Default::default() };
        assert!(!ask(&r, &auto).allow && ask(&r, &ai).allow);
        // Сервер дома в интернет не ходит: страна его не касается, пока человек не задал ему своих правил.
        let r = block(&["DE"]);
        assert!(ask(&r, &lan).allow && !ask(&r, &ai).allow);
        // Пауза.
        let v = r.decide("x", Some(&ai), &at("DE"), sides(&at("DE"), (None, None), &home()), &[], None, true, false);
        assert!(v.allow && v.status == Status::Disabled);
    }
    #[test]
    fn country_codes() {
        assert_eq!(tidy(&["ru", "RU", " de ", "Russia", "1X", "ZZ"].map(String::from)), ["RU", "DE"]);
    }
}
