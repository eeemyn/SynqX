//! iPhone/iPad am USB-Kabel: Zustand und Hinweis für den Warte-Bildschirm.
//!
//! Das Bild kommt nur dann übers Kabel, wenn am Gerät der Persönliche Hotspot an ist (erst dann gibt
//! es ein Netzwerk zwischen Gerät und PC). Hängt nur das Gerät am Kabel, sagt die App, was noch fehlt.
//! Unter Windows 11 geht es auch ohne Hotspot, wenn man das Hilfsprogramm einschaltet (crates/kabel).
//! Gemeinsam für Windows (crates/app/src/netz.rs) und Linux (crates/desktop/src/sys.rs).

use std::sync::atomic::{AtomicU8, Ordering};

use crate::lang::{english, tr};

/// USB-Herstellernummer von Apple
pub const APPLE_VID: u16 = 0x05ac;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    IPhone,
    IPad,
}

impl Device {
    /// Gerät anhand der USB-Produktnummer (None = kein iPhone/iPad, z. B. Apple-Tastatur).
    /// Neuere Geräte melden sich alle als 12A8 (iPhone) bzw. 12AB (iPad).
    pub fn from_pid(pid: u16) -> Option<Self> {
        match pid {
            0x1290 | 0x1292 | 0x1294 | 0x1297 | 0x129c | 0x12a0 | 0x12a8 => Some(Self::IPhone),
            0x129a | 0x129f | 0x12a2..=0x12a6 | 0x12a9 | 0x12ab => Some(Self::IPad),
            _ => None,
        }
    }

    /// Gerät anhand der Windows-Gerätekennung, z. B. `USB\VID_05AC&PID_12AB\0000…`
    pub fn from_windows_id(id: &str) -> Option<Self> {
        let id = id.to_ascii_uppercase();
        let rest = id.strip_prefix(r"USB\VID_05AC&PID_")?;
        Self::from_pid(u16::from_str_radix(rest.get(..4)?, 16).ok()?)
    }
}

/// Zustand der Kabelverbindung
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cable {
    /// kein iPhone/iPad am Kabel
    #[default]
    None,
    /// Gerät am Kabel, aber kein Netzwerk übers Kabel. `adapter`: Apples Netzwerkkarte ist da
    /// (dann fehlt nur der Hotspot, sonst evtl. auch der Treiber)
    Plugged { device: Device, adapter: bool },
    /// Netzwerk übers Kabel steht, das Bild kommt darüber
    Ready,
    /// Kabel ohne Hotspot ist eingeschaltet (nur Windows 11): Die Verbindung wird gerade hergestellt,
    /// `failed`: es hat mehrmals nicht geklappt
    Helper { device: Device, failed: bool },
}

/// Zustand, den der Netz-Thread schreibt und die Oberfläche liest
#[derive(Debug, Default)]
pub struct Shared(AtomicU8);

impl Shared {
    pub fn get(&self) -> Cable {
        match self.0.load(Ordering::Relaxed) {
            0 => Cable::None,
            1 => Cable::Ready,
            n @ 6.. => Cable::Helper { device: if n & 1 == 0 { Device::IPhone } else { Device::IPad }, failed: n >= 8 },
            n => Cable::Plugged { device: if n & 1 == 0 { Device::IPhone } else { Device::IPad }, adapter: n >= 4 },
        }
    }

    /// Neuen Zustand setzen, true = hat sich geändert
    pub fn set(&self, c: Cable) -> bool {
        let n = match c {
            Cable::None => 0,
            Cable::Ready => 1,
            Cable::Plugged { device, adapter } => 2 + (device == Device::IPad) as u8 + 2 * adapter as u8,
            Cable::Helper { device, failed } => 6 + (device == Device::IPad) as u8 + 2 * failed as u8,
        };
        self.0.swap(n, Ordering::Relaxed) != n
    }
}

