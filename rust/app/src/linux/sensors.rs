//! Видеокарта и диски Linux: AMD и Intel — из /sys, NVIDIA — от её же nvidia-smi. Чего драйвер не говорит, того в окне нет.

use kira_core::monitor::{Disk, Gpu, Sensors};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn text(p: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|t| t.trim().to_string())
}
fn num(p: impl AsRef<Path>) -> Option<f64> {
    text(p)?.parse().ok()
}

/// Название по номерам устройства — из справочника, который есть почти в каждой системе.
fn name(card: &Path) -> String {
    let id = |f: &str| text(card.join(f)).unwrap_or_default().trim_start_matches("0x").to_lowercase();
    let (vendor, device) = (id("vendor"), id("device"));
    let maker = match vendor.as_str() { "1002" => "AMD", "8086" => "Intel", "10de" => "NVIDIA", _ => "Видеокарта" };
    let all = ["/usr/share/misc/pci.ids", "/usr/share/hwdata/pci.ids"].iter().find_map(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let found = all.lines().skip_while(|l| !l.starts_with(&format!("{vendor} "))).skip(1).take_while(|l| l.starts_with('\t') || l.starts_with('#')).find_map(|l| l.strip_prefix(&format!("\t{device} ")));
    // «Navi 21 [Radeon RX 6800/6800 XT / 6900 XT]»: человеку понятно то, что в скобках.
    let found = found.map(|n| n.split_once('[').map_or(n, |x| x.1.trim_end_matches(']')).trim());
    found.map_or(maker.into(), |n| format!("{maker} {n}"))
}

/// Карты AMD и Intel. Встроенной Intel своя память не положена: vram остаётся нулём.
fn cards() -> Vec<(PathBuf, String)> {
    let all = std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten();
    let mut out: Vec<PathBuf> = all.filter(|e| e.file_name().to_string_lossy().strip_prefix("card").is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))).map(|e| e.path().join("device")).collect();
    out.sort();
    out.into_iter().filter(|d| matches!(text(d.join("vendor")).as_deref(), Some("0x1002" | "0x8086"))).map(|d| { let n = name(&d); (d, n) }).collect()
}

fn look(d: &Path, name: &str) -> Gpu {
    let hw = std::fs::read_dir(d.join("hwmon")).ok().and_then(|mut l| l.next()?.ok()).map(|e| e.path()).unwrap_or_default();
    let h = |f: &str, k: f64| num(hw.join(f)).filter(|v| *v > 0.0).map(|v| v / k);
    let fan = h("fan1_input", 1.0);
    let line = text(d.join("current_link_speed")).and_then(|s| s.split(' ').next()?.parse::<f64>().ok());
    let gen = line.map(|s| match s as u32 { 0..=2 => 1, 3..=5 => 2, 6..=8 => 3, 9..=16 => 4, 17..=32 => 5, _ => 6 });
    Gpu {
        name: name.into(),
        vram: num(d.join("mem_info_vram_total")).unwrap_or(0.0) as u64,
        used: num(d.join("mem_info_vram_used")).map(|v| v as u64),
        load: num(d.join("gpu_busy_percent")),
        temp: h("temp1_input", 1000.0), hot: h("temp2_input", 1000.0),
        power: h("power1_average", 1e6).or(h("power1_input", 1e6)), power_max: h("power1_cap", 1e6),
        fan: fan.zip(h("fan1_max", 1.0)).map(|(a, b)| (a / b * 100.0).min(100.0)), fan_rpm: fan,
        clock: h("freq1_input", 1e6), mem_clock: h("freq2_input", 1e6),
        pcie: gen.zip(num(d.join("current_link_width")).map(|w| w as u32)).filter(|p| p.1 > 0),
    }
}

const ASK: &str = "--query-gpu=name,memory.total,memory.used,utilization.gpu,temperature.gpu,power.draw,power.limit,fan.speed,clocks.gr,clocks.mem,pcie.link.gen.current,pcie.link.width.current";
fn nvidia(line: &str) -> Option<Gpu> {
    let v: Vec<&str> = line.split(',').map(str::trim).collect();
    let n = |i: usize| v.get(i).and_then(|x| x.parse::<f64>().ok()); // «[N/A]» — драйвер не говорит
    Some(Gpu {
        name: v.first().filter(|n| !n.is_empty() && v.len() == 12)?.to_string(),
        vram: (n(1)? as u64) << 20, used: n(2).map(|u| (u as u64) << 20), load: n(3), temp: n(4), power: n(5), power_max: n(6), fan: n(7), clock: n(8), mem_clock: n(9),
        pcie: n(10).zip(n(11)).map(|(a, b)| (a as u32, b as u32)), ..Default::default()
    })
}
fn smi() -> Command {
    let mut c = Command::new("nvidia-smi");
    super::clean(&mut c);
    c.args([ASK, "--format=csv,noheader,nounits"]).stdin(Stdio::null()).stderr(Stdio::null());
    c
}

