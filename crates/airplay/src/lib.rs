//! AirPlay-Empfang (WLAN) für SynqX.
//!
//! Startet das Hilfsprogramm `airplay-bridge.exe` (UxPlay-Protokollkern, siehe `bridge/`)
//! und liest dessen Nachrichten von stdout. Bild und Ereignisse gehen an `on_event`,
//! Ton (PCM) direkt an `on_pcm`, damit er nicht auf die Oberfläche warten muss.

use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

#[derive(Debug, Clone)]
pub struct Options {
    pub bridge: PathBuf,
    pub name: String,
    pub data_dir: PathBuf,
    pub pin: bool,
    pub size: (u32, u32),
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
}

pub struct Bridge {
    child: Child,
    _stdin: Option<ChildStdin>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // stdin schließen → Hilfsprogramm beendet sich sauber; sonst hart beenden
        self._stdin.take();
        for _ in 0..20 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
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
        let stdout = child.stdout.take().unwrap();
        let stdin = child.stdin.take();
        std::thread::Builder::new()
            .name("airplay".into())
            .spawn(move || {
                let reason = match read_loop(stdout, &on_event, &on_pcm) {
                    Ok(()) => "beendet".to_string(),
                    Err(e) => e.to_string(),
                };
                on_event(Event::Exited(reason));
            })?;
        Ok(Self { child, _stdin: stdin })
    }
}

fn read_loop<R: Read>(r: R, on_event: &dyn Fn(Event), on_pcm: &dyn Fn(Vec<i16>)) -> io::Result<()> {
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
                let mut parts = buf.split(|b| *b == 0).map(|s| String::from_utf8_lossy(s).into_owned());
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
            _ => {}
        }
    }
}

/// Sucht `airplay-bridge(.exe)`: neben der App, oder im Projektordner `bridge/build`
/// (macOS/Linux: `bridge/build-unix` aus `paket/unix-bauen.sh`).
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
