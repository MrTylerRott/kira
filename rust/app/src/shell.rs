//! Системные команды на Mac и Linux: запуск с пределом времени и остановкой по просьбе.

use kira_core::ru::cut;
use kira_core::screen::Res;
use kira_core::system::Ran;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Дольше этого ни одна просьба не ждёт: установка программы — самое долгое.
pub const LONGEST: u64 = 300;

/// Выполнить и собрать вывод. Команда работает своей группой: прерываем её вместе со всем, что она запустила.
pub fn wait(mut c: Command, seconds: u64, halted: impl Fn() -> bool) -> Res<Ran> {
    let mut c = c.current_dir(kira_core::files::home()).process_group(0).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("Команда не запустилась: {e}"))?;
    fn read(r: Option<impl Read + Send + 'static>) -> (Arc<Mutex<Vec<u8>>>, Receiver<()>) {
        let (all, (tx, rx)) = (Arc::<Mutex<Vec<u8>>>::default(), channel());
        let a = all.clone();
        std::thread::spawn(move || {
            let mut b = [0u8; 8192];
            if let Some(mut r) = r {
                // Лишнее дочитываем и выбрасываем, иначе команда встанет.
                while let Ok(n @ 1..) = r.read(&mut b) {
                    let mut a = a.lock().unwrap();
                    if a.len() < 1 << 20 {
                        a.extend(&b[..n]);
                    }
                }
            }
            let _ = tx.send(());
        });
        (all, rx)
    }
    let (out, err) = (read(c.stdout.take()), read(c.stderr.take()));
    let end = Instant::now() + Duration::from_secs(seconds);
    let ok = loop {
        match c.try_wait() {
            Ok(Some(s)) => break s.success(),
            _ if Instant::now() > end || halted() => {
                unsafe { libc::kill(-(c.id() as i32), libc::SIGTERM) };
                std::thread::sleep(Duration::from_millis(300));
                unsafe { libc::kill(-(c.id() as i32), libc::SIGKILL) };
                let _ = c.wait();
                return Err(if halted() { "Остановился." } else { "Команда не закончилась вовремя, я её прервал." }.into());
            }
            _ => std::thread::sleep(Duration::from_millis(40)),
        }
    };
    // Команда закончилась, а открытая ею программа держит вывод: её не ждём, берём уже сказанное.
    let text = |r: (Arc<Mutex<Vec<u8>>>, Receiver<()>)| {
        let _ = r.1.recv_timeout(Duration::from_millis(1200));
        let b = r.0.lock().unwrap();
        String::from_utf8_lossy(&b).into_owned()
    };
    let (out, err) = (text(out), text(err));
    let all = [out.trim().to_string(), cut(err.trim(), 500)];
    Ok(Ran { ok, out: all.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n") })
}

#[cfg(target_os = "macos")]
/// Короткий вопрос системе: вывод или None.
pub fn ask(program: &str, args: &[&str], seconds: u64) -> Option<String> {
    let mut c = Command::new(program);
    c.args(args);
    wait(c, seconds, || false).ok().filter(|r| r.ok).map(|r| r.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn runs_and_gives_up() {
        let sh = |s: &str| { let mut c = Command::new("sh"); c.args(["-c", s]); c };
        assert_eq!(wait(sh("echo раз; echo два >&2"), 5, || false).unwrap(), Ran { ok: true, out: "раз\nдва".into() });
        assert!(!wait(sh("exit 3"), 5, || false).unwrap().ok);
        let at = Instant::now();
        assert!(wait(sh("sleep 20 & sleep 20"), 1, || false).is_err() && at.elapsed().as_secs() < 5);
        // Программа осталась работать и держит вывод: ответ приходит сразу.
        let at = Instant::now();
        assert_eq!(wait(sh("sleep 15 & echo открыла"), 60, || false).unwrap().out, "открыла");
        assert!(at.elapsed().as_secs() < 5);
        assert!(wait(sh("yes | head -c 3000000"), 10, || false).unwrap().ok);
    }
}
