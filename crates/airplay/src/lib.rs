//! AirPlay-Empfang (WLAN) für SynqX.
//!
//! Startet das Hilfsprogramm `airplay-bridge.exe` (UxPlay-Protokollkern, siehe `bridge/`)
//! und liest dessen Nachrichten von stdout. Bild und Ereignisse gehen an `on_event`,
//! Ton (PCM) direkt an `on_pcm`, damit er nicht auf die Oberfläche warten muss.

use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub mod cable;
pub mod takt;

#[derive(Debug, Clone)]
pub struct Options {
    pub bridge: PathBuf,
    pub name: String,
    pub data_dir: PathBuf,
    pub pin: bool,
    pub size: (u32, u32),
    /// längste Bildschirmseite je Modell („iPhone18,1=2622;…“), damit jedes Gerät quer in voller Auflösung schickt.
    /// Leer = `size` gilt für alle.
    pub widths: String,
    pub fps: u32,
    /// dem iPhone H.265 anbieten (nur wenn der PC es dekodieren kann)
    pub h265: bool,
    /// ausführliches Protokoll
    pub debug: bool,
    /// Zusätzliche Ordner für DLLs (z. B. C:\msys64\ucrt64\bin)
    pub dll_dirs: Vec<PathBuf>,
}

#[derive(Debug)]
pub enum Event {
    Ready(String),
    Client { model: String, name: String, device_id: String },
    Codec { h265: bool, width: u16, height: u16 },
    /// arrival_ns: Ankunft (QueryPerformanceCounter in ns), remote_ns: Aufnahmezeit am iPhone
    Video { arrival_ns: u64, remote_ns: u64, data: Vec<u8> },
    /// iPhone-Lautstärke 0..1
    Volume(f32),
    Connected,
    Disconnected,
    Pin(String),
    Reset,
    /// Hilfsprogramm beendet (Text = Grund)
    Exited(String),
    /// Hinweis für den Warte-Bildschirm (Android: z. B. „USB-Debugging bestätigen“), None = keiner
    Notice(Option<String>),
    /// Verbindung stockt: seit einigen Sekunden keine Rückmeldung vom iPhone (true) bzw. wieder da (false)
    Stall(bool),
    /// Das iPhone will H.265 schicken, der Dienst bietet es aber nicht an (z. B. per USB-Kabel ab iOS 27)
    NeedH265,
    /// Lage des Geräts in Vierteldrehungen im Uhrzeigersinn: 0 = hochkant, −1 = links herum, 1 = rechts herum.
    /// Nur Android, ein iPhone oder iPad verrät sie nicht.
    Turned(i8),
    /// Weg der Verbindung (kommt vor `Client`)
    Link(Link),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// WLAN oder LAN
    Network,
    /// USB-Kabel (Persönlicher Hotspot)
    Usb,
    /// USB-Kabel während der Verbindung abgezogen (oder Hotspot aus), sie wird gleich beendet
    Unplugged,
}

pub struct Bridge {
    child: Arc<Mutex<Child>>,
    _stdin: Option<ChildStdin>,
    watch: Arc<Watch>,
}

/// Lebenszeichen des Hilfsprogramms (Nachricht 13, alle 2 s aus seiner Hauptschleife)
#[derive(Default)]
struct Watch {
    /// Anzahl empfangener Lebenszeichen (0 = ältere Version ohne Lebenszeichen: nicht überwachen)
    beats: AtomicU32,
    /// Bridge wurde verworfen: Wächter beenden
    stop: AtomicBool,
    /// Wächter hat das hängende Hilfsprogramm beendet
    hung: AtomicBool,
}

/// So lange ohne Lebenszeichen gilt das Hilfsprogramm als hängend (in Sekunden-Takten des Wächters)
pub const HANG_SECS: u32 = 15;

