//! Bildtakt: wann ein empfangenes Bild angezeigt wird.
//!
//! Über WLAN kommen die Bilder stoßweise an (Funkpausen, Wiederholungen). Damit sie im selben Abstand zu sehen
//! sind wie am Gerät, wird jedes zum Zeitpunkt „Aufnahme + schnellste Laufzeit + Puffer“ gezeigt. Der Puffer
//! richtet sich nach der Leitung: im guten WLAN wenige Millisekunden, sonst so groß wie nötig.
//!
//! Gemeinsam für Windows (crates/app) und Linux (crates/desktop).

use std::collections::VecDeque;

/// Glättung aus den Einstellungen
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glaettung {
    /// jedes Bild sofort zeigen
    Aus,
    /// so wenig Puffer wie möglich
    Auto,
    /// lieber etwas mehr Verzögerung als ein Ruckler
    Stark,
}

impl Glaettung {
    /// Wert aus `einstellungen.txt` (0 = aus, 1 = auto, 2 = stark)
    pub fn aus_zahl(n: u8) -> Self {
        match n {
            0 => Glaettung::Aus,
            1 => Glaettung::Auto,
            _ => Glaettung::Stark,
        }
    }

    /// (Anteil der Bilder, die rechtzeitig da sein sollen, kleinster und größter Puffer in ns)
    fn ziel(self) -> (usize, f64, f64) {
        match self {
            Glaettung::Aus => (0, 0.0, 0.0),
            Glaettung::Auto => (98, 8e6, 110e6),
            Glaettung::Stark => (99, 40e6, 160e6),
        }
    }
}

/// So weit zurück wird gemessen
const FENSTER_NS: u64 = 2_000_000_000;
/// Liegen mehr Bilder als für diese Zeit bereit, stimmt der Takt nicht: aufholen statt immer weiter hinterherlaufen
const STAU_NS: u64 = 250_000_000;
/// Anfangswert des Puffers
const START_NS: f64 = 17e6;

#[derive(Debug)]
pub struct Takt {
    art: Glaettung,
    /// (Ankunft, Ankunft − Aufnahme) der letzten zwei Sekunden
    laufzeiten: VecDeque<(u64, i64)>,
    /// schnellste davon
    schnellste: Option<i64>,
    puffer: f64,
}

impl Default for Takt {
    fn default() -> Self {
        Takt { art: Glaettung::Auto, laufzeiten: VecDeque::new(), schnellste: None, puffer: START_NS }
    }
}

impl Takt {
    /// Neuer Videostrom: Messung verwerfen, der bewährte Puffer bleibt
    pub fn neuer_strom(&mut self) {
        self.laufzeiten.clear();
        self.schnellste = None;
    }

    /// Getrennt: alles auf Anfang
    pub fn getrennt(&mut self) {
        self.neuer_strom();
        self.puffer = START_NS;
    }

    pub fn glaettung(&mut self, art: Glaettung) {
        self.art = art;
    }

    /// Ein Bild ist angekommen. `aufnahme` = Uhr des Geräts (0 = unbekannt), beides in Nanosekunden.
    /// Der Puffer wächst sofort und schrumpft langsam, sonst liefe das Bild sichtbar schneller oder langsamer.
    pub fn angekommen(&mut self, ankunft: u64, aufnahme: u64) {
        if aufnahme == 0 {
            return;
        }
        self.laufzeiten.push_back((ankunft, ankunft as i64 - aufnahme as i64));
        while self.laufzeiten.front().is_some_and(|(t, _)| ankunft.saturating_sub(*t) > FENSTER_NS) {
            self.laufzeiten.pop_front();
        }
        self.schnellste = self.laufzeiten.iter().map(|(_, l)| *l).min();
        let (anteil, min, max) = self.art.ziel();
        let (Some(beste), true) = (self.schnellste, anteil > 0) else { return };
        if self.laufzeiten.len() < 20 {
            return;
        }
        let mut spaet: Vec<i64> = self.laufzeiten.iter().map(|(_, l)| l - beste).collect();
        let n = (spaet.len() * anteil / 100).min(spaet.len() - 1);
        let ziel = (*spaet.select_nth_unstable(n).1 as f64).clamp(min, max);
        self.puffer = if ziel > self.puffer { ziel } else { self.puffer - (self.puffer - ziel) * 0.01 };
    }

    /// Puffer in Nanosekunden (0 = Glättung aus)
    pub fn puffer_ns(&self) -> u64 {
        let (anteil, min, _) = self.art.ziel();
        if anteil == 0 {
            0
        } else {
            self.puffer.max(min) as u64
        }
    }

    /// Wann dieses Bild gezeigt werden soll (Uhr des PCs)
    pub fn zeigen_um(&self, aufnahme: u64, ankunft: u64) -> u64 {
        match (self.puffer_ns(), self.schnellste) {
            (d, Some(beste)) if d > 0 && aufnahme != 0 => (aufnahme as i64 + beste).max(0) as u64 + d,
            _ => ankunft,
        }
    }

