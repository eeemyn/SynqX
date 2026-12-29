//! Alle iPhone- und iPad-Modelle mit echten Maßen, Bildschirm und Gehäusefarben.
//!
//! Quellen (Stand 09.12.2026): Apple Technische Daten, everymac.com (Modellkennungen).
//! iPads (Stand 21.12.2026): Wikipedia „List of iPad models“, Apple Technische Daten, appledb.dev (Kennungen).
//! Tasten, Kamera-Ausschnitte und Eckform: Apples Maßzeichnungen für Zubehör (Stand 23.12.2026),
//! developer.apple.com/accessories/dimensional-drawings
//! Eckradien aus den iOS-Bildschirmmaßen (Punkte). Farbwerte sind Näherungen der Rahmenfarbe.
//! AirPlay meldet nur die Modellkennung (z. B. "iPhone18,1"), keine Gehäusefarbe:
//! Die Farbe wählt man im Einstellungsmenü, sie wird je Modell gespeichert.

use crate::ui::Style;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Farbe {
    pub name: &'static str,
    /// Rahmen (Metallkante, Tasten)
    pub rand: u32,
    /// Vorderseite um den Bildschirm (nur bei Modellen mit Home-Taste farbig)
    pub front: u32,
}

impl Farbe {
    /// Name in der eingestellten Sprache. Gespeichert wird immer `name`.
    pub fn anzeige(&self) -> &'static str {
        if airplay::lang::english() {
            self.englisch()
        } else {
            self.name
        }
    }

    fn englisch(&self) -> &'static str {
        match self.name {
            "Alpingrün" => "Alpine Green",
            "Blau" => "Blue",
            "Blaugrün" => "Teal",
            "Burgunder" => "Burgundy",
            "Dunkellila" => "Deep Purple",
            "Gelb" => "Yellow",
            "Gletscher" => "Glacier",
            "Graphit" => "Graphite",
            "Grün" => "Green",
            "Hellgold" => "Light Gold",
            "Himmelblau" => "Sky Blue",
            "Koralle" => "Coral",
            "Lavendel" => "Lavender",
            "Mitternacht" => "Midnight",
            "Mitternachtsgrün" => "Midnight Green",
            "Nachthimmel" => "Night Sky",
            "Nebelblau" => "Mist Blue",
            "Pazifikblau" => "Pacific Blue",
            "Polarstern" => "Starlight",
            "Rosé" => "Rose",
            "Roségold" => "Rose Gold",
            "Salbei" => "Sage",
            "Schwarz" => "Black",
            "Sierrablau" => "Sierra Blue",
            "Silber" => "Silver",
            "Space Grau" => "Space Gray",
            "Space Schwarz" => "Space Black",
            "Sternenweiß" => "Star White",
            "Tiefblau" => "Deep Blue",
            "Titan Blau" => "Blue Titanium",
            "Titan Natur" => "Natural Titanium",
            "Titan Schwarz" => "Black Titanium",
            "Titan Weiß" => "White Titanium",
            "Titan Wüstensand" => "Desert Titanium",
            "Ultramarin" => "Ultramarine",
            "Violett" => "Purple",
            "Weiß" => "White",
            "Wolkenweiß" => "Cloud White",
            "Zartrosa" => "Blush",
            gleich => gleich,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anzeige {
    /// Gehäuse Breite × Höhe in mm (hochkant)
    pub w: f32,
    pub h: f32,
    /// Bildschirm in Pixeln (Breite, Höhe) hochkant
    pub px: (u32, u32),
    /// Diagonale in Zoll (für Modelle mit Home-Taste)
    pub zoll: f32,
    /// Eckradius des Bildschirms ÷ Bildschirmbreite
    pub ecke: f32,
    /// Feste Ränder in mm statt gleichmäßigem Rand (faltbares iPhone zugeklappt)
    pub rand: Option<Rand>,
    /// Frontkamera: wie beim Stil üblich, keine (unter dem Display) oder ein Kameraloch
    pub kamera: Kamera,
}

/// Ränder um den Bildschirm in mm (hochkant, Vorderseite)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rand {
    /// Seite mit dem Scharnier (links)
    pub scharnier: f32,
    /// gegenüberliegende Seite (rechts)
    pub seite: f32,
    /// oben und unten
    pub oben: f32,
    /// Eckradius des Bildschirms auf der Scharnierseite ÷ Bildschirmbreite
    pub ecke_scharnier: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kamera {
    /// Dynamic Island bzw. Notch je nach Stil
    Stil,
    /// unsichtbar unter dem Display
    Keine,
    /// rundes Kameraloch: Mitte als Anteil von Bildschirmbreite/-höhe, Durchmesser in mm
    Loch { x: f32, y: f32, d: f32 },
    /// iPad: kleine Linse im Rand, oben in der Mitte oder (`laengs`) in der Mitte der langen Seite
    Rahmen { laengs: bool },
}

impl Anzeige {
    /// Kamera auf der langen Seite (neuere iPads)
    pub fn kamera_laengs(&self) -> bool {
        matches!(self.kamera, Kamera::Rahmen { laengs: true })
    }

    /// Bildschirm Höhe/Breite
    pub fn aspect(&self) -> f32 {
        self.px.1 as f32 / self.px.0 as f32
    }
}

#[derive(Debug, PartialEq)]
pub struct Modell {
    pub ids: &'static [&'static str],
    pub name: &'static str,
    pub style: Style,
    /// Bildschirm (beim faltbaren iPhone: Außenbildschirm, zugeklappt)
    pub aussen: Anzeige,
    /// Innenbildschirm (nur faltbar, aufgeklappt; hochkant gehalten gemessen)
    pub innen: Option<Anzeige>,
    /// Kamerasteuerung-Taste unten rechts
    pub kamera_taste: bool,
    pub farben: &'static [Farbe],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seite {
    Links,
    Rechts,
    Oben,
}

/// Taste am Gehäuse (hochkant, Vorderansicht), alle Maße in mm
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Taste {
    pub seite: Seite,
    /// Anfang und Ende ab Gehäuse-Oberkante (oben: ab linker Kante)
    pub von: f32,
    pub bis: f32,
    /// so weit steht sie über
    pub vor: f32,
    /// bündig mit dem Gehäuse (Kamerasteuerung)
    pub buendig: bool,
}

/// Was ein Android-Gerät über sich verrät (siehe `model_id` in crates/android)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Android {
    /// Eckradius des Bildschirms ÷ Bildschirmbreite
    pub ecke: f32,
    /// Bildschirmbreite in mm (hochkant)
    pub breite: f32,
    /// Ein/Aus-Taste über der Lautstärke (Google), sonst darunter
    pub ein_aus_oben: bool,
}

impl Android {
    /// übliches Handy, solange nichts bekannt ist
    pub const STANDARD: Android = Android { ecke: 0.0975, breite: 67.5, ein_aus_oben: false };

    /// aus `Android:<Eckradius>:<Breite in mm>:<Hersteller>`, fehlende Angaben wie bei `STANDARD`
    pub fn aus_kennung(id: &str) -> Option<Android> {
        let mut t = id.strip_prefix("Android")?.split(':').skip(1);
        let mut zahl = |von: f32, bis: f32| t.next().and_then(|v| v.parse::<f32>().ok()).filter(|v| (von..=bis).contains(v));
        let (ecke, breite) = (zahl(0.0, 0.25), zahl(45.0, 260.0));
        let s = Self::STANDARD;
        Some(Android { ecke: ecke.unwrap_or(s.ecke), breite: breite.unwrap_or(s.breite), ein_aus_oben: t.next() == Some("google") })
    }

