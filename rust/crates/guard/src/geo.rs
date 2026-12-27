//! Страна по IP-адресу, без обращений в интернет. База — DB-IP Lite Country (CC BY 4.0, https://db-ip.com), раз в месяц новая.
//!
//! В программу вложен сжатый вид: начала диапазонов разностями и номер страны. Диапазон длится до начала следующего.

use std::io::{BufRead, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const MAGIC: &[u8; 5] = b"KGEO1";
/// Собрано командой `kira-dev geo`; месяц записан внутри.
const BUILT_IN: &[u8] = include_bytes!("../data/geo.bin");
/// Меньше этого в целой базе не бывает: обрезанный файл прежнюю не заменит.
const LEAST: (usize, usize) = (100_000, 100_000);

pub struct Geo {
    /// какого месяца база: 2026-12
    pub month: String,
    names: Vec<[u8; 2]>,
    v4: (Vec<u32>, Vec<u8>),
    /// старшая половина адреса: мельче /64 страны не делят
    v6: (Vec<u64>, Vec<u8>),
}

fn put(out: &mut Vec<u8>, mut n: u64) {
    while n > 127 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}
fn take(b: &mut &[u8]) -> Option<u64> {
    let (mut n, mut at) = (0u64, 0);
    loop {
        let (x, rest) = b.split_first()?;
        *b = rest;
        n |= ((*x & 127) as u64).checked_shl(at)?;
        if *x < 128 {
            return Some(n);
        }
        at += 7;
    }
}
fn cut<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    if b.len() < n {
        return None;
    }
    let (a, rest) = b.split_at(n);
    *b = rest;
    Some(a)
}

/// Скачать базу за этот месяц и привести к своему виду.
pub fn download(month: &str) -> Result<Vec<u8>, String> {
    let url = format!("https://download.db-ip.com/free/dbip-country-lite-{month}.csv.gz");
    let b = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(120));
    // Служебное обращение — тоже через дверь: в локальном режиме его не будет.
    let b = match super::way("geo") { Some(w) => b.proxy(reqwest::Proxy::all(w).map_err(|e| e.to_string())?), None => b };
    let r = b.build().map_err(|e| e.to_string())?.get(url).send().map_err(|_| "нет связи с db-ip.com")?;
    if !r.status().is_success() {
        return Err(format!("db-ip.com ответил {}", r.status().as_u16()));
    }
    // Настоящая — 5 МБ, распакованная — 25: больше 200 не читаем.
    pack(std::io::BufReader::new(flate2::read::GzDecoder::new(r).take(200 << 20)), month)
}

/// Из таблицы поставщика «начало,конец,страна» — в свой вид.
pub fn pack(csv: impl BufRead, month: &str) -> Result<Vec<u8>, String> {
    let mut names: Vec<[u8; 2]> = vec![*b"ZZ"];
    let (mut v4, mut v6): (Vec<(u64, u8)>, Vec<(u64, u8)>) = Default::default();
    // Конец прошлого диапазона: дыра между диапазонами — неизвестная страна, а не соседняя.
    let mut next = [0u128; 2];
    for line in csv.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let mut p = line.trim().split(',').map(|x| x.trim_matches('"'));
        let (Some(a), Some(b), Some(c)) = (p.next(), p.next(), p.next()) else { continue };
        let (Ok(a), Ok(b), Ok(c)) = (a.parse::<IpAddr>(), b.parse::<IpAddr>(), <[u8; 2]>::try_from(c.as_bytes())) else { return Err(format!("непонятная строка базы: {}", line.chars().take(60).collect::<String>())) };
        let (six, a, b) = match (a, b) {
            (IpAddr::V4(a), IpAddr::V4(b)) => (0, u32::from(a) as u128, u32::from(b) as u128),
            (IpAddr::V6(a), IpAddr::V6(b)) => (1, u128::from(a) >> 64, u128::from(b) >> 64),
            _ => return Err("начало и конец диапазона разного вида".into()),
        };
        let at = names.iter().position(|n| *n == c).unwrap_or_else(|| {
            names.push(c);
            names.len() - 1
        });
        let at = u8::try_from(at).map_err(|_| "в базе слишком много стран")?;
        let list = if six == 1 { &mut v6 } else { &mut v4 };
        if a < next[six] {
            continue; // уже описан: у IPv6 это соседи мельче /64
        }
        if a > next[six] {
            list.push((next[six] as u64, 0));
        }
        list.push((a as u64, at));
        next[six] = b + 1;
    }
    for (six, list) in [&mut v4, &mut v6].into_iter().enumerate() {
        if next[six] <= [u32::MAX as u128, u64::MAX as u128][six] {
            list.push((next[six] as u64, 0));
        }
        list.dedup_by(|b, a| a.1 == b.1);
    }
    let mut raw = month.as_bytes().to_vec();
    raw.resize(7, b' ');
    raw.push(names.len() as u8);
    names.iter().for_each(|n| raw.extend(n));
    for list in [&v4, &v6] {
        put(&mut raw, list.len() as u64);
        let mut was = 0;
        for (a, _) in list {
            put(&mut raw, a - was);
            was = *a;
        }
        raw.extend(list.iter().map(|x| x.1));
    }
    let mut z = flate2::write::GzEncoder::new(MAGIC.to_vec(), flate2::Compression::best());
    z.write_all(&raw).and_then(|_| z.finish()).map_err(|e| e.to_string())
}

