//! Android-Spiegelung per USB für iPhoneSpiegel.
//!
//! Nutzt den Server von [scrcpy](https://github.com/Genymobile/scrcpy) (Apache-2.0): Er wird per ADB
//! aufs Handy geschoben und schickt Bild (H.264) und Ton (PCM, ab Android 11) zurück.
//! Die Steuerung ist abgeschaltet (`control=false`): Es wird nur gespiegelt.
//!
//! Voraussetzung am Handy: Entwickleroptionen → „USB-Debugging“ an, PC einmal bestätigen.
//! Die Ereignisse sind dieselben wie bei AirPlay, damit die App Bild und Ton gleich behandelt.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use airplay::Event;

/// Muss genau zur mitgelieferten Datei `scrcpy-server` passen
pub const SERVER_VERSION: &str = "5.0.1";
const DEVICE_JAR: &str = "/data/local/tmp/iphonespiegel-scrcpy.jar";
const CODEC_H264: u32 = 0x6832_3634;
const CODEC_RAW: u32 = 0x0072_6177;

/// Pfade zu `adb.exe` und `scrcpy-server`
#[derive(Clone, Debug)]
pub struct Tools {
    pub adb: PathBuf,
    pub server: PathBuf,
}

/// Sucht `android\adb.exe` und `android\scrcpy-server` neben der App
/// (bzw. im Projektordner bei der Entwicklerversion).
pub fn find_tools(exe_dir: &Path) -> Option<Tools> {
    let mut dirs = vec![exe_dir.join("android")];
    if let Some(root) = exe_dir.parent().and_then(|p| p.parent()) {
        dirs.push(root.join("android"));
    }
    dirs.into_iter().find_map(|d| {
        let adb = d.join(if cfg!(windows) { "adb.exe" } else { "adb" });
        let server = d.join("scrcpy-server");
        (adb.exists() && server.exists()).then_some(Tools { adb, server })
    })
}

#[derive(Clone)]
pub struct Options {
    pub tools: Tools,
    pub max_fps: u32,
    /// längste Bildseite in Pixeln (0 = volle Auflösung)
    pub max_size: u32,
}

type Emit = Arc<dyn Fn(Event) + Send + Sync>;
type Pcm = Arc<dyn Fn(Vec<i16>) + Send + Sync>;
type Log = Arc<dyn Fn(&str) + Send + Sync>;
type Clock = fn() -> u64;

struct Shared {
    stop: AtomicBool,
    /// laufende Verbindung: Seriennummer und Sockets (zum Abbrechen)
    current: Mutex<Option<(String, Vec<TcpStream>)>>,
    /// vom Nutzer getrennt: erst nach erneutem Einstecken wieder verbinden
    skip: Mutex<Option<String>>,
}

/// Wartet im Hintergrund auf Android-Handys und spiegelt das erste, das bereit ist.
pub struct Watcher {
    shared: Arc<Shared>,
    adb: PathBuf,
    started_server: Arc<AtomicBool>,
}

impl Watcher {
    pub fn start(
        opts: Options,
        now_ns: Clock,
        on_event: impl Fn(Event) + Send + Sync + 'static,
        on_pcm: impl Fn(Vec<i16>) + Send + Sync + 'static,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new(Shared { stop: AtomicBool::new(false), current: Mutex::new(None), skip: Mutex::new(None) });
        let started_server = Arc::new(AtomicBool::new(false));
        let w = Watcher { shared: shared.clone(), adb: opts.tools.adb.clone(), started_server: started_server.clone() };
        let emit: Emit = Arc::new(on_event);
        let pcm: Pcm = Arc::new(on_pcm);
        let log: Log = Arc::new(log);
        let _ = std::thread::Builder::new()
            .name("android".into())
            .spawn(move || watch(opts, now_ns, shared, started_server, emit, pcm, log));
        w
    }

