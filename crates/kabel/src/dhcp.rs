//! Winziger DHCP-Dienst: gibt genau einem Gerät (iPad/iPhone am Kabel) genau eine Adresse.
//! Ohne Router und DNS, damit das Internet am Gerät im WLAN bleibt.

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const COOKIE: [u8; 4] = [99, 130, 83, 99];

/// Antwort auf eine Anfrage (None = geht uns nichts an). `own_mac`: Karte des PCs, der sich nicht
/// selbst eine Adresse geben darf.
pub fn reply(q: &[u8], server: Ipv4Addr, client: Ipv4Addr, own_mac: &[u8]) -> Option<Vec<u8>> {
    if q.len() < 244 || q[0] != 1 || q[236..240] != COOKIE {
        return None;
    }
    if own_mac.len() == 6 && q[28..34] == *own_mac {
        return None;
    }
    let four = |v: &[u8]| <[u8; 4]>::try_from(v).ok().map(Ipv4Addr::from);
    let (mut kind, mut want, mut sid) = (0u8, None, None);
    let mut i = 240;
    while i + 1 < q.len() && q[i] != 255 {
        if q[i] == 0 {
            i += 1;
            continue;
        }
        let n = q[i + 1] as usize;
        let Some(v) = q.get(i + 2..i + 2 + n) else { break };
        match (q[i], n) {
            (53, 1) => kind = v[0],
            (50, 4) => want = four(v),
            (54, 4) => sid = four(v),
            _ => {}
        }
        i += 2 + n;
    }
    // 1 = Discover, 3 = Request; ein Request an einen anderen Server ist nicht für uns
    if (kind != 1 && kind != 3) || sid.is_some_and(|s| s != server) {
        return None;
    }
    let want = want.or_else(|| four(&q[12..16]));
    let nak = kind == 3 && want != Some(client);
    let mut a = vec![0u8; 300];
    a[0] = 2;
    a[1] = q[1];
    a[2] = q[2];
    a[4..8].copy_from_slice(&q[4..8]);
    a[10] = 0x80; // Antwort per Broadcast
    if !nak {
        a[16..20].copy_from_slice(&client.octets());
    }
    a[20..24].copy_from_slice(&server.octets());
    a[28..44].copy_from_slice(&q[28..44]);
    a[236..240].copy_from_slice(&COOKIE);
    let mut p = 240;
    let mut put = |code: u8, v: &[u8]| {
        a[p] = code;
        a[p + 1] = v.len() as u8;
        a[p + 2..p + 2 + v.len()].copy_from_slice(v);
        p += 2 + v.len();
    };
    put(53, &[if kind == 1 { 2 } else if nak { 6 } else { 5 }]);
    put(54, &server.octets());
    if !nak {
        put(51, &3600u32.to_be_bytes());
        put(1, &[255, 255, 255, 248]);
    }
    a[p] = 255;
    Some(a)
}

/// Läuft in einem eigenen Thread, bis er fallen gelassen wird
pub struct Server(Arc<AtomicBool>);

impl Server {
    pub fn start(server: Ipv4Addr, client: Ipv4Addr, own_mac: Vec<u8>, log: fn(&str)) -> std::io::Result<Self> {
        let sock = UdpSocket::bind((server, 67))?;
        sock.set_broadcast(true)?;
        sock.set_read_timeout(Some(Duration::from_millis(500)))?;
        let stop = Arc::new(AtomicBool::new(false));
        let ended = stop.clone();
        std::thread::Builder::new().name("dhcp".into()).spawn(move || {
            let mut buf = [0u8; 1500];
            let mut told = false;
            while !ended.load(Ordering::Relaxed) {
                match sock.recv_from(&mut buf) {
                    Ok((n, _)) => {
                        let Some(a) = reply(&buf[..n], server, client, &own_mac) else { continue };
                        let sent = sock.send_to(&a, (Ipv4Addr::BROADCAST, 68));
                        if a[242] == 5 && !told {
                            told = true;
                            log("Gerät hat seine Adresse bekommen");
                        }
                        if let Err(e) = sent {
                            log(&format!("DHCP-Antwort nicht gesendet: {e}"));
                        }
                    }
                    // Zeitüberschreitung ist normal; bei echten Fehlern (Karte weg) nicht im Kreis rennen
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                    Err(_) => std::thread::sleep(Duration::from_millis(300)),
                }
            }
        })?;
        Ok(Self(stop))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Ipv4Addr = Ipv4Addr::new(192, 168, 237, 1);
    const C: Ipv4Addr = Ipv4Addr::new(192, 168, 237, 2);

    fn frage(kind: u8, extra: &[u8]) -> Vec<u8> {
        let mut q = vec![0u8; 240];
        q[0] = 1;
        q[1] = 1;
        q[2] = 6;
        q[4..8].copy_from_slice(&[1, 2, 3, 4]);
        q[28..34].copy_from_slice(&[2, 0, 0, 0, 0, 9]);
        q[236..240].copy_from_slice(&COOKIE);
        q.extend([53, 1, kind]);
        q.extend(extra);
        q.push(255);
        q.resize(300, 0);
        q
    }

    #[test]
    fn angebot_und_vergabe() {
        let a = reply(&frage(1, &[]), S, C, &[]).unwrap();
        assert_eq!((a[0], a[242]), (2, 2));
        assert_eq!(a[4..8], [1, 2, 3, 4]);
        assert_eq!(a[16..20], C.octets());
        let a = reply(&frage(3, &[50, 4, 192, 168, 237, 2, 54, 4, 192, 168, 237, 1]), S, C, &[]).unwrap();
        assert_eq!(a[242], 5);
        // weder Router (3) noch DNS (6): das Internet bleibt im WLAN
        let mut i = 240;
        while a[i] != 255 {
            assert!(![3, 6].contains(&a[i]));
            i += 2 + a[i + 1] as usize;
        }
    }

    #[test]
    fn falsche_adresse_wird_abgelehnt() {
        let a = reply(&frage(3, &[50, 4, 10, 0, 0, 5]), S, C, &[]).unwrap();
        assert_eq!(a[242], 6);
        assert_eq!(a[16..20], [0; 4]);
    }

    #[test]
    fn fremdes_wird_ignoriert() {
        assert!(reply(&frage(3, &[54, 4, 10, 0, 0, 1]), S, C, &[]).is_none()); // anderer Server
        assert!(reply(&frage(1, &[]), S, C, &[2, 0, 0, 0, 0, 9]).is_none()); // eigene Karte
        assert!(reply(&frage(8, &[]), S, C, &[]).is_none());
        assert!(reply(&[1; 100], S, C, &[]).is_none());
        // abgeschnittene Option darf nicht über das Ende hinaus lesen
        let mut q = frage(1, &[]);
        q.truncate(244);
        q[243] = 50;
        q.push(200);
        assert!(reply(&q, S, C, &[]).is_some());
    }
}
