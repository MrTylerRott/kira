//! Чтение начала файла модели GGUF: из него видно, сколько памяти ей нужно и какой контекст она держит.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{self, Read};

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Num(f64),
    Str(String),
    Nums(Vec<f64>),
    /// длинные списки (словарь модели) не храним
    Skipped(u64),
}

/// Всё, что нужно для оценки. Размеры в байтах.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub arch: String,
    pub name: String,
    pub params: u64,
    pub layers: u32,
    pub ctx_max: u32,
    /// обычные веса слоёв и выход: читаются на каждый токен
    pub dense: u64,
    /// веса экспертов: на токен читается доля used/count
    pub experts: u64,
    pub expert_count: u32,
    pub expert_used: u32,
    /// таблицы на входе: лежат в ОЗУ или читаются с диска, на скорость почти не влияют
    pub input: u64,
    /// память диалога на один токен контекста
    pub kv: u64,
    /// то же для слоёв со скользящим окном: растёт только до размера окна
    pub kv_window: u64,
    pub window: u32,
    /// постоянная память слоёв без внимания (Mamba, линейное внимание)
    pub state: u64,
    pub vocab: u32,
    pub embd: u32,
    pub splits: u32,
    /// файл из Ollama: движок откроет только исправленную копию
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub foreign: bool,
}

struct In<R> {
    r: R,
    at: u64,
}

impl<R: Read> In<R> {
    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut b = [0; N];
        self.r.read_exact(&mut b)?;
        self.at += N as u64;
        Ok(b)
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }
    fn skip(&mut self, n: u64) -> io::Result<()> {
        if io::copy(&mut self.r.by_ref().take(n), &mut io::sink())? != n {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.at += n;
        Ok(())
    }
    fn str(&mut self) -> io::Result<String> {
        let n = self.u64()?;
        if n > 1 << 24 {
            return Err(bad("слишком длинная строка"));
        }
        let mut b = vec![0; n as usize];
        self.r.read_exact(&mut b)?;
        self.at += n;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }
    fn num(&mut self, t: u32) -> io::Result<f64> {
        Ok(match t {
            0 | 7 => self.bytes::<1>()?[0] as f64,
            1 => self.bytes::<1>()?[0] as i8 as f64,
            2 => u16::from_le_bytes(self.bytes()?) as f64,
            3 => i16::from_le_bytes(self.bytes()?) as f64,
            4 => self.u32()? as f64,
            5 => self.u32()? as i32 as f64,
            6 => f32::from_le_bytes(self.bytes()?) as f64,
            10 => self.u64()? as f64,
            11 => self.u64()? as i64 as f64,
            12 => f64::from_le_bytes(self.bytes()?),
            _ => return Err(bad("неизвестный тип поля")),
        })
    }
    fn val(&mut self, t: u32) -> io::Result<Val> {
        match t {
            8 => Ok(Val::Str(self.str()?)),
            9 => {
                let (inner, n) = (self.u32()?, self.u64()?);
                if inner == 8 {
                    for _ in 0..n {
                        let len = self.u64()?;
                        self.skip(len)?;
                    }
                    Ok(Val::Skipped(n))
                } else if inner == 9 {
                    Err(bad("вложенный список"))
                } else if n > 4096 {
                    let size = match inner { 0 | 1 | 7 => 1, 2 | 3 => 2, 10..=12 => 8, _ => 4 };
                    self.skip(n * size)?;
                    Ok(Val::Skipped(n))
                } else {
                    Ok(Val::Nums((0..n).map(|_| self.num(inner)).collect::<io::Result<_>>()?))
                }
            }
            t => Ok(Val::Num(self.num(t)?)),
        }
    }
}

pub(crate) fn bad(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}

pub struct Header {
    pub meta: HashMap<String, Val>,
    /// имя, число элементов, размер в байтах
    pub tensors: Vec<(String, Vec<u64>, u64)>,
}

