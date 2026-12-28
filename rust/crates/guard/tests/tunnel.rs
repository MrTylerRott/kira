//! Дверь Guard: что на самом деле дошло до сервера, считает сам сервер, а не Кира.
use kira_guard::policy::{Family, Net, Own, Rules, Use};
use kira_guard::registry::{self, Link};
use kira_guard::state::State;
use kira_guard::tunnel::{direct, Dial, Event, Tunnel};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Сервер: сколько соединений принял и сколько байтов получил. Без конца шлёт ответ.
#[derive(Default)]
struct Far {
    came: AtomicUsize,
    bytes: AtomicU64,
}
struct Bench {
    far: Arc<Far>,
    state: Arc<State>,
    door: Arc<Tunnel>,
    events: Arc<Mutex<Vec<Event>>>,
}
fn at(c: &str) -> Net {
    Net::Known { v4: Family::In(c.into()), v6: Family::Absent }
}
/// Под защитой всё, кроме groq.
fn rules() -> Rules {
    Rules { on: true, blocked: vec!["RU".into()], each: [("groq".to_string(), Own { by: Use::Off, ..Default::default() })].into(), ..Default::default() }
}
fn bench(slow: Duration) -> Bench {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let far = Arc::new(Far::default());
    let f = far.clone();
    std::thread::spawn(move || for s in l.incoming().flatten() {
        let f = f.clone();
        std::thread::spawn(move || {
            f.came.fetch_add(1, Ordering::SeqCst);
            let (mut r, mut w) = (s.try_clone().unwrap(), s);
            std::thread::spawn(move || while w.write_all(b"slovo ").is_ok() { std::thread::sleep(Duration::from_millis(5)) });
            let mut b = [0u8; 4096];
            while let Ok(n) = r.read(&mut b) {
                if n == 0 { return }
                f.bytes.fetch_add(n as u64, Ordering::SeqCst);
            }
        });
    });
    let dial: Dial = Arc::new(move |_, _, _, v4, _| {
        std::thread::sleep(slow);
        assert!(v4);
        Ok((TcpStream::connect(("127.0.0.1", port))?, Some(false)))
    });
    let state = State::new(rules());
    let door = Tunnel::start(state.clone(), dial).unwrap();
    door.follow();
    let events = Arc::new(Mutex::new(vec![]));
    let e = events.clone();
    *door.on_event.lock().unwrap() = Arc::new(move |x| e.lock().unwrap().push(x));
    Bench { far, state, door, events }
}
/// Прийти к двери: первая строка ответа и сама связь.
fn knock(url: &str, ask: &str) -> (String, TcpStream) {
    use base64::Engine as _;
    let (pair, addr) = url.strip_prefix("http://").unwrap().split_once('@').unwrap();
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "{ask} HTTP/1.1\r\nHost: x\r\nProxy-Authorization: Basic {}\r\n\r\n", base64::engine::general_purpose::STANDARD.encode(pair)).unwrap();
    let mut b = vec![];
    let mut one = [0u8; 1];
    while !b.ends_with(b"\r\n\r\n") && s.read(&mut one).unwrap_or(0) == 1 {
        b.push(one[0]);
    }
    (String::from_utf8(b).unwrap().lines().next().unwrap_or("").into(), s)
}
const TO: &str = "CONNECT api.openai.com:443";
fn soon(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}
impl Bench {
    fn go(&self, conn: &str) -> (String, TcpStream) {
        knock(&self.door.url(conn), TO)
    }
    fn prove(&self, c: &str) {
        assert!(self.state.check().unwrap().finish(at(c)));
    }
}

#[test]
fn nothing_reaches_the_server_until_allowed() {
    let b = bench(Duration::ZERO);
    let shut = |b: &Bench, conn: &str| {
        let was = b.far.came.load(Ordering::SeqCst);
        assert!(b.go(conn).0.contains("403"), "{conn}");
        assert_eq!(b.far.came.load(Ordering::SeqCst), was, "до сервера дошло");
    };
    shut(&b, "openai"); // программа только запустилась
    b.prove("RU");
    shut(&b, "openai");
    shut(&b, "claude-plan");
    assert!(b.go("groq").0.contains("200"), "незащищённые работают");
    soon("сервер увидел Groq", || b.far.came.load(Ordering::SeqCst) == 1);
    b.state.changed();
    shut(&b, "openai");
    b.prove("DE");
    let (line, mut s) = b.go("openai");
    assert!(line.contains("200"));
    s.write_all(&[7; 5000]).unwrap();
    soon("байты дошли", || b.far.bytes.load(Ordering::SeqCst) == 5000);
    let r = b.door.rows();
    assert!(r.iter().any(|r| r.conn == "openai" && r.host == "api.openai.com" && r.sent == 5000), "{r:?}");
    drop(s);
    soon("соединение закрыто", || b.events.lock().unwrap().iter().any(|e| matches!(e, Event::Closed { conn: "openai", sent: 5000, cut: false, .. })));
    assert_eq!(b.events.lock().unwrap().iter().filter(|e| matches!(e, Event::Refused { .. })).count(), 4);
}