impl Cable {
    /// Zusatzzeile für den Warte-Bildschirm. `windows`: dort braucht es Apples Treiber
    pub fn hint(self, windows: bool) -> Option<&'static str> {
        let (device, adapter) = match self {
            Cable::Plugged { device, adapter } => (device, adapter),
            Cable::Helper { failed: false, .. } => return Some(tr("Verbindung übers Kabel wird hergestellt …", "Setting up the connection over the cable …")),
            Cable::Helper { failed: true, .. } => {
                return Some(tr("Kabel klappt nicht: entsperren, ab- und wieder anstecken", "Cable failed: unlock the device, unplug and plug in again"))
            }
            _ => return None,
        };
        let driver = windows && !adapter;
        Some(match (device, driver, english()) {
            (Device::IPhone, false, false) => "Übers Kabel: am iPhone „Persönlicher Hotspot“ einschalten",
            (Device::IPhone, false, true) => "Over the cable: turn on Personal Hotspot on the iPhone",
            (Device::IPhone, true, false) => "Übers Kabel: „Persönlicher Hotspot“ an, am PC die App „Apple-Geräte“",
            (Device::IPhone, true, true) => "Over the cable: Personal Hotspot on, “Apple Devices” app on the PC",
            (Device::IPad, _, false) if windows => "Übers Kabel: Einstellungen → Verbindung → „Kabel ohne Hotspot“",
            (Device::IPad, _, true) if windows => "Over the cable: Settings → Connection → “Cable without hotspot”",
            (Device::IPad, _, false) => "Übers Kabel nur mit „Persönlicher Hotspot“ (iPad mit Mobilfunk), sonst WLAN",
            (Device::IPad, _, true) => "Cable needs Personal Hotspot (cellular iPad), otherwise use Wi-Fi",
        })
    }

    /// Kurztext für Protokoll und Fehlerbericht
    pub fn log_text(self) -> &'static str {
        match self {
            Cable::None => "kein iPhone/iPad am USB-Kabel",
            Cable::Ready => "Netzwerk übers USB-Kabel steht",
            Cable::Helper { failed: false, .. } => "Kabel ohne Hotspot: Verbindung wird hergestellt",
            Cable::Helper { failed: true, .. } => "Kabel ohne Hotspot: Verbindung klappt nicht",
            Cable::Plugged { device: Device::IPhone, adapter: true } => "iPhone am USB-Kabel, Persönlicher Hotspot aus",
            Cable::Plugged { device: Device::IPhone, adapter: false } => "iPhone am USB-Kabel, keine Apple-Netzwerkkarte (Hotspot aus oder Treiber fehlt)",
            Cable::Plugged { device: Device::IPad, adapter: true } => "iPad am USB-Kabel, Persönlicher Hotspot aus",
            Cable::Plugged { device: Device::IPad, adapter: false } => "iPad am USB-Kabel, keine Apple-Netzwerkkarte (kein Hotspot oder Treiber fehlt)",
        }
    }
}

/// 172.20.10.0/28: dieses Netz vergibt der Persönliche Hotspot immer (gleiche Regel wie bridge/mdnsd/mdnsd.c)
pub fn is_hotspot_ip(ip: [u8; 4]) -> bool {
    ip[..3] == [172, 20, 10] && ip[3] < 16
}

/// Adresse des PCs am Kabel ohne Hotspot (vergeben von crates/kabel, gleiche Regel wie bridge/mdnsd/mdnsd.c)
pub fn is_helper_ip(ip: [u8; 4]) -> bool {
    ip == [192, 168, 237, 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geraete_erkennen() {
        assert_eq!(Device::from_windows_id(r"USB\VID_05AC&PID_12A8\00008150000A"), Some(Device::IPhone));
        assert_eq!(Device::from_windows_id(r"usb\vid_05ac&pid_12ab&mi_00\6&1"), Some(Device::IPad));
        assert_eq!(Device::from_windows_id(r"USB\VID_05AC&PID_024F\1"), None); // Tastatur
        assert_eq!(Device::from_windows_id(r"USB\VID_18D1&PID_12A8\1"), None);
        assert_eq!(Device::from_windows_id(r"USB\VID_05AC&PID_1"), None);
    }

    #[test]
    fn zustand_hin_und_zurueck() {
        let s = Shared::default();
        assert_eq!(s.get(), Cable::None);
        let mut all = vec![Cable::Ready, Cable::None];
        for device in [Device::IPhone, Device::IPad] {
            for adapter in [false, true] {
                all.push(Cable::Plugged { device, adapter });
                all.push(Cable::Helper { device, failed: adapter });
            }
        }
        for c in all {
            assert!(s.set(c));
            assert!(!s.set(c));
            assert_eq!(s.get(), c);
            assert_eq!(c.hint(true).is_some(), !matches!(c, Cable::None | Cable::Ready));
        }
    }

    #[test]
    fn hotspot_netz() {
        assert!(is_hotspot_ip([172, 20, 10, 2]));
        assert!(!is_hotspot_ip([172, 20, 10, 16]));
        assert!(!is_hotspot_ip([192, 168, 0, 2]));
    }
}
