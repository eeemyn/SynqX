//! Spielt echte Verbindungsabläufe mit einem nachgestellten ADB-Dienst und Handy durch:
//! Kabel ziehen, WLAN weg, iPhone kommt dazwischen, Encoder streikt. Ohne Handy und ohne adb.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use android::{Event, Options, Tools, Watcher};

const USB: &str = "R58TEST";
const WIFI: &str = "192.168.2.50:37099";

/// Zustand des nachgestellten Handys
#[derive(Default)]
struct Fake {
    usb: AtomicBool,
    /// Handy ist im WLAN zu sehen (mDNS) bzw. verbunden
    wifi_seen: AtomicBool,
    wifi: AtomicBool,
    /// antwortet nicht mehr, Leitung bleibt aber offen (WLAN weg)
    dead: AtomicBool,
    /// Bild steht still: keine Pakete
    still: AtomicBool,
    /// Bilder kommen immer später an (Leitung zu langsam)
    slow: AtomicBool,
    /// so viele Starts des Encoders schlagen noch fehl
    broken: AtomicU32,
    /// Startbefehle des scrcpy-Servers
    starts: Mutex<Vec<String>>,
    pushed: Mutex<Vec<u8>>,
    links: Mutex<Vec<(String, TcpStream)>>,
    /// Ausgabe des laufenden scrcpy-Servers
    out: Mutex<Option<TcpStream>>,
}

impl Fake {
    fn unplug(&self, serial: &str) {
        if serial == USB { &self.usb } else { &self.wifi }.store(false, Ordering::SeqCst);
        self.links.lock().unwrap().retain(|(s, l)| {
            if s == serial {
                let _ = l.shutdown(Shutdown::Both);
            }
            s != serial
        });
    }
    fn devices(&self) -> String {
        let mut t = String::new();
        if self.usb.load(Ordering::SeqCst) {
            t += &format!("{USB}\tdevice\n");
        }
        if self.wifi.load(Ordering::SeqCst) {
            t += &format!("{WIFI}\tdevice\n");
        }
        t
    }
    fn starts(&self) -> usize {
        self.starts.lock().unwrap().len()
    }
    fn last_start(&self) -> String {
        self.starts.lock().unwrap().last().unwrap().clone()
    }
}

fn read_req(s: &mut TcpStream) -> Option<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).ok()?;
    let mut b = vec![0u8; usize::from_str_radix(std::str::from_utf8(&len).ok()?, 16).ok()?];
    s.read_exact(&mut b).ok()?;
    String::from_utf8(b).ok()
}

fn text(s: &mut TcpStream, t: &str) {
    let _ = s.write_all(format!("OKAY{:04x}{t}", t.len()).as_bytes());
}

