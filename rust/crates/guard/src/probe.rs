//! С какого адреса нас видит интернет: отдельно по IPv4, по IPv6 и через каждый прокси. Страну по адресу определяет `geo` здесь же, на компьютере.
//!
//! Наружу уходит пустой запрос к одному из трёх общих сайтов. Ни имён, ни ключей, ни того, зачем спрашиваем, в нём нет.

use super::geo::Geo;
use super::policy::{Family, Net};
use super::road;
use super::state::Paths;
use super::upstream::Proxy;
use std::io::Read;
use std::net::IpAddr;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Кто отвечает на вопрос «какой у меня адрес». Имена с одним видом адресов: по ним и видно, каким путём пришли.
pub struct Site {
    pub name: &'static str,
    pub v4: &'static str,
    pub v6: &'static str,
}
pub const SITES: [Site; 3] = [
    Site { name: "icanhazip.com (Cloudflare)", v4: "https://ipv4.icanhazip.com", v6: "https://ipv6.icanhazip.com" },
    Site { name: "ipify.org", v4: "https://api4.ipify.org", v6: "https://api6.ipify.org" },
    Site { name: "ident.me", v4: "https://v4.ident.me", v6: "https://v6.ident.me" },
];
/// Не ответил за это время — спрашиваем следующего, не бросая первого.
const NEXT: Duration = Duration::from_millis(800);

/// Что проверять.
#[derive(Clone)]
pub struct Plan {
    pub limit: Duration,
    pub v4: bool,
    pub v6: bool,
    /// прокси, через которые ходят защищённые подключения
    pub via: Vec<Proxy>,
    /// есть защищённые подключения, которые ходят напрямую
    pub plain: bool,
    /// с какого сайта начинать
    pub first: usize,
    /// спрашивать ли наружу; false — смотрим только, есть ли дорога
    pub ask: bool,
    /// вместо настоящих сайтов — в проверках
    pub sites: Vec<(String, String)>,
}
impl Default for Plan {
    fn default() -> Self {
        Plan { limit: Duration::from_secs(5), v4: true, v6: true, via: vec![], plain: true, first: 0, ask: true, sites: SITES.iter().map(|s| (s.v4.into(), s.v6.into())).collect() }
    }
}
/// Что узнали. Адреса живут только в памяти.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub v4: Option<IpAddr>,
    pub v6: Option<IpAddr>,
    pub via: Vec<(String, IpAddr)>,
    /// сколько обращений сделали
    pub asked: u32,
    /// узнать адрес и найти страну
    pub ip_ms: f64,
    pub geo_ms: f64,
}

#[derive(Debug, PartialEq)]
enum No {
    /// соединиться не вышло
    Away,
    /// соединились, но ответ непонятен
    Odd,
}
type Found = (IpAddr, Option<IpAddr>);