impl Geo {
    pub fn built_in() -> Self {
        Geo::read(BUILT_IN).expect("вложенная база стран")
    }
    pub fn read(b: &[u8]) -> Result<Self, String> {
        let bad = || "база стран повреждена".to_string();
        let mut raw = vec![];
        // Предел — от подложенного файла, который распаковывался бы без конца.
        flate2::read::GzDecoder::new(b.strip_prefix(MAGIC).ok_or_else(bad)?).take(64 << 20).read_to_end(&mut raw).map_err(|_| bad())?;
        let mut b = raw.as_slice();
        let month = String::from_utf8_lossy(cut(&mut b, 7).ok_or_else(bad)?).trim().to_string();
        let n = cut(&mut b, 1).ok_or_else(bad)?[0] as usize;
        let names: Vec<[u8; 2]> = cut(&mut b, n * 2).ok_or_else(bad)?.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
        let mut list = || -> Option<(Vec<u64>, Vec<u8>)> {
            let n = take(&mut b)? as usize;
            let (mut at, mut starts) = (0u64, Vec::with_capacity(n.min(1 << 21)));
            for _ in 0..n {
                at = at.checked_add(take(&mut b)?)?;
                starts.push(at);
            }
            let who = cut(&mut b, n)?.to_vec();
            who.iter().all(|w| (*w as usize) < names.len()).then_some((starts, who))
        };
        let (a, z) = (list().ok_or_else(bad)?, list().ok_or_else(bad)?);
        let v4 = a.0.into_iter().map(u32::try_from).collect::<Result<_, _>>().map_err(|_| bad())?;
        Ok(Geo { month, names, v4: (v4, a.1), v6: z })
    }
    /// Скачанная база годится взамен прежней: целая и не старше.
    pub fn better(&self, than: &Geo) -> bool {
        self.v4.0.len() >= LEAST.0 && self.v6.0.len() >= LEAST.1 && self.month >= than.month
    }
    /// Код страны по ISO 3166-1; None — адрес домашней сети или страна неизвестна.
    pub fn country(&self, ip: IpAddr) -> Option<String> {
        fn find<T: Ord>(l: &(Vec<T>, Vec<u8>), x: T) -> Option<u8> {
            l.0.partition_point(|s| *s <= x).checked_sub(1).map(|i| l.1[i])
        }
        let ip = plain(ip);
        if !public(ip) {
            return None;
        }
        let at = match ip {
            IpAddr::V4(a) => find(&self.v4, u32::from(a)),
            IpAddr::V6(a) => find(&self.v6, (u128::from(a) >> 64) as u64),
        }?;
        Some(self.names[at as usize]).filter(|n| n != b"ZZ").map(|n| String::from_utf8_lossy(&n).into_owned())
    }
}

