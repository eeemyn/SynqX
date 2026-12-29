//! Geometrie der Geräterahmen, gemeinsam für Windows (Direct2D) und Linux (egui).
//!
//! - Ecken in Apples stetiger Form („continuous corners“) statt einfacher Viertelkreise
//! - alle geraden Kanten auf ganze Bildschirmpixel gelegt, damit sie scharf statt verwaschen sind

use crate::modelle::{Geo, Seite, Taste};

pub type P = (f32, f32);
/// links, oben, rechts, unten
pub type R = (f32, f32, f32, f32);

/// So weit reicht die stetige Ecke an der Kante entlang (Vielfaches des Eckradius). Passt zu den Eckprofilen in
/// Apples Maßzeichnungen (z. B. iPhone 16 Pro: Radius 12,8 mm, Rundung beginnt bei 19,2 mm).
pub const REICHWEITE: f32 = 1.528_665;

/// Geschlossener Umriss: Startpunkt und je Ecke eine Gerade zum ersten Punkt, dann drei Bézierkurven
pub struct Umriss {
    pub ecken: [(P, [[P; 3]; 3]); 4],
}

/// Rechteck mit stetigen Ecken, im Uhrzeigersinn ab oben rechts. `rl` = Eckradius links, `rr` = rechts.
pub fn umriss((l, t, r, b): R, rl: f32, rr: f32) -> Umriss {
    let max = ((r - l).min(b - t) / 2.0).max(0.0) / REICHWEITE;
    let (rl, rr) = (rl.clamp(0.0, max), rr.clamp(0.0, max));
    // Ecke am Punkt `e`; `an` = Richtung von der Ecke zurück zur ankommenden Kante, `ab` = zur abgehenden Kante
    let ecke = |e: P, an: P, ab: P, rad: f32| -> (P, [[P; 3]; 3]) {
        let p = |a: f32, b: f32| (e.0 + (an.0 * a + ab.0 * b) * rad, e.1 + (an.1 * a + ab.1 * b) * rad);
        (
            p(REICHWEITE, 0.0),
            [
                [p(1.088_493, 0.0), p(0.868_407, 0.0), p(0.631_494, 0.074_911)],
                [p(0.372_824, 0.169_06), p(0.169_06, 0.372_824), p(0.074_911, 0.631_494)],
                [p(0.0, 0.868_407), p(0.0, 1.088_493), p(0.0, REICHWEITE)],
            ],
        )
    };
    Umriss {
        ecken: [
            ecke((r, t), (-1.0, 0.0), (0.0, 1.0), rr),
            ecke((r, b), (0.0, -1.0), (-1.0, 0.0), rr),
            ecke((l, b), (1.0, 0.0), (0.0, -1.0), rl),
            ecke((l, t), (0.0, 1.0), (1.0, 0.0), rl),
        ],
    }
}

/// Maße eines Rahmens in Zeichen-Einheiten, auf ganze Pixel gerundet (hochkant, Bildschirm mittig um `mitte`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Masse {
    pub mitte: P,
    /// Bildschirm
    pub sw: f32,
    pub sh: f32,
    /// Gehäuse
    pub body: R,
    /// Rand zwischen Gehäusekante und Bildschirm (links/rechts) und Zuschlag oben/unten
    pub side: f32,
    pub chin: f32,
    /// Zuschlag auf der Scharnierseite
    pub hinge: f32,
    /// sichtbare Metallkante
    pub rim: f32,
    /// Eckradien: Gehäuse, Gehäuse Scharnierseite, Bildschirm, Bildschirm Scharnierseite
    pub body_r: f32,
    pub body_rh: f32,
    pub screen_r: f32,
    pub screen_rh: f32,
}

/// Maße zu Gehäusebreite `pw` und -höhe `ph`. `px` = Größe eines Bildschirmpixels in Zeichen-Einheiten.
pub fn masse((cx, cy): P, pw: f32, ph: f32, g: &Geo, px: f32) -> Masse {
    let auf = |v: f32| (v / px).round() * px;
    let mitte = (auf(cx), auf(cy));
    let (side, chin, hinge) = (auf(pw * g.side).max(3.0 * px), auf(pw * g.chin), auf(pw * g.hinge));
    // halbe Bildschirmmaße ganzzahlig: so liegen die Kanten hochkant und quer auf dem Raster
    let hw = auf(pw * g.screen_w() / 2.0).max(px);
    let hh = auf((ph - 2.0 * pw * (g.side + g.chin)) / 2.0).max(px);
    let (sw, sh) = (2.0 * hw, 2.0 * hh);
    Masse {
        mitte,
        sw,
        sh,
        body: (mitte.0 - hw - side - hinge, mitte.1 - hh - side - chin, mitte.0 + hw + side, mitte.1 + hh + side + chin),
        side,
        chin,
        hinge,
        rim: auf(pw * g.rim).max(2.0 * px).min(auf(side * 0.6).max(px)),
        body_r: pw * g.body_r,
        body_rh: pw * g.body_r_hinge,
        screen_r: sw * g.screen_r,
        screen_rh: if hinge > 0.0 { sw * g.screen_r_hinge } else { sw * g.screen_r },
    }
}

