#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Окно «Киры»: показывает ядро и передаёт ему команды.

mod host;
#[cfg(unix)]
mod shell;
mod orb;
mod update;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

use kira_core::app::App;
use kira_core::window::Own;
use serde_json::Value;
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_dialog::DialogExt;

static CORE: OnceLock<Arc<App>> = OnceLock::new();

/// Единственная дверь к ядру. Команды бывают долгими, поэтому окно их не ждёт.
#[tauri::command]
async fn call(cmd: String, args: Value) -> Result<Value, String> {
    let app = CORE.get().ok_or("Программа ещё запускается.")?.clone();
    tauri::async_runtime::spawn_blocking(move || app.call(&cmd, &args)).await.map_err(|_| "Команда не выполнилась. Подробности в журнале.".to_string())?
}

#[tauri::command]
async fn pick_folder(window: tauri::WebviewWindow) -> Option<String> {
    // Хозяин — наше окно: иначе выбор может открыться позади него.
    let f = tauri::async_runtime::spawn_blocking(move || window.dialog().file().set_parent(&window).blocking_pick_folder()).await.ok()??;
    f.into_path().ok().map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
async fn pick_file(window: tauri::WebviewWindow) -> Option<String> {
    // Хозяин — наше окно: иначе выбор может открыться позади него.
    let f = tauri::async_runtime::spawn_blocking(move || window.dialog().file().set_parent(&window).blocking_pick_file()).await.ok()??;
    f.into_path().ok().map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
fn show_main(app: AppHandle) {
    show(&app, None);
}

/// Что система разрешила программе; null — спрашивать нечего.
#[tauri::command]
fn access() -> Value {
    host::access()
}
#[tauri::command]
fn ask_access(app: AppHandle, what: String) {
    host::ask_access(&what);
    if what == "again" {
        restart(app);
    }
}

/// Заголовок окна того же цвета, что и само окно.
#[tauri::command]
fn tint(window: tauri::WebviewWindow, dark: bool) {
    if window.label() == "main" {
        host::tint(&window, dark);
    }
}

#[tauri::command]
fn restart(app: AppHandle) {
    if let Some(c) = CORE.get() {
        c.close();
    }
    app.restart();
}

fn show(app: &AppHandle, page: Option<&str>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show().and_then(|_| w.unminimize()).and_then(|_| w.set_focus());
        if let Some(p) = page {
            let _ = w.emit("page", p);
        }
    }
}

/// Просьба о собственном окне: «покажись», «открой свои настройки», «сверни своё окно».
fn own(app: &AppHandle, what: Own) -> bool {
    let Some(w) = app.get_webview_window("main") else { return false };
    let seen = || w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false);
    match what {
        Own::Show => show(app, None),
        Own::Page(p) => show(app, Some(p)),
        Own::Hide => return w.hide().is_ok(),
        Own::Minimize => return w.minimize().is_ok(),
        Own::Maximize => {
            show(app, None);
            return w.maximize().is_ok();
        }
        Own::Seen => return seen(),
        Own::Front => return seen() && w.is_focused().unwrap_or(false),
    }
    true
}

/// Занять сочетание аварийной остановки вместо прежнего. Не вышло — прежнее остаётся.
fn hotkey(app: &AppHandle, key: &str) -> Result<(), String> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
    static NOW: std::sync::Mutex<Option<Shortcut>> = std::sync::Mutex::new(None);
    #[cfg(target_os = "linux")]
    if !key.is_empty() {
        host::hotkeys()?;
    }
    let mut now = NOW.lock().unwrap();
    let all = app.global_shortcut();
    let new = if key.is_empty() { None } else { Some(key.parse::<Shortcut>().map_err(|_| "Такое сочетание не подходит.")?) };
    if *now == new {
        return Ok(());
    }
    if let Some(k) = new {
        all.register(k).map_err(|e| {
            log::warn!("сочетание клавиш: {e}");
            "Это сочетание уже занято другой программой. Выберите другое."
        })?;
    }
    if let Some(old) = now.take() {
        let _ = all.unregister(old);
    }
    *now = new;
    Ok(())
}

fn leave(app: &AppHandle) {
    if let Some(c) = CORE.get() {
        c.close();
    }
    app.exit(0);
}

fn main() {
    let home = kira_core::config::data_dir();
    let _ = std::fs::create_dir_all(&home);
    host::logging(&home);
    log::info!("запуск {}", env!("CARGO_PKG_VERSION"));
    std::panic::set_hook(Box::new(|i| log::error!("сбой: {i}")));
    host::prepare();
    if let Some(code) = host::command_line() {
        std::process::exit(code);
    }
    let run = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app, None)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|_, _, e| {
            // Сочетание только останавливает: вернуть подключения случайным нажатием нельзя.
            if e.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                if let Some(c) = CORE.get() { drop(c.stop_all()) }
            }
        }).build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![call, pick_folder, pick_file, show_main, access, ask_access, tint, restart, orb::orb_changed, orb::orb_seen, orb::orb_menu, orb::caption_fit, orb::carry, orb::tongue, update::update_state, update::update_check, update::update_now])
        .on_menu_event(|app, e| orb::chosen(app, &e))
        .setup(move |app| {
            let (h, h2, h3, h4) = (app.handle().clone(), app.handle().clone(), app.handle().clone(), app.handle().clone());
            let cfg = match kira_core::migrate::run(&home).and_then(|_| kira_core::config::load(&home)) {
                Ok(c) => c,
                Err(e) => {
                    log::error!("{e}");
                    app.dialog().message(e).title("Кира").blocking_show();
                    std::process::exit(2);
                }
            };
            let core = App::start(cfg, host::host(Arc::new(move || drop(h.emit("changed", ()))), Arc::new(move |title, text| {
                if let Err(e) = h3.notification().builder().title(title).body(text).show() {
                    log::warn!("уведомление системы: {e}");
                }
            }), Arc::new(move |key| hotkey(&h4, key)), Arc::new(move |o| own(&h2, o))));
            let _ = CORE.set(core);
            let hidden = std::env::args().any(|a| a == "--hidden");
            // На маленьком экране окно не должно вылезать за края: оставляем место строке меню и панели.
            let (w, h) = app.primary_monitor().ok().flatten().map_or((1180.0, 800.0), |m| {
                let (s, k) = (m.work_area().size, m.scale_factor());
                ((s.width as f64 / k - 40.0).clamp(640.0, 1180.0), (s.height as f64 / k - 60.0).clamp(520.0, 800.0))
            });
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into())).title(CORE.get().map_or("Кира".into(), |c| c.ui("Кира"))).inner_size(w, h).min_inner_size(640.0, 520.0).center().visible(!hidden).build()?;
            orb::build(app)?;
            update::start(app.handle().clone());
            Ok(())
        })
        .on_window_event(|w, e| match e {
            // Крестик прячет окно: помощник продолжает слушать. Выход — в значке у часов.
            WindowEvent::CloseRequested { api, .. } if w.label() == "main" => {
                api.prevent_close();
                let _ = w.hide();
            }
            WindowEvent::CloseRequested { api, .. } => api.prevent_close(),
            _ => {}
        })
        .build(tauri::generate_context!());
    match run {
        Ok(app) => app.run(|app, e| match e {
            tauri::RunEvent::Exit => {
                if let Some(c) = CORE.get() {
                    c.close()
                }
            }
            // Щелчок по значку в Dock открывает спрятанное окно.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show(app, None),
            _ => {
                let _ = app;
            }
        }),
        Err(e) => {
            log::error!("окно не открылось: {e}");
            host::tell(&format!("«Кира» не запустилась: {e}"));
        }
    }
}
