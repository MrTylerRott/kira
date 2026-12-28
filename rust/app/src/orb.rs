//! Кружок поверх окон, вопрос рядом с ним, текст ответа, значок у часов и их общее меню.
//!
//! Окна показываются своим способом: обычный показ забрал бы фокус у программы, в которой человек печатает.

use crate::{leave, show, CORE};
use kira_core::app::App;
use kira_core::orb::wanted;
use kira_core::window::{caption_own, caption_y, Area};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

type Check = CheckMenuItem<Wry>;
struct Bits {
    menu: Menu<Wry>,
    mic: Check,
    /// аварийная остановка внешних подключений
    stop: Check,
    aloud: Check,
    kinds: [Check; 3],
    sizes: [Check; 3],
    /// None — у системы нет места для значков
    tray: Option<TrayIcon>,
    /// надписи, которые меняются вместе с языком окна
    said: Vec<(Label, &'static str)>,
    face: Mutex<&'static str>,
}
enum Label {
    Item(MenuItem<Wry>),
    Check(Check),
    Sub(Submenu<Wry>),
}
/// Надпись на языке окна.
fn ui(t: &str) -> String {
    core().map_or_else(|| t.into(), |c| c.ui(t))
}
static BITS: OnceLock<Bits> = OnceLock::new();
/// Виден ли кружок и открыт ли он в режиме «прятать при щелчке мимо».
static SEEN: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(true);

const ASK: (f64, f64) = (320.0, 148.0);
/// Вместе с командой, о которой спрашивают.
const ASK_TALL: f64 = 310.0;
/// Ширина окошка с текстом ответа; высоту просит сама страница, но не больше этой доли экрана.
const CAPTION: f64 = 620.0;
const TALL: f64 = 0.45;
/// Ответ, под который окошко уже подогнано.
static FIT: AtomicU64 = AtomicU64::new(0);
/// Куда окошко поставила сама программа: стоит не там — значит, его перетащили.
static PUT: Mutex<Option<(i32, i32)>> = Mutex::new(None);
/// В Linux окно переезжает не сразу, а настоящее место становится известно, только когда оно показано. Пока оно
/// устраивается, перемена места — это не рука человека.
static MOVED: Mutex<Option<Instant>> = Mutex::new(None);
fn settling() -> bool {
    cfg!(target_os = "linux") && MOVED.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(1200))
}
fn moved_now() {
    *MOVED.lock().unwrap() = Some(Instant::now());
}

fn core() -> Option<&'static Arc<App>> {
    CORE.get()
}
fn side(size: &str) -> f64 {
    match size {
        "s" => 104.0,
        "l" => 220.0,
        _ => 152.0,
    }
}

/// Видимая ли это точка: монитор могли отключить.
fn on_screen(w: &WebviewWindow, x: i32, y: i32) -> bool {
    w.available_monitors().unwrap_or_default().iter().any(|m| {
        let (p, s) = (m.position(), m.size());
        x >= p.x && y >= p.y && x < p.x + s.width as i32 && y < p.y + s.height as i32
    })
}

fn middle(w: &WebviewWindow) -> Option<(i32, i32)> {
    let (p, s) = (w.outer_position().ok()?, w.outer_size().ok()?);
    Some((p.x + s.width as i32 / 2, p.y + s.height as i32 / 2))
}

/// Размер и место: где оставил человек или справа внизу.
fn place(w: &WebviewWindow) {
    let Some((size, at)) = core().map(|c| c.cfg.read().unwrap()).map(|c| (side(&c.orb_size), c.orb_at)) else { return };
    let at = at.filter(|p| on_screen(w, p.0, p.1));
    let near = at.and_then(|p| w.monitor_from_point(p.0 as f64, p.1 as f64).ok().flatten());
    let Some(m) = near.or(w.primary_monitor().ok().flatten()) else { return };
    let n = (size * m.scale_factor()) as i32;
    let area = m.work_area();
    let (x, y) = at.unwrap_or_else(|| {
        let gap = (12.0 * m.scale_factor()) as i32 + n / 2;
        (area.position.x + area.size.width as i32 - gap, area.position.y + area.size.height as i32 - gap)
    });
    moved_now();
    // Большой кружок у края не должен вылезти за экран.
    let fit = |v: i32, from: i32, len: u32| v.clamp(from + n / 2, (from + len as i32 - n / 2).max(from + n / 2));
    let (x, y) = (fit(x, area.position.x, area.size.width), fit(y, area.position.y, area.size.height));
    // Дважды: на мониторе с другим масштабом Windows сама меняет размер при переезде.
    for _ in 0..2 {
        let _ = w.set_size(LogicalSize::new(size, size));
        let _ = w.set_position(PhysicalPosition::new(x - n / 2, y - n / 2));
    }
    crate::host::round(w, n);
}

