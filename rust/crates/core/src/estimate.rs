//! Поместится ли модель, сколько токенов в секунду ждать и какой контекст ей дать.
//!
//! Основа — замеры llama.cpp Vulkan на настоящих видеокартах (github.com/ggml-org/llama.cpp/discussions/10879):
//! чтобы написать один токен, карта прочитывает все нужные веса, поэтому скорость обратна их объёму. Чем полнее
//! контекст, тем больше читается память диалога. Что не поместилось на карту, читается из ОЗУ в несколько раз медленнее.
//! Это оценка; после первого запуска её заменяет замер на этом компьютере.

use crate::gguf::Profile;
use serde::Serialize;
use serde_json::Value;
use std::sync::LazyLock;

pub const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
/// Llama 2 7B Q4_0, на которой сделаны замеры.
const REF_BYTES: f64 = 3.56 * GIB;
const REF_PARAMS: f64 = 6.74e9;
/// Запас видеопамяти, который движок оставляет Windows и другим программам.
pub const MARGIN: f64 = 1.0 * GIB;
const PCIE: f64 = 12e9;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Hardware {
    pub gpu: String,
    pub vram: f64,
    pub vram_free: f64,
    /// замер эталонной модели на этой карте: чтение запроса и ответ, токенов/с
    pub gpu_read: f64,
    pub gpu_write: f64,
    /// откуда числа о карте: «замер такой же карты», «по похожей карте», «нет данных»
    pub gpu_source: String,
    pub ram: f64,
    pub ram_free: f64,
    /// измеренная скорость ОЗУ, байт/с
    pub ram_speed: f64,
    pub cpu: String,
    pub cores: u32,
}

static CARDS: LazyLock<Vec<(String, f64, f64, &'static str)>> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(include_str!("../data/cards.json")).expect("cards.json");
    let rows = v["cards"].as_array().expect("cards");
    rows.iter().map(|r| (plain(r[0].as_str().unwrap_or("")), r[1].as_f64().unwrap_or(0.0), r[2].as_f64().unwrap_or(0.0), match r[3].as_str() { Some(s) => &*Box::leak(s.to_string().into_boxed_str()), None => "замер такой же карты" })).collect()
});

fn plain(name: &str) -> String {
    let s = name.to_lowercase();
    let s = crate::rx!(r"\(tm\)|\(r\)|nvidia|geforce|amd|radeon|intel|graphics|\(radv.*?\)|\d+\s?gb").replace_all(&s, " ").into_owned();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Замеры для карты: такая же, иначе ближайшая того же ряда.
pub fn card(name: &str) -> Option<(f64, f64, &'static str)> {
    let want = plain(name);
    if want.is_empty() {
        return None;
    }
    if let Some(c) = CARDS.iter().find(|c| c.0 == want) {
        return Some((c.1, c.2, c.3));
    }
    // «RX 6750 XT» -> «RX 6700 XT»: тот же ряд и та же приставка, ближайший номер.
    let split = |s: &str| {
        let m = crate::ru::caps(crate::rx!(r"^(\D*)(\d{3,4})\s*(.*)$"), s)?;
        Some((m[1].trim().to_string(), m[2].parse::<i64>().ok()?, m[3].trim().to_string()))
    };
    let (row, n, tail) = split(&want)?;
    let near = CARDS.iter().filter_map(|c| split(&c.0).map(|s| (s, c)));
    let near = near.filter(|((r, m, _), _)| *r == row && m / 1000 == n / 1000 && (m - n).abs() <= 100);
    let best = near.min_by_key(|((_, m, t), _)| ((m - n).abs(), (*t != tail) as u8))?;
    Some((best.1 .1 * 0.85, best.1 .2 * 0.85, "по похожей карте"))
}

/// На Mac видеокарта и программы делят одну память: занятое программами модели уже не достанется.
pub fn shared(mut hw: Hardware) -> Hardware {
    hw.vram_free = hw.vram_free.min(hw.ram_free);
    hw.ram_free = (hw.ram_free - hw.vram_free).max(0.0);
    hw.ram = (hw.ram - hw.vram).max(0.0);
    hw
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// целиком на видеокарте
    Gpu,
    /// часть на видеокарте, часть в ОЗУ
    Mixed,
    /// видеокарта не нужна или её нет
    Cpu,
    /// не хватает и ОЗУ: недостающее будет читаться с диска
    Disk,
}

#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    pub ctx: u32,
    pub place: Place,
    /// сколько займёт на видеокарте и в ОЗУ, байт
    pub vram: f64,
    pub ram: f64,
    /// из них память диалога
    pub talk: f64,
    /// токенов/с в начале диалога и когда контекст почти полон; 0 — оценить нечем
    pub write: f64,
    pub write_full: f64,
    pub read: f64,
}

/// Память диалога при таком контексте.
pub fn talk_bytes(p: &Profile, ctx: u32) -> f64 {
    let window = (p.window as f64 + 512.0).min(ctx as f64);
    p.kv as f64 * ctx as f64 + p.kv_window as f64 * window + p.state as f64
}

