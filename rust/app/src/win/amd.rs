//! Датчики видеокарты: температура — у драйвера Windows, как в Strata; мощность, вентилятор и частоты — у драйвера AMD.
//! Нет ответа или он неправдоподобен — значения нет.

use kira_core::monitor::Gpu;
use std::ffi::c_void;
use windows::core::{s, w, PCSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Com::CoTaskMemAlloc;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

/// Функция из библиотеки Windows по имени. F — точная подпись этой функции.
unsafe fn get<F: Copy>(lib: HMODULE, name: PCSTR) -> Option<F> {
    GetProcAddress(lib, name).map(|f| std::mem::transmute_copy(&f))
}

// -- температура: D3DKMT, работает с картой любой марки -------------------------------------------

#[repr(C)]
struct ByLuid {
    low: u32,
    high: i32,
    adapter: u32,
}
#[repr(C)]
struct Info {
    adapter: u32,
    kind: i32,
    data: *mut c_void,
    size: u32,
}
/// D3DKMT_ADAPTER_PERFDATA
#[repr(C)]
#[derive(Default)]
struct Perf {
    index: u32,
    memory: [u64; 5],
    fan_rpm: u32,
    power: u32,
    /// десятые доли градуса
    temperature: u32,
    over: u8,
}
type Call<T> = unsafe extern "system" fn(*mut T) -> i32;

/// Градусы и обороты вентилятора.
fn windows_reading(luid: (i32, u32)) -> (Option<f64>, Option<f64>) {
    unsafe {
        let Ok(gdi) = LoadLibraryExW(w!("gdi32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return (None, None) };
        let (Some(open), Some(query), Some(close)) = (get::<Call<ByLuid>>(gdi, s!("D3DKMTOpenAdapterFromLuid")), get::<Call<Info>>(gdi, s!("D3DKMTQueryAdapterInfo")), get::<Call<u32>>(gdi, s!("D3DKMTCloseAdapter"))) else { return (None, None) };
        let mut a = ByLuid { low: luid.1, high: luid.0, adapter: 0 };
        if open(&mut a) != 0 {
            return (None, None);
        }
        let mut p = Perf::default();
        // 62 — KMTQAITYPE_ADAPTERPERFDATA
        let mut i = Info { adapter: a.adapter, kind: 62, data: &mut p as *mut _ as *mut _, size: std::mem::size_of::<Perf>() as u32 };
        let ok = query(&mut i) == 0;
        close(&mut a.adapter);
        let within = |v: f64, top: f64| (ok && v > 0.0 && v <= top).then_some(v);
        (within(p.temperature as f64 / 10.0, 150.0), within(p.fan_rpm as f64, 20_000.0))
    }
}

// -- драйвер AMD: библиотека ADL ---------------------------------------------------------------

type Ctx = *mut c_void;
#[repr(C)]
#[derive(Clone)]
struct Adapter {
    size: i32,
    index: i32,
    udid: [u8; 256],
    place: [i32; 3],
    vendor: i32,
    name: [u8; 256],
    display: [u8; 256],
    present: i32,
    exist: i32,
    paths: [[u8; 256]; 3],
    os: i32,
}
/// ADLPMLogDataOutput
#[repr(C)]
struct Log {
    size: i32,
    sensors: [[i32; 2]; 256],
}
// Функции ADL — обычные для C. В 64-разрядной Windows разницы нет, а в 32-разрядной ошибка здесь портит стек.
type QueryLog = unsafe extern "C" fn(Ctx, i32, *mut Log) -> i32;

struct Adl {
    ctx: Ctx,
    log: QueryLog,
    /// название карты и её номер у драйвера
    cards: Vec<(String, i32)>,
}
unsafe extern "system" fn memory(n: i32) -> *mut c_void {
    CoTaskMemAlloc(n.max(0) as usize)
}

impl Adl {
    fn new() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryExW(w!("atiadlxx.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let create: unsafe extern "C" fn(unsafe extern "system" fn(i32) -> *mut c_void, i32, *mut Ctx) -> i32 = get(lib, s!("ADL2_Main_Control_Create"))?;
            let count: unsafe extern "C" fn(Ctx, *mut i32) -> i32 = get(lib, s!("ADL2_Adapter_NumberOfAdapters_Get"))?;
            let list: unsafe extern "C" fn(Ctx, *mut Adapter, i32) -> i32 = get(lib, s!("ADL2_Adapter_AdapterInfo_Get"))?;
            let log: QueryLog = get(lib, s!("ADL2_New_QueryPMLogData_Get"))?;
            let (mut ctx, mut n) = (std::ptr::null_mut(), 0);
            if create(memory, 1, &mut ctx) != 0 || count(ctx, &mut n) != 0 || !(1..=256).contains(&n) {
                return None;
            }
            let mut all: Vec<Adapter> = vec![std::mem::zeroed(); n as usize];
            let size = std::mem::size_of::<Adapter>() as i32;
            if list(ctx, all.as_mut_ptr(), size * n) != 0 {
                return None;
            }
            let text = |b: &[u8]| String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or(b"")).trim().to_lowercase();
            Some(Adl { ctx, log, cards: all.iter().map(|a| (text(&a.name), a.index)).collect() })
        }
    }
    fn read(&self, name: &str) -> Option<Box<Log>> {
        let name = name.to_lowercase();
        // Одна карта значится несколько раз — по числу выходов на монитор. Берём первую, что отвечает.
        self.cards.iter().filter(|c| c.0 == name).find_map(|c| {
            let mut l = Box::new(Log { size: std::mem::size_of::<Log>() as i32, sensors: [[0; 2]; 256] });
            (unsafe { (self.log)(self.ctx, c.1, &mut *l) } == 0 && l.sensors.iter().any(|s| s[0] != 0)).then_some(l)
        })
    }
}

/// Поколение PCIe по скорости линии. В каких долях её отдаёт драйвер, зависит от версии.
fn generation(speed: i32) -> Option<u32> {
    match speed {
        2 | 25 | 250 | 2500 => Some(1),
        5 | 50 | 500 | 5000 => Some(2),
        8 | 80 | 800 | 8000 => Some(3),
        16 | 160 | 1600 | 16000 => Some(4),
        32 | 320 | 3200 | 32000 => Some(5),
        _ => None,
    }
}

pub struct Driver {
    adl: Option<Adl>,
    told: bool,
}
// Живёт в одном потоке монитора.
unsafe impl Send for Driver {}

impl Driver {
    pub fn new() -> Self {
        Driver { adl: Adl::new(), told: false }
    }
    pub fn fill(&mut self, g: &mut Gpu, luid: (i32, u32)) {
        (g.temp, g.fan_rpm) = windows_reading(luid);
        let Some(l) = self.adl.as_ref().and_then(|a| a.read(&g.name)) else { return };
        if !self.told {
            // Один раз в журнал: по этой строке видно, что умеет драйвер.
            self.told = true;
            log::info!("датчики AMD: {}", l.sensors.iter().enumerate().filter(|s| s.1[0] != 0).map(|(i, s)| format!("{i}={}", s[1])).collect::<Vec<_>>().join(" "));
        }
        // номера — ADL_PMLOG_* из adl_defines.h
        let of = |i: usize, top: f64| Some(l.sensors[i]).filter(|s| s[0] != 0 && s[1] >= 0 && s[1] as f64 <= top).map(|s| s[1] as f64);
        let warm = |i| of(i, 150.0).filter(|t| *t > 0.0);
        g.temp = warm(8).or(g.temp);
        g.hot = warm(27);
        g.power = of(73, 2000.0).filter(|p| *p > 0.0).or(of(23, 2000.0));
        g.power_max = of(49, 2000.0).filter(|p| *p > 0.0);
        g.fan = of(15, 100.0);
        g.fan_rpm = of(14, 20_000.0).or(g.fan_rpm);
        g.clock = of(1, 10_000.0);
        g.mem_clock = of(2, 10_000.0);
        g.pcie = of(40, 1e5).and_then(|s| generation(s as i32)).zip(of(41, 32.0).filter(|n| *n > 0.0).map(|n| n as u32));
    }
}
