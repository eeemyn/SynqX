//! Einstellungsmenü, Tastenkürzel-Seite und Einrichtungshilfe (Linux).
//!
//! Seiten und Reihenfolge wie unter Windows (Übersicht, Bild, Fenster & Modi, Allgemein, Verbindung,
//! Tastenkürzel, Hilfe), dargestellt als dunkle Glas-Karte über dem Handy-Bildschirm.

use egui::{pos2, vec2, Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui};

use airplay::lang::{english, tr};

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Close,
    /// Auswahl: (Zeile, Option) – Zeilen wie unter Windows (MENU_ROWS)
    Choice(u8, u8),
    Color(usize),
    Name(String),
    Forget,
    PairAndroid,
    OpenFile,
    OpenFolder,
    ResetSize,
    FitScreen,
    Page(u8),
    MiniKey,
    /// Präsentationsmodus starten / beenden
    PresentStart,
    /// Tastenkürzel für den Präsentationsmodus neu festlegen
    PresentKey,
    Setup,
    Report,
    SetupBack,
    SetupNext,
}

#[derive(Clone, Debug)]
pub struct MenuState {
    /// 0 = Übersicht, 1 = Tastenkürzel, 2 = Einrichtungshilfe, 3..7 = Unterseiten (`PAGE_*`)
    pub page: u8,
    pub name: String,
    pub note: String,
    /// wartet auf ein neues Tastenkürzel (für den Mini-Modus bzw. mit `capture_present` für die Präsentation)
    pub capture: bool,
    /// das Kürzel, auf das gewartet wird, ist das des Präsentationsmodus
    pub capture_present: bool,
    pub step: u8,
}

/// Was das Menü anzeigen soll (aus dem App-Zustand)
pub struct Info<'a> {
    pub chosen: [u8; ROWS_N],
    pub model: Option<&'a str>,
    pub colors: Vec<(&'a str, u32)>,
    pub color: Option<&'a str>,
    pub mini_key: String,
    /// Tastenkürzel des Präsentationsmodus (Anzeige, z. B. „Strg + P“)
    pub present_key: String,
    /// Präsentationsmodus ist an (Zeile heißt dann „Präsentation beenden“)
    pub present_on: bool,
    /// eingestellter Name
    pub name: String,
    /// Name, unter dem der PC am iPhone steht (weicht ab, wenn ein anderer PC genauso heißt)
    pub airplay_name: String,
    pub has_android: bool,
    /// Android wurde getrennt: Die Koppeln-Zeile heißt dann „Android wieder verbinden“
    pub android_paused: bool,
}

pub const PAGE_KEYS: u8 = 1;
pub const PAGE_SETUP: u8 = 2;
const PAGE_PICTURE: u8 = 3;
const PAGE_WINDOW: u8 = 4;
const PAGE_GENERAL: u8 = 5;
const PAGE_CONNECT: u8 = 6;
const PAGE_HELP: u8 = 7;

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

pub const SETUP_STEPS: u8 = 3;

/// Anzahl der Zeilen mit Auswahlknöpfen (die ersten 9 kommen aus `Settings::menu_choices`)
pub const ROWS_N: usize = 13;

const ROWS_DE: [(&str, &[&str]); ROWS_N] = [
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
const ROWS_EN: [(&str, &[&str]); ROWS_N] = [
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

fn rows() -> &'static [(&'static str, &'static [&'static str]); ROWS_N] {
    if english() {
        &ROWS_EN
    } else {
        &ROWS_DE
    }
}

