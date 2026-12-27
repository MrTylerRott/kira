//! Загрузка видеокарты, процессора, ОЗУ и дисков. Данные видеокарты и дисков даёт слой системы: `win`, `mac`, `linux`.

use serde::Serialize;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{CpuRefreshKind, Disks, MemoryRefreshKind, RefreshKind, System};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vram: u64,
    pub used: Option<u64>,
    /// занятость самого загруженного движка карты, проценты — как в Диспетчере задач
    pub load: Option<f64>,
    /// Дальше — что сообщает драйвер. None — не сообщает, и окно так и пишет.
    pub temp: Option<f64>,
    pub hot: Option<f64>,
    pub power: Option<f64>,
    pub power_max: Option<f64>,
    pub fan: Option<f64>,
    pub fan_rpm: Option<f64>,
    /// МГц: ядро и память
    pub clock: Option<f64>,
    pub mem_clock: Option<f64>,
    /// поколение и число линий PCIe
    pub pcie: Option<(u32, u32)>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Disk {
    /// «C:»
    pub name: String,
    pub total: u64,
    pub free: u64,
    pub busy: Option<f64>,
    /// байт/с
    pub read: Option<f64>,
    pub write: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Sample {
    pub cpu: f64,
    pub cpu_name: String,
    pub cores: u32,
    pub threads: u32,
    pub ram: u64,
    pub ram_used: u64,
    pub gpus: Vec<Gpu>,
    pub disks: Vec<Disk>,
    /// Вт·ч, потраченные видеокартой с запуска программы
    pub energy: Option<f64>,
}

/// То, что умеет только Windows.
pub trait Sensors: Send {
    fn gpus(&mut self) -> Vec<Gpu>;
    /// Дополнить диски занятостью и скоростью.
    fn disks(&mut self, disks: &mut [Disk]);
    /// Загрузка процессора с прошлого вызова, проценты. None — пусть меряет библиотека.
    fn cpu(&mut self) -> Option<f64> {
        None
    }
}

pub struct NoSensors;
impl Sensors for NoSensors {
    fn gpus(&mut self) -> Vec<Gpu> {
        vec![]
    }
    fn disks(&mut self, _: &mut [Disk]) {}
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Point {
    pub cpu: f64,
    pub ram: f64,
    pub gpu: Option<f64>,
    pub vram: Option<f64>,
    pub disk: Option<f64>,
    pub temp: Option<f64>,
    pub power: Option<f64>,
    /// байт/с, все диски
    pub read: Option<f64>,
    pub write: Option<f64>,
    /// токенов/с: ответ и чтение запроса
    pub tps: f64,
    pub prompt_tps: f64,
}

#[derive(Default)]
struct Seen {
    now: Sample,
    past: VecDeque<Point>,
    ready: bool,
}

/// Снимает показания раз в секунду, пока окно открыто, и раз в пять секунд в фоне.
#[derive(Clone)]
pub struct Monitor {
    seen: Arc<Mutex<Seen>>,
    asked: Arc<Mutex<Instant>>,
}

impl Monitor {
    pub fn start(make: impl FnOnce() -> Box<dyn Sensors> + Send + 'static) -> Self {
        let me = Monitor { seen: Default::default(), asked: Arc::new(Mutex::new(Instant::now())) };
        let it = me.clone();
        std::thread::Builder::new()
            .name("monitor".into())
            .spawn(move || {
                let mut sensors = make();
                let own = sensors.cpu().is_some();
                let cpu = CpuRefreshKind::nothing();
                let kinds = RefreshKind::nothing().with_cpu(if own { cpu } else { cpu.with_cpu_usage() }).with_memory(MemoryRefreshKind::nothing().with_ram());
                let mut sys = System::new_with_specifics(kinds);
                // Имя процессора и число ядер не меняются, а загрузку меряем сами: второй раз библиотеку о нём не спрашиваем.
                let kinds = if own { RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()) } else { kinds };
                std::thread::sleep(Duration::from_millis(250));
                let (mut energy, mut metered): (Option<f64>, _) = (None, Instant::now());
                loop {
                    sys.refresh_specifics(kinds);
                    let mut s = take(&sys, sensors.as_mut());
                    if let Some(w) = s.gpus.iter().filter_map(|g| g.power).reduce(|a, b| a + b) {
                        // После сна компьютера не приписываем часы, которых не было.
                        *energy.get_or_insert(0.0) += w * metered.elapsed().as_secs_f64().min(6.0) / 3600.0;
                    }
                    metered = Instant::now();
                    s.energy = energy;
                    let (tps, prompt_tps) = crate::requests::pace();
                    let g = s.gpus.first();
                    let share = |a: u64, b: u64| if b > 0 { a as f64 / b as f64 * 100.0 } else { 0.0 };
                    let p = Point {
                        cpu: s.cpu,
                        ram: share(s.ram_used, s.ram),
                        gpu: g.and_then(|g| g.load),
                        vram: g.and_then(|g| g.used.map(|u| share(u, g.vram))),
                        disk: s.disks.iter().filter_map(|d| d.busy).reduce(f64::max),
                        temp: g.and_then(|g| g.temp),
                        power: g.and_then(|g| g.power),
                        read: s.disks.iter().filter_map(|d| d.read).reduce(|a, b| a + b),
                        write: s.disks.iter().filter_map(|d| d.write).reduce(|a, b| a + b),
                        tps: tps.unwrap_or(0.0),
                        prompt_tps: prompt_tps.unwrap_or(0.0),
                    };
                    {
                        let mut seen = it.seen.lock().unwrap();
                        seen.now = s;
                        seen.past.push_back(p);
                        if seen.past.len() > 120 {
                            seen.past.pop_front();
                        }
                        seen.ready = true;
                    }
                    let watched = it.asked.lock().unwrap().elapsed() < Duration::from_secs(5);
                    for _ in 0..if watched { 1 } else { 5 } {
                        std::thread::sleep(Duration::from_secs(1));
                        if !watched && it.asked.lock().unwrap().elapsed() < Duration::from_secs(1) {
                            break;
                        }
                    }
                }
            })
            .expect("поток монитора");
        me
    }

    /// Последние показания; окно спрашивает каждую секунду, пока оно видно.
    pub fn look(&self) -> (Sample, Vec<Point>) {
        *self.asked.lock().unwrap() = Instant::now();
        let s = self.seen.lock().unwrap();
        (s.now.clone(), s.past.iter().cloned().collect())
    }

    /// Дождаться первых показаний.
    pub fn first(&self) -> Sample {
        for _ in 0..100 {
            {
                let s = self.seen.lock().unwrap();
                if s.ready {
                    return s.now.clone();
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Sample::default()
    }
}

fn take(sys: &System, sensors: &mut dyn Sensors) -> Sample {
    let mut disks: Vec<Disk> = vec![];
    for d in &Disks::new_with_refreshed_list() {
        let name = d.mount_point().to_string_lossy().trim_end_matches('\\').to_string();
        let real = if cfg!(windows) { !d.is_removable() } else { name == "/" };
        if real && d.total_space() > 0 && !disks.iter().any(|x| x.name == name) {
            disks.push(Disk { name, total: d.total_space(), free: d.available_space(), ..Default::default() });
        }
    }
    sensors.disks(&mut disks);
    let mut gpus = sensors.gpus();
    gpus.sort_by_key(|g| std::cmp::Reverse(g.vram));
    Sample {
        cpu: sensors.cpu().unwrap_or_else(|| sys.global_cpu_usage() as f64),
        cpu_name: sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
        cores: sys.physical_core_count().unwrap_or(sys.cpus().len()) as u32,
        threads: sys.cpus().len() as u32,
        ram: sys.total_memory(),
        ram_used: sys.used_memory(),
        gpus,
        disks,
        energy: None,
    }
}

/// Свободное место на диске, где лежит (или появится) файл.
pub fn free_space(path: &Path) -> Option<u64> {
    let path = std::path::absolute(path).ok()?;
    let disks = Disks::new_with_refreshed_list();
    let on = disks.iter().filter(|d| path.starts_with(d.mount_point()));
    on.max_by_key(|d| d.mount_point().as_os_str().len()).map(|d| d.available_space())
}

/// Скорость чтения ОЗУ всеми ядрами, байт/с. Занимает около половины секунды.
pub fn ram_speed(cores: u32) -> f64 {
    // У 32-разрядной программы адресов на всё не хватит: по 96 МБ на поток.
    let threads = cores.clamp(1, if cfg!(target_pointer_width = "32") { 2 } else { 8 }) as usize;
    let words = (96 << 20) / 8; // больше любого кэша
    let began = Instant::now();
    let total: u64 = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..threads)
            .map(|t| {
                s.spawn(move || {
                    let data = vec![t as u64 + 1; words];
                    let (at, mut sum, mut rounds) = (Instant::now(), 0u64, 0u64);
                    while at.elapsed() < Duration::from_millis(400) {
                        sum = data.chunks_exact(8).fold(sum, |a, c| a.wrapping_add(c[0] ^ c[1] ^ c[2] ^ c[3]).wrapping_add(c[4] ^ c[5] ^ c[6] ^ c[7]));
                        rounds += 1;
                    }
                    std::hint::black_box(sum);
                    (rounds * words as u64 * 8) * 1000 / at.elapsed().as_millis().max(1) as u64
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap_or(0)).sum()
    });
    log::info!("скорость ОЗУ: {:.0} ГБ/с, замер {:.1} с", total as f64 / 1e9, began.elapsed().as_secs_f64());
    total as f64
}
