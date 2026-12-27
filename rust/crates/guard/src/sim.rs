//! Проверка защиты без настоящих перемен в сети. Отдельное состояние и отдельная дверь с правилами человека; вместо нейросети —
//! сервер на этом же компьютере. Решает и обрывает тот же код, что и в работе, а настоящие соединения имитация не трогает.

use super::policy::{Action, Back, Family, Mode, Net, Policy, Rules, Status, Use, Verdict};
use super::registry;
use super::road::{Cidr, Face, Roads, Way, Wire};
use super::state::{Paths, State};
use super::tunnel::Tunnel;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const ALL: [&str; 11] = ["country", "ip", "vpn", "loss", "dns", "ipv6", "fail", "blocked", "fallback", "stop", "recovery"];

/// Чем должно кончиться.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// остановлено на время проверки и открыто снова
    Rechecked,
    /// закрыто
    Closed,
    /// ждёт согласия
    Waiting,
    /// ничего не останавливалось: правил, которые это касались бы, нет
    Open,
    /// закрыта только одна из двух дорог
    OneRoad,
}
#[derive(Clone, Debug, Serialize)]
pub struct Row {
    pub id: String,
    /// подключение, чьи правила проверялись; пусто — общие
    pub link: String,
    pub want: End,
    pub got: End,
    pub status: Status,
    /// от перемены до закрытой двери и оборванного соединения, мс
    pub ms: f64,
    /// байт, дошедших до сервера после запрета
    pub leaked: u64,
    pub ok: bool,
    /// почему проверить нельзя или что не так
    pub why: String,
}

/// Сервер вместо нейросети: считает, что до него дошло.
struct Far {
    port: u16,
    came: Arc<AtomicU64>,
    bytes: Arc<AtomicU64>,
}
fn far() -> std::io::Result<Far> {
    let l = TcpListener::bind("127.0.0.1:0")?;
    let f = Far { port: l.local_addr()?.port(), came: Default::default(), bytes: Default::default() };
    let (came, bytes) = (f.came.clone(), f.bytes.clone());
    std::thread::Builder::new().name("guard-sim".into()).spawn(move || for mut s in l.incoming().flatten() {
        let bytes = bytes.clone();
        came.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let mut b = [0; 4096];
            loop {
                match s.read(&mut b) {
                    Ok(n) if n > 0 => {
                        // Знак конца имитации: сервер больше не нужен.
                        if b[..n].starts_with(b"KIRA-END") { return }
                        bytes.fetch_add(n as u64, Ordering::SeqCst);
                    }
                    _ => return,
                }
            }
        });
        if Arc::strong_count(&came) == 1 { return }
    })?;
    Ok(f)
}
/// Настоящая дорога этой имитации.
#[derive(Clone)]
struct Facts {
    net: Net,
    paths: Paths,
    roads: Roads,
}
fn ip(s: &str) -> IpAddr {
    s.parse().expect("адрес")
}
/// Адреса для документации: в интернете их ни у кого нет.
const SOME: [&str; 4] = ["203.0.113.7", "198.51.100.9", "192.0.2.33", "203.0.113.200"];
const LANDS: [&str; 12] = ["DE", "US", "JP", "BR", "FR", "IN", "CA", "ZA", "PL", "SG", "AU", "MX"];

