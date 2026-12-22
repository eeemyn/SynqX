//! synqx-kabel: iPad und iPhone OHNE Persönlichen Hotspot übers USB-Kabel (nur Windows 11).
//!
//! Auf eine Anfrage hin zeigen iPad und iPhone eine zusätzliche USB-Netzwerkkarte (CDC-NCM); macOS nutzt
//! das für die Internetfreigabe. Windows 11 hat den Treiber dafür schon. Dieses Programm schickt die
//! Anfrage (über WinUSB, das ebenfalls zu Windows gehört) und gibt PC und Gerät je eine Adresse. Den Rest
//! macht AirPlay wie im WLAN. Es wird kein fremder Treiber installiert.
//!
//! Es läuft als Windows-Dienst, weil die Umstellung am USB Adminrechte braucht, und nur, wenn man es in
//! SynqX einschaltet (Einstellungen → Verbindung):
//!
//!   synqx-kabel einrichten      Dienst einrichten und starten (Adminrechte)
//!   synqx-kabel aktualisieren   nach einem Update: nur wenn eingerichtet, Dienst erneuern
//!   synqx-kabel entfernen       alles zurücksetzen, Dienst entfernen
//!   synqx-kabel dienst          so startet ihn Windows
//!
//! Ablauf und Registrierungswerte nach https://github.com/0xaander/iphone-usb-reverse-tethering-windows
//! (MIT, Copyright (c) 2026 Baksa) und den Untersuchungen von Synacktiv.

#[cfg_attr(not(windows), allow(dead_code))]
mod dhcp;
#[cfg(windows)]
mod geraet;
#[cfg(windows)]
mod netz;
#[cfg(windows)]
mod reg;
#[cfg(windows)]
mod dienst;

#[cfg(windows)]
fn main() {
    std::process::exit(dienst::start(std::env::args().nth(1).as_deref().unwrap_or("")));
}

#[cfg(not(windows))]
fn main() {
    eprintln!("synqx-kabel gibt es nur für Windows 11");
}
