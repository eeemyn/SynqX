//! Ein Handy spiegeln: scrcpy-Server starten, Bild und Ton lesen, Leitung überwachen.
//!
//! Reißt die Verbindung ab, bleibt das letzte Bild stehen und dasselbe Handy wird sofort wieder gesucht,
//! egal ob es per USB oder WLAN zurückkommt. Für die App ist das eine einzige Spiegelung mit einem
//! Aussetzer (`Event::Stall`), genau wie beim iPhone.

use std::io::{self, BufRead, BufReader, Read};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use airplay::lang::tr;

use crate::lage::Lage;
use crate::ton::Resampler;
use crate::{adb, list_devices, lock, Active, Config, Ctx, End, Event, Phone, DEVICE_JAR, SERVER_VERSION};

const CODEC_H264: u32 = 0x6832_3634;
const CODEC_RAW: u32 = 0x0072_6177;

/// Datenrate fürs Bild (Bit/s). scrcpy nimmt sonst 8 Mbit/s, das ist bei 2160 Zeilen sichtbar unscharf.
const RATE_USB: u32 = 20_000_000;
const RATE_WIFI: u32 = 12_000_000;
/// darunter wird bei langsamer Leitung nicht mehr gesenkt
const RATE_MIN: u32 = 3_000_000;

/// So lange ohne ein Byte vom Handy, dann nachfragen, ob es noch da ist (ein stehendes Bild schickt nichts)
const QUIET: Duration = Duration::from_millis(2500);
const PROBE: Duration = Duration::from_millis(2500);

/// Einstellungen für einen Start des scrcpy-Servers
#[derive(Clone, Debug, PartialEq)]
struct Params {
    fps: u32,
    size: u32,
    rate: u32,
    audio: bool,
    stay_awake: bool,
}

/// Manche Handys kommen mit einzelnen Einstellungen nicht zurecht. Nach jedem Fehlversuch wird es
/// einfacher probiert; danach abwechselnd ganz normal (Handy war evtl. nur gesperrt) und ganz einfach.
fn params(cfg: Config, wireless: bool, rate: Option<u32>, fails: u32) -> Params {
    let mut p = Params { fps: cfg.max_fps, size: cfg.max_size, rate: rate.unwrap_or(if wireless { RATE_WIFI } else { RATE_USB }), audio: true, stay_awake: true };
    if fails >= 2 && !(fails >= 4 && fails.is_multiple_of(2)) {
        p.rate = p.rate.min(8_000_000);
        p.fps = p.fps.min(60);
        p.stay_awake = false;
        p.audio = fails < 3;
        if fails >= 5 {
            p.rate = p.rate.min(4_000_000);
            p.size = if p.size == 0 { 1280 } else { p.size.min(1280) };
        }
    }
    p
}

/// Aussetzer nur bei Änderung melden
struct Stall<'a> {
    ctx: &'a Ctx,
    on: Mutex<bool>,
}

impl Stall<'_> {
    fn set(&self, on: bool) {
        let mut cur = lock(&self.on);
        if *cur != on {
            *cur = on;
            (self.ctx.emit)(Event::Stall(on));
        }
    }
}

/// Handy spiegeln, bis es getrennt wird oder nicht mehr zu erreichen ist.
/// Err = kam gar nicht erst zustande. `fails`: bisherige Fehlversuche mit diesem Handy.
pub(crate) fn mirror(ctx: &Ctx, first: Phone, fails: u32) -> io::Result<()> {
    *lock(&ctx.active) = Some(Active { id: first.info.id.clone(), run: 0, end: None });
    // Hat in genau diesem Moment ein iPhone angefangen, lief `Android::hold` noch ins Leere: warten statt mitspiegeln
    if ctx.hold.load(Ordering::SeqCst) {
        *lock(&ctx.active) = None;
        return Ok(());
    }
    let stall = Stall { ctx, on: Mutex::new(false) };
    let mut shown = false;
    let res = keep_going(ctx, first, fails, &stall, &mut shown);
    *lock(&ctx.active) = None;
    ctx.urgent.store(false, Ordering::SeqCst);
    // Die App hat das Handy schon angezeigt: immer abmelden, sonst bliebe sie mit stehendem Bild „verbunden“
    if shown {
        (ctx.emit)(Event::Disconnected);
    }
    res
}