fn ask(url: &str, proxy: Option<&Proxy>, limit: Duration) -> Result<Found, No> {
    let b = reqwest::blocking::Client::builder().timeout(limit).connect_timeout(limit).pool_max_idle_per_host(0).redirect(reqwest::redirect::Policy::none());
    let b = match proxy { Some(p) => b.proxy(p.reqwest().ok_or(No::Odd)?), None => b.no_proxy() };
    let r = b.build().map_err(|_| No::Odd)?.get(url).send().map_err(|e| if e.is_connect() || e.is_timeout() { No::Away } else { No::Odd })?;
    // Какой дорогой пришли на самом деле: с ней потом сверяется каждое облачное соединение.
    let own = r.remote_addr().and_then(|a| road::from(a.ip()));
    if !r.status().is_success() {
        return Err(No::Odd);
    }
    let mut t = String::new();
    r.take(128).read_to_string(&mut t).map_err(|_| No::Odd)?;
    t.trim().parse::<IpAddr>().map(|ip| (ip, own)).map_err(|_| No::Odd)
}
/// Спросить по очереди, пока кто-нибудь не ответит. Второе — сколько раз спрашивали.
fn hunt(urls: Vec<String>, proxy: Option<Proxy>, limit: Duration, six: Option<bool>) -> (Result<Found, No>, u32) {
    let end = Instant::now() + limit;
    let (tx, rx) = channel();
    let (mut asked, mut open, mut worst) = (0, 0, No::Away);
    let mut next = urls.into_iter();
    loop {
        let more = match next.next() {
            Some(u) if Instant::now() < end => {
                let (tx, p, left) = (tx.clone(), proxy.clone(), end - Instant::now());
                (asked, open) = (asked + 1, open + 1);
                std::thread::spawn(move || { let _ = tx.send(ask(&u, p.as_ref(), left)); });
                true
            }
            _ => false,
        };
        while open > 0 {
            let left = end.saturating_duration_since(Instant::now());
            match rx.recv_timeout(if more { left.min(NEXT) } else { left + Duration::from_millis(100) }) {
                // Адрес не того вида, о котором спрашивали, — ответ подменён или сайт изменился.
                Ok(Ok(f)) if six.is_none_or(|s| f.0.is_ipv6() == s) && super::geo::public(f.0) => return (Ok(f), asked),
                Ok(r) => {
                    open -= 1;
                    if !matches!(r, Err(No::Away)) { worst = No::Odd }
                    if more { break }
                }
                Err(RecvTimeoutError::Timeout) if more => break,
                Err(_) => return (Err(worst), asked),
            }
        }
        if !more {
            return (Err(worst), asked);
        }
    }
}

