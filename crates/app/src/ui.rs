//! Layout und Zeichnen: schwebendes iPhone + gläserne Seitenleiste.

use std::cell::RefCell;

use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::Matrix3x2;

use airplay::lang::{english, tr};

use crate::kabel::Switch;
use crate::modelle::{Anzeige, Farbe, Geo, Kamera, Modell, Seite};
use crate::rahmen::{self, Umriss};

const MARGIN: f32 = 28.0; // Platz für den Schatten (DIP)
/// So wenig Abstand lässt „An Bildschirm anpassen“ zwischen Handy und Bildschirmrand bzw. Taskleiste (DIP)
const FIT_GAP: f32 = 8.0;
const GAP: f32 = 12.0; // Abstand Handy <-> Leiste
const BAR_W: f32 = 44.0; // Breite der Seitenleiste
/// Deckkraft der Seitenleiste: dunkel genug, dass die weißen Symbole auch vor hellem Hintergrund lesbar sind
const BAR_GLASS: f32 = 0.78;
/// So nah am rechten Rand blendet sich die Leiste im Vollbild/Präsentationsmodus ein
const NEAR_BAR: f32 = 140.0;
const SLOT: f32 = 40.0; // Höhe eines Knopfs
const BAR_PAD: f32 = 12.0;
const TL_SLOT: f32 = 22.0; // Höhe eines Ampel-Knopfs (Schließen, Minimieren, Vollbild)

/// Bauform des Geräts (aus der Modellkennung, z. B. "iPhone18,1").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Noch kein iPhone verbunden: schlichter Umriss
    Generic,
    DynamicIsland,
    Notch,
    HomeButton,
    /// Android-Handy: schmaler Rand, Kamera-Loch, Tasten rechts
    Android,
    /// iPad ohne Home-Taste: breiterer Rand rundum
    IPad,
    /// iPad mit Home-Taste
    IPadHome,
}

impl Style {
    pub fn is_ipad(self) -> bool {
        matches!(self, Style::IPad | Style::IPadHome)
    }

    pub fn from_model(model: &str) -> Self {
        if model.starts_with("Android") {
            return Style::Android;
        }
        if let Some(s) = crate::modelle::ipad_style(model) {
            return s;
        }
        let Some(rest) = model.strip_prefix("iPhone") else { return Style::Generic };
        let mut it = rest.split(',');
        let major: u32 = it.next().and_then(|m| m.parse().ok()).unwrap_or(0);
        let minor: u32 = it.next().and_then(|m| m.parse().ok()).unwrap_or(0);
        match (major, minor) {
            // iPhone 8 / 8 Plus, SE (2. + 3. Gen.)
            (10, 1) | (10, 2) | (10, 4) | (10, 5) | (12, 8) | (14, 6) => Style::HomeButton,
            // iPhone 16e
            (17, 5) => Style::Notch,
            (m, _) if m >= 15 => Style::DynamicIsland,
            (m, _) if m >= 10 => Style::Notch,
            _ => Style::HomeButton,
        }
    }

    /// Maße ohne bekanntes Modell (Anteile der Gehäusebreite)
    fn fallback_geo(self) -> Geo {
        match self {
            Style::HomeButton => Geo::even(0.06, 0.17, 0.16, 0.0, 0.0074),
            Style::Android => Geo::even(0.028, 0.0, 0.12, (0.12 - 0.028) / 0.944, 0.0095),
            Style::IPad => Geo::even(0.052, 0.0, 0.072, (0.072 - 0.052) / 0.896, 0.0039),
            Style::IPadHome => Geo::even(0.055, 0.065, 0.055, 0.0, 0.0039),
            _ => Geo::even(0.032, 0.0, 0.165, (0.165 - 0.032) / 0.936, 0.0098),
        }
    }
}

/// Gehäuseform passend zum Bildschirm-Seitenverhältnis des Geräts.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub style: Style,
    /// Bildschirm Höhe/Breite im Hochformat
    pub aspect: f32,
    /// erkanntes Modell (exakte Maße und Farben)
    pub model: Option<&'static Modell>,
    /// faltbares iPhone aufgeklappt (Innenbildschirm)
    pub inner: bool,
    /// gewählte Gehäusefarbe
    pub color: Option<Farbe>,
}

impl Shape {
    pub const DEFAULT: Shape = Shape { style: Style::Generic, aspect: 2.167, model: None, inner: false, color: None };

    /// Bildschirm des Modells in der aktuellen Lage (zu- oder aufgeklappt)
    pub fn display(&self) -> Option<Anzeige> {
        let m = self.model?;
        Some(if self.inner { m.innen.unwrap_or(m.aussen) } else { m.aussen })
    }

    pub fn geo(&self) -> Geo {
        self.display().map(|d| d.geo()).unwrap_or_else(|| self.style.fallback_geo())
    }

    /// Gehäuse Höhe/Breite
    pub fn ratio(&self) -> f32 {
        self.geo().ratio(self.aspect)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Close,
    Fullscreen,
    Pause,
    Rotate,
    Volume,
    Settings,
    Disconnect,
    Collapse,
    /// Mini-Modus: kleines randloses Fenster nur mit dem Bild
    Mini,
}

/// Anzahl der Knöpfe in der Seitenleiste
pub const NB: usize = 10;

pub const BUTTONS_ALL: [Button; NB] = BUTTONS;

const BUTTONS: [Button; NB] = [
    Button::Close,
    Button::Minimize,
    Button::Fullscreen,
    Button::Pause,
    Button::Rotate,
    Button::Volume,
    Button::Mini,
    Button::Settings,
    Button::Disconnect,
    Button::Collapse,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Client,
    Caption,
    /// Größe ändern an Kante/Ecke: Bits 1 = links, 2 = rechts, 4 = oben, 8 = unten
    Resize(u8),
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub fullscreen: bool,
    pub landscape: bool,
    pub collapsed: bool,
    pub cx: f32,
    pub cy: f32,
    /// Gehäusemaße im Hochformat.
    pub phone_w: f32,
    pub phone_h: f32,
    pub shape: Shape,
    pub bar: D2D_RECT_F,
    /// Leiste ausgeklappt / eingeklappt (für die Animation dazwischen)
    pub bar_open: D2D_RECT_F,
    pub bar_closed: D2D_RECT_F,
    /// Einstellungsmenü offen
    pub menu: bool,
    /// Seite im Menü (siehe `MenuState::page`)
    pub menu_page: u8,
    /// Schritt der Einrichtungshilfe (Seite 2)
    pub menu_step: u8,
    /// Update-Hinweis anzeigen (nur auf dem Warte-Bildschirm, ohne Videobild)
    pub update: bool,
    /// Android-Koppeln (QR-Code) wird angezeigt
    pub pair: bool,
    /// Mini-Modus: Fenster zeigt nur den Bildschirm (ohne Rahmen und Leiste)
    pub mini: bool,
    /// Präsentationsmodus: ganzer Monitor, Handy mit Rahmen mittig vor ruhigem Hintergrund
    pub present: bool,
    /// Vergrößerung des fertig gezeichneten Handys, während es sich dreht (sonst 1). Bewusst nicht über die
    /// Gehäusemaße: Die werden auf ganze Pixel gerundet, beim Größerwerden würde der Rahmen zittern.
    pub zoom: f32,
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

fn inside(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

impl Layout {
    pub fn window_size(scale: f32, phone_w: f32, ratio: f32, landscape: bool) -> (f32, f32) {
        let m = MARGIN * scale;
        let bar = (GAP + BAR_W) * scale;
        let ph = phone_w * ratio;
        if landscape {
            (2.0 * m + ph + bar, 2.0 * m + phone_w)
        } else {
            (2.0 * m + phone_w + bar, 2.0 * m + ph)
        }
    }

    /// Fenstergröße auf einer Arbeitsfläche der Höhe `wh`: Bei einem sehr großen Handy wird der (durchsichtige)
    /// Platz für den Schatten oben und unten schmaler, damit das Fenster nicht unsichtbar über die Taskleiste ragt.
    pub fn window_size_on(scale: f32, phone_w: f32, ratio: f32, landscape: bool, wh: f32) -> (f32, f32) {
        let (w, h) = Self::window_size(scale, phone_w, ratio, landscape);
        (w, h.min(wh.max(h - 2.0 * (MARGIN - FIT_GAP) * scale)))
    }

    /// Handybreite aus der Fenstergröße. Maßgeblich ist die Breite; die Höhe begrenzt nur, denn der Rand oben und
    /// unten darf zwischen `FIT_GAP` und `MARGIN` liegen (siehe `window_size_on`).
    pub fn phone_w_from_window(scale: f32, w: f32, h: f32, ratio: f32, landscape: bool) -> f32 {
        let avail_w = w - (2.0 * MARGIN + GAP + BAR_W) * scale;
        let avail_h = h - 2.0 * FIT_GAP * scale;
        let pw = if landscape {
            (avail_w / ratio).min(avail_h)
        } else {
            avail_w.min(avail_h / ratio)
        };
        pw.max(60.0 * scale)
    }

    /// Handybreite aus der Höhe eines Fensters mit vollem Rand (Ziehen an der oberen oder unteren Kante)
    pub fn phone_w_from_height(scale: f32, h: f32, ratio: f32, landscape: bool) -> f32 {
        Self::phone_w_from_window(scale, f32::MAX, h - 2.0 * (MARGIN - FIT_GAP) * scale, ratio, landscape)
    }

    /// Größte Handyhöhe (Ausdehnung von oben nach unten) auf einer Arbeitsfläche der Höhe `wh`
    pub fn max_height(scale: f32, wh: f32) -> f32 {
        wh - 2.0 * FIT_GAP * scale
    }

    /// Handybreite für „An Bildschirm anpassen“ auf einer Arbeitsfläche von `ww` × `wh`: so groß wie
    /// möglich, der untere Rand endet knapp über der Taskleiste. Das Handy kann genau in der Mitte stehen und
    /// die Leiste rechts daneben passt noch auf die Fläche (links bleibt dafür gleich viel Platz frei).
    pub fn fit_phone_w(scale: f32, ww: f32, wh: f32, ratio: f32, landscape: bool) -> f32 {
        Self::phone_w_from_window(scale, ww - (GAP + BAR_W) * scale, wh, ratio, landscape)
    }

    /// Lage eines normalen Fensters (`w` × `h`, nicht Vollbild/Präsentation/Mini), damit das Handy
    /// genau in der Mitte der Arbeitsfläche (`left`, `top`, `right`, `bottom`) steht. Das Handy sitzt
    /// links von der Fenstermitte, weil rechts die Seitenleiste steht; deshalb rückt das Fenster um
    /// diesen Versatz nach rechts. Ist dafür kein Platz, bleibt das Fenster ganz auf der Fläche.
    pub fn centered_pos(scale: f32, work: (i32, i32, i32, i32), w: i32, h: i32) -> (i32, i32) {
        let (left, top, right, bottom) = work;
        let off = ((GAP + BAR_W) * scale / 2.0).round() as i32;
        let x = (left + ((right - left) - w) / 2 + off).min(right - w).max(left);
        let y = top + ((bottom - top) - h) / 2;
        (x, y)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        w: f32,
        h: f32,
        scale: f32,
        phone_w: f32,
        shape: Shape,
        landscape: bool,
        fullscreen: bool,
        collapsed: bool,
    ) -> Self {
        let m = MARGIN * scale;
        let (cx, cy) = if fullscreen {
            (w / 2.0, h / 2.0)
        } else {
            let right = w - m - (GAP + BAR_W) * scale;
            ((m + right) / 2.0, h / 2.0)
        };
        let bar_h = (2.0 * BAR_PAD + 3.0 * TL_SLOT + (NB - 3) as f32 * SLOT + 8.0 + 6.0) * scale;
        let bar_x = if fullscreen { w - (BAR_W + 16.0) * scale } else { w - m - BAR_W * scale };
        let hh = 64.0 * scale;
        let bar_closed = rect(bar_x, cy - hh / 2.0, bar_x + 12.0 * scale, cy + hh / 2.0);
        let bar_open = rect(bar_x, cy - bar_h / 2.0, bar_x + BAR_W * scale, cy + bar_h / 2.0);
        let bar = if collapsed { bar_closed } else { bar_open };
        Self {
            w,
            h,
            scale,
            fullscreen,
            landscape,
            collapsed,
            cx,
            cy,
            phone_w,
            phone_h: phone_w * shape.ratio(),
            shape,
            bar,
            bar_open,
            bar_closed,
            menu: false,
            menu_page: 0,
            menu_step: 0,
            update: false,
            pair: false,
            mini: false,
            present: false,
            zoom: 1.0,
        }
    }

    /// Vergrößerung, mit der der Bildschirm (kurze Seite 1, lange Seite `aspect`) ein Vollbild `w` × `h` ausfüllt
    pub fn full_scale(w: f32, h: f32, aspect: f32, landscape: bool) -> f32 {
        let (aw, ah) = if landscape { (aspect, 1.0) } else { (1.0, aspect) };
        (w / aw).min(h / ah)
    }

    /// Fenstergröße während der Drehung: Platz für jeden Winkel, auch wenn eine Ecke gerade nach oben oder außen zeigt
    pub fn window_size_turning(scale: f32, phone_w: f32, ratio: f32) -> (f32, f32) {
        let d = phone_w * ratio.hypot(1.0) + 2.0 * MARGIN * scale;
        (d + (GAP + BAR_W) * scale, d)
    }

    /// Laufende Drehung: Die Leiste gleitet neben dem Handy mit, statt an den Fensterrand zu springen
    pub fn set_drehung(&mut self, grad: f32, zoom: f32) {
        self.zoom = zoom;
        if self.fullscreen || self.mini || self.present {
            return;
        }
        let q = grad.to_radians().sin().abs();
        let halb = (self.phone_w + (self.phone_h - self.phone_w) * q) / 2.0 * zoom;
        let dx = self.cx + halb + GAP * self.scale - self.bar_open.left;
        for r in [&mut self.bar, &mut self.bar_open, &mut self.bar_closed] {
            r.left += dx;
            r.right += dx;
        }
    }

    /// Präsentationsmodus: Handy genau in die Mitte, Leiste wie im Vollbild an den rechten Rand
    pub fn set_present(&mut self) {
        self.present = true;
        self.cx = self.w / 2.0;
        self.cy = self.h / 2.0;
        let dx = self.w - (BAR_W + 16.0) * self.scale - self.bar_open.left;
        for r in [&mut self.bar, &mut self.bar_open, &mut self.bar_closed] {
            r.left += dx;
            r.right += dx;
        }
    }

    /// Handybreite (Hochformat-Maß) im Präsentationsmodus: Gehäuse ca. 88 % der Monitorhöhe,
    /// höchstens 90 % der Breite – in der aktuellen Lage (quer liegt die Gehäusehöhe waagerecht).
    /// Das Handy steht mittig und bleibt links wie rechts aus der Einblendzone der Leiste (`NEAR_BAR`),
    /// damit es die Leiste nicht überdeckt; auf sehr schmalen Flächen höchstens bis auf 60 % der Breite.
    pub fn present_phone_w(w: f32, h: f32, scale: f32, ratio: f32, landscape: bool) -> f32 {
        let ratio = ratio.max(0.1);
        let free = (w - 2.0 * NEAR_BAR * scale).max(w * 0.6);
        let (max_w, max_h) = ((w * 0.9).min(free), h * 0.88);
        let pw = if landscape { (max_w / ratio).min(max_h) } else { max_w.min(max_h / ratio) };
        pw.max(1.0)
    }

    /// Mini-Modus: Bildschirm füllt das ganze Fenster
    pub fn set_mini(&mut self) {
        self.mini = true;
        self.cx = self.w / 2.0;
        self.cy = self.h / 2.0;
        self.update = false;
    }

    /// Fenstergröße im Mini-Modus: `short` = kurze Seite des Bildschirms in Pixeln
    pub fn mini_size(short: f32, aspect: f32, landscape: bool) -> (f32, f32) {
        let a = aspect.max(1.0);
        if landscape {
            (short * a, short)
        } else {
            (short, short * a)
        }
    }

    /// Knopf „zurück zur normalen Ansicht“ oben rechts im Mini-Fenster: Mittelpunkt und Radius
    pub fn mini_exit(&self) -> (f32, f32, f32) {
        let r = 13.0 * self.scale;
        let m = 8.0 * self.scale;
        (self.w - m - r, m + r, r)
    }

    pub fn mini_exit_hit(&self, x: f32, y: f32) -> bool {
        let (cx, cy, r) = self.mini_exit();
        self.mini && (x - cx).powi(2) + (y - cy).powi(2) <= (r * 1.3).powi(2)
    }

    /// Bildschirm des Handys (Inhalt ohne Rahmen) in Ziel-Lage
    pub fn screen_rect(&self) -> D2D_RECT_F {
        let (cw, ch) = if self.fullscreen || self.mini {
            let (aw, ah) = if self.landscape { (self.shape.aspect, 1.0) } else { (1.0, self.shape.aspect) };
            let k = Self::full_scale(self.w, self.h, self.shape.aspect, self.landscape);
            (aw * k, ah * k)
        } else {
            let g = self.shape.geo();
            let side = self.phone_w * g.side;
            let (sw, sh) = (self.phone_w * g.screen_w(), self.phone_h - 2.0 * side - 2.0 * self.phone_w * g.chin);
            if self.landscape { (sh, sw) } else { (sw, sh) }
        };
        rect(self.cx - cw / 2.0, self.cy - ch / 2.0, self.cx + cw / 2.0, self.cy + ch / 2.0)
    }

    /// ×-Knopf beim Android-Koppeln: Mittelpunkt und Radius
    pub fn pair_close(&self) -> (f32, f32, f32) {
        let r = self.screen_rect();
        let (cw, ch) = (r.right - r.left, r.bottom - r.top);
        let wide = cw > ch * 1.1;
        let base = cw.min(ch * 0.62);
        let cr = (base * 0.045).max(9.0 * self.scale);
        (r.right - cr * 2.2, r.top + cr * 2.2 + if wide { 0.0 } else { ch * 0.03 }, cr)
    }

    pub fn pair_close_hit(&self, x: f32, y: f32) -> bool {
        let (cx, cy, r) = self.pair_close();
        let r = r * 1.6; // etwas großzügiger greifen
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    }

    /// Knopf „Update installieren“ unten auf dem Warte-Bildschirm
    pub fn update_rect(&self) -> Option<D2D_RECT_F> {
        if !self.update || self.menu || self.mini {
            return None;
        }
        let (vw, vh) = if self.fullscreen {
            (self.w, self.h)
        } else if self.landscape {
            (self.phone_h * 0.9, self.phone_w * 0.9)
        } else {
            (self.phone_w * 0.9, self.phone_h * 0.9)
        };
        let w = (vw * 0.8).min(270.0 * self.scale);
        let h = (34.0 * self.scale).min(vh * 0.08).max(20.0 * self.scale);
        // quer ist wenig Höhe da: näher an den unteren Rand (der Inhalt darüber rückt etwas hoch)
        let y = self.cy + vh / 2.0 * if vw > vh { 0.8 } else { 0.66 };
        Some(rect(self.cx - w / 2.0, y - h / 2.0, self.cx + w / 2.0, y + h / 2.0))
    }

    /// Achsenparalleles Rechteck des Handys in der aktuellen Lage.
    fn phone_box(&self) -> D2D_RECT_F {
        let (hw, hh) = if self.landscape {
            (self.phone_h / 2.0, self.phone_w / 2.0)
        } else {
            (self.phone_w / 2.0, self.phone_h / 2.0)
        };
        rect(self.cx - hw, self.cy - hh, self.cx + hw, self.cy + hh)
    }

    pub fn button_rect(&self, b: Button) -> Option<D2D_RECT_F> {
        if self.mini {
            return None;
        }
        if self.collapsed {
            return (b == Button::Collapse).then_some(self.bar);
        }
        self.button_rect_open(b)
    }

    /// Knopf-Rechteck in der ausgeklappten Leiste (auch während sie sich einklappt)
    fn button_rect_open(&self, b: Button) -> Option<D2D_RECT_F> {
        let s = self.scale;
        let i = BUTTONS.iter().position(|x| *x == b)?;
        // Gruppen: [Ampel: Schließen, Minimieren, Vollbild] | [Pause .. Trennen] | [Einklappen]
        let (off, h) = if i < 3 {
            (i as f32 * TL_SLOT, TL_SLOT)
        } else {
            (3.0 * TL_SLOT + 8.0 + (i - 3) as f32 * SLOT + if i >= NB - 1 { 6.0 } else { 0.0 }, SLOT)
        };
        let top = self.bar_open.top + (BAR_PAD + off) * s;
        Some(rect(self.bar_open.left, top, self.bar_open.right, top + h * s))
    }

    pub fn button_at(&self, x: f32, y: f32) -> Option<Button> {
        BUTTONS
            .iter()
            .copied()
            .find(|b| self.button_rect(*b).is_some_and(|r| inside(&r, x, y)))
    }

    pub fn near_bar(&self, (x, _y): (f32, f32)) -> bool {
        !self.mini && x > self.w - NEAR_BAR * self.scale
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Hit {
        if self.mini {
            // Mini-Modus: Knopf oben rechts, Kanten = Größe ändern, sonst Fenster verschieben
            if self.mini_exit_hit(x, y) {
                return Hit::Client;
            }
            let g = 8.0 * self.scale;
            let corner = 18.0 * self.scale;
            let (l, r, t, b) = (x < g, x > self.w - g, y < g, y > self.h - g);
            let (cl, cr, ct, cb) = (x < corner, x > self.w - corner, y < corner, y > self.h - corner);
            let mut e = 0u8;
            if (l || r || t || b) && (cl || cr) && (ct || cb) {
                e |= if cl { 1 } else { 2 };
                e |= if ct { 4 } else { 8 };
            } else {
                if l { e |= 1 }
                if r { e |= 2 }
                if t { e |= 4 }
                if b { e |= 8 }
            }
            return if e != 0 { Hit::Resize(e) } else { Hit::Caption };
        }
        let pad = 4.0 * self.scale;
        let b = self.bar;
        if inside(&rect(b.left - pad, b.top - pad, b.right + pad, b.bottom + pad), x, y) {
            return Hit::Client;
        }
        if self.update_rect().is_some_and(|r| inside(&r, x, y)) {
            return Hit::Client;
        }
        if self.menu && inside(&self.menu_panel().0, x, y) {
            return Hit::Client;
        }
        // Beim Koppeln ist das ganze Display ein Knopf (Klick = abbrechen), nicht zum Fenster-Ziehen
        if self.pair && !self.menu && inside(&self.screen_rect(), x, y) {
            return Hit::Client;
        }
        if self.fullscreen || self.present {
            return Hit::Client;
        }
        let p = self.phone_box();
        // An allen Kanten und Ecken des Handys ziehen: Größe ändern (Form bleibt erhalten)
        let out = 10.0 * self.scale; // außerhalb des Gehäuses
        let inn = 5.0 * self.scale; // auf dem Gehäuserand
        let corner = 22.0 * self.scale;
        if x >= p.left - out && x <= p.right + out && y >= p.top - out && y <= p.bottom + out {
            let near = |v: f32, edge: f32, grip: f32| v >= edge - out.max(grip) && v <= edge + inn.max(grip);
            let near_hi = |v: f32, edge: f32, grip: f32| v >= edge - inn.max(grip) && v <= edge + out.max(grip);
            let mut e = 0u8;
            let (cl, cr, ct, cb) = (
                near(x, p.left, 0.0),
                near_hi(x, p.right, 0.0),
                near(y, p.top, 0.0),
                near_hi(y, p.bottom, 0.0),
            );
            // Ecken großzügiger greifen
            let (gl, gr, gt, gb) = (
                near(x, p.left, corner),
                near_hi(x, p.right, corner),
                near(y, p.top, corner),
                near_hi(y, p.bottom, corner),
            );
            if (gl || gr) && (gt || gb) && (cl || cr || ct || cb) {
                e |= if gl { 1 } else { 2 };
                e |= if gt { 4 } else { 8 };
            } else if gr && gb {
                e = 2 | 8; // alte Griff-Ecke unten rechts
            } else {
                if cl { e |= 1 }
                if cr { e |= 2 }
                if ct { e |= 4 }
                if cb { e |= 8 }
            }
            if e != 0 {
                return Hit::Resize(e);
            }
        }
        if inside(&p, x, y) {
            return Hit::Caption;
        }
        Hit::Client
    }
}

/// Aktuelle Werte der Animationen (alle 0..1, kurz darüber/darunter beim Federn)
#[derive(Clone, Copy, Debug)]
pub struct Fx {
    /// Maus über Knopf (je Knopf in der Reihenfolge von BUTTONS)
    pub hover: [f32; NB],
    /// Knopf gedrückt
    pub press: [f32; NB],
    /// Zeichen in den Ampel-Knöpfen
    pub tl: f32,
    /// Leiste eingeklappt
    pub collapse: f32,
    /// Pause → Play
    pub pause: f32,
    pub volume: f32,
    /// Einstellungsfenster sichtbar
    pub menu: f32,
    /// Videobild eingeblendet
    pub video_in: f32,
    /// Handy beim Start
    pub intro: f32,
    /// Position der Segment-Auswahl / Schalter je Menüzeile
    pub seg: [f32; MENU_N],
    /// Hinweistext eingeblendet
    pub tip: f32,
    /// Seitenwechsel im Menü (0 = alte Seite, 1 = neue Seite steht)
    pub page: f32,
    /// Wellen um das Symbol auf dem Warte-Bildschirm eingeblendet
    pub pulse: f32,
}

pub fn button_index(b: Button) -> usize {
    BUTTONS.iter().position(|x| *x == b).unwrap_or(0)
}

thread_local! {
    /// zusätzliche Skalierung des Handys (Start-Animation), wird an jede Drehung angehängt
    static WORLD: std::cell::Cell<Matrix3x2> = const { std::cell::Cell::new(Matrix3x2::identity()) };
}

fn world() -> Matrix3x2 {
    WORLD.with(|w| w.get())
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_rect(a: D2D_RECT_F, b: D2D_RECT_F, t: f32) -> D2D_RECT_F {
    rect(lerp(a.left, b.left, t), lerp(a.top, b.top, t), lerp(a.right, b.right, t), lerp(a.bottom, b.bottom, t))
}

/// Ebene mit Deckkraft öffnen (alles bis `PopLayer` wird gemeinsam ausgeblendet)
unsafe fn push_fade(dc: &ID2D1DeviceContext, opacity: f32) {
    let params = D2D1_LAYER_PARAMETERS1 {
        contentBounds: D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 },
        geometricMask: std::mem::ManuallyDrop::new(None),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity: opacity.clamp(0.0, 1.0),
        opacityBrush: std::mem::ManuallyDrop::new(None),
        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
    };
    dc.PushLayer(&params, None);
}

/// Symbol auf dem Warte-Bildschirm
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitIcon {
    /// Bildschirmsynchronisierung (Warten, Verbinden)
    Mirror,
    Usb,
    Android,
    Audio,
    Warning,
}

/// Warte-Bildschirm: Symbol, Überschrift und darunter entweder nummerierte Schritte oder ein kurzer Text
#[derive(Clone, Debug)]
pub struct Wait {
    pub icon: WaitIcon,
    pub title: String,
    pub text: String,
    pub steps: Vec<String>,
}

impl Wait {
    pub fn new(icon: WaitIcon, title: impl Into<String>, text: impl Into<String>) -> Self {
        Wait { icon, title: title.into(), text: text.into(), steps: vec![] }
    }

    pub fn with_steps(mut self, steps: Vec<String>) -> Self {
        self.steps = steps;
        self
    }
}

pub struct DrawState<'a> {
    pub fx: Fx,
    /// Android-Koppeln: QR-Code (Kantenlänge, Module) über dem Bildschirm anzeigen
    pub pair_qr: Option<&'a (usize, Vec<bool>)>,
    pub angle: f32,
    /// Winkel der Querlage (-90 = gegen den Uhrzeigersinn, 90 = mit)
    pub turn: f32,
    pub landscape: bool,
    /// Bild vor der laufenden Drehung und seine Deckkraft
    pub vorbild: Option<(&'a crate::Vorbild, f32)>,
    pub paused: bool,
    pub volume: f32,
    pub muted: bool,
    pub bar_alpha: f32,
    /// Drehen-Knopf aktiv (nur im Foto-/Video-Modus von iOS)
    pub can_rotate: bool,
    /// quer: „Drehen“ dreht das Gerät auf die andere Seite
    pub flip: bool,
    /// Hinweistext neben einem Knopf (Knopf, Deckkraft 0..1)
    pub tooltip: Option<(Button, f32)>,
    pub fullscreen_on: bool,
    /// aktuelles Videobild (BGRA) mit Breite/Höhe
    pub video: Option<(&'a ID2D1Bitmap1, u32, u32)>,
    /// sichtbarer Bildausschnitt (x, y, b, h) ohne schwarze Ränder, z. B. bei Fotos
    pub crop: Option<[f32; 4]>,
    /// Inhalt des Warte-Bildschirms
    pub wait: Wait,
    /// Zeit in Sekunden für die Wellen um das Symbol
    pub time: f32,
    /// PIN groß anzeigen
    pub pin: Option<String>,
    /// Einstellungsmenü
    pub menu: Option<&'a MenuState>,
    /// Text des Update-Knopfs (nur ohne Videobild)
    pub update: Option<String>,
    pub update_hover: bool,
    /// Maus über dem × beim Android-Koppeln
    pub pair_hover: bool,
    /// kurzer Hinweis unten im Bild (z. B. Verbindung unterbrochen)
    pub banner: Option<String>,
    /// Maus über dem Zurück-Knopf im Mini-Modus
    pub mini_hover: bool,
    /// Hinweistext des Mini-Knopfs (mit dem gewählten Tastenkürzel)
    pub mini_tip: String,
    /// Hintergrund im Präsentationsmodus (0 dunkel, 1 SynqX, 2 schwarz)
    pub present_bg: u8,
    /// Hinweis „Esc zum Beenden“ beim Einschalten des Präsentationsmodus (Deckkraft 0..1)
    pub present_hint: f32,
    /// Leistungsanzeige oben links im Bild (Text, None = aus)
    pub perf: Option<&'a str>,
}

fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn hex(rgb: u32, a: f32) -> D2D1_COLOR_F {
    color(
        ((rgb >> 16) & 0xFF) as f32 / 255.0,
        ((rgb >> 8) & 0xFF) as f32 / 255.0,
        (rgb & 0xFF) as f32 / 255.0,
        a,
    )
}

/// Farbe heller (k > 1) oder dunkler (k < 1)
fn shade(rgb: u32, k: f32) -> D2D1_COLOR_F {
    let c = hex(rgb, 1.0);
    let f = |v: f32| if k >= 1.0 { v + (1.0 - v) * (k - 1.0) } else { v * k };
    color(f(c.r).min(1.0), f(c.g).min(1.0), f(c.b).min(1.0), 1.0)
}

fn pt(x: f32, y: f32) -> windows_numerics::Vector2 {
    windows_numerics::Vector2 { X: x, Y: y }
}

fn rotation(deg: f32, cx: f32, cy: f32) -> Matrix3x2 {
    rotation_only(deg, cx, cy) * world()
}

fn rotation_only(deg: f32, cx: f32, cy: f32) -> Matrix3x2 {
    let (s, c) = deg.to_radians().sin_cos();
    Matrix3x2 {
        M11: c,
        M12: s,
        M21: -s,
        M22: c,
        M31: cx - c * cx + s * cy,
        M32: cy - s * cx - c * cy,
    }
}

fn rrect(l: f32, t: f32, r: f32, b: f32, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: rect(l, t, r, b), radiusX: radius, radiusY: radius }
}

/// Umriss mit stetigen Ecken als Pfad
unsafe fn umriss_geometry(fac: &ID2D1Factory, u: &Umriss) -> Result<ID2D1Geometry> {
    let p = |(x, y): rahmen::P| pt(x, y);
    let geo = fac.CreatePathGeometry()?;
    let sink = geo.Open()?;
    sink.BeginFigure(p(u.ecken[0].0), D2D1_FIGURE_BEGIN_FILLED);
    for (i, (start, kurven)) in u.ecken.iter().enumerate() {
        if i > 0 {
            sink.AddLine(p(*start));
        }
        for [a, b, c] in kurven {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: p(*a), point2: p(*b), point3: p(*c) });
        }
    }
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    sink.Close()?;
    geo.cast()
}

/// Rechteck mit stetigen Ecken füllen (Eckradius links `rl`, rechts `rr`)
unsafe fn fill_umriss<P: Param<ID2D1Brush>>(dc: &ID2D1DeviceContext, fac: &ID2D1Factory, brush: P, (r, rl, rr): (rahmen::R, f32, f32)) -> Result<()> {
    dc.FillGeometry(&umriss_geometry(fac, &rahmen::umriss(r, rl, rr))?, brush, None);
    Ok(())
}

/// Senkrechter Farbverlauf zwischen `y0` und `y1`
unsafe fn verlauf(dc: &ID2D1DeviceContext, y0: f32, y1: f32, farben: &[D2D1_COLOR_F]) -> Result<ID2D1LinearGradientBrush> {
    let n = (farben.len().max(2) - 1) as f32;
    let stops: Vec<_> = farben.iter().enumerate().map(|(i, c)| D2D1_GRADIENT_STOP { position: i as f32 / n, color: *c }).collect();
    let sc = (**dc).CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
    dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(0.0, y0), endPoint: pt(0.0, y1) }, None, &sc)
}