fn keep_going(ctx: &Ctx, first: Phone, fails: u32, stall: &Stall, shown: &mut bool) -> io::Result<()> {
    let mut phone = first;
    let mut rate = None;
    // Fehlstarts in Folge, seit das Handy schon einmal zu sehen war
    let mut bad = 0u32;
    let mut down: Option<Instant> = None;
    loop {
        let p = params(*lock(&ctx.cfg), phone.wireless, rate, fails + bad);
        (ctx.log)(&format!(
            "Android: verbinde mit {} ({}, {} Bilder/s, Größe {}, {:.0} Mbit/s{})",
            phone.serial,
            if phone.wireless { "WLAN" } else { "USB" },
            p.fps,
            p.size,
            p.rate as f32 / 1e6,
            if p.audio { "" } else { ", ohne Ton" }
        ));
        let begin = Instant::now();
        let res = session(ctx, &phone, &p, stall, shown);
        let end = lock(&ctx.active).as_mut().and_then(|a| a.end.take());
        if ctx.stopped() || end.is_some_and(End::stops) {
            return Ok(());
        }
        let planned = end.is_some_and(End::planned);
        let frames = matches!(res, Ok(true));
        if !*shown {
            // noch nie ein Bild: der Aufrufer versucht es mit wachsender Pause erneut
            return match res {
                Err(e) => Err(e),
                Ok(_) if planned => Ok(()),
                Ok(_) => Err(io::Error::other("kein Bild vom Handy")),
            };
        }
        if let Err(e) = &res {
            (ctx.log)(&format!("Android: {e}"));
        }
        if frames {
            down = None;
        }
        // bricht es immer gleich wieder ab, irgendwann aufhören
        bad = if frames && (planned || begin.elapsed() > Duration::from_secs(5)) { 0 } else { bad + 1 };
        if bad >= 5 {
            return Err(io::Error::other("Verbindung bricht immer wieder ab"));
        }
        match end {
            Some(End::Slow) => {
                rate = Some((p.rate / 10 * 6).max(RATE_MIN));
                (ctx.log)("Android: Leitung zu langsam, weiter mit weniger Datenrate");
            }
            Some(End::Usb) => {
                rate = None;
                (ctx.log)("Android: Kabel eingesteckt, wechsle von WLAN auf USB");
            }
            Some(End::Restart) => (ctx.log)("Android: Übertragung wird neu angesetzt"),
            _ => {
                (ctx.log)("Android: Verbindung unterbrochen, suche das Handy wieder");
                stall.set(true);
            }
        }
        let since = *down.get_or_insert_with(Instant::now);
        ctx.urgent.store(true, Ordering::SeqCst);
        if !planned {
            // ADB kurz Zeit geben, ein abgezogenes Kabel zu bemerken
            std::thread::sleep(Duration::from_millis(400) * (bad + 1));
        }
        let Some(next) = find_again(ctx, &phone, since) else {
            (ctx.log)(&format!("Android: {} ist weg", phone.info.name.as_deref().unwrap_or("Handy")));
            return Ok(());
        };
        if next.wireless != phone.wireless {
            rate = None;
            (ctx.log)(if next.wireless { "Android: weiter über WLAN" } else { "Android: weiter über USB" });
        }
        phone = next;
    }
}

