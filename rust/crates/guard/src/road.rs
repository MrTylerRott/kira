//! Какой дорогой компьютер выходит в интернет: интерфейс, шлюз, DNS и действующие VPN. Наружу ничего не отправляется.
//!
//! VPN узнаётся по виду интерфейса и по тому, идёт ли через него дорога, а не по запущенным программам. Само наличие такого
//! интерфейса ничего не доказывает, поэтому каждое соединение потом сверяется: с какого адреса оно ушло на самом деле.

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wire {
    Wifi,
    Cable,
    Vpn,
    Mobile,
    #[default]
    Other,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Face {
    /// постоянное имя: eth0, utun4, «Ethernet»
    pub name: String,
    /// как его показывает система
    pub title: String,
    pub kind: Wire,
}
/// Дорога одного вида адресов.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Way {
    /// свой адрес на этой дороге
    pub addr: IpAddr,
    pub face: Face,
    pub gate: Option<IpAddr>,
    /// адрес сетевой карты шлюза: по нему узнаём домашнюю сеть; пусто — неизвестен
    pub mac: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Roads {
    pub v4: Option<Way>,
    pub v6: Option<Way>,
    pub dns: Vec<IpAddr>,
    /// все поднятые VPN, даже если дорога идёт мимо них
    pub vpns: Vec<Face>,
}

/// Диапазон адресов: 10.0.0.0/8, 2001:db8::/32 или один адрес.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cidr {
    base: IpAddr,
    bits: u8,
}
fn wide(ip: IpAddr) -> (u128, u8) {
    match ip {
        IpAddr::V4(a) => (u32::from(a) as u128, 32),
        IpAddr::V6(a) => a.to_ipv4_mapped().map_or((u128::from(a), 128), |a| (u32::from(a) as u128, 32)),
    }
}
impl Cidr {
    pub fn parse(s: &str) -> Option<Cidr> {
        let (a, n) = s.trim().split_once('/').map_or((s.trim(), None), |(a, n)| (a, Some(n)));
        let ip = a.trim_matches(['[', ']']).parse::<IpAddr>().ok()?;
        let most = wide(ip).1;
        let bits = match n { Some(n) => n.parse::<u8>().ok().filter(|n| *n <= most)?, None => most };
        Some(Cidr { base: ip, bits })
    }
    pub fn has(&self, ip: IpAddr) -> bool {
        let ((a, n), (b, m)) = (wide(self.base), wide(ip));
        n == m && (self.bits == 0 || (a ^ b) >> (n - self.bits) == 0)
    }
}
/// В порядок: без ошибок и повторов.
pub fn tidy(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for s in list.iter().map(|s| s.trim().to_string()).filter(|s| Cidr::parse(s).is_some()) {
        if !out.contains(&s) { out.push(s) }
    }
    out
}
pub fn among(list: &[String], ip: IpAddr) -> bool {
    list.iter().filter_map(|s| Cidr::parse(s)).any(|c| c.has(ip))
}

/// Сеть, которой человек доверяет. Подходит, если совпало всё, что в ней указано.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trust {
    /// как её назвал человек
    pub name: String,
    pub kind: Wire,
    /// имя интерфейса; пусто — любой
    pub face: String,
    pub gate: String,
    pub mac: String,
    pub range: String,
}
impl Trust {
    /// Правило, в котором ничего не указано, не подходит никому: иначе оно пустило бы из любой сети.
    pub fn fits(&self, w: &Way) -> bool {
        let given = [&self.face, &self.gate, &self.mac, &self.range].iter().any(|s| !s.is_empty());
        given
            && (self.face.is_empty() || self.face == w.face.name)
            && (self.mac.is_empty() || self.mac.eq_ignore_ascii_case(&w.mac))
            && (self.gate.is_empty() || w.gate.is_some_and(|g| self.gate.parse() == Ok(g)))
            && (self.range.is_empty() || Cidr::parse(&self.range).is_some_and(|c| c.has(w.addr)))
    }
    /// Запомнить нынешнюю сеть: по шлюзу, а у VPN — по интерфейсу.
    pub fn of(w: &Way, name: &str) -> Trust {
        let t = Trust { name: name.into(), kind: w.face.kind, ..Default::default() };
        if w.face.kind == Wire::Vpn || w.mac.is_empty() { Trust { face: w.face.name.clone(), ..t } } else { Trust { gate: w.gate.map(|g| g.to_string()).unwrap_or_default(), mac: w.mac.clone(), ..t } }
    }
}

