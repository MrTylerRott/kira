//! Какие программы сейчас грузят процессор: меряем сами, без системных команд и без модели.

use std::collections::HashMap;
use std::time::Duration;
use sysinfo::{CpuRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Сколько смотрим. Короче — случайный всплеск выглядит нагрузкой, дольше — человек ждёт.
const LOOK: Duration = Duration::from_millis(700);

/// Программы и их доля всего процессора в процентах, самые тяжёлые впереди.
pub fn measure() -> Vec<(String, f64)> {
    let mut sys = System::new();
    // Без списка ядер библиотека на Windows считает загрузку нулевой.
    sys.refresh_cpu_list(CpuRefreshKind::nothing());
    let kind = ProcessRefreshKind::nothing().with_cpu();
    let kind = if cfg!(target_os = "linux") { kind.with_exe(UpdateKind::OnlyIfNotSet) } else { kind };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    if cfg!(target_os = "macos") {
        // На Mac первое чтение только находит процессы, а время каждого запоминает второе: без него у всех выходит ноль.
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    }
    let busy = busy();
    std::thread::sleep(LOOK);
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    let busy = busy_since(busy, &mut sys);
    let cores = sys.cpus().len().max(1) as f64;
    // Потоки Linux — часть своей программы, а процесс 0 в Windows — это простой.
    let all = sys.processes().values().filter(|p| p.thread_kind().is_none() && !(cfg!(windows) && p.pid() == Pid::from_u32(0)));
    let all: Vec<_> = all.map(|p| {
        // Имя процесса Linux обрезает до 15 букв, а вкладки браузера называет по-своему.
        let exe = p.exe().and_then(|e| e.file_name()).filter(|_| cfg!(target_os = "linux"));
        (exe.unwrap_or(p.name()).to_string_lossy().into_owned(), p.cpu_usage() as f64 / cores)
    }).collect();
    let hidden = hidden(busy, &all);
    together(all.into_iter().chain(hidden))
}

/// Чужие и системные процессы Windows и Mac обычной программе не показывают: видна только общая занятость. Остаток называем
/// системой, иначе при занятом антивирусе или поиске Кира сказала бы, что процессор свободен.
fn hidden(busy: Option<f64>, seen: &[(String, f64)]) -> Option<(String, f64)> {
    let rest = busy? - seen.iter().map(|p| p.1).sum::<f64>();
    (rest > 0.0).then(|| (if cfg!(windows) { "System" } else { "kernel_task" }.into(), rest))
}

/// Счётчики Windows с её запуска: простой и всё время процессора.
#[cfg(windows)]
fn busy() -> Option<(u64, u64)> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemTimes(idle: *mut [u32; 2], kernel: *mut [u32; 2], user: *mut [u32; 2]) -> i32;
    }
    let mut t = [[0u32; 2]; 3];
    let [idle, kernel, user] = &mut t;
    // SAFETY: три указателя на FILETIME (два u32), живые до конца вызова.
    if unsafe { GetSystemTimes(idle, kernel, user) } == 0 {
        return None;
    }
    let [idle, kernel, user] = t.map(|t| (t[1] as u64) << 32 | t[0] as u64);
    // Время ядра уже включает простой.
    Some((idle, kernel + user))
}
#[cfg(not(windows))]
fn busy() -> Option<(u64, u64)> {
    None
}

/// Насколько занят весь процессор за время замера, в процентах. Linux показывает все процессы, там это не нужно.
#[cfg(windows)]
fn busy_since(was: Option<(u64, u64)>, _: &mut System) -> Option<f64> {
    let (was, now) = (was?, busy()?);
    let all = now.1.checked_sub(was.1).filter(|n| *n > 0)?;
    Some(100.0 * all.saturating_sub(now.0.saturating_sub(was.0)) as f64 / all as f64)
}
#[cfg(not(windows))]
fn busy_since(_: Option<(u64, u64)>, sys: &mut System) -> Option<f64> {
    cfg!(target_os = "macos").then(|| {
        sys.refresh_cpu_usage();
        sys.global_cpu_usage() as f64
    })
}

