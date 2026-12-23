//! Netzwerkkarte des Geräts: finden und mit einer festen Adresse versehen

use std::net::Ipv4Addr;

use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::*;

use crate::dienst::{log, system_tool, wait_for};

/// Gleiche Adressen wie in bridge/mdnsd/mdnsd.c und crates/airplay/src/cable.rs
pub const PC: Ipv4Addr = Ipv4Addr::new(192, 168, 237, 1);
pub const DEVICE: Ipv4Addr = Ipv4Addr::new(192, 168, 237, 2);

#[derive(Debug, Clone)]
pub struct Card {
    pub guid: String,
    pub index: u32,
    pub up: bool,
    pub mac: Vec<u8>,
    pub ips: Vec<Ipv4Addr>,
}

pub fn cards() -> Vec<Card> {
    let mut out = Vec::new();
    let mut len: u32 = 16 * 1024;
    for _ in 0..3 {
        // u64: die Windows-Struktur muss auf 8 Byte ausgerichtet sein
        let mut buf = vec![0u64; len as usize / 8 + 1];
        let list = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        unsafe {
            let r = GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(list), &mut len);
            if r == 111 {
                continue; // ERROR_BUFFER_OVERFLOW: größerer Puffer
            }
            if r != 0 {
                return out;
            }
            let mut a = list as *const IP_ADAPTER_ADDRESSES_LH;
            while !a.is_null() {
                let ad = &*a;
                let mut ips = Vec::new();
                let mut u = ad.FirstUnicastAddress;
                while !u.is_null() {
                    let sa = (*u).Address.lpSockaddr;
                    if !sa.is_null() && (*sa).sa_family == AF_INET {
                        ips.push(Ipv4Addr::from(u32::from_be((*(sa as *const SOCKADDR_IN)).sin_addr.S_un.S_addr)));
                    }
                    u = (*u).Next;
                }
                let mac = ad.PhysicalAddress[..(ad.PhysicalAddressLength as usize).min(8)].to_vec();
                out.push(Card {
                    guid: ad.AdapterName.to_string().unwrap_or_default().to_uppercase(),
                    index: ad.Anonymous1.Anonymous.IfIndex,
                    up: ad.OperStatus == IfOperStatusUp,
                    mac,
                    ips,
                });
                a = ad.Next;
            }
        }
        return out;
    }
    out
}

/// Windows prüft eine neue Adresse sonst rund 3 s lang auf Doppelte (drei Anfragen im Sekundentakt) und lässt
/// sie so lange nicht benutzen. Am Kabel gibt es nur PC und Gerät, die Prüfung ist überflüssig.
/// Gilt nur für diese Karte. false = ging (noch) nicht, dann dauert es eben länger.
pub fn skip_address_check(index: u32) -> bool {
    unsafe {
        let mut row = MIB_IPINTERFACE_ROW::default();
        InitializeIpInterfaceEntry(&mut row);
        row.Family = AF_INET;
        row.InterfaceIndex = index;
        if GetIpInterfaceEntry(&mut row).is_err() {
            return false;
        }
        if row.DadTransmits == 0 {
            return true;
        }
        row.SitePrefixLength = 0; // muss bei IPv4 null sein, sonst lehnt Windows ab
        row.DadTransmits = 0;
        SetIpInterfaceEntry(&mut row).is_ok()
    }
}

/// Feste Adresse nur bis zum Abziehen setzen (nichts davon bleibt gespeichert). Kein Gateway, damit das
/// Internet des PCs auf der bisherigen Verbindung bleibt.
pub fn set_address(card: &Card) -> Result<(), String> {
    let here = |ready: bool| cards().iter().any(|c| c.guid == card.guid && (!ready || c.up) && c.ips.contains(&PC));
    if here(true) {
        return Ok(());
    }
    if let Some(other) = cards().into_iter().find(|c| c.guid != card.guid && c.up && c.ips.iter().any(|i| i.octets()[..3] == PC.octets()[..3])) {
        return Err(format!("Das Netz {PC} ist auf diesem PC schon belegt (Karte {})", other.index));
    }
    let idx = card.index.to_string();
    let _ = system_tool("netsh.exe")
        .args(["interface", "ipv4", "set", "address"])
        .arg(format!("name={idx}"))
        .args(["source=static", "address=192.168.237.1", "mask=255.255.255.248", "store=active"])
        .status();
    if !wait_for(6, || here(true)) {
        // zweiter Weg, falls netsh die Karte noch nicht kennt
        unsafe {
            let mut row = MIB_UNICASTIPADDRESS_ROW::default();
            InitializeUnicastIpAddressEntry(&mut row);
            row.InterfaceIndex = card.index;
            row.Address.Ipv4 = SOCKADDR_IN { sin_family: AF_INET, sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from(PC).to_be() } }, ..Default::default() };
            row.OnLinkPrefixLength = 29;
            row.DadState = IpDadStatePreferred;
            let r = CreateUnicastIpAddressEntry(&row);
            if r.is_err() {
                log(&format!("Adresse setzen: Code {}", r.0));
            }
        }
    }
    if wait_for(8, || here(true)) { Ok(()) } else { Err("Windows hat die Adresse für das Kabel nicht übernommen".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;
    use std::time::{Duration, Instant};

    /// Zeit, bis eine neu gesetzte Adresse benutzbar ist. Ändert kurz die Netzwerkkarte dieses PCs (braucht
    /// Adminrechte), darum nur auf GitHub: `cargo test -p kabel -- --ignored adresse_gilt_sofort --nocapture`
    #[test]
    #[ignore]
    fn adresse_gilt_sofort() {
        let card = cards().into_iter().find(|c| c.up && !c.mac.is_empty() && !c.ips.is_empty()).expect("Netzwerkkarte");
        // zusätzliche Adresse direkt über Windows, nicht mit netsh: Das stellte die Karte auf feste Adressen um
        // und der Rechner verlöre sein Netz
        let measure = |ip: &str| unsafe {
            let addr: Ipv4Addr = ip.parse().unwrap();
            let mut a = MIB_UNICASTIPADDRESS_ROW::default();
            InitializeUnicastIpAddressEntry(&mut a);
            a.InterfaceIndex = card.index;
            a.Address.Ipv4 = SOCKADDR_IN { sin_family: AF_INET, sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from(addr).to_be() } }, ..Default::default() };
            a.OnLinkPrefixLength = 29;
            assert!(CreateUnicastIpAddressEntry(&a).is_ok());
            let begin = Instant::now();
            while UdpSocket::bind((addr, 0)).is_err() && begin.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let t = begin.elapsed();
            let _ = DeleteUnicastIpAddressEntry(&a);
            t
        };
        let before = measure("192.168.236.1");
        let mut row = MIB_IPINTERFACE_ROW::default();
        unsafe {
            InitializeIpInterfaceEntry(&mut row);
            row.Family = AF_INET;
            row.InterfaceIndex = card.index;
            assert!(GetIpInterfaceEntry(&mut row).is_ok());
        }
        assert!(skip_address_check(card.index));
        let after = measure("192.168.237.1");
        unsafe {
            row.SitePrefixLength = 0;
            let _ = SetIpInterfaceEntry(&mut row);
        }
        println!("Adresse benutzbar nach {} ms, ohne Prüfung nach {} ms (vorher {} Prüfungen)", before.as_millis(), after.as_millis(), row.DadTransmits);
        assert!(after < Duration::from_millis(500), "{after:?}");
    }
}
