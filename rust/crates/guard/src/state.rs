//! Единственное место, где хранится состояние сети и правила.
//!
//! Каждое изменение сети увеличивает номер. Проверка помнит номер, с которым началась: если за это время он вырос, её ответ
//! уже ни о чём не говорит и никого не пускает.

use super::policy::{sides, Back, Family, Held, Mode, Net, Rules, Side, Status, Verdict};
use super::registry::{self, Place};
use super::road::{same, Roads};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Какие пути проверены вместе с ответом: соединение, пошедшее другой дорогой, проверенным не считается.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paths {
    /// страна и адрес за каждым прокси, по его имени
    pub via: HashMap<String, (Family, Option<IpAddr>)>,
    /// с какого своего адреса ходила проверка; None — неизвестно, и сверять не с чем
    pub from4: Option<IpAddr>,
    pub from6: Option<IpAddr>,
    /// под каким адресом нас видит интернет
    pub ip4: Option<IpAddr>,
    pub ip6: Option<IpAddr>,
}
/// Наблюдатель молчит дольше — компьютер спал: пока он не посмотрит на сеть заново, прежнему ответу не верим.
const SLEPT: u64 = 15;
pub fn clock() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// То, к чему человек привык: с этим сравниваем, когда он просил сообщать о переменах.
#[derive(Clone, Debug, Default, PartialEq)]
struct Usual {
    ip4: Option<IpAddr>,
    ip6: Option<IpAddr>,
    land: Option<String>,
    dns: Option<Vec<IpAddr>>,
}
struct Now {
    rules: Rules,
    net: Net,
    roads: Roads,
    /// когда проверка удалась
    proved: Option<Instant>,
    /// с каким номером идёт проверка
    checking: Option<u64>,
    /// где поставщики работают по их словам
    official: HashMap<String, Vec<String>>,
    has_local: bool,
    paths: Paths,
    /// чего ждём от человека
    held: Vec<Held>,
    usual: Usual,
}
pub struct State {
    /// когда наблюдатель за сетью смотрел в последний раз; 0 — его нет
    beat: AtomicU64,
    now: Mutex<Now>,
    epoch: AtomicU64,
    /// сколько проверок закончилось: по нему видно, что ответ — новый
    ended: AtomicU64,
    /// сколько верить удачной проверке
    pub fresh: Mutex<Duration>,
    done: Condvar,
    /// имитация: настоящие прокси этого компьютера её не касаются
    pub alone: AtomicBool,
    /// вызывается сразу после запрета, ещё до проверки: оборвать то, что уже идёт
    pub on_shut: Mutex<Arc<dyn Fn() + Send + Sync>>,
}

/// Право на одну проверку. Пропало, не закончившись, — считается неудачей.
pub struct Check {
    of: Arc<State>,
    epoch: u64,
    done: bool,
}
impl Check {
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    /// Сеть с начала проверки изменилась: продолжать незачем.
    pub fn stale(&self) -> bool {
        self.of.epoch.load(Ordering::SeqCst) != self.epoch
    }
    /// Записать ответ. false — он устарел и ничего не изменил.
    pub fn finish(self, net: Net) -> bool {
        self.finish_by(net, Paths::default())
    }
    pub fn finish_by(mut self, net: Net, paths: Paths) -> bool {
        self.done = true;
        self.of.settle(self.epoch, net, paths)
    }
}
impl Drop for Check {
    fn drop(&mut self) {
        if !self.done {
            self.of.settle(self.epoch, Net::Failed, Paths::default());
        }
    }
}
fn land(n: &Net) -> Option<String> {
    match n { Net::Known { v4: Family::In(c), .. } | Net::Known { v6: Family::In(c), .. } => Some(c.clone()), _ => None }
}
/// Было одно известное, стало другое известное. Исчезнувшее переменой не считаем: о нём скажет сама проверка.
fn differs<T>(was: &Option<T>, now: &Option<T>, eq: impl Fn(&T, &T) -> bool) -> bool {
    matches!((was, now), (Some(a), Some(b)) if !eq(a, b))
}

