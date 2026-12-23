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
    let mut tried: Vec<Tried> = vec![];
    // kabellose Verbindungen, die ADB als „offline“ führt, und seit wann
    let mut offline: Vec<(String, Instant)> = vec![];
    let mut next = Instant::now();
    let mut checked = false;
    while !ctx.stopped() {
        std::thread::sleep(Duration::from_millis(250));
        let pairing = matches!(*lock(&ctx.pairing), Pairing::Waiting { .. });
        let urgent = ctx.urgent.load(Ordering::SeqCst);
        // Solange nichts gespiegelt wird, beim Koppeln und beim Wiederverbinden jede Sekunde, sonst alle 4 s.
        // Das fragt nur den ADB-Dienst auf diesem PC, nicht das WLAN.
        let idle = lock(&ctx.active).is_none() && !ctx.hold.load(Ordering::SeqCst);
        let soon = Instant::now() + Duration::from_secs(1);
        if (pairing || urgent || idle) && next > soon {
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
        offline.retain(|(d, _)| dead.contains(d));
        // beim Verbinden ist „offline“ kurz normal
        let grace = Duration::from_secs(if urgent || pairing { 1 } else { 4 });
        for d in dead {
            match offline.iter().position(|(o, _)| *o == d) {
                None => offline.push((d, Instant::now())),
                Some(i) if offline[i].1.elapsed() >= grace => {
                    offline.remove(i);
                    (ctx.log)(&format!("Android: {d} ist offline, wird abgemeldet"));
                    let _ = adb::host(&format!("host:disconnect:{d}"), Duration::from_secs(3));
                }
                Some(_) => {}
            }
        }

        let services = parse_mdns(&adb::host("host:mdns:services", Duration::from_secs(4)).unwrap_or_default());
        if pairing && pair(&ctx, &services) {
            tried.clear();
            next = Instant::now() + Duration::from_secs(1);
        }
        connect(&ctx, &services, &devices, &mut tried, urgent);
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

/// Versuchte Adresse, wann zuletzt und wie oft schon
type Tried = (String, Instant, u32);

/// Wartezeit nach dem n-ten Versuch (n ab 1): 2, 4, 8, 16, dann 20 s. Ein eigenes Handy, das gerade erst aufwacht,
/// ist so schnell wieder da, ein fremdes wird bald nur noch selten gefragt.
fn again(n: u32, urgent: bool) -> Duration {
    Duration::from_secs((1u64 << n.min(5)).min(if urgent { 3 } else { 20 }))
}

/// Handys verbinden, die ADB im WLAN sieht, die aber noch nicht verbunden sind
fn connect(ctx: &Ctx, services: &[Service], devices: &[(String, String)], tried: &mut Vec<Tried>, urgent: bool) {
    // nicht mehr im WLAN oder verbunden: beim nächsten Mal wieder sofort
    tried.retain(|(a, _, _)| services.iter().any(|(_, _, s)| s == a) && !devices.iter().any(|(d, st)| d == a && st == "device"));
    for (name, kind, addr) in services {
        if !kind.starts_with("_adb-tls-connect") || ctx.stopped() {
            continue;
        }
        let connected = devices.iter().any(|(d, _)| d == addr || d.starts_with(name.as_str()));
        let before = tried.iter().position(|(a, _, _)| a == addr);
        if connected || before.is_some_and(|i| tried[i].1.elapsed() < again(tried[i].2, urgent)) {
            continue;
        }
        if let Ok(text) = adb::host(&format!("host:connect:{addr}"), Duration::from_secs(8)) {
            if text.starts_with("connected") {
                (ctx.log)(&format!("Android kabellos: {}", text.trim()));
            }
        }
        match before {
            Some(i) => tried[i] = (addr.clone(), Instant::now(), tried[i].2 + 1),
            None => tried.push((addr.clone(), Instant::now(), 1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versuche_werden_seltener() {
        let w: Vec<u64> = (1..=6).map(|n| again(n, false).as_secs()).collect();
        assert_eq!(w, [2, 4, 8, 16, 20, 20]);
        assert_eq!(again(9, true).as_secs(), 3);
    }

    #[test]
    fn mdns_liste() {
        let t = "List of discovered mdns services\nadb-R58M1-AbCd\t_adb-tls-connect._tcp\t192.168.2.50:37099\nSynqX-1a2b3c\t_adb-tls-pairing._tcp.\t192.168.2.50:41234\n";
        let m = parse_mdns(t);
        assert_eq!(m.len(), 2);
        assert_eq!(m[1], ("SynqX-1a2b3c".into(), "_adb-tls-pairing._tcp".into(), "192.168.2.50:41234".into()));
    }
}
