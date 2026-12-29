//! Geräterahmen als fertiges Bild: Metall mit Lichtreflexen, Glaskante, Tasten, Antennenstreifen, Schatten.
//! Gemeinsam für Windows (Direct2D) und Linux (egui).
//!
//! Der Rahmen wird Bildpunkt für Bildpunkt berechnet wie eine kleine 3D-Szene: Aus dem Abstand zur Gehäusekante
//! ergibt sich die Neigung der Oberfläche, daraus und aus der Lichtrichtung die Helligkeit. Das passiert nur, wenn
//! sich Größe, Modell oder Farbe ändern (wenige Millisekunden); beim Spiegeln und Drehen wird das Bild nur gezeichnet.
//!
//! Lichtverlauf und Maße der Kanten sind nach Produktfotos eingestellt, es stecken keine fremden Bilder darin.

use crate::modelle::{Android, Bauart, Kamera, Metall, Modell, Seite, Taste};
use crate::rahmen::{umriss, Masse, P, R, REICHWEITE};
use crate::ui::Style;

/// Was gezeichnet wird, unabhängig von Größe und Licht
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geraet {
    pub style: Style,
    pub modell: Option<&'static Modell>,
    pub android: Option<Android>,
    /// faltbares iPhone aufgeklappt
    pub innen: bool,
    pub rand: u32,
    pub front: u32,
}

/// Fertiges Bild, Farben mit Deckkraft vormultipliziert (R, G, B, A)
pub struct Bild {
    pub w: usize,
    pub h: usize,
    /// Lage der linken oberen Ecke relativ zur Gerätemitte (`Masse::mitte`), in Bildpunkten des Rahmens
    pub links: f32,
    pub oben: f32,
    /// Bildpunkte des Rahmens je Bildpunkt dieses Bildes (Schatten: grober)
    pub raster: f32,
    pub punkte: Vec<u8>,
}

/// Kameralinse als Kreise: Versatz nach unten, Radius, Farbe, Deckkraft (Vielfache des Linsenradius)
pub const LINSE: [(f32, f32, u32, f32); 7] = [
    (0.0, 1.0, 0x0c0f14, 1.0),
    (0.0, 0.86, 0x06080b, 1.0),
    (0.0, 0.5, 0x11142c, 1.0),
    (-0.2, 0.27, 0x1b4d6b, 0.9),
    (0.2, 0.25, 0x3d1478, 0.9),
    (0.0, 0.17, 0x04050c, 1.0),
    (-0.24, 0.08, 0xb8d4f0, 0.75),
];

type F3 = [f32; 3];

fn farbe(c: u32) -> F3 {
    [((c >> 16) & 0xff) as f32 / 255.0, ((c >> 8) & 0xff) as f32 / 255.0, (c & 0xff) as f32 / 255.0]
}

fn misch(a: F3, b: F3, t: f32) -> F3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn mal(a: F3, k: f32) -> F3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// Glocke um `m` mit Breite `b`
fn glocke(x: f32, m: f32, b: f32) -> f32 {
    let v = (x - m) / b;
    (-v * v).exp()
}

fn stufe(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Kurve durch gleichmäßig verteilte Stützwerte
fn kurve<const N: usize>(werte: [f32; N], t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0) * (N - 1) as f32;
    let i = (x as usize).min(N - 2);
    let f = x - i as f32;
    let f = f * f * (3.0 - 2.0 * f);
    werte[i] + (werte[i + 1] - werte[i]) * f
}

/// Zufallswert −0,5 bis 0,5 je Bildpunkt, bei gleicher Stelle immer gleich
fn korn(x: usize, y: usize) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65535.0 - 0.5
}

/// Stetige Ecke als Linienzug, Koordinaten = Abstand von beiden Kanten ÷ Eckradius
struct Ecke {
    pts: Vec<P>,
    /// nächster Punkt je Richtung vom Krümmungsmittelpunkt (0 bis 90°)
    start: Vec<u8>,
}

const ECKE_N: usize = 96;

impl Ecke {
    fn neu() -> Self {
        // oben rechts aus dem gemeinsamen Umriss holen: Radius 1, weit genug weg von den anderen Ecken
        let u = umriss((0.0, 0.0, 10.0, 10.0), 1.0, 1.0);
        let (start, kurven) = u.ecken[0];
        let n = ECKE_N / 3;
        let mut pts = vec![start];
        let mut von = start;
        for [a, b, c] in kurven {
            for i in 1..=n {
                let t = i as f32 / n as f32;
                let s = 1.0 - t;
                let f = |p: f32, q: f32, r: f32, z: f32| s * s * s * p + 3.0 * s * s * t * q + 3.0 * s * t * t * r + t * t * t * z;
                pts.push((f(von.0, a.0, b.0, c.0), f(von.1, a.1, b.1, c.1)));
            }
            von = c;
        }
        // (Abstand von der senkrechten, Abstand von der waagerechten Kante)
        let pts: Vec<P> = pts.into_iter().map(|(x, y)| (10.0 - x, y)).collect();
        let mut start = Vec::with_capacity(ECKE_N + 1);
        let mut i = 0;
        for w in 0..=ECKE_N {
            while i + 1 < pts.len() && Self::richtung(pts[i].0, pts[i].1) < w as f32 / ECKE_N as f32 {
                i += 1;
            }
            start.push(i as u8);
        }
        Ecke { pts, start }
    }

    /// Richtung vom Krümmungsmittelpunkt aus: 0 = zur waagerechten Kante, 1 = zur senkrechten
    fn richtung(a: f32, b: f32) -> f32 {
        let (x, y) = ((REICHWEITE - a).max(0.0), (REICHWEITE - b).max(1e-6));
        x.atan2(y) / std::f32::consts::FRAC_PI_2
    }

    /// Abstand nach innen und Richtung nach außen (in den Achsen „zur senkrechten“, „zur waagerechten Kante“)
    fn abstand(&self, a: f32, b: f32) -> (f32, P) {
        let p = &self.pts;
        let d2 = |i: usize| (p[i].0 - a).powi(2) + (p[i].1 - b).powi(2);
        // Startpunkt aus der Richtung zum Krümmungsmittelpunkt, dann zum nächsten Punkt laufen
        let mut i = self.start[(Self::richtung(a, b) * ECKE_N as f32) as usize] as usize;
        let mut best = d2(i);
        loop {
            if i + 1 < p.len() && d2(i + 1) < best {
                i += 1;
            } else if i > 0 && d2(i - 1) < best {
                i -= 1;
            } else {
                break;
            }
            best = d2(i);
        }
        // Fußpunkt auf dem näheren Nachbarstück
        let j = if i + 1 == p.len() || (i > 0 && d2(i - 1) < d2(i + 1)) { i - 1 } else { i };
        let (q, r) = (p[j], p[j + 1]);
        let (ex, ey) = (r.0 - q.0, r.1 - q.1);
        let l = (ex * ex + ey * ey).sqrt().max(1e-9);
        // Kurve läuft von der waagerechten zur senkrechten Kante; nach außen = zu kleineren Abständen
        let (nx, ny) = (ey / l, -ex / l);
        let (nx, ny) = if nx + ny > 0.0 { (-nx, -ny) } else { (nx, ny) };
        (((q.0 - a) * nx + (q.1 - b) * ny), (nx, ny))
    }
}

/// Rechteck mit stetigen Ecken: Abstand nach innen (negativ = außerhalb) und Richtung nach außen.
/// Tiefer als `genug` im Inneren ist der Abstand nur eine Untergrenze.
struct Form<'a> {
    r: R,
    rl: f32,
    rr: f32,
    ecke: &'a Ecke,
}

impl Form<'_> {
    fn abstand(&self, x: f32, y: f32, genug: f32) -> (f32, P) {
        let (l, t, r, b) = self.r;
        let links = x < (l + r) / 2.0;
        let oben = y < (t + b) / 2.0;
        let (a, sx) = if links { (x - l, -1.0) } else { (r - x, 1.0) };
        let (c, sy) = if oben { (y - t, -1.0) } else { (b - y, 1.0) };
        let max = ((r - l).min(b - t) / 2.0).max(0.0) / REICHWEITE;
        let rad = (if links { self.rl } else { self.rr }).clamp(0.01, max.max(0.01));
        let weit = rad * REICHWEITE;
        if a < weit && c < weit {
            // tief im Inneren reicht eine Schätzung: Dort liegt nur die einfarbige Front
            let innen = rad - ((rad - a).powi(2) + (rad - c).powi(2)).sqrt() - 0.03 * rad;
            if innen > genug {
                return (innen, (0.0, 0.0));
            }
            let (d, (nx, ny)) = self.ecke.abstand(a / rad, c / rad);
            // nx/ny zeigen zu kleineren Abständen, also zur jeweiligen Kante
            (d * rad, (-nx * sx, -ny * sy))
        } else if a < c {
            (a, (sx, 0.0))
        } else {
            (c, (0.0, sy))
        }
    }
}

