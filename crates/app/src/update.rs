//! Update-Funktion: schaut beim Start auf GitHub nach einer neueren Version und installiert
//! sie auf Wunsch (Setup lädt still herunter, ersetzt die alte Version, startet die App neu).
//!
//! Für die Abfrage wird `curl` benutzt (Windows ab 10 1803 eingebaut, Linux fast immer),
//! damit die App keine eigene HTTP-Bibliothek braucht. Es werden nur Dateien aus den
//! Releases des eigenen Repos angenommen, und nur, wenn die SHA256-Prüfsumme aus dem Release passt.
//! Läuft die App lange (z. B. im Infobereich), wird alle paar Stunden erneut nachgesehen.
//!
//! Jede Plattform nimmt ihre eigene Datei aus dem Release:
//! - Windows: `SynqX-Setup-<v>.exe` (Setup läuft still und startet die App neu)
//! - Linux: `SynqX-<v>-linux-x86_64.AppImage` (AppImage wird ersetzt und neu gestartet)

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use airplay::lang::{english, tr};

/// Repo auf GitHub. Hieß früher „iPhoneSpiegel“: Solange es noch nicht umbenannt ist (oder GitHub
/// alte Adressen weiterleitet), wird auch dort gesucht.
const REPOS: [&str; 2] = ["eeemyn/SynqX", "eeemyn/iPhoneSpiegel"];
const AGENT: &str = "SynqX-Updater";

fn allowed(url: &str) -> bool {
    REPOS.iter().any(|r| url.starts_with(&format!("https://github.com/{r}/releases/download/")))
}
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// nichts Neues (oder noch nicht geprüft)
    None,
    /// neue Version verfügbar: (Version, Download-Adresse)
    Available(String, String),
    Downloading(String),
    /// Setup läuft. Unter Windows fragt es erst nach der Erlaubnis; bis dahin läuft die App weiter
    Installing,
    /// fertig: App beendet sich
    Done,
    /// fehlgeschlagen: (Version, Download-Adresse) für einen neuen Versuch
    Failed(String, String),
}

type Shared = Arc<Mutex<State>>;
type Log = Arc<dyn Fn(&str) + Send + Sync>;
type Wake = Arc<dyn Fn() + Send + Sync>;

/// Abstand zwischen zwei Prüfungen, solange die App läuft
const EVERY: Duration = Duration::from_secs(6 * 3600);

/// Pause nach der n-ten fehlgeschlagenen Prüfung in Folge (z. B. noch kein Internet nach dem Einschalten):
/// 5, 10, 20 … Minuten, höchstens `EVERY`
fn retry_after(n: u32) -> Duration {
    Duration::from_secs(300u64.saturating_mul(1 << n.saturating_sub(1).min(16))).min(EVERY)
}

/// Sucht im Hintergrund nach Updates und installiert sie auf Wunsch (gemeinsam für Windows und Linux)
pub struct Updater {
    state: Shared,
    enabled: Arc<AtomicBool>,
    /// weckt den Such-Thread; wird der Updater verworfen, endet er
    check: Sender<()>,
    log: Log,
    wake: Wake,
}

impl Updater {
    /// `wake` wird aufgerufen, wenn sich die Anzeige ändert. Gesucht wird nur, solange eingeschaltet.
    pub fn start(enabled: bool, log: impl Fn(&str) + Send + Sync + 'static, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (check, rx) = channel();
        let u = Updater {
            state: Arc::new(Mutex::new(State::None)),
            enabled: Arc::new(AtomicBool::new(enabled)),
            check,
            log: Arc::new(log),
            wake: Arc::new(wake),
        };
        let (state, on, log, wake) = (u.state.clone(), u.enabled.clone(), u.log.clone(), u.wake.clone());
        let _ = std::thread::Builder::new().name("update".into()).spawn(move || {
            let mut wait = Duration::from_secs(3); // Start nicht ausbremsen
            let mut fails = 0;
            while !matches!(rx.recv_timeout(wait), Err(RecvTimeoutError::Disconnected)) {
                wait = EVERY;
                if !on.load(Ordering::Relaxed) {
                    continue;
                }
                match check_latest() {
                    Ok(found) => {
                        fails = 0;
                        match found {
                            Some((v, url)) => {
                                log(&format!("Update verfügbar: {v} (installiert: {VERSION})"));
                                offer(&state, v, url);
                                wake();
                            }
                            None => log(&format!("Version {VERSION} ist aktuell")),
                        }
                    }
                    Err(e) => {
                        fails += 1;
                        wait = retry_after(fails);
                        log(&format!("Update-Prüfung: {e} (nächster Versuch in {} min)", wait.as_secs() / 60));
                    }
                }
            }
        });
        u
    }