    /// Rand um den Bildschirm in mm (geschätzt, das Gerät verrät ihn nicht): Handy schmal, Tablet breiter
    fn rand(&self) -> f32 {
        if self.breite > 105.0 { 8.0 } else { 2.0 }
    }

    /// Gehäusebreite in mm
    pub fn gehaeuse(&self) -> f32 {
        self.breite + 2.0 * self.rand()
    }

    pub fn geo(&self) -> Geo {
        let w = self.gehaeuse();
        let ecke = (self.ecke * self.breite + self.rand()).max(5.0);
        Geo::even(self.rand() / w, 0.0, ecke / w, self.ecke, METALL / w)
    }
}

/// Tasten eines Geräts, dessen Modell nicht in der Liste steht (`w` × `h` = Gehäuse in mm)
pub fn tasten_ohne_modell(style: Style, w: f32, h: f32, android: Option<Android>) -> Vec<Taste> {
    use Seite::*;
    let t = |seite, von, bis| Taste { seite, von, bis, vor: 0.45, buendig: false };
    match style {
        Style::Generic => vec![],
        // Lautstärkewippe und Ein/Aus-Taste rechts, bei Google umgekehrt
        Style::Android if android.is_some_and(|a| a.ein_aus_oben) => vec![t(Rechts, h * 0.27, h * 0.335), t(Rechts, h * 0.375, h * 0.51)],
        Style::Android => vec![t(Rechts, h * 0.225, h * 0.36), t(Rechts, h * 0.405, h * 0.475)],
        s if s.is_ipad() => vec![t(Oben, w - 27.5, w - 15.5), t(Rechts, 20.6, 28.5), t(Rechts, 32.7, 40.6)],
        _ => {
            let mut v = vec![t(Links, 30.8, 37.7), t(Links, 42.8, 54.0), t(Links, 57.0, 68.2), t(Rechts, 46.7, 64.4)];
            if style == Style::DynamicIsland {
                v.push(Taste { buendig: true, ..t(Rechts, 89.9, 107.0) });
            }
            v
        }
    }
}

/// Oberfläche der Metallkante
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metall {
    /// gestrahltes, eloxiertes Aluminium: weicher, breiter Reflex
    Matt,
    /// gebürstetes Titan
    Titan,
    /// Edelstahl und hochglänzendes Titan: scharfe Spiegelung
    Poliert,
}

/// Querschnitt der Kante
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bauart {
    /// rund bis zum Glas
    Rund,
    /// flache Seite mit schmaler Fase (iPhone 12 bis 14, iPads)
    Kantig,
}

impl Modell {
    /// Material und Form der Metallkante
    pub fn metall(&self) -> (Metall, Bauart) {
        let n = self.name;
        let reihe = |v: &[&str]| v.iter().any(|p| n.starts_with(p));
        let art = if n == "iPhone X" || self.innen.is_some() || reihe(&["iPhone XS", "iPhone 11 Pro", "iPhone 12 Pro", "iPhone 13 Pro", "iPhone 14 Pro", "iPhone Air"]) {
            Metall::Poliert
        } else if reihe(&["iPhone 15 Pro", "iPhone 16 Pro"]) {
            Metall::Titan
        } else {
            Metall::Matt
        };
        let kantig = reihe(&["iPhone 12", "iPhone 13", "iPhone 14", "iPhone 16e", "iPhone 17e"]) || self.style == Style::IPad;
        (art, if kantig { Bauart::Kantig } else { Bauart::Rund })
    }

    /// Größe der Notch (Breite × Höhe in mm). Drei Bauformen:
    /// X/XS/11 Pro/12 (ca. 34,8 mm), XR/11 (LCD, etwas größer) und ab iPhone 13 (20 % schmaler, etwas höher).
    pub fn notch_mm(&self) -> (f32, f32) {
        if self.schmale_notch() {
            (26.8, 5.6)
        } else if self.name == "iPhone XR" || self.name == "iPhone 11" {
            (35.9, 5.4)
        } else {
            (34.8, 5.2)
        }
    }

    /// Ab iPhone 13: schmale Notch, der Hörer sitzt darüber im Rand und die Kamera links
    pub fn schmale_notch(&self) -> bool {
        ["iPhone 13", "iPhone 14", "iPhone 16e", "iPhone 17e"].iter().any(|p| self.name.starts_with(p))
    }

    /// Dynamic Island in mm: Breite, Höhe, Abstand der Mitte von der Gehäuse-Oberkante
    pub fn insel_mm(&self) -> (f32, f32, f32) {
        let w = if self.name.starts_with("iPhone 18 Pro") { 15.66 } else { 20.75 };
        let mitte = match self.name {
            "iPhone Air" => 8.92,
            "iPhone 15 Pro" | "iPhone 15 Pro Max" => 7.7,
            "iPhone 16 Pro" | "iPhone 16 Pro Max" => 7.71,
            "iPhone 17" => 7.79,
            "iPhone 17 Pro Max" | "iPhone 18 Pro Max" => 7.91,
            "iPhone 17 Pro" | "iPhone 18 Pro" => 7.99,
            _ => 8.18,
        };
        (w, 6.07, mitte)
    }