/// Kameralinse: dunkler Ring, bläuliches Glas, kleiner Lichtpunkt
unsafe fn linse(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, x: f32, y: f32, r: f32) {
    for (dx, k, c) in [(0.0, 1.0, hex(0x10131b, 1.0)), (0.0, 0.62, hex(0x1b2440, 1.0)), (-0.2, 0.2, hex(0x6f86c9, 0.75))] {
        brush.SetColor(&c);
        dc.FillEllipse(&D2D1_ELLIPSE { point: pt(x + dx * r, y + dx * r), radiusX: r * k, radiusY: r * k }, brush);
    }
}

/// Bildschirmfläche füllen: mit eigener Form (Scharnierseite) oder als abgerundetes Rechteck
unsafe fn fill_screen<P: Param<ID2D1Brush>>(dc: &ID2D1DeviceContext, content: &D2D1_ROUNDED_RECT, geo: Option<&ID2D1Geometry>, brush: P) {
    match geo {
        Some(g) => dc.FillGeometry(g, brush, None),
        None => dc.FillRoundedRectangle(content, brush),
    }
}

thread_local! {
    static FAMILY: RefCell<Option<(HSTRING, HSTRING)>> = const { RefCell::new(None) };
    static ROUND: RefCell<Option<(usize, ID2D1StrokeStyle)>> = const { RefCell::new(None) };
}

/// Schriftfamilie im Apple-Stil: SF Pro, falls auf dem PC installiert (wird nicht mitgeliefert),
/// sonst Segoe UI Variable (Windows 11) bzw. Segoe UI. `display` = große Überschriften.
unsafe fn family(dw: &IDWriteFactory, display: bool) -> HSTRING {
    if let Some((t, d)) = FAMILY.with(|f| f.borrow().clone()) {
        return if display { d } else { t };
    }
    let mut coll: Option<IDWriteFontCollection> = None;
    let _ = dw.GetSystemFontCollection(&mut coll, false);
    let has = |name: &str| -> bool {
        let Some(c) = coll.as_ref() else { return false };
        let mut idx = 0u32;
        let mut ok = BOOL(0);
        c.FindFamilyName(&HSTRING::from(name), &mut idx, &mut ok).is_ok() && ok.as_bool()
    };
    let pick = |list: &[&str]| HSTRING::from(*list.iter().find(|n| has(n)).unwrap_or(&"Segoe UI"));
    let t = pick(&["SF Pro Text", "SF Pro", "Segoe UI Variable Text"]);
    let d = pick(&["SF Pro Display", "SF Pro", "Segoe UI Variable Display"]);
    FAMILY.with(|f| *f.borrow_mut() = Some((t.clone(), d.clone())));
    if display {
        d
    } else {
        t
    }
}

/// Linien mit runden Enden (wie SF Symbols)
unsafe fn round_stroke(dc: &ID2D1DeviceContext) -> Option<ID2D1StrokeStyle> {
    let f = dc.GetFactory().ok()?;
    let key = f.as_raw() as usize;
    if let Some((k, st)) = ROUND.with(|r| r.borrow().clone()) {
        if k == key {
            return Some(st);
        }
    }
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };
    let st = f.CreateStrokeStyle(&props, None).ok()?;
    ROUND.with(|r| *r.borrow_mut() = Some((key, st.clone())));
    Some(st)
}

/// Gerät ohne Bildschirminhalt: Schatten, Tasten, Metallkante, Glasfront. Die Transformation (Drehung) steht schon.
unsafe fn draw_rahmen(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, l: &Layout, st: &DrawState, k: &rahmen::Masse, rim_c: u32, front_c: u32) -> Result<()> {
    let s = l.scale;
    let style = l.shape.style;
    let (x0, y0, x1, y1) = k.body;
    let fac = dc.GetFactory()?;
    let anzeige = l.shape.display();
    let mm = l.phone_w / anzeige.map(|d| d.w).unwrap_or(if style.is_ipad() { 178.5 } else { 71.5 });
    // eine Pixelbreite für feine Linien, auf großen Monitoren mit hoher Skalierung entsprechend mehr
    let fein = s.floor().max(1.0);

    // Weicher Schatten
    for i in 0..14 {
        let e = i as f32 * 1.7 * s;
        let a = 0.05 * (1.0 - i as f32 / 14.0).powi(2);
        brush.SetColor(&color(0.0, 0.0, 0.0, a));
        let ((sl, st, sr, sb), rl, rr) = k.innen(-e);
        let (st, sb) = (st + 6.0 * s, sb + 6.0 * s);
        if (rl - rr).abs() < 0.01 {
            // im weichen Schatten fällt die einfachere Eckform nicht auf und spart je Bild 14 Pfade
            dc.FillRoundedRectangle(&rrect(sl, st, sr, sb, rr), brush);
        } else {
            fill_umriss(dc, &fac, brush, ((sl, st, sr, sb), rl, rr))?;
        }
    }

    // Tasten an ihren echten Stellen. Aufgeklapptes iPhone Duo: liegen am anderen Teil, hier nicht gezeichnet.
    let duo_innen = l.shape.inner && l.shape.model.is_some_and(|m| m.innen.is_some());
    let tasten = match l.shape.model {
        _ if duo_innen => vec![],
        Some(m) => m.tasten(),
        None => crate::modelle::tasten_ohne_modell(style, l.phone_w / mm, l.phone_h / mm),
    };
    for t in tasten.iter().filter(|t| !t.buendig) {
        let (tl, to, tr, tb) = k.taste(t, mm, 1.0);
        let r = (mm * 0.3).min(tr - tl).min(tb - to);
        brush.SetColor(&shade(rim_c, 0.66));
        dc.FillRoundedRectangle(&rrect(tl, to, tr, tb, r), brush);
        // helle Oberseite innerhalb der dunklen Kontur
        brush.SetColor(&shade(rim_c, 1.06));
        let (il, io, ir, ib) = match t.seite {
            Seite::Links => (tl + fein, to + fein, tr, tb - fein),
            Seite::Rechts => (tl, to + fein, tr - fein, tb - fein),
            Seite::Oben => (tl + fein, to + fein, tr - fein, tb),
        };
        dc.FillRoundedRectangle(&rrect(il, io, ir, ib, (r - fein).max(0.0)), brush);
    }

    // Metallkante mit Rundung: außen eine dunkle Kontur, daneben die Lichtkante, dann die Gehäusefarbe bis zum Glas.
    // Von oben nach unten leicht unterschiedlich hell, wie unter einer Deckenlampe.
    let e = k.rim;
    let metall = |h: f32| verlauf(dc, y0, y1, &[shade(rim_c, h * 1.08), shade(rim_c, h), shade(rim_c, h * 0.94), shade(rim_c, h)]);
    brush.SetColor(&shade(rim_c, 0.66));
    fill_umriss(dc, &fac, brush, k.innen(0.0))?;
    let kontur = fein.min((e * 0.34).round().max(1.0));
    if e >= 3.0 {
        fill_umriss(dc, &fac, &metall(1.22)?, k.innen(kontur))?;
        fill_umriss(dc, &fac, &metall(1.0)?, k.innen((kontur + fein).min(e - 1.0)))?;
    } else {
        fill_umriss(dc, &fac, &metall(1.06)?, k.innen(kontur))?;
    }

    // Antennenstreifen: feine Unterbrechungen der Metallkante links und rechts, oben und unten
    if let (Some(m), Style::DynamicIsland | Style::Notch) = (l.shape.model, style) {
        if m.innen.is_none() {
            brush.SetColor(&shade(rim_c, 0.66));
            let (a, b) = ((mm * 16.0).round(), (mm * 1.2).round().max(1.0));
            for y in [y0 + a, y1 - a - b] {
                dc.FillRectangle(&rect(x0, y, x0 + e, y + b), brush);
                dc.FillRectangle(&rect(x1 - e, y, x1, y + b), brush);
            }
        }
    }
    // Bündige Taste (Kamerasteuerung): schmale Vertiefung in der Kante
    for t in tasten.iter().filter(|t| t.buendig) {
        let (tl, to, tr, tb) = k.taste(t, mm, 1.0);
        brush.SetColor(&shade(rim_c, 0.55));
        dc.FillRoundedRectangle(&rrect(tl, to, tr, tb, (tr - tl) / 2.0), brush);
    }

    // Glasfront. Scharnier: Metallleiste links sichtbar lassen, das Glas beginnt erst rechts davon.
    let spine = (k.hinge * 0.8).round();
    let glas = |d: f32| {
        let ((gl, gt, gr, gb), rl, rr) = k.innen(e + d);
        ((gl + spine, gt, gr, gb), rl, rr)
    };
    let hell = front_c != 0x000000;
    // feiner Lichtsaum am Glasrand, darin die Front
    let saum = if hell { 0x9a9a98 } else { 0x3c3e44 };
    fill_umriss(dc, &fac, &verlauf(dc, y0, y1, &[hex(saum, 1.0), shade(saum, 0.62), shade(saum, 0.8)])?, glas(0.0))?;
    brush.SetColor(&hex(front_c, 1.0));
    fill_umriss(dc, &fac, brush, glas(fein))?;

    if k.hinge > 0.0 {
        // Fuge zwischen Scharnierleiste und Gehäuse
        brush.SetColor(&shade(rim_c, 0.62));
        let fx = (x0 + e + spine * 0.45).round();
        dc.FillRectangle(&rect(fx, y0 + k.body_rh.max(e), fx + fein, y1 - k.body_rh.max(e)), brush);
    }
    if l.shape.inner {
        // Scharnier des faltbaren iPhones: kleine Kerben links und rechts in der Mitte
        brush.SetColor(&shade(rim_c, 0.6));
        dc.FillRectangle(&rect(x0, l.cy - fein, x0 + e, l.cy + fein), brush);
        dc.FillRectangle(&rect(x1 - e, l.cy - fein, x1, l.cy + fein), brush);
    }

    let grau = hex(if hell { 0xc4c4c2 } else { 0x2b2d31 }, 1.0);
    let knopf = |r: f32, y: f32| {
        // Home-Taste: Ring mit leicht abgesetzter Mulde
        brush.SetColor(&grau);
        dc.FillEllipse(&D2D1_ELLIPSE { point: pt(l.cx, y), radiusX: r, radiusY: r }, brush);
        brush.SetColor(&hex(if hell { 0xf7f7f5 } else { 0x08090a }, 1.0));
        let i = r - (mm * 0.35).max(fein);
        dc.FillEllipse(&D2D1_ELLIPSE { point: pt(l.cx, y), radiusX: i, radiusY: i }, brush);
    };
    let mitte_rand = (k.side + k.chin) / 2.0;
    match style {
        Style::IPadHome => {
            // Home-Taste (ca. 11 mm) unten, Kamera oben in der Mitte
            knopf(mm * 5.5, y1 - mitte_rand);
            linse(dc, brush, l.cx, y0 + mitte_rand, mm * 1.3);
        }
        Style::HomeButton => {
            // Home-Taste (ca. 11 mm), Hörer, Kamera links daneben
            knopf((mm * 5.45).min(mitte_rand * 0.8), y1 - mitte_rand);
            let ty = y0 + mitte_rand;
            brush.SetColor(&grau);
            let (hw, hh) = (mm * 4.9, mm * 0.6);
            dc.FillRoundedRectangle(&rrect(l.cx - hw, ty - hh, l.cx + hw, ty + hh, hh), brush);
            linse(dc, brush, l.cx - mm * 9.6, ty, mm * 1.1);
        }
        Style::DynamicIsland | Style::Notch if anzeige.is_some() && !l.shape.inner => {
            // Hörer: schmaler Schlitz zwischen Metall und Glas, ab iPhone 13 mit Notch etwas höher.
            // Bei den älteren Notch-Modellen sitzt er in der Notch (siehe draw_notch).
            let notch_neu = l.shape.model.is_some_and(|m| m.schmale_notch());
            if style == Style::DynamicIsland || notch_neu {
                let (w, h) = if notch_neu { (mm * 11.7, mm * 1.0) } else { (mm * 14.0, mm * 0.45) };
                let t = y0 + e + fein;
                let h = h.round().max(1.0).min(k.side - e - fein);
                brush.SetColor(&hex(0x1d1e21, 1.0));
                dc.FillRoundedRectangle(&rrect(l.cx - w / 2.0, t, l.cx + w / 2.0, t + h, h / 2.0), brush);
            }
        }
        _ => {}
    }
    if let (Some(Kamera::Rahmen { laengs }), false) = (anzeige.map(|d| d.kamera), style == Style::IPadHome) {
        // Linse im Rand. An der langen Seite liegt sie quer immer oben, egal wie herum gedreht wird.
        let (x, y) = match (laengs, st.turn > 0.0) {
            (false, _) => (l.cx, y0 + k.side / 2.0),
            (true, true) => (x0 + k.side / 2.0, l.cy),
            (true, false) => (x1 - k.side / 2.0, l.cy),
        };
        linse(dc, brush, x, y, mm * 1.3);
    }
    Ok(())
}

/// Bildschirm mit stetigen Ecken (`radien`: Scharnierseite, sonst), im Rahmen hochkant gebaut und um `grad` gedreht
unsafe fn screen_geometry(dc: &ID2D1DeviceContext, l: &Layout, (sw, sh): (f32, f32), radien: (f32, f32), grad: f32) -> Result<ID2D1Geometry> {
    let fac = dc.GetFactory()?;
    let g0 = umriss_geometry(&fac, &rahmen::umriss((l.cx - sw / 2.0, l.cy - sh / 2.0, l.cx + sw / 2.0, l.cy + sh / 2.0), radien.0, radien.1))?;
    fac.CreateTransformedGeometry(&g0, &rotation_only(grad, l.cx, l.cy))?.cast()
}

/// Gespiegeltes Bild (Ausschnitt `crop`) in den Bildschirm einpassen, der Rest ist schwarz.
/// `deckung` unter 1 legt es durchscheinend über das, was schon da ist. Ergebnis: Maßstab und Verschiebung des Bildes.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_bild(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, (cx, cy): (f32, f32), bitmap: &ID2D1Bitmap1, crop: [f32; 4], deckung: f32, content: &D2D1_ROUNDED_RECT, geo: Option<&ID2D1Geometry>) -> Result<(f32, f32, f32)> {
    let (cw, ch) = (content.rect.right - content.rect.left, content.rect.bottom - content.rect.top);
    let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
        extendModeX: D2D1_EXTEND_MODE_CLAMP,
        extendModeY: D2D1_EXTEND_MODE_CLAMP,
        interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
    };
    let vb = dc.CreateBitmapBrush(bitmap, Some(&props), None)?;
    // Seitenverhältnis beibehalten (z. B. Querformat-Foto im Hochformat)
    let [sx, sy, sw0, sh0] = crop;
    let k = (cw / sw0).min(ch / sh0);
    let (fw, fh) = (sw0 * k, sh0 * k);
    let (fx, fy) = (cx - fw / 2.0, cy - fh / 2.0);
    vb.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: fx - sx * k, M32: fy - sy * k });
    if (fw - cw).abs() < 2.0 && (fh - ch).abs() < 2.0 {
        vb.SetOpacity(deckung);
        fill_screen(dc, content, geo, &vb);
    } else {
        if deckung < 1.0 {
            push_fade(dc, deckung);
        }
        brush.SetColor(&color(0.0, 0.0, 0.0, 1.0));
        fill_screen(dc, content, geo, brush);
        // Bild auf die runden Bildschirmecken zuschneiden, sonst ragen seine eckigen Ecken über den Rahmen
        let clip: ID2D1Geometry = match geo {
            Some(g) => g.clone(),
            None => dc.GetFactory()?.CreateRoundedRectangleGeometry(content)?.cast()?,
        };
        let params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 },
            geometricMask: std::mem::ManuallyDrop::new(Some(clip)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        dc.PushLayer(&params, None);
        dc.FillRectangle(&rect(fx, fy, fx + fw, fy + fh), &vb);
        dc.PopLayer();
        let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
        if deckung < 1.0 {
            dc.PopLayer();
        }
    }
    Ok((k, fx - sx * k, fy - sy * k))
}