/// Tastenkürzel: (was es macht, Taste). `mini`/`present` = gewählte Kürzel für Mini- und Präsentationsmodus.
pub fn shortcuts(mini: &str, present: &str) -> Vec<(&'static str, String)> {
    let ctrl = tr("Strg", "Ctrl");
    vec![
        (tr("Pause / Fortsetzen", "Pause / resume"), tr("Leertaste", "Space").into()),
        (tr("Lautstärke", "Volume"), "↑ ↓".into()),
        (tr("Ton an / aus", "Mute / unmute"), "M".into()),
        (tr("Größer / kleiner", "Bigger / smaller"), format!("{ctrl} + {}", tr("Mausrad", "Wheel"))),
        (tr("An Bildschirm anpassen", "Fit to screen"), format!("{ctrl} + F")),
        (tr("Größe zurücksetzen", "Reset size"), format!("{ctrl} + 0")),
        (tr("Vollbild", "Full screen"), tr("F11 · Doppelklick", "F11 · Double-click").into()),
        (tr("Mini-Modus", "Mini mode"), mini.to_string()),
        (tr("Mini-Modus verlassen", "Exit mini mode"), tr("Doppelklick", "Double-click").into()),
        (tr("Präsentationsmodus", "Presentation mode"), present.to_string()),
        (tr("Leistungsanzeige", "Performance overlay"), format!("{ctrl} + I")),
        (tr("Immer im Vordergrund", "Always on top"), format!("{ctrl} + T")),
        (tr("Einstellungen", "Settings"), format!("{ctrl} + ,")),
        (tr("Modus oder Menü verlassen", "Exit mode or menu"), "Esc".into()),
    ]
}

const PANEL: Color32 = Color32::from_rgba_premultiplied(26, 26, 30, 240);
const CARD: Color32 = Color32::from_rgba_premultiplied(48, 48, 54, 255);
const BLUE: Color32 = Color32::from_rgb(0x0a, 0x84, 0xff);

fn header(ui: &mut Ui, t: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(t).size(12.0).color(Color32::from_gray(150)));
    ui.add_space(2.0);
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new().fill(CARD).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
}

/// Segment-Auswahl wie bei iOS; gibt die neu gewählte Option zurück
fn segments(ui: &mut Ui, opts: &[&str], chosen: u8) -> Option<u8> {
    let mut pick = None;
    let w = ui.available_width();
    let h = 28.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter().rect_filled(rect, 8.0, Color32::from_rgb(28, 28, 32));
    let n = opts.len().max(1) as f32;
    let cw = (w - 4.0) / n;
    for (i, o) in opts.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left() + 2.0 + cw * i as f32, rect.top() + 2.0), vec2(cw, h - 4.0));
        let resp = ui.interact(r, ui.scope_id().with(("seg", o, i)), Sense::click());
        let on = chosen as usize == i;
        if on {
            ui.painter().rect_filled(r, 6.0, Color32::from_rgb(92, 92, 100));
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 6.0, Color32::from_rgb(52, 52, 58));
        }
        let size = if o.chars().count() > 12 { 10.5 } else { 12.0 };
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, *o, FontId::proportional(size), Color32::WHITE);
        if resp.clicked() && !on {
            pick = Some(i as u8);
        }
    }
    pick
}

/// Weiße Beschriftung links in der Zeile; wird kleiner, wenn sie breiter als `max` ist (sonst läge sie unter dem
/// Schalter oder der Taste rechts – je nach Schriftart des Systems)
fn fitted_label(ui: &Ui, row: Rect, label: &str, max: f32) {
    let g = |size: f32| ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(size), Color32::WHITE);
    let mut galley = g(14.0);
    if galley.size().x > max {
        galley = g((14.0 * max / galley.size().x).max(9.0));
    }
    ui.painter().galley(pos2(row.left(), row.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
}

/// Schalter (iOS-Stil); gibt true zurück, wenn umgeschaltet wurde
fn switch(ui: &mut Ui, label: &str, on: bool) -> bool {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let rect = Rect::from_min_size(pos2(row.right() - 44.0, row.center().y - 13.0), vec2(44.0, 26.0));
    let resp = ui.interact(rect, ui.scope_id().with(label), Sense::click());
    fitted_label(ui, row, label, row.width() - 54.0);
    let t = ui.ctx().animate_bool(resp.id, on);
    let bg = Color32::from_rgb(60, 60, 66).lerp_to_gamma(Color32::from_rgb(0x30, 0xd1, 0x58), t);
    ui.painter().rect_filled(rect, 13.0, bg);
    ui.painter().circle_filled(pos2(rect.left() + 13.0 + t * 18.0, rect.center().y), 11.0, Color32::WHITE);
    resp.clicked()
}

fn row_button(ui: &mut Ui, label: &str) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect.expand2(vec2(6.0, 0.0)), 6.0, Color32::from_white_alpha(14));
    }
    ui.painter().text(pos2(rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(14.0), BLUE);
    resp.clicked()
}