    /// Tasten auf der Vorderansicht (hochkant), Maße in mm ab Gehäuse-Oberkante bzw. linker Kante.
    /// Ohne Zeichnung und deshalb geschätzt: iPhone 8 Plus, X bis 11 Pro Max, iPads mit Home-Taste und mit 12,9/13″.
    pub fn tasten(&self) -> Vec<Taste> {
        use Seite::*;
        let n = self.name;
        let mitte = |seite, m: f32, halb: f32| Taste { seite, von: m - halb, bis: m + halb, vor: 0.45, buendig: false };
        let (w, h) = (self.aussen.w, self.aussen.h);
        if self.style.is_ipad() {
            // Einschalttaste oben rechts, Lautstärke rechts oben (iPad mini ohne Home-Taste: oben links)
            let lage = |seite, von, bis| Taste { seite, von, bis, vor: 0.45, buendig: false };
            return match n {
                "iPad mini (6. Gen.)" | "iPad mini (A17 Pro)" => vec![lage(Oben, 107.3, 119.8), lage(Oben, 13.9, 21.8), lage(Oben, 25.9, 33.9)],
                "iPad mini (A20 Pro)" => vec![lage(Oben, 101.0, 116.6), lage(Oben, 15.5, 23.3), lage(Oben, 27.6, 35.4)],
                "iPad (10. Gen.)" | "iPad (A16)" => vec![lage(Oben, 149.5, 162.0), lage(Rechts, 23.9, 31.7), lage(Rechts, 35.9, 43.7)],
                _ => vec![lage(Oben, w - 27.5, w - 15.5), lage(Rechts, 20.6, 28.5), lage(Rechts, 32.7, 40.6)],
            };
        }
        if self.innen.is_some() {
            // iPhone Duo zugeklappt: Lautstärke oben, Seitentaste rechts, darunter die (fast) bündige Kamerasteuerung
            return vec![
                mitte(Oben, 44.35, 5.44),
                mitte(Oben, 57.73, 5.44),
                mitte(Rechts, 42.87, 9.34),
                Taste { buendig: true, ..mitte(Rechts, 84.97, 8.55) },
            ];
        }
        // (Aktionstaste/Stummschalter, halbe Länge), (lauter, leiser, halbe Länge), (Seitentaste, halbe Länge)
        let (schalter, laut, seite) = match n {
            "iPhone 8" | "iPhone SE (2. Gen.)" | "iPhone SE (3. Gen.)" => ((20.5, 2.9), (34.65, 47.3, 5.3), (34.65, 5.3)),
            "iPhone 8 Plus" => ((22.5, 2.9), (37.0, 49.7, 5.3), (37.0, 5.3)),
            "iPhone 12 mini" | "iPhone 13 mini" => ((23.37, 2.85), (36.68, 50.68, 5.82), (43.68, 9.07)),
            "iPhone 14" | "iPhone 14 Plus" => ((31.98, 2.96), (45.43, 59.63, 5.92), (52.53, 9.17)),
            "iPhone 14 Pro" | "iPhone 14 Pro Max" => ((31.14, 2.96), (44.59, 58.79, 5.9), (55.54, 9.15)),
            "iPhone 15" => ((32.83, 2.96), (46.27, 60.47, 5.6), (53.37, 8.85)),
            "iPhone 15 Plus" => ((31.94, 2.96), (45.39, 59.59, 5.6), (52.49, 8.85)),
            "iPhone 15 Pro" | "iPhone 15 Pro Max" => ((31.67, 3.02), (45.22, 59.42, 5.6), (56.15, 8.85)),
            "iPhone 16e" | "iPhone 17e" => ((31.28, 3.77), (45.43, 59.63, 5.92), (52.53, 9.17)),
            "iPhone 16" | "iPhone 16 Plus" | "iPhone 16 Pro" | "iPhone 16 Pro Max" | "iPhone 17" | "iPhone Air" => {
                ((34.08, 3.45), (48.23, 62.43, 5.6), (55.33, 8.85))
            }
            "iPhone 17 Pro" | "iPhone 17 Pro Max" | "iPhone 18 Pro" | "iPhone 18 Pro Max" => ((34.28, 3.45), (48.43, 62.63, 5.6), (55.53, 8.85)),
            _ if n.starts_with("iPhone 12") || n.starts_with("iPhone 13") => ((32.22, 2.9), (45.53, 59.53, 5.8), (52.53, 9.05)),
            _ => ((h * 0.19, 2.9), (h * 0.285, h * 0.375, 5.5), (h * 0.325, 9.0)),
        };
        let mut v = vec![mitte(Links, schalter.0, schalter.1), mitte(Links, laut.0, laut.2), mitte(Links, laut.1, laut.2), mitte(Rechts, seite.0, seite.1)];
        if self.kamera_taste {
            let y = match n {
                "iPhone 16" => 96.23,
                "iPhone 16 Plus" => 109.48,
                "iPhone 16 Pro Max" => 111.62,
                "iPhone Air" => 104.77,
                "iPhone 17 Pro" | "iPhone 18 Pro" => 98.4,
                "iPhone 17 Pro Max" | "iPhone 18 Pro Max" => 111.82,
                _ => 98.2,
            };
            // Kamerasteuerung: schließt bündig mit dem Gehäuse ab
            v.push(Taste { buendig: true, ..mitte(Rechts, y, 8.55) });
        }
        if n.starts_with("iPhone 17 Pro") || n.starts_with("iPhone 18 Pro") {
            // stehen beim Alu-Gehäuse weiter heraus (gemessen an Produktfotos)
            v.iter_mut().filter(|t| !t.buendig).for_each(|t| t.vor = 0.65);
        }
        v
    }
}

const fn f(name: &'static str, rand: u32) -> Farbe {
    Farbe { name, rand, front: 0x000000 }
}
const fn fw(name: &'static str, rand: u32) -> Farbe {
    Farbe { name, rand, front: 0xf3f3f1 }
}
const fn a(w: f32, h: f32, px: (u32, u32), zoll: f32, ecke: f32) -> Anzeige {
    Anzeige { w, h, px, zoll, ecke, rand: None, kamera: Kamera::Stil }
}

/// iPad: Ränder aus Gehäusemaßen und Pixeldichte (oben/unten bei Modellen mit Home-Taste breiter)
const fn pad(w: f32, h: f32, px: (u32, u32), ppi: f32, zoll: f32, ecke: f32, laengs: bool) -> Anzeige {
    let seite = (w - px.0 as f32 / ppi * 25.4) / 2.0;
    let oben = (h - px.1 as f32 / ppi * 25.4) / 2.0;
    Anzeige { w, h, px, zoll, ecke, rand: Some(Rand { scharnier: seite, seite, oben, ecke_scharnier: ecke }), kamera: Kamera::Rahmen { laengs } }
}

// iPad-Bildschirme (Kamera oben bzw. ab iPad 10 / Air M2 / Pro M4 an der langen Seite)
const P_97: Anzeige = pad(169.5, 240.0, (1536, 2048), 264.0, 9.7, 0.0, false);
const P_102: Anzeige = pad(174.1, 250.6, (1620, 2160), 264.0, 10.2, 0.0, false);
const P_105: Anzeige = pad(174.1, 250.6, (1668, 2224), 264.0, 10.5, 0.0, false);
const P_129H: Anzeige = pad(220.6, 305.7, (2048, 2732), 264.0, 12.9, 0.0, false);
const P_79: Anzeige = pad(134.8, 203.2, (1536, 2048), 326.0, 7.9, 0.0, false);
const P_83: Anzeige = pad(134.8, 195.4, (1488, 2266), 326.0, 8.3, 21.5 / 744.0, false);
// Eckradius beim iPad mini (A20 Pro) geschätzt
const P_85: Anzeige = pad(132.6, 195.3, (1512, 2316), 326.0, 8.5, 21.5 / 756.0, false);
const P_109: Anzeige = pad(179.5, 248.6, (1640, 2360), 264.0, 10.9, 25.0 / 820.0, true);
const P_AIR: Anzeige = pad(178.5, 247.6, (1640, 2360), 264.0, 10.9, 18.0 / 820.0, false);
const P_AIR11: Anzeige = pad(178.5, 247.6, (1640, 2360), 264.0, 10.9, 18.0 / 820.0, true);
const P_AIR13: Anzeige = pad(214.9, 280.6, (2048, 2732), 264.0, 12.9, 18.0 / 1024.0, true);
const P_PRO11: Anzeige = pad(178.5, 247.6, (1668, 2388), 264.0, 11.0, 18.0 / 834.0, false);
const P_PRO129: Anzeige = pad(214.9, 280.6, (2048, 2732), 264.0, 12.9, 18.0 / 1024.0, false);
const P_M4_11: Anzeige = pad(177.5, 249.7, (1668, 2420), 264.0, 11.1, 30.0 / 834.0, true);
const P_M4_13: Anzeige = pad(215.5, 281.6, (2064, 2752), 264.0, 13.0, 30.0 / 1032.0, true);

// Eckradien (Punkte ÷ Breite in Punkten)
const E_X: f32 = 39.0 / 375.0;
const E_XMAX: f32 = 39.0 / 414.0;
const E_XR: f32 = 41.5 / 414.0;
const E_MINI: f32 = 44.0 / 375.0;
const E_12: f32 = 47.33 / 390.0;
const E_12MAX: f32 = 53.33 / 428.0;
const E_14P: f32 = 55.0 / 393.0;
const E_14PMAX: f32 = 55.0 / 430.0;
const E_16P: f32 = 62.0 / 402.0;
const E_16PMAX: f32 = 62.0 / 440.0;
const E_AIR: f32 = 62.0 / 420.0;