/// Aussehen des Metalls an einer Stelle: Grundfarbe und Stärke des Lichtreflexes (0..1)
#[derive(Clone, Copy, Default)]
struct Stoff {
    grund: F3,
    reflex: f32,
}

struct Licht {
    /// Richtung „oben“ im Gerät (das Licht kommt immer von oben, auch wenn das Gerät quer liegt)
    auf: P,
    /// Hauptlicht: von oben links
    haupt: P,
}

impl Licht {
    /// `winkel` = Drehung des Geräts in Grad (im Uhrzeigersinn)
    fn neu(winkel: f32) -> Self {
        let (s, c) = winkel.to_radians().sin_cos();
        let dreh = |(x, y): P| (c * x + s * y, -s * x + c * y);
        Licht { auf: dreh((0.0, -1.0)), haupt: dreh((-0.57, -0.82)) }
    }
}

/// Metallkante: `t` = 0 außen … 1 am Glas, `n` = Richtung nach außen
fn metall(t: f32, n: P, li: &Licht, basis: F3, art: Metall, bau: Bauart) -> Stoff {
    let auf = n.0 * li.auf.0 + n.1 * li.auf.1;
    let zum = (n.0 * li.haupt.0 + n.1 * li.haupt.1).max(0.0);
    let weg = (-(n.0 * li.haupt.0 + n.1 * li.haupt.1)).max(0.0);
    // Neigung der Fläche: außen steht sie senkrecht, am Glas liegt sie fast flach
    let kipp = match bau {
        // runde Kante
        Bauart::Rund => (1.0 - t * 0.94).max(0.0),
        // flache Seite mit schmaler Fase
        Bauart::Kantig => kurve([1.0, 0.72, 0.5, 0.4, 0.36, 0.34], t),
    };
    let flach = (1.0 - kipp * kipp).max(0.0).sqrt();
    // helle Gehäuse bekommen einen schwächeren Aufschlag, sonst brennt der Reflex aus
    let hell = 0.3 * basis[0] + 0.59 * basis[1] + 0.11 * basis[2];
    let (k, reflex) = match art {
        Metall::Matt | Metall::Titan => {
            // seidenmatt: ein breiter, weicher Reflex vor dem Glas, außen dunkler
            let k = 0.42 + 0.6 * flach + 0.17 * auf * (0.35 + 0.65 * kipp);
            let (m, b, st) = match (art, bau) {
                (Metall::Titan, _) => (0.75, 0.16, 0.76),
                (_, Bauart::Kantig) => (0.72, 0.18, 0.7),
                _ => (0.76, 0.14, 0.78),
            };
            let kante = if bau == Bauart::Kantig { 0.3 * glocke(t, 0.2, 0.09) } else { 0.0 };
            let front = (st * glocke(t, m, b) + kante) * (0.95 + 0.2 * auf);
            let glanz = 0.5 * zum.powi(5) * glocke(t, 0.55, 0.32) + 0.2 * weg.powi(8) * glocke(t, 0.3, 0.22);
            (k, front + glanz)
        }
        Metall::Poliert => {
            // poliert: scharfe Spiegelung mit dunklem Band dazwischen. In den Ecken wandert sie, weil sich dort
            // die Fläche dreht und andere Teile des Raums spiegelt.
            let schub = 0.16 * (2.0 * n.0 * n.1) * (li.haupt.0 * li.haupt.1).signum();
            let u = (t + schub * (1.0 - (2.0 * t - 1.0).powi(2))).clamp(0.0, 1.0);
            let k = match bau {
                Bauart::Rund => kurve([0.95, 0.5, 0.34, 0.42, 0.8, 1.02, 1.1, 1.1, 0.95, 0.55], u),
                Bauart::Kantig => kurve([0.75, 0.55, 0.9, 1.05, 0.72, 0.62, 0.78, 1.05, 1.05, 0.6], u),
            } + 0.13 * auf;
            let front = match bau {
                Bauart::Rund => 0.72 * glocke(u, 0.73, 0.13) + 0.26 * glocke(u, 0.05, 0.07),
                Bauart::Kantig => 0.62 * glocke(u, 0.3, 0.09) + 0.6 * glocke(u, 0.84, 0.1),
            } * (0.86 + 0.28 * auf);
            let glanz = 0.55 * zum.powi(6) * glocke(t, 0.5, 0.26) + 0.3 * weg.powi(10) * glocke(t, 0.3, 0.16);
            (k, front + glanz)
        }
    };
    // letzte Rundung vor dem Glas: läuft in die dunkle Fuge
    let fuge = 1.0 - 0.72 * stufe(0.88, 1.0, t);
    let grund = if k > 1.0 { misch(basis, [1.0; 3], (k - 1.0) * 0.6) } else { mal(basis, k.max(0.0)) };
    Stoff { grund: mal(grund, fuge), reflex: (reflex * fuge * (1.0 - 0.28 * hell)).clamp(0.0, 0.95) }
}

/// Glas ab der Metallkante: `mm` = Abstand davon. Die Kante ist gerundet und fängt Licht, danach wird es tiefschwarz.
fn glas(mm: f32, n: P, li: &Licht, front: F3, hell: bool) -> F3 {
    let auf = n.0 * li.auf.0 + n.1 * li.auf.1;
    if hell {
        // weiße Front (Modelle mit Home-Taste): Kante leicht abgesetzt
        let k = 1.0 - 0.3 * (1.0 - mm / 0.5).clamp(0.0, 1.0).powi(2) * (1.0 - 0.3 * auf);
        return mal(front, k);
    }
    let v = (1.0 - mm / 1.0).clamp(0.0, 1.0).powf(2.4) * (0.27 + 0.06 * auf);
    [front[0] + v * 0.97, front[1] + v * 0.985, front[2] + v * 1.03]
}

/// Reflexfarbe: fast weiß, mit einem Hauch der Gehäusefarbe (Metall färbt seine Spiegelung)
fn reflexfarbe(basis: F3, art: Metall) -> F3 {
    let max = basis[0].max(basis[1]).max(basis[2]).max(0.02);
    let ton = [basis[0] / max, basis[1] / max, basis[2] / max];
    misch([1.0; 3], ton, if art == Metall::Poliert { 0.42 } else { 0.4 })
}

/// Eigenschaften der Kante, die nur vom Modell abhängen
struct Teile {
    tasten: Vec<Taste>,
    /// Antennenstreifen: Seite (0 links, 1 rechts, 2 oben, 3 unten), Mitte ab Gehäuseanfang in mm, Breite in mm
    streifen: Vec<(u8, f32, f32)>,
    /// Hörer zwischen Metall und Glas: Breite, Tiefe in mm
    hoerer: Option<(f32, f32)>,
}

fn teile(g: &Geraet, w_mm: f32, h_mm: f32) -> Teile {
    // Aufgeklapptes iPhone Duo: Die Tasten liegen am anderen Teil, hier nicht gezeichnet.
    let duo = g.modell.is_some_and(|m| m.innen.is_some());
    let tasten = match g.modell {
        _ if g.innen && duo => vec![],
        Some(m) => m.tasten(),
        None => crate::modelle::tasten_ohne_modell(g.style, w_mm, h_mm, g.android),
    };
    let mut streifen = vec![];
    let mut seiten = |abstand: f32, breite: f32| {
        for s in [0, 1] {
            streifen.push((s, abstand, breite));
            streifen.push((s, h_mm - abstand, breite));
        }
    };
    let name = g.modell.map(|m| m.name).unwrap_or("");
    match g.style {
        _ if duo && g.innen => {
            seiten(15.3, 1.0);
            streifen.extend([(2, 15.3, 1.0), (2, w_mm - 15.3, 1.0), (3, 15.3, 1.0), (3, w_mm - 15.3, 1.0)]);
        }
        _ if duo => {
            // nur die Seite ohne Scharnier
            streifen.extend([(1, 15.3, 1.0), (1, h_mm - 15.3, 1.0), (2, w_mm - 67.0, 1.0), (2, w_mm - 15.4, 1.0)]);
            streifen.extend([(3, w_mm - 53.7, 1.0), (3, w_mm - 29.0, 1.0)]);
        }
        Style::DynamicIsland | Style::Notch => {
            let pro = name.starts_with("iPhone 17 Pro") || name.starts_with("iPhone 18 Pro");
            seiten(16.1, if pro { 1.4 } else { 1.0 });
            if !pro && g.modell.is_some() {
                streifen.extend([(2, w_mm - 15.4, 1.0), (3, 15.4, 1.0)]);
            }
        }
        Style::Android => seiten(13.0, 0.9),
        Style::IPad if name == "iPad (10. Gen.)" || name == "iPad (A16)" => {
            seiten(15.7, 1.6);
            for s in [2, 3] {
                streifen.extend([(s, 66.2, 1.6), (s, w_mm - 66.2, 1.6)]);
            }
        }
        _ => {}
    }
    let hoerer = match g.style {
        Style::DynamicIsland | Style::Notch if g.modell.is_some() && !g.innen && !duo => {
            if name.starts_with("iPhone 17 Pro") || name.starts_with("iPhone 18 Pro") {
                Some((28.0, 0.45))
            } else if g.style == Style::DynamicIsland {
                Some((14.0, 0.28))
            } else if g.modell.is_some_and(|m| m.schmale_notch()) {
                Some((11.7, 0.5))
            } else {
                None
            }
        }
        _ => None,
    };
    Teile { tasten, streifen, hoerer }
}