/// Вопрос встаёт рядом с кружком, а без кружка — над часами, и не вылезает за экран.
fn place_ask(orb: &WebviewWindow, ask: &WebviewWindow, seen: bool, tall: bool) {
    let c = middle(orb).filter(|_| seen);
    let m = c.and_then(|c| orb.monitor_from_point(c.0 as f64, c.1 as f64).ok().flatten()).or(orb.primary_monitor().ok().flatten());
    let Some(m) = m else { return };
    let (k, a) = (m.scale_factor(), m.work_area());
    let high = if tall { ASK_TALL } else { ASK.1 };
    let _ = ask.set_size(LogicalSize::new(ASK.0, high));
    let (w, h) = ((ASK.0 * k) as i32, (high * k) as i32);
    let (right, bottom) = (a.position.x + a.size.width as i32, a.position.y + a.size.height as i32);
    let (x, y) = match c {
        Some((x, y)) => {
            let r = orb.outer_size().map_or(0, |s| s.height as i32) / 2;
            (x - w / 2, if y - r - h >= a.position.y { y - r - h } else { y + r })
        }
        None => (right - w, bottom - h),
    };
    let _ = ask.set_position(PhysicalPosition::new(x.clamp(a.position.x, (right - w).max(a.position.x)), y.clamp(a.position.y, (bottom - h).max(a.position.y))));
}

