//! Настоящая смена маршрута в настоящей системе: ловит ли Кира событие и за сколько закрывает допуск.
//! Меняет таблицу маршрутов (один адрес, 1.1.1.1), поэтому запускается только нарочно:
//! Linux — в контейнере с NET_ADMIN; Windows — от администратора; macOS — где sudo не спрашивает пароль.
use kira_guard::center::Guard;
use kira_guard::policy::Status;
use kira_guard::registry::{self, Link};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn run(line: &str) -> bool {
    let mut w = line.split('|');
    let o = Command::new(w.next().unwrap()).args(w).output().unwrap();
    if !o.status.success() { println!("{line}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) }
    o.status.success()
}
#[cfg(target_os = "linux")]
const WAYS: (&str, &str) = ("busybox|ip|route|add|1.1.1.1/32|dev|lo|src|127.0.0.1", "busybox|ip|route|del|1.1.1.1/32|dev|lo");
#[cfg(target_os = "macos")]
const WAYS: (&str, &str) = ("sudo|-n|route|-n|add|-host|1.1.1.1|127.0.0.1", "sudo|-n|route|-n|delete|-host|1.1.1.1");
#[cfg(windows)]
const WAYS: (&str, &str) = ("netsh|interface|ipv4|add|route|1.1.1.1/32|1|store=active", "netsh|interface|ipv4|delete|route|1.1.1.1/32|1|store=active");

fn show(what: &str, mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    println!("{what}: половина до {:.1} мс, 95% до {:.1} мс, хуже всего {:.1} мс, замеров {}", at(0.5), at(0.95), at(1.0), v.len());
    at(0.5)
}

#[test]
#[ignore = "меняет маршруты системы"]
fn a_real_change_is_caught_by_the_event() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    std::thread::spawn(move || for mut c in l.incoming().flatten() {
        let _ = c.read(&mut [0; 4096]);
        let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n88.198.0.1");
    });
    let _ = run(WAYS.1);
    let dir = tempfile::tempdir().unwrap();
    let g = Guard::open(dir.path());
    *g.sites.lock().unwrap() = Some(vec![(url, String::new())]);
    g.sync(vec![Link { id: registry::id("openai"), ..Default::default() }]);
    // Когда допуск закрылся: сразу после запрета, ещё до проверки.
    let (began, shut) = (Instant::now(), Arc::new(AtomicU64::new(0)));
    let (s, st) = (shut.clone(), g.state.clone());
    let before = g.state.on_shut.lock().unwrap().clone();
    *g.state.on_shut.lock().unwrap() = Arc::new(move || {
        if st.ask("openai").0.status == Status::NetworkChanged { let _ = s.compare_exchange(0, began.elapsed().as_micros() as u64, Ordering::SeqCst, Ordering::SeqCst); }
        before();
    });
    g.edit(|s| (s.rules.on, s.rules.blocked) = (true, vec!["RU".into()])).unwrap();
    g.start();
    let settle = || { let end = Instant::now() + Duration::from_secs(8); while !g.state.ask("openai").0.allow { assert!(Instant::now() < end, "{:?}", g.state.ask("openai")); std::thread::sleep(Duration::from_millis(5)) } };
    settle();
    let (mut caught, mut react, mut whole) = (vec![], vec![], vec![]);
    for i in 0..30 {
        std::thread::sleep(Duration::from_millis(300));
        shut.store(0, Ordering::SeqCst);
        // Команда идёт отдельно: маршрут меняется где-то посреди её работы, и ждать её конца — значит опоздать.
        let from = began.elapsed().as_micros() as u64;
        let t = std::thread::spawn(move || run(if i % 2 == 0 { WAYS.0 } else { WAYS.1 }));
        let end = Instant::now() + Duration::from_secs(5);
        while shut.load(Ordering::SeqCst) == 0 { assert!(Instant::now() < end, "смена {i} не замечена"); std::thread::sleep(Duration::from_micros(200)) }
        caught.push((shut.load(Ordering::SeqCst) - from) as f64 / 1000.0);
        assert!(t.join().unwrap(), "маршрут не изменился");
        react.push(g.pace.lock().unwrap().shut_ms);
        settle();
        whole.push(g.pace.lock().unwrap().whole_ms);
    }
    let _ = run(WAYS.1);
    // Запуск самой команды тоже входит в это время: настоящая задержка меньше.
    let typical = show("от запуска команды до закрытого допуска", caught);
    let react = show("от события системы до закрытого допуска", react);
    show("от события до решения (сайт проверки — здесь же)", whole);
    println!("отпечаток: {:?}", kira_guard::watch::print());
    // Ждать опроса пришлось бы до двух секунд, в среднем одну: значит, сработало событие.
    assert!(typical < 700.0, "сработал опрос, а не событие");
    assert!(react < 50.0);
}
