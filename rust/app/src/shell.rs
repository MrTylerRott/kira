//! Системные команды на Mac и Linux: запуск с пределом времени и остановкой по просьбе.

use kira_core::ru::cut;
use kira_core::screen::Res;
use kira_core::system::Ran;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Дольше этого ни одна просьба не ждёт: установка программы — самое долгое.
pub const LONGEST: u64 = 300;

/// Выполнить и собрать вывод. Команда работает своей группой: прерываем её вместе со всем, что она запустила.
pub fn wait(mut c: Command, seconds: u64, halted: impl Fn() -> bool) -> Res<Ran> {
    let mut c = c.current_dir(kira_core::files::home()).process_group(0).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("Команда не запустилась: {e}"))?;
    fn read(r: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut b = vec![];
            if let Some(mut r) = r {
                let _ = r.by_ref().take(1 << 20).read_to_end(&mut b);
                let _ = std::io::copy(&mut r, &mut std::io::sink()); // лишнее дочитываем, иначе команда встанет
            }
            String::from_utf8_lossy(&b).into_owned()
        })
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
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    let all = [out.trim().to_string(), cut(err.trim(), 500)];
    Ok(Ran { ok, out: all.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n") })
}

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
        assert!(wait(sh("yes | head -c 3000000"), 10, || false).unwrap().ok);
    }
}