/// Richtung „oben“ in einem um `winkel` Grad gedrehten Gerät
pub fn oben(winkel: f32) -> P {
    Licht::neu(winkel).auf
}

/// Welche fertig beleuchteten Bilder ergeben die Lage `winkel`? Das Licht wird für jede Vierteldrehung berechnet,
/// dazwischen überblendet: (Vierteldrehung, nächste Vierteldrehung und ihre Deckkraft).
pub fn mischung(winkel: f32) -> (i32, Option<(i32, f32)>) {
    let v = winkel / 90.0;
    let nah = v.round();
    if (v - nah).abs() < 0.0005 {
        return (nah as i32, None);
    }
    (v.floor() as i32, Some((v.floor() as i32 + 1, v - v.floor())))
}

/// Zwischenspeicher der fertigen Bilder, `T` = Bild auf der Grafikkarte
pub struct Speicher<T> {
    geraet: Option<Geraet>,
    /// je Vierteldrehung höchstens ein Bild
    bilder: Vec<(i32, Fertig<T>)>,
    schatten: Option<Fertig<T>>,
}

#[derive(Clone)]
pub struct Fertig<T> {
    masse: Masse,
    links: f32,
    oben: f32,
    w: f32,
    h: f32,
    pub bild: T,
}

impl<T> Fertig<T> {
    fn neu(k: &Masse, b: &Bild, bild: T) -> Self {
        Fertig { masse: *k, links: b.links, oben: b.oben, w: b.w as f32 * b.raster, h: b.h as f32 * b.raster, bild }
    }

    fn mit<U>(self, bild: U) -> Fertig<U> {
        Fertig { masse: self.masse, links: self.links, oben: self.oben, w: self.w, h: self.h, bild }
    }

    /// Wohin das Bild gehört (hochkant, in Bildpunkten). Hat das Gerät inzwischen eine andere Größe, wird es gestreckt.
    pub fn lage(&self, k: &Masse) -> R {
        let breite = |m: &Masse| m.body.2 - m.body.0;
        let f = breite(k) / breite(&self.masse).max(1.0);
        let (l, o) = (k.mitte.0 + self.links * f, k.mitte.1 + self.oben * f);
        (l, o, l + self.w * f, o + self.h * f)
    }

    /// gleich groß (die Lage auf dem Bildschirm spielt keine Rolle)
    fn passt(&self, k: &Masse) -> bool {
        let hier = Masse { mitte: self.masse.mitte, body: self.masse.body, ..*k };
        let gleich = |a: f32, b: f32| (a - b).abs() < 0.01;
        let (a, b) = (self.masse.body, k.body);
        hier == self.masse && gleich(a.2 - a.0, b.2 - b.0) && gleich(a.3 - a.1, b.3 - b.1)
    }
}

impl<T: Clone> Speicher<T> {
    pub const fn neu() -> Self {
        Speicher { geraet: None, bilder: vec![], schatten: None }
    }

    /// Bild des Geräts für eine Vierteldrehung. `genau` = in der richtigen Größe; sonst genügt ein vorhandenes in
    /// anderer Größe (während der Drehung ändert sich die Größe laufend, neu rechnen würde ruckeln).
    /// `laden` bringt ein neues Bild auf die Grafikkarte.
    pub fn geraet<E>(&mut self, k: &Masse, mm: f32, g: &Geraet, viertel: i32, genau: bool, laden: impl FnOnce(Bild) -> Result<T, E>) -> Result<Fertig<T>, E> {
        let viertel = viertel.rem_euclid(4); // −270° ist dieselbe Lage wie 90°
        if self.geraet.as_ref() != Some(g) {
            self.bilder.clear();
            self.geraet = Some(*g);
        }
        if let Some((_, f)) = self.bilder.iter().find(|(v, f)| *v == viertel && (!genau || f.passt(k))) {
            return Ok(f.clone());
        }
        let b = geraet(k, mm, g, viertel as f32 * 90.0);
        let f = Fertig::neu(k, &b, ());
        let bild = laden(b)?;
        let f = f.mit(bild);
        self.bilder.retain(|(v, _)| *v != viertel);
        self.bilder.push((viertel, f.clone()));
        Ok(f)
    }

    /// Schatten zur Größe `k`, `s` = Skalierung der Oberfläche
    pub fn schatten<E>(&mut self, k: &Masse, s: f32, genau: bool, laden: impl FnOnce(Bild) -> Result<T, E>) -> Result<Fertig<T>, E> {
        if let Some(f) = self.schatten.as_ref().filter(|f| if genau { f.passt(k) } else { (f.masse.hinge > 0.0) == (k.hinge > 0.0) }) {
            return Ok(f.clone());
        }
        let b = schatten(k, s);
        let f = Fertig::neu(k, &b, ());
        let bild = laden(b)?;
        let f = f.mit(bild);
        self.schatten = Some(f.clone());
        Ok(f)
    }
}

struct Leinwand {
    w: usize,
    h: usize,
    /// Lage des ersten Bildpunkts
    x0: f32,
    y0: f32,
    d: Vec<u8>,
}

impl Leinwand {
    /// Farbe `c` mit Deckkraft `a` über den Bildpunkt legen
    fn legen(&mut self, x: usize, y: usize, c: F3, a: f32) {
        let i = (y * self.w + x) * 4;
        ueber(&mut self.d[i..i + 4], c, a);
    }

    /// Bereich der Bildpunkte, die ein Rechteck berührt
    fn bereich(&self, (l, t, r, b): R) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let f = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
        (f((l - self.x0).floor(), self.w)..f((r - self.x0).ceil(), self.w), f((t - self.y0).floor(), self.h)..f((b - self.y0).ceil(), self.h))
    }

    /// Kreis mit weicher Kante; Farbe je Punkt aus dem Abstand zur Mitte (−1..1)
    fn kreis(&mut self, cx: f32, cy: f32, r: f32, a: f32, f: impl Fn(f32, f32) -> F3) {
        let (xs, ys) = self.bereich((cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0));
        for y in ys {
            for x in xs.clone() {
                let (px, py) = (self.x0 + x as f32 + 0.5 - cx, self.y0 + y as f32 + 0.5 - cy);
                let da = (r - (px * px + py * py).sqrt() + 0.5).clamp(0.0, 1.0) * a;
                if da > 0.0 {
                    self.legen(x, y, f(px / r, py / r), da);
                }
            }
        }
    }

    fn linse(&mut self, cx: f32, cy: f32, r: f32, li: &Licht) {
        for (dy, k, c, a) in LINSE {
            // Lichtpunkt immer oben
            self.kreis(cx - li.auf.0 * dy * r, cy - li.auf.1 * dy * r, (r * k).max(0.35), a, |_, _| farbe(c));
        }
    }
}

fn ueber(p: &mut [u8], c: F3, a: f32) {
    let rest = 1.0 - a;
    for i in 0..3 {
        p[i] = (c[i].clamp(0.0, 1.0) * a * 255.0 + p[i] as f32 * rest + 0.5) as u8;
    }
    p[3] = (a * 255.0 + p[3] as f32 * rest + 0.5) as u8;
}