pub unsafe fn draw(
    dc: &ID2D1DeviceContext,
    dw: &IDWriteFactory,
    l: &Layout,
    st: &DrawState,
) -> Result<()> {
    let s = l.scale;
    let g = l.shape.geo();
    // Rahmen auf ganze Pixel legen: Seine Kanten sind dann scharf. Alles andere richtet sich nach derselben Mitte.
    let ma = rahmen::masse((l.cx, l.cy), l.phone_w, l.phone_h, &g, 1.0);
    let mut l = *l;
    if !l.fullscreen && !l.mini {
        (l.cx, l.cy) = ma.mitte;
    }
    let l = &l;
    // Start: Handy wächst leicht federnd auf und blendet ein
    let intro = st.fx.intro;
    // `zoom`: beim Drehen gleitet die Größe als fertiges Bild, nicht über gerundete Gehäusemaße
    let k = (0.94 + 0.06 * intro) * l.zoom;
    WORLD.with(|w| w.set(if (k - 1.0).abs() < 0.0005 { Matrix3x2::identity() } else { Matrix3x2::scale_around(k, k, pt(l.cx, l.cy)) }));
    dc.SetTransform(&world());
    if l.present {
        dc.SetTransform(&Matrix3x2::identity());
        draw_present_bg(dc, l, st.present_bg);
        dc.SetTransform(&world());
    } else if l.fullscreen {
        dc.Clear(Some(&color(0.0, 0.0, 0.0, 1.0)));
    } else {
        dc.Clear(Some(&color(0.0, 0.0, 0.0, 0.0)));
    }

    let brush = dc.CreateSolidColorBrush(&color(0.0, 0.0, 0.0, 1.0), None)?;
    let target = if st.landscape { st.turn } else { 0.0 };
    let intro_layer = intro < 0.999;
    if intro_layer {
        push_fade(dc, intro);
    }
    let style = l.shape.style;

    // ---- Maße ----
    let pw = l.phone_w;
    // Gehäusefarbe (gewählt oder neutral dunkel)
    let farbe = l.shape.color;
    let rim_c = farbe.map(|f| f.rand).unwrap_or(if style == Style::Generic { 0x2a2c30 } else { 0x1c1d20 });
    let front_c = farbe.map(|f| f.front).unwrap_or(0x000000);
    let (sw, sh, screen_r, screen_rh) = if l.fullscreen || l.mini {
        // Bildschirm füllt den Monitor bzw. das Mini-Fenster (Seitenverhältnis bleibt)
        let (aw, ah) = if st.landscape { (l.shape.aspect, 1.0) } else { (1.0, l.shape.aspect) };
        let k = Layout::full_scale(l.w, l.h, l.shape.aspect, st.landscape);
        let (cw, ch) = (aw * k, ah * k);
        // Mini-Fenster mit runden Ecken wie ein iOS-Bild-im-Bild
        let r = if l.mini { cw.min(ch) * 0.06 } else { 0.0 };
        if st.landscape { (ch, cw, r, r) } else { (cw, ch, r, r) }
    } else {
        (ma.sw, ma.sh, ma.screen_r, ma.screen_rh)
    };

    if !l.fullscreen && !l.mini {
        dc.SetTransform(&rotation(st.angle, l.cx, l.cy));
        draw_rahmen(dc, &brush, l, st, &ma, rim_c, front_c)?;
    }

    // Inhalt: in Ziel-Lage zeichnen, um (angle - target) gedreht → immer deckungsgleich mit dem Rahmen.
    let (cw, ch) = if st.landscape { (sh, sw) } else { (sw, sh) };
    dc.SetTransform(&rotation(st.angle - target, l.cx, l.cy));
    let content = rrect(l.cx - cw / 2.0, l.cy - ch / 2.0, l.cx + cw / 2.0, l.cy + ch / 2.0, screen_r);
    // Bildschirm mit stetigen Ecken (auf der Scharnierseite andere): im Rahmen hochkant bauen, in die Ziel-Lage drehen
    let screen_geo = if !l.fullscreen && !l.mini && screen_r > 0.0 { Some(screen_geometry(dc, l, (sw, sh), (screen_rh, screen_r), target)?) } else { None };

    if let Some((bitmap, vw, vh)) = st.video {
        let (k, tx, ty) = draw_bild(dc, &brush, (l.cx, l.cy), bitmap, st.crop.unwrap_or([0.0, 0.0, vw as f32, vh as f32]), 1.0, &content, screen_geo.as_ref())?;
        // Drehung: Das Bild von vorher dreht sich mit dem Gerät weiter und geht dabei weich in das neue über
        if let Some((v, deckung)) = st.vorbild.filter(|v| v.1 > 0.004) {
            let (vt, vw, vh) = if v.landscape { (v.turn, sh, sw) } else { (0.0, sw, sh) };
            let c = rrect(l.cx - vw / 2.0, l.cy - vh / 2.0, l.cx + vw / 2.0, l.cy + vh / 2.0, screen_r);
            let geo = if screen_geo.is_some() { Some(screen_geometry(dc, l, (sw, sh), (screen_rh, screen_r), vt)?) } else { None };
            dc.SetTransform(&rotation(st.angle - vt, l.cx, l.cy));
            draw_bild(dc, &brush, (l.cx, l.cy), &v.bitmap, v.crop.unwrap_or([0.0, 0.0, v.width as f32, v.height as f32]), deckung, &c, geo.as_ref())?;
            dc.SetTransform(&rotation(st.angle - target, l.cx, l.cy));
        }
        // erstes Bild nach dem Verbinden: weich vom Warte-Bildschirm überblenden
        if st.fx.video_in < 0.999 {
            let g = wait_gradient(dc, &content)?;
            g.SetOpacity((1.0 - st.fx.video_in).clamp(0.0, 1.0));
            fill_screen(dc, &content, screen_geo.as_ref(), &g);
        }
        // Menü offen: Bild dahinter weichzeichnen (Milchglas wie bei iOS), blendet mit dem Menü ein/aus
        if st.menu.is_some() && st.fx.menu > 0.01 {
            blur_video(dc, bitmap, &content, k, tx, ty, rotation(st.angle - target, l.cx, l.cy), st.fx.menu)?;
        }
    } else {
        let grad = wait_gradient(dc, &content)?;
        fill_screen(dc, &content, screen_geo.as_ref(), &grad);

        // hinter dem offenen Menü ausblenden, sonst schauen halbe Zeilen unter der Karte hervor
        let show = 1.0 - st.fx.menu.clamp(0.0, 1.0);
        if show > 0.01 && st.pair_qr.is_none() {
            if show < 0.999 {
                push_fade(dc, show);
            }
            let r = match &st.pin {
                Some(pin) => draw_pin(dc, dw, &brush, l, pin, style.is_ipad(), cw, ch),
                None => draw_wait(dc, dw, &brush, l, st, cw, ch),
            };
            if show < 0.999 {
                dc.PopLayer();
            }
            r?;
        }
        // Update-Hinweis als Knopf
        if let (Some(t), Some(r)) = (&st.update, l.update_rect()) {
            let hov = st.update_hover;
            let rr = (r.bottom - r.top) / 2.0;
            // weißer Knopf mit dunkler Schrift: hebt sich klar vom violetten Verlauf ab
            brush.SetColor(&color(1.0, 1.0, 1.0, if hov { 1.0 } else { 0.92 }));
            dc.FillRoundedRectangle(&rrect(r.left, r.top, r.right, r.bottom, rr), &brush);
            let f = menu_font(dw, ((r.bottom - r.top) * 0.4).max(9.0 * s), false, true)?;
            brush.SetColor(&hex(0x3510a8, 1.0));
            text(dc, &f, t, r, &brush);
        }
    }

    if let Some((n, mods)) = st.pair_qr {
        // Android kabellos koppeln: QR-Code mit kurzer Anleitung über dem Bildschirm
        fill_screen(dc, &content, screen_geo.as_ref(), &wait_gradient(dc, &content)?);
        // Hochkant: QR oben, Text darunter. Quer: QR links, Text rechts daneben.
        let wide = cw > ch * 1.1;
        let side = if wide { (ch * 0.62).min(cw * 0.42) } else { (cw * 0.62).min(ch * 0.45) };
        let q = side * 0.06; // weißer Rand
        let (qx, qy) = if wide { (l.cx - cw * 0.44 + q, l.cy - side / 2.0) } else { (l.cx - side / 2.0, l.cy - side * 0.62) };
        brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
        dc.FillRoundedRectangle(&rrect(qx - q, qy - q, qx + side + q, qy + side + q, q), &brush);
        let m = side / *n as f32;
        brush.SetColor(&color(0.0, 0.0, 0.0, 1.0));
        for y in 0..*n {
            for x in 0..*n {
                if mods[y * n + x] {
                    let (x0, y0) = (qx + x as f32 * m, qy + y as f32 * m);
                    dc.FillRectangle(&rect(x0, y0, x0 + m + 0.4, y0 + m + 0.4), &brush);
                }
            }
        }
        // Textbereich: darunter bzw. rechts daneben, bis kurz vor den Bildschirmrand
        let base = cw.min(ch * 0.62);
        let (title_r, body_r) = if wide {
            let (x0, x1) = (qx + side + q + cw * 0.05, l.cx + cw * 0.46);
            (rect(x0, qy - q, x1, qy - q + base * 0.12), rect(x0, qy - q + base * 0.14, x1, qy + side + q))
        } else {
            let (x0, x1) = (l.cx - cw * 0.44, l.cx + cw * 0.44);
            let t0 = qy - q - base * 0.14;
            (rect(x0, t0, x1, qy - q - base * 0.02), rect(x0, qy + side + q + base * 0.05, x1, l.cy + ch / 2.0 - ch * 0.05))
        };
        let title = menu_font(dw, (base * 0.06).max(10.0 * s), true, !wide)?;
        brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
        text(dc, &title, tr("Android kabellos koppeln", "Pair Android wirelessly"), title_r, &brush);
        let msg = tr(
            "Am Handy: Einstellungen → Entwickleroptionen → Kabelloses Debugging → „Gerät über QR-Code koppeln“ und diesen Code scannen.\n\nHandy und PC müssen im selben WLAN sein.\n\nEsc oder Klick = abbrechen",
            "On the phone: Settings → Developer options → Wireless debugging → “Pair device with QR code” and scan this code.\n\nPhone and PC must be on the same Wi-Fi.\n\nEsc or click = cancel",
        );
        // Schrift so groß wie möglich, aber der Text muss ganz hineinpassen
        let (bw, bh) = (body_r.right - body_r.left, body_r.bottom - body_r.top);
        let mut size = (base * 0.042).max(8.0 * s);
        let wide_txt: Vec<u16> = msg.encode_utf16().collect();
        loop {
            let f = dw.CreateTextFormat(&family(dw, false), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("de-de"))?;
            f.SetTextAlignment(if wide { DWRITE_TEXT_ALIGNMENT_LEADING } else { DWRITE_TEXT_ALIGNMENT_CENTER })?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            let lay = dw.CreateTextLayout(&wide_txt, &f, bw.max(1.0), 1e6)?;
            let mut tm = DWRITE_TEXT_METRICS::default();
            lay.GetMetrics(&mut tm)?;
            if tm.height <= bh || size <= 6.0 * s {
                brush.SetColor(&color(1.0, 1.0, 1.0, 0.8));
                dc.DrawTextLayout(pt(body_r.left, body_r.top), &lay, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                break;
            }
            size *= 0.9;
        }
        // × oben rechts zum Schließen (Klick irgendwo aufs Handy bricht ebenfalls ab)
        let (xc, yc, cr) = l.pair_close();
        let hov = st.pair_hover;
        let cr = if hov { cr * 1.08 } else { cr };
        brush.SetColor(&color(0.46, 0.46, 0.5, if hov { 0.7 } else { 0.4 }));
        dc.FillEllipse(&D2D1_ELLIPSE { point: pt(xc, yc), radiusX: cr, radiusY: cr }, &brush);
        brush.SetColor(&color(1.0, 1.0, 1.0, if hov { 1.0 } else { 0.85 }));
        let k = cr * 0.38;
        line(dc, &brush, xc - k, yc - k, xc + k, yc + k, cr * 0.16);
        line(dc, &brush, xc + k, yc - k, xc - k, yc + k, cr * 0.16);
    }

    if st.paused {
        brush.SetColor(&color(0.0, 0.0, 0.0, 0.45));
        dc.FillRoundedRectangle(&content, &brush);
        let u = cw.min(ch) * 0.055;
        // Pause-Zeichen auf rundem Milchglas, damit es auch vor hellem Bild gut zu sehen ist
        brush.SetColor(&color(0.10, 0.10, 0.12, 0.6));
        dc.FillEllipse(&D2D1_ELLIPSE { point: pt(l.cx, l.cy), radiusX: u * 2.3, radiusY: u * 2.3 }, &brush);
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.95));
        dc.FillRoundedRectangle(&rrect(l.cx - u * 0.9, l.cy - u, l.cx - u * 0.3, l.cy + u, u * 0.15), &brush);
        dc.FillRoundedRectangle(&rrect(l.cx + u * 0.3, l.cy - u, l.cx + u * 0.9, l.cy + u, u * 0.15), &brush);
    }

    // Leistungsanzeige oben links im Bild (dreht mit dem Bildschirm mit)
    if let (Some(t), Some(_)) = (st.perf, st.video) {
        draw_perf(dc, dw, &brush, l, t, l.cx - cw / 2.0, l.cy - ch / 2.0, cw, cw.min(ch), screen_r)?;
    }

    // Hinweis unten im Bild (z. B. „Verbindung unterbrochen“), auch über dem laufenden Bild
    if let Some(t) = &st.banner {
        let f = menu_font(dw, (cw.min(ch) * 0.045).clamp(9.0 * s, 15.0 * s), false, true)?;
        let w16: Vec<u16> = t.encode_utf16().collect();
        let lay = dw.CreateTextLayout(&w16, &f, 2000.0 * s, 100.0 * s)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        lay.GetMetrics(&mut m)?;
        let ph = f.GetFontSize() * 2.2;
        let pw = (m.widthIncludingTrailingWhitespace + ph * 1.2).min(cw * 0.92);
        let by = l.cy + ch / 2.0 - ph * 0.6 - ch * 0.05;
        let r = rect(l.cx - pw / 2.0, by - ph / 2.0, l.cx + pw / 2.0, by + ph / 2.0);
        brush.SetColor(&color(0.11, 0.11, 0.13, 0.88));
        dc.FillRoundedRectangle(&rrect(r.left, r.top, r.right, r.bottom, ph / 2.0), &brush);
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.16));
        dc.DrawRoundedRectangle(&rrect(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5, ph / 2.0), &brush, 1.0, None);
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.95));
        fit_text(dc, dw, &f, t, rect(r.left + ph * 0.5, r.top, r.right - ph * 0.5, r.bottom), &brush)?;
    }

    // Dynamic Island / Notch (gehört zum Rahmen)
    if !l.fullscreen && !l.mini {
        dc.SetTransform(&rotation(st.angle, l.cx, l.cy));
        let top = l.cy - sh / 2.0;
        brush.SetColor(&color(0.0, 0.0, 0.0, 1.0));
        let kamera = l.shape.display().map(|d| d.kamera).unwrap_or(Kamera::Stil);
        let mm = l.shape.display().map(|d| pw / d.w).unwrap_or(pw / 71.5);
        if l.shape.inner && st.video.is_none() {
            // Falz in der Mitte des Innenbildschirms andeuten
            brush.SetColor(&color(1.0, 1.0, 1.0, 0.07));
            dc.FillRectangle(&rect(l.cx - sw / 2.0, l.cy - 0.5 * s, l.cx + sw / 2.0, l.cy + 0.5 * s), &brush);
            brush.SetColor(&color(0.0, 0.0, 0.0, 1.0));
        }
        match (kamera, style) {
            (Kamera::Keine | Kamera::Rahmen { .. }, _) => {}
            (Kamera::Loch { x, y, d }, _) if st.video.is_none() => {
                // wie die Dynamic Island nur im Warte-Bildschirm, sonst verdeckt es das Bild
                let r = d * mm / 2.0;
                let (x, y) = (l.cx - sw / 2.0 + x * sw, top + y * sh);
                dc.FillEllipse(&D2D1_ELLIPSE { point: pt(x, y), radiusX: r, radiusY: r }, &brush);
                linse(dc, &brush, x, y, r * 0.55);
            }
            (_, Style::DynamicIsland) if st.video.is_none() => {
                // echte Größe und Lage, unabhängig von der Gehäusebreite
                let (iw, ih, im) = l.shape.model.map(|m| m.insel_mm()).unwrap_or((20.75, 6.07, 8.0));
                let (iw, ih, y) = (mm * iw, mm * ih, ma.body.1 + mm * im);
                dc.FillRoundedRectangle(&rrect(l.cx - iw / 2.0, y - ih / 2.0, l.cx + iw / 2.0, y + ih / 2.0, ih / 2.0), &brush);
                linse(dc, &brush, l.cx + iw / 2.0 - ih / 2.0, y, ih * 0.27);
            }
            (_, Style::Android) if st.video.is_none() => {
                // Kamera-Loch oben in der Mitte
                let r = sw * 0.024;
                let y = top + sw * 0.045;
                dc.FillEllipse(&D2D1_ELLIPSE { point: pt(l.cx, y), radiusX: r, radiusY: r }, &brush);
                linse(dc, &brush, l.cx, y, r * 0.6);
            }
            (_, Style::Notch) => {
                // echte Größe je Modell (mm), wie bei der Dynamic Island
                let (w_mm, h_mm) = l.shape.model.map(|m| m.notch_mm()).unwrap_or((34.8, 5.2));
                draw_notch(dc, &brush, l.cx, top, w_mm * mm, h_mm * mm)?;
                let y = top + h_mm * mm * 0.42;
                if l.shape.model.is_some_and(|m| m.schmale_notch()) {
                    linse(dc, &brush, l.cx - mm * 8.0, y, mm * 1.3);
                } else {
                    // Hörer in der Notch, Kamera rechts daneben
                    brush.SetColor(&hex(0x1d1e21, 1.0));
                    let (hw, hh) = (mm * 4.6, mm * 0.6);
                    dc.FillRoundedRectangle(&rrect(l.cx - hw, y - hh, l.cx + hw, y + hh, hh), &brush);
                    linse(dc, &brush, l.cx + mm * 8.6, y, mm * 1.3);
                }
            }
            _ => {}
        }
    }

    if intro_layer {
        dc.PopLayer();
    }

    // ---- Einstellungsmenü ----
    dc.SetTransform(&Matrix3x2::identity());
    if let Some(m) = st.menu {
        if st.fx.menu > 0.01 {
            draw_menu(dc, dw, &brush, l, m, &st.fx)?;
        }
    }

    // ---- Seitenleiste (im Mini-Modus nur ein kleiner Knopf zum Zurückkehren) ----
    if l.mini {
        draw_mini_exit(dc, &brush, l, st);
    } else {
        draw_bar(dc, &brush, l, st)?;
        draw_tooltip(dc, dw, &brush, l, st)?;
    }
    if l.present && st.present_hint > 0.01 {
        draw_present_hint(dc, dw, &brush, l, st.present_hint)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Leistungsanzeige
// ---------------------------------------------------------------------------

/// fertig gesetzter Text der Leistungsanzeige: (Text, (gewünschte Schriftgröße × 10, verfügbare Breite), Layout,
/// tatsächliche Schriftgröße, Breite, Höhe)
type PerfLayout = (String, (i32, i32), IDWriteTextLayout, f32, f32, f32);

thread_local! {
    /// Wird nur bei geändertem Text oder anderer Größe neu erzeugt, sonst je Bild nur gezeichnet.
    static PERF_LAYOUT: RefCell<Option<PerfLayout>> = const { RefCell::new(None) };
}

/// Größe der Schrift der Leistungsanzeige: klein und dezent, im Mini-Modus noch kleiner
pub fn perf_font_size(short_side: f32, scale: f32, mini: bool) -> f32 {
    if mini {
        (short_side * 0.028).clamp(7.0 * scale, 9.0 * scale)
    } else {
        (short_side * 0.03).clamp(8.5 * scale, 12.0 * scale)
    }
}

/// Leistungsanzeige zeichnen: halbtransparente Karte, Ecke oben links (`x0`, `y0`) des Bildschirms
#[allow(clippy::too_many_arguments)]
unsafe fn draw_perf(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, l: &Layout, t: &str, x0: f32, y0: f32, cw: f32, short: f32, screen_r: f32) -> Result<()> {
    let mut size = perf_font_size(short, l.scale, l.mini);
    // Abstand zum Rand: außerhalb der runden Bildschirmecke
    let inset = (screen_r * 0.32).max(size * 0.6);
    let avail = cw - 2.0 * inset;
    // Schlüssel: gewünschte Schriftgröße und verfügbare Breite (beides ändert sich nur mit der Fenstergröße)
    let key = ((size * 10.0).round() as i32, avail.round() as i32);
    let cached = PERF_LAYOUT.with(|c| c.borrow().as_ref().filter(|(s, k, ..)| s == t && *k == key).map(|(_, _, lay, sz, w, h)| (lay.clone(), *sz, *w, *h)));
    let (lay, tw, th) = match cached {
        Some((lay, sz, w, h)) => {
            size = sz;
            (lay, w, h)
        }
        None => {
            let make = |sz: f32| -> Result<(IDWriteTextLayout, f32, f32)> {
                let f = dw.CreateTextFormat(&family(dw, false), None, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, sz, w!("de-de"))?;
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let w16: Vec<u16> = t.encode_utf16().collect();
                let lay = dw.CreateTextLayout(&w16, &f, 4000.0, 400.0)?;
                let mut m = DWRITE_TEXT_METRICS::default();
                lay.GetMetrics(&mut m)?;
                Ok((lay, m.widthIncludingTrailingWhitespace, m.height))
            };
            let (mut lay, mut w, mut h) = make(size)?;
            // sehr kleines Fenster: Schrift verkleinern, damit die Karte nicht über den Bildschirm hinausragt
            let need = w + 1.1 * size;
            if need > avail && avail > 0.0 {
                size = (size * avail / need).max(5.0 * l.scale);
                (lay, w, h) = make(size)?;
            }
            PERF_LAYOUT.with(|c| *c.borrow_mut() = Some((t.to_string(), key, lay.clone(), size, w, h)));
            (lay, w, h)
        }
    };
    let pad = size * 0.55;
    let r = rect(x0 + inset, y0 + inset, x0 + inset + tw + 2.0 * pad, y0 + inset + th + 1.4 * pad);
    brush.SetColor(&color(0.0, 0.0, 0.0, 0.5));
    dc.FillRoundedRectangle(&rrect(r.left, r.top, r.right, r.bottom, size * 0.6), brush);
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.85));
    dc.DrawTextLayout(pt(r.left + pad, r.top + 0.7 * pad), &lay, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
    Ok(())
}

// ---------------------------------------------------------------------------
// Präsentationsmodus: Hintergrund und Hinweis
// ---------------------------------------------------------------------------

