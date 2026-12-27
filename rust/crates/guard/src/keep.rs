//! Небольшие файлы настроек: пишутся целиком и сразу.

use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Store<T> {
    path: PathBuf,
    data: Mutex<T>,
    /// файл был, но прочитать его не вышло: взято заводское
    pub broken: bool,
    /// прежний файл остался на месте, и копии нет: поверх него не пишем
    held: bool,
}

impl<T: Default + Clone + Serialize + DeserializeOwned> Store<T> {
    pub fn open(home: &Path, name: &str) -> Self {
        let path = home.join(name);
        let read = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        };
        let (broken, mut held) = (read.is_err(), false);
        let data = read.unwrap_or_else(|e| {
            // Испорченный файл не затираем: в нём чужие записи.
            log::error!("{name} не читается: {e}");
            let bad = path.with_extension(format!("{}.bad", ms() / 1000));
            held = std::fs::rename(&path, &bad).is_err() && std::fs::copy(&path, &bad).is_err();
            None
        });
        Store { path, data: Mutex::new(data.unwrap_or_default()), broken, held }
    }
    pub fn get(&self) -> T {
        self.data.lock().unwrap().clone()
    }
    /// Изменить и записать. Не записалось — ничего не изменилось.
    pub fn edit<R>(&self, f: impl FnOnce(&mut T) -> R) -> Result<R, String> {
        let mut now = self.data.lock().unwrap();
        let mut new = now.clone();
        let r = f(&mut new);
        if self.held {
            return Err("Прежний файл настроек не читается, и сохранить его копию не вышло. Откройте Киру заново.".into());
        }
        let tmp = self.path.with_extension("tmp");
        let b = serde_json::to_vec_pretty(&new).map_err(|e| e.to_string())?;
        write(&tmp, &self.path, &b).map_err(|e| format!("Не получилось сохранить: {e}"))?;
        *now = new;
        Ok(r)
    }
}

/// Сначала на диск, потом на место: выключение света не оставит пустой файл.
pub fn write(tmp: &Path, to: &Path, b: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::File::create(tmp)?;
    f.write_all(b)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(tmp, to)
}
/// мс от 1970 года
pub fn ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