    /// Laufende Spiegelung beenden; dasselbe Handy erst nach erneutem Einstecken wieder verbinden.
    pub fn disconnect(&self) {
        if let Ok(cur) = self.shared.current.lock() {
            if let Some((serial, socks)) = cur.as_ref() {
                if let Ok(mut s) = self.shared.skip.lock() {
                    *s = Some(serial.clone());
                }
                for s in socks {
                    let _ = s.shutdown(Shutdown::Both);
                }
            }
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Ok(cur) = self.shared.current.lock() {
            for s in cur.iter().flat_map(|(_, socks)| socks) {
                let _ = s.shutdown(Shutdown::Both);
            }
        }
        // Den ADB-Dienst nur beenden, wenn ihn die App selbst gestartet hat
        // (sonst könnte das Setup bei einem Update adb.exe nicht ersetzen)
        if self.started_server.load(Ordering::SeqCst) {
            let _ = adb(&self.adb).arg("kill-server").output();
        }
    }
}

fn adb(path: &Path) -> Command {
    let mut c = Command::new(path);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

fn run(cmd: &mut Command) -> io::Result<Output> {
    let out = cmd.output()?;
    if out.status.success() {
        Ok(out)
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(io::Error::other(if msg.is_empty() { format!("Fehlercode {:?}", out.status.code()) } else { msg }))
    }
}

/// Geräteliste direkt vom ADB-Dienst (Port 5037): (Seriennummer, Zustand)
fn list_devices() -> io::Result<Vec<(String, String)>> {
    let mut s = TcpStream::connect_timeout(&"127.0.0.1:5037".parse().unwrap(), Duration::from_millis(500))?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    let req = "host:devices";
    s.write_all(format!("{:04x}{req}", req.len()).as_bytes())?;
    let mut status = [0u8; 4];
    s.read_exact(&mut status)?;
    if &status != b"OKAY" {
        return Err(io::Error::other("ADB antwortet nicht"));
    }
    let mut len = [0u8; 4];
    s.read_exact(&mut len)?;
    let n = usize::from_str_radix(std::str::from_utf8(&len).unwrap_or("0"), 16).unwrap_or(0);
    let mut body = vec![0u8; n];
    s.read_exact(&mut body)?;
    Ok(parse_devices(&String::from_utf8_lossy(&body)))
}

fn parse_devices(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?.to_string(), it.next()?.to_string()))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn watch(opts: Options, now_ns: Clock, shared: Arc<Shared>, started: Arc<AtomicBool>, emit: Emit, pcm: Pcm, log: Log) {
    // ADB-Dienst starten (läuft er schon, z. B. von Android Studio, wird er mitbenutzt)
    match run(adb(&opts.tools.adb).arg("start-server")) {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
            if text.contains("started successfully") {
                started.store(true, Ordering::SeqCst);
            }
            log("Android: ADB bereit");
        }
        Err(e) => {
            log(&format!("Android: ADB startet nicht ({e})"));
            return;
        }
    }
    let mut notice: Option<String> = None;
    // Fehlversuche je Gerät: (Anzahl, nächster Versuch)
    let mut fails: Vec<(String, u32, Instant)> = vec![];
    while !shared.stop.load(Ordering::SeqCst) {
        let devices = list_devices().unwrap_or_default();
        // vom Nutzer getrennt und inzwischen ausgesteckt → wieder erlauben
        if let Ok(mut skip) = shared.skip.lock() {
            if skip.as_ref().is_some_and(|s| !devices.iter().any(|(d, _)| d == s)) {
                *skip = None;
            }
        }
        fails.retain(|(s, _, _)| devices.iter().any(|(d, _)| d == s));
        let now_notice = if devices.iter().any(|(_, st)| st == "unauthorized") {
            Some("Android-Handy gefunden: Auf dem Handy „USB-Debugging zulassen“ bestätigen".to_string())
        } else {
            None
        };
        if now_notice != notice {
            notice = now_notice.clone();
            emit(Event::Notice(now_notice));
        }
        let skip = shared.skip.lock().ok().and_then(|s| s.clone());
        let ready = devices.iter().find(|(d, st)| {
            st == "device"
                && skip.as_deref() != Some(d.as_str())
                && !fails.iter().any(|(s, n, t)| s == d && (*n >= 3 || Instant::now() < *t))
        });
        if let Some((serial, _)) = ready.cloned() {
            log(&format!("Android: verbinde mit {serial}"));
            match session(&opts, now_ns, &serial, &shared, &emit, &pcm, &log) {
                Ok(()) => {
                    log("Android: Verbindung beendet");
                    fails.retain(|(s, _, _)| *s != serial);
                }
                Err(e) => {
                    log(&format!("Android: {e}"));
                    let n = fails.iter().find(|(s, _, _)| *s == serial).map(|f| f.1).unwrap_or(0) + 1;
                    fails.retain(|(s, _, _)| *s != serial);
                    fails.push((serial.clone(), n, Instant::now() + Duration::from_secs(3 * n as u64)));
                    if n >= 3 {
                        emit(Event::Notice(Some("Android: Spiegeln klappt nicht. Handy entsperren und neu einstecken".into())));
                        notice = Some(String::new());
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1500));
    }
}

fn read_u32(s: &mut impl Read) -> io::Result<u32> {
    let mut b = [0u8; 4];
    s.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}

/// Eine Spiegel-Sitzung. Ok = sauber beendet (getrennt/ausgesteckt), Err = kam nicht zustande.
#[allow(clippy::too_many_arguments)]
fn session(opts: &Options, now_ns: Clock, serial: &str, shared: &Shared, emit: &Emit, pcm: &Pcm, log: &Log) -> io::Result<()> {
    let tools = &opts.tools;
    run(adb(&tools.adb).args(["-s", serial, "push"]).arg(&tools.server).arg(DEVICE_JAR))?;
    let scid = (now_ns() as u32 ^ std::process::id().rotate_left(16)) & 0x7fff_ffff;
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let tunnel = format!("tcp:{port}");
    run(adb(&tools.adb).args(["-s", serial, "forward", &tunnel, &format!("localabstract:scrcpy_{scid:08x}")]))?;
    let mut child = ServerProcess(
        adb(&tools.adb)
            .args(["-s", serial, "shell"])
            .arg(format!("CLASSPATH={DEVICE_JAR}"))
            .args(["app_process", "/", "com.genymobile.scrcpy.Server", SERVER_VERSION])
            .arg(format!("scid={scid:08x}"))
            .args(["log_level=info", "tunnel_forward=true", "control=false", "video_codec=h264", "audio_codec=raw"])
            .arg(format!("max_fps={}", opts.max_fps))
            .arg(format!("max_size={}", opts.max_size))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    for pipe in [child.0.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>), child.0.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)]
        .into_iter()
        .flatten()
    {
        let log = log.clone();
        let _ = std::thread::Builder::new().name("android-log".into()).spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    log(&format!("[scrcpy] {}", line.trim()));
                }
            }
        });
    }
    let result = stream(now_ns, serial, port, shared, emit, pcm, &mut child);
    if let Ok(mut cur) = shared.current.lock() {
        *cur = None;
    }
    drop(child);
    let _ = adb(&tools.adb).args(["-s", serial, "forward", "--remove", &tunnel]).output();
    let had_video = result?;
    if had_video {
        emit(Event::Disconnected);
    }
    Ok(())
}