/// Dasselbe Handy wieder finden (USB zuerst). None = aufgegeben oder vom Nutzer getrennt
fn find_again(ctx: &Ctx, phone: &Phone, since: Instant) -> Option<Phone> {
    // Kabel gezogen und kein WLAN eingerichtet: nicht lange ein altes Bild zeigen
    let wifi = phone.wireless || lock(&ctx.seen_wifi).contains(&phone.info.id);
    let grace = Duration::from_secs(match (phone.wireless, wifi) {
        (true, _) => 20,
        (false, true) => 12,
        (false, false) => 5,
    });
    let mut restarted = false;
    loop {
        if ctx.stopped() || lock(&ctx.active).as_ref().is_none_or(|a| a.end.is_some_and(End::stops)) {
            return None;
        }
        match list_devices() {
            Ok(devices) => {
                if let Some(p) = ctx.phones(&devices).into_iter().find(|p| p.info.id == phone.info.id) {
                    return Some(p);
                }
            }
            // der ADB-Dienst selbst ist weg (z. B. „adb kill-server“ eines anderen Programms): einmal neu starten
            Err(e) if !restarted => {
                restarted = true;
                (ctx.log)(&format!("Android: ADB antwortet nicht ({e}), starte neu"));
                if let Err(e) = crate::start_server(ctx) {
                    (ctx.log)(&format!("Android: ADB startet nicht ({e})"));
                }
            }
            Err(_) => {}
        }
        if since.elapsed() > grace {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Räumt nach einer Übertragung auf dem PC und dem Handy auf, egal wie sie endet
struct Cleanup<'a> {
    serial: &'a str,
    port: u16,
    server: TcpStream,
    done: Arc<AtomicBool>,
}

impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        // Der Server auf dem Handy beendet sich, sobald seine Leitung zu ist (und stellt „Wach bleiben“ zurück)
        let _ = self.server.shutdown(Shutdown::Write);
        adb::remove_forward(self.serial, self.port);
    }
}

/// Eine Übertragung. Ok(true) = es kamen Bilder, Ok(false) = vorher beendet, Err = kam nicht zustande.
fn session(ctx: &Ctx, phone: &Phone, p: &Params, stall: &Stall, shown: &mut bool) -> io::Result<bool> {
    let serial = phone.serial.as_str();
    let run = {
        let mut a = lock(&ctx.active);
        let Some(a) = a.as_mut().filter(|a| a.end.is_none()) else { return Ok(false) };
        a.run += 1;
        a.run
    };
    let step = |what: &str, e: io::Error| io::Error::new(e.kind(), format!("{what}: {e}"));
    let jar = std::fs::read(&ctx.tools.server).map_err(|e| step("scrcpy-Server fehlt", e))?;
    // Jedes Mal neu: Der Server löscht seine Datei nach dem Start selbst vom Handy
    adb::push(serial, &jar, DEVICE_JAR, Duration::from_secs(10)).map_err(|e| step("Übertragen aufs Handy", e))?;
    let scid = crate::random() as u32 & 0x7fff_ffff;
    let cmd = format!(
        "shell:CLASSPATH={DEVICE_JAR} app_process / com.genymobile.scrcpy.Server {SERVER_VERSION} scid={scid:08x} log_level=verbose \
         tunnel_forward=true control=false video_codec=h264 audio={} audio_codec=raw max_fps={} max_size={} video_bit_rate={} stay_awake={}",
        p.audio, p.fps, p.size, p.rate, p.stay_awake
    );
    let server = adb::device(serial, &cmd, Duration::from_secs(10)).map_err(|e| step("scrcpy-Server startet nicht", e))?;
    // Ausgabe des Servers protokollieren; ihr Ende heißt: Server beendet
    let exited = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let lage = Lage::neu(ctx.emit.clone());
    {
        let (out, exited, log, done, lage) = (server.try_clone()?, exited.clone(), ctx.log.clone(), done.clone(), lage.clone());
        std::thread::Builder::new().name("android-log".into()).spawn(move || {
            let over = || done.load(Ordering::SeqCst);
            let Ok(out) = Line::new(out, &over, None) else { return };
            for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line);
                if !line.trim().is_empty() && !lage.zeile(&line) {
                    log(&format!("[scrcpy] {}", line.trim()));
                }
            }
            exited.store(true, Ordering::SeqCst);
        })?;
    }
    let port = match adb::forward(serial, &format!("localabstract:scrcpy_{scid:08x}"), Duration::from_secs(5)) {
        Ok(p) => p,
        Err(e) => {
            done.store(true, Ordering::SeqCst);
            let _ = server.shutdown(Shutdown::Write);
            return Err(step("Weiterleitung", e));
        }
    };
    lage.erfragen(serial);
    let _cleanup = Cleanup { serial, port, server, done: done.clone() };
    let bytes = AtomicU64::new(0);
    let gone = || ctx.stopped() || lock(&ctx.active).as_ref().is_none_or(|a| a.end.is_some());

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    // Der Server braucht kurz zum Starten: bis zu 10 s lang versuchen
    let begin = Instant::now();
    let video = loop {
        if gone() {
            return Ok(false);
        }
        if exited.load(Ordering::SeqCst) {
            return Err(io::Error::other("scrcpy-Server hat sich beendet"));
        }
        if begin.elapsed() > Duration::from_secs(10) {
            return Err(io::Error::other("scrcpy-Server meldet sich nicht"));
        }
        if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
            // Erstes Byte vom Handy: Server läuft wirklich (sonst nimmt nur ADB die Verbindung an).
            // Kommt gar nichts, nicht nochmal verbinden: Der Server hielte die zweite Leitung für den Ton.
            s.set_read_timeout(Some(Duration::from_secs(8)))?;
            match s.read_exact(&mut [0u8; 1]) {
                Ok(()) => break s,
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    return Err(io::Error::other("Handy antwortet nicht"));
                }
                Err(_) => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let audio = if p.audio { Some(TcpStream::connect_timeout(&addr, Duration::from_secs(2))?) } else { None };
    let _ = video.set_nodelay(true);
    let over = || done.load(Ordering::SeqCst) || ctx.stopped() || lock(&ctx.active).as_ref().is_none_or(|a| a.run != run || a.end.is_some());
    let mut video = Line::new(video, &over, Some(Duration::from_secs(10)))?;
    let audio = audio.map(|a| Line::new(a, &over, None)).transpose()?;
    let mut meta = [0u8; 64];
    video.read_exact(&mut meta).map_err(|e| step("keine Antwort vom scrcpy-Server", e))?;
    let codec = read_u32(&mut video).map_err(|e| step("kein Bild vom Handy", e))?;
    if codec != CODEC_H264 {
        return Err(io::Error::other(format!("Handy liefert kein H.264-Bild (Code {codec:#x})")));
    }
    let model = String::from_utf8_lossy(&meta).trim_end_matches('\0').trim().to_string();
    let name = phone.info.name.clone().or(Some(model).filter(|m| !m.is_empty())).unwrap_or_else(|| tr("Android-Handy", "Android phone").into());

    std::thread::scope(|sc| {
        let bytes = &bytes;
        if let Some(a) = audio {
            sc.spawn(move || audio_loop(ctx, a, bytes));
        }
        sc.spawn(|| guard(ctx, phone, run, bytes, &done, stall));
        let res = video_loop(ctx, &mut video, phone, &name, run, p.rate, bytes, stall, shown, &lage);
        // Wächter und Ton-Thread beenden, bevor es weitergeht
        done.store(true, Ordering::SeqCst);
        res
    })
}