/// Zeile mit weißer Beschriftung; rechts eine Taste als Kapsel (blau, solange auf ein neues Kürzel gewartet wird)
/// oder, ohne Taste, ein Pfeil zur Unterseite
fn value_row(ui: &mut Ui, label: &str, key: Option<(&str, bool)>) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect.expand2(vec2(6.0, 0.0)), 6.0, Color32::from_white_alpha(14));
    }
    match key {
        Some((t, active)) => {
            let g = ui.painter().layout_no_wrap(t.to_string(), FontId::proportional(12.0), if active { Color32::from_rgb(0x64, 0xb5, 0xff) } else { Color32::WHITE });
            let r = Rect::from_min_max(pos2(rect.right() - g.size().x - 16.0, rect.center().y - 12.0), pos2(rect.right(), rect.center().y + 12.0));
            ui.painter().rect_filled(r, 6.0, if active { Color32::from_rgb(28, 58, 94) } else { Color32::from_rgb(70, 70, 78) });
            ui.painter().galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
            fitted_label(ui, rect, label, r.left() - rect.left() - 10.0);
        }
        None => {
            fitted_label(ui, rect, label, rect.width() - 20.0);
            let c = pos2(rect.right() - 4.0, rect.center().y);
            let s = Stroke::new(1.8, Color32::from_gray(130));
            ui.painter().line_segment([c + vec2(-4.5, -4.5), c], s);
            ui.painter().line_segment([c, c + vec2(-4.5, 4.5)], s);
        }
    }
    resp.clicked()
}

const MENU_ID: &str = "synqx-menu";

/// Ebene, auf der das Menü liegt (für die Minimier-Animation)
pub fn layer_id() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::unique(MENU_ID))
}

/// Menü zeichnen. Gibt die gewählten Aktionen und das Rechteck der Karte zurück.
pub fn show(ctx: &egui::Context, area: Rect, m: &mut MenuState, info: &Info, alpha: f32) -> (Vec<Action>, Rect) {
    let mut acts = vec![];
    let width = 330.0f32
    .min(area.width() - 8.0)
    .max(160.0);
    let max_h = (area.height() - 8.0).max(120.0);
    let resp = egui::Area::new(egui::Id::unique(MENU_ID))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(area.center().x - width / 2.0, area.top() + 4.0))
        .show(ctx, |ui| {
            ui.set_opacity(alpha);
            ui.set_max_width(width);
            // egui merkt sich sonst die Höhe der vorigen (kürzeren) Seite und schneidet die neue ab
            ui.set_max_height(max_h);
            Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0, Color32::from_white_alpha(30)))
                .corner_radius(CornerRadius::same(18))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(width - 28.0);
                    ui.style_mut().visuals.override_text_color = Some(Color32::WHITE);
                    // Kopf: Titel, links „Zurück“, rechts ×
                    ui.horizontal(|ui| {
                        if m.page != 0 && m.page != PAGE_SETUP && ui.add(egui::Label::new(RichText::new("‹ ").size(20.0).color(BLUE)).sense(Sense::click())).clicked() {
                            acts.push(Action::Page(0));
                        }
                        ui.label(RichText::new(page_title(m.page)).size(20.0).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 13.0, Color32::from_white_alpha(if resp.hovered() { 50 } else { 30 }));
                            let k = 4.5;
                            let s = Stroke::new(1.6, Color32::from_gray(220));
                            ui.painter().line_segment([r.center() + vec2(-k, -k), r.center() + vec2(k, k)], s);
                            ui.painter().line_segment([r.center() + vec2(k, -k), r.center() + vec2(-k, k)], s);
                            if resp.clicked() {
                                acts.push(Action::Close);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let inner_h = max_h - 70.0;
                    egui::ScrollArea::vertical().max_height(inner_h.max(80.0)).auto_shrink([false, true]).show(ui, |ui| match m.page {
                        PAGE_KEYS => keys_page(ui, info),
                        PAGE_SETUP => setup_page(ui, m, info, &mut acts),
                        _ => settings_page(ui, m, info, &mut acts),
                    });
                    if !m.note.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(&m.note).size(12.0).color(Color32::from_gray(190)));
                    }
                });
        });
    (acts, resp.response.rect)
}

