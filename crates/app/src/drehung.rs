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
/// Spätestens dann geht es los, auch wenn im Bild kein Beginn zu sehen war. In der Aufnahme eines iPhones stand das
/// alte Bild nach dem Drehen meist 75 bis 135 ms still, einmal 200 ms.
pub const HALT: f32 = 0.28;
/// So weit ist die iOS-Animation im Mittel schon, wenn sie im Bild auffällt
pub const BEGINN: f32 = 0.017;

/// Dauer der iOS-Drehanimation für `grad` Grad. iPhone: gemessen (0,3 s für eine Vierteldrehung, 0,6 s für eine halbe),
/// iPad: nach Apples `statusBarOrientationAnimationDuration`.
pub fn ios_dauer(ipad: bool, grad: f32) -> f32 {
    (if ipad { 0.4 } else { 0.3 }) * grad.abs() / 90.0
}

/// So lange dreht iOS schon, wenn sein Bild von `ganz` Grad `grad` zurückgelegt hat (Sekunden)
pub fn ios_zeit(grad: f32, ganz: f32, dauer: f32) -> f32 {
    let (soll, mut a, mut b) = ((grad / ganz).abs().min(1.0), 0.0, 1.0);
    for _ in 0..16 {
        let m = (a + b) / 2.0;
        if sanft(m).0 < soll { a = m } else { b = m }
    }
    a * dauer
}

/// Verlauf der iOS-Animation (`easeInEaseOut`, Bézier 0,42/0/0,58/1): zurückgelegter Anteil und Tempo zur Zeit `x` (0–1)
fn sanft(x: f32) -> (f32, f32) {
    if x <= 0.0 || x >= 1.0 {
        return (x.clamp(0.0, 1.0), 0.0);
    }
    let zeit = |u: f32| 3.0 * (1.0 - u) * (1.0 - u) * u * 0.42 + 3.0 * (1.0 - u) * u * u * 0.58 + u * u * u;
    let (mut a, mut b) = (0.0, 1.0);
    for _ in 0..22 {
        let m = (a + b) / 2.0;
        if zeit(m) < x { a = m } else { b = m }
    }
    let u = (a + b) / 2.0;
    let dx = 3.0 * (1.0 - u) * (1.0 - u) * 0.42 + 6.0 * (1.0 - u) * u * 0.16 + 3.0 * u * u * 0.42;
    (u * u * (3.0 - 2.0 * u), 6.0 * u * (1.0 - u) / dx)
}

/// Fester Zeitplan einer Drehung, im Gleichschritt mit der Animation auf dem Gerät
#[derive(Clone, Copy, Debug)]
struct Plan {
    /// Sekunden seit Beginn, negativ = wartet noch
    zeit: f32,
    dauer: f32,
    /// Grad und Zoom, die der Plan insgesamt zurücklegt
    grad: f32,
    zoom: f32,
}

impl Plan {
    /// (Anteil, Tempo je Sekunde)
    fn stand(&self) -> (f32, f32) {
        let (s, v) = sanft(self.zeit / self.dauer);
        (s, v / self.dauer)
    }
}

/// Läuft gerade eine Drehung? Winkel, Größe und Überblendung kommen aus einem Guss und lassen sich
/// jederzeit umkehren: Dreht jemand das Gerät mitten in der Animation zurück, geht es ohne Halt weich zurück.
///
/// Zwei Arten: `nach` federt sofort los und blendet das alte Bild in das neue über. `folgen` dreht den Rahmen im
/// Gleichschritt gegen die Drehanimation, die iOS im Bild mitschickt: Der Inhalt bleibt dabei die ganze Zeit aufrecht.
#[derive(Clone, Copy, Debug)]
pub struct Drehung {
    /// Lage am Ende in Grad, im Uhrzeigersinn (−90 = links herum, 0 = hochkant, 90 = rechts herum)
    ziel: f32,
    /// Abstand zum Ziel (ohne Plan) bzw. zum Plan in Grad, federt auf 0
    winkel: Spring,
    /// gezeigte Größe ÷ Größe in der neuen Lage, Abstand zu 1 bzw. zum Plan, federt auf 0
    zoom: Spring,
    plan: Option<Plan>,
    /// 0 = altes Bild, 1 = neues Bild
    blende: Spring,
    laeuft: bool,
    takt: Takt,
}

