//! Prüft, ob das Netzwerk in Windows auf „Öffentlich“ steht.
//!
//! Häufigster Grund, warum das iPhone den PC nicht findet: In öffentlichen Netzwerken blockt
//! Windows die Gerätesuche (mDNS) und die Firewall-Regel des Setups gilt nur für private Netze.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Networking::NetworkListManager::*;
use windows::Win32::System::Com::*;

/// Name des Netzwerks mit Internetzugang, das auf „Öffentlich“ steht (None = alles in Ordnung)
pub type Shared = Arc<Mutex<Option<String>>>;

/// Netzwerke mit Internetzugang, die auf „Öffentlich“ stehen.
/// Virtuelle Adapter (VPN, Hyper-V …) ohne Internet werden ignoriert, die stehen oft auf öffentlich.
unsafe fn public_network() -> Option<String> {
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
        if internet && net.GetCategory().is_ok_and(|c| c == NLM_NETWORK_CATEGORY_PUBLIC) {
            let name = net.GetName().map(|n| n.to_string()).unwrap_or_default();
            return Some(if name.is_empty() { "Netzwerk".into() } else { name });
        }
    }
}

/// Prüft im Hintergrund alle 15 s; bei einer Änderung wird `wake()` aufgerufen.
pub fn watch(shared: Shared, wake: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new().name("netz".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        loop {
            let now = public_network();
            let changed = match shared.lock() {
                Ok(mut s) if *s != now => {
                    *s = now;
                    true
                }
                _ => false,
            };
            if changed {
                wake();
            }
            std::thread::sleep(Duration::from_secs(15));
        }
    });
}