/// Zählt Sekunden ohne neues Lebenszeichen. Gezählt wird in Takten statt mit der Uhr,
/// damit Standby/Ruhezustand (Uhr springt) keinen falschen Alarm auslöst.
#[derive(Debug, Default)]
struct Liveness {
    last: u32,
    quiet: u32,
}

impl Liveness {
    /// Ein Takt (ca. 1 s) mit dem aktuellen Zählerstand. true = hängt.
    fn tick(&mut self, beats: u32) -> bool {
        if beats == 0 {
            return false; // noch nie ein Lebenszeichen: ältere Version oder startet gerade
        }
        if beats != self.last {
            self.last = beats;
            self.quiet = 0;
            return false;
        }
        self.quiet += 1;
        self.quiet >= HANG_SECS
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.watch.stop.store(true, Ordering::SeqCst);
        // stdin schließen → Hilfsprogramm beendet sich sauber; sonst hart beenden
        self._stdin.take();
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..20 {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Bridge {
    pub fn start<E, P>(opts: &Options, log: Option<std::fs::File>, on_event: E, on_pcm: P) -> io::Result<Self>
    where
        E: Fn(Event) + Send + 'static,
        P: Fn(Vec<i16>) + Send + 'static,
    {
        let mut cmd = Command::new(&opts.bridge);
        // Name zusätzlich als UTF-8-Hex: Windows übergibt Befehlszeilen an C-Programme in der
        // ANSI-Codepage, Umlaute würden sonst in der AirPlay-Liste falsch erscheinen.
        let hex: String = opts.name.bytes().map(|b| format!("{b:02x}")).collect();
        cmd.arg("--name")
            .arg(&opts.name)
            .arg("--name-hex")
            .arg(hex)
            .arg("--data")
            .arg(&opts.data_dir)
            .arg("--size")
            .arg(format!("{}x{}", opts.size.0, opts.size.1))
            .arg("--fps")
            .arg(opts.fps.to_string());
        if !opts.widths.is_empty() {
            cmd.arg("--widths").arg(&opts.widths);
        }
        if opts.pin {
            cmd.arg("--pin");
        }
        if opts.h265 {
            cmd.arg("--h265");
        }
        if opts.debug {
            cmd.arg("--debug");
        }
        if !opts.dll_dirs.is_empty() {
            let mut paths: Vec<PathBuf> = opts.dll_dirs.clone();
            if let Some(p) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&p));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
        match log {
            Some(f) => cmd.stderr(Stdio::from(f)),
            None => cmd.stderr(Stdio::null()),
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take();
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("keine Ausgabe vom Hilfsprogramm"));
        };
        let child = Arc::new(Mutex::new(child));
        let watch: Arc<Watch> = Default::default();
        let w = watch.clone();
        let reader = std::thread::Builder::new().name("airplay".into()).spawn(move || {
            let result = read_loop(stdout, &on_event, &on_pcm, &w.beats);
            // vom Wächter beendet: der Abbruch kann auch mitten in einer Nachricht kommen (dann Err)
            let reason = match result {
                _ if w.hung.load(Ordering::SeqCst) => format!("hängt (seit {HANG_SECS} s keine Lebenszeichen), beendet"),
                Ok(()) => "beendet".to_string(),
                Err(e) => e.to_string(),
            };
            on_event(Event::Exited(reason));
        });
        // Bridge erst jetzt bauen: schlägt der Thread-Start fehl, beendet Drop das Hilfsprogramm
        let bridge = Self { child: child.clone(), _stdin: stdin, watch: watch.clone() };
        reader?;
        // Wächter: hängt das Hilfsprogramm (lebt, schickt aber keine Lebenszeichen mehr), wird es beendet.
        // Der Lese-Thread meldet dann Exited, und die App startet den Dienst neu.
        std::thread::Builder::new().name("airplay-waechter".into()).spawn(move || {
            let mut live = Liveness::default();
            loop {
                std::thread::sleep(Duration::from_secs(1));
                if watch.stop.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(mut c) = child.lock() else { return };
                if !matches!(c.try_wait(), Ok(None)) {
                    return; // schon beendet
                }
                if live.tick(watch.beats.load(Ordering::SeqCst)) {
                    watch.hung.store(true, Ordering::SeqCst);
                    let _ = c.kill();
                    return;
                }
            }
        })?;
        Ok(bridge)
    }
}

fn read_loop<R: Read>(r: R, on_event: &dyn Fn(Event), on_pcm: &dyn Fn(Vec<i16>), beats: &AtomicU32) -> io::Result<()> {
    let mut r = BufReader::with_capacity(1 << 20, r);
    let mut hdr = [0u8; 5];
    loop {
        if let Err(e) = r.read_exact(&mut hdr) {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                return Ok(());
            }
            return Err(e);
        }
        let len = u32::from_le_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
        if len > 64 << 20 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Nachricht zu groß"));
        }
        let mut buf = vec![0u8; len];
        r.read_exact(&mut buf)?;
        match hdr[0] {
            1 => {
                let mut parts = buf.split(|b| *b == 0).map(clean_text);
                let model = parts.next().unwrap_or_default();
                let name = parts.next().unwrap_or_default();
                let device_id = parts.next().unwrap_or_default();
                on_event(Event::Client { model, name, device_id });
            }
            2 if len >= 5 => on_event(Event::Codec {
                h265: buf[0] != 0,
                width: u16::from_le_bytes([buf[1], buf[2]]),
                height: u16::from_le_bytes([buf[3], buf[4]]),
            }),
            3 if len >= 16 => {
                let t = u64::from_le_bytes(buf[..8].try_into().unwrap());
                let r = u64::from_le_bytes(buf[8..16].try_into().unwrap());
                buf.drain(..16);
                on_event(Event::Video { arrival_ns: t, remote_ns: r, data: buf });
            }
            4 => {
                let pcm = buf.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
                on_pcm(pcm);
            }
            5 if len >= 4 => on_event(Event::Volume(f32::from_le_bytes(buf[..4].try_into().unwrap()))),
            6 => on_event(Event::Connected),
            7 => on_event(Event::Disconnected),
            8 => on_event(Event::Pin(String::from_utf8_lossy(&buf).into_owned())),
            9 => on_event(Event::Reset),
            10 => on_event(Event::Ready(String::from_utf8_lossy(&buf).into_owned())),
            11 if len >= 1 => on_event(Event::Stall(buf[0] != 0)),
            12 => on_event(Event::NeedH265),
            // Lebenszeichen (nur für den Wächter, kein Ereignis); nie 0 werden lassen
            13 => {
                let _ = beats.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |b| Some(b.wrapping_add(1).max(1)));
            }
            14 if len >= 1 => on_event(Event::Link(match buf[0] {
                0 => Link::Network,
                1 => Link::Usb,
                _ => Link::Unplugged,
            })),
            _ => {}
        }
    }
}