/// size — размер всего файла: по нему виден размер последнего блока.
pub fn header(r: impl Read, size: u64) -> io::Result<Header> {
    let mut r = In { r, at: 0 };
    if &r.bytes::<4>()? != b"GGUF" {
        return Err(bad("это не файл GGUF"));
    }
    let version = r.u32()?;
    if !(2..=3).contains(&version) {
        return Err(bad("незнакомая версия GGUF"));
    }
    let (nt, nk) = (r.u64()?, r.u64()?);
    if nt > 200_000 || nk > 100_000 {
        return Err(bad("испорченное начало файла"));
    }
    let mut meta = HashMap::new();
    for _ in 0..nk {
        let k = r.str()?;
        let t = r.u32()?;
        meta.insert(k, r.val(t)?);
    }
    let mut raw = vec![];
    for _ in 0..nt {
        let name = r.str()?;
        let dims: Vec<u64> = (0..r.u32()?.min(8)).map(|_| r.u64()).collect::<io::Result<_>>()?;
        let _kind = r.u32()?;
        raw.push((name, dims, r.u64()?));
    }
    let align = match meta.get("general.alignment") {
        Some(Val::Num(a)) if *a >= 1.0 => *a as u64,
        _ => 32,
    };
    let start = r.at.div_ceil(align) * align;
    let mut order: Vec<u64> = raw.iter().map(|t| t.2).collect();
    order.sort_unstable();
    order.push(size.saturating_sub(start));
    let tensors = raw.into_iter().map(|(n, d, o)| {
        let next = order[order.partition_point(|x| *x <= o).min(order.len() - 1)];
        (n, d, next.saturating_sub(o))
    });
    Ok(Header { tensors: tensors.collect(), meta })
}

impl Header {
    pub fn num(&self, key: &str) -> Option<f64> {
        match self.meta.get(key)? {
            Val::Num(n) => Some(*n),
            Val::Nums(v) => v.iter().copied().reduce(f64::max),
            _ => None,
        }
    }
    fn text(&self, key: &str) -> String {
        match self.meta.get(key) {
            Some(Val::Str(s)) => s.clone(),
            _ => String::new(),
        }
    }
    pub fn arch(&self) -> String {
        self.text("general.architecture")
    }