/// beendet den Server-Prozess auf jeden Fall
struct ServerProcess(Child);
impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Sockets öffnen und Bild/Ton lesen. Gibt zurück, ob die App schon ein Handy angezeigt bekam.
#[allow(clippy::too_many_arguments)]
fn stream(
    now_ns: Clock,
    serial: &str,
    port: u16,
    shared: &Shared,
    emit: &Emit,
    pcm: &Pcm,
    child: &mut ServerProcess,
) -> io::Result<bool> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    // Der Server braucht kurz zum Starten: bis zu 10 s lang versuchen
    let mut video = None;
    for _ in 0..100 {
        if shared.stop.load(Ordering::SeqCst) {
            return Ok(false);
        }
        if let Ok(Some(st)) = child.0.try_wait() {
            return Err(io::Error::other(format!("scrcpy-Server beendet ({st})")));
        }
        if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(300)) {
            // Erstes Byte vom Handy: Server läuft wirklich (sonst nimmt nur ADB die Verbindung an)
            let mut dummy = [0u8; 1];
            if s.read_exact(&mut dummy).is_ok() {
                video = Some(s);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut video = video.ok_or_else(|| io::Error::other("scrcpy-Server meldet sich nicht"))?;
    let audio = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).ok();
    let _ = video.set_nodelay(true);
    if let Ok(mut cur) = shared.current.lock() {
        let mut socks: Vec<TcpStream> = video.try_clone().into_iter().collect();
        socks.extend(audio.as_ref().and_then(|a| a.try_clone().ok()));
        *cur = Some((serial.to_string(), socks));
    }
    let mut meta = [0u8; 64];
    video.set_read_timeout(Some(Duration::from_secs(10)))?;
    video.read_exact(&mut meta)?;
    let name = String::from_utf8_lossy(&meta).trim_end_matches('\0').trim().to_string();
    let codec = read_u32(&mut video)?;
    if codec != CODEC_H264 {
        return Err(io::Error::other(format!("Handy liefert kein H.264-Bild (Code {codec:#x})")));
    }
    video.set_read_timeout(None)?;
    emit(Event::Client {
        model: "Android".into(),
        name: if name.is_empty() { "Android-Handy".into() } else { name },
        device_id: serial.to_string(),
    });

    if let Some(a) = audio {
        let pcm = pcm.clone();
        let _ = std::thread::Builder::new().name("android-ton".into()).spawn(move || audio_loop(a, pcm));
    }

    let mut started = false;
    let mut config: Option<Vec<u8>> = None;
    let mut header = [0u8; 12];
    loop {
        if video.read_exact(&mut header).is_err() {
            return Ok(true); // getrennt, ausgesteckt oder Server beendet
        }
        if header[0] & 0x80 != 0 {
            // neue Aufnahme-Sitzung (z. B. Handy gedreht): Bildgröße
            let w = u32::from_be_bytes(header[4..8].try_into().unwrap());
            let h = u32::from_be_bytes(header[8..12].try_into().unwrap());
            if !started {
                started = true;
                emit(Event::Connected);
                emit(Event::Codec { h265: false, width: w.min(u16::MAX as u32) as u16, height: h.min(u16::MAX as u32) as u16 });
            }
            continue;
        }
        let pts_flags = u64::from_be_bytes(header[0..8].try_into().unwrap());
        let size = u32::from_be_bytes(header[8..12].try_into().unwrap()) as usize;
        if size > 32 << 20 {
            return Err(io::Error::other("ungültiges Paket vom Handy"));
        }
        let mut data = vec![0u8; size];
        if video.read_exact(&mut data).is_err() {
            return Ok(true);
        }
        if pts_flags & (1 << 62) != 0 {
            config = Some(data); // SPS/PPS: vor das nächste Bild setzen
            continue;
        }
        if let Some(mut c) = config.take() {
            c.extend_from_slice(&data);
            data = c;
        }
        let pts_us = pts_flags & ((1 << 61) - 1);
        emit(Event::Video { arrival_ns: now_ns(), remote_ns: pts_us * 1000 + 1, data });
    }
}

