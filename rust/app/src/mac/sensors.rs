//! Видеокарта и диски Mac: загрузка и память — от системы (IOKit), мощность, температура и частоты чипа — через macmon.

use core_foundation::base::{CFGetTypeID, CFType, CFTypeRef, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef, CFMutableDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use kira_core::monitor::{Disk, Gpu, Sensors};
use std::ffi::{c_char, CString};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingServices(port: u32, matching: CFDictionaryRef, it: *mut u32) -> i32;
    fn IOIteratorNext(it: u32) -> u32;
    fn IOObjectRelease(o: u32) -> i32;
    fn IORegistryEntryCreateCFProperty(e: u32, key: CFTypeRef, alloc: CFTypeRef, options: u32) -> CFTypeRef;
}

type Dict = CFDictionary<CFString, CFType>;

/// Свойство-словарь у всех устройств этого вида.
fn props(class: &str, key: &str) -> Vec<Dict> {
    let mut out = vec![];
    unsafe {
        let Ok(name) = CString::new(class) else { return out };
        let m = IOServiceMatching(name.as_ptr());
        let mut it = 0;
        if m.is_null() || IOServiceGetMatchingServices(0, m as CFDictionaryRef, &mut it) != 0 {
            return out;
        }
        let k = CFString::new(key);
        loop {
            let s = IOIteratorNext(it);
            if s == 0 {
                break;
            }
            let v = IORegistryEntryCreateCFProperty(s, k.as_CFTypeRef(), std::ptr::null(), 0);
            IOObjectRelease(s);
            if v.is_null() {
                continue;
            }
            if CFGetTypeID(v) == Dict::type_id() {
                out.push(Dict::wrap_under_create_rule(v as CFDictionaryRef));
            } else {
                core_foundation::base::CFRelease(v);
            }
        }
        IOObjectRelease(it);
    }
    out
}
fn num(d: &Dict, key: &str) -> Option<f64> {
    d.find(CFString::new(key)).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64())
}

fn sysctl(name: &str) -> String {
    std::process::Command::new("/usr/sbin/sysctl").args(["-n", name]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// Память у видеокарты Mac общая с программами. Столько Metal разрешает занять одной программе на Mac до 36 ГБ — две трети.
fn share(ram: u64) -> u64 {
    if ram > 36 << 30 { ram / 4 * 3 } else { ram / 3 * 2 }
}

pub fn vram_used() -> Option<u64> {
    props("IOAccelerator", "PerformanceStatistics").iter().filter_map(|d| num(d, "In use system memory")).map(|v| v as u64).max()
}

pub struct Counters {
    chip: String,
    vram: u64,
    /// когда, прочитано, записано, наносекунд работы
    was: Option<(Instant, f64, f64, f64)>,
    chip_now: Arc<Mutex<Gpu>>,
}
/// Mac с Intel: чип и видеокарта — разные устройства. Имя и память («4 GB») говорит сама система.
fn intel_card() -> (String, u64) {
    let o = std::process::Command::new("/usr/sbin/system_profiler").args(["SPDisplaysDataType", "-json"]).output().map(|o| o.stdout).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_slice(&o).unwrap_or_default();
    let all = v["SPDisplaysDataType"].as_array().cloned().unwrap_or_default();
    all.iter().map(|c| {
        let said = c["spdisplays_vram"].as_str().or(c["spdisplays_vram_shared"].as_str()).unwrap_or("");
        let n = said.split(' ').next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
        (c["sppci_model"].as_str().unwrap_or("Видеокарта").to_string(), n << if said.ends_with("GB") { 30 } else { 20 })
    }).max_by_key(|c| c.1).unwrap_or(("Видеокарта".into(), 0))
}

impl Counters {
    pub fn new() -> Self {
        if cfg!(target_arch = "x86_64") {
            let (chip, vram) = intel_card();
            log::info!("видеокарта: {chip}, память {} МиБ", vram >> 20);
            return Counters { chip, vram, was: None, chip_now: Default::default() };
        }
        let c = Counters { chip: sysctl("machdep.cpu.brand_string"), vram: share(sysctl("hw.memsize").parse().unwrap_or(0)), was: None, chip_now: Default::default() };
        log::info!("видеокарта: {}, доступно моделям {} МиБ", c.chip, c.vram >> 20);
        // Замер длится секунду, поэтому идёт в своём потоке; датчиков нет — в окне останется прочерк.
        let to = c.chip_now.clone();
        let _ = std::thread::Builder::new().name("chip".into()).spawn(move || {
            let mut s = match macmon::Sampler::new() {
                Ok(s) => s,
                Err(e) => return log::info!("датчики чипа недоступны: {e}"),
            };
            log::info!("датчики чипа работают");
            while Arc::strong_count(&to) > 1 {
                match s.get_metrics(1000) {
                    Ok(m) => {
                        let real = |v: f32| (v.is_finite() && v > 0.0).then_some(v as f64);
                        let fan = m.fans.iter().max_by_key(|f| f.rpm).map(|f| (f.rpm as f64, f.max_rpm.unwrap_or(0) as f64));
                        *to.lock().unwrap() = Gpu { temp: m.temp.gpu_temp_avg.and_then(real), power: real(m.gpu_power), clock: real(m.gpu_freq_mhz as f32), fan_rpm: fan.map(|f| f.0), fan: fan.filter(|f| f.1 > 0.0).map(|f| f.0 / f.1 * 100.0), ..Default::default() };
                    }
                    Err(e) => {
                        *to.lock().unwrap() = Gpu::default();
                        return log::warn!("датчики чипа замолчали: {e}");
                    }
                }
            }
        });
        c
    }
}

impl Sensors for Counters {
    fn gpus(&mut self) -> Vec<Gpu> {
        let all = props("IOAccelerator", "PerformanceStatistics");
        let best = |k: &str| all.iter().filter_map(|d| num(d, k)).reduce(f64::max);
        let chip = self.chip_now.lock().unwrap().clone();
        vec![Gpu { name: self.chip.clone(), vram: self.vram, used: best("In use system memory").map(|v| v as u64), load: best("Device Utilization %"), ..chip }]
    }
    fn disks(&mut self, disks: &mut [Disk]) {
        let all = props("IOBlockStorageDriver", "Statistics");
        let sum = |k: &str| all.iter().filter_map(|d| num(d, k)).sum::<f64>();
        let now = (Instant::now(), sum("Bytes (Read)"), sum("Bytes (Write)"), sum("Total Time (Read)") + sum("Total Time (Write)"));
        if let (Some(w), Some(d)) = (self.was.replace(now), disks.first_mut()) {
            let gap = (now.0 - w.0).as_secs_f64().max(0.001);
            (d.read, d.write) = (Some(((now.1 - w.1) / gap).max(0.0)), Some(((now.2 - w.2) / gap).max(0.0)));
            d.busy = Some(((now.3 - w.3) / 1e9 / gap * 100.0).clamp(0.0, 100.0));
        }
    }
}
