//! Единственная дверь, через которую облачные подключения выходят в интернет: посредник CONNECT на 127.0.0.1.
//!
//! Сюда направлены и свои запросы, и чужая программа (Claude Code). HTTPS не расшифровывается: видно только, какое подключение,
//! к какому серверу и сколько байтов. Повторить запрос сами они могут сколько угодно — каждый раз снова спросят здесь.
//!
//! Гонка «разрешили, а сеть тут же сменилась» закрыта порядком: соединение сначала записывается в список идущих и только
//! потом ещё раз спрашивает разрешение. Запрет ставится до обхода списка, поэтому одно из двух его поймает.

use super::policy::{Status, Verdict};
use super::registry::{self, Place};
use super::state::State;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use rand::RngCore;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// Что произошло у двери: для монитора и журнала. Содержимого здесь нет и быть не может.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Opened { id: u64, conn: &'static str, host: String },
    /// не пустили: наружу не ушло ни байта
    Refused { conn: &'static str, host: String, verdict: Verdict },
    /// закончилось; cut — оборвали мы; байты — весь трафик вместе с шифрованием
    Closed { id: u64, conn: &'static str, host: String, sent: u64, got: u64, cut: bool },
}

struct Live {
    conn: &'static str,
    host: String,
    /// обе стороны: закрыть их — единственный способ остановить сразу и читающего, и пишущего
    ends: [TcpStream; 2],
    /// по какому виду адресов соединились; None — через прокси, решает общий ответ
    six: Option<bool>,
    sent: Arc<AtomicU64>,
    got: Arc<AtomicU64>,
    cut: Arc<AtomicBool>,
    /// допущено: по нему может идти обмен. До этого клиент ничего не отправит — он ждёт ответа двери
    open: bool,
    since: Instant,
}
impl Live {
    /// Оборвать. true — по соединению шёл обмен, и остановили его именно сейчас.
    fn kill(&self) -> bool {
        let first = !self.cut.swap(true, Ordering::SeqCst);
        for s in &self.ends {
            let _ = s.shutdown(Shutdown::Both);
        }
        first && self.open
    }
    fn fits(&self, v: &Verdict) -> bool {
        v.allow && match self.six { Some(true) => v.v6, Some(false) => v.v4, None => true }
    }
}

/// Идущее соединение для окна.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: u64,
    pub conn: &'static str,
    pub host: String,
    pub sent: u64,
    pub got: u64,
    pub for_s: f64,
}

/// Соединиться с сервером: подключение, имя, порт и какие виды адресов разрешены. Второе — по какому получилось.
pub type Dial = Arc<dyn Fn(&str, &str, u16, bool, bool) -> std::io::Result<(TcpStream, Option<bool>)> + Send + Sync>;
type Tell = Arc<dyn Fn(Event) + Send + Sync>;

pub struct Tunnel {
    state: Arc<State>,
    port: u16,
    /// новый на каждый запуск: чужие программы на этом компьютере через Киру не ходят
    secret: String,
    dial: Dial,
    live: Mutex<HashMap<u64, Live>>,
    ids: AtomicU64,
    busy: AtomicUsize,
    pub on_event: Mutex<Tell>,
}

/// Больше одновременно не бывает: защита от чужой программы, которая открывала бы соединения без счёта.
const MOST: usize = 256;
const HEAD: usize = 16_384;
const PATIENCE: Duration = Duration::from_secs(20);

/// Обычный путь: напрямую, сначала те адреса, что назвала система.
pub fn direct() -> Dial {
    Arc::new(|conn, host, port, v4, v6| {
        let mut last = std::io::Error::new(std::io::ErrorKind::AddrNotAvailable, "нет разрешённых адресов");
        for a in (host.trim_matches(['[', ']']), port).to_socket_addrs()?.filter(|a| if a.is_ipv6() { v6 } else { v4 }) {
            // Имя облачного сервера, ведущее внутрь компьютера или домашней сети, — ошибка или подмена.
            // Сервер, адрес которого задал человек, может стоять и там.
            if !home(conn) && !super::geo::public(a.ip()) {
                continue;
            }
            match TcpStream::connect_timeout(&a, PATIENCE) {
                Ok(s) => return Ok((s, Some(a.is_ipv6()))),
                Err(e) => last = e,
            }
        }
        Err(last)
    })
}