/// Nachschlagetabelle: Aussehen je Richtung und Abstand von der Kante (Drittel-Bildpunkte)
struct Tabelle {
    tiefe: usize,
    metall: usize,
    werte: Vec<Stoff>,
}

const RICHTUNGEN: usize = 128;
const STUFEN: f32 = 3.0;

impl Tabelle {
    /// `rim` = Breite der Metallkante, `tief` = bis hierhin (Bildpunkte) rechnen
    #[allow(clippy::too_many_arguments)]
    fn neu(rim: f32, tief: f32, mm: f32, li: &Licht, basis: F3, art: Metall, bau: Bauart, front: F3, hell: bool) -> Self {
        let tiefe = (tief * STUFEN) as usize + 2;
        let mut werte = Vec::with_capacity(tiefe * RICHTUNGEN);
        for r in 0..RICHTUNGEN {
            let (s, c) = (r as f32 / RICHTUNGEN as f32 * std::f32::consts::TAU).sin_cos();
            let n = (c, s);
            for i in 0..tiefe {
                // über einen Bildpunkt mitteln, damit feine Lichtkanten auch klein sauber aussehen
                let mut m = Stoff::default();
                const N: usize = 4;
                for j in 0..N {
                    let d = i as f32 / STUFEN + (j as f32 + 0.5) / N as f32 - 0.5;
                    let st = if d < rim {
                        metall((d / rim).max(0.0), n, li, basis, art, bau)
                    } else {
                        Stoff { grund: glas((d - rim) / mm, n, li, front, hell), reflex: 0.0 }
                    };
                    for k in 0..3 {
                        m.grund[k] += st.grund[k] / N as f32;
                    }
                    m.reflex += st.reflex / N as f32;
                }
                werte.push(m);
            }
        }
        Tabelle { tiefe, metall: (rim * STUFEN) as usize, werte }
    }

    fn holen(&self, n: P, d: f32) -> Stoff {
        let w = n.1.atan2(n.0) / std::f32::consts::TAU * RICHTUNGEN as f32;
        let u = w.floor();
        let zeile = |i: i32| self.zeile(i.rem_euclid(RICHTUNGEN as i32) as usize, d);
        let (a, f) = (zeile(u as i32), w - u);
        if f < 1e-3 {
            return a;
        }
        let b = zeile(u as i32 + 1);
        Stoff { grund: misch(a.grund, b.grund, f), reflex: a.reflex + (b.reflex - a.reflex) * f }
    }

    fn zeile(&self, r: usize, d: f32) -> Stoff {
        let x = (d * STUFEN).clamp(0.0, (self.tiefe - 2) as f32);
        let i = x as usize;
        let f = x - i as f32;
        let z = &self.werte[r * self.tiefe..];
        let (a, b) = (z[i], z[i + 1]);
        Stoff { grund: misch(a.grund, b.grund, f), reflex: a.reflex + (b.reflex - a.reflex) * f }
    }
}

/// Gerät zeichnen. `k` in Bildpunkten, `mm` = Bildpunkte je Millimeter, `winkel` = Lage des Geräts zum Licht in Grad
pub fn geraet(k: &Masse, mm: f32, g: &Geraet, winkel: f32) -> Bild {
    let li = Licht::neu(winkel);
    let (art, bau) = g.modell.map(|m| m.metall()).unwrap_or(match g.style {
        Style::IPad | Style::IPadHome => (Metall::Matt, Bauart::Kantig),
        Style::HomeButton => (Metall::Matt, Bauart::Rund),
        _ => (Metall::Poliert, Bauart::Rund),
    });
    let basis = farbe(g.rand);
    let front = farbe(g.front);
    let hell = g.front != 0;
    let glanz = reflexfarbe(basis, art);
    let (x0, y0, x1, y1) = k.body;
    let (bw, bh) = (x1 - x0, y1 - y0);
    let t = teile(g, bw / mm, bh / mm);

    // Platz für vorstehende Tasten
    let rand = (mm * 0.8).ceil() + 2.0;
    let (w, h) = ((bw + 2.0 * rand).round() as usize, (bh + 2.0 * rand).round() as usize);
    let mut lw = Leinwand { w, h, x0: x0 - rand, y0: y0 - rand, d: vec![0; w * h * 4] };

    for a in t.tasten.iter().filter(|a| !a.buendig) {
        taste(&mut lw, k.taste(a, mm, 1.0), a.seite, mm, &li, basis, glanz, art);
    }

    // faltbares iPhone zugeklappt: links die runde Scharnierleiste, das eigentliche Teil beginnt rechts davon
    let leiste = if k.hinge > 0.0 { (k.hinge * 0.98).round() } else { 0.0 };
    let ecke = Ecke::neu();
    let form = Form { r: (x0 + leiste, y0, x1, y1), rl: k.body_rh, rr: k.body_r, ecke: &ecke };
    let rim = k.rim;
    let tief = rim + 1.3 * mm;
    let tab = Tabelle::neu(rim, tief + 1.0, mm, &li, basis, art, bau, front, hell);
    if leiste > 0.0 {
        scharnier(&mut lw, (x0, y0 + mm * 0.35, x0 + leiste + mm * 0.6, y1 - mm * 0.35), leiste, mm, &li, basis, glanz);
    }

    let hoerer = t.hoerer.map(|(b, h)| (b * mm / 2.0, (h * mm).max(1.0)));
    let halb = (bw / 2.0, bh / 2.0);
    let mitte = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let vorne = [to_u8(front[0]), to_u8(front[1]), to_u8(front[2]), 255];
    // je Zeile: nur der Randstreifen wird gerechnet, der Rest ist die einfarbige Front
    let eck_l = (k.body_rh.max(0.0) * REICHWEITE).max(tief) + 1.0;
    let eck_r = (k.body_r * REICHWEITE).max(tief) + 1.0;
    let (lx, ly, breite) = (lw.x0, lw.y0, lw.w);
    let zeile = |yi: usize, zeile: &mut [u8]| {
        let y = ly + yi as f32 + 0.5;
        if y < y0 - 1.0 || y > y1 + 1.0 {
            return;
        }
        let von_kante = (y - y0).min(y1 - y);
        let spalte = |x: f32| ((x - lx).max(0.0) as usize).min(breite);
        // innerhalb dieser Spalten liegt nichts als Front
        let (frei_l, frei_r) = if von_kante > tief {
            let l = if von_kante < eck_l { eck_l } else { tief + 1.0 };
            let r = if von_kante < eck_r { eck_r } else { tief + 1.0 };
            (spalte(x0 + leiste + l), spalte(x1 - r))
        } else {
            (breite, breite)
        };
        if frei_l < frei_r {
            for p in zeile[frei_l * 4..frei_r * 4].chunks_exact_mut(4) {
                p.copy_from_slice(&vorne);
            }
        }
        for xi in (spalte(x0 + leiste - 1.0)..frei_l.min(breite)).chain(frei_r.max(frei_l).min(breite)..breite) {
            let x = lx + xi as f32 + 0.5;
            let (d, n) = form.abstand(x, y, tief);
            let deck = (d + 0.5).clamp(0.0, 1.0);
            if deck <= 0.0 {
                continue;
            }
            let p = &mut zeile[xi * 4..xi * 4 + 4];
            if d > tief {
                p.copy_from_slice(&vorne);
                continue;
            }
            let mut d1 = d;
            let mut schlitz = 0.0;
            if let (Some((hb, ht)), true) = (hoerer, n.1 < -0.99 && d > rim - 1.0) {
                // Aussparung für den Hörer, an den Enden schräg auslaufend
                let tiefe = ht * (1.0 - stufe(hb - ht * 1.6, hb + ht * 0.4, (x - mitte.0).abs()));
                if tiefe > 0.02 {
                    schlitz = (rim + tiefe - d + 0.5).clamp(0.0, 1.0) * (d - rim + 0.5).clamp(0.0, 1.0);
                    if d > rim {
                        d1 = (d - tiefe).max(rim);
                    }
                }
            }
            let mut s = tab.holen(n, d1);
            if d1 * STUFEN < tab.metall as f32 + STUFEN {
                // Licht fällt zum unteren Ende hin ab, wie von einer Leuchte über dem Gerät
                let v = ((x - mitte.0) * li.auf.0 + (y - mitte.1) * li.auf.1) / (halb.0 * li.auf.0.abs() + halb.1 * li.auf.1.abs());
                let staerke = if art == Metall::Poliert { 0.74 + 0.34 * stufe(-0.95, 0.35, v) } else { 0.84 + 0.22 * stufe(-1.0, 0.7, v) };
                s.reflex *= staerke;
                s.grund = mal(s.grund, 0.96 + 0.05 * v);
                // Antennenstreifen aus Kunststoff
                for (seite, m, b) in &t.streifen {
                    let (an, lage) = match seite {
                        0 => (n.0 < -0.9, y - y0),
                        1 => (n.0 > 0.9, y - y0),
                        2 => (n.1 < -0.9, x - x0),
                        _ => (n.1 > 0.9, x - x0),
                    };
                    if an {
                        let a = (b * mm / 2.0 - (lage - (m * mm).round()).abs() + 0.5).clamp(0.0, 1.0) * (rim - d + 0.5).clamp(0.0, 1.0);
                        if a > 0.0 {
                            let grau = (s.grund[0] + s.grund[1] + s.grund[2]) / 3.0;
                            s.grund = misch(s.grund, mal(misch(s.grund, [grau; 3], 0.2), 0.86), a);
                            s.reflex *= 1.0 - 0.55 * a;
                        }
                    }
                }
                // feine Körnung: Aluminium gestrahlt, Titan gebürstet (Striche längs der Kante)
                let kk = match art {
                    Metall::Matt => korn(xi, yi) * 0.022,
                    Metall::Titan if n.0.abs() > n.1.abs() => (korn(xi, yi / 5) + korn(xi + 7, yi / 3)) * 0.026,
                    Metall::Titan => (korn(xi / 5, yi) + korn(xi / 3, yi + 7)) * 0.026,
                    Metall::Poliert => 0.0,
                };
                if d < rim {
                    s.grund = mal(s.grund, 1.0 + kk);
                    s.reflex *= 1.0 + 2.0 * kk;
                }
            }
            if leiste > 0.0 && n.0 < 0.0 {
                // zum Scharnier hin liegt das Metall im Schatten der Leiste: nur seine äußerste Kante fängt Licht
                let schatten = 1.0 - 0.85 * n.0 * n.0 * stufe(0.3, 0.55, d / rim);
                if d < rim + 0.6 * mm {
                    s.grund = mal(s.grund, schatten);
                    s.reflex *= schatten;
                }
            }
            let mut c = misch(s.grund, glanz, s.reflex.clamp(0.0, 1.0));
            if schlitz > 0.0 {
                c = misch(c, [0.008, 0.008, 0.01], schlitz);
            }
            // Verlauf ohne sichtbare Stufen
            let r = (korn(xi, yi + 9973)) / 255.0;
            ueber(p, [c[0] + r, c[1] + r, c[2] + r], deck);
        }
    };
    zeilen(&mut lw.d, breite, &zeile);

    // Bündige Taste (Kamerasteuerung): schmale Vertiefung in der Kante, Rand fängt unten Licht
    for a in t.tasten.iter().filter(|a| a.buendig) {
        buendig(&mut lw, k, a, mm, basis);
    }
    if g.innen {
        falz(&mut lw, k, mm);
    }
    front_teile(&mut lw, k, g, mm, &li, hell);
    ausschnitt(&mut lw, k, &ecke);
    if g.style == Style::Notch {
        notch(&mut lw, k, g.modell, mm, &li);
    }
    Bild { w, h, links: lw.x0 - k.mitte.0, oben: lw.y0 - k.mitte.1, raster: 1.0, punkte: lw.d }
}