impl Masse {
    /// alle Maße mal `f` (egui rechnet in Punkten, das Rahmenbild in Bildschirmpixeln)
    #[cfg_attr(windows, allow(dead_code))]
    pub fn mal(&self, f: f32) -> Masse {
        let (l, t, r, b) = self.body;
        Masse {
            mitte: (self.mitte.0 * f, self.mitte.1 * f),
            sw: self.sw * f,
            sh: self.sh * f,
            body: (l * f, t * f, r * f, b * f),
            side: self.side * f,
            chin: self.chin * f,
            hinge: self.hinge * f,
            rim: self.rim * f,
            body_r: self.body_r * f,
            body_rh: self.body_rh * f,
            screen_r: self.screen_r * f,
            screen_rh: self.screen_rh * f,
        }
    }

    /// Rechteck einer Taste. Vorstehende Tasten ragen über das Gehäuse hinaus (und liegen 1 Pixel darunter),
    /// bündige sind ein schmaler Streifen auf der Metallkante. `mm` = Zeichen-Einheiten je Millimeter.
    pub fn taste(&self, t: &Taste, mm: f32, px: f32) -> R {
        let auf = |v: f32| (v / px).round() * px;
        let (l, o, r, u) = self.body;
        let (a, b) = (auf(t.von * mm), auf(t.bis * mm));
        // (nach innen, nach außen) ab Gehäusekante
        let (inn, aus) = if t.buendig { (auf(self.rim * 0.5).max(px), 0.0) } else { (px, auf(t.vor * mm).max(2.0 * px)) };
        match t.seite {
            Seite::Links => (l - aus, o + a, l + inn, o + b),
            Seite::Rechts => (r - inn, o + a, r + aus, o + b),
            Seite::Oben => (l + a, o - aus, l + b, (o + inn).min(u)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modelle::MODELLE;

    #[test]
    fn eckprofil_wie_in_apples_zeichnung() {
        // iPhone 16 Pro, „Corner Profile“: Abstand von der Seite → Abstand von oben (mm)
        let m = crate::modelle::finden("iPhone17,1").unwrap().aussen;
        let rad = m.geo().body_r * m.w;
        let u = umriss((0.0, 0.0, m.w, m.h), rad, rad);
        let (start, k) = u.ecken[0];
        let mut linie = vec![start];
        let mut von = start;
        for [a, b, c] in k {
            for i in 1..=40 {
                let t = i as f32 / 40.0;
                let s = 1.0 - t;
                let f = |p: f32, q: f32, r: f32, z: f32| s * s * s * p + 3.0 * s * s * t * q + 3.0 * s * t * t * r + t * t * t * z;
                linie.push((f(von.0, a.0, b.0, c.0), f(von.1, a.1, b.1, c.1)));
            }
            von = c;
        }
        for (x, y) in [(19.23, 0.0), (13.75, 0.04), (8.36, 0.89), (3.74, 3.74), (0.89, 8.36), (0.04, 13.75)] {
            let d = linie.iter().map(|p| ((m.w - p.0 - x).powi(2) + (p.1 - y).powi(2)).sqrt()).fold(f32::MAX, f32::min);
            assert!(d < 0.25, "{x}/{y}: {d} mm daneben");
        }
    }

    #[test]
    fn kanten_liegen_auf_ganzen_pixeln() {
        for m in MODELLE {
            for d in [Some(m.aussen), m.innen].into_iter().flatten() {
                let g = d.geo();
                for (pw, px) in [(170.3, 1.0f32), (371.7, 1.0), (555.1, 1.0), (300.2, 0.8), (300.2, 0.5)] {
                    let k = masse((213.4, 477.7), pw, pw * g.ratio(d.aspect()), &g, px);
                    let (l, t, r, b) = k.body;
                    for v in [l, t, r, b, k.sw / 2.0, k.sh / 2.0, k.rim, k.mitte.0, k.mitte.1] {
                        assert!((v / px - (v / px).round()).abs() < 0.01, "{}: {v}", m.name);
                    }
                    // Rundung verändert die Größe höchstens um wenige Pixel
                    assert!((r - l - pw).abs() <= 3.0 * px, "{}: {} statt {pw}", m.name, r - l);
                    assert!(k.rim >= px && k.rim < k.side, "{}", m.name);
                }
            }
        }
    }
}