    /// Ist das älteste wartende Bild dran? `neueste` = Ankunft des neuesten wartenden Bildes.
    pub fn dran(&self, aufnahme: u64, ankunft: u64, neueste: u64, jetzt: u64) -> bool {
        self.zeigen_um(aufnahme, ankunft) <= jetzt || neueste.saturating_sub(ankunft) > STAU_NS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// Einfacher Zufall, immer gleich
    struct Zufall(u64);
    impl Zufall {
        fn anteil(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// 60 s WLAN mit `fps` Bildern/s: 15 ms Laufzeit, etwas Unruhe, alle `alle` ms eine Funkpause von `pause` ms.
    /// Ergebnis: (Aufnahme, Ankunft) in ns. Die Geräteuhr geht anders als die des PCs.
    fn wlan(fps: u64, alle: u64, pause: u64) -> Vec<(u64, u64)> {
        let mut z = Zufall(0x9e37_79b9_7f4a_7c15);
        let mut last = 0;
        (0..fps * 60)
            .map(|i| {
                let auf = 7_000_000 * MS + i * 1_000_000_000 / fps;
                let mut an = auf - 5_000_000 * MS + 15 * MS + (-(1.0 - z.anteil()).ln() * 4e6) as u64;
                if alle > 0 && an / MS % alle < pause {
                    an += pause * MS - an % (alle * MS);
                }
                an = an.max(last + MS / 3);
                last = an;
                (auf, an)
            })
            .collect()
    }

    /// Spielt die Bilder ab wie die App: (Bilder/s, Lücken über 50 ms, mittlere Verzögerung ab Aufnahme in ms)
    fn abspielen(bilder: &[(u64, u64)], art: Glaettung) -> (f64, usize, f64) {
        let mut t = Takt::default();
        t.glaettung(art);
        let mut q: VecDeque<(u64, u64)> = VecDeque::new();
        let (mut i, mut jetzt) = (0, 0u64);
        let mut gezeigt: Vec<u64> = vec![];
        let mut alter = 0u64;
        while i < bilder.len() || !q.is_empty() {
            let naechstes = bilder.get(i).map_or(u64::MAX, |b| b.1);
            let faellig = q.front().map_or(u64::MAX, |b| t.zeigen_um(b.0, b.1));
            jetzt = jetzt.max(naechstes.min(faellig));
            while let Some(b) = bilder.get(i).filter(|b| b.1 <= jetzt) {
                t.angekommen(b.1, b.0);
                q.push_back(*b);
                i += 1;
            }
            let mut bild = None;
            while let Some(b) = q.front().copied() {
                if !t.dran(b.0, b.1, q.back().unwrap().1, jetzt) {
                    break;
                }
                bild = q.pop_front();
            }
            if let Some(b) = bild {
                gezeigt.push(jetzt);
                alter += jetzt + 5_000_000 * MS - b.0;
            }
        }
        let dauer = (gezeigt[gezeigt.len() - 1] - gezeigt[0]) as f64 / 1e9;
        let luecken = gezeigt.windows(2).filter(|w| w[1] - w[0] > 50 * MS).count();
        (gezeigt.len() as f64 / dauer, luecken, alter as f64 / gezeigt.len() as f64 / 1e6)
    }

    #[test]
    fn funkpausen_ruckeln_nicht() {
        for fps in [60, 120] {
            for (alle, pause) in [(1000, 100), (250, 55), (500, 90)] {
                let b = wlan(fps, alle, pause);
                let (rate, luecken, alter) = abspielen(&b, Glaettung::Auto);
                println!("{fps}/s, alle {alle} ms {pause} ms Pause: {rate:.1}/s, {luecken} Lücken, {alter:.0} ms");
                assert!(rate > fps as f64 * 0.98, "{rate}");
                // nur beim Einpendeln
                assert!(luecken <= 4, "{luecken}");
                assert!(alter < 125.0, "{alter}");
                // ohne Glättung ruckelt es bei jeder Pause
                assert!(abspielen(&b, Glaettung::Aus).1 > 50);
                assert!(abspielen(&b, Glaettung::Stark).1 <= luecken);
            }
        }
    }

    #[test]
    fn gutes_wlan_kostet_kaum_verzoegerung() {
        let (rate, luecken, alter) = abspielen(&wlan(60, 0, 0), Glaettung::Auto);
        assert!(rate > 59.0 && luecken == 0 && alter < 40.0, "{rate} {luecken} {alter}");
    }

    #[test]
    fn hohe_bildrate_laeuft_nicht_ueber() {
        // früher wurden ab 9 wartenden Bildern alle auf einmal gezeigt: bei 120/s schon nach 75 ms
        let mut t = Takt::default();
        t.angekommen(100 * MS, 1000 * MS);
        t.puffer = 100e6;
        assert!(!t.dran(1000 * MS, 100 * MS, 190 * MS, 190 * MS));
        assert!(t.dran(1000 * MS, 100 * MS, 190 * MS, 200 * MS));
        // echter Stau: aufholen
        assert!(t.dran(1000 * MS, 100 * MS, 351 * MS, 150 * MS));
    }

    #[test]
    fn ohne_aufnahmezeit_sofort() {
        let mut t = Takt::default();
        t.angekommen(5, 0);
        assert_eq!(t.zeigen_um(0, 5), 5);
        assert_eq!(t.zeigen_um(9, 5), 5);
        t.glaettung(Glaettung::Aus);
        t.angekommen(50, 20);
        assert_eq!((t.puffer_ns(), t.zeigen_um(20, 50)), (0, 50));
    }
}