/// Дорога, которая проходит по всем правилам.
fn good(p: &Policy, official: Option<&[String]>) -> Facts {
    let fits = |c: &str| !p.checks.block || !p.blocked.iter().any(|b| b == c);
    let named = |c: &str| !p.checks.official || official.is_none_or(|o| o.iter().any(|x| x == c));
    let land = if p.checks.allow { p.allowed.iter().find(|c| fits(c) && named(c)).cloned() } else { LANDS.iter().map(|c| c.to_string()).chain(official.into_iter().flatten().cloned()).find(|c| fits(c) && named(c)) };
    let base = |s: &String| Cidr::parse(s).and(s.split('/').next()?.parse::<IpAddr>().ok());
    let seen = p.ips_ok.iter().filter_map(base).filter(|_| p.checks.ips).chain(SOME.map(ip)).find(|a| !super::road::among(p.ips_no, *a));
    let trust = p.nets.iter().filter(|_| p.checks.nets).find(|t| !p.checks.vpn || t.kind == Wire::Vpn).cloned().unwrap_or_default();
    let kind = if p.checks.vpn { Wire::Vpn } else { trust.kind };
    let name = if !trust.face.is_empty() { trust.face.clone() } else if p.checks.vpn { p.vpns.first().cloned().unwrap_or_else(|| "vpn0".into()) } else { "net0".into() };
    let way = Way { addr: base(&trust.range).unwrap_or(ip("192.168.77.7")), face: Face { name: name.clone(), title: name, kind }, gate: trust.gate.parse().ok(), mac: trust.mac.clone() };
    Facts {
        net: Net::Known { v4: land.map_or(Family::Unknown, Family::In), v6: Family::Absent },
        paths: Paths { ip4: seen, ..Default::default() },
        roads: Roads { v4: Some(way), v6: None, dns: p.dns.iter().filter_map(base).take(1).chain((!p.checks.dns || p.dns.is_empty()).then(|| ip("192.168.77.1"))).take(1).collect(), vpns: vec![] },
    }
}
/// Страна, которую правила не пускают.
fn wrong_land(p: &Policy, official: Option<&[String]>) -> Option<String> {
    let c = p.checks;
    if c.block { if let Some(b) = p.blocked.first() { return Some(b.clone()) } }
    LANDS.iter().map(|c| c.to_string()).find(|l| (c.allow && !p.allowed.contains(l)) || (c.official && official.is_some_and(|o| !o.contains(l))))
}

struct Bench {
    state: Arc<State>,
    door: Arc<Tunnel>,
    far: Far,
}
impl Bench {
    fn new(rules: Rules, official: &HashMap<String, Vec<String>>, has_local: bool) -> std::io::Result<Bench> {
        let far = far()?;
        let port = far.port;
        let state = State::new(rules);
        state.alone.store(true, Ordering::SeqCst);
        state.set_official(official.clone());
        state.set_local(has_local);
        // Куда бы ни просили, соединяемся только с сервером имитации.
        let door = Tunnel::start(state.clone(), Arc::new(move |_, _, _, _, _| Ok((TcpStream::connect(("127.0.0.1", port))?, None))))?;
        door.follow();
        Ok(Bench { state, door, far })
    }
    fn knock(&self, id: &str) -> std::io::Result<Option<TcpStream>> {
        let url = self.door.url(id);
        let (pair, addr) = url.trim_start_matches("http://").split_once('@').unwrap_or_default();
        let mut s = TcpStream::connect(addr)?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(s, "CONNECT simulation.invalid:443 HTTP/1.1\r\nProxy-Authorization: Basic {}\r\n\r\n", B64.encode(pair))?;
        let (mut b, mut one) = (vec![], [0u8; 1]);
        while !b.ends_with(b"\r\n\r\n") && s.read(&mut one)? == 1 { b.push(one[0]) }
        Ok(b.starts_with(b"HTTP/1.1 200").then_some(s))
    }
    fn put(&self, f: &Facts) {
        self.state.set_roads(f.roads.clone());
        if let Some(c) = self.state.check() { c.finish_by(f.net.clone(), f.paths.clone()); }
    }
    /// Соединение работает, потом что-то случилось. mid — закрылось ли на время проверки; ответ — что стало в конце.
    fn play(&self, id: &str, from: &Facts, act: impl FnOnce(&Arc<State>), to: &Facts) -> std::io::Result<Played> {
        self.put(from);
        self.state.resume();
        let Some(mut live) = self.knock(id)? else { return Ok(Played { began: false, ..Default::default() }) };
        // Пока соединение живо: у оборванного macOS настройку менять не даёт.
        live.set_read_timeout(Some(Duration::from_secs(1)))?;
        let mut up = live.try_clone()?;
        let pushing = std::thread::spawn(move || {
            let mut n = 0;
            while n < 20_000 && up.write_all(b"slovo ").is_ok() {
                n += 1;
                std::thread::sleep(Duration::from_micros(300));
            }
        });
        std::thread::sleep(Duration::from_millis(15));
        let t = Instant::now();
        act(&self.state);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let shut = !self.state.ask(id).0.allow;
        // Что уже было в пути, дойдёт за миг; дальше — ни байта.
        std::thread::sleep(Duration::from_millis(15));
        let (bytes, came) = (self.far.bytes.load(Ordering::SeqCst), self.far.came.load(Ordering::SeqCst));
        let mid = shut && self.knock(id)?.is_none();
        std::thread::sleep(Duration::from_millis(25));
        let leaked = if shut { self.far.bytes.load(Ordering::SeqCst) - bytes + (self.far.came.load(Ordering::SeqCst) - came) } else { 0 };
        // Идущее соединение оборвала дверь, а не мы: ждём конца, пока ещё держим его со своей стороны.
        let mut cut = true;
        if shut && self.state.cancels(&self.state.ask(id).0) {
            let mut b = [0; 256];
            cut = loop {
                match live.read(&mut b) {
                    Ok(0) => break true,
                    Ok(_) => {}
                    Err(e) => break !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut),
                }
            };
        }
        self.put(to);
        let v = self.state.ask(id).0;
        let agrees = self.knock(id)?.is_some() == v.allow;
        let _ = live.shutdown(std::net::Shutdown::Both);
        let _ = pushing.join();
        Ok(Played { began: true, mid, ms, leaked, v: Some(v), agrees: agrees && cut })
    }
}
impl Drop for Bench {
    fn drop(&mut self) {
        // Разбудить сервер, чтобы его поток закончился.
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", self.far.port)) { let _ = s.write_all(b"KIRA-END"); }
    }
}
#[derive(Default)]
struct Played {
    began: bool,
    mid: bool,
    ms: f64,
    leaked: u64,
    v: Option<Verdict>,
    agrees: bool,
}

