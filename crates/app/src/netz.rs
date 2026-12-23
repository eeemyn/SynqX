//! Prüft, ob das Netzwerk in Windows auf „Öffentlich“ steht.
//!
//! Häufigster Grund, warum das iPhone den PC nicht findet: In öffentlichen Netzwerken blockt
//! Windows die Gerätesuche (mDNS) und die Firewall-Regel des Setups gilt nur für private Netze.

use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use airplay::cable::{self, Cable, Device};
use crate::kabel::{self, Switch, Work};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::NetworkListManager::*;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Com::*;

/// Name des Netzwerks mit Internetzugang, das auf „Öffentlich“ steht (None = alles in Ordnung)
pub type Shared = Arc<Mutex<Option<String>>>;

/// Netzwerke mit Internetzugang, die auf „Öffentlich“ stehen.
/// Virtuelle Adapter (VPN, Hyper-V …) ohne Internet werden ignoriert, die stehen oft auf öffentlich.
pub unsafe fn public_network() -> Option<String> {
    let nlm: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()?;
    let list = nlm.GetNetworks(NLM_ENUM_NETWORK_CONNECTED).ok()?;
    loop {
        let mut one = [None];
        let mut got = 0u32;
        if list.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
            return None;
        }
        let net = one[0].take()?;
        let internet = net
            .GetConnectivity()
            .is_ok_and(|c| c.0 & (NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0) != 0);
        // Netz des iPhones am USB-Kabel: dafür gibt es eine eigene Freigabe, „Privat“ ist nicht nötig
        if internet && only_usb(&net) && usb_firewall_rule() {
            continue;
        }
        if internet && net.GetCategory().is_ok_and(|c| c == NLM_NETWORK_CATEGORY_PUBLIC) {
            let name = net.GetName().map(|n| n.to_string()).unwrap_or_default();
            return Some(if name.is_empty() { "Netzwerk".into() } else { name });
        }
    }
}

/// Läuft dieses Netzwerk nur über das USB-Kabel von iPhone/iPad?
unsafe fn only_usb(net: &INetwork) -> bool {
    let cards = usb_cards().ready;
    let Ok(list) = net.GetNetworkConnections() else { return false };
    let mut any = false;
    loop {
        let mut one = [None];
        let mut got = 0u32;
        if list.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
            return any;
        }
        let Some(id) = one[0].take().and_then(|c| c.GetAdapterId().ok()) else { return false };
        if !cards.contains(&format!("{{{id:?}}}").to_uppercase()) {
            return false;
        }
        any = true;
    }
}

/// Netzwerkkarten von iPhone/iPad am USB-Kabel
#[derive(Default)]
struct UsbCards {
    /// eine Apple-Netzwerkkarte ist vorhanden (auch ohne Verbindung)
    adapter: bool,
    /// Karten mit Adresse vom Persönlichen Hotspot: Kennung „{GUID}“ in Großbuchstaben
    ready: Vec<String>,
}

/// Netzwerkkarten des Persönlichen Hotspots per Kabel suchen („Apple Mobile Device Ethernet“, bei anderem
/// Treiber am Hotspot-Netz erkannt; gleiche Regel wie bridge/mdnsd/mdnsd.c).
/// Hat eine davon eine Adresse, läuft AirPlay über das Kabel (airplay-bridge zieht es dem WLAN vor).
fn usb_cards() -> UsbCards {
    let mut out = UsbCards::default();
    unsafe {
        let mut len: u32 = 16 * 1024;
        for _ in 0..3 {
            // u64 statt u8: die Windows-Struktur muss auf 8 Byte ausgerichtet sein
            let mut buf = vec![0u64; len as usize / 8 + 1];
            let list = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
            let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_INCLUDE_GATEWAYS;
            let r = GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(list), &mut len);
            if r == 111 {
                continue; // ERROR_BUFFER_OVERFLOW: größerer Puffer
            }
            if r != 0 {
                return out;
            }
            let mut a = list as *const IP_ADAPTER_ADDRESSES_LH;
            while !a.is_null() {
                let ad = &*a;
                let desc = ad.Description.to_string().unwrap_or_default();
                let apple = desc.contains("Apple Mobile Device");
                out.adapter |= apple;
                let cable = ad.IfType == IF_TYPE_ETHERNET_CSMACD
                    && !ad.FirstGatewayAddress.is_null()
                    && !["Bluetooth", "Hyper-V", "Virtual", "WSL", "vEthernet"].iter().any(|v| desc.contains(v));
                let ethernet = ad.IfType == IF_TYPE_ETHERNET_CSMACD;
                if ad.OperStatus == IfOperStatusUp && (apple || ethernet) {
                    let mut u = ad.FirstUnicastAddress;
                    while !u.is_null() {
                        let sa = (*u).Address.lpSockaddr;
                        if !sa.is_null() && (*sa).sa_family == AF_INET {
                            let ip = u32::from_be((*(sa as *const SOCKADDR_IN)).sin_addr.S_un.S_addr);
                            // 169.254.x.x ist nur eine Notadresse: der Hotspot hat noch keine vergeben
                            if (apple && ip >> 16 != 0xa9fe) || (cable && cable::is_hotspot_ip(ip.to_be_bytes())) || cable::is_helper_ip(ip.to_be_bytes()) {
                                out.ready.push(ad.AdapterName.to_string().unwrap_or_default().to_uppercase());
                                break;
                            }
                        }
                        u = (*u).Next;
                    }
                }
                a = ad.Next;
            }
            return out;
        }
    }
    out
}