impl Now {
    /// Сравнить с привычным. Правил о переменах нет — привыкаем молча.
    fn notice(&mut self) {
        let any = |f: fn(&super::policy::Checks) -> bool| f(&self.rules.also) || self.rules.each.values().any(|r| f(&r.checks));
        let (ip, country, dns) = (any(|c| c.ip_change), any(|c| c.country_change), any(|c| c.dns));
        let known = matches!(self.net, Net::Known { .. });
        let seen = Usual { ip4: self.paths.ip4, ip6: self.paths.ip6, land: land(&self.net), dns: (!self.roads.dns.is_empty()).then(|| self.roads.dns.clone()) };
        let mut hold = |h: Held, on: bool, was: bool| if on && was && !self.held.contains(&h) { self.held.push(h) };
        hold(Held::Ip, ip, differs(&self.usual.ip4, &seen.ip4, |a, b| same(*a, *b)) || differs(&self.usual.ip6, &seen.ip6, |a, b| same(*a, *b)));
        hold(Held::Country, country, differs(&self.usual.land, &seen.land, |a, b| a == b));
        hold(Held::Dns, dns, differs(&self.usual.dns, &seen.dns, |a, b| a == b));
        let (ip, country, dns) = (self.held.contains(&Held::Ip), self.held.contains(&Held::Country), self.held.contains(&Held::Dns));
        if known && !ip {
            (self.usual.ip4, self.usual.ip6) = (seen.ip4.or(self.usual.ip4), seen.ip6.or(self.usual.ip6));
        }
        if known && !country { self.usual.land = seen.land.or(self.usual.land.take()) }
        if !dns { self.usual.dns = seen.dns.or(self.usual.dns.take()) }
    }
}