/// Окошко с ответом: посередине того экрана, где сейчас мышь, или там, куда его перетащили. Зовёт страница, когда разложила текст.
#[tauri::command]
pub fn caption_fit(window: WebviewWindow, id: u64, height: f64) {
    let (at, spot) = core().map(|c| c.cfg.read().unwrap()).map_or((String::new(), None), |c| (c.caption_at.clone(), c.caption_spot));
    // Монитор, где его оставили, могли отключить: тогда обычное место.
    let own = spot.filter(|_| at == "own").and_then(|s| Some((s, window.monitor_from_point(s.0 as f64, ((s.1 + s.2) / 2) as f64).ok().flatten()?)));
    let m = own.as_ref().map(|o| o.1.clone()).or_else(|| window.cursor_position().ok().and_then(|p| window.monitor_from_point(p.x, p.y).ok().flatten())).or_else(|| window.primary_monitor().ok().flatten());
    let Some(m) = m else { return };
    let (k, a) = (m.scale_factor(), m.work_area());
    let (aw, ah) = (a.size.width as f64 / k, a.size.height as f64 / k);
    let (w, h) = (CAPTION.min(aw - 24.0), height.clamp(48.0, ah * TALL));
    let (x, y) = match own {
        Some((s, _)) => caption_own(area(&m), s, (w * k) as i32, (h * k) as i32),
        None => (a.position.x + ((aw - w) / 2.0 * k) as i32, a.position.y + (caption_y(&at, ah, h) * k) as i32),
    };
    // Пока двигаем сами, места нет: иначе следящий поток принял бы переезд за перетаскивание.
    *PUT.lock().unwrap() = None;
    moved_now();
    // Дважды: на мониторе с другим масштабом Windows сама меняет размер при переезде.
    for _ in 0..2 {
        let _ = window.set_size(LogicalSize::new(w, h));
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
    *PUT.lock().unwrap() = corner(&window);
    FIT.store(id, Ordering::SeqCst);
}

/// Страница кружка или ответа просит вести её окно за мышью; x, y — место в окне, за которое взялись.
#[tauri::command]
pub fn carry(window: WebviewWindow, x: f64, y: f64) {
    if matches!(window.label(), "orb" | "caption") {
        crate::host::carry(&window, x as i32, y as i32);
    }
}

fn area(m: &tauri::Monitor) -> Area {
    let a = m.work_area();
    (a.position.x, a.position.y, a.size.width as i32, a.size.height as i32)
}
fn corner(w: &WebviewWindow) -> Option<(i32, i32)> {
    w.outer_position().ok().map(|p| (p.x, p.y))
}
/// Где окошко теперь, если его увели с места, куда поставила программа.
fn dragged(cap: &WebviewWindow) -> Option<(i32, i32)> {
    // Место читаем между двумя взглядами на PUT: сменился — окошко как раз переставляла программа.
    // Держать замок, пока спрашиваем место, нельзя: отвечает главный поток, а он может ждать этот же замок.
    let put = (*PUT.lock().unwrap())?;
    let at = corner(cap)?;
    (at != put && *PUT.lock().unwrap() == Some(put)).then_some(at)
}
/// Запомнить место. Свесившееся за край запоминается у края: иначе в следующий раз его негде было бы искать.
fn keep(c: &App, cap: &WebviewWindow, at: (i32, i32)) {
    let (Ok(s), Ok(Some(m))) = (cap.outer_size(), cap.current_monitor()) else { return };
    let (w, h) = (s.width as i32, s.height as i32);
    let (x, y) = caption_own(area(&m), (at.0 + w / 2, at.1, at.1 + h), w, h);
    c.caption_moved(x + w / 2, y, y + h);
    *PUT.lock().unwrap() = Some(at);
}

pub fn build(app: &tauri::App) -> tauri::Result<()> {
    let float = |label: &str, page: &str, title: &str, w: f64, h: f64| {
        WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into())).title(title).inner_size(w, h).decorations(false).transparent(true).shadow(false).always_on_top(true).skip_taskbar(true)
            // В Linux окну с постоянным размером его размер потом не поменять. Рамки у него нет, тянуть всё равно не за что.
            .resizable(cfg!(target_os = "linux")).visible_on_all_workspaces(true).focusable(false).focused(false).visible(false).build()
    };
    let orb = float("orb", "orb.html", "Кира — кружок", side("m"), side("m"))?;
    let ask = float("ask", "ask.html", "Кира — вопрос", ASK.0, ASK.1)?;
    let cap = float("caption", "caption.html", "Кира — ответ", CAPTION, 120.0)?;
    crate::host::bare(&cap);
    crate::host::bare(&orb);
    crate::host::bare(&ask);
    place(&orb);

    let said = std::cell::RefCell::new(vec![]);
    let item = |id: &str, t: &'static str| MenuItem::with_id(app, id, ui(t), true, None::<&str>).inspect(|x| said.borrow_mut().push((Label::Item(x.clone()), t)));
    let check = |id: &str, t: &'static str| CheckMenuItem::with_id(app, id, ui(t), true, false, None::<&str>).inspect(|x| said.borrow_mut().push((Label::Check(x.clone()), t)));
    let line = || PredefinedMenuItem::separator(app);
    let kinds = [check("orb:top", "Поверх всех окон")?, check("orb:auto", "Прятать при щелчке мимо")?, check("orb:tray", if cfg!(target_os = "macos") { "Только значок в строке меню" } else { "Только значок у часов" })?];
    let sizes = [check("size:s", "Маленький")?, check("size:m", "Средний")?, check("size:l", "Большой")?];
    let look = Submenu::with_items(app, ui("Кружок"), true, &[&kinds[0], &kinds[1], &kinds[2], &line()?, &sizes[0], &sizes[1], &sizes[2]])?;
    said.borrow_mut().push((Label::Sub(look.clone()), "Кружок"));
    let mic = check("mute", "Микрофон включён")?;
    let aloud = check("aloud", "Отвечать вслух")?;
    let stop = check("guard_stop", "Аварийная остановка подключений")?;
    let menu = Menu::with_items(app, &[&item("open", "Открыть Киру")?, &item("models", "Модели")?, &item("settings", "Настройки")?, &line()?, &mic, &aloud, &item("halt", "Остановить")?, &line()?, &stop, &item("guard", "AI Connection Guard")?, &line()?, &look, &line()?, &item("exit", "Выход")?])?;
    let tray = TrayIconBuilder::new().tooltip(ui("Кира")).menu(&menu).show_menu_on_left_click(false).icon(icon("off")).on_tray_icon_event(|t, e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            show(t.app_handle(), None);
        }
    }).build(app);
    let tray = match tray {
        Ok(t) => Some(t),
        // В Linux значок держится на D-Bus, и его может не быть. Из-за значка программа закрываться не должна.
        Err(e) if cfg!(target_os = "linux") => {
            log::warn!("значок у часов не появился: {e}");
            None
        }
        Err(e) => return Err(e),
    };
    let _ = BITS.set(Bits { menu, mic, stop, aloud, kinds, sizes, tray, said: said.into_inner(), face: Mutex::new("Кира") });
    let h = app.handle().clone();
    std::thread::Builder::new().name("orb".into()).spawn(move || watch(h, orb, ask, cap))?;
    Ok(())
}