/// Grundfarbe je Hintergrund (auch Ersatz, solange das Hintergrundbild fehlt)
fn present_base(style: u8) -> D2D1_COLOR_F {
    match style {
        1 => hex(0x160e29, 1.0),
        2 => color(0.0, 0.0, 0.0, 1.0),
        _ => hex(0x1c1c1e, 1.0),
    }
}

/// Fertig gezeichneter Hintergrund (halbe Auflösung): (Zeichenfläche, Breite, Höhe, Stil, Bild)
type PresentBg = (usize, u32, u32, u8, ID2D1Bitmap1);

thread_local! {
    /// Wird nur bei neuer Größe/neuem Stil neu berechnet, jedes Bild kopiert ihn nur.
    static PRESENT_BG: RefCell<Option<PresentBg>> = const { RefCell::new(None) };
}

/// Hintergrund des Präsentationsmodus bereitstellen. Vor `BeginDraw` aufrufen (zeichnet in ein eigenes Bild).
pub unsafe fn prepare_present_bg(dc: &ID2D1DeviceContext, w: u32, h: u32, style: u8) -> Result<()> {
    let key = (dc.as_raw() as usize, w, h, style);
    if PRESENT_BG.with(|c| c.borrow().as_ref().is_some_and(|b| (b.0, b.1, b.2, b.3) == key)) {
        return Ok(());
    }
    // weiche Verläufe: halbe Auflösung reicht (wird beim Zeichnen linear hochskaliert), spart Grafikspeicher
    let (bw, bh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
        ..Default::default()
    };
    let bmp = dc.CreateBitmap(D2D_SIZE_U { width: bw, height: bh }, None, 0, &props)?;
    let old = dc.GetTarget().ok();
    dc.SetTarget(&bmp);
    dc.BeginDraw();
    dc.SetTransform(&Matrix3x2::identity());
    let painted = paint_present_bg(dc, bw as f32, bh as f32, style);
    let done = dc.EndDraw(None, None);
    // altes Ziel (Swapchain) in jedem Fall wiederherstellen
    dc.SetTarget(old.as_ref());
    painted?;
    done?;
    PRESENT_BG.with(|c| *c.borrow_mut() = Some((key.0, w, h, style, bmp)));
    Ok(())
}

/// Hintergrund malen: ruhiges Anthrazit mit leichter Vignette, SynqX-Violett mit Lichtschein oder schwarz
unsafe fn paint_present_bg(dc: &ID2D1DeviceContext, w: f32, h: f32, style: u8) -> Result<()> {
    dc.Clear(Some(&present_base(style)));
    if style == 2 {
        return Ok(());
    }
    let rt: &ID2D1RenderTarget = dc;
    let full = rect(0.0, 0.0, w, h);
    let (cx, cy) = (w / 2.0, h / 2.0);
    if style == 1 {
        // wie das Vorschaubild: sehr dunkles Violett, nach unten etwas heller
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: hex(0x120c22, 1.0) },
            D2D1_GRADIENT_STOP { position: 1.0, color: hex(0x1a1030, 1.0) },
        ];
        let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        let lin = dc.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(0.0, 0.0), endPoint: pt(0.0, h) },
            None,
            &coll,
        )?;
        dc.FillRectangle(&full, &lin);
        // weicher lila Lichtschein hinter dem Handy (Farben des App-Symbols)
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: hex(0x7a1bc4, 0.30) },
            D2D1_GRADIENT_STOP { position: 0.4, color: hex(0x3510a8, 0.16) },
            D2D1_GRADIENT_STOP { position: 1.0, color: hex(0x3510a8, 0.0) },
        ];
        let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        let r = h * 0.62;
        let glow = dc.CreateRadialGradientBrush(
            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: pt(cx, cy), gradientOriginOffset: pt(0.0, 0.0), radiusX: r * 1.1, radiusY: r },
            None,
            &coll,
        )?;
        dc.FillRectangle(&full, &glow);
    }
    // leichte Vignette: Ecken etwas dunkler
    let edge = if style == 1 { 0.28 } else { 0.32 };
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: color(0.0, 0.0, 0.0, 0.0) },
        D2D1_GRADIENT_STOP { position: 0.55, color: color(0.0, 0.0, 0.0, 0.0) },
        D2D1_GRADIENT_STOP { position: 1.0, color: color(0.0, 0.0, 0.0, edge) },
    ];
    let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
    let d = (w * w + h * h).sqrt() / 2.0;
    let vig = dc.CreateRadialGradientBrush(
        &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: pt(cx, cy), gradientOriginOffset: pt(0.0, 0.0), radiusX: d, radiusY: d },
        None,
        &coll,
    )?;
    dc.FillRectangle(&full, &vig);
    Ok(())
}

/// Hintergrund ins Fenster kopieren (Bild aus `prepare_present_bg`, sonst nur die Grundfarbe)
unsafe fn draw_present_bg(dc: &ID2D1DeviceContext, l: &Layout, style: u8) {
    dc.Clear(Some(&present_base(style)));
    let key = (dc.as_raw() as usize, l.w as u32, l.h as u32, style);
    PRESENT_BG.with(|c| {
        if let Some(b) = c.borrow().as_ref().filter(|b| (b.0, b.1, b.2, b.3) == key) {
            dc.DrawBitmap(&b.4, Some(&rect(0.0, 0.0, l.w, l.h)), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
        }
    });
}

/// Gespeicherten Hintergrund freigeben (z. B. nach Verlassen des Präsentationsmodus)
pub fn release_present_bg() {
    PRESENT_BG.with(|c| *c.borrow_mut() = None);
}

/// Dezenter Hinweis „Esc zum Beenden“ oben in der Mitte (nur kurz nach dem Einschalten)
unsafe fn draw_present_hint(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, l: &Layout, a: f32) -> Result<()> {
    let a = a.clamp(0.0, 1.0);
    let s = l.scale;
    let t = tr("Esc zum Beenden", "Press Esc to exit");
    let f = menu_font(dw, 13.0 * s, false, true)?;
    let w16: Vec<u16> = t.encode_utf16().collect();
    let lay = dw.CreateTextLayout(&w16, &f, 1000.0 * s, 40.0 * s)?;
    let mut m = DWRITE_TEXT_METRICS::default();
    lay.GetMetrics(&mut m)?;
    let (pw, ph) = (m.widthIncludingTrailingWhitespace + 32.0 * s, 30.0 * s);
    let top = 28.0 * s - (1.0 - a) * 6.0 * s;
    let r = rect(l.w / 2.0 - pw / 2.0, top, l.w / 2.0 + pw / 2.0, top + ph);
    brush.SetColor(&color(0.11, 0.11, 0.13, 0.82 * a));
    dc.FillRoundedRectangle(&rrect(r.left, r.top, r.right, r.bottom, ph / 2.0), brush);
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.14 * a));
    dc.DrawRoundedRectangle(&rrect(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5, ph / 2.0), brush, 1.0, None);
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.9 * a));
    text(dc, &f, t, r, brush);
    Ok(())
}

/// Mini-Modus: runder Knopf oben rechts (erscheint, sobald die Maus über dem Fenster ist)
unsafe fn draw_mini_exit(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, l: &Layout, st: &DrawState) {
    let a = st.bar_alpha;
    if a < 0.01 {
        return;
    }
    let (cx, cy, r) = l.mini_exit();
    let r = if st.mini_hover { r * 1.08 } else { r };
    brush.SetColor(&color(0.11, 0.11, 0.13, (if st.mini_hover { 0.85 } else { 0.62 }) * a));
    dc.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r, radiusY: r }, brush);
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.18 * a));
    dc.DrawEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r - 0.5, radiusY: r - 0.5 }, brush, 1.0, None);
    // zwei Pfeile nach außen (wie „Bild-im-Bild verlassen“)
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.92 * a));
    let k = r * 0.42;
    let w = 1.5 * l.scale;
    let h = r * 0.26;
    for sg in [-1.0f32, 1.0] {
        let (tx, ty) = (cx + sg * k, cy - sg * k);
        line(dc, brush, cx + sg * k * 0.15, cy - sg * k * 0.15, tx, ty, w);
        line(dc, brush, tx, ty, tx - sg * h, ty, w);
        line(dc, brush, tx, ty, tx, ty + sg * h, w);
    }
}

unsafe fn line(dc: &ID2D1DeviceContext, b: &ID2D1SolidColorBrush, x0: f32, y0: f32, x1: f32, y1: f32, w: f32) {
    match round_stroke(dc) {
        Some(st) => dc.DrawLine(pt(x0, y0), pt(x1, y1), b, w, &st),
        None => dc.DrawLine(pt(x0, y0), pt(x1, y1), b, w, None),
    }
}

/// Kreisbogen von `a0` bis `a1` (Grad, weniger als ein voller Kreis). Ein einziger Strich: bei
/// halbdurchsichtiger Farbe gibt es so keine dunkleren Punkte an den Nahtstellen.
#[allow(clippy::too_many_arguments)]
unsafe fn arc(dc: &ID2D1DeviceContext, b: &ID2D1SolidColorBrush, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, w: f32) {
    let at = |a: f32| pt(cx + r * a.to_radians().cos(), cy + r * a.to_radians().sin());
    let draw = || -> Result<()> {
        let geo = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = geo.Open()?;
        sink.BeginFigure(at(a0), D2D1_FIGURE_BEGIN_HOLLOW);
        // Bezierkurven zu je höchstens 90°
        let n = ((a1 - a0).abs() / 90.0).ceil().max(1.0) as i32;
        let step = (a1 - a0) / n as f32;
        let k = r * 4.0 / 3.0 * (step.to_radians() / 4.0).tan();
        for i in 0..n {
            let (p, q) = (a0 + step * i as f32, a0 + step * (i + 1) as f32);
            let ((ps, pc), (qs, qc)) = (p.to_radians().sin_cos(), q.to_radians().sin_cos());
            let (p0, p3) = (at(p), at(q));
            sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: pt(p0.X - k * ps, p0.Y + k * pc), point2: pt(p3.X + k * qs, p3.Y - k * qc), point3: p3 });
        }
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        dc.DrawGeometry(&geo, b, w, round_stroke(dc).as_ref());
        Ok(())
    };
    let _ = draw();
}

unsafe fn draw_bar(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, l: &Layout, st: &DrawState) -> Result<()> {
    let s = l.scale;
    // Beim Drehen ziehen die Ecken des Handys über die Leiste hinweg: solange zurücknehmen
    let schraeg = if l.fullscreen || l.present { 0.0 } else { (2.0 * st.angle.to_radians()).sin().abs() };
    let a = st.bar_alpha * (1.0 - 0.9 * schraeg);
    if a < 0.01 {
        return Ok(());
    }
    let c = st.fx.collapse.clamp(0.0, 1.0);
    if c > 0.001 && c < 0.999 {
        // Übergang: Kapsel schrumpft zum Griff (bzw. wächst daraus), Symbole blenden aus/ein
        let b = lerp_rect(l.bar_open, l.bar_closed, c);
        let rad = (b.right - b.left) / 2.0;
        brush.SetColor(&color(0.10, 0.10, 0.12, BAR_GLASS * a));
        dc.FillRoundedRectangle(&rrect(b.left, b.top, b.right, b.bottom, rad), brush);
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.18 * a * (1.0 - c)));
        dc.DrawRoundedRectangle(&rrect(b.left + 0.5, b.top + 0.5, b.right - 0.5, b.bottom - 0.5, rad), brush, 1.0, None);
        let ia = (1.0 - c * 1.8).max(0.0);
        if ia > 0.01 {
            push_fade(dc, ia);
            let k = 1.0 - 0.25 * c;
            dc.SetTransform(&Matrix3x2::scale_around(k, k, pt((b.left + b.right) / 2.0, (b.top + b.bottom) / 2.0)));
            let r = draw_bar_open(dc, brush, l, st, a);
            dc.SetTransform(&Matrix3x2::identity());
            dc.PopLayer();
            r?;
        }
        return Ok(());
    }
    let b = l.bar;

    if l.collapsed {
        let a = a.max(0.35 * (1.0 - schraeg));
        brush.SetColor(&color(0.10, 0.10, 0.12, BAR_GLASS * a));
        dc.FillRoundedRectangle(&rrect(b.left, b.top, b.right, b.bottom, (b.right - b.left) / 2.0), brush);
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.7 * a));
        let cx = (b.left + b.right) / 2.0;
        let cy = (b.top + b.bottom) / 2.0;
        line(dc, brush, cx + 1.5 * s, cy - 5.0 * s, cx - 1.5 * s, cy, 1.4 * s);
        line(dc, brush, cx - 1.5 * s, cy, cx + 1.5 * s, cy + 5.0 * s, 1.4 * s);
        return Ok(());
    }

    // Liquid-Glass-Kapsel: dunkles Milchglas, feine helle Kante, oben ein Lichtsaum
    let rad = (b.right - b.left) / 2.0;
    brush.SetColor(&color(0.10, 0.10, 0.12, BAR_GLASS * a));
    dc.FillRoundedRectangle(&rrect(b.left, b.top, b.right, b.bottom, rad), brush);
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.18 * a));
    dc.DrawRoundedRectangle(&rrect(b.left + 0.5, b.top + 0.5, b.right - 0.5, b.bottom - 0.5, rad), brush, 1.0, None);
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.06 * a));
    dc.DrawRoundedRectangle(&rrect(b.left + 1.5, b.top + 1.5, b.right - 1.5, b.bottom - 1.5, rad - 1.0), brush, 1.0, None);
    draw_bar_open(dc, brush, l, st, a)
}

/// Inhalt der ausgeklappten Leiste: Trennlinien, Ampel, Symbole
unsafe fn draw_bar_open(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, l: &Layout, st: &DrawState, a: f32) -> Result<()> {
    let s = l.scale;
    let b = l.bar_open;

    // Trennlinien
    if let (Some(r1), Some(r2)) = (l.button_rect_open(Button::Fullscreen), l.button_rect_open(Button::Collapse)) {
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.12 * a));
        let y = r1.bottom + 4.0 * s;
        line(dc, brush, b.left + 13.0 * s, y, b.right - 13.0 * s, y, 1.0);
        let y = r2.top - 3.0 * s;
        line(dc, brush, b.left + 13.0 * s, y, b.right - 13.0 * s, y, 1.0);
    }

    // Ampel-Knöpfe: rot = schließen, gelb = minimieren, grün = Vollbild.
    // Zeichen erscheinen, sobald die Maus über einem der drei steht.
    let tl_a = st.fx.tl.clamp(0.0, 1.0);
    for (btn, rgb) in [(Button::Close, 0xff5f57), (Button::Minimize, 0xfebc2e), (Button::Fullscreen, 0x28c840)] {
        let Some(r) = l.button_rect_open(btn) else { continue };
        let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        let pr = st.fx.press[button_index(btn)];
        let d = 6.5 * s * (1.0 - 0.14 * pr);
        brush.SetColor(&hex(rgb, a));
        dc.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: d, radiusY: d }, brush);
        brush.SetColor(&color(0.0, 0.0, 0.0, 0.18 * a));
        dc.DrawEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: d - 0.5, radiusY: d - 0.5 }, brush, 1.0, None);
        if tl_a > 0.01 {
            brush.SetColor(&color(0.0, 0.0, 0.0, 0.6 * a * tl_a));
            let k = 2.7 * s;
            let gw = 1.3 * s;
            match btn {
                Button::Close => {
                    line(dc, brush, cx - k, cy - k, cx + k, cy + k, gw);
                    line(dc, brush, cx + k, cy - k, cx - k, cy + k, gw);
                }
                Button::Minimize => line(dc, brush, cx - k * 1.2, cy, cx + k * 1.2, cy, gw),
                _ => {
                    // zwei Dreiecke nach außen (Vollbild) bzw. innen (beenden)
                    let k = 3.0 * s;
                    let inward = st.fullscreen_on;
                    for sgn in [-1.0f32, 1.0] {
                        // Spitze des Dreiecks: außen oben rechts / unten links, beim Beenden zur Mitte hin
                        let tip = if inward { 0.6 * s } else { k };
                        let (ax, ay) = (cx + sgn * tip, cy - sgn * tip);
                        let leg = if inward { -3.2 * s } else { 3.2 * s };
                        let (bx, by) = (ax - sgn * leg, ay);
                        let (ex, ey) = (ax, ay + sgn * leg);
                        line(dc, brush, ax, ay, bx, by, gw);
                        line(dc, brush, ax, ay, ex, ey, gw);
                        line(dc, brush, bx, by, ex, ey, gw);
                    }
                }
            }
        }
    }

    let w = 1.5 * s;
    for btn in BUTTONS {
        if matches!(btn, Button::Close | Button::Minimize | Button::Fullscreen) {
            continue;
        }
        let Some(r) = l.button_rect_open(btn) else { continue };
        let cx = (r.left + r.right) / 2.0;
        let cy = (r.top + r.bottom) / 2.0;
        let u = 7.5 * s;
        let bi = button_index(btn);
        let hv = st.fx.hover[bi].clamp(0.0, 1.0);
        let pr = st.fx.press[bi];
        if hv > 0.01 {
            // Hover: runder Hintergrund wächst weich auf
            brush.SetColor(&color(1.0, 1.0, 1.0, (0.14 + 0.08 * pr.clamp(0.0, 1.0)) * a * hv));
            let hr = 15.0 * s * (0.7 + 0.3 * hv) * (1.0 - 0.06 * pr);
            dc.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: hr, radiusY: hr }, brush);
        }
        // Drücken: Symbol federt kurz kleiner
        let ks = 1.0 - 0.14 * pr;
        dc.SetTransform(&Matrix3x2::scale_around(ks, ks, pt(cx, cy)));
        let off = btn == Button::Rotate && !st.can_rotate;
        let ia = if off { 0.3 } else { 0.82 + 0.18 * hv } * a;
        brush.SetColor(&color(1.0, 1.0, 1.0, ia));
        match btn {
            Button::Minimize | Button::Close | Button::Fullscreen => {}
            Button::Pause => {
                // Pause ⇄ Play: überblenden und dabei leicht skalieren
                let p = st.fx.pause.clamp(0.0, 1.0);
                if p > 0.01 {
                    let k = u * 0.75 * (0.6 + 0.4 * p);
                    brush.SetColor(&color(1.0, 1.0, 1.0, ia * p));
                    let geo = dc.GetFactory()?.CreatePathGeometry()?;
                    let sink = geo.Open()?;
                    sink.BeginFigure(pt(cx - k * 0.55, cy - k), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(pt(cx + k, cy));
                    sink.AddLine(pt(cx - k * 0.55, cy + k));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    dc.FillGeometry(&geo, brush, None);
                }
                if p < 0.99 {
                    let q = 1.0 - p;
                    let bw = u * 0.32;
                    let hh = u * 0.75 * (0.6 + 0.4 * q);
                    brush.SetColor(&color(1.0, 1.0, 1.0, ia * q));
                    for x in [cx - u * 0.38, cx + u * 0.38] {
                        dc.FillRoundedRectangle(&rrect(x - bw / 2.0, cy - hh, x + bw / 2.0, cy + hh, bw * 0.35), brush);
                    }
                }
            }
            Button::Volume => {
                let x = cx - u * 0.42;
                // Lautsprecher
                line(dc, brush, x - u * 0.45, cy - u * 0.3, x - u * 0.45, cy + u * 0.3, w);
                line(dc, brush, x - u * 0.45, cy - u * 0.3, x - u * 0.1, cy - u * 0.3, w);
                line(dc, brush, x - u * 0.45, cy + u * 0.3, x - u * 0.1, cy + u * 0.3, w);
                line(dc, brush, x - u * 0.1, cy - u * 0.3, x + u * 0.35, cy - u * 0.75, w);
                line(dc, brush, x - u * 0.1, cy + u * 0.3, x + u * 0.35, cy + u * 0.75, w);
                line(dc, brush, x + u * 0.35, cy - u * 0.75, x + u * 0.35, cy + u * 0.75, w);
                if st.muted || st.volume <= 0.0 {
                    let k = u * 0.3;
                    let (mx, my) = (x + u * 1.05, cy);
                    line(dc, brush, mx - k, my - k, mx + k, my + k, w);
                    line(dc, brush, mx + k, my - k, mx - k, my + k, w);
                } else {
                    if st.volume > 0.05 {
                        arc(dc, brush, x + u * 0.35, cy, u * 0.45, -45.0, 45.0, w);
                    }
                    if st.volume > 0.5 {
                        arc(dc, brush, x + u * 0.35, cy, u * 0.85, -45.0, 45.0, w);
                    }
                }
                // Pegel als feiner Balken unten
                let bw = 18.0 * s;
                let by = r.bottom - 5.0 * s;
                brush.SetColor(&color(1.0, 1.0, 1.0, 0.18 * a));
                line(dc, brush, cx - bw / 2.0, by, cx + bw / 2.0, by, 2.0 * s);
                brush.SetColor(&color(1.0, 1.0, 1.0, ia));
                line(dc, brush, cx - bw / 2.0, by, cx - bw / 2.0 + bw * st.fx.volume.clamp(0.0, 1.0), by, 2.0 * s);
            }
            Button::Settings => {
                // Drei Schieberegler
                let k = u * 0.95;
                let r = u * 0.26;
                for (dy, kx) in [(-0.62f32, 0.35f32), (0.0, -0.4), (0.62, 0.1)] {
                    let y = cy + dy * u;
                    let x = cx + kx * u;
                    line(dc, brush, cx - k, y, x - r, y, w);
                    line(dc, brush, x + r, y, cx + k, y, w);
                    dc.DrawEllipse(&D2D1_ELLIPSE { point: pt(x, y), radiusX: r, radiusY: r }, brush, w, None);
                }
            }
            Button::Rotate => {
                // Handy mit Pfeil darum (Drehen)
                let (px, py) = (cx - u * 0.22, cy + u * 0.16);
                let (hw, hh) = (u * 0.46, u * 0.78);
                dc.DrawRoundedRectangle(&rrect(px - hw, py - hh, px + hw, py + hh, u * 0.2), brush, w, None);
                let (ax, ay, r) = (cx + u * 0.12, cy - u * 0.12, u * 0.86);
                arc(dc, brush, ax, ay, r, -75.0, 5.0, w);
                let (ex, ey) = (ax + r, ay + r * 0.09);
                line(dc, brush, ex, ey, ex - u * 0.3, ey - u * 0.27, w);
                line(dc, brush, ex, ey, ex + u * 0.27, ey - u * 0.3, w);
            }
            Button::Disconnect => {
                arc(dc, brush, cx, cy + u * 0.1, u * 0.8, -55.0, 235.0, w);
                line(dc, brush, cx, cy - u * 0.95, cx, cy - u * 0.05, w);
            }
            Button::Mini => {
                // Bild-im-Bild: großer Rahmen, kleines gefülltes Fenster unten rechts
                let (hw, hh) = (u * 0.95, u * 0.72);
                dc.DrawRoundedRectangle(&rrect(cx - hw, cy - hh, cx + hw, cy + hh, u * 0.22), brush, w, None);
                dc.FillRoundedRectangle(&rrect(cx + hw * 0.05, cy + hh * 0.05, cx + hw - u * 0.22, cy + hh - u * 0.2, u * 0.12), brush);
            }
            Button::Collapse => {
                let k = u * 0.5;
                line(dc, brush, cx - k * 0.5, cy - k, cx + k * 0.5, cy, w);
                line(dc, brush, cx + k * 0.5, cy, cx - k * 0.5, cy + k, w);
            }
        }
        dc.SetTransform(&Matrix3x2::identity());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Einstellungsmenü (liegt als Glas-Karte über dem Handy-Bildschirm)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuHit {
    Close,
    Name,
    /// Auswahl: (Zeile, Option)
    Choice(u8, u8),
    /// Gehäusefarbe (Index in der Farbliste des Modells)
    Color(u8),
    /// Schalter (Zeile aus MENU_ROWS mit zwei Optionen)
    Toggle(u8),
    Forget,
    PairAndroid,
    /// Kabel ohne Hotspot ein- oder ausschalten
    CableHelper,
    OpenFile,
    /// Fenstergröße zurücksetzen
    ResetSize,
    /// Handy so groß wie möglich (an den Bildschirm anpassen)
    FitScreen,
    /// Unterseite öffnen (Seitennummer wie `MenuState::page`) / zurück zur Übersicht
    Page(u8),
    Back,
    /// Tastenkürzel für den Mini-Modus neu festlegen (nächste Taste wird übernommen)
    MiniKey,
    /// Präsentationsmodus starten / beenden
    PresentStart,
    /// Tastenkürzel für den Präsentationsmodus neu festlegen
    PresentKey,
    /// Einrichtungshilfe (Erststart-Assistent) öffnen
    Setup,
    /// Fehlerbericht (ZIP mit Protokollen) erstellen
    Report,
    /// Einrichtungshilfe: zurück / weiter / Knopf im Schritt (z. B. Einstellungen öffnen)
    SetupBack,
    SetupNext,
    SetupAction,
}

/// Anzahl der Zeilen mit Auswahlknöpfen (die ersten 9 kommen aus `Settings::menu_choices`)
pub const MENU_N: usize = 13;

/// Zeilen mit Auswahlknöpfen (Deutsch / Englisch)
const MENU_ROWS_DE: [(&str, &[&str]); MENU_N] = [
    ("Auflösung", &["Auto", "1080p", "1440p"]),
    ("Bildrate (max.)", &["60", "120"]),
    ("Glättung gegen WLAN-Ruckler", &["Aus", "Auto", "Stark"]),
    ("Drehrichtung", &["Automatisch", "Links", "Rechts"]),
    ("Fotos & Videos", &["Hochkant lassen", "Passend drehen"]),
    ("PIN beim ersten Verbinden", &["An", "Aus"]),
    ("Nach Updates suchen", &["Automatisch", "Aus"]),
    ("Videoformat", &["H.264", "H.265 (schärfer)"]),
    ("Sprache", &["Automatisch", "Deutsch", "English"]),
    ("Hintergrund der Präsentation", &["Dunkel", "SynqX", "Schwarz"]),
    ("Leistungsanzeige", &["Aus", "An"]),
    ("Immer im Vordergrund", &["Aus", "An"]),
    ("Kräftige Farben", &["Aus", "An"]),
];
const MENU_ROWS_EN: [(&str, &[&str]); MENU_N] = [
    ("Resolution", &["Auto", "1080p", "1440p"]),
    ("Frame rate (max.)", &["60", "120"]),
    ("Smoothing for Wi-Fi stutter", &["Off", "Auto", "Strong"]),
    ("Rotation direction", &["Automatic", "Left", "Right"]),
    ("Photos & videos", &["Keep upright", "Rotate to fit"]),
    ("PIN on first connection", &["On", "Off"]),
    ("Check for updates", &["Automatic", "Off"]),
    ("Video format", &["H.264", "H.265 (sharper)"]),
    ("Language", &["Automatic", "Deutsch", "English"]),
    ("Presentation background", &["Dark", "SynqX", "Black"]),
    ("Performance overlay", &["Off", "On"]),
    ("Always on top", &["Off", "On"]),
    ("Vivid colors", &["Off", "On"]),
];

pub fn menu_rows() -> &'static [(&'static str, &'static [&'static str]); MENU_N] {
    if english() {
        &MENU_ROWS_EN
    } else {
        &MENU_ROWS_DE
    }
}

