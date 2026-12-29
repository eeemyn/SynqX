//! Betriebssystem-Kleinkram für Linux: Uhr, nur eine Instanz, wach bleiben,
//! Dateien öffnen, Netzwerk (USB-Hotspot des iPhones), Systeminfo.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use airplay::cable::{self, Cable, Device};

/// Monotone Uhr in ns – dieselbe wie in airplay-bridge (CLOCK_MONOTONIC), damit die Ankunftszeiten
/// der Bilder aus der Bridge direkt mit der Zeit in der App verglichen werden können.
pub fn now_ns() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// Läuft SynqX schon? Hält eine Sperre auf `synqx.lock` im Datenordner, solange die App läuft.
/// Zwei Instanzen würden sich um den AirPlay-Empfang streiten.
pub fn already_running(dir: &Path) -> bool {
    use std::os::unix::io::{AsRawFd, IntoRawFd};
    let _ = std::fs::create_dir_all(dir);
    let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("synqx.lock")) else {
        return false;
    };
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return true;
    }
    let _ = f.into_raw_fd(); // bewusst offen lassen: gilt bis zum Beenden
    false
}

/// Standby und Bildschirmschoner verhindern, solange gespiegelt wird.
#[derive(Default)]
pub struct Awake {
    child: Option<Child>,
    on: bool,
}

impl Awake {
    pub fn set(&mut self, on: bool) {
        // gewünschten Zustand merken: Fehlt systemd-inhibit, nicht bei jedem Bild erneut versuchen
        if on == std::mem::replace(&mut self.on, on) {
            return;
        }
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if !on {
            return;
        }
        let mut cmd = Command::new("systemd-inhibit");
        cmd.args(["--what=idle:sleep", "--who=SynqX", "--why=iPhone wird gespiegelt", "--mode=block", "cat"]);
        // `cat` endet von selbst, sobald diese App weg ist (auch nach einem Absturz). Ein „sleep infinity“
        // bliebe dann übrig und hielte den Computer für immer wach.
        self.child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        self.set(false);
    }
}

/// Datei oder Ordner mit dem Standardprogramm öffnen
pub fn open(path: &Path) {
    let _ = Command::new("xdg-open").arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

/// Ordner neben der App, in dem Bridge, Android-Werkzeuge usw. liegen
pub fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default()
}

/// Schreibtisch des Benutzers (für den Fehlerbericht)
pub fn desktop() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    // xdg-user-dir kennt den übersetzten Namen („Schreibtisch“)
    if let Ok(o) = Command::new("xdg-user-dir").arg("DESKTOP").output() {
        let p = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
        if p.is_dir() && p != home {
            return p;
        }
    }
    home.join("Desktop")
}

/// Betriebssystem in einer Zeile (für Protokoll und Fehlerbericht)
pub fn os_version() -> String {
    let pretty = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())))
        .unwrap_or_else(|| "Linux".into());
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    format!("{pretty} (Kernel {}, {}, {session})", kernel.trim(), std::env::consts::ARCH)
}

/// Deutsch als Systemsprache? (LC_ALL / LC_MESSAGES / LANG)
pub fn system_german() -> bool {
    for v in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(l) = std::env::var(v) {
            if !l.is_empty() && l != "C" && l != "POSIX" {
                return l.to_lowercase().starts_with("de");
            }
        }
    }
    false
}

/// Fehlermeldung als Fenster zeigen, auch wenn die App selbst nicht starten konnte
pub fn alert(text: &str) {
    let tries: [(&str, Vec<&str>); 3] = [
        ("zenity", vec!["--error", "--title=SynqX", "--no-wrap", "--text", text]),
        ("kdialog", vec!["--title", "SynqX", "--error", text]),
        ("notify-send", vec!["SynqX", text]),
    ];
    for (prog, args) in tries {
        if Command::new(prog).args(&args).stdin(Stdio::null()).status().is_ok() {
            return;
        }
    }
}

