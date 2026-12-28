//! То же окно в обычном браузере на компьютере разработчика: ядро и движок настоящие, рабочий стол — поддельный.
use kira_core::app::{App, Host};
use kira_core::monitor::{Disk, Gpu, NoSensors, Sensors};
use kira_core::safety::Context;
use kira_core::window::Own;
use kira_core::screen::{App as Program, Desktop, Element, Guard, Picked, Place, Player, Res, Screen, Shot};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub struct Quiet;
impl Guard for Quiet {
    fn tripped(&self) -> Option<String> { None }
    fn trip(&self, _: &str) {}
    fn expect(&self) {}
    fn forget(&self) {}
    fn pause(&self) {}
    fn resume(&self) {}
    fn close(&self) {}
}

/// Поддельный калькулятор: достаточно, чтобы модель прошла настоящий цикл «посмотри — сделай».
#[derive(Default)]
pub struct Fake { open: Mutex<bool>, shown: Mutex<String>, pub did: Mutex<Vec<String>> }
/// Адрес, который программа открыла последним: проверка окна заходит по нему вместо браузера человека.
static OPENED: Mutex<String> = Mutex::new(String::new());
impl Fake { fn note(&self, s: String) -> Res<()> { println!("ПК: {s}"); self.did.lock().unwrap().push(s); Ok(()) } }
impl Desktop for Fake {
    fn screen(&self) -> Screen {
        if !*self.open.lock().unwrap() { return Screen { window: 1, title: "Рабочий стол".into(), app: "explorer".into(), ..Default::default() }; }
        let b = |n: &str, x| Element { name: n.into(), kind: "Button".into(), x, y: 1, ..Default::default() };
        Screen { window: 2, title: "Калькулятор".into(), app: "calculatorapp".into(), items: vec![b("Очистить", 1), b("Равно", 2), b("Система", 3)], texts: vec![format!("Отображать как {}", self.shown.lock().unwrap())], ..Default::default() }
    }
    fn context(&self, _: Option<&Screen>) -> Res<Context> { let s = self.screen(); Ok(Context { app: s.app, title: s.title, ..Default::default() }) }
    fn find_app(&self, name: &str) -> Option<Program> { kira_core::ru::norm(name).contains("калькулятор").then(|| Program { name: "Калькулятор".into(), launch: String::new(), window: 0 }) }
    fn app_count(&self) -> usize { 1 }
    fn launch(&self, a: &Program) -> Res<()> { *self.open.lock().unwrap() = true; *self.shown.lock().unwrap() = "0".into(); self.note(format!("открыт {}", a.name)) }
    fn click(&self, _: &Screen, e: &Element, _: bool, _: bool) -> Res<()> { self.note(format!("щелчок {}", e.name)) }
    fn press(&self, k: &str) -> Res<()> { self.note(format!("клавиши {k}")) }
    fn type_text(&self, t: &str) -> Res<()> {
        let sum = t.trim_end_matches('=').split('+').filter_map(|x| x.trim().parse::<i64>().ok()).sum::<i64>();
        *self.shown.lock().unwrap() = sum.to_string();
        self.note(format!("печать {t}"))
    }
    fn scroll(&self, _: bool, _: f64) -> Res<()> { Ok(()) }
    fn volume(&self, op: &str, v: u32) -> Res<()> { self.note(format!("громкость {op} {v}")) }
    fn media(&self, _: &str) -> Res<()> { Ok(()) }
    fn players(&self) -> Option<Vec<Player>> { Some(vec![]) }
    fn state(&self, _: &str) -> Res<String> { Ok(if self.did.lock().unwrap().iter().any(|d| d.starts_with("set")) { "off" } else { "on" }.into()) }
    fn set(&self, what: &str, v: &str) -> Res<()> { self.note(format!("set {what} {v}")) }
    fn run(&self, script: &str, _: bool) -> Res<kira_core::system::Ran> { self.note(format!("run {script}")).map(|_| kira_core::system::Ran { ok: true, out: String::new() }) }
    fn window(&self, _: &str) -> Res<()> { Ok(()) }
    fn power(&self, op: &str) -> Res<()> { self.note(format!("питание {op}")) }
    fn open_url(&self, u: &str) -> Res<()> { { *OPENED.lock().unwrap() = u.into(); self.note(format!("адрес {u}")) } }
    fn open_file(&self, p: &str) -> Res<()> { self.note(format!("файл {p}")) }
    fn reveal(&self, p: &str) -> Res<()> { self.note(format!("показать {p}")) }
    fn guard(&self) -> Arc<dyn Guard> { Arc::new(Quiet) }
    fn mouse_stops(&self, _: bool) {}
    fn focus(&self, w: isize) -> Res<()> { self.note(format!("на передний план {w}")) }
    fn close(&self, w: isize) -> Res<()> { self.note(format!("закрыть {w}")) }
    fn selection(&self) -> Res<Picked> { Ok(Picked { text: std::env::var("KIRA_TEXT").unwrap_or_default(), editable: true, window: self.front() }) }
    fn paste(&self, t: &str) -> Res<()> { self.note(format!("вставка {t}")) }
    fn copy(&self, t: &str) -> Res<()> { self.note(format!("в буфер {t}")) }
    /// Снимок «экрана» — готовая картинка.
    fn picture(&self) -> Res<Shot> {
        let i = image::open(std::env::var("KIRA_SHOT").map_err(|_| "нет KIRA_SHOT")?).map_err(|e| e.to_string())?.to_rgb8();
        Ok(Shot { width: i.width(), height: i.height(), rgb: i.into_raw() })
    }
    fn level(&self) -> Option<(u32, bool)> { Some((40, false)) }
    fn place(&self) -> Option<Place> { Some(Place { window: self.front(), title: self.screen().title, ..Default::default() }) }
    fn put_back(&self, p: &Place) -> Res<()> { self.note(format!("окно на место {}", p.window)) }
}