/// ::ffff:1.2.3.4 — это 1.2.3.4.
fn plain(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(a) => a.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        _ => ip,
    }
}
/// Адрес, под которым компьютер видно в интернете, а не домашний.
pub fn public(ip: IpAddr) -> bool {
    match plain(ip) {
        IpAddr::V4(a) => {
            let [x, y, ..] = a.octets();
            !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_multicast() || a.is_documentation() || x == 0 || x >= 240 || (x == 100 && (64..128).contains(&y)) || a == Ipv4Addr::BROADCAST)
        }
        // Настоящие адреса IPv6 сейчас раздают только из 2000::/3.
        IpAddr::V6(a) => a.segments()[0] >> 13 == 1 && !(a.segments()[0] == 0x2001 && a.segments()[1] == 0xdb8) && a != Ipv6Addr::UNSPECIFIED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    #[test]
    fn small_table_with_holes() {
        let csv = "0.0.0.0,0.255.255.255,ZZ\n1.0.0.0,1.0.0.255,AU\n1.0.1.0,1.0.3.255,RU\n9.0.0.0,9.0.0.255,RU\n2a00::,2a00:0:ffff:ffff:ffff:ffff:ffff:ffff,DE\n2a00:1::,2a00:1:ffff:ffff:ffff:ffff:ffff:ffff,RU\n";
        let g = Geo::read(&pack(csv.as_bytes(), "2026-12").unwrap()).unwrap();
        assert_eq!(g.month, "2026-12");
        for (a, want) in [("1.0.0.0", Some("AU")), ("1.0.0.255", Some("AU")), ("1.0.1.0", Some("RU")), ("1.0.3.255", Some("RU")), ("1.0.4.0", None), ("8.8.8.8", None), ("9.0.0.7", Some("RU")), ("9.0.1.0", None), ("2a00::5", Some("DE")), ("2a00:1::5", Some("RU")), ("2a00:2::5", None), ("::ffff:1.0.0.9", Some("AU"))] {
            assert_eq!(g.country(ip(a)).as_deref(), want, "{a}");
        }
        assert!(!g.better(&g), "огрызок базы прежнюю не заменит");
    }
    #[test]
    fn the_real_base_is_whole_and_fast() {
        let g = Geo::built_in();
        assert!(g.better(&g) && g.month.len() == 7, "{} {} {}", g.month, g.v4.0.len(), g.v6.0.len());
        // Известные адреса крупных сетей: Яндекс, Hetzner, Cloudflare Китая нет — берём China Telecom.
        for (a, want) in [("77.88.8.8", "RU"), ("88.198.0.1", "DE"), ("114.114.114.114", "CN"), ("2a02:6b8::feed:ff", "RU"), ("2a01:4f8::1", "DE")] {
            assert_eq!(g.country(ip(a)).as_deref(), Some(want), "{a}");
        }
        for a in ["192.168.1.5", "10.0.0.1", "127.0.0.1", "100.64.0.1", "169.254.3.3", "fe80::1", "fd00::1", "::1", "0.0.0.0"] {
            assert_eq!(g.country(ip(a)), None, "{a}");
        }
        let t = std::time::Instant::now();
        for i in 0..1000u32 {
            let _ = g.country(IpAddr::V4(Ipv4Addr::from(i.wrapping_mul(4_294_967))));
        }
        assert!(t.elapsed().as_millis() < 200, "тысяча поисков: {:?}", t.elapsed());
    }
    #[test]
    fn broken_files_are_refused() {
        let good = pack("1.0.0.0,1.0.0.255,AU\n".as_bytes(), "2026-12").unwrap();
        for b in [&b""[..], b"KGEO1", b"<html>", &good[..good.len() / 2]] {
            assert!(Geo::read(b).is_err());
        }
        assert!(pack("<html>,x,y\n".as_bytes(), "2026-12").is_err());
    }
}