/// Beschriftung der Android-Zeile im Menü
fn pair_label(paused: bool) -> &'static str {
    if paused {
        tr("Android wieder verbinden", "Reconnect Android")
    } else {
        tr("Android kabellos koppeln …", "Pair Android wirelessly …")
    }
}

#[derive(Clone)]
pub struct MenuState {
    pub name: String,
    pub editing: bool,
    /// gewählte Option je Zeile (255 = keine)
    pub chosen: [u8; MENU_N],
    pub note: String,
    pub hovered: Option<MenuHit>,
    /// `hovered` wurde mit der Tastatur gewählt (Rahmen zeigen, Pfeiltasten blättern im Menü)
    pub focus: bool,
    /// 0 = Übersicht, 1 = Tastenkürzel, 2 = Einrichtungshilfe, 3..7 = Unterseiten (`PAGE_*`)
    pub page: u8,
    /// vorherige Seite (für den Übergang)
    pub from: u8,
    /// Tastenkürzel des Mini-Modus (Anzeige, z. B. „Strg + M“)
    pub mini_key: String,
    /// wartet auf ein neues Tastenkürzel (für den Mini-Modus bzw. mit `capture_present` für die Präsentation)
    pub capture: bool,
    /// Tastenkürzel des Präsentationsmodus (Anzeige, z. B. „Strg + P“)
    pub present_key: String,
    /// das Kürzel, auf das gewartet wird, ist das des Präsentationsmodus
    pub capture_present: bool,
    /// Einrichtungshilfe: aktueller Schritt (0..SETUP_STEPS)
    pub step: u8,
    /// Einrichtungshilfe: Prüfergebnisse (None = unbekannt / wird noch geprüft)
    /// Netzwerk privat, Firewall-Freigabe vorhanden
    pub net_ok: Option<bool>,
    pub net_name: String,
    pub fw_ok: Option<bool>,
    /// Name, unter dem der PC am iPhone erscheint
    pub airplay_name: String,
    /// Android wurde getrennt: Die Koppeln-Zeile heißt dann „Android wieder verbinden“
    pub android_paused: bool,
    /// Kabel ohne Hotspot: aus, an oder wird gerade umgestellt
    pub cable: Switch,
}

/// Schritte der Einrichtungshilfe
pub const SETUP_STEPS: u8 = 3;

/// Seiten des Menüs. 0 ist die Übersicht, jede Unterseite passt in lesbarer Größe auf den Handy-Bildschirm.
pub const PAGE_KEYS: u8 = 1;
pub const PAGE_SETUP: u8 = 2;
pub const PAGE_PICTURE: u8 = 3;
pub const PAGE_WINDOW: u8 = 4;
pub const PAGE_GENERAL: u8 = 5;
pub const PAGE_CONNECT: u8 = 6;
pub const PAGE_HELP: u8 = 7;

fn page_title(page: u8) -> &'static str {
    match page {
        PAGE_KEYS => tr("Tastenkürzel", "Shortcuts"),
        PAGE_SETUP => tr("Einrichtung", "Setup"),
        PAGE_PICTURE => tr("Bild", "Picture"),
        PAGE_WINDOW => tr("Fenster & Modi", "Window & modes"),
        PAGE_GENERAL => tr("Allgemein", "General"),
        PAGE_CONNECT => tr("Verbindung", "Connection"),
        PAGE_HELP => tr("Hilfe", "Help"),
        _ => tr("Einstellungen", "Settings"),
    }
}

/// Bausteine des Menüs (Höhe in DIP). Aufbau wie die iOS-Einstellungen:
/// Abschnitts-Überschrift, darunter eine abgerundete Karte mit Zeilen.
#[derive(Clone, Copy, PartialEq)]
enum Block {
    /// Überschrift (Deutsch, Englisch); beginnt eine neue Karte
    Header(&'static str, &'static str),
    /// Abstand ohne Überschrift; beginnt eine neue Karte
    Gap,
    Name,
    Colors,
    /// Zeile mit Symbol und Pfeil zu einer Unterseite
    Nav(u8),
    /// Segment-Auswahl (Zeile aus MENU_ROWS)
    Seg(u8),
    /// Schalter (Zeile aus MENU_ROWS)
    Toggle(u8),
    /// Aktion als farbiger Text
    Action(MenuHit),
    /// Änderbares Tastenkürzel (`MiniKey` oder `PresentKey`)
    KeyRow(MenuHit),
    /// Zeile der Tastenkürzel-Liste (Index in `shortcuts`)
    Key(u8),
}

impl Block {
    fn height(self) -> f32 {
        match self {
            Block::Header(..) => 32.0,
            Block::Gap => 16.0,
            Block::Nav(_) => 48.0,
            Block::Colors => 78.0,
            Block::Seg(_) => 72.0,
            Block::Key(_) => 36.0,
            _ => 44.0,
        }
    }

    /// Beginnt dieser Baustein eine neue Karte?
    fn is_break(self) -> bool {
        matches!(self, Block::Header(..) | Block::Gap)
    }
}

/// Höhe einer Spalte; ein Abstand ganz oben entfällt
fn col_height(bs: &[Block]) -> f32 {
    bs.iter().enumerate().filter(|(i, b)| *i > 0 || **b != Block::Gap).map(|(_, b)| b.height()).sum()
}

/// Inhalt der Seiten
fn page_blocks(page: u8) -> &'static [Block] {
    use Block::*;
    match page {
        PAGE_KEYS => &[
            Header("Wiedergabe", "Playback"),
            Key(0),
            Key(1),
            Key(2),
            Header("Größe", "Size"),
            Key(3),
            Key(4),
            Key(5),
            Key(6),
            Header("Ansicht", "View"),
            Key(7),
            Key(8),
            Key(9),
            Key(10),
            Key(11),
            Key(12),
            Key(13),
        ],
        PAGE_PICTURE => &[
            Header("Qualität", "Quality"),
            Seg(0),
            Seg(1),
            Seg(7),
            Header("Wiedergabe", "Playback"),
            Seg(2),
            Toggle(12),
            Toggle(10),
        ],
        PAGE_WINDOW => &[
            Header("Fenster", "Window"),
            Action(MenuHit::FitScreen),
            Action(MenuHit::ResetSize),
            Toggle(11),
            KeyRow(MenuHit::MiniKey),
            Header("Präsentation", "Presentation"),
            Action(MenuHit::PresentStart),
            KeyRow(MenuHit::PresentKey),
            Seg(9),
        ],
        PAGE_GENERAL => &[Header("Drehen", "Rotation"), Seg(3), Toggle(4), Header("App", "App"), Seg(8), Toggle(6)],
        PAGE_CONNECT => &[
            Header("iPhone und iPad", "iPhone and iPad"),
            Toggle(5),
            Action(MenuHit::Forget),
            Action(MenuHit::CableHelper),
            Header("Android", "Android"),
            Action(MenuHit::PairAndroid),
        ],
        PAGE_HELP => &[
            Header("Einrichtung", "Setup"),
            Action(MenuHit::Setup),
            Header("Fehlersuche", "Troubleshooting"),
            Action(MenuHit::Report),
            Action(MenuHit::OpenFile),
        ],
        _ => &[
            Name,
            Colors,
            Gap,
            Nav(PAGE_PICTURE),
            Nav(PAGE_WINDOW),
            Nav(PAGE_GENERAL),
            Nav(PAGE_CONNECT),
            Gap,
            Nav(PAGE_KEYS),
            Nav(PAGE_HELP),
        ],
    }
}

/// Hinweis unten auf der Seite, solange dort keine Rückmeldung steht
fn page_hint(page: u8) -> String {
    match page {
        0 => format!("SynqX {}", env!("CARGO_PKG_VERSION")),
        PAGE_PICTURE => tr("Änderungen an der Qualität trennen kurz die Verbindung", "Quality changes briefly end the connection").into(),
        PAGE_CONNECT => tr("Android per Kabel: einfach anstecken", "Android by cable: just plug it in").into(),
        PAGE_WINDOW => tr("Kürzel anklicken, um es zu ändern", "Click a shortcut to change it").into(),
        _ => String::new(),
    }
}

#[allow(non_snake_case)]
fn NO_MODEL_TEXT() -> &'static str {
    tr("Passend zum Gerät, sobald es verbunden ist", "Matches your device once it is connected")
}

/// Text eines Schalters und ob er bei Option 0 „an“ ist
pub fn toggle_info(row: u8) -> (&'static str, bool) {
    match row {
        4 => (tr("Fotos & Videos passend drehen", "Rotate photos & videos to fit"), false),
        5 => (tr("PIN beim ersten Verbinden", "PIN on first connection"), true),
        10 => (tr("Leistungsanzeige", "Performance overlay"), false),
        11 => (tr("Immer im Vordergrund", "Always on top"), false),
        12 => (tr("Kräftige Farben", "Vivid colors"), false),
        _ => (tr("Nach Updates suchen", "Check for updates"), true),
    }
}

const MENU_PAD: f32 = 18.0;
const MENU_HEAD: f32 = 44.0;
/// Platz unten für Rückmeldungen und Hinweise
const MENU_FOOT: f32 = 24.0;
const COL_W: f32 = 304.0;
const ROW_IN: f32 = 14.0; // Innenabstand links/rechts in den Karten
/// Platz für die Taste rechts in einer Zeile
const KEY_W: f32 = 160.0;

