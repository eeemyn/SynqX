//! Nach einem Absturz startet sich SynqX selbst neu, damit der Empfänger nicht unbemerkt verschwindet
//! (gemeinsam für Windows und Linux).
//!
//! Nur wenn die App vorher eine Weile lief: Stürzt sie gleich beim Start ab, gäbe es sonst eine Schleife.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Kennzeichnet den Neustart: Die neue App wartet kurz, bis die alte ganz beendet ist
const ARG: &str = "--nach-absturz";
/// So lange muss die App gelaufen sein
const MIN_RUN: Duration = Duration::from_secs(60);

static START: OnceLock<Instant> = OnceLock::new();
static DONE: AtomicBool = AtomicBool::new(false);

/// Beim Start aufrufen (merkt sich die Startzeit)
pub fn begin() {
    START.get_or_init(Instant::now);
}

/// Wurde diese App nach einem Absturz gestartet?
pub fn restarted() -> bool {
    std::env::args().any(|a| a == ARG)
}

fn long_enough(ran: Option<Duration>) -> bool {
    ran.is_some_and(|d| d >= MIN_RUN)
}

/// Im Absturz aufrufen: startet die App höchstens einmal neu. Gibt zurück, ob das geklappt hat.
pub fn restart() -> bool {
    if !long_enough(START.get().map(|t| t.elapsed())) || DONE.swap(true, Ordering::SeqCst) {
        return false;
    }
    // AppImage: die Datei selbst starten, ihr eingehängter Inhalt verschwindet mit der alten App
    let exe = std::env::var_os("APPIMAGE").filter(|_| cfg!(unix)).map(PathBuf::from).or_else(|| std::env::current_exe().ok());
    let Some(exe) = exe else { return false };
    Command::new(exe).arg(ARG).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

/// Läuft noch eine andere SynqX-App? Nach einem Absturz bis zu 5 s warten, bis die alte weg ist.
pub fn other_running(mut check: impl FnMut() -> bool) -> bool {
    let tries = if restarted() { 50 } else { 1 };
    for i in 0..tries {
        if !check() {
            return false;
        }
        if i + 1 < tries {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keine_neustart_schleife() {
        assert!(!long_enough(None));
        assert!(!long_enough(Some(Duration::from_secs(5))));
        assert!(long_enough(Some(Duration::from_secs(3600))));
        // im Test gerade erst gestartet: kein Neustart
        begin();
        assert!(!restart());
    }

    #[test]
    fn ohne_absturz_nur_einmal_pruefen() {
        let mut n = 0;
        assert!(other_running(|| {
            n += 1;
            true
        }));
        assert_eq!(n, 1);
        assert!(!other_running(|| false));
    }
}
