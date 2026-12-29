//! Drehung des Geräts: Verlauf der Animation und Wahl der Richtung (Windows und Linux gemeinsam).

use crate::anim::Spring;

/// Seite, auf die sich das Gerät quer dreht (−90 = links herum, 90 = rechts herum), das Genaueste zuerst:
/// fest eingestellt (`fest`), vom Gerät gemeldet oder von Hand umgedreht (`lage` in Vierteldrehungen),
/// iPad mit Kamera auf der langen Seite (`kamera_laengs`): Die gehört quer nach oben, sonst wie zuletzt.
pub fn seite(fest: Option<f32>, lage: Option<i8>, kamera_laengs: bool, zuletzt: f32) -> f32 {
    match (fest, lage) {
        (Some(grad), _) => grad,
        (_, Some(l)) if l != 0 => 90.0 * l.signum() as f32,
        _ if kamera_laengs => -90.0,
        _ => zuletzt,
    }
}

/// Dauer einer Schwingung der Dreh-Feder in Sekunden (ohne Nachschwingen, nach rund 0,45 s ist es zu Ende)
pub const DAUER: f32 = 0.44;
/// ab hier ist kein Unterschied mehr zu sehen (Grad)
const FERTIG: f32 = 0.05;

/// Läuft gerade eine Drehung? Winkel, Größe und Überblendung kommen aus einem Guss und lassen sich
/// jederzeit umkehren: Dreht jemand das Gerät mitten in der Animation zurück, geht es ohne Halt weich zurück.
#[derive(Clone, Copy, Debug)]
pub struct Drehung {
    /// Winkel in Grad, im Uhrzeigersinn (−90 = links herum, 0 = hochkant, 90 = rechts herum)
    winkel: Spring,
    ziel: f32,
    /// gezeigte Größe ÷ Größe in der neuen Lage, gleitet auf 1
    zoom: Spring,
    /// 0 = altes Bild, 1 = neues Bild
    blende: Spring,
    laeuft: bool,
    takt: Takt,
}

impl Default for Drehung {
    fn default() -> Self {
        Self { winkel: Spring::new(0.0), ziel: 0.0, zoom: Spring::new(1.0), blende: Spring::new(1.0), laeuft: false, takt: Takt::default() }
    }
}

impl Drehung {
    /// Winkel in Grad, im Uhrzeigersinn
    pub fn grad(&self) -> f32 {
        self.winkel.v
    }

    pub fn zoom(&self) -> f32 {
        self.zoom.v
    }

    pub fn blende(&self) -> f32 {
        self.blende.v.clamp(0.0, 1.0)
    }

    pub fn laeuft(&self) -> bool {
        self.laeuft
    }

    /// Neue Lage (`grad`: −90, 0 oder 90) weich ansteuern. `zoom` = gezeigte Größe ÷ Größe in der neuen Lage.
    pub fn nach(&mut self, grad: f32, zoom: f32) {
        self.ziel = grad;
        self.zoom.v = zoom;
        self.blende.snap(0.0);
        if !self.laeuft {
            // nach einer Pause sagt der letzte Bildabstand nichts über den Takt
            self.takt = Takt::default();
        }
        self.laeuft = true;
    }

    /// Ohne Animation in die Lage springen
    pub fn setzen(&mut self, grad: f32) {
        *self = Self { winkel: Spring::new(grad), ziel: grad, ..Self::default() };
    }

    /// Laufende Drehung sofort beenden
    pub fn beenden(&mut self) {
        self.setzen(self.ziel);
    }

    /// Einen Schritt weiter (`dt` = Zeit seit dem letzten Bild). true = gerade angekommen.
    pub fn schritt(&mut self, dt: f32) -> bool {
        if !self.laeuft {
            return false;
        }
        let dt = self.takt.glatt(dt);
        self.winkel.step(self.ziel, dt, DAUER, 1.0);
        self.zoom.step(1.0, dt, DAUER, 1.0);
        // das alte Bild ist weg, bevor die Drehung ganz steht
        self.blende.step(1.0, dt, DAUER * 0.6, 1.0);
        if (self.winkel.v - self.ziel).abs() > FERTIG || (self.zoom.v - 1.0).abs() > 0.001 {
            return false;
        }
        self.beenden();
        true
    }
}

/// Gleicht den Zeitschritt der Animation an den Takt des Bildschirms an. Die gemessene Zeit zwischen zwei
/// Bildern schwankt um einige Millisekunden, obwohl der Bildschirm sie gleichmäßig zeigt: Das sähe wie leichtes
/// Zittern aus. Auf Dauer läuft die Animation trotzdem genau in echter Zeit.
#[derive(Clone, Copy, Debug, Default)]
struct Takt {
    /// geschätzter Bildabstand (0 = noch keiner)
    abstand: f32,
    /// gemessene Zeit, die noch nicht gezeigt wurde (kann negativ sein)
    offen: f32,
}

