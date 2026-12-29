//! Erkennt am Bild, wohin ein iPhone oder iPad gedreht wurde (Windows und Linux gemeinsam).
//!
//! AirPlay meldet nur „hochkant“ oder „quer“. Direkt nach dem Drehen schickt iOS aber noch für rund 100 ms das alte
//! Bild, um 90° gekippt im neuen Format, und dreht es dann mit seiner eigenen Animation gerade. Ob es nach links oder
//! nach rechts gekippt ist, verrät die Drehrichtung. Beim Umdrehen von quer nach quer bleibt das Format gleich,
//! dort steht das alte Bild kurz auf dem Kopf.
//! Verglichen werden kleine Graustufenbilder. Ist das Ergebnis nicht eindeutig (z. B. schwarzer Bildschirm), gibt es keins.

/// lange Seite der Abbilder in Pixeln
pub const LANG: u32 = 96;

/// Ab dieser Ähnlichkeit und diesem Vorsprung vor der Gegenrichtung zählt eine Vierteldrehung als erkannt.
/// In der Aufnahme eines iPhones lagen richtig herum 1,00 und falsch herum höchstens 0,2 gegenüber.
const SICHER: f32 = 0.6;
const VORSPRUNG: f32 = 0.35;
/// darunter bewegt sich das Bild schon
const STEHT: f32 = 0.93;
/// So viele Bilder nach dem Wechsel wird es höchstens versucht (falls das erste noch schwarz war)
const VERSUCHE: u8 = 6;
/// So lange darf nach dem Kopfstand die Drehung auf sich warten lassen
pub const WARTEN_MS: u64 = 300;

/// Verkleinertes Graustufenbild
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Abbild {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Abbild {
    /// Größe des Abbilds für ein Bild von `w` × `h`
    pub fn groesse(w: u32, h: u32) -> (u32, u32) {
        let k = LANG as f32 / w.max(h).max(1) as f32;
        (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1))
    }

    /// Aus einem Bild im Hauptspeicher (`iw` × `ih`), das für ein Bild von `w` × `h` steht. `hell` = Helligkeit eines Pixels.
    #[cfg_attr(windows, allow(dead_code))] // Windows rechnet auf der Grafikkarte, siehe `verkleinern`
    pub fn aus_bild(w: u32, h: u32, iw: usize, ih: usize, hell: impl Fn(usize) -> u32) -> Self {
        let (tw, th) = Self::groesse(w, h);
        let (tw, th) = (tw as usize, th as usize);
        let mut px = Vec::with_capacity(tw * th);
        if iw > 0 && ih > 0 {
            // je Feld 6 × 6 Stichproben, gleichmäßig verteilt (auf dem Kopf stehende Bilder ergeben so dasselbe)
            let stelle = |i: usize, n: usize, von: usize| ((2 * i + 1) * von / (2 * n * 6)).min(von - 1);
            for y in 0..th * 6 {
                if y % 6 == 0 {
                    px.resize(px.len() + tw, 0u32);
                }
                let (zy, yy) = (y / 6 * tw, stelle(y, th, ih) * iw);
                for x in 0..tw * 6 {
                    px[zy + x / 6] += hell(yy + stelle(x, tw, iw));
                }
            }
        }
        Self { w: tw, h: th, px: px.into_iter().map(|p| (p / 36) as u8).collect() }
    }

    /// Um Vierteldrehungen gedreht (1 = im Uhrzeigersinn, −1 = dagegen, 2 = auf den Kopf)
    pub fn viertel(&self, n: i32) -> Self {
        let (w, h) = (self.w, self.h);
        let bau = |w2: usize, h2: usize, quelle: &dyn Fn(usize, usize) -> (usize, usize)| {
            let px = (0..w2 * h2).map(|i| quelle(i % w2, i / w2)).map(|(x, y)| self.px[y * w + x]).collect();
            Self { w: w2, h: h2, px }
        };
        match n.rem_euclid(4) {
            1 => bau(h, w, &|x, y| (y, h - 1 - x)),
            2 => bau(w, h, &|x, y| (w - 1 - x, h - 1 - y)),
            3 => bau(h, w, &|x, y| (w - 1 - y, x)),
            _ => self.clone(),
        }
    }

    /// Um `grad` im Uhrzeigersinn um die Mitte gedreht, außerhalb schwarz
    fn schraeg(&self, grad: f32) -> Self {
        let (s, c) = grad.to_radians().sin_cos();
        let (mx, my) = ((self.w as f32 - 1.0) / 2.0, (self.h as f32 - 1.0) / 2.0);
        let hell = |x: i32, y: i32| {
            let drin = x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32;
            if drin { self.px[y as usize * self.w + x as usize] as f32 } else { 0.0 }
        };
        let px = (0..self.w * self.h)
            .map(|i| {
                let (dx, dy) = ((i % self.w) as f32 - mx, (i / self.w) as f32 - my);
                let (x, y) = (c * dx + s * dy + mx, c * dy - s * dx + my);
                let (x0, y0) = (x.floor(), y.floor());
                let (fx, fy, xi, yi) = (x - x0, y - y0, x0 as i32, y0 as i32);
                let oben = hell(xi, yi) * (1.0 - fx) + hell(xi + 1, yi) * fx;
                let unten = hell(xi, yi + 1) * (1.0 - fx) + hell(xi + 1, yi + 1) * fx;
                (oben * (1.0 - fy) + unten * fy).round() as u8
            })
            .collect();
        Self { w: self.w, h: self.h, px }
    }

    /// Ähnlichkeit von −1 bis 1, unabhängig von Helligkeit und Kontrast. 0, wenn eins davon (fast) einfarbig ist.
    fn aehnlich(&self, b: &Self) -> f32 {
        if (self.w, self.h) != (b.w, b.h) || self.px.len() != b.px.len() || self.px.is_empty() {
            return 0.0;
        }
        let n = self.px.len() as f64;
        let mitte = |v: &[u8]| v.iter().map(|p| *p as f64).sum::<f64>() / n;
        let (ma, mb) = (mitte(&self.px), mitte(&b.px));
        let (mut aa, mut bb, mut ab) = (0.0, 0.0, 0.0);
        for (x, y) in self.px.iter().zip(&b.px) {
            let (x, y) = (*x as f64 - ma, *y as f64 - mb);
            aa += x * x;
            bb += y * y;
            ab += x * y;
        }
        // Streuung unter 2 von 255 Stufen: nur Rauschen
        if aa < 4.0 * n || bb < 4.0 * n {
            return 0.0;
        }
        (ab / (aa * bb).sqrt()) as f32
    }
}