// Farben
const F_8: &[Farbe] = &[f("Space Grau", 0x4b4b4d), fw("Silber", 0xd9d9d7), fw("Gold", 0xe9d2bb), f("(PRODUCT)RED", 0xa50f1c)];
const F_SE2: &[Farbe] = &[f("Schwarz", 0x1f2020), f("Weiß", 0xf2f2f0), f("(PRODUCT)RED", 0xbf0013)];
const F_SE3: &[Farbe] = &[f("Mitternacht", 0x232a31), f("Polarstern", 0xf0ebe3), f("(PRODUCT)RED", 0xbf0013)];
const F_X: &[Farbe] = &[f("Space Grau", 0x52514f), f("Silber", 0xe3e4e5)];
const F_XS: &[Farbe] = &[f("Space Grau", 0x52514f), f("Silber", 0xe3e4e5), f("Gold", 0xf5dfc4)];
const F_XR: &[Farbe] = &[f("Schwarz", 0x1f2020), f("Weiß", 0xf6f4ef), f("Blau", 0x5fa6d6), f("Gelb", 0xf7d046), f("Koralle", 0xff6e5a), f("(PRODUCT)RED", 0xbf0013)];
const F_11: &[Farbe] = &[f("Schwarz", 0x1f2020), f("Weiß", 0xf6f4ef), f("Grün", 0xaee1cd), f("Gelb", 0xffe681), f("Violett", 0xd1cdda), f("(PRODUCT)RED", 0xba0c2e)];
const F_11P: &[Farbe] = &[f("Mitternachtsgrün", 0x4e5851), f("Space Grau", 0x535150), f("Silber", 0xebebe3), f("Gold", 0xf6d7bd)];
const F_12: &[Farbe] = &[f("Schwarz", 0x25262a), f("Weiß", 0xf6f2ef), f("Blau", 0x1f4f7a), f("Grün", 0xd8efd5), f("Violett", 0xb7afe6), f("(PRODUCT)RED", 0xba0c2f)];
const F_12P: &[Farbe] = &[f("Graphit", 0x52514f), f("Silber", 0xe2e4e1), f("Gold", 0xf4e1c6), f("Pazifikblau", 0x2e4a5c)];
const F_13: &[Farbe] = &[f("Mitternacht", 0x232a31), f("Polarstern", 0xfaf6f2), f("Blau", 0x276787), f("Rosé", 0xfae0d8), f("Grün", 0x394c38), f("(PRODUCT)RED", 0xbf0013)];
const F_13P: &[Farbe] = &[f("Graphit", 0x54524f), f("Gold", 0xf1dfc6), f("Silber", 0xf1f2ed), f("Sierrablau", 0x9bb5ce), f("Alpingrün", 0x576856)];
const F_14: &[Farbe] = &[f("Mitternacht", 0x222930), f("Polarstern", 0xfaf6f2), f("Blau", 0xa0b4c7), f("Violett", 0xe5ddea), f("Gelb", 0xf9e479), f("(PRODUCT)RED", 0xbf0013)];
const F_14P: &[Farbe] = &[f("Space Schwarz", 0x403e3d), f("Silber", 0xf0f2f2), f("Gold", 0xf4e8ce), f("Dunkellila", 0x594f63)];
const F_15: &[Farbe] = &[f("Schwarz", 0x35393b), f("Blau", 0xd5dde0), f("Grün", 0xcad4c5), f("Gelb", 0xf3e7c0), f("Pink", 0xe3c8ca)];
const F_15P: &[Farbe] = &[f("Titan Schwarz", 0x3c3c3d), f("Titan Weiß", 0xf2f1ed), f("Titan Blau", 0x2f4452), f("Titan Natur", 0xbab4a9)];
const F_16: &[Farbe] = &[f("Schwarz", 0x3c4042), f("Weiß", 0xfafafa), f("Pink", 0xf2adda), f("Blaugrün", 0xb0d4d2), f("Ultramarin", 0x9aadf6)];
const F_16P: &[Farbe] = &[f("Titan Schwarz", 0x3c3c3d), f("Titan Weiß", 0xf2f1ed), f("Titan Natur", 0xc2bcb2), f("Titan Wüstensand", 0xbfa48f)];
const F_16E: &[Farbe] = &[f("Schwarz", 0x2c2c2e), f("Weiß", 0xf5f5f0)];
const F_17: &[Farbe] = &[f("Schwarz", 0x2b2c2e), f("Weiß", 0xf5f5f5), f("Nebelblau", 0x96aed1), f("Lavendel", 0xdfcee9), f("Salbei", 0xa9b689)];
const F_AIR: &[Farbe] = &[f("Space Schwarz", 0x2e2e30), f("Wolkenweiß", 0xf3f3f1), f("Hellgold", 0xebd9b8), f("Himmelblau", 0xbfd7ea)];
const F_17P: &[Farbe] = &[f("Cosmic Orange", 0xf77e2d), f("Tiefblau", 0x4a5574), f("Silber", 0xe3e4e6)];
const F_17E: &[Farbe] = &[f("Schwarz", 0x2c2c2e), f("Weiß", 0xf5f5f0), f("Zartrosa", 0xf2d6d6)];
const F_18P: &[Farbe] = &[f("Schwarz", 0x2b2b2d), f("Silber", 0xe3e4e6), f("Gletscher", 0xc4d1e4), f("Burgunder", 0x703f49)];
const F_DUO: &[Farbe] = &[f("Nachthimmel", 0x1e2533), f("Sternenweiß", 0xf2f1ee)];

// iPad (mit Home-Taste: Silber/Gold/Roségold mit weißer Vorderseite)
const F_PAD_GS: &[Farbe] = &[f("Space Grau", 0x6f7074), fw("Silber", 0xdcdddf), fw("Gold", 0xe8d2bd)];
const F_PAD_PRO105: &[Farbe] = &[f("Space Grau", 0x6f7074), fw("Silber", 0xdcdddf), fw("Gold", 0xe8d2bd), fw("Roségold", 0xe6c7c2)];
const F_PAD_9: &[Farbe] = &[f("Space Grau", 0x6f7074), f("Silber", 0xdcdddf)];
const F_PAD_10: &[Farbe] = &[f("Silber", 0xdfe0e2), f("Blau", 0x5b86b8), f("Pink", 0xe0657a), f("Gelb", 0xf0d25a)];
const F_PAD_MINI6: &[Farbe] = &[f("Space Grau", 0x6f7074), f("Pink", 0xe8cfc9), f("Violett", 0xcfcbdc), f("Polarstern", 0xe6e0d6)];
const F_PAD_MINI7: &[Farbe] = &[f("Space Grau", 0x6f7074), f("Blau", 0xb5c7d6), f("Violett", 0xcfcbdc), f("Polarstern", 0xe6e0d6)];
const F_PAD_MINI8: &[Farbe] = &[f("Mitternacht", 0x2a3039), f("Polarstern", 0xe6e0d6)];
const F_PAD_AIR4: &[Farbe] = &[f("Space Grau", 0x6f7074), f("Silber", 0xdcdddf), f("Roségold", 0xe8cbc4), f("Grün", 0xccd9c8), f("Himmelblau", 0xb9cddc)];
const F_PAD_AIR5: &[Farbe] = &[f("Space Grau", 0x6f7074), f("Polarstern", 0xe6e0d6), f("Pink", 0xe8d2d0), f("Violett", 0xcfcbdc), f("Blau", 0x8fabc7)];
const F_PAD_AIR: &[Farbe] = &[f("Space Grau", 0x6f7074), f("Blau", 0xb5c7d6), f("Violett", 0xcfcbdc), f("Polarstern", 0xe6e0d6)];
const F_PAD_PRO: &[Farbe] = &[f("Space Grau", 0x6f7074), f("Silber", 0xdcdddf)];
const F_PAD_M4: &[Farbe] = &[f("Space Schwarz", 0x35363a), f("Silber", 0xdcdddf)];