/// Neustarts des AirPlay-Dienstes nach einem Absturz: wachsende Wartezeit (0,5, 2, 4, 8, 16, 30 s),
/// zurückgesetzt, sobald der Dienst eine Weile stabil lief. So entsteht keine schnelle Schleife,
/// wenn der Dienst sofort wieder abstürzt, und im Hintergrund wird trotzdem weiter versucht.
#[derive(Debug, Default)]
pub struct Restarts {
    /// Fehlschläge in Folge
    fails: u32,
    /// Start des laufenden Dienstes
    since: Option<Instant>,
}

impl Restarts {
    /// So lange muss der Dienst laufen, damit der Zähler wieder bei null beginnt
    pub const STABLE: Duration = Duration::from_secs(60);
    /// Ab so vielen Fehlschlägen in Folge gibt es einen Hinweis auf dem Warte-Bildschirm
    pub const NOTICE_AFTER: u32 = 3;

    /// Dienst wurde gestartet
    pub fn started(&mut self, now: Instant) {
        self.since = Some(now);
    }

    /// Dienst abgestürzt oder Start fehlgeschlagen: Wartezeit bis zum nächsten Versuch
    pub fn failed(&mut self, now: Instant) -> Duration {
        if self.since.take().is_some_and(|t| now.saturating_duration_since(t) >= Self::STABLE) {
            self.fails = 0;
        }
        self.fails = self.fails.saturating_add(1);
        backoff(self.fails)
    }