/// Сменили язык: меню у часов и подсказка — сразу, а кружок, вопрос и ответ перечитывают свои страницы.
#[tauri::command]
pub fn tongue(app: AppHandle) {
    if let Some(b) = BITS.get() {
        for (l, t) in &b.said {
            let t = ui(t);
            let _ = match l {
                Label::Item(x) => x.set_text(t),
                Label::Check(x) => x.set_text(t),
                Label::Sub(x) => x.set_text(t),
            };
        }
        if let Some(t) = &b.tray {
            let _ = t.set_tooltip(Some(ui(*b.face.lock().unwrap())));
        }
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_title(&ui("Кира"));
    }
    for w in ["orb", "ask", "caption"] {
        if let Some(w) = app.get_webview_window(w) {
            let _ = w.eval("location.reload()");
        }
    }
}

pub fn chosen(app: &AppHandle, e: &MenuEvent) {
    let Some(c) = core() else { return };
    let set = |k: &str, v: &str| {
        if let Err(e) = c.set(k, &json!(v)) {
            log::warn!("кружок: {e}");
        }
        changed(app);
    };
    match e.id().as_ref() {
        "open" => show(app, None),
        id @ ("models" | "settings" | "guard") => show(app, Some(id)),
        "mute" => {
            let on = c.muted();
            let _ = c.call("mute", &json!({"on": !on}));
        }
        "aloud" => {
            let on = c.cfg.read().unwrap().speak;
            let _ = c.call("set", &json!({"key": "speak", "value": !on}));
        }
        // Снять остановку отсюда тоже можно: это явное действие человека.
        "guard_stop" => {
            if let Err(e) = c.call("guard_stop_all", &json!({"on": !c.stopped()})) { log::warn!("аварийная остановка: {e}") }
        }
        "halt" => drop(c.call("halt", &Value::Null)),
        "exit" => leave(app),
        id => match id.split_once(':') {
            Some(("orb", v)) => set("orb", v),
            Some(("size", v)) => set("orb_size", v),
            _ => {}
        },
    }
    // Windows сама переключает галочку нажатого пункта: возвращаем верную.
    marks();
}

fn marks() {
    let (Some(b), Some(c)) = (BITS.get(), core()) else { return };
    let (kind, size, aloud) = {
        let c = c.cfg.read().unwrap();
        (c.orb.clone(), c.orb_size.clone(), c.speak)
    };
    let _ = b.aloud.set_checked(aloud);
    for (i, k) in kinds().into_iter().enumerate() {
        let _ = b.kinds[i].set_checked(k == kind);
    }
    for (i, s) in kira_core::config::ORB_SIZE.into_iter().enumerate() {
        let _ = b.sizes[i].set_checked(s == size);
    }
    let _ = b.mic.set_checked(!c.muted());
    let _ = b.stop.set_checked(c.stopped());
}
fn kinds() -> [&'static str; 3] {
    kira_core::config::ORB
}