/// Проверить. geo: страна по адресу.
pub fn look(plan: &Plan, geo: &dyn Fn() -> Arc<Geo>) -> (Net, Paths, Seen) {
    if !plan.ask {
        // Условия решаются на месте: наружу не уходит ничего.
        let of = |to: &str, on: bool| match road::from(to.parse().unwrap()) { Some(_) if on => Family::Unknown, _ => Family::Absent };
        let (v4, v6) = (of("1.1.1.1", plan.v4), of("2606:4700:4700::1111", plan.v6));
        let none = v4 == Family::Absent && v6 == Family::Absent;
        return (if none && plan.via.is_empty() { Net::Offline } else { Net::Known { v4, v6 } }, Paths::default(), Seen::default());
    }
    let t = Instant::now();
    let far = |six: bool| plan.sites.iter().cycle().skip(plan.first).take(plan.sites.len()).map(|s| if six { s.1.clone() } else { s.0.clone() }).collect::<Vec<_>>();
    // Дороги для этого вида адресов нет — спрашивать нечего.
    let road = |six: bool| plan.plain && if six { plan.v6 && road::from("2606:4700:4700::1111".parse().unwrap()).is_some() } else { plan.v4 && road::from("1.1.1.1".parse().unwrap()).is_some() };
    let run = |six: bool| road(six).then(|| { let (u, l) = (far(six), plan.limit); std::thread::spawn(move || hunt(u, None, l, Some(six))) });
    let (a, b) = (run(false), run(true));
    let via: Vec<_> = plan.via.iter().map(|p| { let (u, p2, l) = (far(false), p.clone(), plan.limit); (p.key(), std::thread::spawn(move || hunt(u, Some(p2), l, None))) }).collect();
    let mut seen = Seen::default();
    let mut take = |h: std::thread::JoinHandle<(Result<Found, No>, u32)>| {
        let (r, n) = h.join().unwrap_or((Err(No::Odd), 0));
        seen.asked += n;
        r
    };
    let (a, b) = (a.map(&mut take), b.map(&mut take));
    let via: Vec<_> = via.into_iter().map(|(k, h)| (k, take(h))).collect();
    seen.ip_ms = t.elapsed().as_secs_f64() * 1000.0;
    let geo = geo();
    let t = Instant::now();
    let land = |ip: IpAddr| geo.country(ip).map_or(Family::Unknown, Family::In);
    let family = |r: &Option<Result<Found, No>>, wanted: bool| match r {
        // Человек этот вид адресов не проверяет, а дорога есть: соединяться по нему нельзя.
        None if plan.plain && !wanted => Family::Unknown,
        None => Family::Absent,
        Some(Ok(f)) => land(f.0),
        Some(Err(_)) => Family::Unknown,
    };
    let (v4, v6) = (family(&a, plan.v4), family(&b, plan.v6));
    let ok = |r: &Option<Result<Found, No>>| r.as_ref().and_then(|r| r.as_ref().ok()).copied();
    let paths = Paths { via: via.iter().map(|(k, r)| (k.clone(), r.as_ref().map_or((Family::Unknown, None), |f| (land(f.0), Some(f.0))))).collect(), from4: ok(&a).and_then(|f| f.1), from6: ok(&b).and_then(|f| f.1), ip4: ok(&a).map(|f| f.0), ip6: ok(&b).map(|f| f.0) };
    (seen.v4, seen.v6) = (ok(&a).map(|f| f.0), ok(&b).map(|f| f.0));
    seen.via = via.iter().filter_map(|(k, r)| r.as_ref().ok().map(|f| (k.clone(), f.0))).collect();
    seen.geo_ms = t.elapsed().as_secs_f64() * 1000.0;
    // Ни один сайт не отвечает и ни один прокси не пускает — интернета нет.
    let away = |r: &Result<Found, No>| matches!(r, Err(No::Away));
    let offline = a.iter().chain(&b).chain(via.iter().map(|x| &x.1)).all(away);
    (if offline { Net::Offline } else { Net::Known { v4, v6 } }, paths, seen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    /// Сайт, который отвечает одним и тем же через заданное время.
    fn site(say: &'static str, wait: u64) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || for mut s in l.incoming().flatten() {
            let _ = s.read(&mut [0; 2048]);
            std::thread::sleep(Duration::from_millis(wait));
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{say}", say.len());
        });
        format!("http://127.0.0.1:{port}")
    }
    const NOBODY: &str = "http://127.0.0.1:9";
    fn four(urls: &[&str], limit: u64) -> (Result<Found, No>, u32) {
        hunt(urls.iter().map(|u| u.to_string()).collect(), None, Duration::from_millis(limit), Some(false))
    }
    #[test]
    fn the_first_honest_answer_wins() {
        let (good, odd, local, slow) = (site("8.8.8.8\n", 0), site("<html>", 0), site("192.168.1.5", 0), site("8.8.4.4", 1500));
        let (r, n) = four(&[&good, &odd], 3000);
        assert_eq!((r.unwrap(), n), (("8.8.8.8".parse().unwrap(), Some("127.0.0.1".parse().unwrap())), 1), "второго зря не спрашиваем");
        assert_eq!(four(&[NOBODY, &odd, &local, &good], 3000).0.unwrap().0.to_string(), "8.8.8.8");
        // Первый думает: через 0,8 с спрашиваем второго.
        let t = Instant::now();
        let (r, n) = four(&[&slow, &good], 3000);
        assert!(r.unwrap().0.to_string() == "8.8.8.8" && n == 2 && t.elapsed() < Duration::from_millis(1400));
        assert_eq!(four(&[NOBODY, NOBODY], 1000).0, Err(No::Away));
        assert_eq!(four(&[NOBODY, &odd], 1000).0, Err(No::Odd));
        assert_eq!(four(&[&slow], 300).0, Err(No::Away));
    }
    #[test]
    fn through_a_proxy() {
        // Прокси, который сам отвечает вместо сайта: так видно, что спросили именно через него.
        let p = Proxy::parse(&site("77.88.8.8", 0)).unwrap();
        let geo = Arc::new(Geo::built_in());
        let plan = Plan { via: vec![p.clone()], plain: false, sites: vec![("http://ip.example.com".into(), String::new())], ..Default::default() };
        let (net, paths, seen) = look(&plan, &|| geo.clone());
        assert_eq!(net, Net::Known { v4: Family::Absent, v6: Family::Absent });
        assert_eq!(paths.via[&p.key()].0, Family::In("RU".into()));
        assert_eq!(seen.via[0].1.to_string(), "77.88.8.8");
        let gone = Plan { via: vec![Proxy::parse(NOBODY).unwrap()], ..plan };
        assert_eq!(look(&gone, &|| geo.clone()).0, Net::Offline);
    }
}
