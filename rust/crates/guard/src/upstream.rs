//! Дальше двери: прямо в интернет или через прокси, который уже настроен у человека.
//!
//! Раньше прокси находили сами клиенты. Теперь они видят только дверь, поэтому следующее звено выбирает она.

use super::tunnel::{direct, Dial};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Proxy {
    socks: bool,
    host: String,
    port: u16,
    /// имя и пароль, как в адресе
    auth: Option<(String, String)>,
}
impl Proxy {
    /// http://имя:пароль@сервер:порт, socks5://сервер:порт или просто сервер:порт.
    pub fn parse(s: &str) -> Option<Proxy> {
        let s = s.trim();
        let u = reqwest::Url::parse(&if s.contains("://") { s.to_string() } else { format!("http://{s}") }).ok()?;
        let socks = match u.scheme() { "http" => false, "socks5" | "socks5h" | "socks" => true, _ => return None };
        let plain = |s: &str| reqwest::Url::parse(&format!("http://x/?{}", s.replace('+', "%2B"))).ok().and_then(|u| u.query_pairs().next().map(|p| p.0.into_owned())).unwrap_or_default();
        Some(Proxy { socks, host: u.host_str()?.trim_matches(['[', ']']).into(), port: u.port().unwrap_or(if socks { 1080 } else { 80 }), auth: (!u.username().is_empty()).then(|| (plain(u.username()), u.password().map(plain).unwrap_or_default())) })
    }
    pub fn host(&self) -> &str {
        &self.host
    }
    /// Имя без пароля: для сравнения, журнала и окна.
    pub fn key(&self) -> String {
        format!("{}://{}:{}", if self.socks { "socks5" } else { "http" }, self.host, self.port)
    }
    /// Этот же прокси для обычного запроса; имена серверов узнаёт он сам.
    pub fn reqwest(&self) -> Option<reqwest::Proxy> {
        if self.socks {
            // Клиент SOCKS не умеет, поэтому к проверочному сайту ведёт маленький переходник здесь же, на 127.0.0.1.
            return reqwest::Proxy::all(format!("http://127.0.0.1:{}", self.clone().adapter()?)).ok();
        }
        let p = reqwest::Proxy::all(self.key()).ok()?;
        Some(match &self.auth { Some((n, w)) => p.basic_auth(n, w), None => p })
    }
    /// На одно соединение: принять CONNECT и провести его через SOCKS.
    fn adapter(self) -> Option<u16> {
        let l = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
        let port = l.local_addr().ok()?.port();
        l.set_nonblocking(true).ok()?;
        std::thread::spawn(move || {
            let end = std::time::Instant::now() + Duration::from_secs(10);
            let mut a = loop {
                match l.accept() {
                    Ok((s, _)) => break s,
                    Err(_) if std::time::Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
                    Err(_) => return,
                }
            };
            let _ = (a.set_nonblocking(false), a.set_read_timeout(Some(Duration::from_secs(20))));
            let (mut b, mut one) = (vec![], [0u8; 1]);
            while !b.ends_with(b"\r\n\r\n") && b.len() < 4096 && a.read(&mut one).is_ok_and(|n| n == 1) {
                b.push(one[0]);
            }
            let head = String::from_utf8_lossy(&b).into_owned();
            let Some((host, port)) = head.strip_prefix("CONNECT ").and_then(|h| h.split(' ').next()).and_then(|h| h.rsplit_once(':')).and_then(|(h, p)| Some((h.to_string(), p.parse::<u16>().ok()?))) else { return };
            let Ok(b) = self.go(&host, port) else { return };
            if a.write_all(b"HTTP/1.1 200 OK\r\n\r\n").is_err() {
                return;
            }
            let (Ok(mut a2), Ok(mut b2)) = (a.try_clone(), b.try_clone()) else { return };
            let t = std::thread::spawn(move || { let _ = std::io::copy(&mut b2, &mut a2); let _ = a2.shutdown(std::net::Shutdown::Both); });
            let mut b = b;
            let _ = std::io::copy(&mut a, &mut b);
            let _ = b.shutdown(std::net::Shutdown::Both);
            let _ = t.join();
        });
        Some(port)
    }
    fn go(&self, host: &str, port: u16) -> Result<TcpStream> {
        let bad = |t: &str| Error::new(ErrorKind::ConnectionRefused, t.to_string());
        let wait = Duration::from_secs(20);
        let mut last = bad("у прокси нет адреса");
        for a in (self.host.as_str(), self.port).to_socket_addrs()? {
            let mut s = match TcpStream::connect_timeout(&a, wait) {
                Ok(s) => s,
                Err(e) => { last = e; continue }
            };
            s.set_read_timeout(Some(wait))?;
            if self.socks { self.socks5(&mut s, host, port)? } else { self.connect(&mut s, host, port)? }
            s.set_read_timeout(None)?;
            return Ok(s);
        }
        Err(last)
    }
    fn connect(&self, s: &mut TcpStream, host: &str, port: u16) -> Result<()> {
        let auth = self.auth.as_ref().map(|(n, p)| format!("Proxy-Authorization: Basic {}\r\n", B64.encode(format!("{n}:{p}")))).unwrap_or_default();
        write!(s, "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n{auth}\r\n")?;
        let (mut b, mut one) = (vec![], [0u8; 1]);
        while !b.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut one)?;
            b.push(one[0]);
            if b.len() > 16_384 {
                return Err(Error::new(ErrorKind::InvalidData, "прокси ответил непонятно"));
            }
        }
        let code = String::from_utf8_lossy(&b).split(' ').nth(1).and_then(|c| c.parse::<u16>().ok());
        if code == Some(200) { Ok(()) } else { Err(Error::new(ErrorKind::ConnectionRefused, format!("прокси отказал: {}", code.unwrap_or(0)))) }
    }
    fn socks5(&self, s: &mut TcpStream, host: &str, port: u16) -> Result<()> {
        let bad = || Error::new(ErrorKind::ConnectionRefused, "прокси отказал");
        s.write_all(if self.auth.is_some() { &[5, 1, 2] } else { &[5, 1, 0] })?;
        let mut two = [0u8; 2];
        s.read_exact(&mut two)?;
        match (&self.auth, two) {
            (None, [5, 0]) => {}
            (Some((n, p)), [5, 2]) if n.len() < 256 && p.len() < 256 => {
                let mut b = vec![1, n.len() as u8];
                b.extend(n.as_bytes());
                b.push(p.len() as u8);
                b.extend(p.as_bytes());
                s.write_all(&b)?;
                s.read_exact(&mut two)?;
                if two[1] != 0 {
                    return Err(bad());
                }
            }
            _ => return Err(bad()),
        }
        let name = host.trim_matches(['[', ']']);
        let mut b = vec![5, 1, 0, 3, u8::try_from(name.len()).map_err(|_| bad())?];
        b.extend(name.as_bytes());
        b.extend(port.to_be_bytes());
        s.write_all(&b)?;
        let mut h = [0u8; 4];
        s.read_exact(&mut h)?;
        if h[1] != 0 {
            return Err(bad());
        }
        let n = match h[3] { 1 => 4, 4 => 16, 3 => { let mut l = [0u8; 1]; s.read_exact(&mut l)?; l[0] as usize } _ => return Err(bad()) };
        s.read_exact(&mut vec![0; n + 2])
    }
}