impl State {
    pub fn new(rules: Rules) -> Arc<Self> {
        Arc::new(State {
            now: Mutex::new(Now { rules, net: Net::New, roads: Roads::default(), proved: None, checking: None, official: Default::default(), has_local: false, paths: Paths::default(), held: vec![], usual: Usual::default() }),
            beat: AtomicU64::new(0), epoch: AtomicU64::new(1), ended: AtomicU64::new(0), fresh: Mutex::new(Duration::from_secs(600)), done: Condvar::new(), alone: AtomicBool::new(false), on_shut: Mutex::new(Arc::new(|| {})),
        })
    }
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }
    pub fn rules(&self) -> Rules {
        self.now.lock().unwrap().rules.clone()
    }
    pub fn net(&self) -> Net {
        self.now.lock().unwrap().net.clone()
    }
    pub fn roads(&self) -> Roads {
        self.now.lock().unwrap().roads.clone()
    }
    pub fn has_local(&self) -> bool {
        self.now.lock().unwrap().has_local
    }
    fn shut(&self) {
        let f = self.on_shut.lock().unwrap().clone();
        f();
    }
    /// Сеть изменилась: сначала запрет, потом всё остальное.
    pub fn changed(&self) -> u64 {
        let n = {
            let mut s = self.now.lock().unwrap();
            let n = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
            (s.net, s.proved, s.checking) = (Net::Changed, None, None);
            let asks = s.rules.back != Back::Auto || s.rules.each.values().any(|r| r.back.is_some_and(|b| b != Back::Auto));
            if asks && !s.held.contains(&Held::Network) { s.held.push(Held::Network) }
            n
        };
        self.shut();
        n
    }
    /// Новая дорога: интерфейс, шлюз, DNS. Перемена маршрута — это ещё и `changed`; здесь только запоминаем и пересматриваем.
    pub fn set_roads(&self, r: Roads) {
        {
            let mut s = self.now.lock().unwrap();
            if s.roads == r {
                return;
            }
            s.roads = r;
            s.notice();
        }
        self.shut();
    }
    /// Новые правила действуют и на то, что уже идёт.
    pub fn set_rules(&self, f: impl FnOnce(&mut Rules)) -> Rules {
        let r = {
            let mut s = self.now.lock().unwrap();
            f(&mut s.rules);
            s.rules.clone()
        };
        self.shut();
        r
    }
    /// Наблюдатель жив и только что смотрел на сеть.
    pub fn beat(&self) {
        self.beat.store(clock(), Ordering::SeqCst);
    }
    /// Он молчал слишком долго: компьютер спал.
    pub fn slept(&self) -> bool {
        let b = self.beat.load(Ordering::SeqCst);
        b != 0 && clock().abs_diff(b) > SLEPT
    }
    /// Человек разрешил продолжать: нынешняя сеть теперь привычная.
    pub fn resume(&self) {
        let mut s = self.now.lock().unwrap();
        s.held.clear();
        s.usual = Usual::default();
        s.notice();
    }
    pub fn held(&self) -> Vec<Held> {
        self.now.lock().unwrap().held.clone()
    }
    pub fn paths(&self) -> Paths {
        self.now.lock().unwrap().paths.clone()
    }
    pub fn set_local(&self, has: bool) {
        self.now.lock().unwrap().has_local = has;
    }
    pub fn set_official(&self, all: HashMap<String, Vec<String>>) {
        self.now.lock().unwrap().official = all;
        self.shut();
    }

    /// Начать проверку. None — она уже идёт: второй такой же не нужно.
    pub fn check(self: &Arc<Self>) -> Option<Check> {
        let mut s = self.now.lock().unwrap();
        let epoch = self.epoch();
        if s.checking == Some(epoch) {
            return None;
        }
        s.checking = Some(epoch);
        // Удачную проверку на время повторной не забываем: сеть та же.
        if !matches!(s.net, Net::Known { .. }) {
            s.net = Net::Checking;
        }
        Some(Check { of: self.clone(), epoch, done: false })
    }
    fn settle(&self, epoch: u64, net: Net, paths: Paths) -> bool {
        let new = {
            let mut s = self.now.lock().unwrap();
            if self.epoch() != epoch || s.checking != Some(epoch) {
                return false;
            }
            s.checking = None;
            s.proved = matches!(net, Net::Known { .. }).then(Instant::now);
            let new = s.net != net || s.paths != paths;
            (s.net, s.paths) = (net, paths);
            s.notice();
            self.ended.fetch_add(1, Ordering::SeqCst);
            new
        };
        self.done.notify_all();
        // Страна сменилась без события сети: идущее пересматриваем.
        if new {
            self.shut();
        }
        true
    }
    /// Дождаться конца проверки, но не дольше limit.
    pub fn wait(&self, limit: Duration) {
        self.until(limit, |s, _| !matches!(s.net, Net::New | Net::Changed | Net::Checking));
    }
    /// Сколько проверок закончилось.
    pub fn ended(&self) -> u64 {
        self.ended.load(Ordering::SeqCst)
    }
    /// Дождаться новой проверки после отметки from. false — не дождались.
    pub fn wait_after(&self, from: u64, limit: Duration) -> bool {
        self.until(limit, |_, n| n > from)
    }
    fn until(&self, limit: Duration, ok: impl Fn(&Now, u64) -> bool) -> bool {
        let end = Instant::now() + limit;
        let mut s = self.now.lock().unwrap();
        while !ok(&s, self.ended()) {
            let Some(left) = end.checked_duration_since(Instant::now()) else { return false };
            s = self.done.wait_timeout(s, left).unwrap().0;
        }
        true
    }
    /// Удачная проверка устарела, и пора её повторить.
    pub fn old(&self) -> bool {
        let fresh = *self.fresh.lock().unwrap();
        self.now.lock().unwrap().proved.is_none_or(|t| t.elapsed() >= fresh)
    }

    /// Можно ли этому подключению прямо сейчас. Вместе с номером сети, для которого это верно.
    pub fn ask(&self, id: &str) -> (Verdict, u64) {
        self.ask_to(id, registry::get(id).map_or(String::new(), |c| c.host.clone()).as_str())
    }
    /// То же для точного сервера: к разным серверам система может вести через разные прокси.
    pub fn ask_to(&self, id: &str, host: &str) -> (Verdict, u64) {
        let link = registry::get(id);
        let far = link.as_ref().is_none_or(|l| l.place == Place::Internet);
        let proxy = if far && !self.alone.load(Ordering::SeqCst) { super::upstream::on_the_way(id, host) } else { None };
        let fresh = *self.fresh.lock().unwrap();
        let s = self.now.lock().unwrap();
        // Слишком давней проверке не верим, даже если событий не было: адрес мог смениться у провайдера.
        let expired = matches!(s.net, Net::Known { .. }) && s.proved.is_none_or(|t| t.elapsed() > fresh * 2);
        let slept = self.slept();
        let net = match &s.net {
            Net::Known { .. } if slept => &Net::Changed,
            Net::Known { .. } if expired => &Net::Checking,
            n => n,
        };
        // За прокси страну определяет он, а не наш адрес. Прокси на этом же компьютере или в домашней сети ведёт неизвестно
        // какой дорогой: сказать, что она проходит через VPN, нельзя.
        let known = match &proxy {
            None => None,
            Some(p) => {
                let (family, ip) = s.paths.via.get(&p.key()).cloned().unwrap_or((Family::Unknown, None));
                let way = s.roads.v4.as_ref().or(s.roads.v6.as_ref()).filter(|_| registry::place_of(p.host()) == Place::Internet);
                Some([Side { family, ip, way }, Side { family: Family::Absent, ip: None, way: None }])
            }
        };
        let two = known.unwrap_or_else(|| sides(net, (s.paths.ip4, s.paths.ip6), &s.roads));
        let awake = s.rules.nap <= super::keep::ms();
        let link = link.as_deref();
        let mut v = s.rules.decide(id, link, net, two, &s.roads.dns, s.official.get(id).map(Vec::as_slice), s.has_local, awake);
        if v.allow && awake && !s.held.is_empty() {
            if let Some(p) = s.rules.policy(id, link, s.has_local) {
                let why = s.held.iter().copied().find(|h| match h { Held::Network => p.back != Back::Auto, Held::Ip => p.checks.ip_change, Held::Country => p.checks.country_change, Held::Dns => p.checks.dns && p.dns.is_empty() });
                if let Some(h) = why {
                    v = Verdict { held: Some(h), ..Verdict::no(Status::Waiting, s.has_local && p.action != super::policy::Action::Wait) };
                }
            }
        }
        (v, self.epoch())
    }
    /// Обрывать ли то, что уже идёт, при таком решении. Слово человека обрывает всегда.
    pub fn cancels(&self, v: &Verdict) -> bool {
        !v.allow && (matches!(v.status, Status::LocalOnly | Status::ManuallyPaused) || self.now.lock().unwrap().rules.cancel)
    }
    /// Полностью локальный режим: наружу не спрашиваем ничего.
    pub fn local_only(&self) -> bool {
        let s = self.now.lock().unwrap();
        s.rules.on && s.rules.mode == Mode::LocalOnly
    }
}