fn settings_page(ui: &mut Ui, m: &mut MenuState, info: &Info, acts: &mut Vec<Action>) {
    match m.page {
        PAGE_PICTURE => picture_page(ui, info, acts),
        PAGE_WINDOW => window_page(ui, m, info, acts),
        PAGE_GENERAL => general_page(ui, info, acts),
        PAGE_CONNECT => connect_page(ui, info, acts),
        PAGE_HELP => help_page(ui, acts),
        _ => overview_page(ui, m, info, acts),
    }
}

fn overview_page(ui: &mut Ui, m: &mut MenuState, info: &Info, acts: &mut Vec<Action>) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(tr("Name", "Name"));
            let r = ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(f32::INFINITY).char_limit(40));
            if m.name.contains(',') {
                m.name = m.name.replace(',', "");
            }
            if m.name.len() > airplay::NAME_BYTES {
                m.name = airplay::fit_name(&m.name).into();
            }
            if r.lost_focus() {
                let n = m.name.trim().to_string();
                if !n.is_empty() && n != info.name {
                    acts.push(Action::Name(n));
                }
            }
        });
        ui.separator();
        match (info.model, info.colors.is_empty()) {
            (Some(name), false) => {
                ui.label(RichText::new(format!("{} {name}", tr("Rahmen:", "Frame:"))).size(12.0).color(Color32::from_gray(170)));
                ui.horizontal_wrapped(|ui| {
                    for (i, (cname, rgb)) in info.colors.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                        let c = Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, *rgb as u8);
                        ui.painter().circle_filled(r.center(), 11.0, c);
                        if info.color == Some(*cname) {
                            ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(2.0, BLUE));
                        }
                        if resp.on_hover_text(*cname).clicked() {
                            acts.push(Action::Color(i));
                        }
                    }
                });
            }
            _ => {
                ui.label(RichText::new(tr("Passend zum Gerät, sobald es verbunden ist", "Matches your device once connected")).size(12.0).color(Color32::from_gray(170)));
            }
        }
    });
    for group in [&[PAGE_PICTURE, PAGE_WINDOW, PAGE_GENERAL, PAGE_CONNECT][..], &[PAGE_KEYS, PAGE_HELP]] {
        ui.add_space(12.0);
        card(ui, |ui| {
            for (i, &p) in group.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                if value_row(ui, page_title(p), None) {
                    acts.push(Action::Page(p));
                }
            }
        });
    }
    ui.add_space(6.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(format!("SynqX {}", crate::update::VERSION)).size(11.0).color(Color32::from_gray(120))));
}

/// Beschriftung mit Auswahlknöpfen (Zeile aus `rows`)
fn choice(ui: &mut Ui, row: u8, info: &Info, acts: &mut Vec<Action>) {
    let (label, opts) = rows()[row as usize];
    ui.label(label);
    if let Some(o) = segments(ui, opts, info.chosen[row as usize]) {
        acts.push(Action::Choice(row, o));
    }
    ui.add_space(4.0);
}

/// Schalter für eine Zeile mit zwei Optionen; `on` = Option, bei der er an ist
fn toggle(ui: &mut Ui, row: u8, label: &str, on: u8, info: &Info, acts: &mut Vec<Action>) {
    let c = info.chosen[row as usize];
    if switch(ui, label, c == on) {
        acts.push(Action::Choice(row, if c == 0 { 1 } else { 0 }));
    }
}

