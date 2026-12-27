//! Изменения сети: событие системы и отпечаток, по которому видно, изменился ли путь в интернет на самом деле.
//!
//! Событие только будит: системы шлют их десятками и по пустякам. Решает отпечаток — с какого адреса и через какой шлюз
//! компьютер вышел бы в интернет и какой прокси настроен. Он считается без единого отправленного пакета.

use super::road::{self, Roads};
use std::sync::Arc;

/// Прокси из настроек системы.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct System {
    pub proxy: String,
    /// адреса, к которым прокси не нужен
    pub skip: String,
    /// прокси выбирает сценарий (PAC): Кира его не выполняет и об этом говорит
    pub script: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Print {
    pub roads: Roads,
    pub gate: String,
    pub system: System,
}
impl Print {
    /// Сменился ли свой адрес или интерфейс. У IPv6 сравниваем сеть /64: сам адрес система время от времени меняет.
    pub fn moved(&self, was: &Print) -> bool {
        let of = |r: &Roads| (r.v4.as_ref().map(|w| (w.addr, w.face.name.clone())), r.v6.as_ref().map(|w| (road::half(w.addr), w.face.name.clone())));
        of(&self.roads) != of(&was.roads)
    }
    /// Сменился ли VPN: поднялся, пропал или дорога пошла мимо него.
    pub fn vpn(&self) -> bool {
        self.roads.v4.as_ref().or(self.roads.v6.as_ref()).is_some_and(|w| w.face.kind == road::Wire::Vpn)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hint {
    /// что-то произошло: посмотреть
    Look,
    /// сменился путь по умолчанию: сомневаться не в чем
    Gate,
}

pub fn print() -> Print {
    Print { roads: road::now(), gate: os::gate(), system: os::proxy() }
}
/// Слушать события, пока программа работает. Err — система не дала: останется проверка раз в две секунды.
pub fn listen(f: Arc<dyn Fn(Hint) + Send + Sync>) -> Result<(), String> {
    os::listen(f)
}

/// «host:port» или «http=a:1;https=b:2;socks=c:3» — какой из них для HTTPS.
#[cfg_attr(not(windows), allow(dead_code))]
fn pick(list: &str) -> String {
    if !list.contains('=') {
        return list.trim().into();
    }
    let of = |k: &str| list.split([';', ' ']).find_map(|x| x.trim().strip_prefix(k).and_then(|x| x.strip_prefix('=')).map(str::to_string));
    of("https").or_else(|| of("http")).or_else(|| of("socks").map(|s| format!("socks5://{}", s.rsplit("//").next().unwrap_or(&s)))).unwrap_or_default()
}

#[cfg(target_os = "linux")]
mod os {
    use super::*;
    pub fn gate() -> String {
        let t = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
        t.lines().skip(1).filter_map(|l| { let mut c = l.split_whitespace(); let (i, to, g) = (c.next()?, c.next()?, c.next()?); (to == "00000000").then(|| format!("{i} {g}")) }).collect::<Vec<_>>().join(",")
    }
    /// У Linux одной настройки на всех нет: прокси берём из переменных, это делает `upstream`.
    pub fn proxy() -> System {
        System::default()
    }
    pub fn listen(f: Arc<dyn Fn(Hint) + Send + Sync>) -> Result<(), String> {
        let bad = || std::io::Error::last_os_error().to_string();
        unsafe {
            let s = libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE);
            if s < 0 {
                return Err(bad());
            }
            let mut a: libc::sockaddr_nl = std::mem::zeroed();
            a.nl_family = libc::AF_NETLINK as u16;
            a.nl_groups = (libc::RTMGRP_LINK | libc::RTMGRP_IPV4_IFADDR | libc::RTMGRP_IPV4_ROUTE | libc::RTMGRP_IPV6_IFADDR | libc::RTMGRP_IPV6_ROUTE) as u32;
            if libc::bind(s, &a as *const _ as *const libc::sockaddr, std::mem::size_of_val(&a) as u32) != 0 {
                let e = bad();
                libc::close(s);
                return Err(e);
            }
            std::thread::Builder::new().name("guard-net".into()).spawn(move || {
                let mut b = [0u8; 8192];
                loop {
                    match libc::recv(s, b.as_mut_ptr().cast(), b.len(), 0) {
                        n if n > 0 => f(Hint::Look),
                        // Событий пришло больше, чем поместилось: что-то пропустили — тем более смотрим.
                        _ if std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOBUFS) => f(Hint::Look),
                        _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
                        _ => break,
                    }
                }
                libc::close(s);
            }).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::*;
    use core_foundation::array::CFArray;
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use system_configuration::dynamic_store::SCDynamicStoreBuilder;
    /// Смену шлюза macOS присылает событием, отдельно спрашивать незачем.
    pub fn gate() -> String {
        String::new()
    }
    pub fn proxy() -> System {
        let Some(all) = SCDynamicStoreBuilder::new("Kira").build().and_then(|s| s.get_proxies()) else { return System::default() };
        let get = |k: &str| all.find(CFString::new(k)).map(|v| v.clone());
        let on = |k: &str| get(k).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_i64()).is_some_and(|n| n != 0);
        let text = |k: &str| get(k).and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string()).filter(|s| !s.is_empty());
        let port = |k: &str| get(k).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_i64());
        let of = |kind: &str, scheme: &str| if on(&format!("{kind}Enable")) { text(&format!("{kind}Proxy")).map(|h| format!("{scheme}://{h}:{}", port(&format!("{kind}Port")).unwrap_or(if scheme == "http" { 80 } else { 1080 }))) } else { None };
        let skip = get("ExceptionsList").and_then(|v| v.downcast::<CFArray>()).map(|a| a.iter().filter_map(|p| unsafe { CFType::wrap_under_get_rule(*p) }.downcast::<CFString>().map(|s| s.to_string())).collect::<Vec<_>>().join(",")).unwrap_or_default();
        System { proxy: of("HTTPS", "http").or_else(|| of("SOCKS", "socks5")).unwrap_or_default(), skip, script: on("ProxyAutoConfigEnable") }
    }
    /// Сообщение системы о путях: начало rt_msghdr — длина, версия, вид (1–3: добавлен, удалён, изменён), номер интерфейса, флаги.
    fn read(b: &[u8]) -> Option<Hint> {
        let kind = *b.get(3)?;
        let flags = u32::from_ne_bytes(b.get(8..12)?.try_into().ok()?);
        // GATEWAY без HOST, IFSCOPE и WASCLONED — общий путь через шлюз, а не запись о соседе по домашней сети.
        let main = flags & 0x2 != 0 && flags & (0x4 | 0x20000 | 0x1000000) == 0;
        Some(if (1..=3).contains(&kind) && main { Hint::Gate } else { Hint::Look })
    }
    pub fn listen(f: Arc<dyn Fn(Hint) + Send + Sync>) -> Result<(), String> {
        unsafe {
            let s = libc::socket(libc::PF_ROUTE, libc::SOCK_RAW, 0);
            if s < 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            libc::fcntl(s, libc::F_SETFD, libc::FD_CLOEXEC);
            std::thread::Builder::new().name("guard-net".into()).spawn(move || {
                let mut b = [0u8; 4096];
                loop {
                    let n = libc::read(s, b.as_mut_ptr().cast(), b.len());
                    if n > 0 {
                        if let Some(h) = read(&b[..n as usize]) { f(h) }
                    } else if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                        break;
                    }
                }
                libc::close(s);
            }).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{BOOLEAN, HANDLE};
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, IN_ADDR, IN_ADDR_0, SOCKADDR_IN, SOCKADDR_INET};
    use windows::Win32::System::Registry::*;
    static TELL: OnceLock<Arc<dyn Fn(Hint) + Send + Sync>> = OnceLock::new();
    const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");

    pub fn gate() -> String {
        let mut to = SOCKADDR_INET::default();
        to.Ipv4 = SOCKADDR_IN { sin_family: AF_INET, sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes([1, 1, 1, 1]) } }, ..Default::default() };
        let (mut row, mut own) = (MIB_IPFORWARD_ROW2::default(), SOCKADDR_INET::default());
        unsafe {
            if GetBestRoute2(None, 0, None, &to, 0, &mut row, &mut own).is_err() {
                return String::new();
            }
            format!("{} {:08x}", row.InterfaceIndex, row.NextHop.Ipv4.sin_addr.S_un.S_addr)
        }
    }
    fn number(name: PCWSTR) -> u32 {
        let (mut v, mut n) = (0u32, 4u32);
        let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut c_void), Some(&mut n)) }.is_ok();
        if ok { v } else { 0 }
    }
    fn text(name: PCWSTR) -> String {
        let mut b = vec![0u16; 4096];
        let mut n = (b.len() * 2) as u32;
        let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut c_void), Some(&mut n)) }.is_ok();
        if ok { String::from_utf16_lossy(&b[..(n as usize / 2).min(b.len())]).trim_end_matches('\0').to_string() } else { String::new() }
    }
    pub fn proxy() -> System {
        let on = number(w!("ProxyEnable")) != 0;
        System { proxy: if on { pick(&text(w!("ProxyServer"))) } else { String::new() }, skip: if on { text(w!("ProxyOverride")) } else { String::new() }, script: !text(w!("AutoConfigURL")).is_empty() }
    }
    fn tell() {
        if let Some(f) = TELL.get() { f(Hint::Look) }
    }
    unsafe extern "system" fn link(_: *const c_void, _: *const MIB_IPINTERFACE_ROW, _: MIB_NOTIFICATION_TYPE) { tell() }
    unsafe extern "system" fn route(_: *const c_void, _: *const MIB_IPFORWARD_ROW2, _: MIB_NOTIFICATION_TYPE) { tell() }
    unsafe extern "system" fn addr(_: *const c_void, _: *const MIB_UNICASTIPADDRESS_ROW, _: MIB_NOTIFICATION_TYPE) { tell() }
    pub fn listen(f: Arc<dyn Fn(Hint) + Send + Sync>) -> Result<(), String> {
        let _ = TELL.set(f);
        let all = AF_UNSPEC;
        // Снимать подписку незачем: она живёт, пока живёт программа.
        let (mut a, mut b, mut c) = (HANDLE::default(), HANDLE::default(), HANDLE::default());
        unsafe {
            NotifyIpInterfaceChange(all, Some(link), None, BOOLEAN(0), &mut a).ok().map_err(|e| e.to_string())?;
            NotifyRouteChange2(all, Some(route), std::ptr::null(), BOOLEAN(0), &mut b).ok().map_err(|e| e.to_string())?;
            NotifyUnicastIpAddressChange(all, Some(addr), None, BOOLEAN(0), &mut c).ok().map_err(|e| e.to_string())?;
        }
        // Настройки прокси лежат в реестре; о них система сообщает отдельно.
        let _ = std::thread::Builder::new().name("guard-proxy".into()).spawn(|| unsafe {
            let mut k = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, KEY, 0, KEY_NOTIFY, &mut k).is_err() {
                return;
            }
            while RegNotifyChangeKeyValue(k, true, REG_NOTIFY_CHANGE_LAST_SET, HANDLE::default(), false).is_ok() {
                tell();
            }
            let _ = RegCloseKey(k);
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_print_is_quick_and_steady() {
        let a = print();
        let t = std::time::Instant::now();
        for _ in 0..50 {
            assert_eq!(print(), a);
        }
        println!("отпечаток сети: {:?}", t.elapsed() / 50);
        assert!(t.elapsed().as_millis() < 1000);
    }
    #[test]
    fn small_things() {
        assert_eq!((pick("10.0.0.1:80").as_str(), pick("http=a:1;https=b:2").as_str(), pick("socks=c:3").as_str(), pick("ftp=x:1").as_str()), ("10.0.0.1:80", "b:2", "socks5://c:3", ""));
    }
}