/// Поменяли вид или размер.
pub fn changed(app: &AppHandle) {
    OPEN.store(true, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("orb") {
        place(&w);
    }
    marks();
}

#[tauri::command]
pub fn orb_changed(app: AppHandle) {
    changed(&app);
}
#[tauri::command]
pub fn orb_seen() -> bool {
    SEEN.load(Ordering::SeqCst)
}
#[tauri::command]
pub fn orb_menu(window: WebviewWindow) {
    marks();
    if let Some(b) = BITS.get() {
        let _ = window.popup_menu(&b.menu);
    }
}

/// Следит, когда кружок показать и спрятать, где его оставили и что показать значком.
fn watch(app: AppHandle, orb: WebviewWindow, ask: WebviewWindow, cap: WebviewWindow) {
    let (mut was, mut asked, mut face, mut told) = ("off", false, "", false);
    let mut halted = false;
    let (mut moved, mut pinned): (Option<((i32, i32), Instant)>, _) = (None, middle(&orb));
    let mut led: Option<((i32, i32), Instant)> = None;
    marks();
    let mut n = 0u32;
    loop {
        std::thread::sleep(Duration::from_millis(60));
        n = n.wrapping_add(1);
        let Some(c) = core() else { continue };
        let (mode, _) = c.orb();
        let kind = c.cfg.read().unwrap().orb.clone();
        crate::host::hover(&orb, &ask);
        let away = crate::host::clicked_away(&[&orb, &ask, &cap]);
        crate::host::hand_back(&[&orb, &ask, &cap]);
        let (want, open) = wanted(&kind, OPEN.load(Ordering::SeqCst), mode, was, away);
        OPEN.store(open, Ordering::SeqCst);
        was = mode;
        if want != SEEN.load(Ordering::SeqCst) {
            if want && middle(&orb).is_none_or(|m| !on_screen(&orb, m.0, m.1)) {
                place(&orb);
                pinned = middle(&orb);
            }
            SEEN.store(want, Ordering::SeqCst);
            moved_now();
            let _ = orb.emit_to("orb", "orb_seen", want);
            crate::host::reveal(&orb, want);
        }
        // Кнопки «Да» и «Нет» нужны при любом виде кружка, если главного окна не видно.
        let need = mode == "ask" || c.asking() || c.noticed();
        let main = need && app.get_webview_window("main").is_some_and(|m| m.is_visible().unwrap_or(false) && !m.is_minimized().unwrap_or(false) && m.is_focused().unwrap_or(false));
        if (need && !main) != asked {
            asked = need && !main;
            if asked {
                place_ask(&orb, &ask, want, c.asking_script());
            }
            crate::host::reveal(&ask, asked);
        }
        // Текст ответа показываем, когда страница его уже разложила: иначе мелькнёт прежний.
        let ready = c.caption().is_some_and(|(id, _)| FIT.load(Ordering::SeqCst) == id);
        // Окошко с ответом перетащили: пока тянут — не прячем, постояло — запоминаем. Спрятали раньше — тоже запоминаем.
        if told && settling() {
            *PUT.lock().unwrap() = corner(&cap);
        } else if told && (n % 5 == 0 || !ready) {
            match dragged(&cap) {
                Some(at) if !ready || led.is_some_and(|(p, t)| p == at && t.elapsed() > Duration::from_millis(700)) => {
                    keep(c, &cap, at);
                    led = None;
                }
                Some(at) if led.is_none_or(|(p, _)| p != at) => {
                    c.caption_dragged();
                    led = Some((at, Instant::now()));
                }
                Some(_) => {}
                None => led = None,
            }
        }
        if ready != told {
            told = ready;
            moved_now();
            crate::host::reveal(&cap, told);
        }
        // Перетащили: запоминаем, когда отпустили и он постоял.
        // Место окна знает только главный поток: чаще трёх раз в секунду его не отвлекаем.
        let at = if want && n % 5 == 0 { middle(&orb) } else { None };
        if at.is_some() && settling() {
            (pinned, moved) = (at, None);
        } else if at.is_some() && at != pinned {
            let at = at.unwrap();
            match moved {
                Some((p, t)) if p == at => {
                    if t.elapsed() > Duration::from_millis(700) {
                        c.orb_moved(at.0, at.1);
                        (pinned, moved) = (Some(at), None);
                    }
                }
                _ => moved = Some((at, Instant::now())),
            }
        }
        let now = match mode {
            "off" => "off",
            "think" | "speak" | "ask" => "busy",
            _ => "on",
        };
        let halt = core().is_some_and(|c| c.stopped());
        if halt != halted {
            halted = halt;
            marks();
        }
        if now != face {
            face = now;
            if let Some(b) = BITS.get() {
                let t = match now {
                    "off" => "Кира: микрофон выключен",
                    "busy" => "Кира: работаю",
                    _ => "Кира: слушаю имя",
                };
                *b.face.lock().unwrap() = t;
                if let Some(i) = &b.tray {
                    let _ = i.set_icon(Some(icon(now)));
                    let _ = i.set_tooltip(Some(ui(t)));
                }
            }
            marks();
        }
    }
}

/// Значок у часов — тот же, что у программы: яркий в работе, серый, когда Кира отключена.
fn icon(face: &str) -> Image<'static> {
    const N: u32 = 32;
    let mut px = include_bytes!("../icons/tray.rgba").to_vec();
    for p in px.chunks_exact_mut(4) {
        let grey = (p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32) / 10;
        for c in &mut p[..3] {
            match face {
                "off" => *c = (90 + grey * 6 / 10).min(255) as u8,
                "busy" => *c = (*c as u32 + (255 - *c as u32) * 3 / 10) as u8,
                _ => {}
            }
        }
    }
    Image::new_owned(px, N, N)
}