fn picture_page(ui: &mut Ui, info: &Info, acts: &mut Vec<Action>) {
    header(ui, tr("Qualität", "Quality"));
    card(ui, |ui| {
        for row in [0u8, 1, 7] {
            choice(ui, row, info, acts);
        }
    });
    header(ui, tr("Wiedergabe", "Playback"));
    card(ui, |ui| {
        choice(ui, 2, info, acts);
        toggle(ui, 12, rows()[12].0, 1, info, acts);
        toggle(ui, 10, rows()[10].0, 1, info, acts);
    });
}

fn window_page(ui: &mut Ui, m: &MenuState, info: &Info, acts: &mut Vec<Action>) {
    let waiting = tr("Taste drücken …", "Press keys …");
    header(ui, tr("Fenster", "Window"));
    card(ui, |ui| {
        if row_button(ui, tr("An Bildschirm anpassen", "Fit to screen")) {
            acts.push(Action::FitScreen);
        }
        if row_button(ui, tr("Fenstergröße zurücksetzen", "Reset window size")) {
            acts.push(Action::ResetSize);
        }
        toggle(ui, 11, rows()[11].0, 1, info, acts);
        let active = m.capture && !m.capture_present;
        if value_row(ui, tr("Mini-Modus", "Mini mode"), Some((if active { waiting } else { &info.mini_key }, active))) {
            acts.push(Action::MiniKey);
        }
    });
    header(ui, tr("Präsentation", "Presentation"));
    card(ui, |ui| {
        let label = if info.present_on { tr("Präsentation beenden", "Exit presentation") } else { tr("Präsentation starten", "Start presentation") };
        if row_button(ui, label) {
            acts.push(Action::PresentStart);
        }
        let active = m.capture && m.capture_present;
        if value_row(ui, tr("Tastenkürzel", "Shortcut"), Some((if active { waiting } else { &info.present_key }, active))) {
            acts.push(Action::PresentKey);
        }
        choice(ui, 9, info, acts);
    });
}

fn general_page(ui: &mut Ui, info: &Info, acts: &mut Vec<Action>) {
    header(ui, tr("Drehen", "Rotation"));
    card(ui, |ui| {
        choice(ui, 3, info, acts);
        toggle(ui, 4, tr("Fotos & Videos passend drehen", "Rotate photos & videos to fit"), 1, info, acts);
    });
    header(ui, "App");
    card(ui, |ui| {
        choice(ui, 8, info, acts);
        toggle(ui, 6, tr("Nach Updates suchen", "Check for updates"), 0, info, acts);
    });
}

fn connect_page(ui: &mut Ui, info: &Info, acts: &mut Vec<Action>) {
    header(ui, tr("iPhone und iPad", "iPhone and iPad"));
    card(ui, |ui| {
        toggle(ui, 5, tr("PIN beim ersten Verbinden", "PIN on first connection"), 0, info, acts);
        if row_button(ui, tr("Gekoppelte Geräte vergessen", "Forget paired devices")) {
            acts.push(Action::Forget);
        }
    });
    if info.has_android {
        header(ui, "Android");
        card(ui, |ui| {
            let pair = if info.android_paused { tr("Android wieder verbinden", "Reconnect Android") } else { tr("Android kabellos koppeln …", "Pair Android wirelessly …") };
            if row_button(ui, pair) {
                acts.push(Action::PairAndroid);
            }
        });
    }
}

fn help_page(ui: &mut Ui, acts: &mut Vec<Action>) {
    header(ui, tr("Einrichtung", "Setup"));
    card(ui, |ui| {
        if row_button(ui, tr("Einrichtungshilfe anzeigen", "Show setup guide")) {
            acts.push(Action::Setup);
        }
    });
    header(ui, tr("Fehlersuche", "Troubleshooting"));
    card(ui, |ui| {
        for (label, a) in [
            (tr("Fehlerbericht erstellen …", "Create error report …"), Action::Report),
            (tr("Einstellungsdatei öffnen", "Open settings file"), Action::OpenFile),
            (tr("Protokoll-Ordner öffnen", "Open log folder"), Action::OpenFolder),
        ] {
            if row_button(ui, label) {
                acts.push(a);
            }
        }
    });
}

