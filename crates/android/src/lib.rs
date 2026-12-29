//! Android-Spiegelung per USB für SynqX.
//!
//! Nutzt den Server von [scrcpy](https://github.com/Genymobile/scrcpy) (Apache-2.0): Er wird per ADB
//! aufs Handy geschoben und schickt Bild (H.264) und Ton (PCM, ab Android 11) zurück.
//! Die Steuerung ist abgeschaltet (`control=false`): Es wird nur gespiegelt.
//!
//! Voraussetzung am Handy: Entwickleroptionen → „USB-Debugging“ an, PC einmal bestätigen.
//! Kabellos (ab Android 11): „Kabelloses Debugging“ an, einmal per QR-Code aus der App koppeln.
//! Danach findet die App das Handy im WLAN von selbst (mDNS über ADB) und verbindet sich.
//!
//! Aufbau: `adb` spricht mit dem ADB-Dienst, `sitzung` spiegelt ein Handy (samt Wächter und Wiederverbinden),
//! `wlan` koppelt und verbindet kabellos, `ton` rechnet den Ton um. Hier: Suche nach Handys und Bedienung von außen.
//!
//! Die Ereignisse sind dieselben wie bei AirPlay, damit die App Bild und Ton gleich behandelt.

mod adb;
mod lage;
mod sitzung;
mod ton;
mod wlan;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use airplay::lang::tr;

pub use airplay::Event;

/// Muss genau zur mitgelieferten Datei `scrcpy-server` passen
pub const SERVER_VERSION: &str = "5.0.1";
const DEVICE_JAR: &str = "/data/local/tmp/synqx-scrcpy.jar";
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
    /// längste Bildseite in Pixeln (0 = volle Auflösung); mit H.264 höchstens 2304
    pub max_size: u32,
    /// H.265 benutzen, wenn das Handy es kann (nur, wenn der PC es flüssig dekodiert)
    pub h265: bool,
}

type Emit = Arc<dyn Fn(Event) + Send + Sync>;
type Pcm = Arc<dyn Fn(Vec<i16>) + Send + Sync>;
type Log = Arc<dyn Fn(&str) + Send + Sync>;
type Clock = fn() -> u64;

/// Stand des kabellosen Koppelns (für die Anzeige in der App)
#[derive(Clone, Debug, PartialEq)]
pub enum Pairing {
    None,
    /// QR-Code-Inhalt, wird angezeigt bis das Handy gekoppelt ist
    Waiting { qr: String, until: Instant },
    Done(String),
    Failed(String),
}

/// Warum eine laufende Übertragung beendet wird
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    /// Nutzer hat getrennt
    User,
    /// ein iPhone spiegelt gerade, Android wartet
    Hold,
    /// Handy antwortet nicht mehr
    Lost,
    /// Leitung zu langsam: mit weniger Datenrate weiter
    Slow,
    /// Kabel eingesteckt: vom WLAN auf USB wechseln
    Usb,
    /// neu ansetzen (Einstellungen geändert, neues Schlüsselbild gebraucht)
    Restart,
}

impl End {
    /// nahtlos weitermachen, ohne „Verbindung unterbrochen“ zu zeigen
    fn planned(self) -> bool {
        matches!(self, End::Slow | End::Usb | End::Restart)
    }
    fn stops(self) -> bool {
        matches!(self, End::User | End::Hold)
    }
}

/// Das Handy, das gerade gespiegelt wird (auch während des Wiederverbindens)
struct Active {
    id: String,
    /// laufende Nummer der Übertragung (ein alter Wächter darf keine neue beenden)
    run: u64,
    end: Option<End>,
}