struct MenuGeo {
    panel: D2D_RECT_F,
    u: f32,
    /// kleine graue Texte (Abschnitts-Überschriften)
    headers: Vec<(&'static str, D2D_RECT_F)>,
    /// Zeilentexte (weiß)
    rows: Vec<(&'static str, D2D_RECT_F)>,
    /// Karten und Trennlinien (y, links, rechts)
    cards: Vec<D2D_RECT_F>,
    seps: Vec<(f32, f32, f32)>,
    /// Hintergrund der Segment-Auswahl (Zeile, Rechteck)
    tracks: Vec<(u8, D2D_RECT_F)>,
    hits: Vec<(MenuHit, D2D_RECT_F)>,
    /// Liste der Tastenkürzel (Index in `shortcuts`, Rechteck rechts in der Zeile)
    keys: Vec<(u8, D2D_RECT_F)>,
    /// Zeile für Rückmeldungen und Hinweise ganz unten
    foot: D2D_RECT_F,
    /// Fließtext mit Zeilenumbruch (Einrichtungshilfe): Text, Rechteck, Farbe (0 = grau, 1 = grün, 2 = orange)
    paras: Vec<(String, D2D_RECT_F, u8)>,
    page: u8,
}

impl MenuGeo {
    fn new(panel: D2D_RECT_F, u: f32, page: u8) -> Self {
        MenuGeo { panel, u, headers: vec![], rows: vec![], cards: vec![], seps: vec![], tracks: vec![], hits: vec![], keys: vec![], foot: rect(panel.left, panel.bottom, panel.right, panel.bottom), paras: vec![], page }
    }
}

/// Tastenkürzel: (was es macht, Taste). `mini`/`present` = gewählte Kürzel für Mini- und Präsentationsmodus.
/// Die Reihenfolge gehört zu den Abschnitten in `page_blocks(PAGE_KEYS)`.
pub fn shortcuts(mini: &str, present: &str) -> Vec<(&'static str, String)> {
    let v: [(&'static str, &str); KEYS_N] = [
        (tr("Pause / Fortsetzen", "Pause / resume"), tr("Leertaste", "Space")),
        (tr("Lautstärke", "Volume"), "↑ ↓"),
        (tr("Ton an / aus", "Mute / unmute"), "M"),
        (tr("Größer / kleiner", "Bigger / smaller"), tr("Strg + Mausrad", "Ctrl + Wheel")),
        (tr("An Bildschirm anpassen", "Fit to screen"), tr("Strg + F", "Ctrl + F")),
        (tr("Größe zurücksetzen", "Reset size"), tr("Strg + 0", "Ctrl + 0")),
        (tr("Vollbild", "Full screen"), tr("F11 · Doppelklick", "F11 · Double-click")),
        (tr("Mini-Modus", "Mini mode"), mini),
        (tr("Mini-Modus verlassen", "Exit mini mode"), tr("Doppelklick", "Double-click")),
        (tr("Präsentationsmodus", "Presentation mode"), present),
        (tr("Leistungsanzeige", "Performance overlay"), tr("Strg + I", "Ctrl + I")),
        (tr("Immer im Vordergrund", "Always on top"), tr("Strg + T", "Ctrl + T")),
        (tr("Einstellungen", "Settings"), tr("Strg + ,", "Ctrl + ,")),
        (tr("Modus oder Menü verlassen", "Exit mode or menu"), "Esc"),
    ];
    v.into_iter().map(|(a, b)| (a, b.to_string())).collect()
}

/// Anzahl der Tastenkürzel in der Liste
const KEYS_N: usize = 14;

impl Layout {
    fn menu_area(&self) -> D2D_RECT_F {
        if self.fullscreen || self.mini {
            rect(0.0, 0.0, self.w, self.h)
        } else {
            let p = self.phone_box();
            let i = self.phone_w * 0.07;
            rect(p.left + i, p.top + i, p.right - i, p.bottom - i)
        }
    }

    /// Einrichtungshilfe (Erststart): ein Schritt je Seite, unten Zurück / Weiter
    fn setup_geo(&self) -> MenuGeo {
        let area = self.menu_area();
        let (aw, ah) = (area.right - area.left, area.bottom - area.top);
        let (w, h) = (MENU_PAD * 2.0 + COL_W, MENU_PAD * 2.0 + MENU_HEAD + 330.0);
        let u = self.scale.min(aw / w).min(ah / h).max(0.3);
        let (cx, cy) = ((area.left + area.right) / 2.0, (area.top + area.bottom) / 2.0);
        let panel = rect(cx - w * u / 2.0, cy - h * u / 2.0, cx + w * u / 2.0, cy + h * u / 2.0);
        let pad = MENU_PAD * u;
        let mut g = MenuGeo::new(panel, u, PAGE_SETUP);
        let cb = 28.0 * u;
        let head_cy = panel.top + pad + 16.0 * u;
        g.hits.push((MenuHit::Close, rect(panel.right - pad - cb, head_cy - cb / 2.0, panel.right - pad, head_cy + cb / 2.0)));
        let (l, r) = (panel.left + pad, panel.right - pad);
        let top = panel.top + pad + MENU_HEAD * u;
        // Schritt-Karte: Nummer + Überschrift, Text, Status, Knopf
        let card_b = top + 252.0 * u;
        g.cards.push(rect(l, top, r, card_b));
        let (cl, cr) = (l + ROW_IN * u, r - ROW_IN * u);
        g.rows.push(("", rect(cl, top + 10.0 * u, cr, top + 40.0 * u)));
        g.paras.push((String::new(), rect(cl, top + 46.0 * u, cr, top + 150.0 * u), 0));
        g.paras.push((String::new(), rect(l + 8.0 * u, top + 150.0 * u, r - 8.0 * u, top + 196.0 * u), 0));
        if self.menu_step < 2 {
            g.hits.push((MenuHit::SetupAction, rect(l, top + 204.0 * u, r, card_b)));
        }
        // Fortschritt (Punkte) und Knöpfe unten
        let by = card_b + 22.0 * u;
        g.tracks.push((255, rect(cx - 30.0 * u, by - 4.0 * u, cx + 30.0 * u, by + 4.0 * u)));
        let bt = by + 20.0 * u;
        let bh = 38.0 * u;
        if self.menu_step > 0 {
            g.hits.push((MenuHit::SetupBack, rect(l, bt, l + 110.0 * u, bt + bh)));
        }
        g.hits.push((MenuHit::SetupNext, rect(r - 150.0 * u, bt, r, bt + bh)));
        g
    }

    /// Größe einer Seite in DIP bei einer oder zwei Spalten, und wo die zweite Spalte beginnt.
    /// Zwei Spalten werden an der Karte geteilt, bei der beide am ausgeglichensten sind.
    fn page_size(page: u8, two: bool) -> ((f32, f32), usize) {
        let bs = page_blocks(page);
        let extra = MENU_PAD * 2.0 + MENU_HEAD + MENU_FOOT;
        if !two {
            return ((MENU_PAD * 2.0 + COL_W, extra + col_height(bs)), bs.len());
        }
        let higher = |i: usize| col_height(&bs[..i]).max(col_height(&bs[i..]));
        let split = (1..bs.len()).filter(|&i| bs[i].is_break()).min_by(|&a, &b| higher(a).total_cmp(&higher(b))).unwrap_or(bs.len());
        ((MENU_PAD * 3.0 + COL_W * 2.0, extra + higher(split)), split)
    }

    fn menu_geo(&self) -> MenuGeo {
        self.page_geo(self.menu_page)
    }

    fn page_geo(&self, page: u8) -> MenuGeo {
        if page == PAGE_SETUP {
            return self.setup_geo();
        }
        let area = self.menu_area();
        let (aw, ah) = (area.right - area.left, area.bottom - area.top);
        // Der Maßstab gilt für alle Seiten gemeinsam: Beim Blättern bleiben Schrift, Breite und Oberkante der
        // Karte (und damit der Zurück-Pfeil) stehen, nur die Höhe folgt dem Inhalt.
        let common = |two: bool| {
            let all = [0, PAGE_KEYS, PAGE_PICTURE, PAGE_WINDOW, PAGE_GENERAL, PAGE_CONNECT, PAGE_HELP];
            all.iter().map(|&p| Self::page_size(p, two).0).map(|(w, h)| self.scale.min(aw / w).min(ah / h)).fold(f32::MAX, f32::min).max(0.3)
        };
        // eine Spalte (hochkant) oder zwei Spalten (quer): was größer dargestellt werden kann
        let (one, two) = (common(false), common(true));
        let wide = two > one * 1.05;
        let u = if wide { two } else { one };
        let ((w, h), split) = Self::page_size(page, wide);
        let (cx, cy) = ((area.left + area.right) / 2.0, (area.top + area.bottom) / 2.0);
        let top = (cy - Self::page_size(0, wide).0 .1 * u / 2.0).min(area.bottom - h * u).max(area.top);
        let panel = rect(cx - w * u / 2.0, top, cx + w * u / 2.0, top + h * u);

        let pad = MENU_PAD * u;
        let mut g = MenuGeo::new(panel, u, page);
        g.foot = rect(panel.left + pad, panel.bottom - (MENU_FOOT + 9.0) * u, panel.right - pad, panel.bottom - 9.0 * u);
        let cb = 28.0 * u;
        let head_cy = panel.top + pad + 14.0 * u;
        g.hits.push((MenuHit::Close, rect(panel.right - pad - cb, head_cy - cb / 2.0, panel.right - pad, head_cy + cb / 2.0)));
        if page != 0 {
            g.hits.push((MenuHit::Back, rect(panel.left + pad - 4.0 * u, head_cy - 16.0 * u, panel.right - pad - cb - 8.0 * u, head_cy + 16.0 * u)));
        }
        let (c1, c2) = page_blocks(page).split_at(split);
        for (ci, col) in [c1, c2].into_iter().enumerate() {
            let l = panel.left + pad + ci as f32 * (COL_W * u + pad);
            let r = l + COL_W * u;
            let (cl, cr) = (l + ROW_IN * u, r - ROW_IN * u);
            let mut y = panel.top + pad + MENU_HEAD * u;
            let mut card: Option<f32> = None;
            for (bi, b) in col.iter().enumerate() {
                if bi == 0 && *b == Block::Gap {
                    continue;
                }
                let bh = b.height() * u;
                match (b.is_break(), card) {
                    (false, None) => card = Some(y),
                    (false, Some(_)) => {
                        // Trennlinie beginnt beim Text, also hinter dem Symbol
                        let x = if matches!(b, Block::Nav(_)) { cl + 40.0 * u } else { cl };
                        g.seps.push((y, x, r));
                    }
                    (true, Some(top)) => {
                        g.cards.push(rect(l, top, r, y));
                        card = None;
                    }
                    _ => {}
                }
                let row = rect(l, y, r, y + bh);
                let label = rect(cl, y, cr, y + bh);
                match *b {
                    Block::Header(de, en) => g.headers.push((tr(de, en), rect(cl, y + 9.0 * u, cr, y + 27.0 * u))),
                    Block::Gap => {}
                    Block::Name => {
                        g.rows.push((tr("Name", "Name"), label));
                        g.hits.push((MenuHit::Name, row));
                    }
                    Block::Colors => {
                        g.rows.push((tr("Gehäusefarbe", "Case color"), rect(cl, y + 6.0 * u, cr, y + 32.0 * u)));
                        match self.shape.model {
                            Some(m) => {
                                let d = 26.0 * u;
                                let n = m.farben.len().max(1) as f32;
                                let gap = ((cr - cl - n * d) / (n - 1.0).max(1.0)).min(12.0 * u);
                                for j in 0..m.farben.len() {
                                    let x = cl + j as f32 * (d + gap);
                                    g.hits.push((MenuHit::Color(j as u8), rect(x, y + 40.0 * u, x + d, y + 40.0 * u + d)));
                                }
                            }
                            None => g.headers.push((NO_MODEL_TEXT(), rect(cl, y + 36.0 * u, cr, y + 62.0 * u))),
                        }
                    }
                    Block::Nav(p) => {
                        g.rows.push((page_title(p), rect(cl + 40.0 * u, y, cr, y + bh)));
                        g.hits.push((MenuHit::Page(p), row));
                    }
                    Block::Seg(i) => {
                        let (name, opts) = menu_rows()[i as usize];
                        g.rows.push((name, rect(cl, y + 8.0 * u, cr, y + 30.0 * u)));
                        let track = rect(cl, y + 34.0 * u, cr, y + 62.0 * u);
                        g.tracks.push((i, track));
                        let n = opts.len() as f32;
                        let inset = 2.0 * u;
                        let bw = (track.right - track.left - 2.0 * inset) / n;
                        for j in 0..opts.len() {
                            let x = track.left + inset + j as f32 * bw;
                            g.hits.push((MenuHit::Choice(i, j as u8), rect(x, track.top + inset, x + bw, track.bottom - inset)));
                        }
                    }
                    Block::Toggle(i) => {
                        g.rows.push((toggle_info(i).0, rect(cl, y, cr - 56.0 * u, y + bh)));
                        g.hits.push((MenuHit::Toggle(i), row));
                    }
                    Block::KeyRow(hit) => {
                        let t = if hit == MenuHit::MiniKey { tr("Mini-Modus", "Mini mode") } else { tr("Tastenkürzel", "Shortcut") };
                        g.rows.push((t, label));
                        g.hits.push((hit, row));
                    }
                    Block::Action(hit) => g.hits.push((hit, row)),
                    Block::Key(i) => {
                        // Beschriftungen kommen aus `shortcuts`; die Tasten hängen von den Einstellungen ab
                        g.keys.push((i, label));
                    }
                }
                y += bh;
            }
            if let Some(top) = card {
                g.cards.push(rect(l, top, r, y));
            }
        }
        g
    }

    /// Rechteck des Menüs und Maßstab (Pixel pro DIP)
    pub fn menu_panel(&self) -> (D2D_RECT_F, f32) {
        let g = self.menu_geo();
        (g.panel, g.u)
    }

    pub fn menu_items(&self) -> Vec<(MenuHit, D2D_RECT_F)> {
        self.menu_geo().hits
    }

    pub fn menu_at(&self, x: f32, y: f32) -> Option<MenuHit> {
        self.menu_items().into_iter().find(|(_, r)| inside(r, x, y)).map(|(h, _)| h)
    }

    /// Haltepunkte für die Tastatur von oben nach unten: jede Auswahl zählt einmal (bei der gewählten Option),
    /// Zurück und Schließen kommen zuletzt
    fn menu_stops(&self, chosen: &[u8; MENU_N]) -> Vec<MenuHit> {
        let color = self.shape.model.and_then(|m| m.farben.iter().position(|f| self.shape.color.is_some_and(|c| c == *f))).unwrap_or(0) as u8;
        let mut stops: Vec<MenuHit> = self
            .menu_items()
            .into_iter()
            .map(|(h, _)| h)
            .filter(|h| match *h {
                MenuHit::Choice(row, opt) => opt == if chosen[row as usize] == 255 { 0 } else { chosen[row as usize] },
                MenuHit::Color(c) => c == color,
                _ => true,
            })
            .collect();
        stops.sort_by_key(|h| match h {
            MenuHit::SetupNext => 1,
            MenuHit::SetupBack => 2,
            MenuHit::Back => 3,
            MenuHit::Close => 4,
            _ => 0,
        });
        stops
    }

    /// Tab, Pfeil hoch/runter: nächster bzw. voriger Haltepunkt (am Ende wieder von vorn)
    pub fn menu_step_focus(&self, now: Option<MenuHit>, chosen: &[u8; MENU_N], back: bool) -> Option<MenuHit> {
        let stops = self.menu_stops(chosen);
        // die Maus kann auf einer nicht gewählten Option stehen: dann zählt deren Zeile
        let same = |a: MenuHit, b: MenuHit| match (a, b) {
            (MenuHit::Choice(x, _), MenuHit::Choice(y, _)) => x == y,
            (MenuHit::Color(_), MenuHit::Color(_)) => true,
            _ => a == b,
        };
        let n = stops.len();
        match now.and_then(|h| stops.iter().position(|s| same(*s, h))) {
            Some(i) => stops.get(if back { (i + n - 1) % n } else { (i + 1) % n }).copied(),
            None if back => stops.last().copied(),
            None => stops.first().copied(),
        }
    }

    /// Pfeil links/rechts: Nachbar in derselben Auswahl (None = am Rand oder keine Auswahl)
    pub fn menu_side(&self, now: MenuHit, right: bool) -> Option<MenuHit> {
        let step = |i: u8| if right { i.checked_add(1) } else { i.checked_sub(1) };
        let next = match now {
            MenuHit::Choice(row, opt) => MenuHit::Choice(row, step(opt)?),
            MenuHit::Color(c) => MenuHit::Color(step(c)?),
            _ => return None,
        };
        self.menu_items().iter().any(|(h, _)| *h == next).then_some(next)
    }
}

thread_local! {
    static MENU_FONTS: RefCell<Vec<(i32, bool, IDWriteTextFormat)>> = const { RefCell::new(Vec::new()) };
}

/// Notch: oben bündig mit kleinen nach außen gewölbten Übergängen, unten abgerundet
unsafe fn draw_notch(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, cx: f32, top: f32, w: f32, h: f32) -> Result<()> {
    let geo = dc.GetFactory()?.CreatePathGeometry()?;
    let sink = geo.Open()?;
    let (x0, x1) = (cx - w / 2.0, cx + w / 2.0);
    let r = h * 0.66; // Rundung unten
    let e = h * 0.15; // Übergang oben
    let arc = |x: f32, y: f32, rad: f32, dir: D2D1_SWEEP_DIRECTION| D2D1_ARC_SEGMENT {
        point: pt(x, y),
        size: D2D_SIZE_F { width: rad, height: rad },
        rotationAngle: 0.0,
        sweepDirection: dir,
        arcSize: D2D1_ARC_SIZE_SMALL,
    };
    sink.BeginFigure(pt(x0 - e, top - 1.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(pt(x0 - e, top));
    sink.AddArc(&arc(x0, top + e, e, D2D1_SWEEP_DIRECTION_CLOCKWISE));
    sink.AddLine(pt(x0, top + h - r));
    sink.AddArc(&arc(x0 + r, top + h, r, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE));
    sink.AddLine(pt(x1 - r, top + h));
    sink.AddArc(&arc(x1, top + h - r, r, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE));
    sink.AddLine(pt(x1, top + e));
    sink.AddArc(&arc(x1 + e, top, e, D2D1_SWEEP_DIRECTION_CLOCKWISE));
    sink.AddLine(pt(x1 + e, top - 1.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    sink.Close()?;
    dc.FillGeometry(&geo, brush, None);
    Ok(())
}

/// Linksbündige (oder zentrierte) Schrift fürs Menü, zwischengespeichert
unsafe fn menu_font(dw: &IDWriteFactory, size: f32, bold: bool, center: bool) -> Result<IDWriteTextFormat> {
    let key = (size * 10.0) as i32 * 2 + center as i32;
    if let Some(f) = MENU_FONTS.with(|m| m.borrow().iter().find(|(k, b, _)| *k == key && *b == bold).map(|x| x.2.clone())) {
        return Ok(f);
    }
    let f = dw.CreateTextFormat(
        &family(dw, size >= 19.0),
        None,
        if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        size,
        w!("de-de"),
    )?;
    f.SetTextAlignment(if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING })?;
    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    MENU_FONTS.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 16 {
            m.clear();
        }
        m.push((key, bold, f.clone()));
    });
    Ok(f)
}

/// Rechtsbündige Schrift für Werte am Zeilenende, zwischengespeichert
unsafe fn menu_font_right(dw: &IDWriteFactory, size: f32) -> Result<IDWriteTextFormat> {
    thread_local! {
        static RIGHT: RefCell<Option<(i32, IDWriteTextFormat)>> = const { RefCell::new(None) };
    }
    let key = (size * 10.0) as i32;
    if let Some(f) = RIGHT.with(|c| c.borrow().as_ref().filter(|(k, _)| *k == key).map(|(_, f)| f.clone())) {
        return Ok(f);
    }
    let f = dw.CreateTextFormat(&family(dw, false), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("de-de"))?;
    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    RIGHT.with(|c| *c.borrow_mut() = Some((key, f.clone())));
    Ok(f)
}

/// Text zentriert in `r` zeichnen; zu lange Wörter oder Zeilen verkleinern die Schrift,
/// damit nichts über den Rand (Handy-Bildschirm) hinausragt.
unsafe fn fit_text(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, f: &IDWriteTextFormat, s: &str, r: D2D_RECT_F, b: &ID2D1SolidColorBrush) -> Result<()> {
    if s.is_empty() {
        return Ok(());
    }
    let t: Vec<u16> = s.encode_utf16().collect();
    let (w, h) = ((r.right - r.left).max(1.0), (r.bottom - r.top).max(1.0));
    let lay = dw.CreateTextLayout(&t, f, w, h)?;
    let range = DWRITE_TEXT_RANGE { startPosition: 0, length: t.len() as u32 };
    let mut size = f.GetFontSize();
    let min = size * 0.4;
    loop {
        let mut m = DWRITE_TEXT_METRICS::default();
        lay.GetMetrics(&mut m)?;
        if (m.width.max(m.widthIncludingTrailingWhitespace) <= w + 0.5 && m.height <= h + 0.5) || size <= min {
            break;
        }
        size *= 0.92;
        lay.SetFontSize(size, range)?;
    }
    dc.DrawTextLayout(pt(r.left, r.top), &lay, b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    Ok(())
}

unsafe fn text(dc: &ID2D1DeviceContext, f: &IDWriteTextFormat, s: &str, r: D2D_RECT_F, b: &ID2D1SolidColorBrush) {
    if s.is_empty() {
        return;
    }
    let t: Vec<u16> = s.encode_utf16().collect();
    dc.DrawText(&t, f, &r, b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
}

/// Breite eines einzeiligen Textes in dieser Schrift
unsafe fn text_width(dw: &IDWriteFactory, f: &IDWriteTextFormat, s: &str) -> Result<f32> {
    let t: Vec<u16> = s.encode_utf16().collect();
    let lay = dw.CreateTextLayout(&t, f, 100_000.0, 100.0)?;
    let mut m = DWRITE_TEXT_METRICS::default();
    lay.GetMetrics(&mut m)?;
    Ok(m.widthIncludingTrailingWhitespace)
}

const BLUE: u32 = 0x0a84ff; // Systemblau von Apple (dunkles Design) für Aktionen, Links, Zurück-Pfeil
const RED: u32 = 0xff453a;
const GREEN: u32 = 0x30d158;
const ORANGE: u32 = 0xff9f0a;

/// Grauer Text für Werte und Hinweise (wie „secondary label“ bei iOS)
fn secondary(a: f32) -> D2D1_COLOR_F {
    color(0.92, 0.92, 0.96, a)
}

/// Weicher Schatten unter einer abgerundeten Fläche (viele dünne Schichten statt einer harten Kante)
unsafe fn soft_shadow(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, r: D2D_RECT_F, radius: f32, size: f32, strength: f32) {
    const N: i32 = 12;
    for i in 0..N {
        let f = i as f32 / N as f32;
        let e = f * size;
        brush.SetColor(&color(0.0, 0.0, 0.0, strength * (1.0 - f).powi(2)));
        let dy = size * 0.3;
        dc.FillRoundedRectangle(&rrect(r.left - e, r.top - e + dy, r.right + e, r.bottom + e + dy, radius + e), brush);
    }
}

unsafe fn draw_menu(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, l: &Layout, m: &MenuState, fx: &Fx) -> Result<()> {
    let geo = l.menu_geo();
    let u = geo.u;
    // Seitenwechsel: die Karte gleitet auf ihre neue Größe, der Inhalt schiebt sich herein
    // (tiefer = von rechts, zurück = von links)
    let turn = fx.page.clamp(0.0, 1.0);
    let p = if turn < 0.999 { lerp_rect(l.page_geo(m.from).panel, geo.panel, turn) } else { geo.panel };
    // Öffnen/Schließen: wächst federnd aus 92 % und gleitet leicht nach oben (wie ein iOS-Blatt)
    let t = fx.menu;
    let k = 0.92 + 0.08 * t;
    let mut tf = Matrix3x2::scale_around(k, k, pt((p.left + p.right) / 2.0, (p.top + p.bottom) / 2.0));
    tf.M32 += (1.0 - t) * 14.0 * u;
    dc.SetTransform(&tf);
    push_fade(dc, t);

    let rad = 26.0 * u;
    soft_shadow(dc, brush, p, rad, 26.0 * u, 0.055);
    // deckend (wie das dicke Material bei iOS), damit nichts vom Handy-Bildschirm durchscheint
    brush.SetColor(&hex(0x1c1c20, 1.0));
    dc.FillRoundedRectangle(&rrect(p.left, p.top, p.right, p.bottom, rad), brush);
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.14));
    dc.DrawRoundedRectangle(&rrect(p.left + 0.5, p.top + 0.5, p.right - 0.5, p.bottom - 0.5, rad), brush, 1.0, None);

    let r = if turn < 0.999 {
        dc.PushAxisAlignedClip(&p, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        let dir = if m.page == 0 { -1.0 } else { 1.0 };
        let mut inner = tf;
        inner.M31 += (1.0 - turn) * 44.0 * u * dir;
        dc.SetTransform(&inner);
        push_fade(dc, turn);
        let r = draw_menu_inner(dc, dw, brush, l, m, fx, &geo);
        dc.PopLayer();
        dc.SetTransform(&tf);
        dc.PopAxisAlignedClip();
        r
    } else {
        draw_menu_inner(dc, dw, brush, l, m, fx, &geo)
    };
    dc.PopLayer();
    dc.SetTransform(&Matrix3x2::identity());
    r
}

/// Zeile unter der Maus aufhellen; an den Enden der Karte folgt die Fläche deren runden Ecken
unsafe fn row_hover(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, geo: &MenuGeo, r: &D2D_RECT_F) {
    let rad = 12.0 * geo.u;
    let Some(c) = geo.cards.iter().find(|c| r.top >= c.top - 1.0 && r.bottom <= c.bottom + 1.0 && r.left < c.right && r.right > c.left) else { return };
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.055));
    dc.PushAxisAlignedClip(r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    dc.FillRoundedRectangle(&rrect(c.left, c.top, c.right, c.bottom, rad), brush);
    dc.PopAxisAlignedClip();
}

/// Taste als kleine graue Kapsel, rechtsbündig an `right`
#[allow(clippy::too_many_arguments)]
unsafe fn key_pill(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, t: &str, right: f32, cy: f32, u: f32, active: bool, hov: bool) -> Result<()> {
    let f = menu_font(dw, 12.5 * u, true, true)?;
    let max = KEY_W * u;
    let pad = 18.0 * u;
    // lange eigene Kürzel („Strg + Umschalt + F12“) erst enger schreiben
    let compact = t.replace(" + ", "+");
    let t = if text_width(dw, &f, t)? + pad <= max { t } else { compact.as_str() };
    let w = (text_width(dw, &f, t)? + pad).min(max);
    let h = 24.0 * u;
    let r = rect(right - w, cy - h / 2.0, right, cy + h / 2.0);
    brush.SetColor(&if active { hex(BLUE, 0.24) } else { color(0.46, 0.46, 0.5, if hov { 0.5 } else { 0.32 }) });
    dc.FillRoundedRectangle(&rrect(r.left, r.top, r.right, r.bottom, 7.0 * u), brush);
    brush.SetColor(&if active { hex(0x64b5ff, 1.0) } else { color(1.0, 1.0, 1.0, 0.92) });
    text(dc, &f, t, r, brush);
    Ok(())
}

/// Pfeil nach rechts am Ende einer Zeile
unsafe fn chevron(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, right: f32, cy: f32, u: f32) {
    brush.SetColor(&secondary(0.35));
    let k = 4.6 * u;
    line(dc, brush, right - k, cy - k, right, cy, 1.9 * u);
    line(dc, brush, right, cy, right - k, cy + k, 1.9 * u);
}

/// Farbiges Symbol einer Unterseite (runde Kachel wie in den iOS-Einstellungen)
unsafe fn page_icon(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, page: u8, cx: f32, cy: f32, u: f32) -> Result<()> {
    let c = match page {
        PAGE_PICTURE => 0x5e5ce6,
        PAGE_WINDOW => 0x0a84ff,
        PAGE_GENERAL => 0x7c7c84,
        PAGE_CONNECT => 0x2fb457,
        PAGE_KEYS => 0xf0860a,
        _ => 0xa347e0,
    };
    let h = 14.0 * u;
    brush.SetColor(&hex(c, 1.0));
    dc.FillRoundedRectangle(&rrect(cx - h, cy - h, cx + h, cy + h, 7.5 * u), brush);
    brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
    let w = 1.5 * u;
    match page {
        PAGE_PICTURE => {
            // Bildschirm mit Fuß
            dc.DrawRoundedRectangle(&rrect(cx - 7.5 * u, cy - 6.5 * u, cx + 7.5 * u, cy + 3.5 * u, 2.0 * u), brush, w, None);
            line(dc, brush, cx, cy + 3.5 * u, cx, cy + 6.5 * u, w);
            line(dc, brush, cx - 3.0 * u, cy + 6.5 * u, cx + 3.0 * u, cy + 6.5 * u, w);
        }
        PAGE_WINDOW => {
            // Fenster mit Titelzeile
            dc.DrawRoundedRectangle(&rrect(cx - 7.0 * u, cy - 6.0 * u, cx + 7.0 * u, cy + 6.0 * u, 2.2 * u), brush, w, None);
            line(dc, brush, cx - 7.0 * u, cy - 2.4 * u, cx + 7.0 * u, cy - 2.4 * u, w);
        }
        PAGE_GENERAL => {
            // zwei Schieberegler
            for (dy, kx) in [(-3.4f32, 2.6f32), (3.4, -2.6)] {
                let (y, x, r) = (cy + dy * u, cx + kx * u, 2.3 * u);
                line(dc, brush, cx - 7.0 * u, y, x - r, y, w);
                line(dc, brush, x + r, y, cx + 7.0 * u, y, w);
                dc.DrawEllipse(&D2D1_ELLIPSE { point: pt(x, y), radiusX: r, radiusY: r }, brush, w, None);
            }
        }
        PAGE_CONNECT => {
            // WLAN-Bögen
            let y = cy + 5.0 * u;
            dc.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, y), radiusX: 1.5 * u, radiusY: 1.5 * u }, brush);
            arc(dc, brush, cx, y, 5.4 * u, -135.0, -45.0, w);
            arc(dc, brush, cx, y, 9.6 * u, -135.0, -45.0, w);
        }
        PAGE_KEYS => {
            // Tastatur
            dc.DrawRoundedRectangle(&rrect(cx - 8.0 * u, cy - 5.2 * u, cx + 8.0 * u, cy + 5.2 * u, 2.2 * u), brush, w, None);
            for x in [-4.2f32, 0.0, 4.2] {
                dc.FillEllipse(&D2D1_ELLIPSE { point: pt(cx + x * u, cy - 1.6 * u), radiusX: 1.0 * u, radiusY: 1.0 * u }, brush);
            }
            line(dc, brush, cx - 3.6 * u, cy + 2.0 * u, cx + 3.6 * u, cy + 2.0 * u, w);
        }
        _ => {
            let f = menu_font(dw, 17.0 * u, true, true)?;
            text(dc, &f, "?", rect(cx - h, cy - h, cx + h, cy + h), brush);
        }
    }
    Ok(())
}

/// Beschriftung und Farbe einer Aktions-Zeile
fn action_text(hit: MenuHit, present: bool, android_paused: bool, cable: Switch) -> (&'static str, u32) {
    match hit {
        MenuHit::FitScreen => (tr("An Bildschirm anpassen", "Fit to screen"), BLUE),
        MenuHit::ResetSize => (tr("Fenstergröße zurücksetzen", "Reset window size"), BLUE),
        MenuHit::PresentStart if present => (tr("Präsentation beenden", "Exit presentation"), BLUE),
        MenuHit::PresentStart => (tr("Präsentation starten", "Start presentation"), BLUE),
        MenuHit::PairAndroid => (pair_label(android_paused), BLUE),
        MenuHit::CableHelper => match cable {
            Switch::Off => (tr("Kabel ohne Hotspot einschalten …", "Turn on cable without hotspot …"), BLUE),
            Switch::On => (tr("Kabel ohne Hotspot ausschalten …", "Turn off cable without hotspot …"), BLUE),
            Switch::Busy => (tr("Kabel ohne Hotspot: einen Moment …", "Cable without hotspot: one moment …"), BLUE),
        },
        MenuHit::Forget => (tr("Gekoppelte Geräte vergessen", "Forget paired devices"), RED),
        MenuHit::Setup => (tr("Einrichtungshilfe anzeigen", "Show setup guide"), BLUE),
        MenuHit::Report => (tr("Fehlerbericht erstellen …", "Create error report …"), BLUE),
        MenuHit::OpenFile => (tr("Einstellungsdatei öffnen", "Open settings file"), BLUE),
        _ => ("", BLUE),
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_menu_inner(
    dc: &ID2D1DeviceContext,
    dw: &IDWriteFactory,
    brush: &ID2D1SolidColorBrush,
    l: &Layout,
    m: &MenuState,
    fx: &Fx,
    geo: &MenuGeo,
) -> Result<()> {
    let (p, u) = (geo.panel, geo.u);
    let pad = MENU_PAD * u;

    let title = menu_font(dw, 22.0 * u, true, false)?;
    let header = menu_font(dw, 12.0 * u, false, false)?;
    let body = menu_font(dw, 14.0 * u, false, false)?;
    let value = menu_font_right(dw, 14.0 * u)?;
    let seg = menu_font(dw, 12.5 * u, false, true)?;
    let seg_on = menu_font(dw, 12.5 * u, true, true)?;
    let small = menu_font(dw, 11.5 * u, false, true)?;

    if geo.page == 0 || geo.page == PAGE_SETUP {
        let head_cy = p.top + pad + 14.0 * u;
        brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
        text(dc, &title, page_title(geo.page), rect(p.left + pad + 2.0 * u, head_cy - 16.0 * u, p.right - pad - 36.0 * u, head_cy + 16.0 * u), brush);
    }

    // Karten
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.07));
    for c in &geo.cards {
        dc.FillRoundedRectangle(&rrect(c.left, c.top, c.right, c.bottom, 12.0 * u), brush);
    }
    // Maus-Hervorhebung unter allen Texten
    for (hit, r) in &geo.hits {
        let plain = matches!(hit, MenuHit::Close | MenuHit::Back | MenuHit::Choice(..) | MenuHit::Color(_) | MenuHit::SetupBack | MenuHit::SetupNext);
        if m.hovered == Some(*hit) && !plain && !(*hit == MenuHit::Name && m.editing) {
            row_hover(dc, brush, geo, r);
        }
    }
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.09));
    for &(y, x0, x1) in &geo.seps {
        dc.FillRectangle(&rect(x0, y - 0.5, x1, y + 0.5), brush);
    }
    // Überschriften (grau) und Zeilentexte
    brush.SetColor(&secondary(0.6));
    for (t, r) in &geo.headers {
        text(dc, &header, t, *r, brush);
    }
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.95));
    for (t, r) in &geo.rows {
        text(dc, &body, t, *r, brush);
    }
    if !geo.keys.is_empty() {
        let list = shortcuts(&m.mini_key, &m.present_key);
        for (i, r) in &geo.keys {
            let Some((what, key)) = list.get(*i as usize) else { continue };
            brush.SetColor(&color(1.0, 1.0, 1.0, 0.95));
            text(dc, &body, what, *r, brush);
            key_pill(dc, dw, brush, key, r.right, (r.top + r.bottom) / 2.0, u, false, false)?;
        }
    }
    if geo.page == PAGE_SETUP {
        draw_setup_texts(dc, dw, brush, m, geo)?;
    } else if !m.note.is_empty() {
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.9));
        fit_text(dc, dw, &small, &m.note, geo.foot, brush)?;
    } else {
        brush.SetColor(&secondary(0.42));
        fit_text(dc, dw, &small, &page_hint(geo.page), geo.foot, brush)?;
    }
    // Segment-Hintergründe und der gleitende Schieber
    for &(i, t) in &geo.tracks {
        if i == 255 {
            // Einrichtungshilfe: Fortschritt als Punkte, der aktuelle Schritt ist länglich
            let n = SETUP_STEPS as usize;
            let (d, long, gap) = (7.0 * u, 20.0 * u, 7.0 * u);
            let mut x = (t.left + t.right) / 2.0 - ((n - 1) as f32 * (d + gap) + long) / 2.0;
            let yc = (t.top + t.bottom) / 2.0;
            for k in 0..n {
                let on = k == m.step as usize;
                brush.SetColor(&color(1.0, 1.0, 1.0, if on { 0.95 } else { 0.28 }));
                let w = if on { long } else { d };
                dc.FillRoundedRectangle(&rrect(x, yc - d / 2.0, x + w, yc + d / 2.0, d / 2.0), brush);
                x += w + gap;
            }
            continue;
        }
        brush.SetColor(&color(0.46, 0.46, 0.5, 0.24));
        dc.FillRoundedRectangle(&rrect(t.left, t.top, t.right, t.bottom, 9.0 * u), brush);
        let n = menu_rows()[i as usize].1.len() as f32;
        let inset = 2.0 * u;
        let bw = (t.right - t.left - 2.0 * inset) / n;
        let pos = fx.seg[i as usize].clamp(-0.1, n - 0.9);
        if m.chosen[i as usize] != 255 {
            let x = t.left + inset + pos * bw;
            let (y0, y1) = (t.top + inset, t.bottom - inset);
            brush.SetColor(&color(0.0, 0.0, 0.0, 0.18));
            dc.FillRoundedRectangle(&rrect(x, y0 + 1.0 * u, x + bw, y1 + 1.0 * u, 7.0 * u), brush);
            brush.SetColor(&color(0.39, 0.39, 0.42, 1.0));
            dc.FillRoundedRectangle(&rrect(x, y0, x + bw, y1, 7.0 * u), brush);
        }
    }

    for &(hit, r) in &geo.hits {
        let hov = m.hovered == Some(hit);
        let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        let (tl, tr_x) = (r.left + ROW_IN * u, r.right - ROW_IN * u);
        match hit {
            MenuHit::Close => {
                // runder grauer Knopf mit „xmark“ wie bei iOS-Blättern
                let rad = (r.right - r.left) / 2.0;
                brush.SetColor(&color(0.46, 0.46, 0.5, if hov { 0.5 } else { 0.28 }));
                dc.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: rad, radiusY: rad }, brush);
                brush.SetColor(&color(1.0, 1.0, 1.0, if hov { 0.95 } else { 0.75 }));
                let k = 4.2 * u;
                line(dc, brush, cx - k, cy - k, cx + k, cy + k, 1.9 * u);
                line(dc, brush, cx + k, cy - k, cx - k, cy + k, 1.9 * u);
            }
            MenuHit::Back => {
                // „‹ Bild“: blauer Pfeil zurück, Titel daneben
                let k = 7.0 * u;
                brush.SetColor(&hex(BLUE, if hov { 0.75 } else { 1.0 }));
                let x = r.left + 9.0 * u;
                line(dc, brush, x + k * 0.6, cy - k, x - k * 0.4, cy, 2.4 * u);
                line(dc, brush, x - k * 0.4, cy, x + k * 0.6, cy + k, 2.4 * u);
                brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
                text(dc, &title, page_title(geo.page), rect(x + 14.0 * u, r.top, r.right, r.bottom), brush);
            }
            MenuHit::Page(p) => {
                page_icon(dc, dw, brush, p, tl + 14.0 * u, cy, u)?;
                chevron(dc, brush, tr_x - 1.0 * u, cy, u);
            }
            MenuHit::Name => {
                if m.editing {
                    // Eingabefeld mit blauem Rahmen, damit klar ist, dass jetzt getippt wird
                    let f = rect(r.left + 78.0 * u, r.top + 7.0 * u, r.right - 8.0 * u, r.bottom - 7.0 * u);
                    brush.SetColor(&color(0.0, 0.0, 0.0, 0.28));
                    dc.FillRoundedRectangle(&rrect(f.left, f.top, f.right, f.bottom, 7.0 * u), brush);
                    brush.SetColor(&hex(BLUE, 0.9));
                    dc.DrawRoundedRectangle(&rrect(f.left, f.top, f.right, f.bottom, 7.0 * u), brush, 1.4 * u, None);
                    brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
                    text(dc, &value, &format!("{}|", m.name), rect(f.left + 6.0 * u, f.top, f.right - 7.0 * u, f.bottom), brush);
                } else {
                    brush.SetColor(&secondary(0.6));
                    text(dc, &value, &m.name, rect(r.left + 80.0 * u, r.top, tr_x - 13.0 * u, r.bottom), brush);
                    chevron(dc, brush, tr_x - 1.0 * u, cy, u);
                }
            }
            MenuHit::Choice(i, j) => {
                let on = m.chosen[i as usize] == j;
                // wie nah der Schieber gerade ist (für weiches Umfärben der Schrift)
                let near = (1.0 - (fx.seg[i as usize] - j as f32).abs()).clamp(0.0, 1.0);
                if hov && !on {
                    brush.SetColor(&color(1.0, 1.0, 1.0, 0.06 * (1.0 - near)));
                    dc.FillRoundedRectangle(&rrect(r.left, r.top, r.right, r.bottom, 7.0 * u), brush);
                }
                brush.SetColor(&color(1.0, 1.0, 1.0, 0.8 + 0.2 * near));
                text(dc, if on { &seg_on } else { &seg }, menu_rows()[i as usize].1[j as usize], r, brush);
            }
            MenuHit::Toggle(i) => {
                // 0 = aus, 1 = an; gleitet federnd (Wert aus der Animation)
                let raw = fx.seg[i as usize];
                let f = if toggle_info(i).1 { 1.0 - raw } else { raw };
                let c = f.clamp(0.0, 1.0);
                let (tw, th) = (46.0 * u, 28.0 * u);
                let t = rect(tr_x - tw, cy - th / 2.0, tr_x, cy + th / 2.0);
                let g = hex(GREEN, 1.0);
                brush.SetColor(&color(lerp(0.47, g.r, c), lerp(0.47, g.g, c), lerp(0.5, g.b, c), lerp(0.36, 1.0, c)));
                dc.FillRoundedRectangle(&rrect(t.left, t.top, t.right, t.bottom, th / 2.0), brush);
                let kr = th / 2.0 - 2.0 * u;
                let kx = lerp(t.left + th / 2.0, t.right - th / 2.0, f.clamp(-0.06, 1.06));
                brush.SetColor(&color(0.0, 0.0, 0.0, 0.15));
                dc.FillEllipse(&D2D1_ELLIPSE { point: pt(kx, cy + 1.0 * u), radiusX: kr, radiusY: kr }, brush);
                brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
                dc.FillEllipse(&D2D1_ELLIPSE { point: pt(kx, cy), radiusX: kr, radiusY: kr }, brush);
            }
            MenuHit::Color(j) => {
                let Some(f) = l.shape.model.and_then(|m| m.farben.get(j as usize)) else { continue };
                let on = l.shape.color.is_some_and(|c| c == *f);
                let rad = (r.right - r.left) / 2.0;
                if on || hov {
                    brush.SetColor(&color(1.0, 1.0, 1.0, if on { 0.9 } else { 0.35 }));
                    dc.DrawEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: rad, radiusY: rad }, brush, 2.0 * u, None);
                }
                brush.SetColor(&hex(f.rand, 1.0));
                let ir = rad - 4.0 * u;
                dc.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: ir, radiusY: ir }, brush);
                brush.SetColor(&color(1.0, 1.0, 1.0, 0.22));
                dc.DrawEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: ir, radiusY: ir }, brush, 1.0, None);
                if on {
                    // Farbname rechts neben „Gehäusefarbe“
                    brush.SetColor(&secondary(0.6));
                    if let Some((_, lr)) = geo.rows.get(1) {
                        text(dc, &value, f.anzeige(), *lr, brush);
                    }
                }
            }
            MenuHit::MiniKey | MenuHit::PresentKey => {
                let present = hit == MenuHit::PresentKey;
                let active = m.capture && m.capture_present == present;
                let key = if present { &m.present_key } else { &m.mini_key };
                let t = if active { tr("Tasten drücken …", "Press keys …") } else { key.as_str() };
                key_pill(dc, dw, brush, t, tr_x, cy, u, active, hov)?;
            }
            MenuHit::SetupAction => {
                brush.SetColor(&color(1.0, 1.0, 1.0, 0.09));
                dc.FillRectangle(&rect(tl, r.top - 0.5, r.right, r.top + 0.5), brush);
                brush.SetColor(&hex(BLUE, 1.0));
                let t = if m.step == 0 {
                    tr("Netzwerkeinstellungen öffnen", "Open network settings")
                } else {
                    tr("Firewall-Einstellungen öffnen", "Open firewall settings")
                };
                text(dc, &body, t, rect(tl, r.top, tr_x, r.bottom), brush);
            }
            MenuHit::SetupBack => {
                brush.SetColor(&hex(BLUE, if hov { 0.75 } else { 1.0 }));
                let c = menu_font(dw, 15.0 * u, false, false)?;
                text(dc, &c, tr("‹ Zurück", "‹ Back"), rect(r.left + 4.0 * u, r.top, r.right, r.bottom), brush);
            }
            MenuHit::SetupNext => {
                // gefüllter blauer Knopf wie bei iOS
                let rr = (r.bottom - r.top) / 2.0;
                brush.SetColor(&hex(if hov { 0x3a9bff } else { BLUE }, 1.0));
                dc.FillRoundedRectangle(&rrect(r.left, r.top, r.right, r.bottom, rr), brush);
                brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
                let c = menu_font(dw, 15.0 * u, true, true)?;
                let t = if m.step + 1 >= SETUP_STEPS { tr("Fertig", "Done") } else { tr("Weiter", "Next") };
                text(dc, &c, t, r, brush);
            }
            _ => {
                let (t, c) = action_text(hit, l.present, m.android_paused, m.cable);
                brush.SetColor(&hex(c, 1.0));
                text(dc, &body, t, rect(tl, r.top, tr_x, r.bottom), brush);
            }
        }
    }
    // mit der Tastatur gewählt: deutlicher Rahmen
    if let Some((hit, r)) = geo.hits.iter().find(|(h, _)| m.focus && !m.editing && m.hovered == Some(*h)) {
        let (o, rad) = match hit {
            MenuHit::Close | MenuHit::Color(_) | MenuHit::SetupNext => (2.5 * u, (r.bottom - r.top) / 2.0 + 2.5 * u),
            MenuHit::Choice(..) => (0.0, 7.0 * u),
            MenuHit::Back | MenuHit::SetupBack => (0.0, 8.0 * u),
            _ => (-1.5 * u, 10.5 * u),
        };
        brush.SetColor(&hex(0x64b5ff, 1.0));
        dc.DrawRoundedRectangle(&rrect(r.left - o, r.top - o, r.right + o, r.bottom + o, rad), brush, 2.0 * u, None);
    }
    Ok(())
}