/// Сколько видеопамяти самой большой карты занято всеми программами, байт.
pub fn vram_used() -> Option<u64> {
    let mut all: Vec<Gpu> = cards().iter().map(|c| look(&c.0, &c.1)).collect();
    if Path::new("/proc/driver/nvidia").exists() {
        all.extend(smi().output().ok().into_iter().flat_map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(nvidia).collect::<Vec<_>>()));
    }
    all.into_iter().filter(|g| g.vram > 0).max_by_key(|g| g.vram)?.used
}

pub struct Counters {
    cards: Vec<(PathBuf, String)>,
    /// последние слова nvidia-smi: он запущен один раз и сам повторяет замер
    green: Arc<Mutex<Vec<Gpu>>>,
    smi: Option<Child>,
    /// когда, прочитано, записано байт, миллисекунд работы самого занятого диска
    was: Option<(Instant, f64, f64, f64)>,
}
impl Counters {
    pub fn new() -> Self {
        let mut c = Counters { cards: cards(), green: Default::default(), smi: None, was: None };
        if Path::new("/proc/driver/nvidia").exists() {
            c.smi = smi().args(["-l", "1"]).stdout(Stdio::piped()).spawn().ok();
            if let Some(ch) = &mut c.smi {
                let _ = super::tie(ch);
                let (out, to) = (ch.stdout.take(), c.green.clone());
                std::thread::spawn(move || {
                    // Карт бывает несколько, и строки идут по кругу: одинаковые по порядку заменяют прежние.
                    let (mut at, mut began) = (0, Instant::now());
                    for g in BufReader::new(out.into_iter().next()?).lines().map_while(Result::ok).filter_map(|l| nvidia(&l)) {
                        if began.elapsed().as_millis() > 500 { at = 0 }
                        began = Instant::now();
                        let mut all = to.lock().unwrap();
                        if at < all.len() { all[at] = g } else { all.push(g) }
                        at += 1;
                    }
                    to.lock().unwrap().clear();
                    Some(())
                });
            }
        }
        log::info!("видеокарты: {:?}, NVIDIA: {}", c.cards.iter().map(|c| &c.1).collect::<Vec<_>>(), c.smi.is_some());
        c
    }
}
impl Drop for Counters {
    fn drop(&mut self) {
        if let Some(c) = &mut self.smi {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Прочитано и записано всеми настоящими дисками, байт, и время работы самого занятого, мс.
fn disks() -> (f64, f64, f64) {
    let all = std::fs::read_dir("/sys/block").into_iter().flatten().flatten().map(|e| e.path());
    all.filter(|p| p.join("device").exists()).filter_map(|p| {
        let v: Vec<f64> = text(p.join("stat"))?.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        // Номера полей — из Documentation/block/stat.rst: секторы по 512 байт, время работы — десятое.
        Some((v.get(2)? * 512.0, v.get(6)? * 512.0, *v.get(9)?))
    }).fold((0.0, 0.0, 0.0), |a, d| (a.0 + d.0, a.1 + d.1, a.2.max(d.2)))
}

impl Sensors for Counters {
    fn gpus(&mut self) -> Vec<Gpu> {
        self.cards.iter().map(|c| look(&c.0, &c.1)).chain(self.green.lock().unwrap().iter().cloned()).collect()
    }
    fn disks(&mut self, to: &mut [Disk]) {
        let (r, w, t) = disks();
        let now = (Instant::now(), r, w, t);
        if let (Some(was), Some(d)) = (self.was.replace(now), to.first_mut()) {
            let gap = (now.0 - was.0).as_secs_f64().max(0.001);
            (d.read, d.write) = (Some(((r - was.1) / gap).max(0.0)), Some(((w - was.2) / gap).max(0.0)));
            d.busy = Some(((t - was.3) / 10.0 / gap).clamp(0.0, 100.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nvidia_line() {
        let g = nvidia("NVIDIA GeForce RTX 4070, 12282, 1024, 7, 41, 28.51, 200.00, [N/A], 210, 405, 4, 16").unwrap();
        assert_eq!((g.name.as_str(), g.vram, g.used, g.fan, g.pcie), ("NVIDIA GeForce RTX 4070", 12282 << 20, Some(1 << 30), None, Some((4, 16))));
        assert!(nvidia("NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver").is_none());
    }
}