/// Процессы одной программы — одной строкой.
fn together(all: impl Iterator<Item = (String, f64)>) -> Vec<(String, f64)> {
    let mut sum: HashMap<String, f64> = HashMap::new();
    for (name, part) in all {
        *sum.entry(title(&name)).or_default() += part;
    }
    let mut out: Vec<_> = sum.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// «chrome.exe» -> «Chrome», «Google Chrome Helper (Renderer)» -> «Google Chrome».
fn title(process: &str) -> String {
    let low = process.to_lowercase();
    let name = &process[..if low.ends_with(".exe") { process.len() - 4 } else { process.len() }];
    let name = name.split(" Helper").next().filter(|n| !n.is_empty()).unwrap_or(name);
    match name.to_lowercase().as_str() {
        "msedge" | "msedgewebview2" => "Edge".into(),
        "winword" => "Word".into(),
        "powerpnt" => "PowerPoint".into(),
        "code" => "VS Code".into(),
        "msmpeng" => "Windows Defender".into(),
        "system" | "svchost" | "dwm" | "csrss" | "registry" | "memory compression" | "secure system" => "Windows".into(),
        "kernel_task" | "windowserver" => "macOS".into(),
        // Страницы Safari и окон других программ: чьи они, по имени не узнать.
        n if n.starts_with("com.apple.webkit") => "WebKit".into(),
        _ => {
            let mut c = name.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        }
    }
}

/// Ответ человеку: не больше трёх программ, мелочь меньше процента не называем.
pub fn tell(all: &[(String, f64)]) -> String {
    let top: Vec<String> = all.iter().filter(|p| p.1 >= 1.0).take(3).map(|p| format!("{} {:.0}%", p.0, p.1.min(100.0))).collect();
    if top.is_empty() { "Сейчас программы процессор почти не грузят.".into() } else { format!("Процессор грузят: {}.", top.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_line_per_program() {
        let all = [("chrome.exe", 3.0), ("WINWORD.EXE", 4.2), ("chrome.exe", 8.4), ("svchost.exe", 1.0), ("System", 1.0), ("Google Chrome Helper (Renderer)", 0.5), ("spotify", 0.4)];
        let all = together(all.into_iter().map(|(n, p)| (n.to_string(), p)));
        assert_eq!(all.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["Chrome", "Word", "Windows", "Google Chrome", "Spotify"]);
        assert_eq!(tell(&all), "Процессор грузят: Chrome 11%, Word 4%, Windows 2%.");
        assert_eq!(tell(&all[3..]), "Сейчас программы процессор почти не грузят.");
        assert_eq!(title(".exe"), "");
        assert_eq!((title("kernel_task"), title("com.apple.WebKit.WebContent")), ("macOS".into(), "WebKit".into()));
    }
    /// Занятость, которой не видно ни у одной программы, — это система, а не «процессор свободен».
    #[test]
    fn hidden_load_is_the_system() {
        let seen = [("spotify".to_string(), 5.0)];
        assert_eq!((hidden(None, &seen), hidden(Some(4.0), &seen)), (None, None));
        let all = together(seen.clone().into_iter().chain(hidden(Some(65.0), &seen)));
        assert_eq!(tell(&all), format!("Процессор грузят: {} 60%, Spotify 5%.", if cfg!(windows) { "Windows" } else { "macOS" }));
    }
    /// Настоящая программа, которая занимает одно ядро, видна и названа своим именем. Это копия самих проверок: она есть в любой системе.
    #[test]
    fn a_busy_program_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join(if cfg!(windows) { "kirabusy.exe" } else { "kirabusy" });
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let mut c = std::process::Command::new(&exe).args(["--ignored", "--exact", "load::tests::busy"]).env("KIRA_BUSY", "1").stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let at = std::time::Instant::now();
        let all = measure();
        let took = at.elapsed();
        let _ = c.kill();
        let _ = c.wait();
        println!("загрузка: {} {:?}", tell(&all), &all[..all.len().min(5)]);
        let part = all.iter().find(|p| p.0 == "Kirabusy").map(|p| p.1).unwrap_or_default();
        let core = 100.0 / std::thread::available_parallelism().unwrap().get() as f64;
        assert!(part > 0.0 && part < core * 4.0, "{part} из {core}: {:?}", &all[..all.len().min(5)]);
        assert!(took < Duration::from_secs(5), "{took:?}");
    }
    /// Программа другого пользователя на Mac не видна, но её нагрузка не пропадает.
    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "запускает программу от имени root, нужен sudo"]
    fn a_program_of_another_user_is_not_lost() {
        // Занимаем все ядра: на них видно и поверх обычной работы системы. Берём системный perl: копии проверок sudo не отдаёт пути к библиотекам.
        let cores = std::thread::available_parallelism().unwrap().get();
        let root = || std::process::Command::new("sudo").args(["-n", "/usr/bin/perl", "-e", "$t = time + 8; 1 while time < $t"]).spawn().unwrap();
        let mut all_cores: Vec<_> = (0..cores).map(|_| root()).collect();
        std::thread::sleep(Duration::from_millis(1500));
        let all = measure();
        println!("загрузка от root: {} {:?}", tell(&all), &all[..all.len().min(5)]);
        for c in &mut all_cores {
            assert!(c.wait().unwrap().success());
        }
        let part = all.iter().find(|p| p.0 == "macOS").map(|p| p.1).unwrap_or_default();
        assert!(part > 50.0, "{part}: {:?}", &all[..all.len().min(5)]);
    }
    #[test]
    #[ignore = "занимает ядро для соседней проверки"]
    fn busy() {
        let at = std::time::Instant::now();
        while std::env::var_os("KIRA_BUSY").is_some() && at.elapsed() < Duration::from_secs(10) {}
    }
}