const fn m(ids: &'static [&'static str], name: &'static str, style: Style, aussen: Anzeige, kamera_taste: bool, farben: &'static [Farbe]) -> Modell {
    Modell { ids, name, style, aussen, innen: None, kamera_taste, farben }
}

use Style::{DynamicIsland as DI, HomeButton as HB, IPad as PA, IPadHome as PH, Notch as NO};

pub static MODELLE: &[Modell] = &[
    m(&["iPhone10,1", "iPhone10,4"], "iPhone 8", HB, a(67.3, 138.4, (750, 1334), 4.7, 0.0), false, F_8),
    m(&["iPhone10,2", "iPhone10,5"], "iPhone 8 Plus", HB, a(78.1, 158.4, (1080, 1920), 5.5, 0.0), false, F_8),
    m(&["iPhone12,8"], "iPhone SE (2. Gen.)", HB, a(67.3, 138.4, (750, 1334), 4.7, 0.0), false, F_SE2),
    m(&["iPhone14,6"], "iPhone SE (3. Gen.)", HB, a(67.3, 138.4, (750, 1334), 4.7, 0.0), false, F_SE3),
    m(&["iPhone10,3", "iPhone10,6"], "iPhone X", NO, a(70.9, 143.6, (1125, 2436), 5.8, E_X), false, F_X),
    m(&["iPhone11,2"], "iPhone XS", NO, a(70.9, 143.6, (1125, 2436), 5.8, E_X), false, F_XS),
    m(&["iPhone11,4", "iPhone11,6"], "iPhone XS Max", NO, a(77.4, 157.5, (1242, 2688), 6.5, E_XMAX), false, F_XS),
    m(&["iPhone11,8"], "iPhone XR", NO, a(75.7, 150.9, (828, 1792), 6.1, E_XR), false, F_XR),
    m(&["iPhone12,1"], "iPhone 11", NO, a(75.7, 150.9, (828, 1792), 6.1, E_XR), false, F_11),
    m(&["iPhone12,3"], "iPhone 11 Pro", NO, a(71.4, 144.0, (1125, 2436), 5.8, E_X), false, F_11P),
    m(&["iPhone12,5"], "iPhone 11 Pro Max", NO, a(77.8, 158.0, (1242, 2688), 6.5, E_XMAX), false, F_11P),
    m(&["iPhone13,1"], "iPhone 12 mini", NO, a(64.2, 131.5, (1080, 2340), 5.4, E_MINI), false, F_12),
    m(&["iPhone13,2"], "iPhone 12", NO, a(71.5, 146.7, (1170, 2532), 6.1, E_12), false, F_12),
    m(&["iPhone13,3"], "iPhone 12 Pro", NO, a(71.5, 146.7, (1170, 2532), 6.1, E_12), false, F_12P),
    m(&["iPhone13,4"], "iPhone 12 Pro Max", NO, a(78.1, 160.8, (1284, 2778), 6.7, E_12MAX), false, F_12P),
    m(&["iPhone14,4"], "iPhone 13 mini", NO, a(64.2, 131.5, (1080, 2340), 5.4, E_MINI), false, F_13),
    m(&["iPhone14,5"], "iPhone 13", NO, a(71.5, 146.7, (1170, 2532), 6.1, E_12), false, F_13),
    m(&["iPhone14,2"], "iPhone 13 Pro", NO, a(71.5, 146.7, (1170, 2532), 6.1, E_12), false, F_13P),
    m(&["iPhone14,3"], "iPhone 13 Pro Max", NO, a(78.1, 160.8, (1284, 2778), 6.7, E_12MAX), false, F_13P),
    m(&["iPhone14,7"], "iPhone 14", NO, a(71.5, 146.7, (1170, 2532), 6.1, E_12), false, F_14),
    m(&["iPhone14,8"], "iPhone 14 Plus", NO, a(78.1, 160.8, (1284, 2778), 6.7, E_12MAX), false, F_14),
    m(&["iPhone15,2"], "iPhone 14 Pro", DI, a(71.5, 147.5, (1179, 2556), 6.1, E_14P), false, F_14P),
    m(&["iPhone15,3"], "iPhone 14 Pro Max", DI, a(77.6, 160.7, (1290, 2796), 6.7, E_14PMAX), false, F_14P),
    m(&["iPhone15,4"], "iPhone 15", DI, a(71.6, 147.6, (1179, 2556), 6.1, E_14P), false, F_15),
    m(&["iPhone15,5"], "iPhone 15 Plus", DI, a(77.8, 160.9, (1290, 2796), 6.7, E_14PMAX), false, F_15),
    m(&["iPhone16,1"], "iPhone 15 Pro", DI, a(70.6, 146.6, (1179, 2556), 6.1, E_14P), false, F_15P),
    m(&["iPhone16,2"], "iPhone 15 Pro Max", DI, a(76.7, 159.9, (1290, 2796), 6.7, E_14PMAX), false, F_15P),
    m(&["iPhone17,3"], "iPhone 16", DI, a(71.6, 147.6, (1179, 2556), 6.1, E_14P), true, F_16),
    m(&["iPhone17,4"], "iPhone 16 Plus", DI, a(77.8, 160.9, (1290, 2796), 6.7, E_14PMAX), true, F_16),
    m(&["iPhone17,1"], "iPhone 16 Pro", DI, a(71.5, 149.6, (1206, 2622), 6.3, E_16P), true, F_16P),
    m(&["iPhone17,2"], "iPhone 16 Pro Max", DI, a(77.6, 163.0, (1320, 2868), 6.9, E_16PMAX), true, F_16P),
    m(&["iPhone17,5"], "iPhone 16e", NO, a(71.5, 146.7, (1170, 2532), 6.1, E_12), false, F_16E),
    m(&["iPhone18,3"], "iPhone 17", DI, a(71.5, 149.6, (1206, 2622), 6.3, E_16P), true, F_17),
    m(&["iPhone18,4"], "iPhone Air", DI, a(74.7, 156.2, (1260, 2736), 6.5, E_AIR), true, F_AIR),
    m(&["iPhone18,1"], "iPhone 17 Pro", DI, a(71.9, 150.0, (1206, 2622), 6.3, E_16P), true, F_17P),
    m(&["iPhone18,2"], "iPhone 17 Pro Max", DI, a(78.0, 163.4, (1320, 2868), 6.9, E_16PMAX), true, F_17P),
    m(&["iPhone18,5"], "iPhone 17e", NO, a(71.5, 146.7, (1170, 2532), 6.1, E_12), false, F_17E),
    m(&["iPhone19,2"], "iPhone 18 Pro", DI, a(71.9, 150.0, (1206, 2622), 6.3, E_16P), true, F_18P),
    m(&["iPhone19,3", "iPhone19,7"], "iPhone 18 Pro Max", DI, a(78.0, 163.4, (1320, 2868), 6.9, E_16PMAX), true, F_18P),
    // Faltbar (Apple Technische Daten): zugeklappt 84,1 × 117,8 mm, Außenbildschirm 5,4″ 1398 × 2034 bei 460 ppi
    // (= 77,2 × 112,3 mm); aufgeklappt 164,6 × 117,8 mm, Innenbildschirm 7,6″ 1878 × 2670 bei 430 ppi (= 110,9 × 157,7 mm).
    // Zugeklappt ist es ein breites „Reisepass“-Format (1,4 : 1). Das Scharnier sitzt links: dort ist der Rand breiter
    // und die Bildschirmecken sind fast eckig, rechts groß gerundet (Pressebilder). Die Außenkamera ist ein Loch
    // oben rechts, auf einer Linie mit den Bedienelementen am rechten Rand (Apple HIG „Designing for iPhone Duo“).
    // Die Innenkamera liegt unter dem Display und ist nicht zu sehen.
    // Aufgeklappt wird es hier hochkant gehalten gemessen (117,8 × 164,6), Falz quer in der Mitte.
    Modell {
        ids: &["iPhone19,4"],
        name: "iPhone Duo",
        style: DI,
        aussen: Anzeige {
            w: 84.1,
            h: 117.8,
            px: (1398, 2034),
            zoll: 5.4,
            ecke: 0.115,
            rand: Some(Rand { scharnier: 4.17, seite: 2.75, oben: 2.75, ecke_scharnier: 0.016 }),
            kamera: Kamera::Loch { x: 0.897, y: 0.07, d: 6.07 },
        },
        innen: Some(Anzeige {
            w: 117.8,
            h: 164.6,
            px: (1878, 2670),
            zoll: 7.6,
            ecke: 0.07,
            rand: None,
            kamera: Kamera::Keine,
        }),
        kamera_taste: false,
        farben: F_DUO,
    },
    m(&["iPad6,11", "iPad6,12"], "iPad (5. Gen.)", PH, P_97, false, F_PAD_GS),
    m(&["iPad7,5", "iPad7,6"], "iPad (6. Gen.)", PH, P_97, false, F_PAD_GS),
    m(&["iPad7,11", "iPad7,12"], "iPad (7. Gen.)", PH, P_102, false, F_PAD_GS),
    m(&["iPad11,6", "iPad11,7"], "iPad (8. Gen.)", PH, P_102, false, F_PAD_GS),
    m(&["iPad12,1", "iPad12,2"], "iPad (9. Gen.)", PH, P_102, false, F_PAD_9),
    m(&["iPad13,18", "iPad13,19"], "iPad (10. Gen.)", PA, P_109, false, F_PAD_10),
    m(&["iPad15,7", "iPad15,8"], "iPad (A16)", PA, P_109, false, F_PAD_10),
    m(&["iPad11,1", "iPad11,2"], "iPad mini (5. Gen.)", PH, P_79, false, F_PAD_GS),
    m(&["iPad14,1", "iPad14,2"], "iPad mini (6. Gen.)", PA, P_83, false, F_PAD_MINI6),
    m(&["iPad16,1", "iPad16,2"], "iPad mini (A17 Pro)", PA, P_83, false, F_PAD_MINI7),
    m(&["iPad19,1", "iPad19,2"], "iPad mini (A20 Pro)", PA, P_85, false, F_PAD_MINI8),
    m(&["iPad11,3", "iPad11,4"], "iPad Air (3. Gen.)", PH, P_105, false, F_PAD_GS),
    m(&["iPad13,1", "iPad13,2"], "iPad Air (4. Gen.)", PA, P_AIR, false, F_PAD_AIR4),
    m(&["iPad13,16", "iPad13,17"], "iPad Air (5. Gen.)", PA, P_AIR, false, F_PAD_AIR5),
    m(&["iPad14,8", "iPad14,9"], "iPad Air 11″ (M2)", PA, P_AIR11, false, F_PAD_AIR),
    m(&["iPad14,10", "iPad14,11"], "iPad Air 13″ (M2)", PA, P_AIR13, false, F_PAD_AIR),
    m(&["iPad15,3", "iPad15,4"], "iPad Air 11″ (M3)", PA, P_AIR11, false, F_PAD_AIR),
    m(&["iPad15,5", "iPad15,6"], "iPad Air 13″ (M3)", PA, P_AIR13, false, F_PAD_AIR),
    m(&["iPad16,8", "iPad16,9"], "iPad Air 11″ (M4)", PA, P_AIR11, false, F_PAD_AIR),
    m(&["iPad16,10", "iPad16,11"], "iPad Air 13″ (M4)", PA, P_AIR13, false, F_PAD_AIR),
    m(&["iPad6,3", "iPad6,4"], "iPad Pro 9,7″", PH, P_97, false, F_PAD_PRO105),
    m(&["iPad6,7", "iPad6,8"], "iPad Pro 12,9″ (1. Gen.)", PH, P_129H, false, F_PAD_GS),
    m(&["iPad7,1", "iPad7,2"], "iPad Pro 12,9″ (2. Gen.)", PH, P_129H, false, F_PAD_GS),
    m(&["iPad7,3", "iPad7,4"], "iPad Pro 10,5″", PH, P_105, false, F_PAD_PRO105),
    m(&["iPad8,1", "iPad8,2", "iPad8,3", "iPad8,4"], "iPad Pro 11″ (1. Gen.)", PA, P_PRO11, false, F_PAD_PRO),
    m(&["iPad8,9", "iPad8,10"], "iPad Pro 11″ (2. Gen.)", PA, P_PRO11, false, F_PAD_PRO),
    m(&["iPad13,4", "iPad13,5", "iPad13,6", "iPad13,7"], "iPad Pro 11″ (3. Gen.)", PA, P_PRO11, false, F_PAD_PRO),
    m(&["iPad14,3", "iPad14,4"], "iPad Pro 11″ (4. Gen.)", PA, P_PRO11, false, F_PAD_PRO),
    m(&["iPad8,5", "iPad8,6", "iPad8,7", "iPad8,8"], "iPad Pro 12,9″ (3. Gen.)", PA, P_PRO129, false, F_PAD_PRO),
    m(&["iPad8,11", "iPad8,12"], "iPad Pro 12,9″ (4. Gen.)", PA, P_PRO129, false, F_PAD_PRO),
    m(&["iPad13,8", "iPad13,9", "iPad13,10", "iPad13,11"], "iPad Pro 12,9″ (5. Gen.)", PA, P_PRO129, false, F_PAD_PRO),
    m(&["iPad14,5", "iPad14,6"], "iPad Pro 12,9″ (6. Gen.)", PA, P_PRO129, false, F_PAD_PRO),
    m(&["iPad16,3", "iPad16,4"], "iPad Pro 11″ (M4)", PA, P_M4_11, false, F_PAD_M4),
    m(&["iPad16,5", "iPad16,6"], "iPad Pro 13″ (M4)", PA, P_M4_13, false, F_PAD_M4),
    m(&["iPad17,1", "iPad17,2"], "iPad Pro 11″ (M5)", PA, P_M4_11, false, F_PAD_M4),
    m(&["iPad17,3", "iPad17,4"], "iPad Pro 13″ (M5)", PA, P_M4_13, false, F_PAD_M4),
];

