//! Файлы моделей из Ollama: внутри, кроме самой модели, лежат зрение и слои предсказания, а часть блоков названа
//! по-своему. llama.cpp такой файл не открывает. Делаем рядом исправленную копию; исходный файл не трогаем.

use crate::gguf::bad;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Блоки, которые обычный движок в файле модели не ждёт.
pub fn alien(name: &str) -> bool {
    ["v.", "mm.", "mtp."].iter().any(|p| name.starts_with(p))
}
/// По этому имени видно файл из Ollama.
pub fn foreign(arch: &str, name: &str) -> bool {
    !["clip", ""].contains(&arch) && (name.starts_with("v.") || name.starts_with("mm.") || name.ends_with(".ssm_dt"))
}

/// Имя исправленной копии. По нему же видно, что она уже сделана.
pub fn copy_of(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}-kira.gguf", path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()))
}

fn size_of(t: u32) -> io::Result<u64> {
    Ok(match t { 0 | 1 | 7 => 1, 2 | 3 => 2, 4..=6 => 4, 10..=12 => 8, _ => return Err(bad("неизвестный тип поля")) })
}

struct Reader(BufReader<File>);
impl Reader {
    fn take(&mut self, n: u64) -> io::Result<Vec<u8>> {
        if n > 1 << 28 {
            return Err(bad("испорченное начало файла"));
        }
        let mut b = vec![0; n as usize];
        self.0.read_exact(&mut b)?;
        Ok(b)
    }
    fn u32(&mut self) -> io::Result<u32> {
        let mut b = [0; 4];
        self.0.read_exact(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    fn u64(&mut self) -> io::Result<u64> {
        let mut b = [0; 8];
        self.0.read_exact(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn name(&mut self) -> io::Result<String> {
        let n = self.u64()?;
        Ok(String::from_utf8_lossy(&self.take(n)?).into_owned())
    }
    /// Значение поля как есть, байтами.
    fn raw(&mut self, t: u32) -> io::Result<Vec<u8>> {
        let mut out = vec![];
        match t {
            8 => {
                let n = self.u64()?;
                out.extend(n.to_le_bytes());
                out.extend(self.take(n)?);
            }
            9 => {
                let (inner, n) = (self.u32()?, self.u64()?);
                out.extend(inner.to_le_bytes());
                out.extend(n.to_le_bytes());
                if inner == 8 {
                    for _ in 0..n {
                        out.extend(self.raw(8)?);
                    }
                } else {
                    out.extend(self.take(n.checked_mul(size_of(inner)?).ok_or_else(|| bad("испорченное начало файла"))?)?);
                }
            }
            t => out.extend(self.take(size_of(t)?)?),
        }
        Ok(out)
    }
}

struct Block {
    name: String,
    dims: Vec<u64>,
    kind: u32,
    from: u64,
    size: u64,
}

fn text(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u64).to_le_bytes());
    out.extend(s.as_bytes());
}

/// Записать исправленную копию. tell — сколько байт готово и сколько всего.
pub fn repair(from: &Path, to: &Path, tell: &dyn Fn(u64, u64), halted: &dyn Fn() -> bool) -> io::Result<()> {
    let file = File::open(from)?;
    let whole = file.metadata()?.len();
    let mut r = Reader(BufReader::with_capacity(1 << 20, file));
    if r.take(4)? != b"GGUF" {
        return Err(bad("это не файл GGUF"));
    }
    let _version = r.u32()?;
    let (nt, nk) = (r.u64()?, r.u64()?);
    if nt > 200_000 || nk > 100_000 {
        return Err(bad("испорченное начало файла"));
    }
    let (mut fields, mut align) = (vec![], 32u64);
    for _ in 0..nk {
        let (key, mut t) = (r.name()?, r.u32()?);
        let mut v = r.raw(t)?;
        if key.contains(".vision.") {
            continue;
        }
        if key == "general.alignment" && v.len() == 4 {
            align = u32::from_le_bytes([v[0], v[1], v[2], v[3]]).max(1) as u64;
        }
        // Движок ждёт четыре части, Ollama пишет три: четвёртая всегда ноль.
        if key.ends_with(".rope.dimension_sections") && t == 9 && v[4..12] == 3u64.to_le_bytes() {
            let one = size_of(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))? as usize;
            v[4..12].copy_from_slice(&4u64.to_le_bytes());
            v.extend(vec![0; one]);
        }
        // Число голов по слоям, где у слоёв без внимания ноль: движку нужно одно число.
        if key.ends_with(".attention.head_count_kv") && t == 9 && [4u32, 5].contains(&u32::from_le_bytes([v[0], v[1], v[2], v[3]])) {
            let each: Vec<u32> = v[12..].chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            let top = each.iter().copied().max().unwrap_or(0);
            if each.contains(&0) && top > 0 && each.iter().all(|n| *n == 0 || *n == top) {
                (t, v) = (4, top.to_le_bytes().to_vec());
            }
        }
        fields.push((key, t, v));
    }
    let mut all = vec![];
    for _ in 0..nt {
        let name = r.name()?;
        let dims = (0..r.u32()?.min(8)).map(|_| r.u64()).collect::<io::Result<Vec<_>>>()?;
        all.push(Block { name, dims, kind: r.u32()?, from: r.u64()?, size: 0 });
    }
    let start = r.0.stream_position()?.div_ceil(align) * align;
    let mut ends: Vec<u64> = all.iter().map(|b| b.from).collect();
    ends.push(whole.saturating_sub(start));
    ends.sort_unstable();
    for b in &mut all {
        b.size = ends[ends.partition_point(|x| *x <= b.from).min(ends.len() - 1)].saturating_sub(b.from);
    }
    all.retain(|b| !alien(&b.name));
    let mut head = b"GGUF".to_vec();
    head.extend(3u32.to_le_bytes());
    head.extend((all.len() as u64).to_le_bytes());
    head.extend((fields.len() as u64).to_le_bytes());
    for (k, t, v) in &fields {
        text(&mut head, k);
        head.extend(t.to_le_bytes());
        head.extend(v);
    }
    let mut at = 0u64;
    for b in &all {
        text(&mut head, &if b.name.ends_with(".ssm_dt") { format!("{}.bias", b.name) } else { b.name.clone() });
        head.extend((b.dims.len() as u32).to_le_bytes());
        b.dims.iter().for_each(|d| head.extend(d.to_le_bytes()));
        head.extend(b.kind.to_le_bytes());
        head.extend(at.to_le_bytes());
        at += b.size.div_ceil(align) * align;
    }
    head.resize((head.len() as u64).div_ceil(align) as usize * align as usize, 0);
    let total = head.len() as u64 + at;
    let tmp = to.with_extension("part");
    let mut write = || -> io::Result<()> {
        let mut out = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
        out.write_all(&head)?;
        let (mut done, mut buf) = (head.len() as u64, vec![0u8; 8 << 20]);
        for b in &all {
            r.0.seek(SeekFrom::Start(start + b.from))?;
            let mut left = b.size;
            while left > 0 {
                if halted() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let n = left.min(buf.len() as u64) as usize;
                r.0.read_exact(&mut buf[..n])?;
                out.write_all(&buf[..n])?;
                left -= n as u64;
                done += n as u64;
                tell(done, total);
            }
            let pad = b.size.div_ceil(align) * align - b.size;
            out.write_all(&vec![0; pad as usize])?;
            done += pad;
        }
        out.into_inner().map_err(|e| e.into_error())?.sync_all()
    };
    let r = write().and_then(|_| std::fs::rename(&tmp, to));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}
