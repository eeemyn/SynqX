//! Farben des gespiegelten Bildes: „Natürlich“ (genau wie gesendet) oder „Kräftig“.
//!
//! Das iPhone sendet H.264 laut SPS als sRGB (BT.709, Vollbereich, 8 Bit). Auf einem OLED wirken dieselben
//! Werte durch das tiefere Schwarz satter als auf einem IPS-Monitor. „Kräftig“ gleicht das aus:
//! - Buntheit bei gleicher Helligkeit anheben, bezogen auf das, was sRGB in dieser Richtung noch hergibt.
//!   Dadurch läuft keine Farbe in die Begrenzung, Verläufe bleiben Verläufe.
//! - Grau, Schwarz und Weiß bleiben farblos, Hauttöne werden nur halb so stark angehoben.
//! - ganz leichte Kontrastkurve (Schwarz und Weiß bleiben, wo sie sind).
//!
//! Gerechnet wird einmal in eine Farbtabelle (3D-LUT), die unter Windows die Grafikkarte anwendet.

/// Stützstellen je Farbkanal der Tabelle für die Grafikkarte
pub const LUT_N: usize = 33;

/// Wie das Bild vor der Anzeige verändert wird
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// kräftigere Farben
    pub vivid: bool,
    /// Quelle ist Display P3 statt sRGB: in sRGB umrechnen, sonst wirkt sie blass
    pub p3: bool,
}

impl Look {
    /// Nichts zu tun, Bild unverändert zeigen
    pub fn is_neutral(self) -> bool {
        !self.vivid && !self.p3
    }

    /// Eine Farbe (R, G, B je 0..1, sRGB-kodiert) umrechnen
    pub fn apply(self, rgb: [f32; 3]) -> [f32; 3] {
        let mut c = rgb.map(|v| v.clamp(0.0, 1.0));
        if self.p3 {
            c = p3_to_srgb(c);
        }
        if self.vivid {
            c = vivid(c);
        }
        c
    }

    /// Farbtabelle für Direct2D: RGBA als f32, Blau läuft am schnellsten, dann Grün, dann Rot
    pub fn lut(self) -> Vec<f32> {
        let step = |i: usize| i as f32 / (LUT_N - 1) as f32;
        let mut out = Vec::with_capacity(LUT_N * LUT_N * LUT_N * 4);
        for r in 0..LUT_N {
            for g in 0..LUT_N {
                for b in 0..LUT_N {
                    let c = self.apply([step(r), step(g), step(b)]);
                    out.extend_from_slice(&[c[0], c[1], c[2], 1.0]);
                }
            }
        }
        out
    }
}

/// Farbtabelle für die Anzeige ohne Grafikkarte (Linux): je 6 Bit pro Kanal liegt dort die *Änderung* der Farbe.
/// Die Änderung verläuft so sanft, dass die gröbere Teilung unsichtbar bleibt, und Grau bleibt exakt grau.
pub struct Table {
    delta: Vec<[i8; 4]>,
}

impl Table {
    pub fn new(look: Look) -> Self {
        let mid = |i: usize| (i * 4) as f32 + 1.5;
        let mut delta = Vec::with_capacity(1 << 18);
        for r in 0..64 {
            for g in 0..64 {
                for b in 0..64 {
                    let c = [mid(r), mid(g), mid(b)];
                    let o = look.apply(c.map(|v| v / 255.0));
                    let d = |i: usize| (o[i] * 255.0 - c[i]).round().clamp(-128.0, 127.0) as i8;
                    delta.push([d(0), d(1), d(2), 0]);
                }
            }
        }
        Table { delta }
    }

    #[inline]
    pub fn apply(&self, r: u8, g: u8, b: u8) -> [u8; 3] {
        let i = ((r as usize >> 2) << 12) | ((g as usize >> 2) << 6) | (b as usize >> 2);
        let d = self.delta[i];
        [r.saturating_add_signed(d[0]), g.saturating_add_signed(d[1]), b.saturating_add_signed(d[2])]
    }
}

/// Anhebung der Buntheit bei blassen Farben (1 = unverändert)
const BOOST: f32 = 1.5;
/// Stärke der Kontrastkurve
const CONTRAST: f32 = 0.08;