impl Default for Drehung {
    fn default() -> Self {
        Self { ziel: 0.0, winkel: Spring::new(0.0), zoom: Spring::new(0.0), plan: None, blende: Spring::new(1.0), laeuft: false, takt: Takt::default() }
    }
}

impl Drehung {
    /// Winkel in Grad, im Uhrzeigersinn
    pub fn grad(&self) -> f32 {
        self.ziel + self.winkel.v - self.plan.map_or(0.0, |p| p.grad * (1.0 - p.stand().0))
    }

    pub fn zoom(&self) -> f32 {
        1.0 + self.zoom.v - self.plan.map_or(0.0, |p| p.zoom * (1.0 - p.stand().0))
    }

    /// Tempo von Winkel und Zoom je Sekunde
    fn tempo(&self) -> (f32, f32) {
        let (g, z) = self.plan.map_or((0.0, 0.0), |p| (p.grad * p.stand().1, p.zoom * p.stand().1));
        (self.winkel.tempo() + g, self.zoom.tempo() + z)
    }

    pub fn blende(&self) -> f32 {
        self.blende.v.clamp(0.0, 1.0)
    }

    pub fn laeuft(&self) -> bool {
        self.laeuft
    }

    fn start(&mut self, ziel: f32) -> (f32, (f32, f32)) {
        if !self.laeuft {
            // nach einer Pause sagt der letzte Bildabstand nichts über den Takt
            self.takt = Takt::default();
        }
        self.laeuft = true;
        // gleiche Lage, anders gezählt (−270 = 90): von dort aus, wo es zum Ziel nicht weiter als eine halbe Drehung ist
        let mut von = self.grad();
        while von - ziel > 180.5 {
            von -= 360.0;
        }
        while ziel - von > 180.5 {
            von += 360.0;
        }
        (von, self.tempo())
    }

    /// Neue Lage (`grad`: −90, 0 oder 90) weich ansteuern. `zoom` = gezeigte Größe ÷ Größe in der neuen Lage.
    pub fn nach(&mut self, grad: f32, zoom: f32) {
        let (von, (tw, tz)) = self.start(grad);
        self.ziel = grad;
        self.plan = None;
        self.winkel = Spring::bewegt(von - grad, tw);
        self.zoom = Spring::bewegt(zoom - 1.0, tz);
        self.blende.snap(0.0);
    }

    /// Neue Lage im Gleichschritt mit dem Gerät ansteuern: wartet auf `los`
    /// (höchstens `halt` Sekunden) und dauert dann `dauer`.
    pub fn folgen(&mut self, grad: f32, zoom: f32, dauer: f32, halt: f32) {
        let (von, (tw, tz)) = self.start(grad);
        self.ziel = grad;
        self.plan = Some(Plan { zeit: -halt, dauer, grad: grad - von, zoom: 1.0 - zoom });
        self.winkel = Spring::bewegt(0.0, tw);
        self.zoom = Spring::bewegt(0.0, tz);
        // Das neue Bild zeigt am Anfang dasselbe wie das alte: nichts zu überblenden
        self.blende.snap(1.0);
    }

    /// Das Gerät dreht sein Bild schon seit `vor` Sekunden: an der Stelle einsteigen, ohne dass der Rahmen springt
    pub fn los(&mut self, vor: f32) {
        let (g, z) = (self.grad(), self.zoom());
        let Some(p) = self.plan.as_mut().filter(|p| p.zeit < 0.0) else { return };
        p.zeit = vor;
        self.winkel.v += g - self.grad();
        self.zoom.v += z - self.zoom();
    }

    /// Wartet noch auf `los`: doch in die andere Richtung drehen
    pub fn andersherum(&mut self) {
        if let Some(p) = self.plan.as_mut().filter(|p| p.zeit < 0.0) {
            self.ziel -= 2.0 * p.grad;
            p.grad = -p.grad;
        }
    }