    /// more — блоки из остальных частей разрезанной модели.
    pub fn profile(&self, more: &[Header]) -> Profile {
        let arch = self.arch();
        let get = |k: &str| self.num(&format!("{arch}.{k}"));
        let per = |k: &str, layer: usize| match self.meta.get(&format!("{arch}.{k}")) {
            Some(Val::Num(n)) => Some(*n),
            Some(Val::Nums(v)) => v.get(layer).copied(),
            _ => None,
        };
        let embd = get("embedding_length").unwrap_or(0.0);
        let mut p = Profile {
            name: self.text("general.name"),
            layers: get("block_count").unwrap_or(0.0) as u32,
            ctx_max: get("context_length").unwrap_or(0.0) as u32,
            expert_count: get("expert_count").unwrap_or(0.0) as u32,
            expert_used: get("expert_used_count").unwrap_or(0.0) as u32,
            window: get("attention.sliding_window").unwrap_or(0.0) as u32,
            embd: embd as u32,
            splits: self.num("split.count").unwrap_or(1.0).max(1.0) as u32,
            vocab: match self.meta.get("tokenizer.ggml.tokens") {
                Some(Val::Skipped(n)) => *n as u32,
                _ => get("vocab_size").unwrap_or(0.0) as u32,
            },
            arch: arch.clone(),
            ..Default::default()
        };
        // Слои предсказания наперёд (MTP) движок без отдельного ключа не грузит.
        let extra = get("nextn_predict_layers").unwrap_or(0.0) as u32;
        let main = p.layers.saturating_sub(extra);
        let mut attn: HashMap<usize, (bool, bool)> = HashMap::new(); // слой -> есть внимание, есть состояние
        let mut tied = true;
        let mut token_embd = 0;
        for (name, dims, size) in std::iter::once(self).chain(more).flat_map(|h| &h.tensors) {
            p.foreign |= crate::repair::foreign(&arch, name);
            if crate::repair::alien(name) {
                continue; // зрение и предсказание внутри файла: в исправленной копии их нет
            }
            let count: u64 = dims.iter().product();
            p.params += count;
            let layer = name.strip_prefix("blk.").and_then(|r| r.split('.').next()).and_then(|n| n.parse::<usize>().ok());
            match layer {
                Some(l) if l as u32 >= main => {}
                Some(l) => {
                    let e = attn.entry(l).or_default();
                    e.0 |= [".attn_k.", ".attn_k_b.", ".attn_kv_a", ".attn_qkv."].iter().any(|k| name.contains(k));
                    e.1 |= name.contains(".ssm_") || name.contains(".shortconv") || name.contains(".time_mix");
                    if name.contains("_exps") { p.experts += size } else { p.dense += size }
                }
                None if name.starts_with("token_embd.") => token_embd = *size,
                None if name.starts_with("per_layer_token_embd") || name.contains("ngram") || name.contains("engram") || name.contains("ple") => p.input += size,
                None => {
                    tied &= !name.starts_with("output.");
                    p.dense += size;
                }
            }
        }
        // Выход, общий со входом, движок держит на видеокарте второй копией.
        p.input += token_embd;
        if tied {
            p.dense += token_embd;
        }
        let heads = get("attention.head_count").unwrap_or(1.0).max(1.0);
        let shared = get("attention.shared_kv_layers").unwrap_or(0.0) as usize;
        for (&l, &(attends, state)) in &attn {
            if state {
                p.state += 2 << 20; // линейные слои помнят диалог целиком в постоянном объёме
            }
            if !attends || state || (shared > 0 && l + shared >= main as usize) {
                continue;
            }
            let sliding = match self.meta.get(&format!("{arch}.attention.sliding_window_pattern")) {
                Some(Val::Nums(v)) => v.get(l).is_some_and(|x| *x != 0.0),
                Some(Val::Num(n)) if *n > 1.0 => !(l + 1).is_multiple_of(*n as usize),
                _ => false,
            };
            let len = |k: &str| {
                let own = if sliding { get(&format!("attention.{k}_length_swa")) } else { None };
                own.or(get(&format!("attention.{k}_length"))).unwrap_or(embd / heads)
            };
            let kv_heads = per("attention.head_count_kv", l).unwrap_or(per("attention.head_count", l).unwrap_or(heads));
            let one = (kv_heads * (len("key") + len("value")) * 2.0) as u64; // f16
            if sliding && p.window > 0 { p.kv_window += one } else { p.kv += one }
        }
        p
    }
}

/// Профиль модели по первому файлу; остальные части разрезанной модели ищутся рядом.
pub fn read(path: &std::path::Path) -> io::Result<(Profile, u64)> {
    let open = |p: &std::path::Path| -> io::Result<(Header, u64)> {
        let f = std::fs::File::open(p)?;
        let size = f.metadata()?.len();
        Ok((header(io::BufReader::with_capacity(1 << 20, f), size)?, size))
    };
    let (first, mut total) = open(path)?;
    let mut more = vec![];
    for p in parts(path).into_iter().skip(1) {
        let (h, n) = open(&p)?;
        total += n;
        more.push(h);
    }
    Ok((first.profile(&more), total))
}

/// «модель-00001-of-00003.gguf» -> все три файла.
pub fn parts(path: &std::path::Path) -> Vec<std::path::PathBuf> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match crate::ru::caps(crate::rx!(r"^(.*)-00001-of-(\d{5})\.gguf$"), &name) {
        Some(m) => {
            let n: u32 = m[2].parse().unwrap_or(1);
            (1..=n).map(|i| path.with_file_name(format!("{}-{i:05}-of-{}.gguf", &m[1], &m[2]))).collect()
        }
        None => vec![path.into()],
    }
}