fn client(f: Arc<Fake>, mut s: TcpStream) {
    let Some(req) = read_req(&mut s) else { return };
    if let Some(serial) = req.strip_prefix("host:transport:") {
        s.write_all(b"OKAY").unwrap();
        let Some(service) = read_req(&mut s) else { return };
        if f.dead.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(8)); // keine Antwort
            return;
        }
        if service.contains("scrcpy.Server") {
            // vor der Bestätigung merken: Danach verbindet sich die App sofort
            f.links.lock().unwrap().push((serial.to_string(), s.try_clone().unwrap()));
            f.starts.lock().unwrap().push(service.clone());
        }
        let _ = s.write_all(b"OKAY");
        if service.contains("scrcpy.Server") {
            *f.out.lock().unwrap() = Some(s.try_clone().unwrap());
        }
        if service == "sync:" {
            let mut data = vec![];
            loop {
                let mut h = [0u8; 8];
                s.read_exact(&mut h).unwrap();
                let n = u32::from_le_bytes(h[4..].try_into().unwrap()) as usize;
                if &h[..4] == b"DONE" {
                    break;
                }
                let mut b = vec![0u8; n];
                s.read_exact(&mut b).unwrap();
                if &h[..4] == b"DATA" {
                    data.extend(b);
                }
            }
            *f.pushed.lock().unwrap() = data;
            let _ = s.write_all(b"OKAY\0\0\0\0");
        } else if service.contains("getprop") {
            let _ = s.write_all(format!("\r\n\r\n\r\nGoogle\r\nPixel 8\r\n{USB}\r\n16\r\n").as_bytes());
        } else if service.contains("dumpsys display") {
            let _ = s.write_all(b"    mOverrideDisplayInfo=DisplayInfo{\"Built-in Screen\", displayId 0, real 972 x 2160, rotation 0, density 420, layerStack 0}\r\n");
        } else if service.contains("echo") {
            let _ = s.write_all(b"ok\r\n");
        } else if service.contains("scrcpy.Server") {
            // läuft, bis die App die Leitung schließt
            let _ = s.read(&mut [0u8; 1]);
        }
    } else if req == "host:devices" {
        text(&mut s, &f.devices());
    } else if req == "host:track-devices" {
        // wie der echte Dienst: gleich die Liste, danach bei jeder Änderung die neue
        let mut last = f.devices();
        text(&mut s, &last);
        loop {
            std::thread::sleep(Duration::from_millis(10));
            let now = f.devices();
            if now != last {
                if s.write_all(format!("{:04x}{now}", now.len()).as_bytes()).is_err() {
                    return;
                }
                last = now;
            }
        }
    } else if req == "host:mdns:services" {
        let on = f.wifi_seen.load(Ordering::SeqCst);
        text(&mut s, &if on { format!("adb-{USB}-AbCd\t_adb-tls-connect._tcp\t{WIFI}\n") } else { String::new() });
    } else if req.starts_with("host:connect:") {
        f.wifi.store(true, Ordering::SeqCst);
        text(&mut s, &format!("connected to {WIFI}"));
    } else if req.starts_with("host:disconnect:") {
        f.unplug(WIFI);
        text(&mut s, "disconnected");
    } else if let Some(r) = req.strip_prefix("host-serial:").filter(|r| r.contains(":forward:")) {
        let serial = r.split(":forward:").next().unwrap().to_string();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port().to_string();
        let f2 = f.clone();
        std::thread::spawn(move || phone(f2, l, serial));
        let _ = s.write_all(format!("OKAYOKAY{:04x}{port}", port.len()).as_bytes());
    } else {
        text(&mut s, "0029");
    }
}