    /// Automatische Suche ein- oder ausschalten; beim Einschalten wird gleich gesucht
    pub fn set_enabled(&self, on: bool) {
        if self.enabled.swap(on, Ordering::Relaxed) != on && on {
            let _ = self.check.send(());
        }
    }

    fn state(&self) -> State {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Update ist eingespielt: App beenden, die neue Version startet von selbst
    pub fn done(&self) -> bool {
        self.state() == State::Done
    }

    /// Text des Update-Knopfs, falls einer gezeigt wird
    pub fn text(&self) -> Option<String> {
        match self.state() {
            State::Available(v, _) if english() => Some(format!("Install update {v}")),
            State::Available(v, _) => Some(format!("Update auf {v} installieren")),
            State::Downloading(v) if english() => Some(format!("Downloading update {v} …")),
            State::Downloading(v) => Some(format!("Update {v} wird geladen …")),
            State::Installing | State::Done => Some(tr("Update wird installiert …", "Installing update …").into()),
            State::Failed(..) => Some(tr("Update fehlgeschlagen – nochmal versuchen", "Update failed – try again").into()),
            State::None => None,
        }
    }

    /// Klick auf den Knopf: herunterladen, prüfen und installieren (auch als neuer Versuch nach einem Fehler)
    pub fn install(&self) {
        let (version, url) = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let (State::Available(v, u) | State::Failed(v, u)) = s.clone() else { return };
            *s = State::Downloading(v.clone());
            (v, u)
        };
        (self.log)(&format!("Update {version} wird geladen"));
        let (state, log, wake) = (self.state.clone(), self.log.clone(), self.wake.clone());
        let _ = std::thread::Builder::new().name("update-laden".into()).spawn(move || {
            let set = |new: State| {
                *state.lock().unwrap_or_else(|e| e.into_inner()) = new;
                wake();
            };
            let started = || {
                log("Update geprüft und gestartet");
                set(State::Installing);
            };
            let new = match download_and_run(&url, &started) {
                Ok(()) => State::Done,
                Err(e) => {
                    log(&format!("Update fehlgeschlagen: {e}"));
                    State::Failed(version, url)
                }
            };
            set(new);
        });
    }
}

/// Gefundenes Update anbieten, aber nie einen laufenden Download oder das Installieren überschreiben
fn offer(state: &Shared, version: String, url: String) {
    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
    if !matches!(*s, State::Downloading(_) | State::Installing | State::Done) {
        *s = State::Available(version, url);
    }
}