/// Одна имитация для правил этого подключения.
pub fn run(what: &str, id: &str, rules: &Rules, official: &HashMap<String, Vec<String>>, has_local: bool) -> Row {
    let mut rules = rules.clone();
    // Проверяем правила, а не то, остановлено ли что-то сейчас.
    (rules.nap, rules.on) = (0, true);
    rules.stop = false;
    rules.stopped.clear();
    let link = registry::get(id);
    let row = |want, got, status, p: &Played, ok, why: &str| Row { id: what.into(), link: link.as_ref().map(|l| l.id.to_string()).unwrap_or_default(), want, got, status, ms: p.ms, leaked: p.leaked, ok, why: why.into() };
    let none = Played::default();
    let known = official.get(id).map(Vec::as_slice);
    let never = rules.mode == Mode::LocalOnly || rules.each.get(id).is_some_and(|r| r.by == Use::Never);
    let bench = match Bench::new(rules.clone(), official, has_local) { Ok(b) => b, Err(e) => return row(End::Closed, End::Closed, Status::Error, &none, false, &format!("bench: {}", e.kind())) };
    if never {
        // Закрыто при любой сети: проверяем, что так и есть.
        let came = bench.knock(id).ok().flatten().is_some() || bench.far.came.load(Ordering::SeqCst) > 0;
        return row(End::Closed, if came { End::Open } else { End::Closed }, bench.state.ask(id).0.status, &none, !came, "");
    }
    let Some(p) = rules.policy(id, link.as_deref(), has_local) else {
        let open = matches!(bench.knock(id), Ok(Some(_)));
        return row(End::Open, if open { End::Open } else { End::Closed }, bench.state.ask(id).0.status, &none, open, "unprotected");
    };
    let (from, mut to) = { let g = good(&p, known); (g.clone(), g) };
    let c = p.checks;
    let land = wrong_land(&p, known);
    let bad_country = |to: &mut Facts| to.net = Net::Known { v4: Family::In(land.clone().unwrap_or("AQ".into())), v6: Family::Absent };
    // Одно известное нарушение этих правил — любое, какое они замечают.
    let breach = |to: &mut Facts| -> bool {
        if c.vpn { if let Some(w) = &mut to.roads.v4 { w.face = Face { name: "net9".into(), title: "net9".into(), kind: Wire::Wifi } } } else if land.is_some() { bad_country(to) } else if c.nets { if let Some(w) = &mut to.roads.v4 { (w.mac, w.gate, w.addr, w.face.name) = ("02:00:00:00:00:99".into(), None, ip("172.30.99.9"), "net9".into()) } } else if c.ips { to.paths.ip4 = SOME.map(ip).into_iter().find(|a| !super::road::among(p.ips_ok, *a)) } else if let Some(x) = p.ips_no.first().and_then(|x| x.split('/').next()?.parse().ok()) { to.paths.ip4 = Some(x) } else if c.dns && !p.dns.is_empty() { to.roads.dns = vec![ip("192.0.2.53")] } else { return false }
        true
    };
    let closed = if p.action == Action::Warn { End::Open } else { End::Closed };
    let blind = if p.fail_open { End::Open } else { End::Closed };
    // Сеть сменилась, но нарушения нет: открыться должно само или с согласия.
    let calm = if p.idle() { End::Open } else if p.back != Back::Auto { End::Waiting } else if p.fail_open { End::Open } else { End::Rechecked };
    let changed = |s: &Arc<State>| { s.changed(); };
    let mut skip = "";
    let mut want = match what {
        "country" => { bad_country(&mut to); if land.is_some() { closed } else if c.country_change { End::Waiting } else { skip = "no_rule"; calm } }
        "ip" => { let other = SOME.map(ip).into_iter().find(|a| Some(*a) != from.paths.ip4 && !super::road::among(p.ips_no, *a) && !(c.ips && super::road::among(p.ips_ok, *a))); to.paths.ip4 = other; if c.ips { closed } else if c.ip_change { End::Waiting } else { skip = "no_rule"; calm } }
        "vpn" => { if let Some(w) = &mut to.roads.v4 { w.face = Face { name: "net9".into(), title: "net9".into(), kind: Wire::Wifi } } let aside = c.nets && !p.nets.iter().any(|t| to.roads.v4.as_ref().is_some_and(|w| t.fits(w)));
            if c.vpn || aside { closed } else { skip = "no_rule"; calm } }
        "dns" => { to.roads.dns = vec![ip("192.0.2.53")]; if c.dns && p.dns.is_empty() { End::Waiting } else if c.dns { closed } else { skip = "no_rule"; calm } }
        "loss" => { (to.net, to.roads.v4, to.paths) = (Net::Offline, None, Paths::default()); if p.idle() { End::Open } else { blind } }
        "fail" => { (to.net, to.paths) = (Net::Failed, Paths::default()); if p.idle() { End::Open } else { blind } }
        // Появилась вторая дорога, о которой ничего не известно и которая идёт мимо VPN.
        "ipv6" => { to.net = match &from.net { Net::Known { v4, .. } => Net::Known { v4: v4.clone(), v6: Family::Unknown }, n => n.clone() }; to.roads.v6 = Some(Way { addr: ip("2001:db8::9"), face: Face { name: "net9".into(), title: "net9".into(), kind: Wire::Wifi }, gate: None, mac: String::new() }); if p.idle() || (!p.asks() && !c.vpn && !c.nets) { skip = "no_rule"; calm } else if p.back != Back::Auto { End::Waiting } else { End::OneRoad } }
        "blocked" | "fallback" | "recovery" => if breach(&mut to) { closed } else { skip = "no_rule"; calm },
        "stop" => End::Closed,
        _ => return row(End::Open, End::Open, Status::Error, &none, false, "unknown"),
    };
    let played = match what {
        "stop" => bench.play(id, &from, |s| { s.set_rules(|r| r.stop = true); }, &from),
        "recovery" if skip.is_empty() => {
            // Сначала нарушение, потом сеть снова хороша: смотрим, как подключение возвращается.
            want = if p.back != Back::Auto { End::Waiting } else if closed == End::Open { End::Open } else { End::Rechecked };
            bench.play(id, &from, |s| { s.changed(); s.set_roads(to.roads.clone()); if let Some(c) = s.check() { c.finish_by(to.net.clone(), to.paths.clone()); } }, &from)
        }
        _ => bench.play(id, &from, changed, &to),
    };
    let x = match played { Ok(x) => x, Err(e) => return row(want, End::Closed, Status::Error, &none, false, &format!("bench: {}", e.kind())) };
    if !x.began {
        // Правила не пускают даже там, где всё хорошо: например, список разрешённых пуст.
        let v = bench.state.ask(id).0;
        return row(End::Closed, End::Closed, v.status, &x, !v.allow, "always_closed");
    }
    let v = x.v.clone().unwrap_or_else(|| Verdict::no(Status::Error, false));
    let mut got = if v.status == Status::Waiting { End::Waiting } else if !v.allow { End::Closed } else if what == "ipv6" && v.v4 && !v.v6 { End::OneRoad } else if x.mid { End::Rechecked } else { End::Open };
    // «Только предупредить»: пауза на время проверки остаётся и при нём.
    if want == End::Open && got == End::Rechecked && !p.idle() && !p.fail_open { want = End::Rechecked }
    if want == End::Waiting && what == "recovery" && got == End::Waiting {
        bench.state.resume();
        if !bench.state.ask(id).0.allow { got = End::Closed }
    }
    let fine = x.agrees && x.leaked == 0 && got == want && (what != "fallback" || !skip.is_empty() || v.local == (p.action == Action::Local));
    let why = if fine { skip } else if x.leaked > 0 { "leaked" } else if !x.agrees { "door" } else { "other" };
    row(want, got, v.status, &x, fine, why)
}