/// So weit (Bildpunkte) wird der Bildschirminhalt unter den Rahmen gezogen. Seine eigene Kante ist dadurch nie zu
/// sehen, sichtbar ist nur die geglättete Kante des Ausschnitts, auch mitten in der Drehung.
pub const UNTER_DEM_RAHMEN: f32 = 1.5;

/// Öffnung für den Bildschirm: Der Rahmen liegt über dem Inhalt und gibt ihm die saubere Kante.
fn ausschnitt(lw: &mut Leinwand, k: &Masse, ecke: &Ecke) {
    let (l, t, r, b) = (k.mitte.0 - k.sw / 2.0, k.mitte.1 - k.sh / 2.0, k.mitte.0 + k.sw / 2.0, k.mitte.1 + k.sh / 2.0);
    let form = Form { r: (l, t, r, b), rl: k.screen_rh, rr: k.screen_r, ecke };
    let (xs, ys) = lw.bereich((l - 1.0, t - 1.0, r + 1.0, b + 1.0));
    let (x0, y0, breite) = (lw.x0, lw.y0, lw.w);
    // so weit reichen die Rundungen; daneben sind die Kanten gerade
    let (weit_l, weit_r) = (k.screen_rh * REICHWEITE + 2.0, k.screen_r * REICHWEITE + 2.0);
    for y in ys {
        let py = y0 + y as f32 + 0.5;
        let tief = (py - t).min(b - py);
        let spalte = |x: f32| ((x - x0).max(0.0) as usize).clamp(xs.start, xs.end);
        let (von, bis) = if tief < 1.0 {
            (xs.end, xs.end)
        } else {
            (spalte(l + if tief < weit_l { weit_l } else { 2.0 }), spalte(r - if tief < weit_r { weit_r } else { 2.0 }))
        };
        let zeile = &mut lw.d[y * breite * 4..(y + 1) * breite * 4];
        if von < bis {
            zeile[von * 4..bis * 4].fill(0);
        }
        for x in (xs.start..von).chain(bis.max(von)..xs.end) {
            let (d, _) = form.abstand(x0 + x as f32 + 0.5, py, 1.0);
            let bleibt = 1.0 - (d + 0.5).clamp(0.0, 1.0);
            if bleibt < 1.0 {
                for v in &mut zeile[x * 4..x * 4 + 4] {
                    *v = (*v as f32 * bleibt + 0.5) as u8;
                }
            }
        }
    }
}

/// Notch mit Hörer und Kamera, echte Größe je Modell. Ragt vom Rahmen in den Bildschirm.
fn notch(lw: &mut Leinwand, k: &Masse, modell: Option<&Modell>, mm: f32, li: &Licht) {
    let (cx, top) = (k.mitte.0, k.mitte.1 - k.sh / 2.0);
    let (w_mm, h_mm) = modell.map(|m| m.notch_mm()).unwrap_or((34.8, 5.2));
    // auf ganze Bildpunkte, damit die geraden Kanten scharf sind
    let (halb, h) = ((w_mm * mm / 2.0).round(), (h_mm * mm).round());
    // Rundung unten, Übergang zum Rahmen oben
    let (r, e) = (h * 0.66, h * 0.15);
    let (xs, ys) = lw.bereich((cx - halb - e - 1.0, top, cx + halb + e + 1.0, top + h + 1.0));
    for y in ys {
        for x in xs.clone() {
            let (px, py) = ((lw.x0 + x as f32 + 0.5 - cx).abs(), lw.y0 + y as f32 + 0.5 - top);
            let (qx, qy) = (px - (halb - r), py - (h - r));
            let mut d = if qx > 0.0 && qy > 0.0 { r - (qx * qx + qy * qy).sqrt() } else { (halb - px).min(h - py) };
            if px > halb - 1.0 && px < halb + e && py < e {
                d = d.max(((halb + e - px).powi(2) + (e - py).powi(2)).sqrt() - e);
            }
            let a = (d + 0.5).clamp(0.0, 1.0);
            if a > 0.0 {
                lw.legen(x, y, [0.0; 3], a);
            }
        }
    }
    let y = top + h * 0.42;
    if modell.is_some_and(|m| m.schmale_notch()) {
        lw.linse(cx - mm * 8.0, y, mm * 1.3, li);
        return;
    }
    // Hörer in der Notch, Kamera rechts daneben
    let (hw, hh) = (mm * 4.6, mm * 0.6);
    let (xs, ys) = lw.bereich((cx - hw - 1.0, y - hh - 1.0, cx + hw + 1.0, y + hh + 1.0));
    for zeile in ys {
        for x in xs.clone() {
            let (px, py) = (lw.x0 + x as f32 + 0.5 - cx, lw.y0 + zeile as f32 + 0.5 - y);
            let a = (hh - ((px.abs() - (hw - hh)).max(0.0).powi(2) + py * py).sqrt() + 0.5).clamp(0.0, 1.0);
            if a > 0.0 {
                lw.legen(x, zeile, farbe(0x1d1e21), a);
            }
        }
    }
    lw.linse(cx + mm * 8.6, y, mm * 1.3, li);
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Zeilen auf mehrere Kerne verteilen (kleine Bilder rechnet einer allein)
fn zeilen(d: &mut [u8], breite: usize, f: &(dyn Fn(usize, &mut [u8]) + Sync)) {
    let hoehe = d.len() / (breite * 4).max(1);
    let kerne = if hoehe < 500 { 1 } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 4) };
    // Oben und unten liegt mehr Rand als in der Mitte: abwechselnd kleine Blöcke vergeben
    let block = hoehe.div_ceil(kerne * 8).max(1);
    let mut teile: Vec<Vec<(usize, &mut [u8])>> = (0..kerne).map(|_| vec![]).collect();
    for (i, z) in d.chunks_mut(block * breite * 4).enumerate() {
        teile[i % kerne].push((i * block, z));
    }
    let arbeit = |t: Vec<(usize, &mut [u8])>| {
        for (y0, z) in t {
            for (i, z) in z.chunks_mut(breite * 4).enumerate() {
                f(y0 + i, z);
            }
        }
    };
    std::thread::scope(|s| {
        let eigen = teile.pop();
        for t in teile {
            s.spawn(|| arbeit(t));
        }
        if let Some(t) = eigen {
            arbeit(t);
        }
    });
}