#[cfg(test)]
mod tests {
    use super::super::policy::{Checks, Own, Use};
    use super::super::upstream;
    use super::*;
    use std::sync::atomic::AtomicUsize;
    fn at(c: &str) -> Net {
        Net::Known { v4: Family::In(c.into()), v6: Family::Absent }
    }
    fn block() -> Rules {
        Rules { on: true, blocked: vec!["RU".into()], ..Default::default() }
    }
    fn strict() -> Arc<State> {
        State::new(block())
    }
    #[test]
    fn an_old_answer_opens_nothing() {
        let s = strict();
        assert_eq!(s.ask("openai").0.status, Status::Initializing);
        let first = s.check().unwrap();
        assert!(s.check().is_none(), "две одинаковые проверки сразу не нужны");
        // Пока шла проверка, сеть сменилась — и ещё раз.
        s.changed();
        s.changed();
        assert!(first.stale());
        let second = s.check().unwrap();
        assert!(!first.finish(at("DE")));
        assert!(!s.ask("openai").0.allow);
        assert!(second.finish(at("RU")));
        assert_eq!(s.ask("openai").0.status, Status::BlockedCountry);
        s.changed();
        assert!(s.check().unwrap().finish(at("DE")) && s.ask("openai").0.allow);
    }
    #[test]
    fn a_lost_check_is_a_failure() {
        let s = strict();
        drop(s.check().unwrap());
        assert_eq!(s.ask("openai").0.status, Status::Error);
        assert!(s.check().is_some(), "и следующей не мешает");
    }
    #[test]
    fn shut_comes_before_the_check_and_sees_the_ban() {
        let s = strict();
        s.check().unwrap().finish(at("DE"));
        let (n, me) = (Arc::new(AtomicUsize::new(0)), Arc::downgrade(&s));
        let c = n.clone();
        *s.on_shut.lock().unwrap() = Arc::new(move || {
            assert!(!me.upgrade().unwrap().ask("openai").0.allow, "обрывать начинаем, когда новых уже не пускают");
            c.fetch_add(1, Ordering::SeqCst);
        });
        s.changed();
        assert_eq!(n.load(Ordering::SeqCst), 1);
        // Повторная проверка той же сети увидела другую страну: идущее тоже обрывается.
        *s.on_shut.lock().unwrap() = Arc::new(|| {});
        s.check().unwrap().finish(at("DE"));
        let c = n.clone();
        *s.on_shut.lock().unwrap() = Arc::new(move || { c.fetch_add(1, Ordering::SeqCst); });
        s.check().unwrap().finish(at("DE"));
        assert_eq!(n.load(Ordering::SeqCst), 1, "ничего не изменилось — ничего не рвём");
        s.check().unwrap().finish(at("RU"));
        assert_eq!(n.load(Ordering::SeqCst), 2);
        s.set_rules(|r| r.blocked.clear());
        assert_eq!(n.load(Ordering::SeqCst), 3);
        assert!(s.ask("openai").0.allow);
    }
    #[test]
    fn trust_runs_out() {
        let s = strict();
        *s.fresh.lock().unwrap() = Duration::from_millis(400);
        s.check().unwrap().finish(at("DE"));
        assert!(s.ask("openai").0.allow && !s.old());
        std::thread::sleep(Duration::from_millis(450));
        assert!(s.old() && s.ask("openai").0.allow, "пора проверить заново, но ещё верим");
        let again = s.check().unwrap();
        std::thread::sleep(Duration::from_millis(450));
        assert_eq!(s.ask("openai").0.status, Status::Checking);
        again.finish(at("DE"));
        assert!(s.ask("openai").0.allow);
    }
    #[test]
    fn sleep_and_proxies() {
        let s = strict();
        s.check().unwrap().finish(at("DE"));
        assert!(s.ask("openai").0.allow, "без наблюдателя о сне не судим");
        s.beat();
        assert!(!s.slept() && s.ask("openai").0.allow);
        // Компьютер спал: до первого взгляда на сеть прежний ответ не годится.
        s.beat.store(clock() - 60, Ordering::SeqCst);
        assert_eq!(s.ask("openai").0.status, Status::NetworkChanged);
        assert!(s.slept());
        s.beat();
        assert!(!s.slept() && s.ask("openai").0.allow);
        // Своя дорога через прокси: решает страна за ним, а непроверенный прокси никуда не ведёт.
        upstream::set_own([("proxied".to_string(), "socks5://127.0.0.1:1".to_string())].into());
        assert_eq!(s.ask("proxied").0.status, Status::UnknownLocation);
        let via = |c: &str| Paths { via: [("socks5://127.0.0.1:1".to_string(), (Family::In(c.into()), None))].into(), ..Default::default() };
        s.check().unwrap().finish_by(at("RU"), via("DE"));
        assert!(s.ask("proxied").0.allow && !s.ask("openai").0.allow);
        s.check().unwrap().finish_by(at("DE"), via("RU"));
        assert!(!s.ask("proxied").0.allow && s.ask("openai").0.allow);
        upstream::set_own(Default::default());
    }
    #[test]
    fn waiting_for_the_human() {
        let s = strict();
        let seen = |ip: &str| Paths { ip4: ip.parse().ok(), ..Default::default() };
        s.check().unwrap().finish_by(at("DE"), seen("8.8.8.8"));
        s.set_rules(|r| {
            r.back = Back::Ask;
            r.each.insert("free".into(), Own { by: Use::Off, ..Default::default() });
            r.each.insert("own".into(), Own { by: Use::Own, back: Some(Back::Auto), checks: Checks { block: true, ..Default::default() }, ..Default::default() });
        });
        assert!(s.ask("openai").0.allow, "пока ничего не менялось, спрашивать не о чем");
        s.changed();
        s.check().unwrap().finish_by(at("DE"), seen("8.8.8.8"));
        let v = s.ask("openai").0;
        assert_eq!((v.status, v.held, v.allow), (Status::Waiting, Some(Held::Network), false));
        assert!(s.ask("free").0.allow && s.ask("own").0.allow, "у этих свой порядок");
        s.resume();
        assert!(s.ask("openai").0.allow);
        // Адрес и страна: первая перемена — вопрос, согласие — новая привычка.
        s.set_rules(|r| (r.back, r.also) = (Back::Auto, Checks { ip_change: true, ..Default::default() }));
        s.check().unwrap().finish_by(at("DE"), seen("8.8.4.4"));
        assert_eq!(s.ask("openai").0.held, Some(Held::Ip));
        s.check().unwrap().finish_by(at("DE"), seen("8.8.8.8"));
        assert_eq!(s.ask("openai").0.held, Some(Held::Ip), "вернулся прежний адрес, а вопрос остаётся");
        s.resume();
        s.check().unwrap().finish_by(at("DE"), seen("8.8.8.8"));
        assert!(s.ask("openai").0.allow);
        s.set_rules(|r| r.also = Checks { country_change: true, ..Default::default() });
        s.check().unwrap().finish_by(at("FR"), seen("9.9.9.9"));
        assert_eq!(s.ask("openai").0.held, Some(Held::Country));
        s.resume();
        // DNS сменился без единого запроса наружу.
        let dns = |a: &str| Roads { dns: vec![a.parse().unwrap()], ..Default::default() };
        s.set_rules(|r| r.also = Checks { dns: true, ..Default::default() });
        s.set_roads(dns("10.0.0.1"));
        assert!(s.ask("openai").0.allow);
        s.set_roads(dns("10.0.0.2"));
        assert_eq!(s.ask("openai").0.held, Some(Held::Dns));
        // Пауза защиты: пока она длится, не проверяется ничего.
        s.set_rules(|r| r.nap = crate::keep::ms() + 60_000);
        assert_eq!((s.ask("openai").0.status, s.ask("openai").0.allow), (Status::Disabled, true));
        s.set_rules(|r| r.nap = 1);
        assert!(!s.ask("openai").0.allow, "время вышло — защита вернулась сама");
    }
    #[test]
    fn a_new_check_is_not_the_old_one() {
        let s = strict();
        s.check().unwrap().finish(at("DE"));
        let n = s.ended();
        assert!(!s.wait_after(n, Duration::from_millis(20)), "прошлая проверка новой не считается");
        let c = s.check().unwrap();
        std::thread::spawn(move || c.finish(at("FR")));
        assert!(s.wait_after(n, Duration::from_secs(5)) && land(&s.net()).as_deref() == Some("FR"));
    }
    #[test]
    fn waiting_ends_with_the_check() {
        let s = strict();
        let c = s.check().unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            c.finish(at("DE"));
        });
        let t = Instant::now();
        s.wait(Duration::from_secs(5));
        assert!(s.ask("openai").0.allow && t.elapsed() < Duration::from_secs(1));
        s.changed();
        let t = Instant::now();
        s.wait(Duration::from_millis(60));
        assert!(t.elapsed() >= Duration::from_millis(60) && !s.ask("openai").0.allow);
    }
    #[test]
    fn asking_is_quick() {
        let s = strict();
        s.check().unwrap().finish(at("DE"));
        let t = Instant::now();
        for _ in 0..1000 {
            assert!(s.ask("openai").0.allow);
        }
        assert!(t.elapsed() < Duration::from_millis(500), "тысяча вопросов: {:?}", t.elapsed());
    }
}
