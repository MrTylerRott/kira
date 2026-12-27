//! Скачивание больших файлов: с продолжением после обрыва и проверкой SHA-256.

use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn gb(n: f64) -> String {
    format!("{:.1}", n / 1e9).replace('.', ",")
}

pub fn part(to: &Path) -> PathBuf {
    let mut p = to.as_os_str().to_owned();
    p.push(".part");
    p.into()
}

pub enum Stop {
    /// человек остановил; скачанное сохранено
    Paused,
    Failed(String),
}

impl Stop {
    pub fn text(&self) -> String {
        match self {
            Stop::Paused => "Остановлено. Скачанное сохранено: потом продолжу с этого места.".into(),
            Stop::Failed(s) => s.clone(),
        }
    }
}

fn http(conn: Option<&str>) -> reqwest::blocking::Client {
    // Предел времени — на каждый кусок, а не на весь файл.
    let b = reqwest::blocking::Client::builder().connect_timeout(Duration::from_secs(20)).timeout(None).user_agent("Kira/1.0");
    let b = match conn.and_then(crate::guard::way) { Some(w) => b.proxy(reqwest::Proxy::all(w).expect("дверь")), None => b };
    b.build().expect("HTTP")
}

/// Чьё это скачивание для защиты. С этого же компьютера — только в проверках.
fn service(url: &str) -> Option<&'static str> {
    (crate::guard::links::place(url) != crate::guard::registry::Place::Device).then_some("models")
}
/// tell(скачано, всего). size 0 — размер неизвестен, sha пустой — проверить нечем.
pub fn fetch(url: &str, to: &Path, size: u64, sha: &str, tell: &dyn Fn(u64, u64), stop: &dyn Fn() -> bool) -> Result<(), Stop> {
    fetch_by(service(url), url, to, size, sha, tell, stop)
}
/// То же, но с сервера облачной нейросети: через дверь защиты.
pub fn fetch_by(conn: Option<&str>, url: &str, to: &Path, size: u64, sha: &str, tell: &dyn Fn(u64, u64), stop: &dyn Fn() -> bool) -> Result<(), Stop> {
    let fail = |e: std::io::Error| Stop::Failed(format!("Не получилось записать файл в {}: {e}", to.parent().unwrap_or(to).display()));
    let part = part(to);
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let may = || conn.map_or(Ok(()), |c| crate::guard::permit(c).map_err(|e| Stop::Failed(e.text())));
    may()?;
    let len = || std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let mut got = len();
    if size > 0 && got > size {
        std::fs::remove_file(&part).map_err(fail)?;
        got = 0;
    }
    if size > 0 {
        let free = crate::monitor::free_space(to);
        let need = (size - got) as f64 + 1e9;
        if free.is_some_and(|f| (f as f64) < need) {
            return Err(Stop::Failed(format!("На диске мало места: нужно {} ГБ, свободно {} ГБ.", gb(need), gb(free.unwrap_or(0) as f64))));
        }
    }
    let (http, mut fails) = (http(conn), 0);
    let mut total = size;
    loop {
        if size > 0 && got >= size {
            break;
        }
        let before = got;
        match more(&http, url, &part, got, &mut total, tell, stop) {
            Ok(true) => break,
            Ok(false) => {}
            Err(e) => return Err(e),
        }
        got = len();
        // Оборвала защита — скажем об этом, а не про интернет.
        may()?;
        fails = if got > before { 0 } else { fails + 1 };
        if fails > 5 {
            return Err(Stop::Failed("Интернет пропал. Скачанное сохранено: нажмите ещё раз, и я продолжу.".into()));
        }
        for _ in 0..fails * 20 {
            if stop() {
                return Err(Stop::Paused);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    if size > 0 && len() != size {
        let _ = std::fs::remove_file(&part);
        return Err(Stop::Failed("Файл скачался не того размера и удалён. Скачайте ещё раз.".into()));
    }
    if !sha.is_empty() && hash(&part, stop).map_err(fail)?.ok_or(Stop::Paused)? != sha {
        let _ = std::fs::remove_file(&part);
        return Err(Stop::Failed("Файл повреждён и удалён. Скачайте ещё раз.".into()));
    }
    std::fs::rename(&part, to).map_err(fail)
}

/// Ok(true) — дошли до конца; Ok(false) — оборвалось, можно продолжить.
fn more(http: &reqwest::blocking::Client, url: &str, part: &Path, mut got: u64, total: &mut u64, tell: &dyn Fn(u64, u64), stop: &dyn Fn() -> bool) -> Result<bool, Stop> {
    let fail = |e: std::io::Error| Stop::Failed(format!("Не получилось записать файл: {e}"));
    let mut req = http.get(url);
    if got > 0 {
        req = req.header("Range", format!("bytes={got}-"));
    }
    let mut r = match req.send() {
        Ok(r) => r,
        Err(e) => {
            log::warn!("скачивание прервалось: {e}");
            return Ok(false);
        }
    };
    let code = r.status().as_u16();
    if code == 416 {
        return Ok(true);
    }
    if code >= 500 || code == 429 {
        return Ok(false);
    }
    if code >= 400 {
        return Err(Stop::Failed(format!("Сервер ответил ошибкой {code}. Повторите позже.")));
    }
    let mut f = OpenOptions::new().create(true).append(true).open(part).map_err(fail)?;
    if got > 0 && code != 206 {
        f.set_len(0).map_err(fail)?; // продолжать не умеет: сначала
        got = 0;
    }
    if let Some(n) = r.content_length() {
        *total = got + n;
    }
    let mut buf = vec![0; 1 << 20];
    loop {
        if stop() {
            return Err(Stop::Paused);
        }
        match r.read(&mut buf) {
            Ok(0) => return Ok(*total == 0 || got >= *total),
            Ok(n) => {
                f.write_all(&buf[..n]).map_err(fail)?;
                got += n as u64;
                tell(got, *total);
            }
            Err(e) => {
                log::warn!("скачивание прервалось: {e}");
                return Ok(false);
            }
        }
    }
}

/// None — остановили.
pub fn hash(path: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<Option<String>> {
    let (mut f, mut h, mut buf) = (File::open(path)?, Sha256::new(), vec![0; 1 << 22]);
    loop {
        if stop() {
            return Ok(None);
        }
        match f.read(&mut buf)? {
            0 => return Ok(Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())),
            n => h.update(&buf[..n]),
        }
    }
}