/// iPhone oder iPad am USB-Kabel (auch ohne Hotspot)?
fn usb_device() -> Option<Device> {
    let filter = windows::core::w!("USB");
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    unsafe {
        let mut len = 0u32;
        if CM_Get_Device_ID_List_SizeW(&mut len, filter, flags) != CR_SUCCESS || len == 0 {
            return None;
        }
        // etwas Reserve, falls gerade ein Gerät dazukommt
        let mut buf = vec![0u16; len as usize + 512];
        if CM_Get_Device_ID_ListW(filter, &mut buf, flags) != CR_SUCCESS {
            return None;
        }
        buf.split(|c| *c == 0).filter(|s| !s.is_empty()).find_map(|s| Device::from_windows_id(&String::from_utf16_lossy(s)))
    }
}

/// Zustand der Kabelverbindung
fn cable_state() -> Cable {
    let cards = usb_cards();
    if !cards.ready.is_empty() {
        return Cable::Ready;
    }
    match usb_device() {
        Some(device) if kabel::switch() == Switch::On && kabel::work() != Work::Idle => Cable::Helper { device, failed: kabel::work() == Work::Failed },
        Some(device) => Cable::Plugged { device, adapter: cards.adapter },
        None => Cable::None,
    }
}

/// Windows meldet: Eine Netzwerkkarte hat eine Adresse bekommen oder verloren
static CHANGED: Mutex<bool> = Mutex::new(false);
static CHANGE: Condvar = Condvar::new();

unsafe extern "system" fn on_change(_: *const core::ffi::c_void, _: *const MIB_UNICASTIPADDRESS_ROW, _: MIB_NOTIFICATION_TYPE) {
    *CHANGED.lock().unwrap_or_else(|e| e.into_inner()) = true;
    CHANGE.notify_all();
}

/// Bis zu `max` warten, kürzer, wenn Windows eine Änderung am Netzwerk meldet
fn wait_change(max: Duration) {
    let guard = CHANGED.lock().unwrap_or_else(|e| e.into_inner());
    let (mut guard, _) = CHANGE.wait_timeout_while(guard, max, |c| !*c).unwrap_or_else(|e| e.into_inner());
    *guard = false;
}

/// Prüft im Hintergrund: USB-Kabel jede Sekunde und sofort, wenn Windows eine neue Adresse meldet, „Öffentlich“
/// alle 15 s und wenn sich am Kabel etwas ändert.
/// Bei einer Änderung wird `wake()` aufgerufen.
pub fn watch(shared: Shared, usb: Arc<cable::Shared>, wake: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new().name("netz".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        // bleibt bis zum Ende des Programms angemeldet
        let mut handle = HANDLE::default();
        let _ = NotifyUnicastIpAddressChange(AF_INET, Some(on_change), None, false, &mut handle);
        // letzte Prüfung auf „Öffentlich“ (None = gleich prüfen)
        let mut asked: Option<Instant> = None;
        loop {
            let mut changed = kabel::poll();
            changed |= usb.set(cable_state());
            if changed || asked.is_none_or(|t| t.elapsed() >= Duration::from_secs(15)) {
                // das Kabel sofort melden, die Prüfung danach kann dauern
                if changed {
                    wake();
                }
                asked = Some(Instant::now());
                let now = public_network();
                changed |= match shared.lock() {
                    Ok(mut s) if *s != now => {
                        *s = now;
                        true
                    }
                    _ => false,
                };
            }
            if changed {
                wake();
            }
            wait_change(Duration::from_secs(1));
        }
    });
}

/// Gibt es die Firewall-Freigabe fürs USB-Kabel (gilt auch in „öffentlichen“ Netzen, aber nur für das
/// iPhone/iPad am Kabel)? Ändert sich nur durch das Setup, darum nur einmal prüfen.
fn usb_firewall_rule() -> bool {
    static RULE: OnceLock<bool> = OnceLock::new();
    *RULE.get_or_init(|| rule_exists("SynqX AirPlay USB") == Some(true))
}

/// Gibt es die Firewall-Freigabe des Setups für den AirPlay-Dienst? (None = konnte nicht prüfen)
pub fn firewall_rule() -> Option<bool> {
    rule_exists("SynqX AirPlay")
}

fn rule_exists(name: &str) -> Option<bool> {
    let sys = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    let mut c = std::process::Command::new(sys.join("System32").join("netsh.exe"));
    c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // genau so wie im Setup (Name mit Leerzeichen in Anführungszeichen)
        c.raw_arg(format!(r#"advfirewall firewall show rule name="{name}""#));
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c.status().ok().map(|s| s.success())
}