/// Прокси из настроек системы: обновляет наблюдатель за сетью.
static SYSTEM: RwLock<(String, String)> = RwLock::new((String::new(), String::new()));
/// Прокси, который человек задал отдельному подключению.
static OWN: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);
pub fn set_system(proxy: &str, skip: &str) {
    *SYSTEM.write().unwrap() = (proxy.into(), skip.into());
}
pub fn set_own(all: HashMap<String, String>) {
    *OWN.write().unwrap() = Some(all);
}

/// Не через прокси: список NO_PROXY — имена, «.домен» и «*».
fn skip(list: &str, host: &str) -> bool {
    let host = host.to_lowercase();
    list.split([',', ' ', ';']).map(|x| x.trim().trim_start_matches("*.").trim_start_matches('.').to_lowercase()).filter(|x| !x.is_empty()).any(|x| x == "*" || host == x || host.ends_with(&format!(".{x}")))
}
/// Какой прокси стоит на пути к этому серверу.
pub fn on_the_way(conn: &str, host: &str) -> Option<Proxy> {
    if let Some(p) = OWN.read().unwrap().as_ref().and_then(|m| m.get(conn)) {
        // Записанный с ошибкой прокси не значит «ходи напрямую»: пусть не ходит никуда.
        return Some(Proxy::parse(p).unwrap_or(Proxy { socks: false, host: "127.0.0.1".into(), port: 9, auth: None }));
    }
    let env = |names: &[&str]| names.iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.trim().is_empty()));
    if env(&["NO_PROXY", "no_proxy"]).is_some_and(|l| skip(&l, host)) {
        return None;
    }
    env(&["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]).or_else(|| {
        let s = SYSTEM.read().unwrap();
        (!s.0.is_empty() && !skip(&s.1, host)).then(|| s.0.clone())
    }).and_then(|p| Proxy::parse(&p))
}
pub fn dial() -> Dial {
    let plain = direct();
    Arc::new(move |conn, host, port, v4, v6| match on_the_way(conn, host).filter(|_| super::registry::place(conn) == super::registry::Place::Internet) {
        // Через прокси вид адреса выбирает он: какой именно, отсюда не видно.
        Some(p) => p.go(host, port).map(|s| (s, None)),
        None => plain(conn, host, port, v4, v6),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    #[test]
    fn addresses() {
        let p = Proxy::parse("http://me:p%40ss@proxy.lan:3128/").unwrap();
        assert_eq!((p.host.as_str(), p.port, p.auth.clone()), ("proxy.lan", 3128, Some(("me".into(), "p@ss".into()))));
        assert_eq!(Proxy::parse("10.0.0.1:8080").unwrap().port, 8080);
        assert!(Proxy::parse("socks5://127.0.0.1:9050").unwrap().socks && Proxy::parse("ftp://x").is_none() && Proxy::parse("").is_none());
        assert!(skip("localhost,.openai.com", "api.openai.com") && skip("*", "x") && !skip("openai.com", "notopenai.com") && !skip("", "x"));
    }
    /// Прокси отвечает заготовленным и запоминает, что услышал.
    fn fake(talk: Vec<(usize, Vec<u8>)>) -> (u16, std::thread::JoinHandle<Vec<u8>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        (l.local_addr().unwrap().port(), std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut all = vec![];
            for (n, say) in talk {
                let mut b = vec![0; n];
                s.read_exact(&mut b).unwrap();
                all.extend(b);
                s.write_all(&say).unwrap();
            }
            all
        }))
    }
    #[test]
    fn both_kinds_of_proxies() {
        let ask = "CONNECT api.x.ai:443 HTTP/1.1\r\nHost: api.x.ai:443\r\nProxy-Authorization: Basic bWU6cHc=\r\n\r\n";
        let (port, t) = fake(vec![(ask.len(), b"HTTP/1.1 200 OK\r\n\r\nhi".to_vec())]);
        let mut s = Proxy::parse(&format!("http://me:pw@127.0.0.1:{port}")).unwrap().go("api.x.ai", 443).unwrap();
        let mut b = [0u8; 2];
        s.read_exact(&mut b).unwrap();
        assert_eq!((&b, t.join().unwrap()), (b"hi", ask.as_bytes().to_vec()));
        let (port, _t) = fake(vec![(ask.len() - 40, b"HTTP/1.1 407 No\r\n\r\n".to_vec())]);
        assert!(Proxy::parse(&format!("127.0.0.1:{port}")).unwrap().go("api.x.ai", 443).is_err());
        let (port, t) = fake(vec![(3, vec![5, 0]), (5 + 8 + 2, vec![5, 0, 0, 1, 0, 0, 0, 0, 0, 0])]);
        Proxy::parse(&format!("socks5://127.0.0.1:{port}")).unwrap().go("api.x.ai", 443).unwrap();
        assert!(t.join().unwrap().ends_with(b"\x08api.x.ai\x01\xbb"));
    }
}