/// Was ein neues Bild verrät
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fund {
    /// noch nichts oder nichts Neues
    Nichts,
    /// Das Gerät hat sich um eine Vierteldrehung bewegt (1 = im Uhrzeigersinn, −1 = dagegen).
    /// `steht`: Das alte Bild steht noch, `Los` kommt, sobald iOS es dreht.
    Viertel { richtung: i8, steht: bool },
    /// iOS beginnt, das alte Bild zu drehen
    Los,
    /// Quer steht das Bild plötzlich auf dem Kopf: wahrscheinlich von quer nach quer umgedreht
    Kopf,
    /// Bestätigt, iOS hat sein Bild schon um `grad` gedreht (positiv = im Uhrzeigersinn)
    Halb { grad: f32 },
    /// Doch nicht umgedreht, das Bild bleibt so
    Zurueck,
}

#[derive(Default)]
pub struct Erkenner {
    /// altes Bild, Richtung noch offen, übrige Versuche
    offen: Option<(Abbild, u8)>,
    /// So sieht das neue Bild aus, solange iOS noch wartet
    steht: Option<Abbild>,
    /// letztes Bild im Querformat
    quer: Option<Abbild>,
    /// Kopfstand gesehen: altes Bild auf dem Kopf, gültig bis (ms)
    kopf: Option<(Abbild, u64)>,
}

impl Erkenner {
    /// Alles vergessen (andere Verbindung, anderer Modus)
    pub fn leeren(&mut self) {
        *self = Self::default();
    }

    /// Braucht `viertel` weitere Bilder?
    pub fn wartet(&self) -> bool {
        self.offen.is_some() || self.steht.is_some()
    }

    /// Das Format hat gewechselt: letztes Bild davor
    pub fn wechsel(&mut self, alt: Abbild) {
        self.leeren();
        self.offen = Some((alt, VERSUCHE));
    }