/// Vorstehende Taste: gewölbt, mit Lichtpunkt am oberen und dunkler Kehle am unteren Ende
#[allow(clippy::too_many_arguments)]
fn taste(lw: &mut Leinwand, r: R, seite: Seite, mm: f32, li: &Licht, basis: F3, glanz: F3, art: Metall) {
    let (l, o, re, u) = r;
    let laengs_y = seite != Seite::Oben;
    let (tief, lang) = if laengs_y { (re - l, u - o) } else { (u - o, re - l) };
    // zeigt der Anfang der Taste (oben bzw. links) zum Licht?
    let auf = if laengs_y { -li.auf.1 } else { -li.auf.0 };
    let quer = match seite {
        Seite::Links => -li.auf.0,
        Seite::Rechts => li.auf.0,
        Seite::Oben => -li.auf.1,
    };
    let rad = (mm * 0.32).min(tief * 0.8).min(lang / 2.0);
    let (xs, ys) = lw.bereich((l, o, re, u));
    for y in ys {
        for x in xs.clone() {
            let (px, py) = (lw.x0 + x as f32 + 0.5, lw.y0 + y as f32 + 0.5);
            // q = Abstand vom äußeren Rand der Taste, p = Lage entlang der Taste
            let (q, p) = match seite {
                Seite::Links => (px - l, py - o),
                Seite::Rechts => (re - px, py - o),
                Seite::Oben => (py - o, px - l),
            };
            let ende = p.min(lang - p);
            // Abstand zum Umriss (nur die beiden äußeren Ecken sind rund)
            let d = if q < rad && ende < rad { rad - ((rad - q).powi(2) + (rad - ende).powi(2)).sqrt() } else { q.min(ende) };
            let deck = (d + 0.5).clamp(0.0, 1.0);
            if deck <= 0.0 {
                continue;
            }
            // Wölbung: 0 = am Gehäuse, 1 = außen
            let v = 1.0 - (q / tief).clamp(0.0, 1.0);
            let e = ende / mm;
            let zum_licht = 0.5 + 0.5 * if p < lang / 2.0 { auf } else { -auf };
            let mut k = 0.5 + 0.62 * v + 0.1 * quer;
            let staerke = if art == Metall::Poliert { 0.6 } else { 0.42 };
            let mut s = staerke * glocke(v, 0.68, 0.24) * (0.85 + 0.25 * quer);
            // Enden: zum Licht hin ein heller Punkt, auf der anderen Seite erst eine dunkle Kehle, dann ein kleiner Punkt
            s += (0.18 + 0.62 * zum_licht) * glocke(e, 0.45, 0.24) * (0.35 + 0.65 * v);
            k *= 1.0 - 0.5 * (1.0 - zum_licht) * glocke(e, 0.95, 0.24);
            s *= 1.0 - 0.8 * (1.0 - zum_licht) * glocke(e, 0.95, 0.24);
            // Kontur und Schatten zum Gehäuse
            let rand = 1.0 - 0.5 * (1.0 - d / (mm * 0.15).max(0.9)).clamp(0.0, 1.0);
            let c = misch(mal(basis, (k * rand).clamp(0.0, 1.05)), glanz, (s * rand).clamp(0.0, 0.95));
            lw.legen(x, y, c, deck);
        }
    }
}

/// Bündige Taste: nur eine feine Mulde in der Kante
fn buendig(lw: &mut Leinwand, k: &Masse, a: &Taste, mm: f32, basis: F3) {
    let (_, o, x1, _) = k.body;
    let (von, bis) = (o + a.von * mm, o + a.bis * mm);
    let tief = (k.rim * 0.42).max(1.0);
    let (xs, ys) = lw.bereich((x1 - tief - 1.0, von - 1.0, x1, bis + 1.0));
    let dunkel = mal(basis, 0.42);
    for y in ys {
        for x in xs.clone() {
            let (px, py) = (lw.x0 + x as f32 + 0.5, lw.y0 + y as f32 + 0.5);
            let ende = (py - von).min(bis - py);
            let q = x1 - px;
            let innen = (tief - q + 0.5).clamp(0.0, 1.0) * (ende + 0.5).clamp(0.0, 1.0);
            // Fuge rundum kräftiger als die Fläche der Taste
            let fuge = 1.0 - (((tief - q).min(ende)) / (mm * 0.14).max(1.0)).clamp(0.0, 1.0);
            let i = (y * lw.w + x) * 4;
            if innen > 0.0 && lw.d[i + 3] == 255 {
                lw.legen(x, y, dunkel, innen * (0.22 + 0.5 * fuge));
            }
        }
    }
}

/// Scharnierleiste des zugeklappten iPhone Duo: ein schmaler, polierter Zylinder, dahinter eine dunkle Fuge
fn scharnier(lw: &mut Leinwand, r: R, breit: f32, mm: f32, li: &Licht, basis: F3, glanz: F3) {
    let (l, t, re, b) = r;
    let rad = breit * 0.55;
    let (xs, ys) = lw.bereich(r);
    let halb = (b - t) / 2.0;
    for y in ys {
        for x in xs.clone() {
            let (px, py) = (lw.x0 + x as f32 + 0.5, lw.y0 + y as f32 + 0.5);
            let q = px - l;
            let ende = (py - t).min(b - py);
            let d = if q < rad && ende < rad { rad - ((rad - q).powi(2) + (rad - ende).powi(2)).sqrt() } else { q.min(ende) };
            let deck = (d + 0.5).clamp(0.0, 1.0);
            if deck <= 0.0 || px > re {
                continue;
            }
            let u = (q / breit).clamp(0.0, 1.0);
            let v = (t + halb - py) / halb * -li.auf.1;
            let k = kurve([0.55, 0.35, 0.75, 1.05, 0.9, 0.5, 0.22, 0.05], u);
            let s = (0.62 * glocke(u, 0.42, 0.13) + 0.2 * glocke(u, 0.06, 0.05)) * (0.85 + 0.2 * v) * stufe(0.0, 0.8 * mm, ende);
            lw.legen(x, y, misch(mal(basis, k), glanz, s.clamp(0.0, 0.9)), deck);
        }
    }
}

/// Aufgeklapptes iPhone Duo: Kerbe im Metall, wo sich das Gehäuse faltet
fn falz(lw: &mut Leinwand, k: &Masse, mm: f32) {
    let (x0, y0, x1, y1) = k.body;
    let cy = (y0 + y1) / 2.0;
    let tief = k.rim + 0.25 * mm;
    for (von, bis, links) in [(x0, x0 + tief, true), (x1 - tief, x1, false)] {
        let (xs, ys) = lw.bereich((von, cy - 1.6 * mm, bis, cy + 1.6 * mm));
        for y in ys {
            for x in xs.clone() {
                let (px, py) = (lw.x0 + x as f32 + 0.5, lw.y0 + y as f32 + 0.5);
                let q = if links { px - x0 } else { x1 - px };
                let weg = (py - cy).abs() / mm;
                // außen weiter geöffnet als innen, die Kanten sind rund
                let offen = 0.16 + 0.5 * (1.0 - q / (0.8 * mm)).clamp(0.0, 1.0).powi(3);
                let a = 1.0 - stufe(offen * 0.55, offen + 0.45, weg);
                if a > 0.0 {
                    lw.legen(x, y, [0.012, 0.013, 0.018], a * 0.96);
                }
            }
        }
    }
}