/// Пример видеокарты: показания выдуманы, это только для проверки вида окна.
struct Demo(u64);
impl Sensors for Demo {
    fn gpus(&mut self) -> Vec<Gpu> { self.0 += 1; vec![Gpu { name: "AMD Radeon RX 6700".into(), vram: 10224 << 20, used: Some((1000 + self.0 % 40) << 20), load: Some(12.0 + (self.0 % 17) as f64), temp: Some(48.0 + (self.0 % 5) as f64), hot: Some(56.0), power: Some(38.0 + (self.0 % 30) as f64), power_max: Some(186.0), fan: Some(24.0), fan_rpm: Some(890.0), clock: Some(1180.0), mem_clock: Some(1990.0), pcie: Some((4, 16)) }] }
    fn disks(&mut self, d: &mut [Disk]) { for x in d { (x.busy, x.read, x.write) = (Some(4.0), Some(3.2e7), Some(1.1e6)); } }
}

pub fn run(port: u16, home: PathBuf, ui: PathBuf, engine: PathBuf, demo: bool) {
    let cfg = kira_core::config::load(&home).unwrap();
    let app = App::start(cfg, Host { desktop: Arc::new(Fake::default()), sensors: Box::new(move || if demo { Box::new(Demo(0)) } else { Box::new(NoSensors) }), seal: |_, b| Ok(b.to_vec()), unseal: |_, b| Ok(b.to_vec()), engine: Some(engine), quiet: true, changed: Arc::new(|| {}), notify: Arc::new(|a, b| println!("уведомление: {a}. {b}")), hotkey: Arc::new(|k| { println!("сочетание: {k}"); Ok(()) }), frame: Arc::new(|o| { if !matches!(o, Own::Front | Own::Seen) { println!("окно: {o:?}"); } !matches!(o, Own::Front) }) });
    // Проверка раздела защиты: сайт адреса здесь же, а смену сети изображает страница /ring.
    if let Ok(site) = std::env::var("KIRA_IP_SITE") { *app.guard.sites.lock().unwrap() = Some(vec![(site, String::new())]); }
    let http = Arc::new(tiny_http::Server::http(("127.0.0.1", port)).unwrap());
    println!("http://127.0.0.1:{port}");
    let jobs: Vec<_> = (0..6).map(|_| { let (http, app, ui) = (http.clone(), app.clone(), ui.clone()); std::thread::spawn(move || {
        while let Ok(mut r) = http.recv() {
            let path = r.url().split('?').next().unwrap_or("/").to_string();
            if path == "/ring" {
                app.guard.ring(kira_core::guard::watch::Hint::Gate);
                let _ = r.respond(tiny_http::Response::from_string("да"));
                continue;
            }
            if path == "/opened" {
                let _ = r.respond(tiny_http::Response::from_string(OPENED.lock().unwrap().clone()));
                continue;
            }
            if path == "/call" {
                let mut b = String::new();
                let _ = r.as_reader().read_to_string(&mut b);
                let v: Value = serde_json::from_str(&b).unwrap_or_default();
                let out = match app.call(v["cmd"].as_str().unwrap_or(""), &v["args"]) { Ok(x) => json!({"ok": x}), Err(e) => json!({"error": e}) };
                let _ = r.respond(tiny_http::Response::from_string(out.to_string()).with_header("Content-Type: application/json".parse::<tiny_http::Header>().unwrap()));
                continue;
            }
            let f = ui.join(if path == "/" { "index.html" } else { path.trim_start_matches('/') });
            let kind = match f.extension().and_then(|e| e.to_str()) { Some("js") => "text/javascript", Some("css") => "text/css", Some("svg") => "image/svg+xml", _ => "text/html; charset=utf-8" };
            let _ = match std::fs::read(&f) { Ok(b) => r.respond(tiny_http::Response::from_data(b).with_header(format!("Content-Type: {kind}").parse::<tiny_http::Header>().unwrap())), Err(_) => r.respond(tiny_http::Response::from_string("нет").with_status_code(404)) };
        }
    }) }).collect();
    for j in jobs { let _ = j.join(); }
}
