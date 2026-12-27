//! Обновление кнопкой. Программа сама узнаёт о новой версии, скачивает её по нажатию, проверяет подпись и перезапускается.
//!
//! Каждый выпуск — полная установка, а не разница с прошлым, поэтому с любой версии можно перейти сразу на последнюю.
//! Данные приводит в порядок `kira_core::migrate` при первом запуске новой версии.

use crate::CORE;
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Update, UpdaterExt};

#[derive(Clone, Default, Serialize)]
pub struct Shown {
    /// "" | ready | load | install | fail
    state: &'static str,
    version: String,
    notes: String,
    /// скачано, проценты
    done: u32,
    why: String,
    /// когда проверяли последний раз, секунды Unix
    checked: i64,
}

struct Now {
    shown: Shown,
    found: Option<Update>,
}
static NOW: Mutex<Option<Now>> = Mutex::new(None);

fn edit(app: &AppHandle, f: impl FnOnce(&mut Now)) {
    let shown = {
        let mut n = NOW.lock().unwrap();
        let n = n.get_or_insert_with(|| Now { shown: Shown::default(), found: None });
        f(n);
        n.shown.clone()
    };
    let _ = app.emit("update", shown);
}

/// Проверять при запуске и дальше четыре раза в сутки.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio_sleep(20).await;
        loop {
            if let Err(e) = look(&app).await {
                log::info!("обновления не проверены: {e}"); // нет сети — не повод беспокоить человека
            }
            tokio_sleep(6 * 3600).await;
        }
    });
}

async fn tokio_sleep(s: u64) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(Duration::from_secs(s))).await;
}

async fn look(app: &AppHandle) -> Result<bool, String> {
    // Во время скачивания находка не меняется.
    if NOW.lock().unwrap().as_ref().is_some_and(|n| ["load", "install"].contains(&n.shown.state)) {
        return Ok(true);
    }
    // Обращение служебное, но наружу: в локальном режиме и при запрете фоновых обращений его нет.
    if let Some(why) = kira_core::guard::reason("update") {
        return Err(why);
    }
    // Перед установкой Windows закрывает программу: модель и микрофон отпускаем сами.
    let u = app.updater_builder().on_before_exit(|| if let Some(c) = CORE.get() { c.close() }).timeout(Duration::from_secs(1800));
    let u = match kira_core::guard::way("update").and_then(|w| w.parse().ok()) { Some(w) => u.proxy(w), None => u };
    let u = u.build().map_err(|e| e.to_string())?;
    let found = u.check().await.map_err(|e| e.to_string())?;
    if let Some(f) = &found {
        log::info!("вышла версия {}", f.version);
    }
    let some = found.is_some();
    edit(app, |n| {
        n.shown = match &found {
            Some(f) => Shown { state: "ready", version: f.version.clone(), notes: f.body.clone().unwrap_or_default(), ..Default::default() },
            None => Shown::default(),
        };
        n.shown.checked = kira_core::extras::store::now();
        n.found = found;
    });
    Ok(some)
}

#[tauri::command]
pub fn update_state() -> Shown {
    NOW.lock().unwrap().as_ref().map(|n| n.shown.clone()).unwrap_or_default()
}

#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<bool, String> {
    look(&app).await.map_err(|e| {
        log::warn!("обновления не проверены: {e}");
        if let Some(why) = kira_core::guard::reason("update") { return why }
        "Не получилось проверить обновления. Проверьте интернет.".into()
    })
}

#[tauri::command]
pub async fn update_now(app: AppHandle) -> Result<(), String> {
    // В открытых выпусках нет поля токена Claude: личная сборка молча потеряла бы его.
    if kira_core::helper::TOKENS {
        return Err("Это личная сборка с входом в Claude по токену, в открытом выпуске его нет. Поставьте новую версию установщиком для личной сборки.".into());
    }
    let u = {
        let mut n = NOW.lock().unwrap();
        let n = n.as_mut().ok_or("Обновлений нет.")?;
        if ["load", "install"].contains(&n.shown.state) {
            return Ok(());
        }
        n.found.clone().ok_or("Обновлений нет.")?
    };
    edit(&app, |n| (n.shown.state, n.shown.done, n.shown.why) = ("load", 0, String::new()));
    let fail = |why: &str, e: String| {
        log::error!("обновление не установилось: {e}");
        edit(&app, |n| (n.shown.state, n.shown.why) = ("fail", why.into()));
        Err(why.to_string())
    };
    let (a, mut got, mut told) = (app.clone(), 0u64, 0u32);
    let bytes = u.download(
        move |n, all| {
            got += n as u64;
            let pct = all.filter(|a| *a > 0).map_or(0, |a| (got * 100 / a) as u32);
            if pct != told {
                told = pct;
                edit(&a, |n| n.shown.done = pct);
            }
        },
        || {},
    );
    // Подпись проверяется здесь же: чужой или повреждённый файл дальше не пойдёт.
    let bytes = match bytes.await {
        Ok(b) => b,
        Err(e) => return fail("Обновление не скачалось. Прежняя версия работает, попробуйте позже.", e.to_string()),
    };
    edit(&app, |n| n.shown.state = "install");
    log::info!("ставлю версию {}", u.version);
    if let Err(e) = u.install(bytes) {
        return fail("Обновление не установилось. Прежняя версия работает, попробуйте ещё раз.", e.to_string());
    }
    // В Windows сюда не доходит: установщик сам откроет новую версию.
    if let Some(c) = CORE.get() {
        c.close();
    }
    app.restart()
}