/// Modell zur AirPlay-Kennung (z. B. "iPhone18,1")
pub fn finden(id: &str) -> Option<&'static Modell> {
    MODELLE.iter().find(|m| m.ids.contains(&id))
}

/// Längste Bildschirmseite je Kennung für den AirPlay-Dienst („iPhone18,1=2622;…“). Beim iPhone Duo zählt der
/// größere Innenbildschirm: Es kann während der Verbindung aufgeklappt werden.
pub fn breiten() -> String {
    let lang = |m: &Modell| m.innen.iter().map(|i| i.px).chain([m.aussen.px]).map(|(w, h)| w.max(h)).max().unwrap_or(0);
    MODELLE.iter().flat_map(|m| m.ids.iter().map(move |id| format!("{id}={}", lang(m)))).collect::<Vec<_>>().join(";")
}

/// Bauform eines iPads, dessen Kennung nicht in der Liste steht (ältere und künftige Modelle)
pub fn ipad_style(id: &str) -> Option<Style> {
    let major: u32 = id.strip_prefix("iPad")?.split(',').next()?.parse().unwrap_or(99);
    // Home-Taste: alles vor iPad8 sowie die Reihen iPad11 und iPad12
    Some(if major < 8 || major == 11 || major == 12 { Style::IPadHome } else { Style::IPad })
}

