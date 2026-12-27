//! Защита целиком: настоящие дверь, цикл проверок, журнал и счётчики. Вместо интернета — серверы здесь же, и что до них дошло, считают они.
//! Один тест на файл: защита в программе одна. Буквы и номера в скобках — тесты из задания (раздел 29).
use kira_guard::center::{Guard, Level, News, Settings, Topic};
use kira_guard::journal::Kind;
use kira_guard::policy::{Action, Back, Checks, Mode, Own, Scope, Status, Use};
use kira_guard::registry::{self, Kind as What, Link, Place};
use kira_guard::watch::Hint;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Сайт «какой у меня адрес»: отвечает тем, что ему велели. Пусто — молчит, «!» — непонятное.
struct Site { say: Mutex<String>, slow: AtomicU64, asked: AtomicUsize, port: u16 }
fn site() -> Arc<Site> {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let s = Arc::new(Site { say: Mutex::new("88.198.0.1".into()), slow: AtomicU64::new(0), asked: AtomicUsize::new(0), port: l.local_addr().unwrap().port() });
    let me = s.clone();
    std::thread::spawn(move || for mut c in l.incoming().flatten() {
        let me = me.clone();
        std::thread::spawn(move || {
            let _ = c.read(&mut [0; 4096]);
            me.asked.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(me.slow.load(Ordering::SeqCst)));
            let say = me.say.lock().unwrap().clone();
            if !say.is_empty() {
                let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{say}", say.len());
            }
        });
    });
    s
}
impl Site { fn say(&self, ip: &str) { *self.say.lock().unwrap() = ip.into() } }
const RU: &str = "77.88.8.8";
const DE: &str = "88.198.0.1";
const DE2: &str = "88.198.0.99";
const CN: &str = "114.114.114.114";

/// Сервер нейросети: сколько соединений и байтов получил; без конца отвечает.
#[derive(Default)]
struct Far { came: AtomicUsize, bytes: AtomicU64 }
fn far() -> (Arc<Far>, u16) {
    let (l, f) = (TcpListener::bind("127.0.0.1:0").unwrap(), Arc::new(Far::default()));
    let (port, me) = (l.local_addr().unwrap().port(), f.clone());
    std::thread::spawn(move || for s in l.incoming().flatten() {
        let f = me.clone();
        f.came.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let (mut r, mut w) = (s.try_clone().unwrap(), s);
            std::thread::spawn(move || while w.write_all(b"slovo ").is_ok() { std::thread::sleep(Duration::from_millis(5)) });
            let mut b = [0; 4096];
            while let Ok(n) = r.read(&mut b) { if n == 0 { return } f.bytes.fetch_add(n as u64, Ordering::SeqCst); }
        });
    });
    (f, port)
}
fn knock(url: &str, port: u16) -> (bool, TcpStream) {
    use base64::Engine as _;
    let (pair, addr) = url.strip_prefix("http://").unwrap().split_once('@').unwrap();
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "CONNECT 127.0.0.1:{port} HTTP/1.1\r\nProxy-Authorization: Basic {}\r\n\r\n", base64::engine::general_purpose::STANDARD.encode(pair)).unwrap();
    let (mut b, mut one) = (vec![], [0u8; 1]);
    while !b.ends_with(b"\r\n\r\n") && s.read(&mut one).unwrap_or(0) == 1 { b.push(one[0]) }
    (String::from_utf8_lossy(&b).starts_with("HTTP/1.1 200"), s)
}
fn soon(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while !f() { assert!(Instant::now() < end, "не дождались: {what}"); std::thread::sleep(Duration::from_millis(3)) }
}

fn link(id: &str) -> Link {
    // Адрес сервера задал «человек»: только таким можно стоять на этом же компьютере, где мы и считаем байты.
    Link { id: registry::id(id), group: id.split('.').next().unwrap().into(), name: id.into(), host: "127.0.0.1".into(), custom: true, ..Default::default() }
}