fn read_u32(s: &mut impl Read) -> io::Result<u32> {
    let mut b = [0u8; 4];
    s.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}

/// Leitung zum Handy, die mit der Übertragung endet: Wer liest, schaut selbst regelmäßig nach, ob sie vorbei ist.
/// Niemals eine Leitung zum Lesen abschalten (`Shutdown::Read`/`Both`), auf der ein anderer Thread gerade liest:
/// Unter Windows kehrt dessen Lesen manchmal nie zurück, auch nicht mit Zeitgrenze. Dann hing die ganze Verbindung.
struct Line<'a> {
    s: TcpStream,
    /// Übertragung beendet?
    over: &'a (dyn Fn() -> bool + Sync),
    /// so lange darf gar nichts kommen (None = unbegrenzt, z. B. bei stehendem Bild)
    limit: Option<Duration>,
}

impl<'a> Line<'a> {
    fn new(s: TcpStream, over: &'a (dyn Fn() -> bool + Sync), limit: Option<Duration>) -> io::Result<Self> {
        s.set_read_timeout(Some(Duration::from_millis(100)))?;
        Ok(Self { s, over, limit })
    }
}

impl Read for Line<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let begin = Instant::now();
        loop {
            if (self.over)() {
                return Ok(0);
            }
            // nur nachsehen: Läuft dabei die Zeit ab, geht nichts verloren
            match self.s.peek(&mut [0u8; 1]) {
                Ok(_) => return self.s.read(buf),
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if self.limit.is_some_and(|l| begin.elapsed() > l) {
                        return Err(e);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// Bild lesen, bis die Leitung zu ist
#[allow(clippy::too_many_arguments)]
fn video_loop(ctx: &Ctx, video: &mut Line, phone: &Phone, name: &str, run: u64, rate: u32, bytes: &AtomicU64, stall: &Stall, shown: &mut bool, lage: &Lage) -> io::Result<bool> {
    let mut frames = false;
    let mut size = (0u32, 0u32);
    let mut config: Option<Vec<u8>> = None;
    let mut lag = Lag::default();
    let mut header = [0u8; 12];
    loop {
        if let Err(e) = video.read_exact(&mut header) {
            // vor dem ersten Bild ist das ein Fehler (Encoder startet nicht), danach: getrennt oder ausgesteckt
            return if frames || lock(&ctx.active).as_ref().is_none_or(|a| a.end.is_some()) { Ok(frames) } else { Err(io::Error::new(e.kind(), "kein Bild vom Handy")) };
        }
        bytes.fetch_add(12, Ordering::Relaxed);
        if header[0] & 0x80 != 0 {
            // neue Aufnahme (auch wenn das Handy gedreht wurde): Bildgröße
            size = (u32::from_be_bytes(header[4..8].try_into().unwrap()), u32::from_be_bytes(header[8..12].try_into().unwrap()));
            continue;
        }
        let pts_flags = u64::from_be_bytes(header[0..8].try_into().unwrap());
        let len = u32::from_be_bytes(header[8..12].try_into().unwrap()) as usize;
        if len > 32 << 20 {
            return Err(io::Error::other("ungültiges Paket vom Handy"));
        }
        let mut data = vec![0u8; len];
        if !read_counted(video, &mut data, bytes) {
            return Ok(frames);
        }
        if pts_flags & (1 << 62) != 0 {
            config = Some(data); // SPS/PPS: vor das nächste Bild setzen
            continue;
        }
        if let Some(mut c) = config.take() {
            c.extend_from_slice(&data);
            data = c;
        }
        if !frames {
            frames = true;
            // ab jetzt überwacht der Wächter die Leitung (ein stehendes Bild schickt lange nichts)
            video.limit = None;
            if !*shown {
                *shown = true;
                (ctx.emit)(Event::Client { model: phone.info.model.clone(), name: name.to_string(), device_id: phone.serial.clone() });
                (ctx.emit)(Event::Connected);
                let px = |v: u32| v.min(u16::MAX as u32) as u16;
                (ctx.emit)(Event::Codec { h265: false, width: px(size.0), height: px(size.1) });
            }
            lage.frei();
            stall.set(false);
        }
        let pts_us = pts_flags & ((1 << 61) - 1);
        let arrival_ns = (ctx.now_ns)();
        (ctx.emit)(Event::Video { arrival_ns, remote_ns: pts_us * 1000 + 1, data });
        if lag.slow(arrival_ns, pts_us * 1000) && rate > RATE_MIN {
            ctx.end(Some(run), End::Slow);
        }
    }
}

/// Wie `read_exact`, zählt aber jedes Stück mit: Ein großes Bild über schwaches WLAN ist kein Stillstand
fn read_counted(s: &mut Line, buf: &mut [u8], bytes: &AtomicU64) -> bool {
    let mut at = 0;
    while at < buf.len() {
        match s.read(&mut buf[at..]) {
            Ok(n) if n > 0 => {
                at += n;
                bytes.fetch_add(n as u64, Ordering::Relaxed);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            _ => return false,
        }
    }
    true
}

/// Erkennt, ob sich Bilder auf dem Weg stauen: Ankunft minus Aufnahmezeit wächst gegenüber dem besten Wert.
/// Einzelne Ruckler zählen nicht, erst wenn drei Sekunden lang kein Bild mehr pünktlich ist.
#[derive(Default)]
struct Lag {
    best: Option<i64>,
    /// Beginn, kleinste Verzögerung und Anzahl der Bilder in der laufenden Sekunde
    window: Option<(u64, i64, u32)>,
    late: u32,
}

impl Lag {
    const LIMIT_NS: i64 = 500_000_000;

    fn slow(&mut self, arrival_ns: u64, taken_ns: u64) -> bool {
        let d = arrival_ns as i64 - taken_ns as i64;
        let (start, min, n) = self.window.get_or_insert((arrival_ns, d, 0));
        *min = (*min).min(d);
        *n += 1;
        if arrival_ns.saturating_sub(*start) < 1_000_000_000 {
            return false;
        }
        let (min, n) = (*min, *n);
        self.window = None;
        let best = *self.best.get_or_insert(min);
        self.best = Some(best.min(min));
        // wenige Bilder (fast stehendes Bild) sagen nichts über die Leitung
        self.late = if n >= 5 && min - best > Self::LIMIT_NS { self.late + 1 } else { 0 };
        self.late >= 3
    }
}

/// Wächter: merkt, wenn das Handy nicht mehr antwortet (WLAN weg) oder ein Kabel eingesteckt wird
fn guard(ctx: &Ctx, phone: &Phone, run: u64, bytes: &AtomicU64, done: &AtomicBool, stall: &Stall) {
    let mut seen = 0u64;
    let mut quiet = Instant::now();
    let mut misses = 0u32;
    let mut absent = 0u32;
    let mut look = Instant::now();
    while !done.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
        let now = bytes.load(Ordering::Relaxed);
        if now != seen {
            seen = now;
            quiet = Instant::now();
            if misses > 0 {
                misses = 0;
                stall.set(false);
            }
        }
        if look.elapsed() > Duration::from_secs(1) {
            look = Instant::now();
            // antwortet der ADB-Dienst selbst nicht, merkt es die Leitung
            let Ok(devices) = list_devices() else { continue };
            let here = devices.iter().any(|(d, st)| *d == phone.serial && st == "device");
            absent = if here { 0 } else { absent + 1 };
            if absent >= 2 {
                ctx.end(Some(run), End::Lost);
                return;
            }
            if phone.wireless {
                let usb = devices.iter().any(|(d, st)| st == "device" && !crate::is_wireless(d) && ctx.info(d).is_some_and(|i| i.id == phone.info.id));
                if usb {
                    ctx.end(Some(run), End::Usb);
                    return;
                }
            }
        }
        if quiet.elapsed() > QUIET {
            if adb::shell(&phone.serial, "echo ok", PROBE).is_ok() {
                quiet = Instant::now(); // Bild steht nur still
                if misses > 0 {
                    misses = 0;
                    stall.set(false);
                }
                continue;
            }
            if done.load(Ordering::SeqCst) || bytes.load(Ordering::Relaxed) != seen {
                continue;
            }
            misses += 1;
            if misses == 1 {
                (ctx.log)("Android: Handy antwortet nicht");
                stall.set(true);
            }
            if misses >= 3 {
                if phone.wireless {
                    // ADB merkt eine tote WLAN-Verbindung oft erst nach Minuten: abmelden, damit neu verbunden wird
                    let _ = adb::host(&format!("host:disconnect:{}", phone.serial), Duration::from_secs(3));
                }
                ctx.end(Some(run), End::Lost);
                return;
            }
        }
    }
}

/// Ton: PCM 48 kHz Stereo → 44,1 kHz (Format der Wiedergabe)
fn audio_loop(ctx: &Ctx, mut s: Line, bytes: &AtomicU64) {
    match read_u32(&mut s) {
        Ok(CODEC_RAW) => {}
        Ok(_) => return (ctx.log)("Android: Das Handy liefert keinen Ton (geht ab Android 11)"),
        Err(_) => return,
    }
    let mut rs = Resampler::default();
    let mut header = [0u8; 12];
    while s.read_exact(&mut header).is_ok() {
        let len = u32::from_be_bytes(header[8..12].try_into().unwrap()) as usize;
        if len > 4 << 20 {
            return;
        }
        let mut data = vec![0u8; len];
        if !read_counted(&mut s, &mut data, bytes) {
            return;
        }
        if header[0] & 0x40 != 0 {
            continue; // Konfiguration, kein Ton
        }
        let samples: Vec<i16> = data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let out = rs.process(&samples);
        if !out.is_empty() {
            (ctx.pcm)(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Info, Pairing, Tools};
    use std::io::Write;

    #[test]
    fn nach_fehlversuchen_einfacher() {
        let cfg = Config { max_fps: 120, max_size: 2160 };
        let normal = params(cfg, false, None, 0);
        assert_eq!((normal.rate, normal.audio, normal.stay_awake), (RATE_USB, true, true));
        assert_eq!(params(cfg, false, None, 1), normal);
        assert_eq!((params(cfg, false, None, 2).rate, params(cfg, false, None, 2).audio), (8_000_000, true));
        assert!(!params(cfg, false, None, 3).audio);
        assert_eq!(params(cfg, false, None, 4), normal);
        assert_eq!(params(cfg, false, None, 5).size, 1280);
        assert_eq!(params(cfg, true, None, 0).rate, RATE_WIFI);
        // schon gesenkte Datenrate wird nicht wieder erhöht
        assert_eq!(params(cfg, true, Some(RATE_MIN), 2).rate, RATE_MIN);
    }

    /// iPhone fängt an, während das Android-Handy gerade verbunden werden soll: warten, nicht nebenher mitlaufen
    #[test]
    fn iphone_kommt_dazwischen() {
        let events = std::sync::Arc::new(Mutex::new(0));
        let seen = events.clone();
        let ctx = Ctx {
            tools: Tools { adb: "gibt-es-nicht".into(), server: "gibt-es-nicht".into() },
            now_ns: || 0,
            emit: std::sync::Arc::new(move |_| *lock(&seen) += 1),
            pcm: std::sync::Arc::new(|_| ()),
            log: std::sync::Arc::new(|t| panic!("sollte gar nicht erst verbinden: {t}")),
            stop: Default::default(),
            hold: AtomicBool::new(true),
            urgent: Default::default(),
            started_server: Default::default(),
            cfg: Mutex::new(Config { max_fps: 60, max_size: 1920 }),
            pairing: Mutex::new(Pairing::None),
            active: Default::default(),
            skip: Default::default(),
            notice: Default::default(),
            infos: Default::default(),
            seen_wifi: Default::default(),
        };
        let phone = Phone { serial: "x".into(), info: Info { id: "x".into(), name: None, model: "Android".into() }, wireless: false };
        assert!(mirror(&ctx, phone, 0).is_ok());
        assert!(lock(&ctx.active).is_none());
        assert_eq!(*lock(&events), 0);
    }

    /// Gegenstelle hält die Leitung offen und schickt nichts mehr: Lesen endet trotzdem, wenn die Übertragung vorbei ist
    #[test]
    fn lesen_endet_ohne_gegenstelle() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let s = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (mut phone, _) = l.accept().unwrap();
        let done = AtomicBool::new(false);
        let over = || done.load(Ordering::SeqCst);
        let mut line = Line::new(s, &over, None).unwrap();
        std::thread::scope(|sc| {
            sc.spawn(|| {
                // ein Stück vor und eins nach einer Pause: nichts darf verloren gehen
                phone.write_all(b"ab").unwrap();
                std::thread::sleep(Duration::from_millis(500));
                phone.write_all(b"cd").unwrap();
                std::thread::sleep(Duration::from_millis(300));
                done.store(true, Ordering::SeqCst);
            });
            let mut b = [0u8; 4];
            line.read_exact(&mut b).unwrap();
            assert_eq!(&b, b"abcd");
            assert_eq!(line.read(&mut b).unwrap(), 0);
        });
        line.limit = Some(Duration::from_millis(300));
        done.store(false, Ordering::SeqCst);
        assert!(line.read(&mut [0u8; 1]).is_err());
    }

    /// Verzögerungen (ms) mit 50 Bildern/s einspielen; Sekunde, in der „zu langsam“ gemeldet wird
    fn slow_after(delay: impl Fn(u64) -> u64) -> Option<u64> {
        let mut l = Lag::default();
        (0..60 * 50).find(|i| {
            let taken = 1_000_000_000 + i * 20_000_000;
            l.slow(taken + delay(i * 20) * 1_000_000, taken)
        }).map(|i| i / 50)
    }

    #[test]
    fn stau_erkennen_ruckler_nicht() {
        assert_eq!(slow_after(|_| 30), None);
        // jede Sekunde ein Ruckler von 900 ms
        assert_eq!(slow_after(|ms| if ms % 1000 < 100 { 900 } else { 30 }), None);
        // ein einzelner Aussetzer von 2 s
        assert_eq!(slow_after(|ms| if (5000..7000).contains(&ms) { 7000 - ms } else { 30 }), None);
        // Stau: jede Sekunde 200 ms mehr Rückstand
        assert!(slow_after(|ms| ms / 5).is_some_and(|s| s < 10));
    }
}
