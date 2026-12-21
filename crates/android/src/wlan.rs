//! Kabellos: Handys per QR-Code koppeln und gekoppelte im WLAN von selbst verbinden.
//! Läuft in einem eigenen Thread, damit beides auch während einer laufenden Spiegelung geht
//! (z. B. per Kabel gespiegelt und dabei fürs WLAN gekoppelt).

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use airplay::lang::tr;

use crate::{adb, is_wireless, list_devices, lock, Ctx, Pairing};

pub(crate) fn run(ctx: Arc<Ctx>) {
    // zuletzt versuchte Adressen, damit fremde Handys im WLAN nicht ständig angefragt werden
    let mut tried: Vec<(String, Instant)> = vec![];
    // kabellose Verbindungen, die ADB als „offline“ führt
    let mut offline: Vec<String> = vec![];
    let mut next = Instant::now();
    let mut checked = false;
    while !ctx.stopped() {
        std::thread::sleep(Duration::from_millis(250));
        let pairing = matches!(*lock(&ctx.pairing), Pairing::Waiting { .. });
        let urgent = ctx.urgent.load(Ordering::SeqCst);
        // beim Koppeln und Wiederverbinden jede Sekunde, sonst alle 4 s
        let soon = Instant::now() + Duration::from_secs(1);
        if (pairing || urgent) && next > soon {
            next = soon;
        }
        if Instant::now() < next {
            continue;
        }
        next = Instant::now() + Duration::from_secs(4);
        let Ok(devices) = list_devices() else { continue };
        if !checked {
            checked = true;
            match adb::host("host:mdns:check", Duration::from_secs(3)) {
                Ok(t) => (ctx.log)(&format!("Android: Suche im WLAN: {}", t.trim())),
                Err(e) => (ctx.log)(&format!("Android: Suche im WLAN geht nicht ({e})")),
            }
        }
        // Tote WLAN-Verbindungen abmelden, sonst sagt ADB beim Verbinden nur „already connected“
        let dead: Vec<String> = devices.iter().filter(|(d, st)| is_wireless(d) && st == "offline").map(|(d, _)| d.clone()).collect();
        for d in dead.iter().filter(|d| offline.contains(d)) {
            (ctx.log)(&format!("Android: {d} ist offline, wird abgemeldet"));
            let _ = adb::host(&format!("host:disconnect:{d}"), Duration::from_secs(3));
        }
        offline = dead;

        let services = parse_mdns(&adb::host("host:mdns:services", Duration::from_secs(4)).unwrap_or_default());
        if pairing && pair(&ctx, &services) {
            tried.clear();
            next = Instant::now() + Duration::from_secs(1);
        }
        connect(&ctx, &services, &devices, &mut tried, Duration::from_secs(if urgent { 3 } else { 20 }));
    }
}

/// Ein von ADB per mDNS gefundener Dienst: (Name, Art, Adresse)
type Service = (String, String, String);

fn parse_mdns(text: &str) -> Vec<Service> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 3 && f[1].starts_with("_adb-tls-")).then(|| (f[0].to_string(), f[1].trim_end_matches('.').to_string(), f[2].to_string()))
        })
        .collect()
}

/// Wartet ein Handy mit unserem QR-Code? Dann koppeln. true = frisch gekoppelt
fn pair(ctx: &Ctx, services: &[Service]) -> bool {
    let Pairing::Waiting { qr, until } = lock(&ctx.pairing).clone() else { return false };
    let finish = |new: Pairing| {
        let mut p = lock(&ctx.pairing);
        // inzwischen abgebrochen oder neu gestartet: Ergebnis gehört nicht mehr dazu
        if matches!(&*p, Pairing::Waiting { qr: q, .. } if *q == qr) {
            *p = new;
        }
        drop(p);
        ctx.poke();
    };
    if Instant::now() > until {
        finish(Pairing::Failed(tr("Zeit abgelaufen. Bitte nochmal koppeln.", "Timed out. Please pair again.").into()));
        return false;
    }
    let field = |key: &str| qr.split(key).nth(1).and_then(|r| r.split(';').next()).unwrap_or("").to_string();
    let (name, pass) = (field("S:"), field("P:"));
    let Some((_, _, addr)) = services.iter().find(|(n, t, _)| *n == name && t.starts_with("_adb-tls-pairing")) else { return false };
    (ctx.log)(&format!("Android: koppeln mit {addr}"));
    let ok = match adb::command(&ctx.tools.adb, &["pair", addr, &pass], Duration::from_secs(20)) {
        Ok((ok, text)) => {
            (ctx.log)(&format!("Android: {text}"));
            ok && text.to_lowercase().contains("success")
        }
        Err(e) => {
            (ctx.log)(&format!("Android: Koppeln: {e}"));
            false
        }
    };
    finish(if ok {
        Pairing::Done(tr("Gekoppelt! Das Handy verbindet sich gleich.", "Paired! The phone will connect in a moment.").into())
    } else {
        Pairing::Failed(tr("Koppeln fehlgeschlagen. Bitte nochmal versuchen.", "Pairing failed. Please try again.").into())
    });
    ok
}

/// Handys verbinden, die ADB im WLAN sieht, die aber noch nicht verbunden sind
fn connect(ctx: &Ctx, services: &[Service], devices: &[(String, String)], tried: &mut Vec<(String, Instant)>, again: Duration) {
    tried.retain(|(_, t)| t.elapsed() < again);
    for (name, kind, addr) in services {
        if !kind.starts_with("_adb-tls-connect") || ctx.stopped() {
            continue;
        }
        let connected = devices.iter().any(|(d, _)| d == addr || d.starts_with(name.as_str()));
        if connected || tried.iter().any(|(a, _)| a == addr) {
            continue;
        }
        if let Ok(text) = adb::host(&format!("host:connect:{addr}"), Duration::from_secs(8)) {
            if text.starts_with("connected") {
                (ctx.log)(&format!("Android kabellos: {}", text.trim()));
            }
        }
        tried.push((addr.clone(), Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mdns_liste() {
        let t = "List of discovered mdns services\nadb-R58M1-AbCd\t_adb-tls-connect._tcp\t192.168.2.50:37099\nSynqX-1a2b3c\t_adb-tls-pairing._tcp.\t192.168.2.50:41234\n";
        let m = parse_mdns(t);
        assert_eq!(m.len(), 2);
        assert_eq!(m[1], ("SynqX-1a2b3c".into(), "_adb-tls-pairing._tcp".into(), "192.168.2.50:41234".into()));
    }
}