/// Рабочие буферы движка: растут с шириной модели и контекстом. У Qwen3.5-4B при 32К — 111 МиБ на процессоре.
fn buffers(p: &Profile, ctx: u32) -> f64 {
    100.0 * 1024.0 * 1024.0 + p.embd as f64 * 512.0 * 4.0 * 8.0 + ctx as f64 * 1100.0
}

pub fn plan(p: &Profile, hw: &Hardware, ctx: u32) -> Plan {
    let ctx = if p.ctx_max > 0 { ctx.min(p.ctx_max) } else { ctx };
    let (dense, experts) = (p.dense as f64, p.experts as f64);
    let (talk, buf) = (talk_bytes(p, ctx), buffers(p, ctx));
    let room = (hw.vram_free - MARGIN).max(0.0);
    let all = dense + experts + talk + buf;
    // Какая доля обычных весов (вместе с памятью диалога) и экспертов легла на карту.
    let (on_dense, on_experts) = if hw.vram <= 0.0 || room < buf + (dense + talk) * 0.05 {
        (0.0, 0.0)
    } else if all <= room {
        (1.0, 1.0)
    } else if experts > 0.0 && dense + talk + buf <= room {
        (1.0, (room - dense - talk - buf) / experts)
    } else {
        // Движок кладёт на карту целые слои: вместе с их экспертами.
        let share = (room - buf) / (dense + talk + experts);
        (share, if experts > 0.0 { share } else { 0.0 })
    };
    let gpu_used = on_dense > 0.0;
    let vram = if gpu_used { dense * on_dense + experts * on_experts + talk * on_dense + buf } else { 0.0 };
    let weights_ram = dense * (1.0 - on_dense) + experts * (1.0 - on_experts);
    let ram = weights_ram + talk * (1.0 - on_dense) + p.input as f64 + if gpu_used { 0.4 * GIB } else { buf + 0.3 * GIB };
    // Входные таблицы и веса отображаются из файла: их можно дочитывать с диска.
    let must = ram - p.input as f64;
    let place = if must > hw.ram_free.max(hw.ram * 0.5) {
        Place::Disk
    } else if !gpu_used {
        Place::Cpu
    } else if on_dense >= 1.0 && (experts == 0.0 || on_experts >= 1.0) {
        Place::Gpu
    } else {
        Place::Mixed
    };
    let part = if p.expert_count > 0 { p.expert_used.max(1) as f64 / p.expert_count as f64 } else { 1.0 };
    let gpu_bps = hw.gpu_write * REF_BYTES;
    let ram_bps = hw.ram_speed * 0.8;
    let seconds = |fill: f64| -> f64 {
        let read_talk = (p.kv as f64 * fill + p.kv_window as f64 * fill.min(p.window as f64)) * 0.5; // ключи и значения читаются по разу, но не целиком
        let on_gpu = (dense + read_talk) * on_dense + experts * part * on_experts;
        let on_cpu = (dense + read_talk) * (1.0 - on_dense) + experts * part * (1.0 - on_experts);
        if (on_gpu > 0.0 && gpu_bps <= 0.0) || (on_cpu > 0.0 && ram_bps <= 0.0) {
            return f64::INFINITY;
        }
        let gpu = if on_gpu > 0.0 { on_gpu / gpu_bps } else { 0.0 };
        let cpu = if on_cpu > 0.0 { on_cpu / ram_bps } else { 0.0 };
        // Модели с экспертами и мелкие упираются уже не в память, а в запуск каждого слоя.
        gpu + cpu + p.layers as f64 * if gpu_used { 45e-6 } else { 10e-6 }
    };
    let slow = if place == Place::Disk { 0.15 } else { 1.0 };
    let speed = |fill: f64| 1.0 / seconds(fill) * slow;
    let active = (p.params as f64 * (dense + experts * part) / (dense + experts + p.input as f64).max(1.0)).max(1.0);
    let read = if gpu_used && hw.gpu_read > 0.0 {
        1.0 / (active / (hw.gpu_read * REF_PARAMS) * 1.3 + weights_ram / (512.0 * PCIE)) * slow
    } else if hw.ram_speed > 0.0 {
        hw.cores.max(1) as f64 * 9.0 * REF_PARAMS / active * slow
    } else {
        0.0
    };
    Plan { ctx, place, vram, ram, talk, write: speed(0.0), write_full: speed(ctx as f64 * 0.95), read }
}

pub const CONTEXTS: [u32; 8] = [4096, 8192, 16_384, 32_768, 65_536, 131_072, 262_144, 1_048_576];

/// Самый большой контекст, при котором модель остаётся целиком на видеокарте.
pub fn best_context(p: &Profile, hw: &Hardware) -> Option<u32> {
    let top = if p.ctx_max > 0 { p.ctx_max } else { u32::MAX };
    CONTEXTS.iter().copied().filter(|c| *c <= top && plan(p, hw, *c).place == Place::Gpu).max()
}