/// Teile auf der Vorderseite außerhalb des Bildschirms: Home-Taste, Hörer, Kamera
fn front_teile(lw: &mut Leinwand, k: &Masse, g: &Geraet, mm: f32, li: &Licht, hell: bool) {
    let (_, y0, x1, y1) = k.body;
    let (cx, cy) = k.mitte;
    let mitte_rand = (k.side + k.chin) / 2.0;
    let home = |lw: &mut Leinwand, r: f32, y: f32| {
        // Metallring, der je nach Richtung heller und dunkler spiegelt, darin die leicht hohle Taste
        let ring = farbe(if hell { 0xc9c9c8 } else { 0x35373c });
        lw.kreis(cx, y, r, 1.0, |a, b| {
            let zum = a * li.haupt.0 + b * li.haupt.1;
            let s = 0.5 * (2.0 * zum * zum - 1.0) + 0.5;
            misch(mal(ring, 0.72), [1.0; 3], s * if hell { 0.75 } else { 0.42 })
        });
        let innen = farbe(if hell { 0xf4f4f2 } else { 0x07080a });
        let i = r - (mm * 0.42).max(1.0);
        lw.kreis(cx, y, i, 1.0, |a, b| {
            // hohl: der Rand auf der Lichtseite liegt im Schatten, gegenüber fällt Licht hinein
            let auf = a * li.auf.0 + b * li.auf.1;
            let tiefe = (a * a + b * b).powi(3);
            if hell {
                mal(innen, 1.0 - 0.1 * tiefe * (0.5 + 0.5 * auf))
            } else {
                let v = 0.06 * tiefe * (0.5 - 0.5 * auf) + 0.012 * (0.5 - 0.5 * auf);
                [innen[0] + v, innen[1] + v, innen[2] + v * 1.1]
            }
        });
    };
    match g.style {
        Style::IPadHome => {
            home(lw, mm * 5.5, y1 - mitte_rand);
            lw.linse(cx, y0 + mitte_rand, mm * 1.3, li);
        }
        Style::HomeButton => {
            home(lw, (mm * 5.45).min(mitte_rand * 0.8), y1 - mitte_rand);
            let ty = y0 + mitte_rand;
            // Hörer mit feinem Gitter: Vertiefung, unten eine Lichtkante
            let (hw, hh) = (mm * 4.9, mm * 0.6);
            let (xs, ys) = lw.bereich((cx - hw, ty - hh - 1.0, cx + hw, ty + hh + 1.0));
            for y in ys {
                for x in xs.clone() {
                    let (px, py) = (lw.x0 + x as f32 + 0.5 - cx, lw.y0 + y as f32 + 0.5 - ty);
                    let qx = (px.abs() - (hw - hh)).max(0.0);
                    let d = hh - (qx * qx + py * py).sqrt();
                    let a = (d + 0.5).clamp(0.0, 1.0);
                    if a > 0.0 {
                        let v = (py / hh * -li.auf.1).clamp(-1.0, 1.0);
                        let grund = if hell { 0.42 } else { 0.09 };
                        let c = grund + stufe(0.35, 1.0, v) * if hell { 0.35 } else { 0.16 };
                        lw.legen(x, y, [c, c, c * 1.03], a);
                    }
                }
            }
            lw.linse(cx - mm * 9.6, ty, mm * 1.1, li);
        }
        _ => {}
    }
    let anzeige = g.modell.map(|m| if g.innen { m.innen.unwrap_or(m.aussen) } else { m.aussen });
    if let (Some(Kamera::Rahmen { laengs }), false) = (anzeige.map(|d| d.kamera), g.style == Style::IPadHome) {
        // lange Seite: hochkant rechts, dort wo auch die Lautstärke sitzt
        let (x, y) = if laengs { (x1 - k.side / 2.0, cy) } else { (cx, y0 + k.side / 2.0) };
        lw.linse(x, y, mm * 1.4, li);
        // kleiner Lichtsensor daneben
        let (sx, sy) = if laengs { (x, y + mm * 6.6) } else { (x + mm * 6.6, y) };
        lw.kreis(sx, sy, (mm * 0.45).max(0.6), 0.9, |_, _| farbe(0x101216));
    }
}

/// So weit reicht der Schatten über das Gehäuse hinaus (Vielfaches der Skalierung)
pub const SCHATTEN: f32 = 24.0;