/// Bildschirmform (Höhe/Breite), solange noch kein Bild da ist und das Modell nicht in der Liste steht.
/// `letzte` = Form des vorher gezeigten Geräts: gilt nur weiter, wenn sie zur Geräteart passt.
pub fn start_form(style: Style, letzte: f32) -> f32 {
    match style {
        Style::IPadHome => 4.0 / 3.0,
        Style::IPad => 1.4317,
        _ if letzte > 1.6 => letzte,
        _ => crate::ui::Shape::DEFAULT.aspect,
    }
}

/// So weit darf ein Bild von der Bildschirmform abweichen und gilt noch als „ganzer Bildschirm“.
/// iPad und faltbares iPhone enger als normale iPhones: Fotos (3:2, 4:3) haben fast die gleiche Form.
pub const FORM_TOL_ENG: f32 = 0.02;

/// iPad: neue Bildschirmform aus einem Bild ableiten (`None` = Bild verrät nichts Neues).
/// Anders als beim iPhone zählt auch Querformat, weil iPads meist quer benutzt werden.
pub fn ipad_form(modell: Option<&Modell>, jetzt: f32, bild: f32) -> Option<f32> {
    let passt = match modell {
        Some(m) => (bild - m.aussen.aspect()).abs() < FORM_TOL_ENG,
        None => (1.3..=1.6).contains(&bild),
    };
    (passt && (bild - jetzt).abs() > 0.002).then_some(bild)
}

/// Gehäusemaße als Anteile der Gehäusebreite
#[derive(Clone, Copy, Debug)]
pub struct Geo {
    /// Rand links/rechts (Gehäusekante bis Bildschirm)
    pub side: f32,
    /// zusätzlicher Rand oben/unten (Home-Taste)
    pub chin: f32,
    /// Eckradius des Gehäuses
    pub body_r: f32,
    /// Eckradius des Bildschirms ÷ Bildschirmbreite
    pub screen_r: f32,
    /// sichtbare Metallkante
    pub rim: f32,
    /// zusätzlicher Rand auf der Scharnierseite (links), 0 bei normalen iPhones
    pub hinge: f32,
    /// Eckradius des Bildschirms auf der Scharnierseite ÷ Bildschirmbreite (sonst = screen_r)
    pub screen_r_hinge: f32,
    /// Eckradius des Gehäuses auf der Scharnierseite (sonst = body_r)
    pub body_r_hinge: f32,
}

impl Geo {
    /// Normales Gehäuse: rundum gleiche Ecken, kein Scharnier
    pub const fn even(side: f32, chin: f32, body_r: f32, screen_r: f32, rim: f32) -> Geo {
        Geo { side, chin, body_r, screen_r, rim, hinge: 0.0, screen_r_hinge: screen_r, body_r_hinge: body_r }
    }

    /// Bildschirmbreite als Anteil der Gehäusebreite
    pub fn screen_w(&self) -> f32 {
        1.0 - 2.0 * self.side - self.hinge
    }

    /// Gehäuse Höhe/Breite bei Bildschirm-Seitenverhältnis `aspect` (Höhe/Breite)
    pub fn ratio(&self, aspect: f32) -> f32 {
        self.screen_w() * aspect + 2.0 * self.side + 2.0 * self.chin
    }
}

/// Sichtbare Metallkante in mm, samt dunkler Fuge vor dem Glas (gemessen an Produktfotos: 1,1 bis 1,3 mm).
/// Außen ist sie abgedunkelt, weil sie dort wegkippt: Von vorn wirkt sie schmaler.
const METALL: f32 = 1.15;

