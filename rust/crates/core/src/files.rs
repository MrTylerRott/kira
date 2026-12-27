//! Поиск файла по имени в папках пользователя. Только чтение имён, содержимое не открывается.

use crate::ru::{latin, norm, similar};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const SKIP: [&str; 9] = ["library", ".trash", "appdata", "node_modules", ".git", "__pycache__", "$recycle.bin", "venv", ".venv"];
const FOLDERS: [&str; 11] =
    ["Movies", "Library/Mobile Documents/com~apple~CloudDocs", "Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music", "Рабочий стол", "Документы", "Загрузки"];

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).unwrap_or_default())
}

pub fn roots(home: &Path) -> Vec<PathBuf> {
    let mut bases = vec![home.to_path_buf()];
    if let Ok(d) = std::fs::read_dir(home) {
        bases.extend(d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("OneDrive")).map(|e| e.path()));
    }
    bases.iter().flat_map(|b| FOLDERS.iter().map(move |f| b.join(f))).filter(|p| p.is_dir()).collect()
}

/// До 5 лучших совпадений: сначала точнее, затем свежее.
pub fn search(query: &str, place: &[PathBuf]) -> Vec<PathBuf> {
    let (want, end) = (norm(query), Instant::now() + Duration::from_secs(4));
    let mut hits: Vec<(i64, SystemTime, PathBuf)> = vec![];
    let mut stack = place.to_vec();
    while let (Some(dir), true) = (stack.pop(), Instant::now() < end) {
        let Ok(list) = std::fs::read_dir(dir) else { continue }; // нет доступа или папка исчезла
        for e in list.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                if !SKIP.contains(&name.to_lowercase().as_str()) && !name.starts_with('.') {
                    stack.push(e.path());
                }
                continue;
            }
            let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let stem = norm(&stem.replace(['_', '-'], " "));
            let full = format!("{stem} {}", latin(&stem));
            let near = similar(&want, &stem);
            let score = if want.split_whitespace().all(|w| full.contains(w) || full.contains(&latin(w))) {
                1.0 + near
            } else if near >= 0.75 {
                near
            } else {
                continue;
            };
            let at = e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            hits.push(((score * 10.0).round() as i64, at, e.path()));
        }
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    hits.into_iter().take(5).map(|h| h.2).collect()
}