impl Takt {
    fn glatt(&mut self, dt: f32) -> f32 {
        let dt = dt.clamp(0.0, 0.1);
        if self.abstand == 0.0 {
            self.abstand = dt;
        } else {
            // Ausreißer (ausgelassenes Bild) verändern die Schätzung kaum
            self.abstand += (dt.clamp(self.abstand * 0.6, self.abstand * 1.6) - self.abstand) * 0.15;
        }
        self.offen += dt;
        let raus = (self.abstand + (self.offen - self.abstand) * 0.25).clamp(0.0, 0.1);
        self.offen -= raus;
        raus
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lauf(d: &mut Drehung, dt: f32) -> Vec<f32> {
        let mut v = vec![d.grad()];
        for _ in 0..400 {
            let da = d.schritt(dt);
            v.push(d.grad());
            if da {
                return v;
            }
        }
        panic!("kommt nicht an");
    }

    #[test]
    fn dreht_weich_ohne_ueberschwingen() {
        for hz in [30.0, 60.0, 144.0, 240.0] {
            for ziel in [-90.0f32, 90.0] {
                let mut d = Drehung::default();
                d.nach(ziel, 1.2);
                let v = lauf(&mut d, 1.0 / hz);
                assert_eq!((d.grad(), d.zoom(), d.blende(), d.laeuft()), (ziel, 1.0, 1.0, false));
                assert!(v.windows(2).all(|w| (w[1] - w[0]) * ziel.signum() >= -1e-3), "{hz} Hz: läuft rückwärts");
                let dauer = v.iter().position(|a| (a - ziel).abs() < 1.0).unwrap() as f32 / hz;
                assert!((0.3..0.6).contains(&dauer), "{hz} Hz: {dauer} s");
                // läuft aus, statt am Ende einzurasten
                let schritte: Vec<f32> = v.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
                assert!(schritte[schritte.len() - 1] < schritte[schritte.len() - 2] + 0.06, "{hz} Hz: {schritte:?}");
            }
        }
    }

    #[test]
    fn richtung_waehlen() {
        assert_eq!(seite(Some(90.0), Some(-1), true, -90.0), 90.0);
        assert_eq!(seite(None, Some(-1), false, 90.0), -90.0);
        assert_eq!(seite(None, Some(1), true, -90.0), 90.0);
        // hochkant gemeldet, das Bild ist aber schon quer: noch keine Auskunft
        assert_eq!(seite(None, Some(0), false, 90.0), 90.0);
        assert_eq!(seite(None, None, true, 90.0), -90.0);
        assert_eq!(seite(None, None, false, -90.0), -90.0);
    }

    #[test]
    fn umkehren_ohne_ruck() {
        let mut d = Drehung::default();
        d.nach(90.0, 1.0);
        let mut v = vec![0.0, 0.0];
        for _ in 0..8 {
            d.schritt(1.0 / 60.0);
            v.push(d.grad());
        }
        d.nach(0.0, 1.0);
        v.extend(lauf(&mut d, 1.0 / 60.0).into_iter().skip(1));
        assert_eq!(d.grad(), 0.0);
        // Geschwindigkeit ändert sich nie sprunghaft (Grad je Bild)
        let ruck = v.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
        assert!(ruck < 6.0, "{ruck}");
    }

    #[test]
    fn takt_glaettet_und_bleibt_in_echter_zeit() {
        let mut t = Takt::default();
        let roh: Vec<f32> = (0..200).map(|i| 1.0 / 60.0 + if i % 2 == 0 { 0.004 } else { -0.004 }).collect();
        let glatt: Vec<f32> = roh.iter().map(|d| t.glatt(*d)).collect();
        assert!((roh.iter().sum::<f32>() - glatt.iter().sum::<f32>()).abs() < 0.02);
        let schwankung = |v: &[f32]| v[20..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(schwankung(&glatt) < 0.45 * schwankung(&roh), "{} {}", schwankung(&glatt), schwankung(&roh));
        // ein ausgelassenes Bild wird aufgeholt
        let mut t = Takt::default();
        let (mut ist, mut soll) = (0.0, 0.0);
        for i in 0..60 {
            let d = if i == 20 { 0.05 } else { 1.0 / 60.0 };
            soll += d;
            ist += t.glatt(d);
        }
        assert!((soll - ist).abs() < 0.001);
    }
}