/// Einrichtungshilfe: Überschrift, Erklärung und Prüfergebnis des aktuellen Schritts
unsafe fn draw_setup_texts(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, m: &MenuState, geo: &MenuGeo) -> Result<()> {
    let u = geo.u;
    let en = english();
    let (head, para, status, ok): (String, String, String, Option<bool>) = match m.step {
        0 => (
            tr("1  Netzwerk auf „Privat“", "1  Network set to “Private”").into(),
            tr(
                "Damit iPhone und iPad den PC finden, muss das Netzwerk in Windows auf „Privat“ stehen. Windows-Einstellungen → Netzwerk und Internet → Eigenschaften → Privates Netzwerk.",
                "So your iPhone or iPad can find this PC, the network must be set to “Private” in Windows. Windows Settings → Network & internet → Properties → Private network.",
            )
            .into(),
            match m.net_ok {
                Some(true) => tr("✓ Dein Netzwerk steht auf „Privat“", "✓ Your network is set to “Private”").into(),
                Some(false) if en => format!("! “{}” is set to “Public”", m.net_name),
                Some(false) => format!("! „{}“ steht auf „Öffentlich“", m.net_name),
                None => tr("Wird geprüft …", "Checking …").into(),
            },
            m.net_ok,
        ),
        1 => (
            tr("2  Firewall erlauben", "2  Allow in the firewall").into(),
            tr(
                "Das Setup gibt SynqX in der Windows-Firewall für private Netzwerke frei. Fragt Windows trotzdem nach, „Zulassen“ wählen.",
                "The installer allows SynqX in the Windows Firewall for private networks. If Windows still asks, choose “Allow”.",
            )
            .into(),
            match m.fw_ok {
                Some(true) => tr("✓ Freigabe ist eingerichtet", "✓ Firewall rule is in place").into(),
                Some(false) => tr("! Freigabe fehlt – SynqX bitte neu installieren", "! Firewall rule missing – please reinstall SynqX").into(),
                None => tr("Wird geprüft …", "Checking …").into(),
            },
            m.fw_ok,
        ),
        _ => (
            tr("3  Am iPhone/iPad verbinden", "3  Connect on iPhone/iPad").into(),
            if en {
                format!("Open Control Center (swipe down from the top right) → “Screen Mirroring” → “{}”. The first time, enter the PIN shown here.", m.airplay_name)
            } else {
                format!("Kontrollzentrum öffnen (oben rechts nach unten wischen) → „Bildschirmsynchronisierung“ → „{}“. Beim ersten Mal die PIN eingeben, die hier erscheint.", m.airplay_name)
            },
            tr("Android: Handy per USB anstecken oder unter Einstellungen kabellos koppeln.", "Android: plug in via USB or pair wirelessly in Settings.").into(),
            None,
        ),
    };
    if let Some((_, r)) = geo.rows.first() {
        let f = menu_font(dw, 16.0 * u, true, false)?;
        brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
        text(dc, &f, &head, *r, brush);
    }
    let wrap = |size: f32| -> Result<IDWriteTextFormat> {
        let f = dw.CreateTextFormat(&family(dw, false), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("de-de"))?;
        f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        Ok(f)
    };
    let f = wrap(13.5 * u)?;
    if let Some((_, r, _)) = geo.paras.first() {
        brush.SetColor(&color(0.92, 0.92, 0.96, 0.75));
        fit_text_left(dc, dw, &f, &para, *r, brush)?;
    }
    if let Some((_, r, _)) = geo.paras.get(1) {
        // Prüfergebnis auf getönter Fläche: grün = in Ordnung, orange = hier fehlt etwas
        let (c, fill) = match ok {
            Some(true) => (hex(GREEN, 1.0), hex(GREEN, 0.12)),
            Some(false) => (hex(ORANGE, 1.0), hex(ORANGE, 0.13)),
            None => (secondary(0.7), color(1.0, 1.0, 1.0, 0.05)),
        };
        brush.SetColor(&fill);
        dc.FillRoundedRectangle(&rrect(r.left, r.top, r.right, r.bottom, 9.0 * u), brush);
        brush.SetColor(&c);
        let f = wrap(13.0 * u)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        fit_text_left(dc, dw, &f, &status, rect(r.left + 10.0 * u, r.top + 3.0 * u, r.right - 8.0 * u, r.bottom - 3.0 * u), brush)?;
    }
    Ok(())
}

/// Linksbündiger Fließtext; wird verkleinert, bis er ins Rechteck passt
unsafe fn fit_text_left(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, f: &IDWriteTextFormat, s: &str, r: D2D_RECT_F, b: &ID2D1SolidColorBrush) -> Result<()> {
    let t: Vec<u16> = s.encode_utf16().collect();
    let (w, h) = ((r.right - r.left).max(1.0), (r.bottom - r.top).max(1.0));
    let lay = dw.CreateTextLayout(&t, f, w, h)?;
    let range = DWRITE_TEXT_RANGE { startPosition: 0, length: t.len() as u32 };
    let mut size = f.GetFontSize();
    let min = size * 0.55;
    loop {
        let mut m = DWRITE_TEXT_METRICS::default();
        lay.GetMetrics(&mut m)?;
        if m.height <= h + 0.5 || size <= min {
            break;
        }
        size *= 0.93;
        lay.SetFontSize(size, range)?;
    }
    dc.DrawTextLayout(pt(r.left, r.top), &lay, b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    Ok(())
}

/// Kurzer Hinweis, was ein Knopf macht (links neben der Leiste)
unsafe fn draw_tooltip(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, l: &Layout, st: &DrawState) -> Result<()> {
    let Some((btn, a)) = st.tooltip else { return Ok(()) };
    let a = a * st.bar_alpha;
    if a < 0.02 {
        return Ok(());
    }
    let Some(r) = l.button_rect(btn) else { return Ok(()) };
    let t = match btn {
        Button::Minimize => tr("Minimieren", "Minimize"),
        Button::Close => tr("Beenden", "Quit"),
        Button::Fullscreen if st.fullscreen_on => tr("Vollbild beenden (Esc)", "Exit full screen (Esc)"),
        Button::Fullscreen => tr("Vollbild (F11)", "Full screen (F11)"),
        Button::Pause if st.paused => tr("Fortsetzen (Leertaste)", "Resume (Space)"),
        Button::Pause => tr("Pause (Leertaste)", "Pause (Space)"),
        Button::Rotate if st.flip => tr("Auf die andere Seite drehen", "Turn to the other side"),
        Button::Rotate if st.can_rotate => tr("Drehen", "Rotate"),
        Button::Rotate => tr("Drehen (bei Fotos/Videos und quer)", "Rotate (photos/videos and landscape)"),
        Button::Volume if st.muted => tr("Ton an · Mausrad: Lautstärke", "Sound on · Mouse wheel: volume"),
        Button::Volume => tr("Ton aus · Mausrad: Lautstärke", "Sound off · Mouse wheel: volume"),
        Button::Settings => tr("Einstellungen", "Settings"),
        Button::Mini => st.mini_tip.as_str(),
        Button::Disconnect => tr("Verbindung trennen", "Disconnect"),
        Button::Collapse if l.collapsed => tr("Leiste ausklappen", "Expand bar"),
        Button::Collapse => tr("Leiste einklappen", "Collapse bar"),
    };
    let s = l.scale;
    let f = menu_font(dw, 12.0 * s, false, true)?;
    let w16: Vec<u16> = t.encode_utf16().collect();
    // nur zum Messen der Breite (Text wird danach zentriert in die Kapsel gezeichnet)
    let layout = dw.CreateTextLayout(&w16, &f, 1000.0 * s, 40.0 * s)?;
    let mut m = DWRITE_TEXT_METRICS::default();
    layout.GetMetrics(&mut m)?;
    let (pw, ph) = (m.widthIncludingTrailingWhitespace + 28.0 * s, 26.0 * s);
    let cy = (r.top + r.bottom) / 2.0;
    let right = l.bar.left - 8.0 * s + (1.0 - a.min(1.0)) * 6.0 * s;
    let bx = rect(right - pw, cy - ph / 2.0, right, cy + ph / 2.0);
    brush.SetColor(&color(0.12, 0.12, 0.14, 0.92 * a));
    dc.FillRoundedRectangle(&rrect(bx.left, bx.top, bx.right, bx.bottom, ph / 2.0), brush);
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.16 * a));
    dc.DrawRoundedRectangle(&rrect(bx.left + 0.5, bx.top + 0.5, bx.right - 0.5, bx.bottom - 0.5, ph / 2.0), brush, 1.0, None);
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.95 * a));
    text(dc, &f, t, bx, brush);
    Ok(())
}

/// Zentrierter Text mit Umbruch, oben beginnend; gibt die Höhe zurück. Passt er nicht, wird er kleiner.
#[allow(clippy::too_many_arguments)]
unsafe fn para(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, t: &str, x: f32, y: f32, w: f32, max_h: f32, size: f32, bold: bool, dry: bool) -> Result<f32> {
    if t.is_empty() {
        return Ok(0.0);
    }
    let f = dw.CreateTextFormat(
        &family(dw, bold),
        None,
        if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        size,
        w!("de-de"),
    )?;
    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let t16: Vec<u16> = t.encode_utf16().collect();
    let lay = dw.CreateTextLayout(&t16, &f, w.max(1.0), 1e5)?;
    let range = DWRITE_TEXT_RANGE { startPosition: 0, length: t16.len() as u32 };
    let mut now = size;
    let mut m = DWRITE_TEXT_METRICS::default();
    loop {
        lay.GetMetrics(&mut m)?;
        // ein einzelnes zu langes Wort zählt auch als „passt nicht“ (sonst würde es mitten im Wort umbrochen)
        let mut word = 0.0;
        let _ = lay.DetermineMinWidth().map(|v| word = v);
        if (m.height <= max_h && word <= w) || now <= size * 0.5 {
            break;
        }
        now *= 0.94;
        lay.SetFontSize(now, range)?;
    }
    if !dry {
        dc.DrawTextLayout(pt(x, y), &lay, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
    }
    Ok(m.height)
}

/// Warte-Bildschirm: Symbol, Überschrift und Schritte bzw. Text als ein zusammenhängender Block in der Mitte
unsafe fn draw_wait(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, l: &Layout, st: &DrawState, cw: f32, ch: f32) -> Result<()> {
    let s = l.scale;
    let w = &st.wait;
    // Handy quer: Schritte rechts neben Symbol und Überschrift, übereinander wäre es zu hoch
    let side = cw > ch * 1.6 && !w.steps.is_empty();
    let upd = l.update_rect().is_some();
    // Grundmaß: ein Zwanzigstel der kurzen Seite
    let b = (cw.min(ch) * 0.05).clamp(4.0 * s, 21.0 * s);
    let mx = if side { l.cx - cw * 0.2 } else { l.cx };
    let tw = (cw * if side { 0.36 } else { 0.86 }).min(b * 24.0);
    let x = mx - tw / 2.0;
    let (icon_r, title_size, body_size) = (b * 2.5, b * 1.5, b * 0.98);
    let row_h = b * 2.5;
    let title_h = para(dc, dw, brush, &w.title, x, 0.0, tw, b * 4.4, title_size, true, true)?;
    let max_text = b * 7.0;
    let text_h = para(dc, dw, brush, &w.text, x, 0.0, tw, max_text, body_size, false, true)?;
    let steps_h = row_h * w.steps.len() as f32;
    let gap = |h: f32, g: f32| if h > 0.0 { g } else { 0.0 };
    let below = if side { 0.0 } else { steps_h };
    let total = icon_r * 2.0 + b * 1.4 + title_h + gap(below, b * 1.3) + below + gap(text_h, b * 0.7) + text_h;
    let mid_y = l.cy - if upd { ch * if cw > ch { 0.09 } else { 0.05 } } else { 0.0 };
    let mut y = mid_y - total / 2.0;

    // Symbol auf hellem Glas, darum laufen langsam Wellen nach außen
    let cy = y + icon_r;
    let ring = |r: f32, a: f32| {
        brush.SetColor(&color(1.0, 1.0, 1.0, a));
        dc.DrawEllipse(&D2D1_ELLIPSE { point: pt(mx, cy), radiusX: r, radiusY: r }, brush, 1.2 * s, None);
    };
    let pulse = st.fx.pulse.clamp(0.0, 1.0);
    if pulse > 0.01 {
        for i in 0..3 {
            let p = (st.time / 3.0 + i as f32 / 3.0).fract();
            // am Anfang ein-, nach außen ausblenden
            ring(icon_r * (1.0 + 0.85 * p), 0.26 * pulse * (p * 6.0).min(1.0) * (1.0 - p).powi(2));
        }
    }
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.13));
    dc.FillEllipse(&D2D1_ELLIPSE { point: pt(mx, cy), radiusX: icon_r, radiusY: icon_r }, brush);
    ring(icon_r - 0.6 * s, 0.2);
    wait_icon(dc, brush, w.icon, mx, cy, icon_r * 0.5)?;
    y += icon_r * 2.0 + b * 1.4;

    brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
    para(dc, dw, brush, &w.title, x, y, tw, b * 4.4, title_size, true, false)?;
    y += title_h;

    if !w.steps.is_empty() {
        let (sx, sy) = if side { (l.cx + cw * 0.2, mid_y - steps_h / 2.0) } else { (l.cx, y + b * 1.3) };
        let f = menu_font(dw, body_size, false, false)?;
        let nf = menu_font(dw, body_size * 0.86, true, true)?;
        // Karte so breit wie der längste Schritt
        let (pad, num) = (b * 0.9, b * 0.72);
        let mut widest = 0.0f32;
        for t in &w.steps {
            widest = widest.max(text_width(dw, &f, t)?);
        }
        let card_w = (widest + pad * 2.0 + num * 2.0 + b * 0.8).min(cw * if side { 0.44 } else { 0.9 });
        let (x0, x1) = (sx - card_w / 2.0, sx + card_w / 2.0);
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.09));
        dc.FillRoundedRectangle(&rrect(x0, sy, x1, sy + steps_h, b), brush);
        for (i, t) in w.steps.iter().enumerate() {
            let ry = sy + row_h * i as f32;
            let mid = ry + row_h / 2.0;
            let tx = x0 + pad + num * 2.0 + b * 0.8;
            if i > 0 {
                brush.SetColor(&color(1.0, 1.0, 1.0, 0.12));
                dc.FillRectangle(&rect(tx, ry - 0.5, x1, ry + 0.5), brush);
            }
            brush.SetColor(&color(1.0, 1.0, 1.0, 0.18));
            let nx = x0 + pad + num;
            dc.FillEllipse(&D2D1_ELLIPSE { point: pt(nx, mid), radiusX: num, radiusY: num }, brush);
            brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
            text(dc, &nf, &(i + 1).to_string(), rect(nx - num, mid - num, nx + num, mid + num), brush);
            brush.SetColor(&color(1.0, 1.0, 1.0, 0.94));
            fit_text(dc, dw, &f, t, rect(tx, ry, x1 - pad * 0.6, ry + row_h), brush)?;
        }
        if !side {
            y = sy + steps_h;
        }
    }
    if text_h > 0.0 {
        y += b * 0.7;
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.72));
        para(dc, dw, brush, &w.text, x, y, tw, max_text, body_size, false, false)?;
    }
    Ok(())
}

