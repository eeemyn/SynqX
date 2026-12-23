//! Kleiner ADB-Client: spricht direkt mit dem ADB-Dienst auf diesem PC (Port 5037).
//!
//! Früher startete die App für jeden Schritt ein eigenes `adb.exe`. Das dauerte, und blieb eines hängen
//! (WLAN weg, Handy schläft), hing die ganze Android-Verbindung. Hier hat jeder Schritt eine Höchstzeit.
//! `adb.exe` selbst wird nur noch zum Starten/Beenden des Dienstes und zum Koppeln gebraucht.
//! Protokoll: „SERVICES.TXT“, „OVERVIEW.TXT“ und „SYNC.TXT“ im ADB-Quelltext.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// Adresse des ADB-Dienstes (anderer Port über dieselbe Umgebungsvariable wie bei `adb.exe`)
fn server_addr() -> SocketAddr {
    let port = std::env::var("ANDROID_ADB_SERVER_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5037);
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// Anfrage mit vorangestellter Länge schicken und die Bestätigung abwarten
fn request(s: &mut TcpStream, req: &str) -> io::Result<()> {
    s.write_all(format!("{:04x}{req}", req.len()).as_bytes())?;
    status(s)
}

fn status(s: &mut TcpStream) -> io::Result<()> {
    let mut st = [0u8; 4];
    s.read_exact(&mut st)?;
    match &st {
        b"OKAY" => Ok(()),
        b"FAIL" => {
            let msg = block(s).unwrap_or_default();
            Err(io::Error::other(if msg.is_empty() { "ADB lehnt ab".into() } else { msg }))
        }
        _ => Err(io::Error::other("unerwartete Antwort von ADB")),
    }
}

/// Text mit vorangestellter Länge (4 Hex-Ziffern)
fn block(s: &mut TcpStream) -> io::Result<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len)?;
    let n = std::str::from_utf8(&len)
        .ok()
        .and_then(|t| usize::from_str_radix(t, 16).ok())
        .ok_or_else(|| io::Error::other("unerwartete Antwort von ADB"))?;
    let mut body = vec![0u8; n];
    s.read_exact(&mut body)?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

fn open(timeout: Duration) -> io::Result<TcpStream> {
    let s = TcpStream::connect_timeout(&server_addr(), Duration::from_secs(1))?;
    s.set_read_timeout(Some(timeout))?;
    s.set_write_timeout(Some(timeout))?;
    let _ = s.set_nodelay(true);
    Ok(s)
}

/// Anfrage an den Dienst selbst, Antwort ist ein Text (z. B. `host:devices`)
pub fn host(req: &str, timeout: Duration) -> io::Result<String> {
    let mut s = open(timeout)?;
    request(&mut s, req)?;
    block(&mut s)
}

/// Meldet sofort, wenn ein Handy an- oder abgesteckt oder freigegeben wird (`host:track-devices`), statt in
/// festem Takt nachzufragen. Geht das nicht, wird einfach die ganze Zeit gewartet.
#[derive(Default)]
pub struct Tracker {
    s: Option<TcpStream>,
    /// nächster Versuch, die Meldungen (wieder) zu abonnieren
    retry: Option<Instant>,
}

impl Tracker {
    /// Bis zu `max` warten, kürzer bei einer Änderung
    pub fn wait(&mut self, max: Duration) {
        let end = Instant::now() + max;
        if self.s.is_none() && self.retry.is_none_or(|t| Instant::now() >= t) {
            self.retry = Some(Instant::now() + Duration::from_secs(5));
            self.s = open(Duration::from_secs(2)).ok().and_then(|mut s| request(&mut s, "host:track-devices").ok().map(|_| s));
        }
        if let Some(s) = self.s.as_mut() {
            // erst nur nachsehen: Läuft die Zeit ab, ist keine halbe Meldung verloren
            let _ = s.set_read_timeout(Some(max.max(Duration::from_millis(1))));
            match s.peek(&mut [0u8; 1]) {
                Ok(n) if n > 0 => {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                    if block(s).is_err() {
                        self.s = None;
                    }
                    return;
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
                _ => self.s = None, // ADB-Dienst beendet
            }
        }
        std::thread::sleep(end.saturating_duration_since(Instant::now()));
    }
}

/// Dienst auf dem Handy öffnen (z. B. `shell:…`, `sync:`)
pub fn device(serial: &str, service: &str, timeout: Duration) -> io::Result<TcpStream> {
    let mut s = open(timeout)?;
    request(&mut s, &format!("host:transport:{serial}"))?;
    request(&mut s, service)?;
    Ok(s)
}

/// Befehl auf dem Handy ausführen und die Ausgabe holen
pub fn shell(serial: &str, cmd: &str, timeout: Duration) -> io::Result<String> {
    let mut s = device(serial, &format!("shell:{cmd}"), timeout)?;
    let deadline = Instant::now() + timeout;
    let mut out = vec![];
    let mut buf = [0u8; 4096];
    loop {
        match s.read(&mut buf)? {
            0 => return Ok(String::from_utf8_lossy(&out).into_owned()),
            n => out.extend_from_slice(&buf[..n]),
        }
        if Instant::now() > deadline || out.len() > 1 << 20 {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "Befehl auf dem Handy dauert zu lange"));
        }
    }
}