/// Vom Nutzer getrenntes Handy: bleibt getrennt, bis es neu eingesteckt oder wieder erlaubt wird
struct Skip {
    id: String,
    /// USB-Anschlüsse dieses Handys, die seit dem Trennen durchgehend da sind
    usb: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Info {
    /// Seriennummer des Handys selbst (gleich, egal ob per USB oder WLAN verbunden)
    id: String,
    name: Option<String>,
    /// Kennung für den Geräterahmen (siehe `model_id`)
    model: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Phone {
    /// Kennung der Verbindung bei ADB
    serial: String,
    info: Info,
    wireless: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Config {
    max_fps: u32,
    max_size: u32,
    h265: bool,
}

/// Gemeinsamer Zustand aller Android-Threads
struct Ctx {
    tools: Tools,
    now_ns: Clock,
    emit: Emit,
    pcm: Pcm,
    log: Log,
    stop: AtomicBool,
    /// ein iPhone spiegelt: keine neue Übertragung beginnen
    hold: AtomicBool,
    /// Verbindung unterbrochen: im WLAN öfter nach dem Handy suchen
    urgent: AtomicBool,
    started_server: AtomicBool,
    cfg: Mutex<Config>,
    pairing: Mutex<Pairing>,
    active: Mutex<Option<Active>>,
    skip: Mutex<Option<Skip>>,
    notice: Mutex<Option<String>>,
    /// bekannte Verbindungen: Kennung → Handy
    infos: Mutex<HashMap<String, Info>>,
    /// Handys, die in dieser Sitzung schon kabellos verbunden waren
    seen_wifi: Mutex<Vec<String>>,
    /// Handy, dessen letzter Versuch mit H.265 noch kein Bild gebracht hat
    h265_failed: Mutex<Option<String>>,
    /// Handys, die nur mit H.264 ein Bild liefern
    only_h264: Mutex<Vec<String>>,
}

/// Sperre holen; ein abgestürzter anderer Thread soll Android nicht lahmlegen
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Ctx {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Laufende Übertragung beenden. `run`: nur, wenn es noch diese ist.
    fn end(&self, run: Option<u64>, end: End) {
        if let Some(a) = lock(&self.active).as_mut() {
            if run.is_some_and(|r| r != a.run) {
                return;
            }
            // Trennen durch den Nutzer nicht mehr überschreiben
            if !a.end.is_some_and(End::stops) {
                a.end = Some(end);
            }
        }
    }

    /// Hinweis auf dem Warte-Bildschirm setzen (nur bei Änderung melden)
    fn set_notice(&self, n: Option<String>) {
        let mut cur = lock(&self.notice);
        if *cur != n {
            *cur = n.clone();
            (self.emit)(Event::Notice(n));
        }
    }

    /// App wecken, damit sie den Stand des Koppelns abholt
    fn poke(&self) {
        (self.emit)(Event::Notice(lock(&self.notice).clone()));
    }

    /// Welches Handy steckt hinter dieser Verbindung? Einmal fragen, dann merken.
    fn info(&self, serial: &str) -> Option<Info> {
        if let Some(i) = lock(&self.infos).get(serial) {
            return Some(i.clone());
        }
        let cmd = "getprop ro.product.marketname; getprop ro.product.vendor.marketname; getprop ro.config.marketing_name; \
                   getprop ro.product.manufacturer; getprop ro.product.model; getprop ro.serialno; getprop ro.build.version.release";
        let text = adb::shell(serial, cmd, Duration::from_secs(4)).ok()?;
        let line = |i: usize| text.lines().nth(i).map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
        // Form des Bildschirms für den Rahmen. Eigene Anfrage: Klappt sie nicht, geht es mit einem üblichen Rahmen weiter.
        let form = "wm size; dumpsys -t 2 display 2>/dev/null | grep -o -E 'position=TopLeft, radius=[0-9]+|[0-9.]+ x [0-9.]+[)]? dpi' | head -n 40";
        let form = adb::shell(serial, form, Duration::from_secs(3)).unwrap_or_default();
        let info = Info { id: line(5).unwrap_or_else(|| serial.to_string()), name: pick_name(&text), model: model_id(line(3).as_deref().unwrap_or(""), &form) };
        (self.log)(&format!(
            "Android: {} (Android {}) gefunden, {}",
            info.name.as_deref().unwrap_or("Handy"),
            line(6).as_deref().unwrap_or("?"),
            if is_wireless(serial) { "WLAN" } else { "USB" }
        ));
        lock(&self.infos).insert(serial.to_string(), info.clone());
        Some(info)
    }

    /// Bereite Handys, USB vor WLAN
    fn phones(&self, devices: &[(String, String)]) -> Vec<Phone> {
        // abgesteckte vergessen: Unter derselben WLAN-Adresse kann später ein anderes Handy stecken
        lock(&self.infos).retain(|s, _| devices.iter().any(|(d, st)| d == s && st == "device"));
        let mut v: Vec<Phone> = devices
            .iter()
            .filter(|(_, st)| st == "device")
            .map(|(serial, _)| Phone {
                serial: serial.clone(),
                // Antwortet es (noch) nicht, trotzdem versuchen: Der Fehler wird dann gezählt und gemeldet
                info: self.info(serial).unwrap_or_else(|| Info { id: serial.clone(), name: None, model: "Android".into() }),
                wireless: is_wireless(serial),
            })
            .collect();
        v.sort_by_key(|p| p.wireless);
        let mut seen = lock(&self.seen_wifi);
        for p in v.iter().filter(|p| p.wireless) {
            if !seen.contains(&p.info.id) {
                seen.push(p.info.id.clone());
            }
        }
        v
    }
}

/// Kabellose Verbindungen heißen `192.168.2.50:37099` oder `adb-<Nummer>-<Zusatz>._adb-tls-connect._tcp`
fn is_wireless(serial: &str) -> bool {
    serial.contains("._adb-tls-connect") || serial.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok())
}

/// Wartet im Hintergrund auf Android-Handys und spiegelt das erste, das bereit ist.
pub struct Watcher {
    ctx: Arc<Ctx>,
}

impl Watcher {
    pub fn start(
        opts: Options,
        now_ns: Clock,
        on_event: impl Fn(Event) + Send + Sync + 'static,
        on_pcm: impl Fn(Vec<i16>) + Send + Sync + 'static,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        let ctx = Arc::new(Ctx {
            tools: opts.tools,
            now_ns,
            emit: Arc::new(on_event),
            pcm: Arc::new(on_pcm),
            log: Arc::new(log),
            stop: AtomicBool::new(false),
            hold: AtomicBool::new(false),
            urgent: AtomicBool::new(false),
            started_server: AtomicBool::new(false),
            cfg: Mutex::new(Config { max_fps: opts.max_fps, max_size: opts.max_size, h265: opts.h265 }),
            pairing: Mutex::new(Pairing::None),
            active: Mutex::new(None),
            skip: Mutex::new(None),
            notice: Mutex::new(None),
            infos: Mutex::new(HashMap::new()),
            seen_wifi: Mutex::new(vec![]),
            h265_failed: Mutex::new(None),
            only_h264: Mutex::new(vec![]),
        });
        let c = ctx.clone();
        let _ = std::thread::Builder::new().name("android".into()).spawn(move || watch(c));
        let c = ctx.clone();
        let _ = std::thread::Builder::new().name("android-wlan".into()).spawn(move || wlan::run(c));
        Watcher { ctx }
    }