/// Weicher Schatten rund um das Gehäuse, grob gerastert (beim Zeichnen geglättet). `s` = Skalierung der Oberfläche
pub fn schatten(k: &Masse, s: f32) -> Bild {
    let raster = (2.0 * s).round().clamp(2.0, 6.0);
    let (x0, y0, x1, y1) = k.body;
    let weit = SCHATTEN * s;
    let platz = (weit / raster).ceil() * raster + raster;
    let (w, h) = (((x1 - x0 + 2.0 * platz) / raster).ceil() as usize, ((y1 - y0 + 2.0 * platz) / raster).ceil() as usize);
    let (l, o) = (x0 - platz, y0 - platz);
    let ecke = Ecke::neu();
    let form = Form { r: k.body, rl: k.body_rh, rr: k.body_r, ecke: &ecke };
    let mut d = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (l + (x as f32 + 0.5) * raster, o + (y as f32 + 0.5) * raster);
            if px > x0 + k.body_r + raster && px < x1 - k.body_r - raster && py > y0 + raster && py < y1 - raster {
                // verdeckt vom Gerät
                d[(y * w + x) * 4 + 3] = 107;
                continue;
            }
            let (tief, _) = form.abstand(px, py, raster);
            let e = -tief;
            let a = if e >= weit {
                0.0
            } else {
                // weiter Schatten und ein engerer, kräftigerer direkt am Gehäuse
                0.27 * (1.0 - e.max(0.0) / weit).powi(3) + 0.15 * (1.0 - e.max(0.0) / (7.0 * s)).clamp(0.0, 1.0).powi(2)
            };
            // Rundung mit Körnung: große Flächen ohne Stufen
            d[(y * w + x) * 4 + 3] = (a * 255.0 + 0.5 + if a > 0.0 { korn(x, y) } else { 0.0 }).clamp(0.0, 255.0) as u8;
        }
    }
    Bild { w, h, links: l - k.mitte.0, oben: o - k.mitte.1, raster, punkte: d }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modelle::{finden, MODELLE};

    fn aufbau(m: &'static Modell, innen: bool, pw: f32) -> (Masse, f32, Geraet) {
        let d = if innen { m.innen.unwrap() } else { m.aussen };
        let geo = d.geo();
        let k = crate::rahmen::masse((400.0, 700.0), pw, pw * geo.ratio(d.aspect()), &geo, 1.0);
        let f = m.farben[0];
        (k, pw / d.w, Geraet { style: m.style, modell: Some(m), android: None, innen, rand: f.rand, front: f.front })
    }

    fn punkt(b: &Bild, x: f32, y: f32) -> [u8; 4] {
        let (x, y) = ((x - b.links) as usize, (y - b.oben) as usize);
        let i = (y * b.w + x) * 4;
        b.punkte[i..i + 4].try_into().unwrap()
    }

    fn helligkeit(p: [u8; 4]) -> u32 {
        p[0] as u32 + p[1] as u32 + p[2] as u32
    }

    #[test]
    fn jedes_geraet_ist_dicht_und_hat_glanz() {
        for m in MODELLE {
            for innen in [false, true] {
                if innen && m.innen.is_none() {
                    continue;
                }
                for pw in [150.0, 430.0] {
                    let (k, mm, g) = aufbau(m, innen, pw);
                    let b = geraet(&k, mm, &g, 0.0);
                    assert_eq!(b.punkte.len(), b.w * b.h * 4, "{}", m.name);
                    let (l, t, r, u) = (k.body.0 - k.mitte.0, k.body.1 - k.mitte.1, k.body.2 - k.mitte.0, k.body.3 - k.mitte.1);
                    // Farbanteil nie größer als die Deckkraft (sonst leuchten Kanten)
                    assert!(b.punkte.chunks_exact(4).all(|p| p[0].max(p[1]).max(p[2]) <= p[3]), "{}", m.name);
                    // Ränder des Bildes sind leer: Beim Drehen gibt es keine harte Bildkante
                    let z = b.w * 4;
                    assert!(b.punkte[..z].iter().chain(&b.punkte[b.punkte.len() - z..]).all(|v| *v == 0), "{}", m.name);
                    // Rahmen lückenlos gefüllt, Bildschirm genau ausgeschnitten
                    let soll = |innen: bool| if innen { 0 } else { 255 };
                    for x in l as i32 + k.hinge as i32 + 2..r as i32 - 1 {
                        assert_eq!(punkt(&b, x as f32, 20.0)[3], soll(x as f32 >= -k.sw / 2.0 && (x as f32) < k.sw / 2.0), "{} x {x}", m.name);
                    }
                    for y in t as i32 + 1..u as i32 - 1 {
                        let notch = m.style == Style::Notch && (y as f32) < -k.sh / 2.0 + m.notch_mm().1 * mm + 1.0;
                        assert_eq!(punkt(&b, k.hinge, y as f32)[3], if notch && y as f32 >= -k.sh / 2.0 + m.notch_mm().1 * mm - 1.0 { continue } else { soll(!notch && y as f32 >= -k.sh / 2.0 && (y as f32) < k.sh / 2.0) }, "{} y {y}", m.name);
                    }
                    // Metallkante rechts: deutlicher Unterschied zwischen hellster und dunkelster Stelle
                    let kante: Vec<u32> = (0..k.rim as i32).map(|i| helligkeit(punkt(&b, r - 1.0 - i as f32, 40.0))).collect();
                    let (min, max) = (kante.iter().min().unwrap(), kante.iter().max().unwrap());
                    if k.rim >= 4.0 {
                        assert!(max - min > 60, "{}: {kante:?}", m.name);
                    }
                }
            }
        }
    }

    /// Kante des Bildschirms: genau die Form aus rahmen.rs, geglättet statt in Stufen
    #[test]
    fn bildschirmkante_ist_glatt() {
        let innen_im_umriss = |pts: &[P], (x, y): P| {
            let mut drin = false;
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
                    drin = !drin;
                }
            }
            drin
        };
        for (name, innen, pw) in [("iPhone18,1", false, 371.0), ("iPhone18,1", false, 170.0), ("iPhone17,3", false, 555.0)] {
            let (k, _, _) = aufbau(finden(name).unwrap(), innen, pw);
            // nur der Ausschnitt, aus einer vollen Fläche
            let (l, t, r, b) = k.body;
            let (w, h) = ((r - l) as usize, (b - t) as usize);
            let mut lw = Leinwand { w, h, x0: l, y0: t, d: vec![255; w * h * 4] };
            ausschnitt(&mut lw, &k, &Ecke::neu());
            let bild = Bild { w, h, links: l - k.mitte.0, oben: t - k.mitte.1, raster: 1.0, punkte: lw.d };
            let (hw, hh) = (k.sw / 2.0, k.sh / 2.0);
            let mut pts = vec![];
            for (start, kurven) in umriss((-hw, -hh, hw, hh), k.screen_rh, k.screen_r).ecken {
                pts.push(start);
                let mut von = start;
                for [a, b, c] in kurven {
                    for i in 1..=60 {
                        let (t, s) = (i as f32 / 60.0, 1.0 - i as f32 / 60.0);
                        let f = |p: f32, q: f32, r: f32, z: f32| s * s * s * p + 3.0 * s * s * t * q + 3.0 * s * t * t * r + t * t * t * z;
                        pts.push((f(von.0, a.0, b.0, c.0), f(von.1, a.1, b.1, c.1)));
                    }
                    von = c;
                }
            }
            let (mut halb, mut fehler) = (0, 0.0f32);
            let n = (k.screen_r * REICHWEITE) as i32 + 3;
            for y in 0..n {
                for x in 0..n {
                    let (l, o) = (-hw - 1.0 + x as f32, -hh - 1.0 + y as f32);
                    // wahre Bedeckung mit 8 × 8 Stichproben
                    let voll = (0..64).filter(|i| innen_im_umriss(&pts, (l + (i % 8) as f32 / 8.0 + 0.0625, o + (i / 8) as f32 / 8.0 + 0.0625))).count() as f32 / 64.0;
                    let ist = 1.0 - punkt(&bild, l + 0.01, o + 0.01)[3] as f32 / 255.0;
                    fehler = fehler.max((ist - voll).abs());
                    halb += (ist > 0.05 && ist < 0.95) as i32;
                }
            }
            assert!(fehler < 0.14, "{name} {pw}: {fehler}");
            assert!(halb as f32 > k.screen_r, "{name} {pw}: nur {halb} geglättete Punkte");
        }
    }

    #[test]
    fn licht_kommt_in_jeder_lage_von_oben() {
        let (k, mm, g) = aufbau(finden("iPhone18,1").unwrap(), false, 500.0);
        let (hw, hh) = ((k.body.2 - k.body.0) / 2.0, (k.body.3 - k.body.1) / 2.0);
        // Summe über die Metallkante in der Mitte einer Seite
        let summe = |b: &Bild, (nx, ny): (f32, f32)| -> u32 {
            (0..k.rim as i32).map(|i| helligkeit(punkt(b, nx * (hw - 1.0 - i as f32) + ny * 60.0, ny * (hh - 1.0 - i as f32) + nx * 60.0))).sum()
        };
        for (winkel, auf) in [(0.0, (0.0, -1.0)), (90.0, (-1.0, 0.0)), (-90.0, (1.0, 0.0))] {
            let o = oben(winkel);
            assert!((o.0 - auf.0).abs() < 1e-5 && (o.1 - auf.1).abs() < 1e-5, "{winkel}: {o:?}");
            let b = geraet(&k, mm, &g, winkel);
            assert!(summe(&b, auf) > summe(&b, (-auf.0, -auf.1)), "{winkel}");
        }
    }

    #[test]
    fn mischung_beim_drehen() {
        assert_eq!(mischung(0.0), (0, None));
        assert_eq!(mischung(90.0), (1, None));
        assert_eq!(mischung(-90.0), (-1, None));
        let (a, b) = mischung(45.0);
        assert!(a == 0 && b.is_some_and(|(v, d)| v == 1 && (d - 0.5).abs() < 1e-5));
        let (a, b) = mischung(-30.0);
        assert!(a == -1 && b.is_some_and(|(v, d)| v == 0 && (d - 2.0 / 3.0).abs() < 1e-5));
    }

    /// Direkt von quer nach quer geht es über −180° bis −270°: dieselben Lagen wie sonst, nichts neu rechnen
    #[test]
    fn umdrehen_nutzt_vorhandene_bilder() {
        let (k, mm, g) = aufbau(finden("iPhone18,1").unwrap(), false, 120.0);
        let mut sp: Speicher<i32> = Speicher::neu();
        let mut n = 0;
        for viertel in [0, 1, 2, -1, -2, -3, -4] {
            sp.geraet(&k, mm, &g, viertel, false, |_| -> Result<i32, ()> {
                n += 1;
                Ok(n)
            })
            .unwrap();
        }
        assert_eq!((n, sp.bilder.len()), (4, 4));
    }

    #[test]
    fn speicher_rechnet_nur_wenn_noetig() {
        let m = finden("iPhone18,1").unwrap();
        let (k, mm, g) = aufbau(m, false, 300.0);
        let mut sp: Speicher<usize> = Speicher::neu();
        let n = std::cell::Cell::new(0);
        let laden = |_: Bild| -> Result<usize, ()> {
            n.set(n.get() + 1);
            Ok(n.get())
        };
        sp.geraet(&k, mm, &g, 0, true, laden).unwrap();
        // verschoben, sonst gleich: dasselbe Bild an neuer Stelle
        let (mx, my) = (k.mitte.0 + 50.0, k.mitte.1 + 7.0);
        let (l, t, r, b) = k.body;
        let weg = Masse { mitte: (mx, my), body: (l + 50.0, t + 7.0, r + 50.0, b + 7.0), ..k };
        let f = sp.geraet(&weg, mm, &g, 0, true, laden).unwrap();
        assert_eq!(n.get(), 1);
        assert!((f.lage(&weg).0 - f.lage(&k).0 - 50.0).abs() < 0.01);
        // während der Drehung reicht die alte Größe, im Stand wird neu gerechnet
        let (k2, mm2, _) = aufbau(m, false, 330.0);
        let f = sp.geraet(&k2, mm2, &g, 0, false, laden).unwrap();
        assert_eq!(n.get(), 1);
        let (l, _, r, _) = f.lage(&k2);
        assert!(r - l > 330.0 && r - l < 350.0);
        sp.geraet(&k2, mm2, &g, 0, true, laden).unwrap();
        assert_eq!(n.get(), 2);
        // andere Farbe
        sp.geraet(&k2, mm2, &Geraet { rand: 0x123456, ..g }, 0, false, laden).unwrap();
        assert_eq!(n.get(), 3);
    }
}