/// Сервер этого подключения выбрал сам человек, или стоит он в домашней сети.
fn home(conn: &str) -> bool {
    registry::get(conn).is_some_and(|l| l.custom || l.place != Place::Internet)
}
/// Сравнить, не подсказывая временем ответа, сколько знаков совпало.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |n, (x, y)| n | (x ^ y)) == 0
}

/// Заголовок просьбы до пустой строки. Остальное не читаем: там уже шифрованный разговор.
fn head(s: &mut TcpStream) -> Option<String> {
    s.set_read_timeout(Some(PATIENCE)).ok()?;
    let mut b = Vec::with_capacity(512);
    let mut one = [0u8; 1];
    while !b.ends_with(b"\r\n\r\n") {
        if b.len() >= HEAD || s.read(&mut one).ok()? == 0 {
            return None;
        }
        b.push(one[0]);
    }
    s.set_read_timeout(None).ok()?;
    String::from_utf8(b).ok()
}
/// «POST http://сервер:порт/путь» — куда соединиться и что сказать серверу. Одна просьба на соединение: следующая спросит заново.
fn plain(head: &str) -> Option<(String, String)> {
    let (first, rest) = head.split_once("\r\n")?;
    let mut w = first.split(' ');
    let (verb, u) = (w.next()?, reqwest::Url::parse(w.next()?).ok().filter(|u| u.scheme() == "http")?);
    let path = u.query().map_or(u.path().to_string(), |q| format!("{}?{q}", u.path()));
    let keep: String = rest.lines().filter(|l| !l.is_empty() && !["proxy-", "connection:"].iter().any(|k| l.to_ascii_lowercase().starts_with(k))).map(|l| format!("{l}\r\n")).collect();
    Some((format!("{}:{}", u.host_str()?, u.port().unwrap_or(80)), format!("{verb} {path} HTTP/1.1\r\n{keep}Connection: close\r\n\r\n")))
}
fn say(s: &mut TcpStream, line: &str, body: &str) {
    let _ = write!(s, "HTTP/1.1 {line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = s.shutdown(Shutdown::Write);
}

impl Tunnel {
    pub fn start(state: Arc<State>, dial: Dial) -> std::io::Result<Arc<Self>> {
        let l = TcpListener::bind(SocketAddr::from((IpAddr::V4(Ipv4Addr::LOCALHOST), 0)))?;
        let mut b = [0u8; 24];
        rand::thread_rng().fill_bytes(&mut b);
        let me = Arc::new(Tunnel {
            state, port: l.local_addr()?.port(), secret: b.iter().map(|x| format!("{x:02x}")).collect(), dial, live: Default::default(), ids: AtomicU64::new(1), busy: AtomicUsize::new(0), on_event: Mutex::new(Arc::new(|_| {})),
        });
        let w = Arc::downgrade(&me);
        std::thread::Builder::new().name("guard".into()).spawn(move || for s in l.incoming() {
            let Some(me) = w.upgrade() else { return };
            let Ok(s) = s else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            if me.busy.fetch_add(1, Ordering::SeqCst) >= MOST {
                me.busy.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let m = me.clone();
            // Поток не открылся — место всё равно освобождаем.
            if std::thread::Builder::new().name("guard-conn".into()).spawn(move || { m.serve(s); m.busy.fetch_sub(1, Ordering::SeqCst); }).is_err() {
                me.busy.fetch_sub(1, Ordering::SeqCst);
            }
        })?;
        Ok(me)
    }
    pub fn state(&self) -> &Arc<State> {
        &self.state
    }
    /// Адрес для подключения: имя в нём говорит, чьи это запросы.
    pub fn url(&self, conn: &str) -> String {
        format!("http://{}:{}@127.0.0.1:{}", registry::id(conn), self.secret, self.port)
    }
    fn tell(&self, e: Event) {
        let f = self.on_event.lock().unwrap().clone();
        f(e);
    }
    /// Кто пришёл. None — не наш.
    fn who(&self, head: &str) -> Option<&'static str> {
        let v = head.lines().find_map(|l| l.split_once(':').filter(|h| h.0.eq_ignore_ascii_case("proxy-authorization")))?.1.trim();
        let (kind, code) = v.split_once(' ')?;
        let pair = B64.decode(code.trim()).ok().filter(|_| kind.eq_ignore_ascii_case("basic"))?;
        let at = pair.iter().position(|b| *b == b':')?;
        same(&pair[at + 1..], self.secret.as_bytes()).then(|| registry::known(std::str::from_utf8(&pair[..at]).ok()?)).flatten()
    }

    fn serve(self: &Arc<Self>, mut a: TcpStream) {
        let Some(h) = head(&mut a) else { return };
        let Some(who) = self.who(&h) else { return say(&mut a, "407 Proxy Authentication Required\r\nProxy-Authenticate: Basic", "") };
        let mut first = h.lines().next().unwrap_or("").split(' ');
        let (verb, to) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
        // Без шифрования облачные нейросети не работают. Исключение — свой сервер человека, который он сам указал в настройках.
        let bare = (home(who) && verb != "CONNECT").then(|| plain(&h)).flatten();
        let to = bare.as_ref().map_or(to, |b| b.0.as_str());
        let Some((host, port)) = to.rsplit_once(':').and_then(|(h, p)| Some((h, p.parse::<u16>().ok()?))).filter(|x| (verb == "CONNECT" || bare.is_some()) && !x.0.is_empty()) else { return say(&mut a, "405 Method Not Allowed", "") };
        let (v, _) = self.state.ask_to(who, host);
        if !v.allow {
            return self.refuse(a, who, host, v);
        }
        let (mut b, six) = match (self.dial)(who, host, port, v.v4, v.v6) {
            Ok(x) => x,
            Err(e) => {
                log::info!("{who}: {host} не отвечает: {}", e.kind());
                return say(&mut a, "502 Bad Gateway", "");
            }
        };
        if !self.known_road(who, &b, six) {
            let _ = b.shutdown(Shutdown::Both);
            return self.refuse(a, who, host, Verdict::no(Status::UnknownLocation, v.local));
        }
        let _ = (a.set_nodelay(true), b.set_nodelay(true));
        let (Ok(a1), Ok(b1), Ok(mut a2), Ok(mut b2)) = (a.try_clone(), b.try_clone(), a.try_clone(), b.try_clone()) else { return };
        let (sent, got, cut) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let id = self.ids.fetch_add(1, Ordering::SeqCst);
        self.live.lock().unwrap().insert(id, Live { conn: who, host: host.into(), ends: [a1, b1], six, sent: sent.clone(), got: got.clone(), cut: cut.clone(), open: false, since: Instant::now() });
        // Записались — и спрашиваем снова: пока соединялись, сеть могла смениться.
        // Вопрос и отметка — под тем же замком, что и обход: допущенного соединения после запрета быть не может.
        let (ok, v) = {
            let mut all = self.live.lock().unwrap();
            let (v, _) = self.state.ask_to(who, host);
            let ok = all.get_mut(&id).is_some_and(|l| {
                l.open = l.fits(&v) && !l.cut.load(Ordering::SeqCst);
                l.open
            });
            if !ok {
                all.remove(&id);
            }
            (ok, v)
        };
        if !ok {
            let _ = b.shutdown(Shutdown::Both);
            return self.refuse(a, who, host, v);
        }
        self.tell(Event::Opened { id, conn: who, host: host.into() });
        let begun = match &bare {
            Some((_, first)) => {
                sent.fetch_add(first.len() as u64, Ordering::SeqCst);
                b.write_all(first.as_bytes())
            }
            None => a.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n"),
        };
        if begun.is_ok() {
            let (n, c) = (got.clone(), cut.clone());
            let back = std::thread::Builder::new().name("guard-back".into()).spawn(move || pump(&mut b2, &mut a2, &n, &c));
            if back.is_ok() {
                pump(&mut a, &mut b, &sent, &cut);
            }
            if let Ok(t) = back {
                let _ = t.join();
            }
        }
        let _ = (a.shutdown(Shutdown::Both), b.shutdown(Shutdown::Both));
        self.live.lock().unwrap().remove(&id);
        self.tell(Event::Closed { id, conn: who, host: host.into(), sent: sent.load(Ordering::SeqCst), got: got.load(Ordering::SeqCst), cut: cut.load(Ordering::SeqCst) });
    }
    /// Той ли дорогой пошли, которую проверяли. VPN может вести к отдельным серверам иначе, чем ко всем остальным:
    /// тогда страна или VPN известны для одной дороги, а запрос ушёл бы по другой.
    fn known_road(&self, who: &str, s: &TcpStream, six: Option<bool>) -> bool {
        let r = self.state.rules();
        let link = registry::get(who);
        let (Some(six), Some(p)) = (six, r.policy(who, link.as_deref(), false)) else { return true };
        if p.idle() || link.is_some_and(|l| l.place != Place::Internet) || r.nap > super::keep::ms() {
            return true;
        }
        let (paths, roads) = (self.state.paths(), self.state.roads());
        let proved = if six { paths.from6.or(roads.v6.map(|w| w.addr)) } else { paths.from4.or(roads.v4.map(|w| w.addr)) };
        match (proved, s.local_addr()) {
            // Мимо VPN или доверенной сети — нарушение известное. Для условий о стране это лишь непроверенная дорога.
            (Some(a), Ok(b)) => super::road::same(a, b.ip()) || (p.fail_open && !(p.checks.vpn || p.checks.nets)),
            // Дорога проверкой не названа: для условий о стране сверять не с чем, а VPN и сеть без неё не доказаны.
            _ => p.fail_open || !(p.checks.vpn || p.checks.nets),
        }
    }
    fn refuse(&self, mut a: TcpStream, who: &'static str, host: &str, verdict: Verdict) {
        // Сначала причина, потом отказ: к ошибке окно уже знает, что её вызвало.
        self.tell(Event::Refused { conn: who, host: host.into(), verdict });
        say(&mut a, "403 Forbidden", "AI Connection Guard");
    }

    /// Оборвать всё, чему сейчас нельзя. Сколько допущенных остановили.
    pub fn sweep(&self) -> usize {
        let live = self.live.lock().unwrap();
        // Ещё не допущенное рвём всегда: оно ждёт ответа двери, и терять там нечего.
        live.values().filter(|l| { let v = self.state.ask_to(l.conn, &l.host).0; !l.fits(&v) && (!l.open || v.allow || self.state.cancels(&v)) }).map(Live::kill).filter(|now| *now).count()
    }
    /// Оборвать все соединения одного подключения.
    pub fn cut_all(&self, conn: &str) -> usize {
        self.live.lock().unwrap().values().filter(|l| l.conn == conn).map(Live::kill).filter(|now| *now).count()
    }
    /// Оборвать одно соединение по просьбе человека.
    pub fn cut(&self, id: u64) -> bool {
        self.live.lock().unwrap().get(&id).map(Live::kill).is_some()
    }
    pub fn rows(&self) -> Vec<Row> {
        let mut v: Vec<Row> = self.live.lock().unwrap().iter().filter(|(_, l)| l.open && !l.cut.load(Ordering::SeqCst)).map(|(id, l)| Row { id: *id, conn: l.conn, host: l.host.clone(), sent: l.sent.load(Ordering::SeqCst), got: l.got.load(Ordering::SeqCst), for_s: l.since.elapsed().as_secs_f64() }).collect();
        v.sort_unstable_by_key(|r| r.id);
        v
    }
    /// Обрывать идущее сразу после каждого запрета.
    pub fn follow(self: &Arc<Self>) {
        let w: Weak<Tunnel> = Arc::downgrade(self);
        *self.state.on_shut.lock().unwrap() = Arc::new(move || if let Some(t) = w.upgrade() { t.sweep(); });
    }
}

/// Перекладывать из одного конца в другой. Конец передаём дальше, а не рвём: ответ после него ещё идёт.
fn pump(from: &mut TcpStream, to: &mut TcpStream, n: &AtomicU64, cut: &AtomicBool) {
    let _ = from.set_read_timeout(Some(Duration::from_millis(500)));
    let mut b = vec![0u8; 32_768];
    loop {
        match from.read(&mut b) {
            Ok(k) if k > 0 && !cut.load(Ordering::SeqCst) => {
                if to.write_all(&b[..k]).is_err() {
                    let _ = from.shutdown(Shutdown::Both);
                    return;
                }
                n.fetch_add(k as u64, Ordering::SeqCst);
            }
            Ok(_) => {
                let _ = to.shutdown(Shutdown::Write);
                return;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // Тишина: в Windows закрытие с другой стороны потока спящее чтение не будит, поэтому об обрыве спрашиваем сами.
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) && !cut.load(Ordering::SeqCst) => {}
            Err(_) => {
                let _ = to.shutdown(Shutdown::Both);
                return;
            }
        }
    }
}