    /// Kabelloses Koppeln starten: gibt den Inhalt für den QR-Code zurück.
    /// Am Handy: Entwickleroptionen → Kabelloses Debugging → „Gerät über QR-Code koppeln“.
    pub fn start_pairing(&self) -> String {
        let name = format!("SynqX-{:06x}", random() & 0xff_ffff);
        let pass = format!("{:010}", random() % 10_000_000_000);
        let qr = format!("WIFI:T:ADB;S:{name};P:{pass};;");
        *lock(&self.ctx.pairing) = Pairing::Waiting { qr: qr.clone(), until: Instant::now() + Duration::from_secs(180) };
        qr
    }

    pub fn cancel_pairing(&self) {
        *lock(&self.ctx.pairing) = Pairing::None;
    }

    pub fn pairing(&self) -> Pairing {
        lock(&self.ctx.pairing).clone()
    }

    /// Laufende Spiegelung beenden; dasselbe Handy erst nach erneutem Einstecken oder `resume` wieder verbinden.
    pub fn disconnect(&self) {
        let id = lock(&self.ctx.active).as_ref().map(|a| a.id.clone());
        if let Some(id) = id {
            let usb = lock(&self.ctx.infos).iter().filter(|(s, i)| i.id == id && !is_wireless(s)).map(|(s, _)| s.clone()).collect();
            *lock(&self.ctx.skip) = Some(Skip { id, usb });
            self.ctx.end(None, End::User);
        }
    }