fn keys_page(ui: &mut Ui, info: &Info) {
    card(ui, |ui| {
        for (i, (what, key)) in shortcuts(&info.mini_key, &info.present_key).iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            let g = ui.painter().layout_no_wrap(key.clone(), FontId::proportional(12.0), Color32::WHITE);
            let r = Rect::from_min_max(pos2(row.right() - g.size().x - 16.0, row.center().y - 10.5), pos2(row.right(), row.center().y + 10.5));
            ui.painter().rect_filled(r, 6.0, Color32::from_rgb(70, 70, 78));
            ui.painter().galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
            fitted_label(ui, row, what, r.left() - row.left() - 10.0);
        }
    });
}

/// Einrichtungshilfe für Linux: gleiches Netz, Firewall, am iPhone verbinden
fn setup_page(ui: &mut Ui, m: &mut MenuState, info: &Info, acts: &mut Vec<Action>) {
    let (title, text) = match m.step {
        0 => (
            tr("1  Gleiches Netzwerk", "1  Same network"),
            tr(
                "iPhone/iPad und Computer müssen im selben WLAN sein (oder das iPhone per USB-Kabel mit eingeschaltetem „Persönlicher Hotspot“).\n\nGast-WLANs und manche Firmen-Netze blockieren die Gerätesuche.",
                "iPhone/iPad and computer must be on the same Wi-Fi (or the iPhone on a USB cable with “Personal Hotspot” turned on).\n\nGuest Wi-Fi and some company networks block device discovery.",
            )
            .to_string(),
        ),
        1 => (
            tr("2  Firewall", "2  Firewall"),
            tr(
                "Ist eine Firewall aktiv (z. B. ufw oder firewalld), braucht AirPlay die Ports 5353/UDP (Gerätesuche), 7000–7100/TCP und UDP.\n\nBeispiel ufw:\nsudo ufw allow 5353/udp\nsudo ufw allow 7000:7100/tcp\nsudo ufw allow 7000:7100/udp",
                "If a firewall is active (e.g. ufw or firewalld), AirPlay needs ports 5353/UDP (discovery), 7000–7100/TCP and UDP.\n\nExample ufw:\nsudo ufw allow 5353/udp\nsudo ufw allow 7000:7100/tcp\nsudo ufw allow 7000:7100/udp",
            )
            .to_string(),
        ),
        _ => (
            tr("3  Am iPhone/iPad verbinden", "3  Connect on iPhone/iPad"),
            if english() {
                format!("Open Control Center → Screen Mirroring → “{}”.\n\nOn first connection the device asks for the PIN shown here.", info.airplay_name)
            } else {
                format!("Kontrollzentrum öffnen → Bildschirmsynchronisierung → „{}“.\n\nBeim ersten Verbinden fragt das Gerät nach der PIN, die hier erscheint.", info.airplay_name)
            },
        ),
    };
    card(ui, |ui| {
        ui.label(RichText::new(title).size(16.0).strong());
        ui.add_space(6.0);
        ui.label(RichText::new(text).size(13.0).color(Color32::from_gray(210)));
    });
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if m.step > 0 && ui.button(tr("Zurück", "Back")).clicked() {
            acts.push(Action::SetupBack);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let last = m.step + 1 >= SETUP_STEPS;
            let t = if last { tr("Fertig", "Done") } else { tr("Weiter", "Next") };
            if ui.add(egui::Button::new(RichText::new(t).color(Color32::WHITE)).fill(BLUE)).clicked() {
                acts.push(Action::SetupNext);
            }
            ui.label(RichText::new(format!("{} / {SETUP_STEPS}", m.step + 1)).color(Color32::from_gray(150)));
        });
    });
}
