//! Wie das Handy gehalten wird. Der scrcpy-Server meldet jede Drehung in seiner ausführlichen Ausgabe
//! (`[server] VERBOSE: DisplayMonitor: 1080x2400 [rotation=0] -> 2400x1080 [rotation=1]`), auch das Umdrehen von
//! quer nach quer, bei dem sich die Bildgröße nicht ändert. Die Lage beim Start steht nirgends: einmal nachfragen.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::{adb, lock, Emit, Event};

/// Lage des laufenden Handys. Vor dem ersten Bild wird sie nur gemerkt, denn die App kennt das Handy da noch nicht.
#[derive(Clone)]
pub(crate) struct Lage {
    emit: Emit,
    stand: Arc<Mutex<Stand>>,
}

#[derive(Default)]
struct Stand {
    lage: Option<i8>,
    gemeldet: Option<i8>,
    frei: bool,
}

impl Lage {
    pub fn neu(emit: Emit) -> Self {
        Self { emit, stand: Default::default() }
    }

    fn senden(&self, s: &mut Stand) {
        if s.frei && s.lage != s.gemeldet {
            s.gemeldet = s.lage;
            if let Some(l) = s.lage {
                (self.emit)(Event::Turned(l));
            }
        }
    }

    /// Die App zeigt das Handy jetzt an
    pub fn frei(&self) {
        let mut s = lock(&self.stand);
        s.frei = true;
        self.senden(&mut s);
    }

    /// Zeile des Servers auswerten. true = nur für die Lage da, gehört nicht ins Protokoll
    pub fn zeile(&self, zeile: &str) -> bool {
        if let Some(l) = aus_server(zeile) {
            let mut s = lock(&self.stand);
            s.lage = Some(l);
            self.senden(&mut s);
        }
        zeile.contains("VERBOSE:")
    }

    /// Lage beim Start im Hintergrund erfragen, das Bild wartet nicht darauf
    pub fn erfragen(&self, serial: &str) {
        let (ich, serial) = (self.clone(), serial.to_string());
        let _ = std::thread::Builder::new().name("android-lage".into()).spawn(move || {
            let Ok(t) = adb::shell(&serial, "dumpsys display | grep -m1 mOverrideDisplayInfo", Duration::from_secs(3)) else { return };
            let mut s = lock(&ich.stand);
            // inzwischen gedreht: Die Meldung des Servers ist neuer
            if s.lage.is_none() {
                s.lage = aus_dumpsys(&t);
                ich.senden(&mut s);
            }
        });
    }
}

/// Lage in Vierteldrehungen im Uhrzeigersinn (0 = hochkant) aus Bildschirmgröße und Android-Drehung.
/// Android zählt die Drehung des Inhalts: 1 heißt, das Gerät selbst wurde gegen den Uhrzeigersinn gedreht.
fn viertel(w: u32, h: u32, drehung: u32) -> i8 {
    if w <= h {
        return 0;
    }
    // Tablets, deren natürliche Lage quer ist: hochkant ist dort Drehung 1, quer sind 0 und 2
    match drehung {
        1 | 2 => -1,
        _ => 1,
    }
}

/// „… -> 2400x1080 [rotation=1]“ oder „2400x1080 [rotation=1] (unchanged)“
fn aus_server(zeile: &str) -> Option<i8> {
    let t = zeile.split_once("DisplayMonitor: ")?.1;
    let t = t.rsplit("-> ").next()?;
    let (groesse, rest) = t.split_once(" [rotation=")?;
    let (w, h) = groesse.trim().split_once('x')?;
    let drehung = rest.split(']').next()?;
    Some(viertel(w.parse().ok()?, h.parse().ok()?, drehung.parse().ok()?))
}

/// „mOverrideDisplayInfo=DisplayInfo{…, real 2400 x 1080, …, rotation 1, …}“
fn aus_dumpsys(t: &str) -> Option<i8> {
    let zahl = |t: &str| t.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().ok();
    let (w, h) = t.split_once(", real ")?.1.split_once(" x ")?;
    let drehung = t.split_once(", rotation ")?.1;
    Some(viertel(zahl(w)?, zahl(h)?, zahl(drehung)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meldungen_des_servers() {
        let v = |t: &str| aus_server(&format!("[server] VERBOSE: DisplayMonitor: {t}"));
        assert_eq!(v("1080x2400 [rotation=0] -> 2400x1080 [rotation=1]"), Some(-1));
        assert_eq!(v("2400x1080 [rotation=1] -> 2400x1080 [rotation=3]"), Some(1));
        assert_eq!(v("2400x1080 [rotation=3] -> 1080x2400 [rotation=0]"), Some(0));
        assert_eq!(v("null -> 1080x2400 [rotation=2]"), Some(0));
        assert_eq!(v("2400x1080 [rotation=3] (unchanged)"), Some(1));
        assert_eq!(v("2400x1080 [rotation=3] -> (unknown)"), None);
        assert_eq!(v("onDisplayChanged(0)"), None);
        assert_eq!(aus_server("[server] INFO: Device: Pixel"), None);
        // Tablet mit querer natürlicher Lage: von hochkant (1) im Uhrzeigersinn auf 0
        assert_eq!(v("1600x2560 [rotation=1] -> 2560x1600 [rotation=0]"), Some(1));
        assert_eq!(v("1600x2560 [rotation=1] -> 2560x1600 [rotation=2]"), Some(-1));
    }

    #[test]
    fn lage_beim_start() {
        let t = "    mOverrideDisplayInfo=DisplayInfo{\"Built-in Screen\", displayId 0, FLAG_SECURE, real 2400 x 1080, largest app 2400 x 2280, smallest app 1080 x 1000, mode 1, rotation 3, state ON, density 420 (420.0 x 420.0) dpi, layerStack 0}";
        assert_eq!(aus_dumpsys(t), Some(1));
        assert_eq!(aus_dumpsys(&t.replace("rotation 3", "rotation 1")), Some(-1));
        assert_eq!(aus_dumpsys(&t.replace("real 2400 x 1080", "real 1080 x 2400")), Some(0));
        assert_eq!(aus_dumpsys("grep: not found"), None);
        assert_eq!(aus_dumpsys(""), None);
    }

    #[test]
    fn meldet_erst_wenn_die_app_das_handy_kennt() {
        let viele = Arc::new(Mutex::new(vec![]));
        let v = viele.clone();
        let l = Lage::neu(Arc::new(move |e| if let Event::Turned(q) = e { lock(&v).push(q) }));
        assert!(l.zeile("[server] VERBOSE: DisplayMonitor: null -> 2400x1080 [rotation=1]"));
        assert!(lock(&viele).is_empty());
        l.frei();
        l.zeile("[server] VERBOSE: DisplayMonitor: 2400x1080 [rotation=1] (unchanged)");
        assert!(!l.zeile("[server] INFO: Texture: 1080x2400"));
        l.zeile("[server] VERBOSE: DisplayMonitor: 2400x1080 [rotation=1] -> 2400x1080 [rotation=3]");
        assert_eq!(*lock(&viele), [-1, 1]);
    }
}