    /// Ohne Animation in die Lage springen
    pub fn setzen(&mut self, grad: f32) {
        *self = Self { ziel: grad - 360.0 * (grad / 360.0).round(), ..Self::default() };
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
        if let Some(p) = &mut self.plan {
            p.zeit += dt;
            if p.zeit >= p.dauer {
                self.plan = None;
            }
        }
        self.winkel.step(0.0, dt, DAUER, 1.0);
        self.zoom.step(0.0, dt, DAUER, 1.0);
        // das alte Bild ist weg, bevor die Drehung ganz steht
        self.blende.step(1.0, dt, DAUER * 0.6, 1.0);
        if self.plan.is_some() || self.winkel.v.abs() > FERTIG || self.zoom.v.abs() > 0.001 {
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
    fn folgt_der_ios_animation() {
        // Winkel, die iOS im Bild zeigt, aus einer Aufnahme (Zeit seit Beginn in s, Grad): Inhalt bleibt auf 3° aufrecht
        let ios = [(0.066, 4.0), (0.099, 9.0), (0.150, 25.0), (0.167, 30.0)];
        for (t, g) in ios {
            assert!((sanft(t / ios_dauer(false, 180.0)).0 * 180.0 - g).abs() < 3.0, "{t}");
        }
        for (ziel, zoom, dauer) in [(-90.0f32, 1.2, ios_dauer(false, 90.0)), (90.0, 1.0, ios_dauer(true, 90.0))] {
            let mut d = Drehung::default();
            d.folgen(ziel, zoom, dauer, HALT);
            for _ in 0..5 {
                d.schritt(1.0 / 60.0);
                assert_eq!((d.grad(), d.zoom(), d.blende()), (0.0, zoom, 1.0), "wartet");
            }
            d.los(BEGINN);
            assert!(d.grad().abs() < 1e-3 && (d.zoom() - zoom).abs() < 1e-4);
            let v = lauf(&mut d, 1.0 / 60.0);
            assert!(v.windows(2).all(|w| (w[1] - w[0]) * ziel.signum() >= -1e-3));
            assert_eq!((d.grad(), d.zoom(), d.laeuft()), (ziel, 1.0, false));
            for (i, g) in v.iter().enumerate() {
                let soll = ziel * sanft((BEGINN + i as f32 / 60.0) / dauer).0;
                assert!((g - soll).abs() < 1.5, "Bild {i}: {g} statt {soll}");
            }
        }
    }

    #[test]
    fn wartet_nicht_ewig() {
        let mut d = Drehung::default();
        d.folgen(90.0, 1.0, 0.3, HALT);
        let n = lauf(&mut d, 1.0 / 60.0).len();
        assert!((30..50).contains(&n), "{n}");
        // zu spätes `los` ändert nichts mehr
        d.los(0.2);
        assert_eq!(d.grad(), 90.0);
    }

    #[test]
    fn halbe_drehung_ueber_kopf() {
        let mut d = Drehung::default();
        d.setzen(-90.0);
        d.folgen(90.0, 1.0, 0.6, 0.3);
        assert_eq!(d.grad(), -90.0);
        d.andersherum();
        assert_eq!(d.grad(), -90.0);
        let zeit = ios_zeit(9.0, 180.0, 0.6);
        assert!((0.08..0.11).contains(&zeit), "{zeit}");
        d.los(zeit);
        for _ in 0..18 {
            d.schritt(1.0 / 60.0);
        }
        assert!((-240.0..-190.0).contains(&d.grad()), "{}", d.grad());
        // mittendrin hochkant: auf dem kurzen Weg zurück, ohne Sprung in der Lage
        let vorher = d.grad();
        let mut e = d;
        e.nach(0.0, 1.0);
        assert!(((e.grad() - vorher) / 360.0).fract().abs() < 1e-4);
        lauf(&mut e, 1.0 / 60.0);
        assert_eq!(e.grad(), 0.0);
        lauf(&mut d, 1.0 / 60.0);
        assert_eq!(d.grad(), 90.0);
    }

    #[test]
    fn umkehren_im_gleichschritt_ohne_ruck() {
        let mut d = Drehung::default();
        d.folgen(90.0, 1.0, 0.3, HALT);
        d.los(BEGINN);
        let mut v = vec![0.0, 0.0];
        for _ in 0..9 {
            d.schritt(1.0 / 60.0);
            v.push(d.grad());
        }
        d.folgen(0.0, 1.0, 0.3, HALT);
        v.extend(lauf(&mut d, 1.0 / 60.0).into_iter().skip(1));
        assert_eq!(d.grad(), 0.0);
        let ruck = v.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
        assert!(ruck < 6.0, "{ruck}");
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
