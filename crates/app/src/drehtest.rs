//! NUR TESTFASSUNG: zeichnet kleine Graustufenbilder rund um jede Drehung auf und schreibt sie auf den Desktop.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::time::Instant;

use crate::dreh::Abbild;

const VORHER: usize = 12;
const NACHHER: usize = 45;

#[derive(Default)]
pub struct Drehtest {
    start: Option<Instant>,
    ring: VecDeque<String>,
    groesse: (u32, u32),
    offen: usize,
    /// Taste F7: die nächsten Bilder aufnehmen, auch wenn sich die Bildgröße nicht ändert
    pub gesamt: bool,
    pub anzahl: u32,
    text: String,
}

fn hex(px: &[u8]) -> String {
    let mut s = String::with_capacity(px.len() * 2);
    for b in px {
        let _ = write!(s, "{b:02x}");
    }
    s
}

impl Drehtest {
    /// Neues Bild. true = eine Aufnahme ist gerade fertig geworden.
    pub fn bild(&mut self, w: u32, h: u32, taken_ns: u64, a: &Abbild) -> bool {
        let t = self.start.get_or_insert_with(Instant::now).elapsed().as_millis();
        let zeile = format!("F {t} {taken_ns} {w}x{h} {}x{} {}\n", a.w, a.h, hex(&a.px));
        if self.groesse != (w, h) {
            let alt = std::mem::replace(&mut self.groesse, (w, h));
            if alt != (0, 0) {
                self.anzahl += 1;
                let _ = writeln!(self.text, "WECHSEL {} {t} {}x{} {w}x{h}", self.anzahl, alt.0, alt.1);
                for z in self.ring.drain(..) {
                    self.text += &z;
                }
                self.offen = NACHHER;
            }
        }
        if self.gesamt {
            self.gesamt = false;
            self.anzahl += 1;
            let _ = writeln!(self.text, "TASTE {} {t} {w}x{h}", self.anzahl);
            for z in self.ring.drain(..) {
                self.text += &z;
            }
            self.offen = 4 * NACHHER;
        }
        if self.offen > 0 {
            self.offen -= 1;
            self.text += &zeile;
            return self.offen == 0;
        }
        self.ring.push_back(zeile);
        if self.ring.len() > VORHER {
            self.ring.pop_front();
        }
        false
    }

    pub fn speichern(&self, bridge_log: &std::path::Path) -> std::io::Result<()> {
        let log = std::fs::read(bridge_log).unwrap_or_default();
        let mut out = String::from("SynqX-Drehtest 1\n");
        for l in String::from_utf8_lossy(&log).lines().filter(|l| l.contains("DREHTEST")) {
            out += l;
            out.push('\n');
        }
        out += &self.text;
        let home = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_default();
        let ziele = [home.join("Desktop"), home.join("OneDrive").join("Desktop"), home.clone()];
        let ziel = ziele.iter().find(|p| p.is_dir()).cloned().unwrap_or(home);
        std::fs::write(ziel.join("SynqX-Drehtest.txt"), out)
    }
}
