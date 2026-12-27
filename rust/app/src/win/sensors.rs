//! Видеокарта и диски: те же счётчики Windows, что показывает Диспетчер задач. Работают с любой картой.

use kira_core::monitor::{Disk, Gpu, Sensors};
use std::collections::HashMap;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::System::Performance::*;

struct Query {
    q: isize,
    counters: Vec<isize>,
}
// Счётчики живут в одном потоке монитора.
unsafe impl Send for Query {}

impl Query {
    fn new(paths: &[&str]) -> Option<Self> {
        unsafe {
            let mut q = 0isize;
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                return None;
            }
            let counters = paths.iter().map(|p| {
                let mut c = 0isize;
                if PdhAddEnglishCounterW(q, &HSTRING::from(*p), 0, &mut c) == 0 { c } else { 0 }
            });
            let me = Query { q, counters: counters.collect() };
            PdhCollectQueryData(q);
            Some(me)
        }
    }
    fn collect(&self) -> bool {
        unsafe { PdhCollectQueryData(self.q) == 0 }
    }
    /// Имя экземпляра и значение; large — целые числа (байты), иначе дробные.
    fn read(&self, i: usize, large: bool) -> Vec<(String, f64)> {
        let c = self.counters[i];
        if c == 0 {
            return vec![];
        }
        // 0x8000 — PDH_FMT_NOCAP100: сумма по программам бывает больше ста
        let f = if large { PDH_FMT_LARGE } else { PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000) };
        unsafe {
            let (mut size, mut n) = (0u32, 0u32);
            PdhGetFormattedCounterArrayW(c, f, &mut size, &mut n, None);
            if size == 0 {
                return vec![];
            }
            let mut b = vec![0u64; size as usize / 8 + 1]; // с выравниванием под структуру
            let p = b.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(c, f, &mut size, &mut n, Some(p)) != 0 {
                return vec![];
            }
            std::slice::from_raw_parts(p, n as usize).iter().filter(|v| v.FmtValue.CStatus <= 1).map(|v| {
                let x = if large { v.FmtValue.Anonymous.largeValue as f64 } else { v.FmtValue.Anonymous.doubleValue };
                (v.szName.to_string().unwrap_or_default().to_lowercase(), x)
            }).collect()
        }
    }
}
impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.q);
        }
    }
}

const MEMORY: &str = r"\GPU Adapter Memory(*)\Dedicated Usage";

/// Сколько видеопамяти самой большой карты занято всеми программами, байт.
pub fn vram_used() -> Option<u64> {
    let q = Query::new(&[MEMORY])?;
    q.collect();
    let all = q.read(0, true);
    let cards = cards();
    let luid = cards.first().map(|c| c.1.clone()).unwrap_or_default();
    all.iter().filter(|(n, _)| luid.is_empty() || n.contains(&luid)).map(|v| v.1 as u64).max().or_else(|| all.iter().map(|v| v.1 as u64).max())
}

/// Карта и её номер в счётчиках: «luid_0x00000000_0x0000c5d4».
fn cards() -> Vec<(Gpu, String, (i32, u32))> {
    let mut out: Vec<(Gpu, String, (i32, u32))> = vec![];
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        for i in 0.. {
            let Ok(a) = f.EnumAdapters1(i) else { break };
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let end = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
            let luid = format!("luid_0x{:08x}_0x{:08x}", d.AdapterLuid.HighPart, d.AdapterLuid.LowPart);
            if !out.iter().any(|o| o.1 == luid) {
                out.push((Gpu { name: String::from_utf16_lossy(&d.Description[..end]).trim().into(), vram: d.DedicatedVideoMemory as u64, ..Default::default() }, luid, (d.AdapterLuid.HighPart, d.AdapterLuid.LowPart)));
            }
        }
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.0.vram));
    out
}

pub struct Counters {
    q: Option<Query>,
    cards: Vec<(Gpu, String, (i32, u32))>,
    driver: super::amd::Driver,
    /// простой и всё время процессора в прошлый раз
    times: (u64, u64),
}

impl Counters {
    pub fn new() -> Self {
        let q = Query::new(&[MEMORY, r"\GPU Engine(*)\Utilization Percentage", r"\LogicalDisk(*)\% Idle Time", r"\LogicalDisk(*)\Disk Read Bytes/sec", r"\LogicalDisk(*)\Disk Write Bytes/sec"]);
        let cards = cards();
        log::info!("видеокарты: {:?}", cards.iter().map(|c| (&c.0.name, c.0.vram >> 20)).collect::<Vec<_>>());
        Counters { q, cards, driver: super::amd::Driver::new(), times: (0, 0) }
    }
}

impl Sensors for Counters {
    fn gpus(&mut self) -> Vec<Gpu> {
        let mut out: Vec<Gpu> = self.cards.iter().map(|c| c.0.clone()).collect();
        for (g, (_, _, luid)) in out.iter_mut().zip(&self.cards) {
            self.driver.fill(g, *luid);
        }
        let Some(q) = self.q.as_ref().filter(|q| q.collect()) else { return out };
        let (mem, load) = (q.read(0, true), q.read(1, false));
        for (g, (_, luid, _)) in out.iter_mut().zip(&self.cards) {
            g.used = mem.iter().filter(|m| m.0.contains(luid)).map(|m| m.1 as u64).max();
            // Каждая строка — один движок карты для одной программы. Складываем программы, берём самый занятый движок.
            let mut by: HashMap<&str, f64> = HashMap::new();
            for (n, v) in load.iter().filter(|l| l.0.contains(luid)) {
                *by.entry(n.find("luid_").map_or(n.as_str(), |i| &n[i..])).or_default() += v;
            }
            g.load = by.into_values().reduce(f64::max).map(|v| v.clamp(0.0, 100.0));
        }
        out
    }
    fn cpu(&mut self) -> Option<f64> {
        use windows::Win32::Foundation::FILETIME;
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe { windows::Win32::System::Threading::GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        let n = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        // время ядра уже включает простой
        let (idle, all) = (n(idle), n(kernel) + n(user));
        let (was_idle, was_all) = std::mem::replace(&mut self.times, (idle, all));
        let gap = all.saturating_sub(was_all);
        Some(if gap == 0 { 0.0 } else { (100.0 - idle.saturating_sub(was_idle) as f64 / gap as f64 * 100.0).clamp(0.0, 100.0) })
    }
    fn disks(&mut self, disks: &mut [Disk]) {
        let Some(q) = &self.q else { return };
        let (idle, read, write) = (q.read(2, false), q.read(3, false), q.read(4, false));
        let of = |v: &[(String, f64)], n: &str| v.iter().find(|x| x.0 == n.to_lowercase()).map(|x| x.1);
        for d in disks {
            d.busy = of(&idle, &d.name).map(|i| (100.0 - i).clamp(0.0, 100.0));
            (d.read, d.write) = (of(&read, &d.name), of(&write, &d.name));
        }
    }
}
