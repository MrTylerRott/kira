//! Модели на этом компьютере: файлы GGUF в папках человека.

use crate::gguf::{self, Profile};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Local {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub profile: Profile,
    /// почему файл не прочитался
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    /// как прочитаны описания: после изменения разбора прежние записи не годятся
    #[serde(default)]
    ver: u32,
    #[serde(default)]
    files: HashMap<String, (u64, u64, Local)>,
}

pub struct Library {
    store: PathBuf,
    cache: Mutex<Cache>,
}

const DEEP: usize = 6;
const VER: u32 = 2;

impl Library {
    pub fn new(home: &Path) -> Self {
        let store = home.join("library.json");
        let cache = std::fs::read(&store).ok().and_then(|b| serde_json::from_slice::<Cache>(&b).ok()).filter(|c| c.ver == VER).unwrap_or(Cache { ver: VER, ..Default::default() });
        Library { store, cache: Mutex::new(cache) }
    }

    pub fn one(&self, path: &Path) -> Option<Local> {
        let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        let at = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let key = path.to_string_lossy().into_owned();
        if let Some((n, t, l)) = self.cache.lock().unwrap().files.get(&key) {
            if (*n, *t) == (m.len(), at) {
                return Some(l.clone());
            }
        }
        let (profile, size, error) = match gguf::read(path) {
            Ok((p, n)) => (p, n, String::new()),
            Err(e) => (Profile::default(), m.len(), if e.kind() == std::io::ErrorKind::UnexpectedEof { "Файл не читается: он повреждён или скачан не до конца.".into() } else { format!("Файл не читается: {e}") }),
        };
        let l = Local { path: path.into(), name: crate::engine::title(path, &profile), size, profile, error };
        self.cache.lock().unwrap().files.insert(key, (m.len(), at, l.clone()));
        Some(l)
    }

    /// Все модели в папках. Диктовка картинок (mmproj), черновики и недокачанное не показываем.
    pub fn scan(&self, folders: &[PathBuf]) -> Vec<Local> {
        let mut out: Vec<Local> = vec![];
        let mut stack: Vec<(PathBuf, usize)> = folders.iter().map(|f| (f.clone(), 0)).collect();
        while let Some((dir, deep)) = stack.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let (path, name) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
                if path.is_dir() {
                    if deep < DEEP && !name.starts_with('.') && !name.starts_with('$') {
                        stack.push((path, deep + 1));
                    }
                    continue;
                }
                let part = crate::ru::caps(crate::rx!(r"-(\d{5})-of-\d{5}\.gguf$"), &name).is_some_and(|m| &m[1] != "00001");
                if !name.ends_with(".gguf") || part || name.contains("mmproj") || name.starts_with("mtp-") || name.contains("imatrix") || out.iter().any(|l| l.path == path) {
                    continue;
                }
                out.extend(self.one(&path));
            }
        }
        out.retain(|l| !l.error.is_empty() || l.profile.layers > 0 && l.profile.dense > 0 && !["clip", "controlvector", "imatrix"].contains(&l.profile.arch.as_str()));
        // Есть исправленная копия — исходный файл из Ollama в списке только мешает.
        let paths: Vec<PathBuf> = out.iter().map(|l| l.path.clone()).collect();
        out.retain(|l| !l.profile.foreign || !paths.contains(&crate::repair::copy_of(&l.path)));
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        {
            let mut c = self.cache.lock().unwrap();
            c.files.retain(|k, _| Path::new(k).exists());
            let tmp = self.store.with_extension("tmp");
            if let Ok(b) = serde_json::to_vec(&*c) {
                let _ = std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, &self.store));
            }
        }
        out
    }
}