    /// Fehlschläge in Folge
    pub fn fails(&self) -> u32 {
        self.fails
    }

    /// Hinweis für den Warte-Bildschirm, solange es wiederholt nicht klappt
    pub fn notice(&self) -> Option<&'static str> {
        (self.fails >= Self::NOTICE_AFTER).then(|| {
            lang::tr(
                "Der AirPlay-Dienst stürzt wiederholt ab und wird im Hintergrund neu gestartet.\nHilft das nicht: PC neu starten oder SynqX neu installieren.",
                "The AirPlay service keeps crashing and is restarted in the background.\nIf this persists, restart the PC or reinstall SynqX.",
            )
        })
    }
}

/// Wartezeit vor dem n-ten Versuch (n ab 1): 0,5 s (einzelner Absturz: gleich wieder da), 2 s, 4 s, 8 s, 16 s,
/// dann höchstens 30 s
pub fn backoff(n: u32) -> Duration {
    if n <= 1 {
        return Duration::from_millis(500);
    }
    let secs = 2u64.saturating_mul(1u64 << (n - 2).min(16));
    Duration::from_secs(secs.min(30))
}

/// So lang darf der Name in der Liste am iPhone sein (Bytes in UTF-8, wie in bridge.c). Mit einem längeren
/// taucht der PC dort gar nicht auf; Umlaute zählen doppelt, Emojis vierfach.
pub const NAME_BYTES: usize = 50;

/// Name auf die erlaubte Länge kürzen, ohne ein Zeichen zu zerteilen
pub fn fit_name(name: &str) -> &str {
    let mut end = name.len().min(NAME_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].trim_end()
}

/// Angabe eines Geräts über sich selbst (Name, Modell) in eine Zeile bringen: ohne Zeilenumbrüche und andere
/// Steuerzeichen. Das Modell landet in `einstellungen.txt`, dort würde ein Umbruch eine weitere Einstellung ergeben.
fn clean_text(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).chars().filter(|c| !c.is_control()).take(100).collect()
}

/// Sucht `airplay-bridge(.exe)`: neben der App, oder im Projektordner `bridge/build`
/// (Linux: `bridge/build-unix` aus `paket/unix-bauen.sh`).
pub fn find_bridge(exe_dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "airplay-bridge.exe" } else { "airplay-bridge" };
    let mut candidates = vec![exe_dir.join(name)];
    // target/release/SynqX.exe → Projektordner ist zwei Ebenen höher
    if let Some(root) = exe_dir.parent().and_then(|p| p.parent()) {
        if !cfg!(windows) {
            candidates.push(root.join("bridge").join("build-unix").join(name));
        }
        candidates.push(root.join("bridge").join("build").join(name));
    }
    candidates.into_iter().find(|p| p.exists())
}

/// PINs in einem Protokoll unkenntlich machen (für den Fehlerbericht): Die PIN gilt dauerhaft für diesen
/// Computer und gehört nicht in eine Datei, die man weitergibt. Ersetzt in Zeilen mit „PIN“ jede
/// einzeln stehende vierstellige Zahl dahinter.
pub fn mask_pins(log: &[u8]) -> Vec<u8> {
    let mut out = log.to_vec();
    let mut line = 0;
    while line < out.len() {
        let end = out[line..].iter().position(|b| *b == b'\n').map_or(out.len(), |n| line + n);
        if let Some(at) = out[line..end].windows(3).position(|w| w.eq_ignore_ascii_case(b"pin")) {
            let mut i = line + at + 3;
            while i < end {
                let n = out[i..end].iter().take_while(|b| b.is_ascii_digit()).count();
                if n == 4 {
                    out[i..i + 4].fill(b'*');
                }
                i += n.max(1);
            }
        }
        line = end + 1;
    }
    out
}

