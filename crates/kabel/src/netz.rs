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