fn vivid(rgb: [f32; 3]) -> [f32; 3] {
    let y = luma(rgb);
    let dir = rgb.map(|v| v - y);
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    let tone = y - CONTRAST * (std::f32::consts::TAU * y).sin() / std::f32::consts::TAU;
    if dir.iter().all(|d| d.abs() < 1e-4) {
        return [tone; 3];
    }
    // Anteil am Weg von Grau bis zum Rand des Farbwürfels
    let part = (1.0 / room(y, dir)).min(1.0);
    // Hauttöne (Oklab-Farbton um 55°) nur halb so stark; sehr dunkle Stellen weniger, sonst wird Rauschen bunt
    let [_, a, b] = oklab(rgb.map(to_linear));
    let hue = (a * 0.574 + b * 0.819) / a.hypot(b).max(1e-5);
    let skin = smooth((hue - 0.90) / 0.08);
    let dark = smooth((max - 0.04) / 0.20);
    let s = 1.0 + (BOOST - 1.0) * (1.0 - 0.5 * skin) * dark;
    let boosted = s * part / (1.0 + (s - 1.0) * part);
    // volle Farben behalten ihre Helligkeit: dort ist kein Platz mehr für Kontrast
    let y2 = y + (tone - y) * (1.0 - part);
    let k = boosted * room(y2, dir);
    dir.map(|d| (y2 + k * d).clamp(0.0, 1.0))
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Wie weit man von Grau `y` in Richtung `dir` gehen kann, bis ein Kanal 0 oder 1 erreicht
fn room(y: f32, dir: [f32; 3]) -> f32 {
    dir.iter().fold(f32::MAX, |m, &d| {
        let k = if d > 1e-6 {
            (1.0 - y) / d
        } else if d < -1e-6 {
            -y / d
        } else {
            f32::MAX
        };
        m.min(k)
    })
}

/// weicher Übergang 0..1
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn to_gamma(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn p3_to_srgb(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c.map(to_linear);
    [
        1.224_940_2 * r - 0.224_940_4 * g,
        -0.042_056_9 * r + 1.042_057_1 * g,
        -0.019_637_6 * r - 0.078_636_1 * g + 1.098_273_6 * b,
    ]
    .map(|v| to_gamma(v.clamp(0.0, 1.0)))
}

/// lineares sRGB → Oklab (Björn Ottosson, gemeinfrei)
fn oklab(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c;
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIVID: Look = Look { vivid: true, p3: false };

    fn px(c: [u8; 3]) -> [i32; 3] {
        VIVID.apply(c.map(|v| v as f32 / 255.0)).map(|v| (v * 255.0).round() as i32)
    }

    fn chroma(c: [f32; 3]) -> f32 {
        let [_, a, b] = oklab(c.map(to_linear));
        a.hypot(b)
    }

    #[test]
    fn grau_bleibt_grau() {
        let mut last = -1;
        for v in 0..=255u8 {
            let [r, g, b] = px([v, v, v]);
            assert!(r == g && g == b, "{v} → {r} {g} {b}");
            assert!(r >= last && (r - v as i32).abs() <= 6, "{v} → {r}");
            last = r;
        }
        assert_eq!(px([0, 0, 0]), [0, 0, 0]);
        assert_eq!(px([255, 255, 255]), [255, 255, 255]);
    }

    #[test]
    fn volle_farben_bleiben() {
        for c in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0], [0, 255, 255], [255, 0, 255]] {
            let o = px(c);
            for i in 0..3 {
                assert!((o[i] - c[i] as i32).abs() <= 2, "{c:?} → {o:?}");
            }
        }
    }

    #[test]
    fn blasse_farben_werden_kraeftiger_ohne_abzureissen() {
        for c in [[90, 130, 170], [170, 110, 100], [100, 150, 100], [150, 120, 180]] {
            let c = c.map(|v: i32| v as f32 / 255.0);
            let k = chroma(VIVID.apply(c)) / chroma(c);
            assert!((1.15..1.5).contains(&k), "{c:?}: {k}");
        }
        // Verlauf zur vollen Farbe: jede Stufe bleibt unterscheidbar (nichts läuft in die Begrenzung)
        for (r, g, b) in [(0.0, 0.4, 1.0), (1.0, 0.3, 0.2), (0.1, 0.8, 0.3)] {
            let mut last = -1.0f32;
            for i in 0..=32 {
                let t = i as f32 / 32.0;
                let m = |v: f32| 0.6 + (v - 0.6) * t;
                let now = chroma(VIVID.apply([m(r), m(g), m(b)]));
                assert!(now > last, "Stufe {i}: {now} nach {last}");
                last = now;
            }
        }
    }

    #[test]
    fn hauttoene_nur_halb_so_stark() {
        let gain = |c: [f32; 3]| chroma(VIVID.apply(c)) / chroma(c) - 1.0;
        let skin = gain([0.80, 0.60, 0.50]);
        let sky = gain([0.50, 0.62, 0.80]);
        assert!(skin > 0.02 && skin < sky * 0.75, "Haut {skin}, Himmel {sky}");
    }

    #[test]
    fn tabellen_passen_zur_rechnung() {
        // Stelle in der Tabelle: Blau läuft am schnellsten (so erwartet es Direct2D)
        let lut = VIVID.lut();
        assert_eq!(lut.len(), LUT_N.pow(3) * 4);
        let i = (11 * LUT_N * LUT_N + 5 * LUT_N + 20) * 4;
        let want = VIVID.apply([11.0 / 32.0, 5.0 / 32.0, 20.0 / 32.0]);
        assert_eq!(lut[i..i + 3], want);
        // Tabelle für Linux: überall höchstens kleine Abweichung, Grau exakt farblos
        let t = Table::new(VIVID);
        let mut worst = 0;
        for r in (0..256).step_by(5) {
            for g in (0..256).step_by(5) {
                for b in (0..256).step_by(5) {
                    let c = [r as u8, g as u8, b as u8];
                    let (a, e) = (t.apply(c[0], c[1], c[2]), px(c));
                    worst = (0..3).map(|k| (a[k] as i32 - e[k]).abs()).max().unwrap().max(worst);
                }
            }
        }
        assert!(worst <= 10, "Abweichung {worst}"); // nur an den Rändern des Farbraums, im Mittel unter 1
        for v in 0..=255u8 {
            let [r, g, b] = t.apply(v, v, v);
            assert!(r == g && g == b);
        }
    }

    #[test]
    fn p3_wird_umgerechnet() {
        let p3 = Look { vivid: false, p3: true };
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.004);
        assert!(near(p3.apply([0.5, 0.5, 0.5]), [0.5, 0.5, 0.5]));
        assert!(near(p3.apply([1.0, 1.0, 1.0]), [1.0, 1.0, 1.0]));
        // sRGB-Rot liegt in Display P3 bei (0.9175, 0.2003, 0.1386)
        assert!(near(p3.apply([0.9175, 0.2003, 0.1386]), [1.0, 0.0, 0.0]));
        assert!(Look::default().is_neutral() && !p3.is_neutral());
    }
}
