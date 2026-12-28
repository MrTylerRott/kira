//! Обновление данных при смене версии. Правила, чтобы переход через любое число версий ничего не ломал:
//!
//! 1. Каждое изменение формата — отдельный шаг с номером. Выполняются все недостающие шаги подряд, по порядку.
//! 2. Перед первым шагом делается копия всех файлов с настройками и записями.
//! 3. Незнакомые строки настроек не удаляются: их мог оставить человек или более новая версия.
//! 4. Не вышел шаг — данные возвращаются из копии, и программа работает с прежними.

use std::path::{Path, PathBuf};
use toml_edit::{value, DocumentMut, Item, Table};

/// Маленькие файлы человека. Модели и указатель документов не копируем: их легко получить заново.
const FILES: [&str; 8] = ["settings.toml", "memory.json", "commands.json", "reminders.json", "voice.json", "models.json", "claude.key", "library.json"];
const KEEP: usize = 5;

type Step = fn(&Path, &mut DocumentMut) -> Result<(), String>;

/// Шаг N переводит данные из формата N в формат N+1. Старые шаги не менять и не удалять: кто-то обновится и с них.
const STEPS: [Step; 4] = [
    // 0 -> 1: версии 0.x на Python и первые сборки 1.0. Адрес Strata по умолчанию был неверным, плашка стала кружком.
    |_, d| {
        if d.get("model").and_then(|m| m.get("url")).and_then(Item::as_str) == Some("http://127.0.0.1:8080/v1") {
            d["model"]["url"] = value("");
        }
        if let Some(ui) = d.get_mut("ui").and_then(Item::as_table_mut) {
            if let Some(false) = ui.remove("pill").and_then(|p| p.as_bool()) {
                ui.entry("orb").or_insert(value("tray"));
            }
        }
        Ok(())
    },
    // 1 -> 2: новые голоса. Прежние остаются в списке, но у того, кто голос не выбирал, включается живой.
    |_, d| {
        let old = d.get("voice").and_then(|v| v.get("voice")).and_then(Item::as_str).unwrap_or("f1").to_string();
        let voice = d.entry("voice").or_insert(Item::Table(Table::new())).as_table_mut().ok_or("раздел voice испорчен")?;
        voice.insert("voice", value(if old == "dmitri" { "maxim" } else if old == "f1" { "anna" } else { &old }));
        Ok(())
    },
    // 2 -> 3: голос по умолчанию — Мария. «Анна» стояла у всех, кто голос не выбирал.
    |_, d| {
        if let Some(v) = d.get_mut("voice").and_then(Item::as_table_mut).filter(|v| v.get("voice").and_then(Item::as_str) == Some("anna")) {
            v.insert("voice", value("maria"));
        }
        Ok(())
    },
    // 3 -> 4: «прежних» голосов в списке больше нет, вместо них — новые того же пола.
    |_, d| {
        if let Some(v) = d.get_mut("voice").and_then(Item::as_table_mut) {
            match v.get("voice").and_then(Item::as_str) {
                Some("f1" | "f2" | "f3" | "f4" | "f5") => drop(v.insert("voice", value("maria"))),
                Some("dmitri") => drop(v.insert("voice", value("maxim"))),
                _ => {}
            }
        }
        Ok(())
    },
];

pub fn latest() -> i64 {
    STEPS.len() as i64
}

fn format_of(d: &DocumentMut) -> i64 {
    d.get("format").and_then(Item::as_integer).unwrap_or(0)
}

fn copy_all(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for f in FILES {
        if from.join(f).is_file() {
            std::fs::copy(from.join(f), to.join(f)).map_err(|e| format!("{f}: {e}"))?;
        }
    }
    Ok(())
}

/// Копии данных, новые в конце.
pub fn copies(home: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(home.join("backup")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

/// Привести данные к формату этой версии. Вызывается до чтения настроек.
pub fn run(home: &Path) -> Result<(), String> {
    let path = home.join("settings.toml");
    let Ok(text) = std::fs::read_to_string(&path) else { return Ok(()) }; // первый запуск
    let Ok(mut doc) = text.trim_start_matches('\u{feff}').parse::<DocumentMut>() else { return Ok(()) }; // об ошибке скажет чтение настроек
    let from = format_of(&doc);
    if from >= latest() {
        if from > latest() {
            log::warn!("данные записаны более новой версией программы: формат {from}, здесь {}", latest());
        }
        return Ok(());
    }
    let copy = home.join("backup").join(format!("{}-формат-{from}", crate::app::stamp().replace([':', ' '], "-")));
    copy_all(home, &copy).map_err(|e| format!("Не получилось сохранить копию настроек перед обновлением: {e}"))?;
    let done = (from.max(0)..latest()).try_for_each(|n| STEPS[n as usize](home, &mut doc).map_err(|e| format!("шаг {n}: {e}")));
    let done = done.and_then(|_| {
        doc["format"] = value(latest());
        let tmp = path.with_extension("tmp");
        crate::extras::store::write(&tmp, &path, doc.to_string().as_bytes()).map_err(|e| e.to_string())
    });
    let all = copies(home);
    for old in &all[..all.len().saturating_sub(KEEP)] {
        let _ = std::fs::remove_dir_all(old);
    }
    if let Err(e) = done {
        log::error!("данные не обновились, оставляю прежние: {e}");
        return copy_all(&copy, home);
    }
    log::info!("данные обновлены: формат {from} -> {}", latest());
    Ok(())
}