#[cfg(windows)]
fn curl() -> Command {
    let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let mut c = Command::new(sys.join("System32").join("curl.exe"));
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

#[cfg(not(windows))]
fn curl() -> Command {
    // meist unter /usr/bin, sonst über PATH
    let p = std::path::Path::new("/usr/bin/curl");
    Command::new(if p.exists() { p.as_os_str() } else { std::ffi::OsStr::new("curl") })
}

/// Passt eine Datei aus dem Release zu dieser Plattform?
fn asset_fits(name: &str) -> bool {
    let name = name.to_lowercase();
    if cfg!(windows) {
        name.contains("setup") && name.ends_with(".exe")
    } else {
        name.ends_with(&format!("-linux-{}.appimage", std::env::consts::ARCH))
    }
}

/// "1.10.2" → [1, 10, 2]
fn parse(v: &str) -> Vec<u32> {
    v.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
}

fn newer(remote: &str, local: &str) -> bool {
    let (r, l) = (parse(remote), parse(local));
    for i in 0..r.len().max(l.len()) {
        let (a, b) = (r.get(i).copied().unwrap_or(0), l.get(i).copied().unwrap_or(0));
        if a != b {
            return a > b;
        }
    }
    false
}

/// Wert eines einfachen JSON-Textfelds ab einer Position suchen: "key":"wert"
fn json_str(text: &str, key: &str, from: usize) -> Option<(String, usize)> {
    let pat = format!("\"{key}\"");
    let k = text[from..].find(&pat)? + from + pat.len();
    let rest = &text[k..];
    let colon = rest.find(':')?;
    let rest2 = rest[colon + 1..].trim_start();
    let start = rest2.strip_prefix('"')?;
    let end = start.find('"')?;
    let offset = text.len() - start.len() + end;
    Some((start[..end].replace("\\/", "/"), offset))
}

/// Neueste Version auf GitHub abfragen. Ok(None) = aktuell.
fn check_latest() -> Result<Option<(String, String)>, String> {
    let mut last_err = String::new();
    for repo in REPOS {
        match latest(repo) {
            Ok(text) => return pick(&text),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Antwort von GitHub zur neuesten Version eines Repos
fn latest(repo: &str) -> Result<String, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let out = curl()
        .args(["-sSfL", "--max-time", "15", "-H", "Accept: application/vnd.github+json", "-A", AGENT])
        .arg(&url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("Abfrage fehlgeschlagen ({})", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Version und Setup-Datei aus der GitHub-Antwort lesen. Ok(None) = aktuell.
fn pick(text: &str) -> Result<Option<(String, String)>, String> {
    let (tag, _) = json_str(text, "tag_name", 0).ok_or("keine Version gefunden")?;
    if !newer(&tag, VERSION) {
        return Ok(None);
    }
    // passende Setup-Datei unter den Anhängen suchen
    let mut pos = 0;
    while let Some((u, next)) = json_str(text, "browser_download_url", pos) {
        pos = next;
        let name = u.rsplit('/').next().unwrap_or("");
        if allowed(&u) && asset_fits(name) {
            return Ok(Some((tag.trim_start_matches(['v', 'V']).to_string(), u)));
        }
    }
    Err("neue Version ohne Setup-Datei".into())
}

/// Prüfsumme der heruntergeladenen Datei mit `<Datei>.sha256` aus demselben Release vergleichen.
/// Fehlt sie oder passt sie nicht, wird nichts installiert.
fn verify(url: &str, file: &std::path::Path) -> Result<(), String> {
    let out = curl()
        .args(["-sSfL", "--max-time", "30", "-A", AGENT])
        .arg(format!("{url}.sha256"))
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("Prüfsumme nicht abrufbar ({})", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let want = checksum(&String::from_utf8_lossy(&out.stdout)).ok_or("Prüfsumme im Release ist unlesbar")?;
    let data = std::fs::read(file).map_err(|e| format!("Download nicht lesbar: {e}"))?;
    if sha256(&data) != want {
        return Err("Prüfsumme passt nicht, Datei verworfen".into());
    }
    Ok(())
}

/// Prüfsumme aus „<64 Hex-Zeichen>  <Dateiname>“ lesen
fn checksum(text: &str) -> Option<String> {
    let h = text.trim_start_matches('\u{feff}').split_whitespace().next()?.to_lowercase();
    (h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(h)
}

/// SHA-256 (FIPS 180-4) als Hex-Text. Klein genug, um dafür keine Bibliothek einzubinden.
fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be,
        0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
        0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85,
        0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
        0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f,
        0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut block = |b: &[u8]| {
        let mut w = [0u32; 64];
        for (x, c) in w.iter_mut().zip(b.chunks_exact(4)) {
            *x = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            v.rotate_right(1);
            v[4] = v[4].wrapping_add(t1);
            v[0] = t1.wrapping_add(s0).wrapping_add(maj);
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    };
    let whole = data.len() / 64 * 64;
    data[..whole].chunks_exact(64).for_each(&mut block);
    // Rest + 0x80 + Nullen + Länge in Bits
    let mut tail = data[whole..].to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    tail.chunks_exact(64).for_each(&mut block);
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// Setup herunterladen, prüfen und still ausführen. `started` meldet, dass es läuft.
///
/// Das Setup fragt zuerst nach der Erlaubnis (Benutzerkontensteuerung) und schließt die App selbst, bevor es
/// Dateien ersetzt. Bis dahin läuft sie weiter: Lehnt man ab, ist sie noch da und bietet das Update wieder an.
#[cfg(windows)]
fn download_and_run(url: &str, started: &dyn Fn()) -> Result<(), String> {
    if !allowed(url) {
        return Err("unerwartete Download-Adresse".into());
    }
    let file = std::env::temp_dir().join("SynqX-Update.exe");
    let _ = std::fs::remove_file(&file);
    let st = curl()
        .args(["-sSfL", "--max-time", "600", "-A", AGENT, "-o"])
        .arg(&file)
        .arg(url)
        .status()
        .map_err(|e| format!("curl: {e}"))?;
    if !st.success() || std::fs::metadata(&file).map(|m| m.len() < 1_000_000).unwrap_or(true) {
        return Err("Download fehlgeschlagen".into());
    }
    if let Err(e) = verify(url, &file) {
        let _ = std::fs::remove_file(&file);
        return Err(e);
    }
    // Still installieren; das Setup beendet die App, ersetzt alles und startet sie neu
    let mut setup = Command::new(&file)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
        .spawn()
        .map_err(|e| format!("Setup startet nicht: {e}"))?;
    started();
    match setup.wait() {
        Ok(end) if !end.success() => Err(format!("Setup abgebrochen ({end})")),
        _ => Ok(()),
    }
}

/// Datei herunterladen (mindestens `min` Bytes, sonst Fehler)
#[cfg(not(windows))]
fn download(url: &str, file: &std::path::Path, min: u64) -> Result<(), String> {
    if !allowed(url) {
        return Err("unerwartete Download-Adresse".into());
    }
    let _ = std::fs::remove_file(file);
    let st = curl()
        .args(["-sSfL", "--max-time", "900", "-A", AGENT, "-o"])
        .arg(file)
        .arg(url)
        .status()
        .map_err(|e| format!("curl: {e}"))?;
    if !st.success() || std::fs::metadata(file).map(|m| m.len() < min).unwrap_or(true) {
        let _ = std::fs::remove_file(file);
        return Err("Download fehlgeschlagen".into());
    }
    if let Err(e) = verify(url, file) {
        let _ = std::fs::remove_file(file);
        return Err(e);
    }
    Ok(())
}

/// Linux: neues AppImage neben das laufende laden, austauschen und neu starten.
/// Geht nur, wenn SynqX als AppImage läuft (Umgebungsvariable APPIMAGE).
#[cfg(unix)]
fn download_and_run(url: &str, started: &dyn Fn()) -> Result<(), String> {
    let target = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .ok_or("SynqX läuft nicht als AppImage – bitte die neue Version von GitHub laden")?;
    let dir = target.parent().ok_or("Ordner des AppImage unbekannt")?;
    let tmp = dir.join(".SynqX-Update.AppImage");
    download(url, &tmp, 1_000_000)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    // Umbenennen ersetzt die Datei sofort; die laufende App behält ihre alte Kopie bis zum Beenden
    std::fs::rename(&tmp, &target).map_err(|e| format!("AppImage lässt sich nicht ersetzen: {e}"))?;
    let script = r#"
pid="$1"; app="$2"
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
"$app" >/dev/null 2>&1 &
"#;
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg("synqx-update")
        .arg(std::process::id().to_string())
        .arg(&target)
        .spawn()
        .map_err(|e| format!("Neustart nicht möglich: {e}"))?;
    started();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versionen() {
        assert!(newer("v1.2.0", "1.1.0"));
        assert!(newer("1.10.0", "1.9.9"));
        assert!(!newer("v1.1.0", "1.1.0"));
        assert!(!newer("1.0.9", "1.1.0"));
    }

    #[test]
    fn pruefsumme() {
        assert_eq!(sha256(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        assert_eq!(sha256(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
        let h = "183baf7b6c230ea1754bf766653b8f53f5c4ebc4d93cf051c67f58b67c5a6aec";
        assert_eq!(checksum(&format!("{h}  SynqX-Setup-1.7.1.exe")).as_deref(), Some(h));
        assert_eq!(checksum(&format!("\u{feff}{}\r\n", h.to_uppercase())).as_deref(), Some(h));
        assert_eq!(checksum("Not Found"), None);
        assert_eq!(checksum(""), None);
    }

    #[test]
    fn suche_stoert_laufenden_download_nicht() {
        let s: Shared = Arc::new(Mutex::new(State::Downloading("9.0".into())));
        offer(&s, "9.1".into(), "u".into());
        assert_eq!(*s.lock().unwrap(), State::Downloading("9.0".into()));
        // nach einem Fehler wird eine neuere Version angeboten
        *s.lock().unwrap() = State::Failed("9.0".into(), "alt".into());
        offer(&s, "9.1".into(), "u".into());
        assert_eq!(*s.lock().unwrap(), State::Available("9.1".into(), "u".into()));
    }

    #[test]
    fn pausen_nach_fehlern() {
        let m: Vec<u64> = (1..=4).map(|n| retry_after(n).as_secs() / 60).collect();
        assert_eq!(m, vec![5, 10, 20, 40]);
        assert_eq!(retry_after(u32::MAX), EVERY);
    }

    /// Echter Abruf bei GitHub, nur von Hand: cargo test -- --ignored
    #[test]
    #[ignore]
    fn echtes_release_pruefen() {
        let text = latest(REPOS[0]).unwrap();
        let mut pos = 0;
        let url = loop {
            let (u, next) = json_str(&text, "browser_download_url", pos).expect("Datei für dieses System");
            pos = next;
            if asset_fits(u.rsplit('/').next().unwrap()) {
                break u;
            }
        };
        let file = std::env::temp_dir().join("synqx-update-test");
        assert!(curl().args(["-sSfL", "-o"]).arg(&file).arg(&url).status().unwrap().success());
        assert_eq!(verify(&url, &file), Ok(()));
        std::fs::write(&file, b"kaputt").unwrap();
        assert!(verify(&url, &file).is_err());
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn json() {
        let t = r#"{"tag_name": "v9.2.0","assets":[{"name":"x","browser_download_url":"https://github.com/eeemyn/SynqX/releases/download/v9.2.0/SynqX-Setup-9.2.0.exe"}]}"#;
        assert_eq!(json_str(t, "tag_name", 0).unwrap().0, "v9.2.0");
        let (u, _) = json_str(t, "browser_download_url", 0).unwrap();
        assert!(u.ends_with("Setup-9.2.0.exe"));
        if cfg!(windows) {
            assert_eq!(pick(t).unwrap().unwrap().0, "9.2.0");
        }
        // alte Adresse (vor der Umbenennung) wird ebenfalls angenommen, fremde nicht
        assert!(allowed("https://github.com/eeemyn/iPhoneSpiegel/releases/download/v1/x-Setup.exe"));
        assert!(!allowed("https://github.com/someone/SynqX/releases/download/v1/x-Setup.exe"));
    }

    #[test]
    fn jede_plattform_nimmt_ihre_datei() {
        let base = "https://github.com/eeemyn/SynqX/releases/download/v9.2.0/";
        let t = format!(
            r#"{{"tag_name": "v9.2.0","assets":[
            {{"browser_download_url":"{base}SynqX-Setup-9.2.0.exe.sha256"}},
            {{"browser_download_url":"{base}SynqX-Setup-9.2.0.exe"}},
            {{"browser_download_url":"{base}SynqX-9.2.0-linux-x86_64.AppImage.sha256"}},
            {{"browser_download_url":"{base}SynqX-9.2.0-linux-x86_64.AppImage"}},
            {{"browser_download_url":"{base}SynqX-9.2.0-linux-aarch64.AppImage"}}]}}"#
        );
        let (v, u) = pick(&t).unwrap().unwrap();
        assert_eq!(v, "9.2.0");
        let want = if cfg!(windows) {
            "SynqX-Setup-9.2.0.exe".to_string()
        } else {
            format!("SynqX-9.2.0-linux-{}.AppImage", std::env::consts::ARCH)
        };
        assert_eq!(u, format!("{base}{want}"));
        // Release ohne Datei für diese Plattform: Fehler statt falscher Datei
        let only_win = format!(r#"{{"tag_name": "v9.2.0","assets":[{{"browser_download_url":"{base}SynqX-Setup-9.2.0.exe"}}]}}"#);
        assert_eq!(pick(&only_win).is_ok(), cfg!(windows));
    }
}