/// Alles unkenntlich machen, was nicht in einen Fehlerbericht gehört: PIN, Gerätekennungen (MAC-Adressen, die
/// hintere Hälfte) und der Benutzername in Pfaden. Berichte hängen Nutzer auch an öffentliche Meldungen an.
pub fn mask_private(log: &[u8]) -> Vec<u8> {
    let mut out = mask_pins(log);
    let hex = |b: &[u8]| b.iter().all(u8::is_ascii_hexdigit);
    let mut i = 0;
    while i + 17 <= out.len() {
        let w = &out[i..i + 17];
        let sep = w[2];
        let edge = |b: Option<&u8>| b.is_none_or(|b| !b.is_ascii_hexdigit() && *b != sep);
        let mac = matches!(sep, b':' | b'-')
            && (0..6).all(|k| hex(&w[k * 3..k * 3 + 2]) && (k == 5 || w[k * 3 + 2] == sep))
            && edge(i.checked_sub(1).and_then(|j| out.get(j)))
            && edge(out.get(i + 17));
        if mac {
            for k in 3..6 {
                out[i + k * 3..i + k * 3 + 2].fill(b'*');
            }
            i += 17;
        } else {
            i += 1;
        }
    }
    for start in [&b"\\Users\\"[..], b"/Users/", b"/home/"] {
        let mut i = 0;
        while let Some(at) = out[i..].windows(start.len()).position(|w| w.eq_ignore_ascii_case(start)) {
            let from = i + at + start.len();
            let len = out[from..].iter().position(|b| matches!(b, b'\\' | b'/' | b'\r' | b'\n' | b'"')).unwrap_or(out.len() - from);
            out[from..from + len].fill(b'*');
            i = from + len;
        }
    }
    out
}

/// Sprache der Oberfläche (Deutsch oder Englisch), für alle Teile der App
pub mod lang {
    use std::sync::atomic::{AtomicBool, Ordering};

    static EN: AtomicBool = AtomicBool::new(false);

    pub fn set_english(on: bool) {
        EN.store(on, Ordering::Relaxed);
    }

    pub fn english() -> bool {
        EN.load(Ordering::Relaxed)
    }