/// Der scrcpy-Server auf dem Handy: Bild- und Ton-Leitung
fn phone(f: Arc<Fake>, l: TcpListener, serial: String) {
    let (mut v, _) = l.accept().unwrap();
    v.write_all(&[0]).unwrap();
    f.links.lock().unwrap().push((serial.clone(), v.try_clone().unwrap()));
    let sound = f.last_start().contains("audio=true");
    if sound {
        let (mut a, _) = l.accept().unwrap();
        f.links.lock().unwrap().push((serial, a.try_clone().unwrap()));
        a.write_all(&0x0072_6177u32.to_be_bytes()).unwrap();
        let f = f.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(20));
            if f.dead.load(Ordering::SeqCst) || f.still.load(Ordering::SeqCst) {
                continue;
            }
            let mut p = vec![0u8; 12];
            p[8..12].copy_from_slice(&3840u32.to_be_bytes());
            p.resize(12 + 3840, 0);
            if a.write_all(&p).is_err() {
                return;
            }
        });
    }
    let mut meta = [0u8; 64];
    meta[..5].copy_from_slice(b"Pixel");
    v.write_all(&meta).unwrap();
    v.write_all(&0x6832_3634u32.to_be_bytes()).unwrap();
    if f.broken.load(Ordering::SeqCst) > 0 {
        f.broken.fetch_sub(1, Ordering::SeqCst);
        let _ = v.shutdown(Shutdown::Both);
        return;
    }
    let mut head = vec![0x80, 0, 0, 0];
    head.extend(972u32.to_be_bytes());
    head.extend(2160u32.to_be_bytes());
    let packet = |pts: u64, body: &[u8]| {
        let mut p = pts.to_be_bytes().to_vec();
        p.extend((body.len() as u32).to_be_bytes());
        p.extend(body);
        p
    };
    head.extend(packet(1 << 62, b"CONFIG"));
    v.write_all(&head).unwrap();
    let mut behind = 0;
    loop {
        std::thread::sleep(Duration::from_millis(20));
        if f.dead.load(Ordering::SeqCst) || f.still.load(Ordering::SeqCst) {
            continue;
        }
        behind = if f.slow.load(Ordering::SeqCst) { behind + 8_000_000 } else { 0 };
        if v.write_all(&packet((now() - behind) / 1000, b"BILD")).is_err() {
            return;
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64
}

/// Kurzform der Ereignisse; Bilder nur einmal je Folge
struct Seen(Receiver<Event>);
impl Seen {
    /// sammelt, bis `last` kommt
    fn until(&self, last: &str, secs: u64) -> Vec<String> {
        let end = Instant::now() + Duration::from_secs(secs);
        let mut v: Vec<String> = vec![];
        while Instant::now() < end {
            let Ok(e) = self.0.recv_timeout(Duration::from_millis(100)) else { continue };
            let t = match e {
                Event::Client { name, .. } => format!("Client {name}"),
                Event::Codec { width, height, .. } => format!("Codec {width}x{height}"),
                Event::Video { data, .. } if data == b"CONFIGBILD" => "Schlüsselbild".into(),
                Event::Video { .. } => "Bild".into(),
                Event::Notice(_) => continue,
                // Lage beim Start: kommt je nach Tempo vor oder nach dem ersten Bild
                Event::Turned(0) if last != "Turned(0)" => continue,
                e => format!("{e:?}"),
            };
            if v.last() != Some(&t) {
                v.push(t.clone());
            }
            if t == last {
                return v;
            }
        }
        panic!("„{last}“ kam nicht, nur {v:?}");
    }
    fn drain(&self) {
        while self.0.try_recv().is_ok() {}
    }
    /// alles, was in dieser Zeit kommt, außer Bildern
    fn other(&self, secs: u64) -> Vec<String> {
        std::thread::sleep(Duration::from_secs(secs));
        self.0.try_iter().filter(|e| !matches!(e, Event::Video { .. } | Event::Notice(_) | Event::Turned(0))).map(|e| format!("{e:?}")).collect()
    }
}

#[test]
fn ablaeufe() {
    let f = Arc::new(Fake::default());
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    std::env::set_var("ANDROID_ADB_SERVER_PORT", l.local_addr().unwrap().port().to_string());
    let f2 = f.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let f = f2.clone();
            std::thread::spawn(move || client(f, s));
        }
    });
    let jar = std::env::temp_dir().join(format!("synqx-test-{}.jar", std::process::id()));
    std::fs::write(&jar, vec![7u8; 100_000]).unwrap();
    let (tx, rx) = channel();
    let seen = Seen(rx);
    let tx = Mutex::new(tx);
    let sound = Arc::new(AtomicU32::new(0));
    let s2 = sound.clone();
    let begin = Instant::now();
    let w = Watcher::start(
        Options { tools: Tools { adb: "adb-gibt-es-nicht".into(), server: jar.clone() }, max_fps: 120, max_size: 2160 },
        now,
        move |e| drop(tx.lock().unwrap().send(e)),
        move |p| {
            s2.fetch_add(p.len() as u32, Ordering::SeqCst);
        },
        move |m| println!("{:6.2} {m}", begin.elapsed().as_secs_f32()),
    );
    let step = |t: &str| println!("--- {t}");

    step("einstecken");
    std::thread::sleep(Duration::from_millis(700)); // mitten im Warten, nicht beim Start
    let plugged = Instant::now();
    f.usb.store(true, Ordering::SeqCst);
    assert_eq!(seen.until("Bild", 5), ["Client Google Pixel 8", "Connected", "Codec 972x2160", "Schlüsselbild", "Bild"]);
    println!("Bild {} ms nach dem Einstecken", plugged.elapsed().as_millis());
    assert_eq!(f.pushed.lock().unwrap().len(), 100_000);
    assert!(f.last_start().contains("video_bit_rate=20000000") && f.last_start().contains("max_fps=120"));

    step("Drehen: Das Handy meldet die Richtung, auch von quer nach quer");
    std::thread::sleep(Duration::from_millis(200));
    seen.drain();
    for (zeile, soll) in [
        ("972x2160 [rotation=0] -> 2160x972 [rotation=1]", "Turned(-1)"),
        ("2160x972 [rotation=1] -> 2160x972 [rotation=3]", "Turned(1)"),
        ("2160x972 [rotation=3] -> 972x2160 [rotation=0]", "Turned(0)"),
    ] {
        f.out.lock().unwrap().as_mut().unwrap().write_all(format!("[server] VERBOSE: DisplayMonitor: {zeile}\n").as_bytes()).unwrap();
        seen.until(soll, 2);
    }

    step("Bild steht still: kein falscher Alarm");
    f.still.store(true, Ordering::SeqCst);
    assert_eq!(seen.other(6), Vec::<String>::new());
    f.still.store(false, Ordering::SeqCst);
    assert_eq!(f.starts(), 1);
    assert!(sound.load(Ordering::SeqCst) > 0);

    step("Kabel gezogen, WLAN übernimmt");
    f.wifi_seen.store(true, Ordering::SeqCst);
    seen.drain();
    f.unplug(USB);
    let v = seen.until("Stall(false)", 12);
    assert!(v.contains(&"Stall(true)".to_string()) && !v.contains(&"Disconnected".to_string()), "{v:?}");
    seen.until("Schlüsselbild", 2);
    assert!(f.last_start().contains("video_bit_rate=12000000"));

    step("Kabel wieder dran: ohne Hinweis zurück auf USB");
    f.usb.store(true, Ordering::SeqCst);
    let v = seen.until("Schlüsselbild", 6);
    assert_eq!(v, ["Bild", "Schlüsselbild"]);
    assert!(f.last_start().contains("video_bit_rate=20000000"));

    step("nur WLAN, dann antwortet das Handy nicht mehr");
    f.unplug(USB);
    seen.until("Stall(false)", 12);
    f.dead.store(true, Ordering::SeqCst);
    seen.until("Stall(true)", 10);
    std::thread::sleep(Duration::from_secs(7));
    f.dead.store(false, Ordering::SeqCst);
    let v = seen.until("Stall(false)", 15);
    assert!(!v.contains(&"Disconnected".to_string()), "{v:?}");

    step("WLAN zu langsam: weniger Datenrate, ohne Hinweis");
    seen.until("Bild", 5); // das erste Bild der neuen Übertragung abwarten
    seen.drain();
    f.slow.store(true, Ordering::SeqCst);
    let v = seen.until("Schlüsselbild", 10);
    assert_eq!(v, ["Bild", "Schlüsselbild"]);
    f.slow.store(false, Ordering::SeqCst);
    assert!(f.last_start().contains("video_bit_rate=7200000"), "{}", f.last_start());

    step("neue Einstellungen wirken sofort");
    w.set_options(60, 1920);
    seen.until("Schlüsselbild", 5);
    assert!(f.last_start().contains("max_fps=60 max_size=1920"));

    step("iPhone kommt dazwischen, danach ist Android wieder dran");
    w.hold(true);
    seen.until("Disconnected", 3);
    let n = f.starts();
    assert_eq!(seen.other(2), Vec::<String>::new());
    assert_eq!(f.starts(), n);
    w.hold(false);
    assert_eq!(seen.until("Schlüsselbild", 5)[0], "Client Google Pixel 8");

    step("vom Nutzer getrennt");
    w.disconnect();
    seen.until("Disconnected", 3);
    assert!(w.paused());
    assert_eq!(seen.other(2), Vec::<String>::new());
    w.resume();
    seen.until("Schlüsselbild", 5);

    step("WLAN aus und Handy weg: nach kurzer Zeit abmelden");
    f.wifi_seen.store(false, Ordering::SeqCst);
    f.unplug(WIFI);
    let v = seen.until("Disconnected", 25);
    assert!(v.contains(&"Stall(true)".to_string()), "{v:?}");

    step("Encoder streikt erst: einfachere Einstellungen");
    f.broken.store(2, Ordering::SeqCst);
    f.usb.store(true, Ordering::SeqCst);
    seen.until("Schlüsselbild", 40);
    assert!(f.last_start().contains("video_bit_rate=8000000"), "{}", f.last_start());

    drop(w);
    let _ = std::fs::remove_file(jar);
}