impl Anzeige {
    pub fn geo(&self) -> Geo {
        let asp = self.aspect();
        if let Some(r) = self.rand {
            // feste Ränder (iPad; faltbar zugeklappt: Scharnierseite breiter, Ecken dort fast eckig)
            let side = r.seite / self.w;
            let hinge = (r.scharnier - r.seite).max(0.0) / self.w;
            let chin = (r.oben - r.seite).max(0.0) / self.w;
            let sw = 1.0 - 2.0 * side - hinge;
            Geo {
                side,
                chin,
                body_r: self.ecke * sw + side,
                screen_r: self.ecke,
                rim: METALL / self.w,
                hinge,
                screen_r_hinge: r.ecke_scharnier,
                body_r_hinge: if hinge > 0.0 { 1.6 / self.w } else { self.ecke * sw + side },
            }
        } else if self.ecke == 0.0 {
            // Home-Taste: Bildschirmbreite aus der Diagonale
            let sw = self.zoll * 25.4 / (1.0 + asp * asp).sqrt();
            let side = ((self.w - sw) / 2.0).max(1.0);
            let chin = ((self.h - sw * asp) / 2.0 - side).max(0.0);
            Geo::even(side / self.w, chin / self.w, 0.16, 0.0, 0.9 / self.w)
        } else {
            // gleichmäßiger Rand rundum, so dass Bildschirm-Seitenverhältnis und Gehäusemaße passen
            let side = ((asp * self.w - self.h) / (2.0 * (asp - 1.0))).clamp(1.2, 6.0);
            let sw = 1.0 - 2.0 * side / self.w;
            let screen_r = self.ecke;
            Geo::even(side / self.w, 0.0, screen_r * sw + side / self.w, screen_r, METALL / self.w)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jede_farbe_hat_einen_englischen_namen() {
        for f in MODELLE.iter().flat_map(|m| m.farben) {
            let gleich = ["Gold", "Pink", "Cosmic Orange", "(PRODUCT)RED"].contains(&f.name);
            assert_eq!(f.englisch() == f.name, gleich, "{}", f.name);
        }
    }

    #[test]
    fn rahmen_passt_zum_gehaeuse() {
        for m in MODELLE {
            for d in [Some(m.aussen), m.innen].into_iter().flatten() {
                let g = d.geo();
                let ratio = g.ratio(d.aspect());
                let echt = d.h / d.w;
                assert!((ratio - echt).abs() / echt < 0.04, "{}: {ratio} statt {echt}", m.name);
                if d.rand.is_some() {
                    // feste Ränder müssen genau aufgehen (Bildschirm aus Pixeln und ppi)
                    assert!((ratio - echt).abs() / echt < 0.005, "{}: {ratio} statt {echt}", m.name);
                }
                assert!(g.side > 0.01 && g.side < 0.09, "{}: Rand {}", m.name, g.side);
            }
            assert!(!m.farben.is_empty() && m.farben.len() <= 6, "{}", m.name);
        }
        assert_eq!(finden("iPhone18,1").unwrap().name, "iPhone 17 Pro");
    }

    #[test]
    fn tasten_liegen_am_gehaeuse() {
        for m in MODELLE {
            let t = m.tasten();
            assert!(t.len() >= 3, "{}", m.name);
            assert_eq!(t.iter().any(|t| t.buendig), m.kamera_taste || m.innen.is_some(), "{}", m.name);
            for (i, a) in t.iter().enumerate() {
                let lang = if a.seite == Seite::Oben { m.aussen.w } else { m.aussen.h };
                assert!(a.von > 5.0 && a.von < a.bis && a.bis < lang - 5.0, "{}: {a:?}", m.name);
                for b in &t[i + 1..] {
                    assert!(a.seite != b.seite || a.bis < b.von || b.bis < a.von, "{}: {a:?} / {b:?}", m.name);
                }
            }
        }
    }

    #[test]
    fn android_aus_der_kennung() {
        let s = Android::STANDARD;
        assert_eq!(Android::aus_kennung("Android"), Some(s));
        assert_eq!(Android::aus_kennung("Android:::samsung"), Some(s));
        assert_eq!(Android::aus_kennung("Android:0.0944:64.0:google"), Some(Android { ecke: 0.0944, breite: 64.0, ein_aus_oben: true }));
        assert_eq!(Android::aus_kennung("Android:nan:-3:x"), Some(s));
        assert_eq!(Android::aus_kennung("iPhone18,1"), None);
        // eckiger Bildschirm (älteres Handy) und Tablet: Maße bleiben sinnvoll
        for a in [Android { ecke: 0.0, ..s }, Android { breite: 150.0, ecke: 0.02, ..s }] {
            let g = a.geo();
            assert!(g.screen_w() > 0.88 && g.body_r > 0.03 && g.rim < g.side, "{a:?}: {g:?}");
            assert!((g.screen_w() * a.gehaeuse() - a.breite).abs() < 0.01);
        }
    }

    #[test]
    fn kennungen_eindeutig() {
        let mut ids: Vec<_> = MODELLE.iter().flat_map(|m| m.ids).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }

    #[test]
    fn ipad_bauformen() {
        // die Bauform nach Kennung stimmt mit jedem Eintrag der Liste überein
        for m in MODELLE.iter().filter(|m| m.style.is_ipad()) {
            for id in m.ids {
                assert_eq!(ipad_style(id), Some(m.style), "{id}");
            }
            let g = m.aussen.geo();
            assert_eq!(g.hinge, 0.0, "{}", m.name);
            assert_eq!((g.screen_r_hinge, g.body_r_hinge), (g.screen_r, g.body_r), "{}", m.name);
            // mit Home-Taste oben/unten deutlich breiter, sonst rundum (fast) gleich
            let chin_mm = g.chin * m.aussen.w;
            if m.style == Style::IPadHome {
                assert!(chin_mm > 8.0, "{}: {chin_mm}", m.name);
            } else {
                assert!(chin_mm < 0.5, "{}: {chin_mm}", m.name);
            }
        }
        assert_eq!(ipad_style("iPad5,3"), Some(Style::IPadHome));
        assert_eq!(ipad_style("iPad21,1"), Some(Style::IPad));
        assert_eq!(ipad_style("iPhone18,1"), None);
    }

    #[test]
    fn ipad_form_aus_bild() {
        let form = |w: f32, h: f32| w.max(h) / w.min(h);
        for m in MODELLE.iter().filter(|m| m.style.is_ipad()) {
            let a = m.aussen.aspect();
            // auf 2160 bzw. 1080 Zeilen verkleinert und auf 16er-Blöcke gerundet: bleibt „ganzer Bildschirm“
            for lang in [2160.0f32, 1080.0] {
                let kurz = (lang / a / 16.0).round() * 16.0;
                let bild = form(kurz, lang);
                let neu = ipad_form(Some(m), a, bild).unwrap_or(a);
                assert!((bild - neu).abs() < FORM_TOL_ENG, "{}: {bild} / {neu}", m.name);
            }
            // 16:9-Video und quadratisches Foto-Bild ändern den Rahmen nicht
            assert_eq!(ipad_form(Some(m), a, 16.0 / 9.0), None);
            assert_eq!(ipad_form(Some(m), a, 1.0), None);
            // Foto-Leinwand in der gemeldeten Größe (2752 × 2160, siehe bridge.c)
            assert_eq!(ipad_form(Some(m), a, 2752.0 / 2160.0), None);
            assert!((a - 2752.0 / 2160.0).abs() > FORM_TOL_ENG, "{}", m.name);
        }
        // iPad mini: ein 3:2-Foto ist kein ganzer Bildschirm
        let mini = finden("iPad14,1").unwrap();
        assert_eq!(ipad_form(Some(mini), mini.aussen.aspect(), 1.5), None);
        // unbekanntes iPad lernt die Form, ein iPhone danach erbt sie nicht
        assert_eq!(ipad_form(None, 1.4317, 1.5), Some(1.5));
        assert_eq!(ipad_form(None, 1.4317, 16.0 / 9.0), None);
        assert_eq!(ipad_form(None, 1.4317, 2752.0 / 2160.0), None);
        assert!(start_form(Style::DynamicIsland, 1.33) > 2.0);
        assert_eq!(start_form(Style::Android, 2.2), 2.2);
    }

    #[test]
    fn gemeldete_groesse_sieht_nie_wie_der_bildschirm_aus() {
        let text = breiten();
        assert!(text.contains("iPhone18,1=2622;") && text.contains("iPhone19,4=2670;") && text.contains("iPad13,18=2360"));
        assert!(text.is_ascii() && text.len() < 8000);
        // Im Foto-Modus schickt iOS die ganze gemeldete Fläche. Hätte sie dieselbe Form wie der Bildschirm,
        // würde sich der Rahmen bei jedem Foto drehen.
        for m in MODELLE {
            for a in m.innen.iter().chain([&m.aussen]) {
                let id = m.ids[0];
                let w: f32 = text.split(';').find_map(|e| e.strip_prefix(&format!("{id}="))).unwrap().parse().unwrap();
                let form = w.max(2160.0) / 2160.0;
                let tol = if m.innen.is_some() || m.style.is_ipad() { FORM_TOL_ENG } else { 0.06 };
                assert!((form - a.aspect()).abs() >= tol, "{}: {form} / {}", m.name, a.aspect());
            }
        }
    }

    #[test]
    fn iphone_duo_zugeklappt() {
        let m = finden("iPhone19,4").unwrap();
        let d = m.aussen;
        // Reisepass-Format: Gehäuse 1,4 : 1, Bildschirm 1398 × 2034
        assert!((d.h / d.w - 1.40).abs() < 0.01);
        let g = d.geo();
        // Bildschirmbreite in mm muss zur Pixelbreite bei 460 ppi passen (77,2 mm)
        let sw_mm = g.screen_w() * d.w;
        assert!((sw_mm - 1398.0 / 460.0 * 25.4).abs() < 0.3, "{sw_mm}");
        // Rand oben/unten = (117,8 − 112,3) / 2
        let top_mm = (g.side + g.chin) * d.w;
        assert!((top_mm - 2.75).abs() < 0.1, "{top_mm}");
        // Scharnierseite: breiterer Rand, kleinere Ecken
        assert!(g.hinge > 0.0 && g.screen_r_hinge < g.screen_r && g.body_r_hinge < g.body_r);
        assert!(matches!(d.kamera, Kamera::Loch { x, y, .. } if x > 0.8 && y < 0.2));
        // aufgeklappt: Kamera unter dem Display, gleichmäßiger Rand
        let i = m.innen.unwrap();
        assert_eq!(i.kamera, Kamera::Keine);
        assert_eq!(i.geo().hinge, 0.0);
        // Normale iPhones bleiben unverändert symmetrisch
        let p = finden("iPhone18,1").unwrap().aussen.geo();
        assert_eq!(p.hinge, 0.0);
        assert_eq!(p.screen_r_hinge, p.screen_r);
    }
}