/// С какого своего адреса компьютер пошёл бы к этому. None — дороги нет. Пакеты не отправляются.
pub fn from(to: IpAddr) -> Option<IpAddr> {
    let s = UdpSocket::bind(if to.is_ipv6() { (IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0) } else { (IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0) }).ok()?;
    s.connect((to, 443)).ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|a| !a.is_unspecified())
}
pub fn half(a: IpAddr) -> Option<[u8; 8]> {
    match a { IpAddr::V6(a) => a.octets()[..8].try_into().ok(), _ => None }
}
/// Один ли это путь: у IPv6 сравниваем сеть, у IPv4 — адрес.
pub fn same(a: IpAddr, b: IpAddr) -> bool {
    a == b || half(a).is_some_and(|h| half(b) == Some(h))
}
/// Известные всем адреса: дорога к ним и есть обычная дорога в интернет.
const FAR: (IpAddr, IpAddr) = (IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111)));

/// Поднятый интерфейс, как его описала система.
pub(crate) struct Card {
    pub face: Face,
    pub addrs: Vec<IpAddr>,
    pub gates: Vec<IpAddr>,
    pub dns: Vec<IpAddr>,
}
/// Адрес, а не служебный fe80:: — такие есть у интерфейсов, которыми никто не пользуется.
fn real(a: &IpAddr) -> bool {
    match a { IpAddr::V4(a) => !a.is_link_local() && !a.is_loopback(), IpAddr::V6(a) => a.segments()[0] & 0xffc0 != 0xfe80 && !a.is_loopback() }
}
pub fn now() -> Roads {
    let (cards, dns) = os::cards();
    let way = |to: IpAddr| {
        let addr = from(to)?;
        let c = cards.iter().find(|c| c.addrs.contains(&addr));
        let gate = c.and_then(|c| c.gates.iter().find(|g| g.is_ipv6() == addr.is_ipv6()).copied());
        let face = c.map(|c| c.face.clone()).unwrap_or_default();
        let mac = gate.filter(|_| face.kind != Wire::Vpn).and_then(|g| os::mac(g, &face.name)).unwrap_or_default();
        Some(Way { addr, face, gate, mac })
    };
    let (v4, v6) = (way(FAR.0), way(FAR.1));
    let dns = if dns.is_empty() {
        let mine = |w: &Option<Way>| w.as_ref().and_then(|w| cards.iter().find(|c| c.addrs.contains(&w.addr))).map(|c| c.dns.clone()).unwrap_or_default();
        let mut d = mine(&v4);
        d.extend(mine(&v6));
        d
    } else { dns };
    let mut once: Vec<IpAddr> = vec![];
    dns.into_iter().for_each(|d| if !once.contains(&d) { once.push(d) });
    let vpns = cards.iter().filter(|c| c.face.kind == Wire::Vpn && c.addrs.iter().any(real)).map(|c| c.face.clone()).collect();
    Roads { v4, v6, dns: once, vpns }
}
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn hex(b: &[u8]) -> Option<String> {
    (b.len() == 6 && b.iter().any(|x| *x != 0)).then(|| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":"))
}

#[cfg(unix)]
fn addresses() -> Vec<(String, IpAddr)> {
    let mut out = vec![];
    unsafe {
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut head) != 0 {
            return out;
        }
        let mut p = head;
        while let Some(i) = p.as_ref() {
            p = i.ifa_next;
            if i.ifa_addr.is_null() || i.ifa_flags & libc::IFF_UP as libc::c_uint == 0 {
                continue;
            }
            let ip = match (*i.ifa_addr).sa_family as i32 {
                libc::AF_INET => IpAddr::V4(Ipv4Addr::from((*(i.ifa_addr as *const libc::sockaddr_in)).sin_addr.s_addr.to_ne_bytes())),
                libc::AF_INET6 => IpAddr::V6(Ipv6Addr::from((*(i.ifa_addr as *const libc::sockaddr_in6)).sin6_addr.s6_addr)),
                _ => continue,
            };
            out.push((std::ffi::CStr::from_ptr(i.ifa_name).to_string_lossy().into_owned(), ip));
        }
        libc::freeifaddrs(head);
    }
    out
}
#[cfg(unix)]
fn group(face: impl Fn(&str) -> Face, gates: impl Fn(&str) -> Vec<IpAddr>) -> Vec<Card> {
    let mut out: Vec<Card> = vec![];
    for (name, ip) in addresses() {
        match out.iter_mut().find(|c| c.face.name == name) {
            Some(c) => c.addrs.push(ip),
            None => out.push(Card { face: face(&name), addrs: vec![ip], gates: gates(&name), dns: vec![] }),
        }
    }
    out
}

