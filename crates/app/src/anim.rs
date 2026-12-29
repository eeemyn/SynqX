//! Federn für weiche Animationen im Stil von Apple (SwiftUI `.spring(response:dampingFraction:)`).

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub v: f32,
    vel: f32,
}

impl Spring {
    pub const fn new(v: f32) -> Self {
        Spring { v, vel: 0.0 }
    }

    /// Feder, die sich schon bewegt (`vel` je Sekunde)
    pub const fn bewegt(v: f32, vel: f32) -> Self {
        Spring { v, vel }
    }

    /// Geschwindigkeit je Sekunde
    pub fn tempo(&self) -> f32 {
        self.vel
    }

    /// Sofort auf einen Wert setzen (ohne Animation)
    pub fn snap(&mut self, v: f32) {
        self.v = v;
        self.vel = 0.0;
    }

    /// Einen Schritt Richtung `target`. `response` = Dauer einer Schwingung in Sekunden,
    /// `damping` = 1.0 ohne Nachschwingen, kleiner = leicht federnd. Gibt zurück, ob sie sich noch bewegt.
    pub fn step(&mut self, target: f32, dt: f32, response: f32, damping: f32) -> bool {
        if self.v == target && self.vel == 0.0 {
            return false;
        }
        let w = std::f32::consts::TAU / response.max(0.01);
        let (k, c) = (w * w, 2.0 * damping * w);
        let mut t = dt.min(0.1);
        while t > 0.0 {
            let h = t.min(0.004);
            let a = k * (target - self.v) - c * self.vel;
            self.vel += a * h;
            self.v += self.vel * h;
            t -= h;
        }
        if (target - self.v).abs() < 0.0015 && self.vel.abs() < 0.02 {
            self.snap(target);
            false
        } else {
            true
        }
    }
}

/// Handygröße beim Drehen: passt das Gerät in der neuen Lage nicht auf den Bildschirm, wird es kleiner.
/// Zurückgedreht bekommt es wieder die gewünschte Größe, solange sie inzwischen niemand geändert hat.
#[derive(Clone, Copy, Debug, Default)]
pub struct DrehGroesse {
    /// (gewünschte Breite, zuletzt daraus gesetzte Breite)
    merk: Option<(f32, f32)>,
}

impl DrehGroesse {
    /// Neue Handybreite: `jetzt` = aktuelle Breite, `max` = größte Breite, die in der neuen Lage passt
    pub fn drehen(&mut self, jetzt: f32, max: f32) -> f32 {
        // kleine Abweichung = nur auf ganze Pixel gerundete Fenstergröße
        let wunsch = match self.merk {
            Some((w, gesetzt)) if (gesetzt - jetzt).abs() < 1.5 => w,
            _ => jetzt,
        };
        let neu = wunsch.min(max);
        self.merk = Some((wunsch, neu));
        neu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drehen_begrenzt_und_stellt_zurueck() {
        let mut g = DrehGroesse::default();
        // quer angepasst (944), hochkant passen nur 682
        assert_eq!(g.drehen(944.0, 682.0), 682.0);
        assert_eq!(g.drehen(682.6, 944.0), 944.0);
        // unterwegs von Hand verkleinert: die neue Größe bleibt
        assert_eq!(g.drehen(944.0, 682.0), 682.0);
        assert_eq!(g.drehen(500.0, 944.0), 500.0);
        // passt in beiden Lagen: unverändert
        assert_eq!(g.drehen(300.0, 682.0), 300.0);
    }

    #[test]
    fn kommt_an() {
        let mut s = Spring::new(0.0);
        let mut n = 0;
        while s.step(1.0, 1.0 / 60.0, 0.35, 0.8) {
            n += 1;
            assert!(n < 200);
        }
        assert_eq!(s.v, 1.0);
    }
}