/// Ton: PCM 48 kHz Stereo → 44,1 kHz (Format der Wiedergabe)
fn audio_loop(mut s: TcpStream, pcm: Pcm) {
    let Ok(codec) = read_u32(&mut s) else { return };
    if codec != CODEC_RAW {
        return; // 0 = Ton nicht möglich (Android unter 11)
    }
    let mut rs = Resampler::default();
    let mut header = [0u8; 12];
    loop {
        if s.read_exact(&mut header).is_err() {
            return;
        }
        let size = u32::from_be_bytes(header[8..12].try_into().unwrap()) as usize;
        if size > 4 << 20 {
            return;
        }
        let mut data = vec![0u8; size];
        if s.read_exact(&mut data).is_err() {
            return;
        }
        if u64::from_be_bytes(header[0..8].try_into().unwrap()) & (1 << 62) != 0 {
            continue;
        }
        let samples: Vec<i16> = data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let out = rs.process(&samples);
        if !out.is_empty() {
            pcm(out);
        }
    }
}

/// Lineares Umrechnen 48 kHz → 44,1 kHz (Stereo, verschachtelt)
#[derive(Default)]
struct Resampler {
    pos: f64,
    prev: [i16; 2],
}

impl Resampler {
    const STEP: f64 = 48_000.0 / 44_100.0;

    fn process(&mut self, input: &[i16]) -> Vec<i16> {
        let frames = input.len() / 2;
        if frames == 0 {
            return vec![];
        }
        // Bild 0 = letztes Bild des vorigen Pakets, danach die neuen
        let at = |i: usize, c: usize| -> f64 { if i == 0 { self.prev[c] as f64 } else { input[(i - 1) * 2 + c] as f64 } };
        let n = frames + 1;
        let mut out = Vec::with_capacity((frames as f64 / Self::STEP) as usize * 2 + 4);
        while self.pos + 1.0 < n as f64 {
            let i = self.pos as usize;
            let t = self.pos - i as f64;
            for c in 0..2 {
                out.push((at(i, c) * (1.0 - t) + at(i + 1, c) * t).round() as i16);
            }
            self.pos += Self::STEP;
        }
        self.pos -= (n - 1) as f64;
        self.prev = [input[(frames - 1) * 2], input[(frames - 1) * 2 + 1]];
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geraete_liste() {
        let d = parse_devices("R58M123\tdevice\nemulator-5554\tunauthorized\n");
        assert_eq!(d, vec![("R58M123".into(), "device".into()), ("emulator-5554".into(), "unauthorized".into())]);
    }

    #[test]
    fn umrechnen() {
        let mut r = Resampler::default();
        let mut total = 0;
        for _ in 0..100 {
            let input = vec![1000i16; 960 * 2]; // 20 ms bei 48 kHz
            total += r.process(&input).len() / 2;
        }
        // 2 s → 88 200 Bilder bei 44,1 kHz (±1)
        assert!((total as i64 - 88_200).abs() <= 2, "{total}");
    }
}