#[cfg(target_os = "linux")]
mod os {
    use super::*;
    use std::fs::read_to_string as text;
    fn face(n: &str) -> Face {
        let dir = format!("/sys/class/net/{n}");
        let (has, kind) = (|f: &str| std::path::Path::new(&format!("{dir}/{f}")).exists(), text(format!("{dir}/uevent")).unwrap_or_default());
        let hw = text(format!("{dir}/type")).ok().and_then(|t| t.trim().parse::<u32>().ok()).unwrap_or(0);
        // 512 — PPP, 65534 — без заголовков (tun, wireguard), 768 и 776–778 — туннели ядра.
        let kind = if has("wireless") || has("phy80211") { Wire::Wifi } else if kind.contains("DEVTYPE=wwan") { Wire::Mobile } else if has("tun_flags") || kind.contains("DEVTYPE=wireguard") || matches!(hw, 512 | 65534 | 768 | 776..=778) { Wire::Vpn } else if hw == 1 && has("device") { Wire::Cable } else { Wire::Other };
        Face { name: n.into(), title: n.into(), kind }
    }
    fn gates(n: &str) -> Vec<IpAddr> {
        let four = text("/proc/net/route").unwrap_or_default();
        let six = text("/proc/net/ipv6_route").unwrap_or_default();
        let a = four.lines().filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            (c.len() > 2 && c[0] == n && c[1] == "00000000").then(|| u32::from_str_radix(c[2], 16).ok()).flatten().filter(|g| *g != 0).map(|g| IpAddr::V4(Ipv4Addr::from(g.to_ne_bytes())))
        });
        let b = six.lines().filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            (c.len() > 9 && c[9] == n && c[1] == "00" && c[0].bytes().all(|b| b == b'0')).then(|| u128::from_str_radix(c[4], 16).ok()).flatten().filter(|g| *g != 0).map(|g| IpAddr::V6(Ipv6Addr::from(g)))
        });
        a.chain(b).collect()
    }
    fn servers(path: &str) -> Vec<IpAddr> {
        text(path).unwrap_or_default().lines().filter_map(|l| l.trim().strip_prefix("nameserver")?.split_whitespace().next()?.split('%').next()?.parse().ok()).collect()
    }
    pub fn cards() -> (Vec<Card>, Vec<IpAddr>) {
        let mut dns = servers("/etc/resolv.conf");
        // Посредник systemd-resolved стоит на этом же компьютере; настоящие серверы — в соседнем файле.
        if dns.iter().all(IpAddr::is_loopback) {
            let real = servers("/run/systemd/resolve/resolv.conf");
            if !real.is_empty() { dns = real }
        }
        (group(face, gates), dns)
    }
    pub fn mac(gate: IpAddr, face: &str) -> Option<String> {
        let t = text("/proc/net/arp").ok()?;
        t.lines().skip(1).find_map(|l| { let c: Vec<&str> = l.split_whitespace().collect(); (c.len() > 5 && c[0] == gate.to_string() && c[5] == face && c[3] != "00:00:00:00:00:00").then(|| c[3].to_lowercase()) })
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::*;
    use core_foundation::array::CFArray;
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::CFString;
    use std::sync::Mutex;
    use system_configuration::dynamic_store::{SCDynamicStore, SCDynamicStoreBuilder};
    use system_configuration::network_configuration::{get_interfaces, SCNetworkInterfaceType};

    fn read(s: &SCDynamicStore, key: &str) -> Option<CFDictionary<CFString, CFType>> {
        let d = s.get(key)?.downcast_into::<CFDictionary>()?;
        Some(unsafe { CFDictionary::wrap_under_get_rule(d.as_concrete_TypeRef()) })
    }
    fn word(d: &CFDictionary<CFString, CFType>, key: &str) -> Option<String> {
        d.find(CFString::new(key)).and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string())
    }
    fn words(d: &CFDictionary<CFString, CFType>, key: &str) -> Vec<String> {
        d.find(CFString::new(key)).and_then(|v| v.downcast::<CFArray>()).map(|a| a.iter().filter_map(|p| unsafe { CFType::wrap_under_get_rule(*p) }.downcast::<CFString>().map(|s| s.to_string())).collect()).unwrap_or_default()
    }
    /// Виды интерфейсов система рассказывает не быстро, а меняются они только с новым устройством.
    static SEEN: Mutex<Vec<Face>> = Mutex::new(Vec::new());
    fn face(n: &str) -> Face {
        if ["utun", "ipsec", "ppp", "tun", "tap", "wg"].iter().any(|p| n.strip_prefix(p).is_some_and(|r| r.bytes().all(|b| b.is_ascii_digit()))) {
            return Face { name: n.into(), title: n.into(), kind: Wire::Vpn };
        }
        let mut seen = SEEN.lock().unwrap();
        if let Some(f) = seen.iter().find(|f| f.name == n) {
            return f.clone();
        }
        let found = get_interfaces().iter().find(|i| i.bsd_name().is_some_and(|b| b == n)).map(|i| Face {
            name: n.into(),
            title: i.display_name().map_or_else(|| n.to_string(), |t| t.to_string()),
            kind: match i.interface_type() { Some(SCNetworkInterfaceType::IEEE80211) => Wire::Wifi, Some(SCNetworkInterfaceType::Ethernet) => Wire::Cable, Some(SCNetworkInterfaceType::WWAN) => Wire::Mobile, Some(SCNetworkInterfaceType::PPP | SCNetworkInterfaceType::IPSec | SCNetworkInterfaceType::L2TP) => Wire::Vpn, _ => Wire::Other },
        }).unwrap_or(Face { name: n.into(), title: n.into(), kind: Wire::Other });
        seen.push(found.clone());
        found
    }
    pub fn cards() -> (Vec<Card>, Vec<IpAddr>) {
        let Some(s) = SCDynamicStoreBuilder::new("Kira").build() else { return (group(face, |_| vec![]), vec![]) };
        // Шлюз, который система называет главным, — и чей он.
        let main: Vec<(String, IpAddr)> = ["State:/Network/Global/IPv4", "State:/Network/Global/IPv6"].iter().filter_map(|k| { let d = read(&s, k)?; Some((word(&d, "PrimaryInterface")?, word(&d, "Router")?.split('%').next()?.parse().ok()?)) }).collect();
        let dns = read(&s, "State:/Network/Global/DNS").map(|d| words(&d, "ServerAddresses")).unwrap_or_default();
        (group(face, |n| main.iter().filter(|m| m.0 == n).map(|m| m.1).collect()), dns.iter().filter_map(|a| a.split('%').next()?.parse().ok()).collect())
    }
    /// Таблица соседей: за заголовком в 92 байта идут адрес IPv4 и адрес сетевой карты.
    pub fn mac(gate: IpAddr, _: &str) -> Option<String> {
        const HEAD: usize = 92;
        const NEIGHBOURS: i32 = 0x400; // RTF_LLINFO
        let IpAddr::V4(gate) = gate else { return None };
        let mut name = [libc::CTL_NET, libc::PF_ROUTE, 0, libc::AF_INET, libc::NET_RT_FLAGS, NEIGHBOURS];
        let mut n = 0usize;
        let mut b;
        unsafe {
            if libc::sysctl(name.as_mut_ptr(), 6, std::ptr::null_mut(), &mut n, std::ptr::null_mut(), 0) != 0 { return None }
            n += 4096; // между двумя вопросами таблица могла вырасти
            b = vec![0u8; n];
            if libc::sysctl(name.as_mut_ptr(), 6, b.as_mut_ptr().cast(), &mut n, std::ptr::null_mut(), 0) != 0 { return None }
        }
        b.truncate(n);
        let mut at = 0;
        while let Some(m) = b.get(at..) {
            let len = u16::from_ne_bytes(m.get(..2)?.try_into().ok()?) as usize;
            let (m, ip) = (m.get(..len).filter(|_| len > HEAD)?, m.get(HEAD + 4..HEAD + 8)?);
            if ip == gate.octets() {
                let skip = HEAD + (*m.get(HEAD)? as usize).next_multiple_of(4);
                let d = m.get(skip..)?;
                let from = 8 + *d.get(5)? as usize;
                return hex(d.get(from..from + *d.get(6)? as usize)?);
            }
            at += len;
        }
        None
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, NET_LUID_LH};
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_INET, SOCKET_ADDRESS};

    unsafe fn ip(a: &SOCKET_ADDRESS) -> Option<IpAddr> {
        let p = a.lpSockaddr.as_ref()?;
        match p.sa_family {
            AF_INET => Some(IpAddr::V4(Ipv4Addr::from((*(a.lpSockaddr as *const SOCKADDR_IN)).sin_addr.S_un.S_addr.to_ne_bytes()))),
            AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from((*(a.lpSockaddr as *const SOCKADDR_IN6)).sin6_addr.u.Byte))),
            _ => None,
        }
    }
    unsafe fn addr(a: &SOCKADDR_INET) -> Option<IpAddr> {
        match a.si_family {
            AF_INET => Some(IpAddr::V4(Ipv4Addr::from(a.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()))),
            AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from(a.Ipv6.sin6_addr.u.Byte))),
            _ => None,
        }
    }
    fn kind(a: &IP_ADAPTER_ADDRESSES_LH, about: &str) -> Wire {
        let low = about.to_lowercase();
        match a.IfType {
            71 => Wire::Wifi,
            243 | 244 => Wire::Mobile,
            // Служебные переходники Windows для IPv6 — не VPN.
            _ if ["teredo", "isatap", "6to4", "ip-https"].iter().any(|w| low.contains(w)) => Wire::Other,
            // PPP, туннель и «виртуальный от производителя»: так представляются WireGuard, Wintun, L2TP и IKEv2.
            23 | 53 | 131 => Wire::Vpn,
            6 => {
                let mut row = MIB_IF_ROW2 { InterfaceLuid: a.Luid, ..Default::default() };
                let hard = unsafe { GetIfEntry2(&mut row).is_ok() && row.InterfaceAndOperStatusFlags._bitfield & 1 != 0 };
                // TAP выглядит как обычная сетевая карта, но железа за ней нет. Коммутаторы Hyper-V — тоже, и это не VPN.
                if hard { Wire::Cable } else if ["tap", "tun", "vpn", "wireguard", "zerotier", "tailscale", "fortinet", "anyconnect", "juniper", "globalprotect", "softether"].iter().any(|w| low.contains(w)) { Wire::Vpn } else { Wire::Other }
            }
            _ => Wire::Other,
        }
    }
    pub fn cards() -> (Vec<Card>, Vec<IpAddr>) {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
        let mut n = 32_768u32;
        let mut out = vec![];
        for _ in 0..4 {
            // Кусками по 8 байт: структура требует такого выравнивания.
            let mut b = vec![0u64; n as usize / 8 + 1];
            match unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(b.as_mut_ptr().cast()), &mut n) } {
                0 => {}
                111 => continue, // места мало: сколько нужно, уже записано в n
                _ => break,
            }
            let mut p = b.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            unsafe {
                while let Some(a) = p.as_ref() {
                    p = a.Next;
                    if a.OperStatus != IfOperStatusUp || a.IfType == 24 {
                        continue;
                    }
                    let title = a.FriendlyName.to_string().unwrap_or_default();
                    let about = a.Description.to_string().unwrap_or_default();
                    let mut c = Card { face: Face { name: title.clone(), kind: kind(a, &format!("{title} {about}")), title }, addrs: vec![], gates: vec![], dns: vec![] };
                    let mut u = a.FirstUnicastAddress;
                    while let Some(x) = u.as_ref() { c.addrs.extend(ip(&x.Address)); u = x.Next }
                    let mut u = a.FirstGatewayAddress;
                    while let Some(x) = u.as_ref() { c.gates.extend(ip(&x.Address)); u = x.Next }
                    let mut u = a.FirstDnsServerAddress;
                    while let Some(x) = u.as_ref() { c.dns.extend(ip(&x.Address).filter(|d| !d.to_string().starts_with("fec0:"))); u = x.Next }
                    out.push(c);
                }
            }
            break;
        }
        (out, vec![])
    }
    pub fn mac(gate: IpAddr, face: &str) -> Option<String> {
        let name: Vec<u16> = face.encode_utf16().chain([0]).collect();
        let mut luid = NET_LUID_LH::default();
        let mut table: *mut MIB_IPNET_TABLE2 = std::ptr::null_mut();
        unsafe {
            ConvertInterfaceAliasToLuid(windows::core::PCWSTR(name.as_ptr()), &mut luid).ok().ok()?;
            // Таблица целиком, а не GetIpNetEntry2: ответ тот же, а в Wine, где проверяется окно, той функции нет.
            GetIpNetTable2(if gate.is_ipv4() { AF_INET } else { AF_INET6 }, &mut table).ok().ok()?;
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            let found = rows.iter().find(|r| r.InterfaceLuid.Value == luid.Value && addr(&r.Address) == Some(gate));
            let mac = found.and_then(|r| hex(r.PhysicalAddress.get(..r.PhysicalAddressLength as usize)?));
            FreeMibTable(table as *const _);
            mac
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    #[test]
    fn ranges() {
        let c = |s: &str| Cidr::parse(s).unwrap();
        assert!(c("10.0.0.0/8").has(ip("10.200.1.1")) && !c("10.0.0.0/8").has(ip("11.0.0.1")) && c("0.0.0.0/0").has(ip("8.8.8.8")) && !c("0.0.0.0/0").has(ip("::1")));
        assert!(c("8.8.8.8").has(ip("8.8.8.8")) && !c("8.8.8.8").has(ip("8.8.8.9")) && c("8.8.8.8").has(ip("::ffff:8.8.8.8")));
        assert!(c("2001:db8::/32").has(ip("2001:db8:5::1")) && !c("2001:db8::/32").has(ip("2001:db9::1")) && c("::/0").has(ip("2a00::1")));
        for bad in ["", "10.0.0.0/33", "x", "10.0.0/8", "2001::/129", "10.0.0.1/-1"] { assert!(Cidr::parse(bad).is_none(), "{bad}") }
        assert_eq!(tidy(&["1.1.1.1", "x", " 1.1.1.1 ", "10.0.0.0/8"].map(String::from)), ["1.1.1.1", "10.0.0.0/8"]);
    }
    #[test]
    fn trust_needs_every_given_sign() {
        let home = Way { addr: ip("192.168.1.7"), face: Face { name: "en0".into(), title: "Wi-Fi".into(), kind: Wire::Wifi }, gate: Some(ip("192.168.1.1")), mac: "aa:bb:cc:00:11:22".into() };
        let t = Trust::of(&home, "Дом");
        assert!(t.fits(&home) && t.face.is_empty());
        // Такие же адреса в чужой сети — ещё не дом.
        assert!(!t.fits(&Way { mac: "aa:bb:cc:00:11:23".into(), ..home.clone() }) && !t.fits(&Way { gate: None, ..home.clone() }));
        assert!(!Trust { name: "пусто".into(), ..Default::default() }.fits(&home), "пустое правило не пускает");
        assert!(Trust { range: "192.168.0.0/16".into(), ..Default::default() }.fits(&home));
        assert!(!Trust { range: "чушь".into(), ..Default::default() }.fits(&home));
        let vpn = Way { addr: ip("10.8.0.2"), face: Face { name: "utun4".into(), title: "utun4".into(), kind: Wire::Vpn }, gate: None, mac: String::new() };
        let t = Trust::of(&vpn, "VPN");
        assert!(t.fits(&vpn) && !t.fits(&home));
    }
    #[test]
    fn the_present_road_is_read() {
        let t = std::time::Instant::now();
        let r = now();
        println!("дорога: {:?}, {r:?}", t.elapsed());
        assert_eq!(r.v4.as_ref().map(|w| w.addr), from(FAR.0));
        if let Some(w) = &r.v4 { assert!(!w.face.name.is_empty(), "интерфейс узнан") }
        assert_eq!(now(), r);
        assert!(same(ip("2a00:1:2:3::1"), ip("2a00:1:2:3:ffff::2")) && !same(ip("2a00:1:2:3::1"), ip("2a00:1:2:4::1")) && !same(ip("10.0.0.1"), ip("10.0.0.2")));
        assert_eq!(from(ip("127.0.0.1")), Some(ip("127.0.0.1")));
    }
}