    /// Wartet ein vom Nutzer getrenntes Handy darauf, wieder verbunden zu werden?
    pub fn paused(&self) -> bool {
        lock(&self.ctx.skip).is_some()
    }

    /// Getrenntes Handy wieder verbinden (ohne neu einzustecken)
    pub fn resume(&self) {
        *lock(&self.ctx.skip) = None;
    }

    /// true: Ein iPhone spiegelt, Android wartet (und kommt danach von selbst dran)
    pub fn hold(&self, on: bool) {
        if self.ctx.hold.swap(on, Ordering::SeqCst) != on && on {
            self.ctx.end(None, End::Hold);
        }
    }

    /// Bildrate, Größe und Videoformat ändern; wirkt sofort, eine laufende Spiegelung geht nahtlos weiter
    pub fn set_options(&self, max_fps: u32, max_size: u32, h265: bool) {
        let new = Config { max_fps, max_size, h265 };
        let changed = std::mem::replace(&mut *lock(&self.ctx.cfg), new) != new;
        if changed {
            self.ctx.end(None, End::Restart);
        }
    }

    /// Neues Schlüsselbild holen (Decoder wurde neu angelegt)
    pub fn refresh(&self) {
        self.ctx.end(None, End::Restart);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.ctx.stop.store(true, Ordering::SeqCst);
        self.ctx.end(None, End::User);
        // Den ADB-Dienst nur beenden, wenn ihn die App selbst gestartet hat
        // (sonst könnte das Setup bei einem Update adb.exe nicht ersetzen)
        if self.ctx.started_server.load(Ordering::SeqCst) {
            let _ = adb::command(&self.ctx.tools.adb, &["kill-server"], Duration::from_secs(3));
        }
    }
}

/// Zufallszahl aus dem Zufall des Betriebssystems (damit legt Rust seine Hash-Schlüssel an)
fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// Geräteliste vom ADB-Dienst: (Kennung, Zustand)
fn list_devices() -> std::io::Result<Vec<(String, String)>> {
    adb::host("host:devices", Duration::from_secs(3)).map(|t| parse_devices(&t))
}

/// QR-Code als Raster (Kantenlänge, Module zeilenweise; true = schwarz)
pub fn qr_matrix(text: &str) -> Option<(usize, Vec<bool>)> {
    let qr = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let n = qr.size();
    Some((n as usize, (0..n * n).map(|i| qr.get_module(i % n, i / n)).collect()))
}

fn parse_devices(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            // der Zustand kann Leerzeichen enthalten („no permissions (…)“ unter Linux)
            let (serial, state) = l.split_once(char::is_whitespace)?;
            (!serial.is_empty()).then(|| (serial.to_string(), state.trim().to_string()))
        })
        .collect()
}

/// Gilt „vom Nutzer getrennt“ noch? Endet, wenn das Handy ganz weg ist oder neu per USB eingesteckt wurde.
fn keep_skip(skip: &mut Skip, phones: &[Phone]) -> bool {
    let usb: Vec<&String> = phones.iter().filter(|p| p.info.id == skip.id && !p.wireless).map(|p| &p.serial).collect();
    if usb.iter().any(|s| !skip.usb.contains(s)) || !phones.iter().any(|p| p.info.id == skip.id) {
        return false;
    }
    skip.usb.retain(|s| usb.contains(&s));
    true
}