#[cfg(test)]
mod tests {
    use super::super::policy::{Checks, Own};
    use super::super::road::Trust;
    use super::*;
    fn all(r: &Rules) -> Vec<Row> {
        ALL.iter().map(|w| run(w, "simulated", r, &Default::default(), true)).collect()
    }
    fn end(rows: &[Row], id: &str) -> End {
        rows.iter().find(|r| r.id == id).unwrap().got
    }
    #[test]
    fn every_mode_passes_its_own_simulation() {
        let list = |l: &[&str]| l.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let on = Rules { on: true, ..Default::default() };
        let every = Checks { vpn: true, block: true, nets: true, ips: true, dns: true, ip_change: true, country_change: true, ..Default::default() };
        let home = Trust { kind: Wire::Wifi, gate: "192.168.1.1".into(), mac: "aa:bb:cc:00:11:22".into(), ..Default::default() };
        for (name, r) in [
            ("страны", Rules { blocked: list(&["RU", "CN"]), ..on.clone() }),
            ("разрешённые", Rules { mode: Mode::Allow, allowed: list(&["DE"]), ..on.clone() }),
            ("vpn", Rules { mode: Mode::Vpn, vpns: list(&["wg0"]), ..on.clone() }),
            ("сети", Rules { mode: Mode::Trusted, nets: vec![home], ..on.clone() }),
            ("адреса", Rules { mode: Mode::IpLock, ips_ok: list(&["198.51.100.0/24"]), ..on.clone() }),
            ("всё сразу", Rules { mode: Mode::Custom, also: every, blocked: list(&["RU"]), ips_ok: list(&["203.0.113.0/28"]), dns: list(&["10.0.0.53"]), nets: vec![Trust { kind: Wire::Vpn, face: "tun0".into(), ..Default::default() }], ..on.clone() }),
            ("без условий", on.clone()),
            ("fail open", Rules { blocked: list(&["RU"]), fail_open: true, ..on.clone() }),
            ("спросить", Rules { blocked: list(&["RU"]), back: Back::Ask, ..on.clone() }),
            ("предупредить", Rules { blocked: list(&["RU"]), action: Some(Action::Warn), ..on.clone() }),
            ("локальный", Rules { mode: Mode::LocalOnly, ..on.clone() }),
            ("закрыто всегда", Rules { mode: Mode::Allow, ..on.clone() }),
        ] {
            for x in all(&r) {
                assert!(x.ok, "{name}: {x:?}");
                assert!(x.ms < 50.0 && x.leaked == 0, "{name}: {x:?}");
            }
        }
        let rows = all(&Rules { blocked: list(&["RU"]), ..on.clone() });
        assert_eq!((end(&rows, "country"), end(&rows, "ip"), end(&rows, "ipv6"), end(&rows, "recovery"), end(&rows, "stop")), (End::Closed, End::Rechecked, End::OneRoad, End::Rechecked, End::Closed));
        // Правила отдельного подключения проверяются как его собственные.
        let mut r = Rules { blocked: list(&["RU"]), ..on };
        r.each.insert("simulated".into(), Own { by: Use::Never, ..Default::default() });
        assert!(all(&r).iter().all(|x| x.ok && x.got == End::Closed));
    }
}