    /// Text in der eingestellten Sprache
    pub fn tr(de: &'static str, en: &'static str) -> &'static str {
        if english() {
            en
        } else {
            de
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geraetename_bleibt_eine_zeile() {
        assert_eq!(clean_text("Emins iPhone 🎮".as_bytes()), "Emins iPhone 🎮");
        assert_eq!(clean_text(b"iPhone18,1\r\npin=aus"), "iPhone18,1pin=aus");
        assert_eq!(clean_text(&[b'a'; 500]).len(), 100);
    }

    #[test]
    fn wartezeit_waechst() {
        let w: Vec<u128> = (1..=7).map(|n| backoff(n).as_millis()).collect();
        assert_eq!(w, vec![500, 2000, 4000, 8000, 16000, 30000, 30000]);
        assert_eq!(backoff(0).as_millis(), 500);
        assert_eq!(backoff(u32::MAX).as_secs(), 30);
    }

    #[test]
    fn neustarts_zaehlen_und_zuruecksetzen() {
        let t0 = Instant::now();
        let mut r = Restarts::default();
        r.started(t0);
        assert_eq!(r.failed(t0 + Duration::from_secs(1)).as_millis(), 500);
        r.started(t0 + Duration::from_secs(3));
        assert_eq!(r.failed(t0 + Duration::from_secs(4)).as_secs(), 2);
        assert!(r.notice().is_none());
        // Start schlägt fehl (kein started dazwischen): zählt weiter
        assert_eq!(r.failed(t0 + Duration::from_secs(9)).as_secs(), 4);
        assert_eq!(r.fails(), 3);
        assert!(r.notice().is_some());
        // lief eine Minute stabil: wieder von vorn
        r.started(t0 + Duration::from_secs(20));
        assert_eq!(r.failed(t0 + Duration::from_secs(90)).as_millis(), 500);
        assert_eq!(r.fails(), 1);
        assert!(r.notice().is_none());
    }

    #[test]
    fn name_passt_in_die_liste_am_iphone() {
        assert_eq!(fit_name("SynqX"), "SynqX");
        assert_eq!(fit_name(&"ü".repeat(40)), "ü".repeat(25));
        assert_eq!(fit_name(&format!("{} 🎮", "a".repeat(46))), "a".repeat(46));
        assert_eq!(fit_name(""), "");
    }

    #[test]
    fn pin_wird_unkenntlich() {
        let log = "[bridge 12:34:56.789] PIN: 4711\nBild 1170x2532, Port 7000\nENTER PIN = \"0815\"\nPIN an, H.265 an".as_bytes();
        let m = String::from_utf8(mask_pins(log)).unwrap();
        assert_eq!(m, "[bridge 12:34:56.789] PIN: ****\nBild 1170x2532, Port 7000\nENTER PIN = \"****\"\nPIN an, H.265 an");
        assert_eq!(mask_pins(b""), b"");
        assert_eq!(mask_pins(b"pin\n\n"), b"pin\n\n");
    }

    #[test]
    fn privates_wird_unkenntlich() {
        let m = |s: &str| String::from_utf8(mask_private(s.as_bytes())).unwrap();
        assert_eq!(m("Gerät AA:bb:0C:11:22:33, PIN: 4711"), "Gerät AA:bb:0C:**:**:**, PIN: ****");
        assert_eq!(m("12-34-56-78-9a-bc"), "12-34-56-**-**-**");
        // Uhrzeiten, IPv6-Adressen und längere Kennungen bleiben lesbar
        assert_eq!(m("12:34:56.789 fe80::1"), "12:34:56.789 fe80::1");
        assert_eq!(m("00:11:22:33:44:55:66:77"), "00:11:22:33:44:55:66:77");
        assert_eq!(m(r"--data C:\Users\Jo Li\AppData\x.txt"), r"--data C:\Users\*****\AppData\x.txt");
        assert_eq!(m("/home/jo/.config\n/home/li"), "/home/**/.config\n/home/**");
        assert_eq!(m(""), "");
    }

    #[test]
    fn haenger_erkennung() {
        let mut l = Liveness::default();
        // ohne Lebenszeichen (alte Version): nie Alarm
        assert!((0..100).all(|_| !l.tick(0)));
        // regelmäßige Lebenszeichen: kein Alarm
        assert!((1..100).all(|b| !l.tick(b)));
        // Lebenszeichen bleiben aus: erst nach HANG_SECS Takten
        let b = 99;
        assert!((1..HANG_SECS).all(|_| !l.tick(b)));
        assert!(l.tick(b));
    }

    #[test]
    fn lebenszeichen_wird_gezaehlt() {
        let beats = AtomicU32::new(0);
        let mut msgs = vec![];
        for _ in 0..3 {
            msgs.extend_from_slice(&[13, 0, 0, 0, 0]);
        }
        msgs.extend_from_slice(&[6, 0, 0, 0, 0]);
        let n = std::cell::Cell::new(0);
        read_loop(&msgs[..], &|e| if matches!(e, Event::Connected) { n.set(n.get() + 1) }, &|_| {}, &beats).unwrap();
        assert_eq!(beats.load(Ordering::SeqCst), 3);
        assert_eq!(n.get(), 1);
    }
}