#[test]
fn the_whole_guard() {
    for k in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "NO_PROXY", "no_proxy"] { std::env::remove_var(k) }
    let dir = tempfile::tempdir().unwrap();
    let (ip, other, (cloud, port)) = (site(), site(), far());
    let g = Guard::open(dir.path());
    let url = |s: &Site| format!("http://127.0.0.1:{}", s.port);
    // Проверочных сайтов два: второй нужен, когда первый молчит.
    *g.sites.lock().unwrap() = Some(vec![(url(&ip), String::new()), (url(&other), String::new())]);
    *g.shaky.lock().unwrap() = Duration::ZERO; // до проверки качки каждое сообщение — само по себе
    let local = Link { place: Place::Device, ..link("ollama") };
    let auto = Link { kind: What::Service { by_request: false }, ..link("update") };
    let asked = Link { kind: What::Service { by_request: true }, ..link("models") };
    let base = || vec![link("a"), link("b"), local.clone(), auto.clone(), asked.clone()];
    g.sync(base());
    let news = Arc::new(Mutex::new(Vec::<News>::new()));
    let n = news.clone();
    *g.on_news.lock().unwrap() = Arc::new(move |x| n.lock().unwrap().push(x.clone()));
    let status = |id: &str| g.state.ask(id).0.status;
    let open = |id: &str| g.state.ask(id).0.allow;
    let settle = |what: &str| soon(what, || !status("a").busy());
    let count = |k: Kind| g.journal.all().iter().filter(|e| e.kind == k).count();
    let told = |t: Topic| { let x = news.lock().unwrap().iter().any(|n| n.topic == t); x };
    let door = g.door.clone().unwrap();
    let go = |id: &str| knock(&door.url(id), port);
    let shut = |id: &str| { let was = cloud.came.load(Ordering::SeqCst); let r = go(id).0; std::thread::sleep(Duration::from_millis(15)); !r && cloud.came.load(Ordering::SeqCst) == was };
    let change = || { let e = g.state.epoch(); g.ring(Hint::Gate); soon("событие замечено", || g.state.epoch() > e) };
    let mut b = [0; 512];

    // Пока человек не согласился, защиты нет и наружу никто не ходит; страна за него не выбрана; монитор считает.
    g.start();
    std::thread::sleep(Duration::from_millis(300));
    let s = g.settings();
    assert_eq!((s.rules.on, s.rules.blocked.len(), s.rules.allowed.len(), ip.asked.load(Ordering::SeqCst)), (false, 0, 0, 0));
    assert!(open("a") && open("b") && g.level().0 == Level::Disabled);
    { let (ok, mut s) = go("a"); assert!(ok); s.write_all(&[1; 3000]).unwrap(); soon("сервер получил", || cloud.bytes.load(Ordering::SeqCst) >= 3000); }
    soon("байты посчитаны", || g.meter.session().get("a").is_some_and(|s| s.sent == 3000 && s.got > 0));

    // Включили, а условий ещё нет: ничего не закрыто, наружу не спрашиваем и «защищено» не говорим.
    g.turn(true).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(open("a") && ip.asked.load(Ordering::SeqCst) == 0 && g.level() == (Level::Limited, vec!["empty"]));
    g.edit(|s| s.rules.blocked = vec!["RU".into()]).unwrap();
    settle("первая проверка");
    assert!(open("a") && g.level().0 == Level::Protected && open("ollama"));

    // A1: разрешённая страна → запрещённая. Запрет раньше проверки, идущее обрывается (B1, B2, E7).
    let (_, mut live) = go("a");
    live.write_all(&[2; 1000]).unwrap();
    let mut up = live.try_clone().unwrap();
    let pushing = std::thread::spawn(move || while up.write_all(&[3; 512]).is_ok() { std::thread::sleep(Duration::from_millis(1)) });
    ip.say(RU);
    ip.slow.store(400, Ordering::SeqCst);
    change();
    assert_eq!((status("a"), g.level().0), (Status::NetworkChanged, Level::Checking), "проверка ещё идёт, а допуск уже закрыт");
    assert!(shut("a") && shut("b"));
    while live.read(&mut b).is_ok_and(|n| n > 0) {}
    pushing.join().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    let got = cloud.bytes.load(Ordering::SeqCst);
    settle("вторая проверка");
    assert_eq!((status("a"), g.state.ask("b").0.country.as_deref(), g.level().0), (Status::BlockedCountry, Some("RU"), Level::Blocked));
    // B8: повторы сколько угодно раз — до сервера не доходит ни байта. E8: одновременно тоже.
    std::thread::scope(|s| for _ in 0..5 { s.spawn(|| for _ in 0..5 { assert!(!go("a").0) }); });
    assert_eq!(cloud.bytes.load(Ordering::SeqCst), got);
    soon("попытки посчитаны", || g.meter.session()["a"].refused >= 25);
    assert_eq!(g.meter.session()["a"].prevented, 0, "попытка соединиться — ещё не просьба");
    let note = |k: Kind| g.journal.all().into_iter().find(|e| e.kind == k).unwrap();
    assert!(note(Kind::Prevented).times >= 20 && note(Kind::Prevented).why == "BLOCKED_COUNTRY", "повторы — одной строкой");
    soon("сообщение о приостановке", || told(Topic::Stopped));
    { let l = news.lock().unwrap(); let n = l.iter().find(|n| n.topic == Topic::Stopped).unwrap(); assert_eq!((n.links.clone(), n.verdict.as_ref().unwrap().country.as_deref()), (vec!["a", "b"], Some("RU"))); }
    let p = *g.pace.lock().unwrap();
    assert!(p.shut_ms < 50.0 && p.cut >= 1 && p.geo_ms < 20.0, "{p:?}");
    println!("запрет и обрыв за {:.2} мс", p.shut_ms);

    // A2: обратно — возвращается само. A3: другой адрес в той же стране ничего не закрывает.
    ip.slow.store(0, Ordering::SeqCst);
    ip.say(DE);
    change();
    settle("возвращение");
    assert!(open("a") && go("a").0);
    soon("сообщение о возвращении", || told(Topic::Back));
    let e = g.state.epoch();
    ip.say(DE2);
    g.want();
    soon("новый адрес замечен", || count(Kind::Ip) > 0 && g.state.paths().ip4.is_some_and(|a| a.to_string() == DE2));
    assert!(open("a") && g.state.epoch() == e);
    // Страна сменилась без события сети: повторная проверка закрывает и обрывает.
    let (_, mut live) = go("a");
    ip.say(RU);
    g.want();
    soon("страна замечена без события", || status("a") == Status::BlockedCountry);
    while live.read(&mut b).is_ok_and(|n| n > 0) {}

    // A13: быстрая череда сетей — старая проверка ничего не открывает.
    ip.say(DE);
    ip.slow.store(150, Ordering::SeqCst);
    change();
    std::thread::sleep(Duration::from_millis(260));
    ip.say(RU);
    for _ in 0..5 { change(); std::thread::sleep(Duration::from_millis(20)); assert!(shut("a")) }
    settle("после череды");
    assert_eq!(status("a"), Status::BlockedCountry);
    ip.slow.store(0, Ordering::SeqCst);

    // A11: первый сайт молчит — отвечает второй; молчат оба или врут — не пускаем (E5), потом пробуем сами.
    ip.say("");
    other.say(DE);
    change();
    settle("второй сайт");
    assert!(open("a"));
    ip.say("!");
    other.say("192.168.0.1");
    change();
    settle("никто не знает");
    assert!(shut("a") && g.level().0 == Level::Error && count(Kind::CheckFail) > 0);
    g.edit(|s| s.rules.fail_open = true).unwrap();
    assert!(open("a"), "Fail Open: человек выбрал пропускать");
    assert_eq!(g.settings().profile, "custom", "готовый профиль так не умеет");
    g.edit(|s| s.rules.fail_open = false).unwrap();
    ip.say(DE);
    soon("повторная проверка", || open("a"));

    // A12: нужны две проверки подряд, а сайты называют разные страны.
    g.edit(|s| s.need = 2).unwrap();
    ip.say(DE);
    other.say(RU);
    change();
    settle("источники не сошлись");
    assert!(!open("a") && g.last.lock().unwrap().split);
    other.say(DE);
    soon("сошлись", || open("a"));
    // Сеть сменилась — и ещё пауза перед возвращением.
    g.edit(|s| (s.need, s.delay_s) = (1, 1)).unwrap();
    change();
    let t = Instant::now();
    settle("пауза перед возвращением");
    assert!(open("a") && t.elapsed() > Duration::from_millis(700));
    g.edit(|s| s.delay_s = 0).unwrap();

    // C7, правила на ходу: список стран меняют во время ответа.
    ip.say(CN);
    change();
    settle("Китай");
    let (ok, mut live) = go("a");
    assert!(ok);
    g.edit(|s| s.rules.blocked = vec!["cn".into(), "CN".into(), "IR".into(), "??".into()]).unwrap();
    assert_eq!(g.settings().rules.blocked, ["CN", "IR"]);
    while live.read(&mut b).is_ok_and(|n| n > 0) {}
    assert!(shut("a"));
    g.edit(|s| (s.rules.mode, s.rules.allowed) = (Mode::Allow, vec![])).unwrap();
    assert!(!open("a"), "пустой список разрешённых никого не пускает");
    g.edit(|s| s.rules.allowed = vec!["CN".into()]).unwrap();
    assert!(open("a"));
    g.edit(|s| s.rules.mode = Mode::Block).unwrap();

    // C8, C10: новый поставщик и второй аккаунт под защитой сразу, правила у аккаунтов разные.
    let mut more = base();
    more.extend([link("a.2"), link("c")]);
    g.sync(more.clone());
    assert!(!open("a.2") && !open("c") && count(Kind::Link) > 0);
    g.edit(|s| { s.rules.each.insert("a.2".into(), Own { by: Use::Own, checks: Checks { block: true, ..Default::default() }, blocked: vec!["RU".into()], ..Default::default() }); }).unwrap();
    assert!(open("a.2") && go("a.2").0 && !open("a"));
    // Защищать только выбранные; новое подключение — как просили.
    g.edit(|s| (s.rules.scope, s.rules.links) = (Scope::Chosen, vec!["b".into()])).unwrap();
    assert!(open("a") && !open("b") && open("c"));
    more.push(link("d"));
    g.sync(more.clone());
    assert!(!open("d"), "новые защищаются сами");
    g.edit(|s| s.rules.fresh = false).unwrap();
    more.push(link("e"));
    g.sync(more);
    assert!(open("e"));
    // C9: удалённое забывается вместе с правилами. Смена места сервера меняет решение.
    g.sync(base());
    assert!(!g.settings().rules.each.contains_key("a.2") && g.settings().rules.links == ["b"]);
    let mut home = base();
    home[1].place = Place::Lan;
    g.sync(home);
    assert!(open("b"), "сервер дома в интернет не ходит");
    g.sync(base());
    g.edit(|s| (s.rules.scope, s.rules.fresh) = (Scope::All, true)).unwrap();
    // Только предупреждать.
    news.lock().unwrap().clear();
    g.edit(|s| s.rules.action = Some(Action::Warn)).unwrap();
    assert!(go("a").0 && g.level().0 == Level::Limited);
    soon("предупреждение", || told(Topic::Warn));
    g.edit(|s| (s.rules.action, s.rules.blocked) = (None, vec!["RU".into()])).unwrap();

    // Аварийная остановка: закрыто всё внешнее, смена сети её не снимает (E4), перезапуск — тоже (C6).
    let (_, mut live) = go("a");
    g.stop(true).unwrap();
    while live.read(&mut b).is_ok_and(|n| n > 0) {}
    ip.say(DE);
    change();
    std::thread::sleep(Duration::from_millis(500));
    assert!(status("a") == Status::ManuallyPaused && shut("a") && shut("b") && shut("update") && open("ollama") && g.level().0 == Level::Blocked);
    let disk = |f: &dyn Fn(&Settings) -> bool| f(&serde_json::from_slice(&std::fs::read(dir.path().join("guard.json")).unwrap()).unwrap());
    assert!(disk(&|s| s.rules.stop), "остановка записана на диск");
    g.turn(false).unwrap();
    assert!(!open("a"), "и выключенная защита её не снимает");
    g.turn(true).unwrap();
    g.stop(false).unwrap();
    soon("снова можно", || open("a") && open("b"));
    g.stop_some(&["a".into()], true).unwrap();
    assert!(!open("a") && open("b"));
    g.stop_some(&["a".into()], false).unwrap();

    // Пауза защиты на время.
    ip.say(RU);
    change();
    settle("Россия перед паузой");
    g.nap(5).unwrap();
    assert!(open("a") && g.level() == (Level::Limited, vec!["nap"]));
    g.edit(|s| s.rules.nap = 1).unwrap(); // время вышло
    soon("защита вернулась сама", || !open("a") && g.settings().rules.nap == 0);
    settle("после паузы");
    assert_eq!(status("a"), Status::BlockedCountry);
    ip.say(DE);
    change();
    settle("Германия после паузы");

    // E3: полностью локальный режим — ни облака, ни служб, ни проверок адреса. Возврат — к прежнему.
    g.local_only(true).unwrap();
    let asked_now = || (ip.asked.load(Ordering::SeqCst), other.asked.load(Ordering::SeqCst));
    let was = asked_now();
    change();
    std::thread::sleep(Duration::from_millis(600));
    assert!(shut("a") && shut("b") && shut("update") && shut("models") && open("ollama") && g.level().0 == Level::Local);
    assert_eq!(asked_now(), was, "наружу не спрашиваем ничего");
    g.edit(|s| s.rules.web = true).unwrap();
    assert!(open("models") && !open("update") && !open("a"));
    g.want(); // человек сам нажал «Проверить»
    soon("проверка по просьбе", || asked_now() != was);
    g.local_only(false).unwrap();
    assert_eq!((g.settings().rules.on, g.settings().rules.mode), (true, Mode::Block));
    soon("после локального", || open("a"));

    // Возвращение только с согласия человека: причина названа верно, вопрос задан.
    g.edit(|s| s.rules.back = Back::Ask).unwrap();
    news.lock().unwrap().clear();
    change(); // та же разрешённая страна
    soon("ждёт человека", || status("a") == Status::Waiting);
    soon("спросили", || told(Topic::Ask));
    assert!(shut("a") && !told(Topic::Stopped));
    g.resume();
    assert!(open("a"));
    g.edit(|s| s.rules.back = Back::Auto).unwrap();

    // Условия, которым интернет не нужен: VPN. Наружу не спрашиваем ни разу.
    let was = asked_now();
    g.edit(|s| s.rules.mode = Mode::Vpn).unwrap();
    change();
    settle("VPN");
    assert_eq!(status("a"), if g.print().vpn() { Status::Allowed } else { Status::NoVpn });
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(asked_now(), was, "для VPN сайты проверки не нужны");
    g.edit(|s| s.rules.mode = Mode::Block).unwrap();
    change();
    soon("снова страны", || open("a"));

    // Свой прокси у одного подключения: страну решает он, а остальных это не касается.
    let far_site = site();
    far_site.say(RU);
    g.edit(|s| { s.proxies.insert("b".into(), format!("http://127.0.0.1:{}", far_site.port)); }).unwrap();
    soon("за прокси Россия", || status("b") == Status::BlockedCountry);
    assert!(open("a"));
    g.edit(|s| s.proxies.clear()).unwrap();
    soon("без прокси", || open("b"));

    // Нестабильная сеть не засыпает сообщениями.
    news.lock().unwrap().clear();
    *g.shaky.lock().unwrap() = Duration::from_secs(300);
    for i in 0..6 {
        ip.say(if i % 2 == 0 { RU } else { DE });
        change();
        settle("качка");
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(news.lock().unwrap().len() <= 3, "{:?}", news.lock().unwrap());

    // Профили: переключение, свой, возврат.
    g.choose("strict").unwrap();
    assert!(g.settings().rules.back == Back::Ask && g.settings().rules.blocked == ["RU"]);
    let name = g.profiles(|s| kira_guard::profile::save(s, "Мой")).unwrap();
    g.choose("standard").unwrap();
    g.choose(&name).unwrap();
    assert_eq!((g.settings().need, g.settings().profile.as_str()), (2, "Мой"));

    // E1: журнал и счётчики переживают перезапуск, секретов и адресов в них нет.
    let secret = door.url("a").split_once("//a:").unwrap().1.split('@').next().unwrap().to_string();
    g.close();
    let files: String = std::fs::read_dir(dir.path()).unwrap().flatten().map(|f| String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).into_owned()).collect();
    for bad in [RU, DE, DE2, CN, &secret, "Authorization", "Bearer"] { assert!(!files.contains(bad), "в файлах есть «{bad}»") }
    let kinds: std::collections::HashSet<Kind> = g.journal.all().iter().map(|e| e.kind).collect();
    for k in [Kind::On, Kind::Off, Kind::Network, Kind::Country, Kind::Ip, Kind::CheckStart, Kind::CheckOk, Kind::CheckFail, Kind::Paused, Kind::Prevented, Kind::Restored, Kind::Waiting, Kind::Mode, Kind::Rules, Kind::Countries, Kind::Stop, Kind::Resume, Kind::NapOn, Kind::NapOff, Kind::Link, Kind::Profile] { assert!(kinds.contains(&k), "в журнале нет {k:?}") }
    assert!(kira_guard::journal::Journal::open(dir.path()).all().len() > 20);
    assert!(disk(&|s| *s == g.settings()));
    g.journal.clear().unwrap();
    g.meter.clear().unwrap();
    assert!(g.journal.all().is_empty() && g.meter.session().is_empty());
    // Сброс раздела возвращает заводское, первую настройку заново не показывает и свои профили не трогает.
    let r = g.reset().unwrap();
    assert!(r.greeted && !r.rules.on && r.rules.blocked.is_empty() && r.profiles.len() == 1);

    // Остановку не удалось записать: она действует всё равно, и правка настроек её не снимает.
    let tmp = dir.path().join("guard.tmp");
    std::fs::create_dir(&tmp).unwrap();
    assert!(g.stop(true).is_err() && !open("a") && g.settings().rules.stop && g.level().0 == Level::Blocked);
    assert!(g.stop(false).is_err() && !open("a") && g.settings().rules.stop, "снять не вышло — окно говорит правду");
    std::fs::remove_dir(&tmp).unwrap();
    g.edit(|s| s.days = 5).unwrap();
    assert!(!open("a"));
    g.stop(false).unwrap();
    assert!(open("a") && !g.settings().rules.stop);

    // Файл настроек испорчен или чужого вида: была ли остановка, уже не узнать, поэтому закрыто, пока человек не посмотрит.
    for text in ["{\"rules\":{\"on\":", r#"{"rules":{"mode":"strict","on":["claude"],"countries":["RU"],"paused":true}}"#] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("guard.json"), text).unwrap();
        for _ in 0..2 {
            let g = Guard::open(dir.path()); // и после перезапуска тоже
            assert!(g.settings().lost && g.settings().rules.stop && !g.state.ask("a").0.allow && g.level().0 == Level::Blocked);
            assert!(g.journal.all().iter().any(|e| e.kind == Kind::Error));
            g.close();
        }
        assert!(std::fs::read_dir(dir.path()).unwrap().flatten().any(|f| f.file_name().to_string_lossy().ends_with(".bad") && std::fs::read_to_string(f.path()).unwrap() == text), "прежний файл сохранён");
        let g = Guard::open(dir.path());
        g.stop(false).unwrap();
        assert!(!g.settings().lost && g.state.ask("a").0.allow);
    }
}