    /// Nächstes Bild nach dem Wechsel
    pub fn viertel(&mut self, neu: &Abbild) -> Fund {
        if let Some(alt) = &self.steht {
            if alt.aehnlich(neu) < STEHT {
                self.steht = None;
                return Fund::Los;
            }
            return Fund::Nichts;
        }
        let Some((alt, rest)) = self.offen.take() else { return Fund::Nichts };
        let (l, r) = (alt.viertel(-1), alt.viertel(1));
        let (al, ar) = (l.aehnlich(neu), r.aehnlich(neu));
        if al.max(ar) < SICHER || (al - ar).abs() < VORSPRUNG {
            if rest > 1 {
                self.offen = Some((alt, rest - 1));
            }
            return Fund::Nichts;
        }
        let (richtung, bild, a) = if al > ar { (-1, l, al) } else { (1, r, ar) };
        let steht = a >= STEHT;
        if steht {
            self.steht = Some(bild);
        }
        Fund::Viertel { richtung, steht }
    }

    /// Wartet nach `Fund::Kopf` auf die Bestätigung?
    pub fn kopfstand(&self) -> bool {
        self.kopf.is_some()
    }

    /// Jedes Bild im ruhigen Querformat (`ms` = laufende Uhr): umgedreht?
    pub fn halb(&mut self, neu: Abbild, ms: u64) -> Fund {
        if let Some((alt, bis)) = &self.kopf {
            // Erst die Drehung danach beweist es: Ein Schnitt im Video kann zufällig auch auf dem Kopf stehen
            let gerade = alt.aehnlich(&neu);
            let wert = |g: f32| alt.schraeg(g).aehnlich(&neu);
            let (mut grad, mut best) = (0.0, gerade);
            for g in (-10..=10).filter(|g| *g != 0) {
                let g = g as f32 * 3.0;
                let a = wert(g);
                if a > best {
                    (grad, best) = (g, a);
                }
            }
            if grad.abs() >= 6.0 && best >= 0.7 && best - gerade >= 0.1 {
                // zwischen den Stufen genau bestimmen (Scheitel einer Parabel)
                let (l, r) = (wert(grad - 3.0), wert(grad + 3.0));
                let krumm = l - 2.0 * best + r;
                if krumm < 0.0 {
                    grad += (1.5 * (l - r) / krumm).clamp(-1.5, 1.5);
                }
                self.leeren();
                return Fund::Halb { grad };
            }
            if ms < *bis {
                return Fund::Nichts;
            }
            self.kopf = None;
            self.quer = Some(neu);
            return Fund::Zurueck;
        }
        if let Some(alt) = &self.quer {
            let kopf = alt.viertel(2);
            let a = kopf.aehnlich(&neu);
            if a >= 0.93 && a - alt.aehnlich(&neu) >= 0.5 {
                self.kopf = Some((kopf, ms + WARTEN_MS));
                return Fund::Kopf;
            }
        }
        self.quer = Some(neu);
        Fund::Nichts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Erfundener Bildschirm: Leiste oben, Zeilen verschiedener Länge
    fn schirm(w: usize, h: usize) -> Abbild {
        let px = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                match (x, y) {
                    (_, y) if y < h / 8 => 60,
                    (x, y) if y % 4 == 1 && x > 2 && x < w - 3 - (y * 7) % (w / 2) => 90,
                    _ => 235,
                }
            })
            .collect();
        Abbild { w, h, px }
    }

    #[test]
    fn viertel_dreht_richtig() {
        let a = Abbild { w: 3, h: 2, px: vec![1, 2, 3, 4, 5, 6] };
        assert_eq!(a.viertel(1), Abbild { w: 2, h: 3, px: vec![4, 1, 5, 2, 6, 3] });
        assert_eq!(a.viertel(-1), Abbild { w: 2, h: 3, px: vec![3, 6, 2, 5, 1, 4] });
        assert_eq!(a.viertel(2).px, vec![6, 5, 4, 3, 2, 1]);
        assert_eq!(a.viertel(1).viertel(1), a.viertel(2));
        // dieselbe Richtung wie die Drehung um beliebige Winkel
        let q = schirm(41, 41);
        assert!(q.schraeg(90.0).aehnlich(&q.viertel(1)) > 0.99);
    }

    #[test]
    fn aus_einem_grossen_bild() {
        let (w, h) = (994usize, 2160usize);
        let punkt = |x: usize, y: usize| if y < 200 { 40 } else if (y / 45) % 2 == 0 && x < 500 + y / 5 { 90 } else { 230 };
        let hoch = Abbild::aus_bild(w as u32, h as u32, w, h, |i| punkt(i % w, i / w));
        assert_eq!((hoch.w, hoch.h, hoch.px.len()), (44, 96, 44 * 96));
        // dasselbe Bild nach links gekippt und schon verkleinert
        let quer = Abbild::aus_bild(h as u32, w as u32, h / 2, w / 2, |i| {
            let (x, y) = (i % (h / 2) * 2, i / (h / 2) * 2);
            punkt(w - 1 - y, x)
        });
        let mut e = Erkenner::default();
        e.wechsel(hoch);
        assert_eq!(e.viertel(&quer), Fund::Viertel { richtung: -1, steht: true });
        assert!(Abbild::aus_bild(10, 20, 0, 0, |_| 0).px.is_empty());
    }

    #[test]
    fn links_und_rechts() {
        for (w, h) in [(44, 96), (96, 44), (72, 96), (96, 70)] {
            for r in [-1, 1] {
                let alt = schirm(w, h);
                let mut e = Erkenner::default();
                e.wechsel(alt.clone());
                assert_eq!(e.viertel(&alt.viertel(r)), Fund::Viertel { richtung: r as i8, steht: true });
                assert_eq!(e.viertel(&alt.viertel(r)), Fund::Nichts);
                assert!(e.wartet());
                assert_eq!(e.viertel(&alt.viertel(r).schraeg(6.0)), Fund::Los);
                assert!(!e.wartet());
            }
        }
    }

    #[test]
    fn erst_schwarz_dann_erkannt() {
        let alt = schirm(44, 96);
        let mut e = Erkenner::default();
        e.wechsel(alt.clone());
        assert_eq!(e.viertel(&Abbild { w: 96, h: 44, px: vec![0; 96 * 44] }), Fund::Nichts);
        assert_eq!(e.viertel(&alt.viertel(-1)), Fund::Viertel { richtung: -1, steht: true });
    }

    #[test]
    fn unklar_bleibt_unklar() {
        let schwarz = Abbild { w: 44, h: 96, px: vec![3; 44 * 96] };
        // in beide Richtungen gleich
        let mitte = Abbild { px: (0..44 * 96).map(|i| if (i / 44usize).abs_diff(48) + (i % 44usize).abs_diff(22) < 15 { 200 } else { 10 }).collect(), ..schwarz.clone() };
        for alt in [schwarz, mitte] {
            let mut e = Erkenner::default();
            e.wechsel(alt.clone());
            for _ in 0..VERSUCHE {
                assert!(e.wartet());
                assert_eq!(e.viertel(&alt.viertel(1)), Fund::Nichts);
            }
            assert!(!e.wartet());
        }
        // anderes Format (z. B. Foto dazwischen): kein Vergleich
        let mut e = Erkenner::default();
        e.wechsel(schirm(44, 96));
        assert_eq!(e.viertel(&schirm(96, 72)), Fund::Nichts);
    }

    #[test]
    fn umgedreht_von_quer_nach_quer() {
        let q = schirm(96, 44);
        for r in [1.0, -1.0] {
            let mut e = Erkenner::default();
            assert_eq!(e.halb(q.clone(), 0), Fund::Nichts);
            assert_eq!(e.halb(q.clone(), 25), Fund::Nichts);
            assert_eq!(e.halb(q.viertel(2), 50), Fund::Kopf);
            assert!(e.kopfstand());
            assert_eq!(e.halb(q.viertel(2), 75), Fund::Nichts);
            let Fund::Halb { grad } = e.halb(q.viertel(2).schraeg(10.0 * r), 100) else { panic!("nicht erkannt") };
            assert!((grad - 10.0 * r).abs() < 0.5, "{grad}");
        }
    }

    #[test]
    fn schnitt_im_video_ist_kein_umdrehen() {
        let q = schirm(96, 44);
        let mut e = Erkenner::default();
        e.halb(q.clone(), 0);
        let funde: Vec<Fund> = (1..40).map(|i| e.halb(q.viertel(2), i * 25)).filter(|f| *f != Fund::Nichts).collect();
        assert_eq!(funde, [Fund::Kopf, Fund::Zurueck]);
        assert!(!e.kopfstand());
        assert_eq!(e.halb(q.viertel(2).schraeg(10.0), 1100), Fund::Nichts);
    }
}