/// Datei aufs Handy schieben (SYNC-Protokoll, wie `adb push`)
pub fn push(serial: &str, data: &[u8], target: &str, timeout: Duration) -> io::Result<()> {
    let mut s = device(serial, "sync:", timeout)?;
    let mut head = |id: &[u8; 4], n: u32, body: &[u8]| -> io::Result<()> {
        let mut v = Vec::with_capacity(8 + body.len());
        v.extend_from_slice(id);
        v.extend_from_slice(&n.to_le_bytes());
        v.extend_from_slice(body);
        s.write_all(&v)
    };
    let dest = format!("{target},{}", 0o100644);
    head(b"SEND", dest.len() as u32, dest.as_bytes())?;
    for part in data.chunks(64 * 1024) {
        head(b"DATA", part.len() as u32, part)?;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    head(b"DONE", now as u32, &[])?;
    let mut answer = [0u8; 8];
    s.read_exact(&mut answer)?;
    if &answer[..4] == b"OKAY" {
        return Ok(());
    }
    let n = u32::from_le_bytes([answer[4], answer[5], answer[6], answer[7]]).min(4096);
    let mut msg = vec![0u8; n as usize];
    let _ = s.read_exact(&mut msg);
    Err(io::Error::other(format!("Übertragen fehlgeschlagen: {}", String::from_utf8_lossy(&msg))))
}

/// Port auf diesem PC zu einem Socket auf dem Handy durchreichen; ADB wählt einen freien Port
pub fn forward(serial: &str, remote: &str, timeout: Duration) -> io::Result<u16> {
    let mut s = open(timeout)?;
    request(&mut s, &format!("host-serial:{serial}:forward:tcp:0;{remote}"))?;
    status(&mut s)?; // zweite Bestätigung: Weiterleitung steht
    block(&mut s)?.trim().parse().map_err(|_| io::Error::other("ADB nennt keinen Port"))
}

pub fn remove_forward(serial: &str, port: u16) {
    if let Ok(mut s) = open(Duration::from_secs(2)) {
        let _ = request(&mut s, &format!("host-serial:{serial}:killforward:tcp:{port}"));
    }
}

/// `adb.exe` aufrufen, höchstens `timeout` lang. Gibt (Erfolg, Ausgabe) zurück.
pub fn command(path: &Path, args: &[&str], timeout: Duration) -> io::Result<(bool, String)> {
    let mut c = Command::new(path);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // eingebautes mDNS von adb einschalten (findet gekoppelte Handys im WLAN zuverlässig, ohne Bonjour)
    c.env("ADB_MDNS_OPENSCREEN", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = c.spawn()?;
    // Ausgabe in eigenen Threads lesen: Der ADB-Dienst kann die Leitung erben und offen halten,
    // darum wird nach dem Ende von adb.exe nicht auf ihr Ende gewartet
    let (tx, rx) = channel::<Vec<u8>>();
    let pipes: [Option<Box<dyn Read + Send>>; 2] =
        [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)];
    for mut p in pipes.into_iter().flatten() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            while let Ok(n) = p.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);
    let deadline = Instant::now() + timeout;
    let ok = loop {
        if let Some(st) = child.try_wait()? {
            break st.success();
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, "adb antwortet nicht"));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut out = vec![];
    while let Ok(part) = rx.recv_timeout(Duration::from_millis(200)) {
        out.extend(part);
    }
    Ok((ok, String::from_utf8_lossy(&out).trim().to_string()))
}
