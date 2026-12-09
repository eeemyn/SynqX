//! Update-Funktion: schaut beim Start auf GitHub nach einer neueren Version und installiert
//! sie auf Wunsch (Setup lädt still herunter, ersetzt die alte Version, startet die App neu).
//!
//! Für die Abfrage wird `curl.exe` aus Windows benutzt (ab Windows 10 1803 eingebaut),
//! damit die App keine eigene HTTP-Bibliothek braucht. Es werden nur Dateien aus den
//! Releases des eigenen Repos angenommen.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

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
    /// Setup gestartet: App beendet sich
    Installing,
    Failed(String),
}

pub type Shared = Arc<Mutex<State>>;

fn curl() -> Command {
    let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let mut c = Command::new(sys.join("System32").join("curl.exe"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// "1.10.2" → [1, 10, 2]
fn parse(v: &str) -> Vec<u32> {
    v.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
}

pub fn newer(remote: &str, local: &str) -> bool {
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
pub fn check() -> Result<Option<(String, String)>, String> {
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
        let name = u.rsplit('/').next().unwrap_or("").to_lowercase();
        if allowed(&u) && name.contains("setup") && name.ends_with(".exe") {
            return Ok(Some((tag.trim_start_matches(['v', 'V']).to_string(), u)));
        }
    }
    Err("neue Version ohne Setup-Datei".into())
}

/// Setup herunterladen und still starten. Gibt erst zurück, wenn das Setup läuft.
pub fn download_and_run(url: &str) -> Result<(), String> {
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
    // Still installieren; das Setup beendet die App, ersetzt alles und startet sie neu
    Command::new(&file)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
        .spawn()
        .map_err(|e| format!("Setup startet nicht: {e}"))?;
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
    fn json() {
        let t = r#"{"tag_name": "v9.2.0","assets":[{"name":"x","browser_download_url":"https://github.com/eeemyn/SynqX/releases/download/v9.2.0/SynqX-Setup-9.2.0.exe"}]}"#;
        assert_eq!(json_str(t, "tag_name", 0).unwrap().0, "v9.2.0");
        let (u, _) = json_str(t, "browser_download_url", 0).unwrap();
        assert!(u.ends_with("Setup-9.2.0.exe"));
        assert_eq!(pick(t).unwrap().unwrap().0, "9.2.0");
        // alte Adresse (vor der Umbenennung) wird ebenfalls angenommen, fremde nicht
        assert!(allowed("https://github.com/eeemyn/iPhoneSpiegel/releases/download/v1/x-Setup.exe"));
        assert!(!allowed("https://github.com/someone/SynqX/releases/download/v1/x-Setup.exe"));
    }
}