// ---------------------------------------------------------------------------
// Netzwerk: iPhone per USB-Kabel (Persönlicher Hotspot)
// ---------------------------------------------------------------------------

/// IPv4-Adressen je Netzwerkschnittstelle (nur aktive)
fn ipv4_addrs() -> Vec<(String, [u8; 4])> {
    let mut out = vec![];
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return out;
        }
        let mut p = list;
        while !p.is_null() {
            let ifa = &*p;
            if !ifa.ifa_addr.is_null()
                && (*ifa.ifa_addr).sa_family as i32 == libc::AF_INET
                && ifa.ifa_flags & libc::IFF_UP as u32 != 0
            {
                let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                let ip = u32::from_be(sin.sin_addr.s_addr).to_be_bytes();
                let name = std::ffi::CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
                out.push((name, ip));
            }
            p = ifa.ifa_next;
        }
        libc::freeifaddrs(list);
    }
    out
}

/// Schnittstellen mit Apples USB-Netzwerktreiber „ipheth“ (auch ohne Verbindung)
fn usb_interfaces() -> Vec<String> {
    let Ok(rd) = std::fs::read_dir("/sys/class/net") else { return vec![] };
    rd.flatten()
        .filter(|e| {
            std::fs::read_link(e.path().join("device").join("driver"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n == "ipheth"))
                .unwrap_or(false)
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Echte Netzwerkkarte, die weder WLAN noch Bluetooth ist? Mit einer Hotspot-Adresse ist das ein
/// iPhone/iPad am Kabel mit anderem Treiber (gleiche Regel wie bridge/mdnsd/mdnsd.c).
fn is_wired(name: &str) -> bool {
    let p = std::path::Path::new("/sys/class/net").join(name);
    !name.starts_with("bnep") && p.join("device").exists() && !p.join("wireless").exists()
}

/// iPhone oder iPad am USB-Kabel (auch ohne Hotspot)?
fn usb_device() -> Option<Device> {
    let hex = |p: std::path::PathBuf| u16::from_str_radix(std::fs::read_to_string(p).ok()?.trim(), 16).ok();
    std::fs::read_dir("/sys/bus/usb/devices").ok()?.flatten().find_map(|e| {
        (hex(e.path().join("idVendor"))? == cable::APPLE_VID).then_some(())?;
        Device::from_pid(hex(e.path().join("idProduct"))?)
    })
}

/// Zustand der Kabelverbindung
pub fn cable_state() -> Cable {
    let usb = usb_interfaces();
    let ready = ipv4_addrs().iter().any(|(n, ip)| {
        (usb.contains(n) && ip[..2] != [169, 254]) || (cable::is_hotspot_ip(*ip) && is_wired(n))
    });
    if ready {
        return Cable::Ready;
    }
    match usb_device() {
        Some(device) => Cable::Plugged { device, adapter: !usb.is_empty() },
        None => Cable::None,
    }
}

/// Prüft zweimal je Sekunde das USB-Kabel. Bei einer Änderung wird `wake()` aufgerufen.
pub fn watch_usb(usb: Arc<cable::Shared>, wake: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new().name("netz".into()).spawn(move || loop {
        if usb.set(cable_state()) {
            wake();
        }
        std::thread::sleep(Duration::from_millis(500));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uhr_laeuft_vorwaerts() {
        let a = now_ns();
        std::thread::sleep(Duration::from_millis(2));
        assert!(now_ns() > a + 1_000_000);
    }

    #[test]
    fn netzwerk_abfrage_stuerzt_nicht_ab() {
        let _ = cable_state();
        assert!(ipv4_addrs().iter().all(|(n, _)| !n.is_empty()));
    }

    #[test]
    fn nur_eine_instanz() {
        let dir = std::env::temp_dir().join(format!("synqx-test-{}", std::process::id()));
        assert!(!already_running(&dir));
        // gleiche Datei nochmal sperren (anderer Dateideskriptor) → gesperrt
        assert!(already_running(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }
}