#[test]
fn a_change_cuts_what_is_running() {
    let b = bench(Duration::ZERO);
    b.prove("DE");
    let (_, mut guarded) = b.go("openai");
    let (_, mut free) = b.go("groq");
    let mut buf = [0u8; 64];
    guarded.read_exact(&mut buf[..6]).unwrap();
    // Без остановки шлёт и клиент: как большая просьба или запись голоса.
    let mut up = guarded.try_clone().unwrap();
    let pushing = std::thread::spawn(move || while up.write_all(&[1; 1024]).is_ok() { std::thread::sleep(Duration::from_millis(1)) });
    std::thread::sleep(Duration::from_millis(50));
    let t = Instant::now();
    b.state.changed();
    let took = t.elapsed();
    while guarded.read(&mut buf).is_ok_and(|n| n > 0) {}
    pushing.join().unwrap();
    println!("запрет и обрыв: {took:?}, клиент узнал через {:?}", t.elapsed());
    assert!(took < Duration::from_millis(50) && t.elapsed() < Duration::from_millis(500));
    std::thread::sleep(Duration::from_millis(50));
    let (n, came) = (b.far.bytes.load(Ordering::SeqCst), b.far.came.load(Ordering::SeqCst));
    // Повторы, как у SDK: сколько ни стучись, наружу не уходит ничего.
    for _ in 0..20 {
        assert!(b.go("openai").0.contains("403"));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((b.far.bytes.load(Ordering::SeqCst), b.far.came.load(Ordering::SeqCst)), (n, came));
    free.read_exact(&mut buf[..6]).unwrap();
    assert!(b.events.lock().unwrap().iter().any(|e| matches!(e, Event::Closed { conn: "openai", cut: true, .. })));
    // Человек остановил всё — и незащищённое тоже; по одному тоже можно.
    b.state.set_rules(|r| r.stop = true);
    while free.read(&mut buf).is_ok_and(|n| n > 0) {}
    b.state.set_rules(|r| r.stop = false);
    let (_, mut one) = b.go("groq");
    soon("видно в списке", || b.door.rows().len() == 1);
    assert!(b.door.cut(b.door.rows()[0].id) && !b.door.cut(999));
    while one.read(&mut buf).is_ok_and(|n| n > 0) {}
    soon("список пуст", || b.door.rows().is_empty());
}

#[test]
fn a_change_while_connecting_is_caught() {
    let b = bench(Duration::from_millis(1500));
    b.prove("DE");
    let url = b.door.url("openai");
    let t = std::thread::spawn(move || knock(&url, TO).0);
    std::thread::sleep(Duration::from_millis(300));
    b.state.changed();
    assert!(t.join().unwrap().contains("403"));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(b.far.bytes.load(Ordering::SeqCst), 0);
}

#[test]
fn many_changes_in_a_row_never_leak() {
    let b = bench(Duration::ZERO);
    let (stop, bad) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let all: Vec<_> = (0..6).map(|_| {
        let (url, stop) = (b.door.url("openai"), stop.clone());
        std::thread::spawn(move || while stop.load(Ordering::SeqCst) == 0 { drop(knock(&url, TO)) })
    }).collect();
    for i in 0..60 {
        b.prove("DE");
        std::thread::sleep(Duration::from_millis(3));
        b.state.changed();
        if i % 2 == 0 {
            b.state.changed();
        }
        // Запрет вернулся — значит, допущенных соединений больше нет и не появится: обход после него никого не находит.
        std::thread::sleep(Duration::from_millis(4));
        if b.door.sweep() > 0 {
            bad.fetch_add(1, Ordering::SeqCst);
        }
    }
    stop.store(1, Ordering::SeqCst);
    all.into_iter().for_each(|t| t.join().unwrap());
    assert_eq!(bad.load(Ordering::SeqCst), 0);
}

#[test]
fn strangers_and_other_talk_are_refused() {
    let b = bench(Duration::ZERO);
    b.prove("DE");
    let good = b.door.url("openai");
    let (pair, addr) = good.strip_prefix("http://").unwrap().split_once('@').unwrap();
    let secret = pair.split_once(':').unwrap().1;
    for bad in [format!("http://openai:{}@{addr}", "0".repeat(secret.len())), format!("http://openai:@{addr}"), format!("http://nobody:{secret}@{addr}")] {
        assert!(knock(&bad, TO).0.contains("407"), "{bad}");
    }
    for ask in ["GET http://api.openai.com/v1/models", "POST /v1/responses", "CONNECT api.openai.com", "CONNECT :443"] {
        assert!(knock(&good, ask).0.contains("405"), "{ask}");
    }
    assert_eq!(b.far.came.load(Ordering::SeqCst), 0);
    // Обычный путь внутрь компьютера и домашней сети не ведёт.
    for host in ["127.0.0.1", "localhost", "192.168.1.1", "[::1]"] {
        assert!(direct()("openai", host, 9, true, true).is_err(), "{host}");
    }
}

/// Соединение ушло не той дорогой, что проверена. Мимо доверенной сети или VPN — нарушение известное, и Fail Open его не прощает.
#[test]
fn another_road_is_refused_even_when_failing_open() {
    use kira_guard::policy::Mode;
    use kira_guard::road::{Face, Roads, Trust, Way, Wire};
    let b = bench(Duration::ZERO);
    let way = |ip: &str| Roads { v4: Some(Way { addr: ip.parse().unwrap(), face: Face { name: "eth9".into(), title: "eth9".into(), kind: Wire::Cable }, gate: None, mac: String::new() }), ..Default::default() };
    let try_it = |mode: Mode, open: bool, ip: &str| {
        b.state.set_rules(|r| (r.mode, r.fail_open, r.nets) = (mode, open, vec![Trust { face: "eth9".into(), ..Default::default() }]));
        b.state.set_roads(way(ip));
        b.prove("DE");
        b.go("openai").0.contains("200")
    };
    assert!(try_it(Mode::Trusted, false, "127.0.0.1"), "дорога та самая");
    assert!(!try_it(Mode::Trusted, false, "10.9.9.9") && !try_it(Mode::Trusted, true, "10.9.9.9"));
    // Для условий о стране это лишь непроверенная дорога: закрывает Fail Closed, пропускает Fail Open.
    assert!(!try_it(Mode::Block, false, "10.9.9.9") && try_it(Mode::Block, true, "10.9.9.9"));
}

/// Настоящий клиент Киры: ходит через дверь, а отказ приходит ошибкой, и запрос наружу не уходит.
#[test]
fn reqwest_goes_through_the_door() {
    let b = bench(Duration::ZERO);
    let http = reqwest::blocking::Client::builder().proxy(reqwest::Proxy::all(b.door.url("openai")).unwrap()).timeout(Duration::from_secs(3)).build().unwrap();
    assert!(http.get("https://api.openai.com/v1/models").send().is_err());
    assert_eq!(b.far.came.load(Ordering::SeqCst), 0);
    assert!(matches!(&b.events.lock().unwrap()[..], [Event::Refused { conn: "openai", host, .. }] if host == "api.openai.com"));
    b.prove("DE");
    let _ = http.get("https://api.openai.com/v1/models").send(); // сервер отвечает не по TLS: важно, что пришли к нему
    soon("дошли до сервера", || b.far.came.load(Ordering::SeqCst) == 1);
}

/// Свой сервер человека без шифрования: просьба доходит целой, наш пароль к двери — нет, запрет действует так же.
#[test]
fn an_own_plain_server_works_too() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let got = Arc::new(Mutex::new(Vec::<String>::new()));
    let g2 = got.clone();
    std::thread::spawn(move || for mut s in l.incoming().flatten() {
        let mut b = vec![0; 8192];
        let mut n = 0;
        while !String::from_utf8_lossy(&b[..n]).ends_with("privet") { n += s.read(&mut b[n..]).unwrap(); }
        g2.lock().unwrap().push(String::from_utf8_lossy(&b[..n]).into_owned());
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    let state = {
        // Адрес этого сервера задал сам человек.
        registry::set(vec![Link { id: registry::id("own"), custom: true, ..Default::default() }]);
        State::new(rules())
    };
    let door = Tunnel::start(state.clone(), direct()).unwrap();
    door.follow();
    let http = reqwest::blocking::Client::builder().proxy(reqwest::Proxy::all(door.url("own")).unwrap()).build().unwrap();
    let ask = || http.post(format!("http://127.0.0.1:{port}/v1/chat?x=1")).body("privet").send().unwrap();
    assert_eq!(ask().status().as_u16(), 403);
    assert!(got.lock().unwrap().is_empty());
    state.check().unwrap().finish(at("DE"));
    assert_eq!(ask().text().unwrap(), "ok");
    let g = got.lock().unwrap()[0].clone();
    assert!(g.starts_with("POST /v1/chat?x=1 HTTP/1.1\r\n") && !g.to_lowercase().contains("proxy-"), "{g}");
}