fn watch(ctx: Arc<Ctx>) {
    // ADB-Dienst nicht da (beim Start oder z. B. nach „adb kill-server“ eines anderen Programms):
    // starten, mit wachsender Wartezeit weiter versuchen
    let mut adb_down = 0u32;
    let mut adb_up = false;
    let mut adb_retry = Instant::now();
    let mut tracker = adb::Tracker::default();
    // Fehlversuche je Handy: (Kennung des Handys, Anzahl, nächster Versuch)
    let mut fails: Vec<(String, u32, Instant)> = vec![];
    while !ctx.stopped() {
        let devices = match list_devices() {
            Ok(d) => {
                if !adb_up {
                    let v = adb::host("host:version", Duration::from_secs(2)).unwrap_or_default();
                    (ctx.log)(&format!("Android: ADB bereit (Protokoll {v})"));
                }
                adb_up = true;
                adb_down = 0;
                d
            }
            Err(e) => {
                // selbst starten (nicht nebenbei durch ein anderes adb-Kommando), damit ihn die App beim
                // Beenden wieder stoppt und ein Update adb.exe ersetzen kann
                if ctx.stopped() {
                    break; // App wird beendet (stoppt den Dienst gerade selbst)
                }
                if Instant::now() >= adb_retry {
                    if adb_up {
                        (ctx.log)(&format!("Android: ADB antwortet nicht ({e}), starte neu"));
                    }
                    adb_up = false;
                    adb_down += 1;
                    if let Err(e) = start_server(&ctx) {
                        (ctx.log)(&format!("Android: ADB startet nicht ({e}, Versuch {adb_down})"));
                    }
                    adb_retry = Instant::now() + retry_delay(adb_down);
                }
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
        };
        let phones = ctx.phones(&devices);
        {
            let mut skip = lock(&ctx.skip);
            if skip.as_mut().is_some_and(|s| !keep_skip(s, &phones)) {
                *skip = None;
            }
        }
        // ausgesteckt (oder ADB neu gestartet): Fehlversuche vergessen, beim Wiederkommen gleich verbinden
        fails.retain(|(id, _, _)| phones.iter().any(|p| p.info.id == *id));
        ctx.set_notice(notice(&devices, fails.iter().any(|(_, n, _)| *n >= NOTICE_AFTER)));

        let skip = lock(&ctx.skip).as_ref().map(|s| s.id.clone());
        let ready = phones.into_iter().find(|p| {
            skip.as_ref() != Some(&p.info.id) && !fails.iter().any(|(id, _, t)| *id == p.info.id && Instant::now() < *t)
        });
        if let Some(phone) = ready.filter(|_| !ctx.hold.load(Ordering::SeqCst)) {
            let id = phone.info.id.clone();
            let n = fails.iter().find(|f| f.0 == id).map_or(0, |f| f.1);
            let res = sitzung::mirror(&ctx, phone, n);
            fails.retain(|f| f.0 != id);
            match res {
                Ok(()) => (ctx.log)("Android: Verbindung beendet"),
                Err(e) => {
                    let n = n + 1;
                    let wait = retry_delay(n);
                    (ctx.log)(&format!("Android: {e} (Versuch {n}, nächster in {} s)", wait.as_secs()));
                    fails.push((id, n, Instant::now() + wait));
                }
            }
        }
        // neues Handy oder „USB-Debugging“ gerade bestätigt: gleich weiter
        tracker.wait(Duration::from_millis(500));
    }
}

/// Hinweis für den Warte-Bildschirm, passend zum Zustand der angesteckten Handys
fn notice(devices: &[(String, String)], failing: bool) -> Option<String> {
    let state = |s: &str| devices.iter().any(|(_, st)| st.starts_with(s));
    if state("unauthorized") {
        Some(tr("Android-Handy gefunden: Auf dem Handy „USB-Debugging zulassen“ bestätigen", "Android phone found: confirm “Allow USB debugging” on the phone").into())
    } else if state("no permissions") {
        Some(tr("Android-Handy gefunden, aber Linux erlaubt keinen Zugriff (udev-Regeln für Android fehlen)", "Android phone found, but Linux denies access (Android udev rules are missing)").into())
    } else if failing {
        // bleibt stehen, solange das Handy dran ist und es nicht klappt (es wird weiter versucht)
        Some(tr("Android: Spiegeln klappt nicht. Handy entsperren und neu einstecken", "Android: mirroring failed. Unlock the phone and plug it in again").into())
    } else {
        None
    }
}

/// Ab so vielen Fehlversuchen in Folge gibt es einen Hinweis auf dem Warte-Bildschirm
const NOTICE_AFTER: u32 = 3;

/// Wartezeit nach dem n-ten Fehlversuch (n ab 1): 3 s, 6 s, 12 s, 24 s, dann alle 30 s.
/// Es wird weiter versucht (z. B. bis das Handy entsperrt ist), aber ohne Dauerlast.
fn retry_delay(n: u32) -> Duration {
    let secs = 3u64.saturating_mul(1u64 << n.saturating_sub(1).min(16));
    Duration::from_secs(secs.min(30))
}

/// `adb start-server`; merkt sich, ob die App den Dienst selbst gestartet hat (dann beim Beenden stoppen)
fn start_server(ctx: &Ctx) -> std::io::Result<()> {
    let (ok, text) = adb::command(&ctx.tools.adb, &["start-server"], Duration::from_secs(20))?;
    if text.contains("started successfully") {
        ctx.started_server.store(true, Ordering::SeqCst);
    }
    if ok {
        Ok(())
    } else {
        Err(std::io::Error::other(text))
    }
}

/// Verkaufsname des Handys (z. B. „Xiaomi 14“ statt „23127PN0CG“), sonst Hersteller + Modell
fn pick_name(text: &str) -> Option<String> {
    let l: Vec<&str> = text.lines().map(|s| s.trim()).collect();
    let get = |i: usize| l.get(i).copied().filter(|s| !s.is_empty());
    if let Some(n) = get(0).or(get(1)).or(get(2)) {
        return Some(n.to_string());
    }
    let model = get(4)?;
    match get(3) {
        Some(m) if !model.to_lowercase().starts_with(&m.to_lowercase()) => {
            let mut c = m.chars();
            let m = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
            Some(format!("{m} {model}"))
        }
        _ => Some(model.to_string()),
    }
}

/// Kennung für den Geräterahmen: `Android:<Eckradius ÷ Bildschirmbreite>:<Bildschirmbreite in mm>:<Hersteller>`.
/// Was das Handy nicht verrät, bleibt leer (Eckradien gibt es ab Android 12).
fn model_id(maker: &str, form: &str) -> String {
    let rest = || form.lines().map(|s| s.trim());
    // „Physical size: 1080x2400“
    let size = rest().find_map(|l| l.strip_prefix("Physical size:")).and_then(|v| {
        let (a, b) = v.trim().split_once('x')?;
        Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?))
    });
    let radius = rest().find_map(|l| l.strip_prefix("position=TopLeft, radius=")?.parse::<f32>().ok());
    let dpi = rest().find_map(|l| l.strip_suffix("dpi")?.trim_end_matches([')', ' ']).split_once(" x ")?.0.parse::<f32>().ok());
    let short = size.map(|(w, h)| w.min(h)).filter(|w| *w > 0.0);
    let corner = short.zip(radius).map(|(w, r)| r / w).filter(|c| (0.0..0.25).contains(c));
    let mm = short.zip(dpi).map(|(w, d)| w / d * 25.4).filter(|m| (45.0..260.0).contains(m));
    let maker: String = maker.chars().filter(|c| c.is_ascii_alphanumeric()).take(20).collect::<String>().to_lowercase();
    let num = |v: Option<f32>, n: usize| v.map(|v| format!("{v:.n$}")).unwrap_or_default();
    format!("Android:{}:{}:{maker}", num(corner, 4), num(mm, 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kennung_fuer_den_rahmen() {
        let voll = "Physical size: 1080x2400\n428.625 x 427.79 dpi\nposition=TopLeft, radius=102\n420.0 x 420.0) dpi\n";
        assert_eq!(model_id("Google", voll), "Android:0.0944:64.0:google");
        // Klammer-Schreibweise von DisplayInfo, verkleinerte Auflösung zählt nicht, keine Eckradien (vor Android 12)
        let alt = "Physical size: 1440x3200\nOverride size: 1080x2400\n515.4 x 514.6) dpi\n";
        assert_eq!(model_id("samsung", alt), "Android::71.0:samsung");
        // nichts oder Unsinn: Bauform wie bisher
        assert_eq!(model_id("Google", ""), "Android:::google");
        assert_eq!(model_id("a:b=c\n", "Physical size: 0x0\n0.0 x 0.0 dpi\nposition=TopLeft, radius=9999\n"), "Android:::abc");
    }

    #[test]
    fn handyname() {
        assert_eq!(pick_name("Xiaomi 14\n\n\nXiaomi\n23127PN0CG\n").as_deref(), Some("Xiaomi 14"));
        assert_eq!(pick_name("\n\n\nsamsung\nSM-S918B\n").as_deref(), Some("Samsung SM-S918B"));
        assert_eq!(pick_name("\n\n\nGoogle\nPixel 8\n").as_deref(), Some("Google Pixel 8"));
        assert_eq!(pick_name("\n\n\nOnePlus\nOnePlus 12\n").as_deref(), Some("OnePlus 12"));
        assert_eq!(pick_name(""), None);
    }

    #[test]
    fn geraete_liste() {
        let d = parse_devices("R58M123\tdevice\nemulator-5554\tunauthorized\n");
        assert_eq!(d, vec![("R58M123".into(), "device".into()), ("emulator-5554".into(), "unauthorized".into())]);
    }

    #[test]
    fn hinweis_je_zustand() {
        let d = parse_devices("1234\tno permissions (missing udev rules?); see [http://x]\n");
        assert_eq!(d[0].1, "no permissions (missing udev rules?); see [http://x]");
        assert!(notice(&d, false).unwrap().contains("Linux"));
        assert!(notice(&parse_devices("a\tunauthorized\n"), true).unwrap().contains("USB"));
        assert!(notice(&parse_devices("a\tdevice\n"), true).is_some());
        assert_eq!(notice(&parse_devices("a\tdevice\n"), false), None);
    }

    #[test]
    fn kabellos_erkennen() {
        assert!(is_wireless("192.168.2.50:37099"));
        assert!(is_wireless("adb-R58M123-AbCdEf._adb-tls-connect._tcp"));
        assert!(!is_wireless("R58M123"));
        assert!(!is_wireless("emulator-5554"));
    }

    #[test]
    fn getrennt_bleibt_getrennt_bis_neu_eingesteckt() {
        let p = |serial: &str| Phone { serial: serial.into(), info: Info { id: "A".into(), name: None, model: "Android".into() }, wireless: is_wireless(serial) };
        let mut s = Skip { id: "A".into(), usb: vec!["A".into()] };
        assert!(keep_skip(&mut s, &[p("A")]));
        // dasselbe Handy taucht zusätzlich im WLAN auf: bleibt getrennt
        assert!(keep_skip(&mut s, &[p("A"), p("10.0.0.2:4444")]));
        // Kabel ab (WLAN noch da) und wieder dran: verbinden
        assert!(keep_skip(&mut s, &[p("10.0.0.2:4444")]));
        assert!(!keep_skip(&mut s, &[p("A"), p("10.0.0.2:4444")]));
        // ganz weg: vergessen
        assert!(!keep_skip(&mut Skip { id: "A".into(), usb: vec![] }, &[]));
    }

    #[test]
    fn wartezeit_nach_fehlversuch() {
        let w: Vec<u64> = (1..=7).map(|n| retry_delay(n).as_secs()).collect();
        assert_eq!(w, vec![3, 6, 12, 24, 30, 30, 30]);
        assert_eq!(retry_delay(u32::MAX).as_secs(), 30);
    }
}