/// Symbol des Warte-Bildschirms, `k` = halbe Größe
unsafe fn wait_icon(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, icon: WaitIcon, cx: f32, cy: f32, k: f32) -> Result<()> {
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.97));
    let w = k * 0.15;
    let dot = |x: f32, y: f32, r: f32| dc.FillEllipse(&D2D1_ELLIPSE { point: pt(x, y), radiusX: r, radiusY: r }, brush);
    let tri = |p: [(f32, f32); 3]| -> Result<()> {
        let geo = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = geo.Open()?;
        sink.BeginFigure(pt(p[0].0, p[0].1), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(pt(p[1].0, p[1].1));
        sink.AddLine(pt(p[2].0, p[2].1));
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        dc.FillGeometry(&geo, brush, None);
        dc.DrawGeometry(&geo, brush, w, round_stroke(dc).as_ref());
        Ok(())
    };
    match icon {
        WaitIcon::Mirror => {
            // zwei überlappende Bildschirme wie das Symbol im Kontrollzentrum: hinten nur der sichtbare Winkel
            dc.DrawRoundedRectangle(&rrect(cx - k * 0.42, cy - k * 0.3, cx + k, cy + k * 0.74, k * 0.22), brush, w, None);
            let (l, t, r, b) = (cx - k, cy - k * 0.74, cx + k * 0.42, cy + k * 0.3);
            let e = k * 0.22;
            line(dc, brush, l + e, t, r - e, t, w);
            arc(dc, brush, r - e, t + e, e, -90.0, 0.0, w);
            line(dc, brush, r, t + e, r, cy - k * 0.52, w);
            arc(dc, brush, l + e, t + e, e, -180.0, -90.0, w);
            line(dc, brush, l, t + e, l, b - e, w);
            arc(dc, brush, l + e, b - e, e, 90.0, 180.0, w);
            line(dc, brush, l + e, b, cx - k * 0.64, b, w);
        }
        WaitIcon::Usb => {
            // USB-Stecker mit Kabel
            dc.DrawRoundedRectangle(&rrect(cx - k * 0.32, cy - k * 0.95, cx + k * 0.32, cy - k * 0.4, k * 0.1), brush, w, None);
            dc.FillRoundedRectangle(&rrect(cx - k * 0.52, cy - k * 0.4, cx + k * 0.52, cy + k * 0.42, k * 0.2), brush);
            line(dc, brush, cx, cy + k * 0.42, cx, cy + k * 0.95, w);
        }
        WaitIcon::Android => {
            // schlichtes Handy mit Kameraloch
            dc.DrawRoundedRectangle(&rrect(cx - k * 0.52, cy - k * 0.95, cx + k * 0.52, cy + k * 0.95, k * 0.22), brush, w, None);
            dot(cx, cy - k * 0.66, k * 0.09);
            line(dc, brush, cx - k * 0.18, cy + k * 0.68, cx + k * 0.18, cy + k * 0.68, w * 0.8);
        }
        WaitIcon::Audio => {
            // Lautsprecher mit zwei Wellen
            let x = cx - k * 0.28;
            dc.FillRoundedRectangle(&rrect(x - k * 0.6, cy - k * 0.28, x - k * 0.1, cy + k * 0.28, k * 0.08), brush);
            tri([(x - k * 0.35, cy), (x + k * 0.18, cy - k * 0.55), (x + k * 0.18, cy + k * 0.55)])?;
            arc(dc, brush, x + k * 0.2, cy, k * 0.5, -48.0, 48.0, w);
            arc(dc, brush, x + k * 0.2, cy, k * 0.88, -48.0, 48.0, w);
        }
        WaitIcon::Warning => {
            line(dc, brush, cx, cy - k * 0.78, cx, cy + k * 0.22, k * 0.24);
            dot(cx, cy + k * 0.72, k * 0.15);
        }
    }
    Ok(())
}

/// PIN beim ersten Verbinden: jede Ziffer in einem eigenen Feld, wie am iPhone
#[allow(clippy::too_many_arguments)]
unsafe fn draw_pin(dc: &ID2D1DeviceContext, dw: &IDWriteFactory, brush: &ID2D1SolidColorBrush, l: &Layout, pin: &str, ipad: bool, cw: f32, ch: f32) -> Result<()> {
    let s = l.scale;
    let n = pin.chars().count().max(1) as f32;
    let b = (cw.min(ch) * 0.05).clamp(4.0 * s, 21.0 * s);
    let k = (cw * 0.86 / (n * 3.3 * b + (n - 1.0) * 0.8 * b)).min(1.0);
    let (bw, bh, gap) = (3.3 * b * k, 4.3 * b * k, 0.8 * b * k);
    let tw = cw * 0.86;
    let x = l.cx - tw / 2.0;
    let head = if ipad { tr("PIN am iPad eingeben", "Enter PIN on iPad") } else { tr("PIN am iPhone eingeben", "Enter PIN on iPhone") };
    let foot = tr("Nur beim ersten Verbinden nötig", "Only needed the first time");
    let hh = para(dc, dw, brush, head, x, 0.0, tw, b * 4.0, b * 1.5, true, true)?;
    let total = hh + b * 1.7 + bh + b * 1.6 + b * 1.2;
    let mut y = l.cy - total / 2.0;
    brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
    para(dc, dw, brush, head, x, y, tw, b * 4.0, b * 1.5, true, false)?;
    y += hh + b * 1.7;
    let f = menu_font(dw, 2.6 * b * k, true, true)?;
    let mut bx = l.cx - (n * bw + (n - 1.0) * gap) / 2.0;
    for c in pin.chars() {
        let r = rrect(bx, y, bx + bw, y + bh, 0.85 * b * k);
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.13));
        dc.FillRoundedRectangle(&r, brush);
        brush.SetColor(&color(1.0, 1.0, 1.0, 0.24));
        dc.DrawRoundedRectangle(&r, brush, 1.0 * s, None);
        brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
        text(dc, &f, &c.to_string(), r.rect, brush);
        bx += bw + gap;
    }
    y += bh + b * 1.6;
    brush.SetColor(&color(1.0, 1.0, 1.0, 0.72));
    para(dc, dw, brush, foot, x, y, tw, b * 3.0, b * 0.98, false, false)?;
    Ok(())
}

/// Farbverlauf des Warte-Bildschirms
unsafe fn wait_gradient(dc: &ID2D1DeviceContext, content: &D2D1_ROUNDED_RECT) -> Result<ID2D1LinearGradientBrush> {
    let stops = [
        // Farben des SynqX-Symbols (Indigo → Violett), dunkel genug für weiße Schrift
        D2D1_GRADIENT_STOP { position: 0.0, color: hex(0x1a0866, 1.0) },
        D2D1_GRADIENT_STOP { position: 0.5, color: hex(0x3510a8, 1.0) },
        D2D1_GRADIENT_STOP { position: 1.0, color: hex(0x7a1bc4, 1.0) },
    ];
    let rt: &ID2D1RenderTarget = dc;
    let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
    let grad = dc.CreateLinearGradientBrush(
        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: pt(content.rect.left, content.rect.top),
            endPoint: pt(content.rect.right, content.rect.bottom),
        },
        None,
        &coll,
    )?;
    Ok(grad)
}

/// Videobild weichgezeichnet in den Bildschirmbereich zeichnen
#[allow(clippy::too_many_arguments)]
unsafe fn blur_video(
    dc: &ID2D1DeviceContext,
    bitmap: &ID2D1Bitmap1,
    content: &D2D1_ROUNDED_RECT,
    k: f32,
    ox: f32,
    oy: f32,
    rot: Matrix3x2,
    alpha: f32,
) -> Result<()> {
    let alpha = alpha.clamp(0.0, 1.0);
    let fx = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
    fx.SetInput(0, bitmap, true);
    let sd: f32 = 14.0 / k.max(0.05); // ca. 14 Bildschirmpunkte Unschärfe
    fx.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &sd.to_le_bytes())?;
    fx.SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &(D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes())?;
    fx.SetValue(D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &(D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED.0 as u32).to_le_bytes())?;
    let factory = dc.GetFactory()?;
    let geo = factory.CreateRoundedRectangleGeometry(content)?;
    let params = D2D1_LAYER_PARAMETERS1 {
        contentBounds: D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 },
        geometricMask: std::mem::ManuallyDrop::new(Some(geo.cast()?)),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity: alpha,
        opacityBrush: std::mem::ManuallyDrop::new(None),
        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
    };
    dc.PushLayer(&params, None);
    let scale = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: ox, M32: oy };
    dc.SetTransform(&(scale * rot));
    let out = fx.GetOutput()?;
    dc.DrawImage(&out, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
    dc.SetTransform(&rot);
    dc.PopLayer();
    // Kurz abdunkeln, damit die Schrift im Menü gut lesbar ist
    let b = dc.CreateSolidColorBrush(&color(0.0, 0.0, 0.0, 0.25 * alpha), None)?;
    dc.FillRoundedRectangle(content, &b);
    let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_bildschirm_anpassen_handy_mittig() {
        // Arbeitsfläche ohne Taskleiste, auch auf einem zweiten Monitor (negative Koordinaten)
        for work in [(0, 0, 1920, 1032), (-2560, -200, 0, 1200), (1920, 0, 3286, 728), (0, 0, 1080, 1872)] {
            let (ww, wh) = (work.2 - work.0, work.3 - work.1);
            for s in [1.0, 1.25, 1.5, 2.0] {
                for landscape in [false, true] {
                    let ratio = Shape::DEFAULT.ratio();
                    let pw = Layout::fit_phone_w(s, ww as f32, wh as f32, ratio, landscape);
                    let (w, h) = Layout::window_size_on(s, pw, ratio, landscape, wh as f32);
                    let (w, h) = (w.round() as i32, h.round() as i32);
                    let (x, y) = Layout::centered_pos(s, work, w, h);
                    // Fenster ganz auf der Arbeitsfläche
                    assert!(x >= work.0 && y >= work.1 && x + w <= work.2 && y + h <= work.3, "{work:?} @ {s} quer={landscape}");
                    // Handymitte = Mitte der Arbeitsfläche (±1 px Rundung)
                    let l = Layout::new(w as f32, h as f32, s, pw, Shape::DEFAULT, landscape, false, false);
                    let (pcx, pcy) = (x as f32 + l.cx, y as f32 + l.cy);
                    assert!((pcx - (work.0 + work.2) as f32 / 2.0).abs() <= 1.5, "{work:?} @ {s} quer={landscape}: x {pcx}");
                    assert!((pcy - (work.1 + work.3) as f32 / 2.0).abs() <= 1.5, "{work:?} @ {s} quer={landscape}: y {pcy}");
                    // hochkant, von der Höhe begrenzt: unterer Rand knapp über der Taskleiste, oben genauso
                    let b = l.phone_box();
                    let (oben, unten) = (y as f32 + b.top - work.1 as f32, work.3 as f32 - y as f32 - b.bottom);
                    if !landscape && ww > wh {
                        assert!((unten - FIT_GAP * s).abs() <= 1.5 && (oben - FIT_GAP * s).abs() <= 1.5, "{work:?} @ {s}: {oben} / {unten}");
                    }
                    assert!(unten >= FIT_GAP * s - 1.5);
                    // aus dem Fenster ergibt sich wieder dieselbe Handygröße
                    let zurueck = Layout::phone_w_from_window(s, w as f32, h as f32, ratio, landscape);
                    assert!((zurueck - pw).abs() <= 1.5, "{work:?} @ {s} quer={landscape}: {zurueck} statt {pw}");
                    // Leiste bleibt auf der Fläche
                    assert!(x as f32 + l.bar_open.right <= work.2 as f32 + 0.5);
                }
            }
        }
    }

    #[test]
    fn mittig_ohne_platz_bleibt_auf_flaeche() {
        // Fenster so breit wie die Fläche: kein Versatz möglich, Fenster bleibt ganz drauf
        assert_eq!(Layout::centered_pos(1.5, (100, 0, 1100, 800), 1000, 800), (100, 0));
        // knapp: Versatz nur so weit, bis der rechte Rand erreicht ist
        assert_eq!(Layout::centered_pos(1.0, (0, 0, 1000, 800), 980, 700), (20, 50));
    }

    #[test]
    fn praesentation_handy_hochkant() {
        // 1920 × 1080, Gehäuse doppelt so hoch wie breit: Höhe begrenzt (88 %)
        let pw = Layout::present_phone_w(1920.0, 1080.0, 1.0, 2.0, false);
        assert!((pw * 2.0 - 1080.0 * 0.88).abs() < 0.01);
        // sehr schmaler Monitor: Breite begrenzt (Einblendzone der Leiste frei, aber mindestens 60 %)
        let pw = Layout::present_phone_w(800.0, 2000.0, 1.0, 2.0, false);
        assert!((pw - (800.0 - 2.0 * NEAR_BAR)).abs() < 0.01);
        let pw = Layout::present_phone_w(400.0, 1080.0, 1.0, 2.0, false);
        assert!((pw - 240.0).abs() < 0.01);
    }

    #[test]
    fn praesentation_handy_quer() {
        // quer: Gehäusehöhe liegt waagerecht, passt in 90 % der Breite und 88 % der Höhe
        let (w, h, ratio) = (1920.0, 1080.0, 2.1);
        let pw = Layout::present_phone_w(w, h, 1.0, ratio, true);
        assert!(pw * ratio <= w * 0.9 + 0.01);
        assert!(pw <= h * 0.88 + 0.01);
        // so groß wie möglich: stößt an die Breite, die Höhe oder die Einblendzone der Leiste
        let max_w = (w * 0.9).min(w - 2.0 * NEAR_BAR);
        assert!((pw * ratio - max_w).abs() < 0.01 || (pw - h * 0.88).abs() < 0.01);
        // hohe Skalierung: Handy bleibt aus der Einblendzone der Leiste
        let s = 1.5;
        let pw = Layout::present_phone_w(w, h, s, ratio, true);
        assert!(w / 2.0 + pw * ratio / 2.0 <= w - NEAR_BAR * s + 0.01);
        // nie 0 oder negativ
        assert!(Layout::present_phone_w(0.0, 0.0, 1.0, 2.0, false) >= 1.0);
    }

    #[test]
    fn praesentation_quer_ueberdeckt_leiste_nicht() {
        for (w, h, s) in [(1920.0, 1080.0, 1.0), (1920.0, 1080.0, 1.5), (2560.0, 1440.0, 2.0), (1366.0, 768.0, 1.25)] {
            let pw = Layout::present_phone_w(w, h, s, Shape::DEFAULT.ratio(), true);
            let mut l = Layout::new(w, h, s, pw, Shape::DEFAULT, true, false, false);
            l.set_present();
            let b = l.phone_box();
            assert!(b.right <= l.bar_open.left, "{w}x{h} @ {s}: {} > {}", b.right, l.bar_open.left);
            assert!(!l.near_bar((b.right - 1.0, l.cy)));
        }
    }

    #[test]
    fn praesentation_layout_mittig() {
        let pw = Layout::present_phone_w(2560.0, 1440.0, 1.5, Shape::DEFAULT.ratio(), false);
        let mut l = Layout::new(2560.0, 1440.0, 1.5, pw, Shape::DEFAULT, false, false, false);
        l.set_present();
        assert_eq!((l.cx, l.cy), (1280.0, 720.0));
        // Leiste am rechten Rand wie im Vollbild, ganz im Fenster
        assert!(l.bar_open.right <= 2560.0 && l.bar_open.left > 2560.0 - 140.0 * 1.5);
        assert_eq!(l.bar.left, l.bar_open.left);
        // Handy ganz auf dem Monitor, kein Ziehen/Größe ändern
        assert!(l.phone_h <= 1440.0 * 0.88 + 0.01);
        assert_eq!(l.hit_test(1280.0, 720.0), Hit::Client);
        assert!(l.near_bar((2550.0, 720.0)));
        assert!(!l.near_bar((1280.0, 720.0)));
    }

    #[test]
    fn kuerzel_liste_enthaelt_praesentation() {
        let v = shortcuts("Strg + M", "Strg + P");
        assert!(v.iter().any(|(_, k)| k == "Strg + P"));
        assert!(v.iter().any(|(_, k)| k == "Strg + M"));
        // feste Kürzel für Leistungsanzeige und Immer im Vordergrund
        assert!(v.iter().any(|(_, k)| k == "Strg + I" || k == "Ctrl + I"));
        assert!(v.iter().any(|(_, k)| k == "Strg + T" || k == "Ctrl + T"));
    }

    const PAGES: [u8; 7] = [0, PAGE_KEYS, PAGE_PICTURE, PAGE_WINDOW, PAGE_GENERAL, PAGE_CONNECT, PAGE_HELP];

    #[test]
    fn jede_einstellung_genau_einmal_im_menue() {
        // Beim Aufteilen auf Unterseiten darf nichts verloren gehen oder doppelt sein
        let all: Vec<Block> = PAGES.iter().flat_map(|&p| page_blocks(p).iter().copied()).collect();
        for row in 0..MENU_N as u8 {
            let n = all.iter().filter(|b| **b == Block::Seg(row) || **b == Block::Toggle(row)).count();
            assert_eq!(n, 1, "Zeile {row} ({})", MENU_ROWS_DE[row as usize].0);
        }
        use MenuHit::*;
        for a in [FitScreen, ResetSize, PresentStart, PairAndroid, CableHelper, Forget, Setup, Report, OpenFile] {
            assert_eq!(all.iter().filter(|b| **b == Block::Action(a)).count(), 1, "{a:?}");
            assert!(!action_text(a, false, false, Switch::Off).0.is_empty(), "{a:?}");
        }
        for k in [MiniKey, PresentKey] {
            assert_eq!(all.iter().filter(|b| **b == Block::KeyRow(k)).count(), 1, "{k:?}");
        }
        for i in 0..KEYS_N as u8 {
            assert_eq!(all.iter().filter(|b| **b == Block::Key(i)).count(), 1, "Kürzel {i}");
        }
        for p in &PAGES[1..] {
            assert!(page_blocks(0).contains(&Block::Nav(*p)), "Seite {p} nicht erreichbar");
        }
        for row in [10u8, 11, 12] {
            assert_eq!(menu_rows()[row as usize].1.len(), 2);
            assert!(!toggle_info(row).1);
        }
    }

    #[test]
    fn menue_passt_und_ist_lesbar() {
        // iPhone, quadratisches Duo innen und iPad, hochkant und quer
        for (aspect, pw) in [(2.167f32, 370.0f32), (1.44, 540.0), (1.33, 560.0)] {
            for landscape in [false, true] {
                let shape = Shape { aspect, ..Shape::DEFAULT };
                let (w, h) = Layout::window_size(1.0, pw, shape.ratio(), landscape);
                let mut l = Layout::new(w, h, 1.0, pw, shape, landscape, false, false);
                l.menu = true;
                for page in PAGES.into_iter().chain([PAGE_SETUP]) {
                    l.menu_page = page;
                    let g = l.menu_geo();
                    let area = l.menu_area();
                    assert!(g.panel.left >= area.left - 0.5 && g.panel.right <= area.right + 0.5, "Seite {page}");
                    assert!(g.panel.top >= area.top - 0.5 && g.panel.bottom <= area.bottom + 0.5, "Seite {page}");
                    // Schrift mindestens etwa 10 px bei 100 % (früher rutschte sie auf rund 6 px)
                    assert!(g.u >= 0.7, "Seite {page}, {aspect}, quer={landscape}: {}", g.u);
                    for (hit, r) in &g.hits {
                        assert!(r.right > r.left && r.bottom > r.top, "{hit:?}");
                        assert!(r.left >= g.panel.left && r.right <= g.panel.right && r.bottom <= g.panel.bottom, "{hit:?}");
                        let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
                        assert_eq!(l.menu_at(cx, cy), Some(*hit), "verdeckt auf Seite {page}");
                    }
                }
            }
        }
    }

    #[test]
    fn menue_ganz_mit_der_tastatur() {
        let shape = Shape { aspect: 2.167, ..Shape::DEFAULT };
        let (w, h) = Layout::window_size(1.0, 370.0, shape.ratio(), false);
        let mut l = Layout::new(w, h, 1.0, 370.0, shape, false, false, false);
        l.menu = true;
        let mut chosen = [0u8; MENU_N];
        chosen[0] = 2;
        for page in PAGES.into_iter().chain([PAGE_SETUP]) {
            l.menu_page = page;
            let stops = l.menu_stops(&chosen);
            // reihum erreicht man alles genau einmal, rückwärts genauso
            let (mut a, mut b) = (None, None);
            let mut fwd = vec![];
            let mut rev = vec![];
            for _ in 0..stops.len() {
                a = l.menu_step_focus(a, &chosen, false);
                b = l.menu_step_focus(b, &chosen, true);
                fwd.push(a.unwrap());
                rev.push(b.unwrap());
            }
            rev.reverse();
            assert_eq!(fwd, stops);
            assert_eq!(rev, stops);
            for (hit, _) in l.menu_items() {
                let ok = stops.contains(&hit) || matches!(hit, MenuHit::Choice(r, _) if stops.iter().any(|s| matches!(s, MenuHit::Choice(x, _) if *x == r)));
                assert!(ok, "{hit:?} auf Seite {page} nicht erreichbar");
            }
            assert_eq!(stops.last(), Some(&MenuHit::Close));
        }
        l.menu_page = PAGE_PICTURE;
        assert_eq!(l.menu_side(MenuHit::Choice(0, 2), true), None);
        assert_eq!(l.menu_side(MenuHit::Choice(0, 2), false), Some(MenuHit::Choice(0, 1)));
        assert_eq!(l.menu_side(MenuHit::Choice(0, 0), false), None);
        assert_eq!(l.menu_side(MenuHit::Close, true), None);
    }

    #[test]
    fn leistungsanzeige_schrift() {
        // dezent: höchstens 12 px (bei 100 %), im Mini-Modus kleiner
        let normal = perf_font_size(360.0, 1.0, false);
        let mini = perf_font_size(360.0, 1.0, true);
        assert!((8.5..=12.0).contains(&normal));
        assert!(mini < normal);
        assert_eq!(perf_font_size(4000.0, 1.0, false), 12.0);
        assert_eq!(perf_font_size(4000.0, 2.0, false), 24.0);
    }
}
