//! App-Zustand und Ablauf von SynqX für macOS und Linux.
//!
//! Entspricht `crates/app/src/main.rs` (Windows): gleiche Verbindungslogik (AirPlay-Dienst,
//! Android, H.265 per USB-Kabel, Glättung gegen WLAN-Ruckler, Foto-Modus, Mini-Modus),
//! nur Fenster, Grafik und Dekodieren laufen über egui/winit und FFmpeg.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use airplay::lang::{english, tr};
use egui::{pos2, vec2, CursorIcon, Event, Key, Pos2, Rect, ResizeDirection, TextureHandle, TextureOptions, Vec2, ViewportCommand};

use crate::menu::{self, Action, MenuState};
use crate::settings::{self, Settings};
use crate::ui::{self, Button, Hit, Layout, Shape, Style};
use crate::video::{self, Cmd, Note};
use crate::{anim, bericht, modelle, sys, update};

/// Ereignisse vom Android-Handy tragen diese Kennung statt der AirPlay-Generation
const ANDROID_GEN: u32 = u32::MAX;
/// kleinste Handybreite in Punkten
const MIN_PW: f32 = 90.0;

struct Anim {
    from: f32,
    to: f32,
    start: Instant,
    dur: f32,
}

impl Anim {
    fn value(&self) -> (f32, bool) {
        let t = (self.start.elapsed().as_secs_f32() / self.dur).min(1.0);
        // easeInOutCubic
        let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
        (self.from + (self.to - self.from) * e, t >= 1.0)
    }
}

/// Alle Federn der Oberfläche (siehe ui::Fx)
struct FxSprings {
    hover: [anim::Spring; ui::NB],
    press: [anim::Spring; ui::NB],
    tl: anim::Spring,
    collapse: anim::Spring,
    pause: anim::Spring,
    volume: anim::Spring,
    menu: anim::Spring,
    video_in: anim::Spring,
    intro: anim::Spring,
    tip: anim::Spring,
}

impl FxSprings {
    fn new() -> Self {
        let z = anim::Spring::new(0.0);
        FxSprings {
            hover: [z; ui::NB],
            press: [z; ui::NB],
            tl: z,
            collapse: z,
            pause: z,
            volume: anim::Spring::new(0.8),
            menu: z,
            video_in: z,
            intro: z,
            tip: z,
        }
    }

    fn values(&self) -> ui::Fx {
        ui::Fx {
            hover: self.hover.map(|s| s.v),
            press: self.press.map(|s| s.v),
            tl: self.tl.v,
            collapse: self.collapse.v,
            pause: self.pause.v,
            volume: self.volume.v,
            menu: self.menu.v,
            video_in: self.video_in.v,
            intro: self.intro.v,
            tip: self.tip.v,
        }
    }
}

/// Sprache festlegen: Einstellung, sonst die Systemsprache (Deutsch für deutschsprachige Systeme, sonst Englisch)
pub fn apply_language(settings: &Settings) {
    let en = match settings.lang {
        1 => false,
        2 => true,
        _ => !sys::system_german(),
    };
    airplay::lang::set_english(en);
}

/// Zeile ins app.log schreiben (für Hintergrund-Threads)
pub fn log_line(dir: &std::path::Path, msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("app.log")) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "[{t}] {msg}");
    }
}

/// Rahmen für eine Modellkennung: exakte Maße und gespeicherte Farbe, sonst Bauform aus der Kennung.
pub fn model_shape(id: &str, settings: &Settings, aspect: f32) -> Shape {
    match modelle::finden(id) {
        Some(m) => {
            let color = settings
                .color_for(id)
                .and_then(|name| m.farben.iter().find(|f| f.name == name))
                .or(m.farben.first())
                .copied();
            Shape { style: m.style, aspect: m.aussen.aspect(), model: Some(m), inner: false, color }
        }
        None => Shape { style: Style::from_model(id), aspect, model: None, inner: false, color: None },
    }
}

// ---------------------------------------------------------------------------
// Tasten: egui-Tasten ↔ Windows-Tastencodes (so bleibt einstellungen.txt auf allen Systemen gleich)
// ---------------------------------------------------------------------------

const KEYS: &[(Key, u16)] = &[
    (Key::Backspace, 0x08),
    (Key::Tab, 0x09),
    (Key::Enter, 0x0D),
    (Key::Escape, 0x1B),
    (Key::Space, 0x20),
    (Key::PageUp, 0x21),
    (Key::PageDown, 0x22),
    (Key::End, 0x23),
    (Key::Home, 0x24),
    (Key::ArrowLeft, 0x25),
    (Key::ArrowUp, 0x26),
    (Key::ArrowRight, 0x27),
    (Key::ArrowDown, 0x28),
    (Key::Insert, 0x2D),
    (Key::Delete, 0x2E),
    (Key::Semicolon, 0xBA),
    (Key::Equals, 0xBB),
    (Key::Plus, 0xBB),
    (Key::Comma, 0xBC),
    (Key::Minus, 0xBD),
    (Key::Period, 0xBE),
    (Key::Slash, 0xBF),
    (Key::Backtick, 0xC0),
    (Key::OpenBracket, 0xDB),
    (Key::Backslash, 0xDC),
    (Key::CloseBracket, 0xDD),
    (Key::Quote, 0xDE),
];

pub fn vk_from_key(k: Key) -> Option<u16> {
    let name = k.name();
    // Buchstaben und Ziffern: Name ist genau ein Zeichen
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphanumeric() {
            return Some(c.to_ascii_uppercase() as u16);
        }
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x6F + n);
        }
    }
    KEYS.iter().find(|(key, _)| *key == k).map(|(_, vk)| *vk)
}

fn vk_label(vk: u16) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x20 => tr("Leertaste", "Space").into(),
        0x0D => if cfg!(target_os = "macos") { "↩".into() } else { "Enter".into() },
        0x1B => "Esc".into(),
        0x09 => "Tab".into(),
        0x08 => "⌫".into(),
        0x21 => tr("Bild auf", "Page Up").into(),
        0x22 => tr("Bild ab", "Page Down").into(),
        0x23 => tr("Ende", "End").into(),
        0x24 => tr("Pos1", "Home").into(),
        0x25 => "←".into(),
        0x26 => "↑".into(),
        0x27 => "→".into(),
        0x28 => "↓".into(),
        0x2D => tr("Einfg", "Insert").into(),
        0x2E => tr("Entf", "Delete").into(),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDB => "[".into(),
        0xDC => "\\".into(),
        0xDD => "]".into(),
        0xDE => "'".into(),
        _ => format!("#{vk}"),
    }
}

/// Name eines Tastenkürzels für die Anzeige, z. B. „Strg + M“ bzw. „⌘ + M“ auf dem Mac
pub fn key_name((mods, vk): (u8, u16)) -> String {
    let mac = cfg!(target_os = "macos");
    let mut parts: Vec<String> = vec![];
    if mods & settings::MOD_CTRL != 0 {
        parts.push(if mac { "⌘".into() } else { tr("Strg", "Ctrl").into() });
    }
    if mods & settings::MOD_SHIFT != 0 {
        parts.push(if mac { "⇧".into() } else { tr("Umschalt", "Shift").into() });
    }
    if mods & settings::MOD_ALT != 0 {
        parts.push(if mac { "⌥".into() } else { "Alt".into() });
    }
    parts.push(vk_label(vk));
    parts.join(" + ")
}

/// Umschalttasten als Bits. MOD_CTRL ist auf dem Mac die Befehlstaste (⌘), sonst Strg.
fn mods_bits(m: egui::Modifiers) -> u8 {
    let ctrl = if cfg!(target_os = "macos") { m.mac_cmd } else { m.ctrl };
    (if ctrl { settings::MOD_CTRL } else { 0 }) | (if m.shift { settings::MOD_SHIFT } else { 0 }) | (if m.alt { settings::MOD_ALT } else { 0 })
}

fn resize_dir(e: u8) -> Option<ResizeDirection> {
    Some(match e {
        1 => ResizeDirection::West,
        2 => ResizeDirection::East,
        4 => ResizeDirection::North,
        8 => ResizeDirection::South,
        5 => ResizeDirection::NorthWest,
        6 => ResizeDirection::NorthEast,
        9 => ResizeDirection::SouthWest,
        10 => ResizeDirection::SouthEast,
        _ => return None,
    })
}

fn resize_cursor(e: u8) -> CursorIcon {
    match e {
        1 | 2 => CursorIcon::ResizeHorizontal,
        4 | 8 => CursorIcon::ResizeVertical,
        5 | 10 => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

pub struct App {
    ctx: egui::Context,
    /// Breite des Handy-Körpers im Hochformat, in Punkten
    phone_w: f32,
    landscape: bool,
    angle: f32,
    last_size: (u32, u32),
    /// Foto-/Video-Modus von iOS: sichtbarer Ausschnitt ohne schwarze Ränder
    crop: Option<[f32; 4]>,
    menu: Option<MenuState>,
    menu_ghost: Option<MenuState>,
    /// Rechteck der Menükarte (für die Trefferprüfung)
    menu_rect: Option<Rect>,
    net_last: u64,
    connect_at: Option<Instant>,
    net_gap: f32,
    jitter_ns: f64,
    media_mode: bool,
    manual_rot: bool,
    tip: Option<(Button, Instant)>,
    tip_btn: Option<Button>,
    pressed: Option<Button>,
    fx: FxSprings,
    audio_session: bool,
    stat_start: Instant,
    stat_frames: u32,
    stat_gap: f32,
    stat_last: Option<Instant>,
    rot_anim: Option<Anim>,
    paused: bool,
    fullscreen: bool,
    saved_pw: f32,
    collapsed: bool,
    volume: f32,
    muted: bool,
    hover: bool,
    mouse: Pos2,
    bar_alpha: f32,
    last_frame: Instant,
    // ---- Verbindung ----
    settings: Settings,
    shape: Shape,
    events: Receiver<(u32, airplay::Event)>,
    event_tx: Sender<(u32, airplay::Event)>,
    generation: u32,
    audio_at: Arc<AtomicU64>,
    /// Bilder, die auf ihren Anzeigezeitpunkt warten: (Aufnahme-ns, Ankunft-ns, Daten)
    vq: VecDeque<(u64, u64, Vec<u8>)>,
    offs: VecDeque<(u64, i64)>,
    bridge: Option<airplay::Bridge>,
    android: Option<android::Watcher>,
    android_on: bool,
    android_blocked: bool,
    notice: Option<String>,
    pair_qr: Option<(usize, Vec<bool>)>,
    pair_note: Option<(String, String, Instant)>,
    restart_at: Option<Instant>,
    player: audio::Player,
    // ---- Video ----
    worker: video::Worker,
    /// Zähler: Bilder eines alten Decoders werden verworfen
    epoch: u32,
    /// offener Decoder (H.265?) im Video-Thread
    dec_hevc: Option<bool>,
    decoder_used: bool,
    decoder_failed: bool,
    /// neues Bild, wird beim nächsten Zeichnen hochgeladen
    pending_frame: Option<video::Frame>,
    texture: Option<TextureHandle>,
    /// angezeigtes Bild (Breite, Höhe)
    video: Option<(u32, u32)>,
    decode_err_at: Option<Instant>,
    pin: Option<(String, Instant)>,
    client_name: Option<String>,
    connected: bool,
    problem: Option<String>,
    update: update::Shared,
    stream_h265: bool,
    hevc_broken: bool,
    hevc_ok: bool,
    bridge_h265: bool,
    want_h265: bool,
    need_hevc: bool,
    h265_check: bool,
    awake: sys::Awake,
    // ---- Mini-Modus ----
    mini: bool,
    /// Mitte des Fensters vor dem Mini-Modus
    mini_saved: Option<Pos2>,
    mini_w: f32,
    stalled: bool,
    lost: Option<(String, Instant)>,
    banner: Option<(String, Option<Instant>)>,
    usb: Arc<AtomicBool>,
    usb_logged: bool,
    // ---- Fenster ----
    /// aktuelle Fenstergröße (Punkte)
    win: Vec2,
    /// Fensterrechteck auf dem Bildschirm (unter Wayland unbekannt)
    outer: Option<Rect>,
    monitor: Vec2,
    /// von uns angeforderte Fenstergröße, die noch nicht angekommen ist
    pending: Option<(Vec2, Instant)>,
    /// Fenster nach dem Ziehen auf das passende Seitenverhältnis bringen
    snap_at: Option<Instant>,
    /// Maustaste gedrückt: (Position, Treffer)
    press_at: Option<(Pos2, Hit)>,
    last_click: Option<(Instant, Pos2)>,
    started: bool,
    quitting: bool,
}

impl App {
    pub fn new(ctx: egui::Context, settings: Settings, phone_w: f32) -> Self {
        let (event_tx, events) = channel();
        let player = audio::Player::start();
        player.set_volume(settings.volume);
        let start_shape = settings.last_model.clone().map(|id| model_shape(&id, &settings, Shape::DEFAULT.aspect)).unwrap_or(Shape::DEFAULT);
        let wake_ctx = ctx.clone();
        let worker = video::Worker::start(move || wake_ctx.request_repaint());
        let hevc_ok = decoder::hevc_available();
        settings.log(&format!("Start ({}, H.265: {})", sys::os_version(), if hevc_ok { "ja" } else { "nein" }));
        Self {
            ctx,
            phone_w,
            landscape: false,
            angle: 0.0,
            last_size: (0, 0),
            crop: None,
            menu: None,
            menu_ghost: None,
            menu_rect: None,
            net_last: 0,
            connect_at: None,
            net_gap: 0.0,
            jitter_ns: 17_000_000.0,
            media_mode: false,
            manual_rot: false,
            tip: None,
            tip_btn: None,
            pressed: None,
            fx: FxSprings::new(),
            audio_session: false,
            stat_start: Instant::now(),
            stat_frames: 0,
            stat_gap: 0.0,
            stat_last: None,
            rot_anim: None,
            paused: false,
            fullscreen: false,
            saved_pw: 0.0,
            collapsed: false,
            volume: settings.volume,
            muted: false,
            hover: false,
            mouse: pos2(-1.0, -1.0),
            bar_alpha: 1.0,
            last_frame: Instant::now(),
            shape: start_shape,
            settings,
            events,
            event_tx,
            generation: 0,
            audio_at: Default::default(),
            vq: VecDeque::new(),
            offs: VecDeque::new(),
            bridge: None,
            android: None,
            android_on: false,
            android_blocked: false,
            notice: None,
            pair_qr: None,
            pair_note: None,
            restart_at: None,
            player,
            worker,
            epoch: 0,
            dec_hevc: None,
            decoder_used: false,
            decoder_failed: false,
            pending_frame: None,
            texture: None,
            video: None,
            decode_err_at: None,
            pin: None,
            client_name: None,
            connected: false,
            problem: None,
            update: Arc::new(Mutex::new(update::State::None)),
            stream_h265: false,
            hevc_broken: false,
            hevc_ok,
            bridge_h265: false,
            want_h265: false,
            need_hevc: false,
            h265_check: false,
            awake: sys::Awake::default(),
            mini: false,
            mini_saved: None,
            mini_w: 0.0,
            stalled: false,
            lost: None,
            banner: None,
            usb: Default::default(),
            usb_logged: false,
            win: Vec2::ZERO,
            outer: None,
            monitor: vec2(1440.0, 900.0),
            pending: None,
            snap_at: None,
            press_at: None,
            last_click: None,
            started: false,
            quitting: false,
        }
    }

    /// Erster Durchlauf: Dienste starten, Fenster passend setzen
    fn start(&mut self) {
        self.started = true;
        self.place_initial();
        self.start_bridge();
        self.start_android();
        let ctx = self.ctx.clone();
        sys::watch_usb(self.usb.clone(), move || ctx.request_repaint());
        if self.settings.updates {
            self.check_for_update();
        }
        if !self.settings.setup_done {
            self.open_setup();
        }
    }

    fn wake(&self) -> impl Fn() + Send + Sync + Clone + 'static {
        let ctx = self.ctx.clone();
        move || ctx.request_repaint()
    }

    fn layout(&self) -> Layout {
        let mut l = Layout::new(self.win.x, self.win.y, self.phone_w, self.shape, self.landscape, self.fullscreen, self.collapsed);
        l.menu = self.menu.is_some();
        l.update = self.video.is_none() && self.update_text().is_some();
        l.pair = self.pair_qr.is_some();
        if self.mini {
            l.set_mini();
        }
        l
    }

    fn window_size_for(&self, landscape: bool) -> Vec2 {
        let (w, h) = Layout::window_size(self.phone_w, self.shape.ratio(), landscape);
        vec2(w.round(), h.round())
    }

    // -----------------------------------------------------------------------
    // Fenster
    // -----------------------------------------------------------------------

    /// Ursprung des Bildschirms, auf dem das Fenster liegt (geschätzt: gleich große Bildschirme nebeneinander)
    fn monitor_origin(&self) -> Pos2 {
        let c = self.outer.map(|r| r.center()).unwrap_or(pos2(self.monitor.x / 2.0, self.monitor.y / 2.0));
        pos2((c.x / self.monitor.x).floor() * self.monitor.x, (c.y / self.monitor.y).floor() * self.monitor.y)
    }

    /// nutzbare Fläche: Bildschirm ohne Menüleiste/Dock bzw. Leisten (geschätzt)
    fn work_area(&self) -> Rect {
        let o = self.monitor_origin();
        let (top, bottom) = if cfg!(target_os = "macos") { (28.0, 70.0) } else { (32.0, 48.0) };
        Rect::from_min_max(pos2(o.x, o.y + top), pos2(o.x + self.monitor.x, o.y + self.monitor.y - bottom))
    }

    fn set_window(&mut self, size: Vec2, pos: Option<Pos2>) {
        let size = vec2(size.x.round().max(48.0), size.y.round().max(48.0));
        if let Some(p) = pos {
            self.ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(p.x.round(), p.y.round())));
            self.outer = Some(Rect::from_min_size(p, size));
        }
        if (size - self.win).length() > 0.5 {
            self.ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            self.pending = Some((size, Instant::now()));
        }
        self.ctx.request_repaint();
    }

    /// Fenstergröße ändern, Mittelpunkt bleibt
    fn resize_centered(&mut self, size: Vec2) {
        let pos = self.outer.map(|r| r.center() - size / 2.0);
        self.set_window(size, pos);
    }

    fn place_initial(&mut self) {
        let work = self.work_area();
        let fits_h = work.height();
        match self.settings.window {
            Some((_, _, pw)) => {
                self.phone_w = pw.clamp(120.0, 2000.0);
                let s = self.window_size_for(false);
                if s.y > fits_h {
                    self.phone_w *= fits_h * 0.9 / s.y;
                    let s = self.window_size_for(false);
                    self.resize_centered(s);
                } else if (s - self.win).length() > 0.5 {
                    self.resize_centered(s);
                }
            }
            None => {
                self.phone_w = (fits_h * 0.75) / self.shape.ratio();
                let s = self.window_size_for(false);
                self.set_window(s, Some(work.center() - s / 2.0));
            }
        }
    }

    /// Fenstergröße zurücksetzen: Handy ca. 75 % der Bildschirmhöhe, mittig
    fn reset_size(&mut self) {
        if self.mini {
            self.exit_mini();
        }
        if self.fullscreen {
            self.toggle_fullscreen();
        }
        let work = self.work_area();
        let (ww, wh) = (work.width(), work.height());
        let r = self.shape.ratio();
        self.phone_w = if self.landscape { (ww * 0.7).min(wh * 0.75 * r) / r } else { (wh * 0.75) / r };
        let s = self.window_size_for(self.landscape);
        self.set_window(s, Some(work.center() - s / 2.0));
        self.save_window();
        self.settings.log("Fenstergröße zurückgesetzt");
    }

    /// An Bildschirm anpassen: Handy so groß wie möglich, mittig
    fn fit_screen(&mut self) {
        if self.mini {
            self.exit_mini();
        }
        if self.fullscreen {
            self.toggle_fullscreen();
        }
        let work = self.work_area();
        self.phone_w = Layout::phone_w_from_window(work.width(), work.height(), self.shape.ratio(), self.landscape);
        let s = self.window_size_for(self.landscape);
        let s = vec2(s.x.min(work.width()), s.y.min(work.height()));
        self.set_window(s, Some(work.center() - s / 2.0));
        self.save_window();
        self.settings.log("An Bildschirm angepasst");
    }

    /// Fensterposition und Handygröße für den nächsten Start merken (immer hochkant gespeichert)
    fn save_window(&mut self) {
        if self.mini {
            self.save_mini();
        } else if !self.fullscreen {
            let s = self.window_size_for(false);
            let (x, y) = match self.outer {
                Some(r) => ((r.center().x - s.x / 2.0) as i32, (r.center().y - s.y / 2.0) as i32),
                None => (0, 0),
            };
            self.settings.window = Some((x, y, self.phone_w));
        }
        self.settings.volume = self.volume;
        self.settings.save();
    }

    fn toggle_rotation(&mut self) {
        if self.mini {
            self.landscape = !self.landscape;
            self.angle = if self.landscape { self.settings.turn } else { 0.0 };
            self.rot_anim = None;
            self.resize_mini();
            return;
        }
        self.landscape = !self.landscape;
        let to = if self.landscape { self.settings.turn } else { 0.0 };
        self.rot_anim = Some(Anim { from: self.angle, to, start: Instant::now(), dur: 0.32 });
        if !self.fullscreen {
            // Während der Drehung: Fenster groß genug für beide Lagen
            let p = self.window_size_for(false);
            let l = self.window_size_for(true);
            self.resize_centered(p.max(l));
        }
    }

    fn toggle_fullscreen(&mut self) {
        if self.mini {
            self.exit_mini();
        }
        if self.fullscreen {
            self.fullscreen = false;
            if self.saved_pw > 0.0 {
                self.phone_w = self.saved_pw;
            }
            self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            // Größe nach dem Verlassen nochmal setzen (das Handy kann im Vollbild gedreht worden sein)
            let s = self.window_size_for(self.landscape);
            self.ctx.send_viewport_cmd(ViewportCommand::InnerSize(s));
            self.pending = Some((s, Instant::now()));
            self.snap_at = Some(Instant::now() + Duration::from_millis(400));
        } else {
            self.saved_pw = self.phone_w;
            self.fullscreen = true;
            self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
    }

    /// Fenster auf das Seitenverhältnis des Handys bringen (nach Größenänderung von Hand)
    fn snap_window(&mut self) {
        if self.fullscreen || self.rot_anim.is_some() {
            return;
        }
        let s = if self.mini {
            let (w, h) = Layout::mini_size(self.mini_w, self.shape.aspect, self.landscape);
            vec2(w, h)
        } else {
            self.window_size_for(self.landscape)
        };
        if (s - self.win).length() > 1.0 {
            // linke obere Ecke bleibt (wie beim Ziehen an der rechten unteren Ecke erwartet)
            let pos = self.outer.map(|r| r.min);
            self.set_window(s, pos);
        }
        if self.mini {
            self.save_mini();
        } else {
            self.save_window();
        }
    }

    // ---- Mini-Modus ----

    fn toggle_mini(&mut self) {
        if self.mini {
            self.exit_mini()
        } else {
            self.enter_mini()
        }
    }

    fn mini_size(&self) -> Vec2 {
        let (w, h) = Layout::mini_size(self.mini_w, self.shape.aspect, self.landscape);
        vec2(w.round(), h.round())
    }

    fn enter_mini(&mut self) {
        if self.mini {
            return;
        }
        if self.fullscreen {
            self.toggle_fullscreen();
        }
        if self.menu.is_some() {
            self.close_menu();
        }
        self.cancel_pairing();
        if let Some(a) = self.rot_anim.take() {
            self.angle = a.to;
        }
        self.mini_saved = self.outer.map(|r| r.center());
        self.mini = true;
        self.tip = None;
        self.tip_btn = None;
        self.pressed = None;
        let work = self.work_area();
        let aspect = self.shape.aspect.max(1.0);
        let pos = match self.settings.mini {
            Some((x, y, w)) => {
                self.mini_w = w;
                pos2(x as f32, y as f32)
            }
            None => {
                let wh = work.height();
                self.mini_w = if self.landscape { wh * 0.3 } else { wh * 0.4 / aspect }.max(80.0);
                let s = self.mini_size();
                pos2(work.right() - s.x - 16.0, work.bottom() - s.y - 16.0)
            }
        };
        let mut s = self.mini_size();
        if s.x > work.width() || s.y > work.height() {
            let k = (work.width() / s.x).min(work.height() / s.y);
            self.mini_w *= k;
            s = self.mini_size();
        }
        self.ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(48.0, 48.0)));
        self.set_window(s, Some(pos));
        self.save_mini();
        self.settings.log("Mini-Modus an");
    }

    fn exit_mini(&mut self) {
        if !self.mini {
            return;
        }
        self.save_mini();
        self.mini = false;
        self.ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(160.0, 200.0)));
        let s = self.window_size_for(self.landscape);
        let c = self.mini_saved.or(self.outer.map(|r| r.center()));
        self.set_window(s, c.map(|c| c - s / 2.0));
        self.settings.log("Mini-Modus aus");
    }

    /// Mini-Fenster an neue Größe/Lage anpassen; die Ecke, an der es klebt, bleibt stehen
    fn resize_mini(&mut self) {
        let work = self.work_area();
        let mut s = self.mini_size();
        if s.x > work.width() || s.y > work.height() {
            let k = (work.width() / s.x).min(work.height() / s.y);
            self.mini_w *= k;
            s = self.mini_size();
        }
        let pos = self.outer.map(|r| {
            let right = r.center().x > work.center().x;
            let bottom = r.center().y > work.center().y;
            pos2(if right { r.right() - s.x } else { r.left() }, if bottom { r.bottom() - s.y } else { r.top() })
        });
        self.set_window(s, pos);
    }

    fn save_mini(&mut self) {
        if self.mini {
            if let Some(r) = self.outer {
                self.settings.mini = Some((r.left() as i32, r.top() as i32, self.mini_w));
                self.settings.save();
            }
        }
    }

    // -----------------------------------------------------------------------
    // Menü
    // -----------------------------------------------------------------------

    fn new_menu(&self) -> MenuState {
        MenuState { page: 0, name: self.settings.name.clone(), note: String::new(), capture: false, step: 0 }
    }

    fn close_menu(&mut self) {
        if self.menu.as_ref().is_some_and(|m| m.page == 2) && !self.settings.setup_done {
            self.settings.setup_done = true;
            self.settings.save();
            self.settings.log("Einrichtungshilfe abgeschlossen");
        }
        self.menu = None;
    }

    fn open_setup(&mut self) {
        if self.mini {
            self.exit_mini();
        }
        let mut m = self.menu.take().unwrap_or_else(|| self.new_menu());
        m.page = 2;
        m.step = 0;
        m.capture = false;
        m.note = String::new();
        self.menu = Some(m);
        self.settings.log("Einrichtungshilfe geöffnet");
    }

    fn note(&mut self, t: impl Into<String>) {
        if let Some(m) = self.menu.as_mut() {
            m.note = t.into();
        }
    }

    fn menu_action(&mut self, a: Action) {
        if a != Action::MiniKey {
            if let Some(m) = self.menu.as_mut().filter(|m| m.capture) {
                m.capture = false;
                m.note = String::new();
            }
        }
        match a {
            Action::Close => self.close_menu(),
            Action::Name(n) => {
                self.settings.name = n;
                self.apply_settings(true);
            }
            Action::Choice(row, opt) => {
                let mut restart = true;
                match (row, opt) {
                    (0, 0) => self.settings.size = settings::AUTO_SIZE,
                    (0, 1) => self.settings.size = (1920, 1080),
                    (0, 2) => self.settings.size = (2560, 1440),
                    (1, 0) => self.settings.fps = 60,
                    (1, _) => self.settings.fps = 120,
                    (2, o) => {
                        restart = false;
                        self.settings.smooth = o;
                    }
                    (3, o) => {
                        restart = false;
                        self.settings.turn = if o == 0 { -90.0 } else { 90.0 };
                        if self.landscape {
                            let to = self.settings.turn;
                            self.rot_anim = Some(Anim { from: self.angle, to, start: Instant::now(), dur: 0.32 });
                        }
                    }
                    (4, o) => {
                        restart = false;
                        self.settings.media_rotate = o == 1;
                        self.last_size = (0, 0);
                    }
                    (5, o) => self.settings.pin = o == 0,
                    (6, o) => {
                        restart = false;
                        self.settings.updates = o == 0;
                        if self.settings.updates {
                            self.check_for_update();
                        }
                    }
                    (7, o) => self.settings.h265 = o == 1,
                    (8, o) => {
                        restart = false;
                        self.settings.lang = o;
                        apply_language(&self.settings);
                    }
                    _ => restart = false,
                }
                self.apply_settings(restart);
                if (row, opt) == (7, 1) && !self.hevc_ok {
                    self.note(tr("H.265 lässt sich auf diesem Computer nicht abspielen", "H.265 cannot be played on this computer"));
                }
            }
            Action::Color(j) => {
                if let Some(f) = self.shape.model.and_then(|m| m.farben.get(j)).copied() {
                    if let Some(id) = self.settings.last_model.clone() {
                        self.settings.set_color(&id, f.name);
                    }
                    self.set_shape(Shape { color: Some(f), ..self.shape });
                    self.apply_settings(false);
                }
            }
            Action::PairAndroid => match &self.android {
                Some(a) => {
                    let qr = a.start_pairing();
                    self.pair_qr = android::qr_matrix(&qr);
                    self.pair_note = None;
                    self.menu = None;
                    self.settings.log("Android: Koppeln per QR-Code gestartet");
                }
                None => self.note(tr("Android-Werkzeuge fehlen (adb). Bitte neu installieren", "Android tools missing (adb). Please reinstall")),
            },
            Action::FitScreen => self.fit_screen(),
            Action::ResetSize => self.reset_size(),
            Action::Page(p) => {
                if let Some(m) = self.menu.as_mut() {
                    m.page = p;
                }
            }
            Action::Forget => {
                let _ = std::fs::remove_file(self.settings.dir.join("gekoppelte_iphones.txt"));
                self.settings.log("gekoppelte iPhones vergessen");
                self.note(tr("Erledigt: beim nächsten Verbinden wieder PIN", "Done: PIN will be asked again on next connection"));
            }
            Action::OpenFile => sys::open(&self.settings.dir.join("einstellungen.txt")),
            Action::OpenFolder => sys::open(&self.settings.dir),
            Action::MiniKey => {
                if let Some(m) = self.menu.as_mut() {
                    m.capture = !m.capture;
                    m.note = if m.capture { tr("Neues Kürzel drücken · Esc = abbrechen", "Press the new shortcut · Esc = cancel").into() } else { String::new() };
                }
            }
            Action::Setup => self.open_setup(),
            Action::Report => self.make_report(),
            Action::SetupBack => {
                if let Some(m) = self.menu.as_mut() {
                    m.step = m.step.saturating_sub(1);
                }
            }
            Action::SetupNext => {
                if self.menu.as_ref().is_some_and(|m| m.step + 1 >= menu::SETUP_STEPS) {
                    self.close_menu();
                } else if let Some(m) = self.menu.as_mut() {
                    m.step += 1;
                }
            }
        }
    }

    /// Neues Tastenkürzel für den Mini-Modus übernehmen
    fn capture_key(&mut self, vk: u16, mods: u8) {
        let Some(m) = self.menu.as_mut() else { return };
        if vk == 0x1B {
            m.capture = false;
            m.note = String::new();
            return;
        }
        let plain = mods & (settings::MOD_CTRL | settings::MOD_ALT) == 0;
        let ctrl = mods & settings::MOD_CTRL != 0 && mods & settings::MOD_ALT == 0;
        // belegt: Leertaste, F11, M, Enter, Tab, Rücktaste; Strg/⌘ + 0, F, Komma, Q, W, H
        let taken = (plain && matches!(vk, 0x20 | 0x7A | 0x4D | 0x0D | 0x09 | 0x08)) || (ctrl && matches!(vk, 0x30 | 0x46 | 0xBC | 0x51 | 0x57 | 0x48));
        let name = key_name((mods, vk));
        if taken {
            m.note = if english() { format!("{name} is already used – choose another") } else { format!("{name} ist schon belegt – bitte ein anderes") };
            return;
        }
        m.capture = false;
        m.note = if english() { format!("Mini mode: {name}") } else { format!("Mini-Modus: {name}") };
        self.settings.mini_key = (mods, vk);
        self.settings.save();
        self.settings.log(&format!("Tastenkürzel Mini-Modus: {name}"));
    }

    fn cancel_pairing(&mut self) {
        if self.pair_qr.is_some() {
            self.settings.log("Android: Koppeln abgebrochen");
        }
        self.pair_qr = None;
        if let Some(a) = &self.android {
            a.cancel_pairing();
        }
    }

    fn apply_settings(&mut self, restart_bridge: bool) {
        self.settings.save();
        let note = if restart_bridge && self.connected {
            tr("Gespeichert. Bitte am iPhone neu verbinden.", "Saved. Please reconnect on the iPhone.")
        } else {
            tr("Gespeichert", "Saved")
        };
        if let Some(m) = self.menu.as_mut() {
            m.name = self.settings.name.clone();
            m.note = note.into();
        }
        if restart_bridge {
            self.bridge = None;
            self.on_disconnected();
            self.start_bridge();
        }
    }

    /// Fehlerbericht als ZIP auf dem Schreibtisch speichern und den Ordner zeigen
    fn make_report(&mut self) {
        let mut extra = vec![];
        extra.push(format!("System: {}", sys::os_version()));
        extra.push(format!("Bildschirm: {:.0}x{:.0} Punkte, Skalierung {:.0} %", self.monitor.x, self.monitor.y, self.ctx.pixels_per_point() * 100.0));
        extra.push(format!("iPhone per USB-Hotspot: {}", if self.usb.load(Ordering::Relaxed) { "ja" } else { "nein" }));
        extra.push(format!("Android-Werkzeuge: {}", if self.android.is_some() { "ja" } else { "nein" }));
        extra.push(format!("Verbunden: {} ({})", if self.connected { "ja" } else { "nein" }, self.client_name.as_deref().unwrap_or("-")));
        extra.push(format!("H.265 verfügbar: {}", if self.hevc_ok { "ja" } else { "nein" }));
        self.settings.log("Fehlerbericht wird erstellt");
        let note = match bericht::create(&self.settings.dir, &extra) {
            Ok(path) => {
                self.settings.log(&format!("Fehlerbericht gespeichert: {}", path.display()));
                if let Some(dir) = path.parent() {
                    sys::open(dir);
                }
                tr("Fehlerbericht auf dem Schreibtisch gespeichert", "Error report saved to the desktop").to_string()
            }
            Err(e) => {
                self.settings.log(&format!("Fehlerbericht fehlgeschlagen: {e}"));
                format!("{} {e}", tr("Fehlerbericht fehlgeschlagen:", "Error report failed:"))
            }
        };
        self.note(note);
    }

    fn press(&mut self, b: Button) {
        match b {
            Button::Minimize => self.ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            Button::Close => self.quit(),
            Button::Fullscreen => self.toggle_fullscreen(),
            Button::Pause => self.paused = !self.paused,
            Button::Volume => {
                self.muted = !self.muted;
                self.apply_volume();
            }
            Button::Settings => {
                if self.mini {
                    self.exit_mini();
                }
                if self.menu.is_some() {
                    self.close_menu();
                } else {
                    self.menu = Some(self.new_menu());
                }
            }
            Button::Mini => self.toggle_mini(),
            Button::Disconnect => {
                if self.android_on {
                    if let Some(a) = &self.android {
                        a.disconnect();
                    }
                    self.android_on = false;
                    self.on_disconnected();
                } else {
                    self.bridge = None;
                    self.on_disconnected();
                    self.start_bridge();
                }
            }
            Button::Collapse => self.collapsed = !self.collapsed,
            Button::Rotate => {
                if self.media_mode && self.rot_anim.is_none() {
                    self.manual_rot = true;
                    self.toggle_rotation();
                }
            }
        }
    }

    fn quit(&mut self) {
        if !self.quitting {
            self.quitting = true;
            self.save_window();
            self.ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    // -----------------------------------------------------------------------
    // Updates
    // -----------------------------------------------------------------------

    fn update_text(&self) -> Option<String> {
        match &*self.update.lock().ok()? {
            update::State::Available(v, _) if english() => Some(format!("Install update {v}")),
            update::State::Available(v, _) => Some(format!("Update auf {v} installieren")),
            update::State::Downloading(v) if english() => Some(format!("Downloading update {v} …")),
            update::State::Downloading(v) => Some(format!("Update {v} wird geladen …")),
            update::State::Installing => Some(tr("Update wird installiert …", "Installing update …").into()),
            update::State::Failed(_) => Some(tr("Update fehlgeschlagen – nochmal versuchen", "Update failed – try again").into()),
            update::State::None => None,
        }
    }

    fn check_for_update(&self) {
        let shared = self.update.clone();
        let wake = self.wake();
        let log_dir = self.settings.dir.clone();
        let _ = std::thread::Builder::new().name("update".into()).spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            let msg = match update::check() {
                Ok(Some((v, url))) => {
                    if let Ok(mut s) = shared.lock() {
                        *s = update::State::Available(v.clone(), url);
                    }
                    format!("Update verfügbar: {v} (installiert: {})", update::VERSION)
                }
                Ok(None) => format!("Version {} ist aktuell", update::VERSION),
                Err(e) => format!("Update-Prüfung: {e}"),
            };
            log_line(&log_dir, &msg);
            wake();
        });
    }

    fn start_update(&mut self) {
        let (url, version, failed) = match &*self.update.lock().unwrap_or_else(|e| e.into_inner()) {
            update::State::Available(v, u) => (Some(u.clone()), v.clone(), false),
            update::State::Failed(_) => (None, String::new(), true),
            _ => (None, String::new(), false),
        };
        let Some(url) = url else {
            if failed {
                if let Ok(mut s) = self.update.lock() {
                    *s = update::State::None;
                }
                self.check_for_update();
            }
            return;
        };
        if let Ok(mut s) = self.update.lock() {
            *s = update::State::Downloading(version.clone());
        }
        self.settings.log(&format!("Update {version} wird geladen"));
        let shared = self.update.clone();
        let wake = self.wake();
        let log_dir = self.settings.dir.clone();
        let _ = std::thread::Builder::new().name("update".into()).spawn(move || {
            let (state, msg) = match update::download_and_run(&url) {
                Ok(()) => (update::State::Installing, "Update wird installiert, SynqX startet neu".to_string()),
                Err(e) => (update::State::Failed(e.clone()), format!("Update fehlgeschlagen: {e}")),
            };
            log_line(&log_dir, &msg);
            if let Ok(mut s) = shared.lock() {
                *s = state;
            }
            wake();
        });
    }

    // -----------------------------------------------------------------------
    // Verbindung
    // -----------------------------------------------------------------------

    fn start_android(&mut self) {
        let Some(tools) = android::find_tools(&sys::exe_dir()) else {
            self.settings.log("Android: adb/scrcpy-Server nicht mitgeliefert, Android aus");
            return;
        };
        let opts = android::Options {
            tools,
            max_fps: self.settings.fps,
            max_size: match self.settings.size {
                (1920, 1080) => 1920,
                (2560, 1440) => 2304,
                _ => 2160,
            },
        };
        let tx = Mutex::new(self.event_tx.clone());
        let wake = self.wake();
        let player = self.player.clone();
        let audio_at = self.audio_at.clone();
        let log_dir = self.settings.dir.clone();
        self.android = Some(android::Watcher::start(
            opts,
            sys::now_ns,
            move |ev| {
                if let Ok(tx) = tx.lock() {
                    let _ = tx.send((ANDROID_GEN, ev));
                }
                wake();
            },
            move |pcm| {
                audio_at.store(sys::now_ns(), Ordering::Relaxed);
                player.push(pcm)
            },
            move |msg| log_line(&log_dir, msg),
        ));
    }

    /// Soll der AirPlay-Dienst H.265 anbieten? (eingestellt, per USB-Kabel oder vom iPhone verlangt)
    fn offer_h265(&self) -> bool {
        let wanted = self.settings.h265 || self.want_h265 || self.usb.load(Ordering::Relaxed);
        wanted && !self.hevc_broken && self.hevc_ok
    }

    fn start_bridge(&mut self) {
        let Some(path) = airplay::find_bridge(&sys::exe_dir()) else {
            self.problem = Some(tr("AirPlay-Dienst (airplay-bridge) nicht gefunden.\nBitte neu installieren.", "AirPlay service (airplay-bridge) not found.\nPlease reinstall.").into());
            self.settings.log("airplay-bridge nicht gefunden");
            return;
        };
        let opts = airplay::Options {
            bridge: path,
            name: self.settings.name.clone(),
            data_dir: self.settings.dir.clone(),
            pin: self.settings.pin,
            size: self.settings.size,
            fps: self.settings.fps,
            h265: self.offer_h265(),
            debug: self.settings.debug_log,
            dll_dirs: vec![],
        };
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.settings.dir.join("airplay.log")).ok();
        self.generation += 1;
        let gen = self.generation;
        let tx = Mutex::new(self.event_tx.clone());
        let wake = self.wake();
        let wake2 = self.wake();
        let player = self.player.clone();
        let audio_at = self.audio_at.clone();
        let result = airplay::Bridge::start(
            &opts,
            log,
            move |ev| {
                if let Ok(tx) = tx.lock() {
                    let _ = tx.send((gen, ev));
                }
                wake();
            },
            move |pcm| {
                // Ton ohne Bild (z. B. Musik per AirPlay): Anzeige einmal aufwecken
                let now = sys::now_ns();
                let before = audio_at.swap(now, Ordering::Relaxed);
                if now.saturating_sub(before) > 2_000_000_000 {
                    wake2();
                }
                player.push(pcm)
            },
        );
        match result {
            Ok(b) => {
                self.bridge = Some(b);
                self.bridge_h265 = opts.h265;
                self.problem = None;
                self.settings.log(if opts.h265 { "AirPlay-Dienst gestartet (mit H.265)" } else { "AirPlay-Dienst gestartet" });
            }
            Err(e) => {
                self.problem = Some(format!("{} {e}", tr("AirPlay-Dienst startet nicht:", "AirPlay service does not start:")));
                self.settings.log(&format!("Start fehlgeschlagen: {e}"));
            }
        }
    }

    fn apply_volume(&self) {
        self.player.set_volume(if self.muted { 0.0 } else { self.volume });
    }

    fn open_decoder(&mut self, hevc: bool) {
        self.epoch = self.epoch.wrapping_add(1);
        self.worker.send(Cmd::Open { hevc, epoch: self.epoch });
        self.dec_hevc = Some(hevc);
        self.decoder_used = false;
    }

    fn close_decoder(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.worker.send(Cmd::Close { epoch: self.epoch });
        self.dec_hevc = None;
        self.pending_frame = None;
    }

    fn on_disconnected(&mut self) {
        self.vq.clear();
        self.offs.clear();
        self.close_decoder();
        self.video = None;
        self.crop = None;
        self.last_size = (0, 0);
        self.media_mode = false;
        self.manual_rot = false;
        self.connected = false;
        self.audio_session = false;
        self.client_name = None;
        self.stream_h265 = false;
        self.decoder_failed = false;
        self.jitter_ns = 17_000_000.0;
        self.paused = false;
        self.stalled = false;
        self.banner = None;
        self.player.flush();
    }

    fn smooth_ns(&self) -> u64 {
        match self.settings.smooth {
            0 => 0,
            1 => self.jitter_ns as u64,
            _ => 40_000_000,
        }
    }

    fn adapt_jitter(&mut self) {
        let Some(base) = self.offs.iter().map(|(_, o)| *o).min() else { return };
        if self.offs.len() < 20 {
            return;
        }
        let mut late: Vec<i64> = self.offs.iter().map(|(_, o)| o - base).collect();
        late.sort_unstable();
        let p95 = late[(late.len() * 95 / 100).min(late.len() - 1)] as f64;
        let target = p95.clamp(8_000_000.0, 70_000_000.0);
        if target > self.jitter_ns {
            self.jitter_ns = target;
        } else {
            self.jitter_ns -= (self.jitter_ns - target) * 0.01;
        }
    }

    fn play_time(&self, remote: u64, arrival: u64) -> u64 {
        let d = self.smooth_ns();
        if d == 0 || remote == 0 {
            return arrival;
        }
        let Some(base) = self.offs.iter().map(|(_, o)| *o).min() else { return arrival };
        (remote as i64 + base).max(0) as u64 + d
    }

    fn next_due(&self) -> Option<u64> {
        self.vq.front().map(|(r, a, _)| self.play_time(*r, *a))
    }

    /// Fällige Pakete (in Reihenfolge) an den Video-Thread geben
    fn drain_video(&mut self) {
        let now = sys::now_ns();
        while let Some((remote, arrival, _)) = self.vq.front() {
            let due = self.play_time(*remote, *arrival) <= now || self.vq.len() > 8;
            if !due {
                break;
            }
            let Some((_, _, data)) = self.vq.pop_front() else { break };
            if self.dec_hevc.is_none() {
                if self.decoder_failed {
                    continue;
                }
                self.open_decoder(self.stream_h265);
            }
            self.decoder_used = true;
            self.worker.send(Cmd::Packet(data));
        }
    }

    fn count_frame(&mut self) {
        let now = Instant::now();
        if let Some(prev) = self.stat_last {
            self.stat_gap = self.stat_gap.max(now.duration_since(prev).as_secs_f32() * 1000.0);
        }
        self.stat_last = Some(now);
        self.stat_frames += 1;
        let el = self.stat_start.elapsed().as_secs_f32();
        if el >= 10.0 {
            self.settings.log(&format!(
                "Bildrate {:.0}/s, größte Lücke {:.0} ms (davon Netz/iPhone: {:.0} ms), Puffer {:.0} ms",
                self.stat_frames as f32 / el,
                self.stat_gap,
                self.net_gap,
                self.smooth_ns() as f64 / 1e6
            ));
            self.net_gap = 0.0;
            self.stat_start = now;
            self.stat_frames = 0;
            self.stat_gap = 0.0;
        }
    }

    /// Meldungen des Video-Threads und das neueste Bild abholen
    fn collect_video(&mut self) {
        let (frame, notes) = self.worker.take();
        for n in notes {
            match n {
                Note::Ready { epoch, hevc, hardware } if epoch == self.epoch => {
                    self.settings.log(&format!(
                        "Decoder bereit ({}, Hardware: {})",
                        if hevc { "H.265" } else { "H.264" },
                        if hardware { "ja" } else { "nein" }
                    ));
                }
                Note::Failed { epoch, hevc, error } if epoch == self.epoch => {
                    self.decoder_failed = true;
                    self.dec_hevc = None;
                    self.settings.log(&format!("Video-Decoder: {error}"));
                    if hevc {
                        self.settings.log("H.265 geht nicht, weiter mit H.264");
                        self.hevc_broken = true;
                        self.restart_at = Some(Instant::now() + Duration::from_millis(300));
                        self.bridge = None;
                        self.on_disconnected();
                        self.pair_note = Some((
                            tr("H.265 geht hier nicht", "H.265 does not work here").into(),
                            tr("Es wird H.264 benutzt. Bitte am iPhone neu verbinden.", "Using H.264 instead. Please reconnect on the iPhone.").into(),
                            Instant::now(),
                        ));
                    } else {
                        self.problem = Some(format!("Video-Decoder: {error}"));
                    }
                }
                // höchstens einmal pro Sekunde ins Protokoll
                Note::DecodeError(e) if self.decode_err_at.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) => {
                    self.decode_err_at = Some(Instant::now());
                    self.settings.log(&format!("Dekodierfehler: {e}"));
                }
                _ => {}
            }
        }
        if let Some(f) = frame.filter(|f| f.epoch == self.epoch) {
            self.count_frame();
            self.pending_frame = Some(f);
        }
    }

    /// Ereignisse vom iPhone/Android abarbeiten
    fn process_events(&mut self) {
        while let Ok((gen, ev)) = self.events.try_recv() {
            let from_android = gen == ANDROID_GEN;
            if gen != self.generation && !from_android {
                continue;
            }
            if from_android {
                match &ev {
                    airplay::Event::Notice(_) => {}
                    airplay::Event::Client { name, .. } if self.connected && !self.android_on => {
                        self.settings.log(&format!("Android-Handy {name} wartet: iPhone spiegelt gerade"));
                        self.android_blocked = true;
                        continue;
                    }
                    airplay::Event::Client { .. } => {
                        self.android_on = true;
                        self.pair_qr = None;
                    }
                    airplay::Event::Disconnected if self.android_blocked => {
                        self.android_blocked = false;
                        continue;
                    }
                    airplay::Event::Disconnected => self.android_on = false,
                    _ if self.android_blocked => continue,
                    _ => {}
                }
            } else if self.android_on
                && matches!(
                    ev,
                    airplay::Event::Client { .. }
                        | airplay::Event::Codec { .. }
                        | airplay::Event::Video { .. }
                        | airplay::Event::Connected
                        | airplay::Event::Disconnected
                        | airplay::Event::Reset
                        | airplay::Event::Volume(_)
                        | airplay::Event::NeedH265
                )
            {
                continue;
            }
            match ev {
                airplay::Event::Notice(n) => {
                    self.notice = n.filter(|t| !t.is_empty());
                    if let Some(a) = &self.android {
                        match a.pairing() {
                            android::Pairing::Done(t) | android::Pairing::Failed(t) => {
                                self.settings.log(&format!("Android: {t}"));
                                self.pair_note = Some((tr("Android kabellos", "Android wireless").into(), t, Instant::now()));
                                self.pair_qr = None;
                                a.cancel_pairing();
                            }
                            android::Pairing::None => self.pair_qr = None,
                            android::Pairing::Waiting { .. } => {}
                        }
                    }
                }
                airplay::Event::Ready(_) => self.problem = None,
                airplay::Event::NeedH265 => {
                    let can = !self.hevc_broken && self.hevc_ok;
                    if can && !self.bridge_h265 {
                        self.settings.log("iPhone verlangt H.265, AirPlay-Dienst startet mit H.265 neu");
                        self.want_h265 = true;
                        self.pair_note = Some((
                            tr("Umstellung auf H.265", "Switching to H.265").into(),
                            tr("Das iPhone schickt H.265. Bitte am iPhone neu verbinden.", "The iPhone sends H.265. Please reconnect on the iPhone.").into(),
                            Instant::now(),
                        ));
                    } else {
                        self.settings.log("iPhone verlangt H.265, das lässt sich auf diesem Computer nicht abspielen");
                        self.need_hevc = true;
                    }
                    self.bridge = None;
                    self.on_disconnected();
                    self.restart_at = Some(Instant::now() + Duration::from_millis(300));
                }
                airplay::Event::Connected => self.connected = true,
                airplay::Event::Stall(on) => {
                    if on && self.connected && !self.stalled {
                        self.settings.log("Verbindung stockt (keine Rückmeldung vom iPhone)");
                        let who = self.client_name.clone().unwrap_or_else(|| "iPhone".into());
                        let t = if english() { format!("Connection interrupted – waiting for {who} …") } else { format!("Verbindung unterbrochen – warte auf {who} …") };
                        self.banner = Some((t, None));
                    } else if !on && self.stalled {
                        self.settings.log("Verbindung wieder da");
                        self.banner = Some((tr("Wieder verbunden", "Reconnected").into(), Some(Instant::now() + Duration::from_secs(2))));
                    }
                    self.stalled = on && self.connected;
                }
                airplay::Event::Disconnected => {
                    let lost = self.stalled.then(|| self.client_name.clone().unwrap_or_else(|| "iPhone".into()));
                    self.on_disconnected();
                    if let Some(who) = lost {
                        self.settings.log("Verbindung verloren (WLAN?), warte auf neue Verbindung");
                        self.lost = Some((who, Instant::now()));
                    }
                }
                airplay::Event::Reset => {
                    self.vq.clear();
                    self.offs.clear();
                    self.close_decoder();
                    self.video = None;
                }
                airplay::Event::Pin(p) => self.pin = Some((p, Instant::now())),
                airplay::Event::Client { model, name, .. } => {
                    self.settings.log(&format!("iPhone: {name} ({model})"));
                    self.lost = None;
                    if !from_android && self.usb.load(Ordering::Relaxed) {
                        self.settings.log("Verbindung über USB-Kabel (Persönlicher Hotspot)");
                    }
                    if !from_android && self.pair_qr.is_some() {
                        self.cancel_pairing();
                    }
                    self.client_name = Some(name);
                    self.connect_at = Some(Instant::now());
                    // Decoder schon jetzt anlegen (spart Zeit beim Verbinden)
                    if self.dec_hevc.is_none() {
                        self.open_decoder(false);
                    }
                    let shape = model_shape(&model, &self.settings, self.shape.aspect);
                    match shape.model {
                        Some(m) => self.settings.log(&format!("Modell erkannt: {} ({})", m.name, shape.color.map(|f| f.name).unwrap_or("-"))),
                        None => self.settings.log(&format!("Modell {model} nicht in der Liste, Rahmen nach Bauform")),
                    }
                    if self.settings.last_model.as_deref() != Some(model.as_str()) {
                        self.settings.last_model = Some(model.clone());
                        self.settings.save();
                    }
                    self.set_shape(shape);
                }
                airplay::Event::Codec { h265, .. } => {
                    self.stream_h265 = h265;
                    self.need_hevc = false;
                    self.decoder_failed = false;
                    self.settings.log(if h265 { "Videoformat: H.265" } else { "Videoformat: H.264" });
                    if self.dec_hevc != Some(h265) || self.decoder_used {
                        self.open_decoder(h265);
                    }
                }
                airplay::Event::Video { data, arrival_ns, remote_ns } => {
                    if self.net_last != 0 && arrival_ns > self.net_last {
                        self.net_gap = self.net_gap.max((arrival_ns - self.net_last) as f32 / 1e6);
                    }
                    self.net_last = arrival_ns;
                    let now = sys::now_ns();
                    let arrival = if now.abs_diff(arrival_ns) > 2_000_000_000 { now } else { arrival_ns };
                    if remote_ns != 0 {
                        self.offs.push_back((arrival, arrival as i64 - remote_ns as i64));
                        while self.offs.front().is_some_and(|(t, _)| arrival.saturating_sub(*t) > 2_000_000_000) {
                            self.offs.pop_front();
                        }
                    }
                    if self.settings.smooth == 1 {
                        self.adapt_jitter();
                    }
                    self.vq.push_back((remote_ns, arrival, data));
                }
                airplay::Event::Volume(v) => {
                    self.volume = v;
                    self.muted = v <= 0.0;
                    self.apply_volume();
                }
                airplay::Event::Exited(why) => {
                    self.settings.log(&format!("AirPlay-Dienst beendet: {why}"));
                    if !self.quitting {
                        self.bridge = None;
                        self.on_disconnected();
                        self.problem = Some(tr("AirPlay-Dienst neu starten …", "Restarting AirPlay service …").into());
                        self.restart_at = Some(Instant::now() + Duration::from_secs(2));
                    }
                }
            }
        }
        if self.pair_note.as_ref().is_some_and(|(_, _, t)| t.elapsed() > Duration::from_secs(10)) {
            self.pair_note = None;
        }
        if matches!(&self.pin, Some((_, t)) if t.elapsed() > Duration::from_secs(120)) {
            self.pin = None;
        }
        self.drain_video();
        self.collect_video();
    }

    /// Kleinkram je Durchlauf: Hinweise ablaufen lassen, USB-Wechsel, Neustarts
    fn housekeeping(&mut self) {
        if self.banner.as_ref().is_some_and(|(_, until)| until.is_some_and(|t| Instant::now() >= t)) {
            self.banner = None;
        }
        if self.lost.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(600)) {
            self.lost = None;
        }
        let usb = self.usb.load(Ordering::Relaxed);
        if usb != self.usb_logged {
            self.usb_logged = usb;
            self.settings.log(if usb { "iPhone-Hotspot per USB-Kabel erkannt" } else { "USB-Hotspot nicht mehr da" });
            self.h265_check = true;
            if !usb {
                self.need_hevc = false;
            }
        }
        if self.h265_check && !self.connected && !self.android_on && self.bridge.is_some() && self.restart_at.is_none() {
            self.h265_check = false;
            let want = self.offer_h265();
            if want != self.bridge_h265 {
                self.settings.log(if want { "AirPlay-Dienst startet mit H.265 neu (USB-Kabel)" } else { "AirPlay-Dienst startet ohne H.265 neu" });
                self.bridge = None;
                self.start_bridge();
            }
        }
        // Während gespiegelt wird: kein Standby, kein Bildschirmschoner
        self.awake.set(self.video.is_some());
        if !self.connected && self.video.is_none() && self.landscape && self.rot_anim.is_none() {
            self.toggle_rotation();
        }
        if let Some(t) = self.restart_at {
            if Instant::now() >= t {
                self.restart_at = None;
                self.start_bridge();
            }
        }
        if matches!(&*self.update.lock().unwrap_or_else(|e| e.into_inner()), update::State::Installing) {
            self.quit();
        }
    }

    /// Neues Bild hochladen und Lage/Form daraus ableiten
    fn show_frame(&mut self, f: video::Frame) {
        if let Some(t) = self.connect_at.take() {
            self.settings.log(&format!("Erstes Bild {} ms nach der Verbindungsanfrage", t.elapsed().as_millis()));
        }
        self.pin = None;
        self.connected = true;
        self.lost = None;
        if self.menu.as_ref().is_some_and(|m| m.page == 2) {
            self.close_menu();
        }
        if self.paused && self.video.is_some() {
            return;
        }
        let (w, h) = (f.width, f.height);
        match &mut self.texture {
            Some(t) => t.set(f.image, TextureOptions::LINEAR),
            None => self.texture = Some(self.ctx.load_texture("video", f.image, TextureOptions::LINEAR)),
        }
        self.video = Some((w, h));
        let landscape = w > h;
        let aspect = w.max(h) as f32 / w.min(h).max(1) as f32;
        if self.last_size != (w, h) {
            self.last_size = (w, h);
            self.settings.log(&format!("Bildgröße {w}x{h} (Form {:.3}, Rahmen {:.3})", aspect, self.shape.aspect));
        }
        let faltbar = self.shape.model.and_then(|m| m.innen.map(|i| (m.aussen.aspect(), i.aspect())));
        if let Some((ao, ai)) = faltbar {
            let inner = (aspect - ai).abs() < (aspect - ao).abs();
            let soll = if inner { ai } else { ao };
            if (aspect - soll).abs() < 0.03 && (inner != self.shape.inner || (aspect - self.shape.aspect).abs() > 0.005) {
                self.settings.log(if inner { "iPhone aufgeklappt" } else { "iPhone zugeklappt" });
                self.set_shape(Shape { inner, aspect, ..self.shape });
            }
        } else if !landscape && aspect > 1.6 && (aspect - self.shape.aspect).abs() > 0.01 {
            self.set_shape(Shape { aspect, ..self.shape });
        }
        let tol = if faltbar.is_some() { 0.02 } else { 0.06 };
        let phone_shape = (aspect - self.shape.aspect).abs() < tol;
        self.media_mode = !phone_shape;
        if phone_shape {
            self.manual_rot = false;
            self.crop = None;
            if landscape != self.landscape && self.rot_anim.is_none() {
                self.toggle_rotation();
            }
        } else {
            if f.crop.is_some() {
                self.crop = f.crop;
            }
            if self.settings.media_rotate && !self.manual_rot && self.rot_anim.is_none() {
                if let Some([_, _, cw, ch]) = self.crop {
                    let r = cw / ch.max(1.0);
                    let want = if r > 1.15 { Some(true) } else if r < 0.87 { Some(false) } else { None };
                    if want.is_some_and(|w| w != self.landscape) {
                        self.toggle_rotation();
                    }
                }
            }
        }
    }

    fn clamp_to_screen(&mut self) {
        let work = self.work_area();
        let (w, h) = Layout::window_size(self.phone_w, self.shape.ratio(), self.landscape);
        let k = (work.height() / h).min(work.width() / w).min(1.0);
        if k < 1.0 {
            self.phone_w = (self.phone_w * k).max(MIN_PW);
        }
    }

    /// Neue Gehäuseform: Handyhöhe bleibt gleich, Fenster passt sich an
    fn set_shape(&mut self, shape: Shape) {
        let same_model = shape.model.map(|m| m.name) == self.shape.model.map(|m| m.name);
        if shape.style == self.shape.style && same_model && shape.inner == self.shape.inner && (shape.aspect - self.shape.aspect).abs() < 0.001 {
            self.shape = shape;
            return;
        }
        if same_model && shape.inner != self.shape.inner {
            // Faltbares iPhone auf-/zugeklappt: echte Größenverhältnisse (mm) beibehalten
            let old_mm = self.shape.display().map(|d| d.w).unwrap_or(1.0);
            let new_mm = shape.display().map(|d| d.w).unwrap_or(1.0);
            self.phone_w *= new_mm / old_mm;
            self.shape = shape;
        } else {
            let old_h = self.phone_w * self.shape.ratio();
            self.shape = shape;
            self.phone_w = old_h / shape.ratio();
        }
        self.clamp_to_screen();
        if self.mini {
            self.resize_mini();
        } else if !self.fullscreen && self.rot_anim.is_none() {
            let s = self.window_size_for(self.landscape);
            self.resize_centered(s);
        }
    }

    // -----------------------------------------------------------------------
    // Eingaben
    // -----------------------------------------------------------------------

    fn click(&mut self, p: Pos2) {
        self.pressed = None;
        self.tip = None;
        let l = self.layout();
        if l.mini_exit_hit(p) {
            self.exit_mini();
        } else if l.update_rect().is_some_and(|r| r.contains(p)) {
            self.start_update();
        } else if let Some(b) = l.button_at(p) {
            self.press(b);
        } else if self.pair_qr.is_some() && self.menu.is_none() {
            self.cancel_pairing();
        }
    }

    fn double_click(&mut self) {
        if self.mini {
            self.exit_mini();
        } else {
            self.toggle_fullscreen();
        }
    }

    fn key(&mut self, vk: u16, mods: u8, m: egui::Modifiers) {
        let mac = cfg!(target_os = "macos");
        if self.menu.as_ref().is_some_and(|m| m.capture) {
            return self.capture_key(vk, mods);
        }
        let esc = vk == 0x1B;
        if esc && self.menu.as_ref().is_some_and(|m| m.page == 1) {
            if let Some(m) = self.menu.as_mut() {
                m.page = 0;
            }
            return;
        }
        if esc && self.menu.is_some() {
            return self.close_menu();
        }
        if esc && self.pair_qr.is_some() {
            return self.cancel_pairing();
        }
        if esc && self.mini {
            return self.exit_mini();
        }
        if (mods, vk) == self.settings.mini_key {
            return self.toggle_mini();
        }
        // Mac: ⌃⌘F = Vollbild (wie in macOS üblich)
        if mac && m.mac_cmd && m.ctrl && vk == 0x46 {
            return self.toggle_fullscreen();
        }
        if mods & settings::MOD_CTRL != 0 && mods & settings::MOD_ALT == 0 {
            match vk {
                0x30 => self.reset_size(),
                0x46 => self.fit_screen(),
                0xBC => self.press(Button::Settings),
                // Mac: ⌘Q beenden, ⌘W Fenster schließen, ⌘H ausblenden (gewohnte Kürzel)
                0x51 | 0x57 if mac => self.quit(),
                0x48 if mac => self.ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                // Linux: Strg+Q beenden
                0x51 => self.quit(),
                _ => {}
            }
            return;
        }
        if mods & (settings::MOD_CTRL | settings::MOD_ALT) == 0 && !(mac && m.ctrl) {
            match vk {
                0x4D => {
                    self.muted = !self.muted;
                    self.apply_volume();
                }
                0x20 => self.paused = !self.paused,
                0x7A => self.toggle_fullscreen(),
                0x1B if self.fullscreen => self.toggle_fullscreen(),
                _ => {}
            }
        }
    }

    /// Mausrad: Strg/⌘ = Fenster größer/kleiner, über 🔊 = Lautstärke
    fn wheel(&mut self, notches: f32, resize: bool) {
        if notches == 0.0 {
            return;
        }
        let k = 1.06f32.powf(notches);
        if resize && self.mini {
            self.mini_w = (self.mini_w * k).clamp(80.0, 4000.0);
            self.resize_mini();
            self.save_mini();
        } else if resize && !self.fullscreen {
            let work = self.work_area();
            let max_h = work.height() - 56.0;
            let max_pw = if self.landscape { max_h } else { max_h / self.shape.ratio() };
            self.phone_w = (self.phone_w * k).clamp(MIN_PW, max_pw.max(MIN_PW));
            let s = self.window_size_for(self.landscape);
            self.resize_centered(s);
            self.save_window();
        } else if !resize && self.layout().button_at(self.mouse) == Some(Button::Volume) {
            self.volume = (self.volume + notches * 0.05).clamp(0.0, 1.0);
            self.muted = false;
            self.apply_volume();
        }
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let (events, hover_pos, pressed, released, down, vp) = ctx.input(|i| {
            (i.events.clone(), i.pointer.hover_pos(), i.pointer.primary_pressed(), i.pointer.primary_released(), i.pointer.primary_down(), i.viewport().clone())
        });
        if let Some(m) = vp.monitor_size.filter(|m| m.x > 100.0 && m.y > 100.0) {
            self.monitor = m;
        }
        if let Some(r) = vp.outer_rect {
            self.outer = Some(r);
        }
        if vp.close_requested() && !self.quitting {
            // Fenster vom System geschlossen (z. B. ⌘Q, Abmelden): Zustand speichern
            self.quitting = true;
            self.save_window();
        }
        // Fenstergröße: von uns angefordert oder vom Benutzer gezogen?
        let size = ctx.content_rect().size();
        if (size - self.win).length() > 0.5 {
            let ours = self.pending.is_some_and(|(s, _)| (s - size).length() < 2.0);
            self.win = size;
            if ours {
                self.pending = None;
            } else if self.pending.is_none() && !self.fullscreen && self.rot_anim.is_none() && self.started {
                if self.mini {
                    self.mini_w = size.x.min(size.y).max(40.0);
                } else {
                    self.phone_w = Layout::phone_w_from_window(size.x, size.y, self.shape.ratio(), self.landscape);
                }
                self.snap_at = Some(Instant::now() + Duration::from_millis(300));
            }
        }
        if self.pending.is_some_and(|(_, t)| t.elapsed() > Duration::from_millis(800)) {
            self.pending = None;
        }
        if self.snap_at.is_some_and(|t| Instant::now() >= t) && !down {
            self.snap_at = None;
            self.snap_window();
        }

        // Maus
        let l = self.layout();
        match hover_pos {
            Some(p) => {
                self.mouse = p;
                self.hover = true;
                let b = l.button_at(p);
                if b != self.tip.map(|(b, _)| b) {
                    self.tip = b.map(|b| (b, Instant::now()));
                }
            }
            None if self.hover && !down => {
                self.pressed = None;
                self.tip = None;
                self.hover = false;
                self.mouse = pos2(-1.0, -1.0);
            }
            None => {}
        }
        let over_menu = self.menu.is_some() && self.menu_rect.is_some_and(|r| r.contains(self.mouse));
        let hit = if over_menu { Hit::Client } else { l.hit_test(self.mouse, self.menu_rect.filter(|_| self.menu.is_some())) };
        match hit {
            Hit::Resize(e) => ctx.set_cursor_icon(resize_cursor(e)),
            _ if !over_menu && (l.button_at(self.mouse).is_some() || l.update_rect().is_some_and(|r| r.contains(self.mouse)) || l.mini_exit_hit(self.mouse)) => {
                ctx.set_cursor_icon(CursorIcon::PointingHand)
            }
            _ => {}
        }
        if pressed && self.hover && !over_menu {
            let p = self.mouse;
            match hit {
                Hit::Resize(e) => {
                    if let Some(d) = resize_dir(e) {
                        ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
                    }
                    self.press_at = None;
                }
                h => {
                    self.press_at = Some((p, h));
                    self.pressed = l.button_at(p);
                }
            }
        }
        // Ziehen am Handy: erst ab ein paar Punkten Bewegung, damit Doppelklick weiter geht
        if let Some((p0, Hit::Caption)) = self.press_at {
            if down && self.mouse.distance(p0) > 3.0 {
                self.press_at = None;
                self.last_click = None;
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                // Position nach dem Ziehen merken
                self.snap_at = Some(Instant::now() + Duration::from_millis(300));
            }
        }
        if released {
            if let Some((p0, h)) = self.press_at.take() {
                if self.mouse.distance(p0) <= 6.0 {
                    let double = self.last_click.is_some_and(|(t, q)| t.elapsed() < Duration::from_millis(450) && q.distance(p0) < 8.0);
                    if h == Hit::Caption && double {
                        self.last_click = None;
                        self.double_click();
                    } else {
                        self.last_click = Some((Instant::now(), p0));
                        self.click(p0);
                    }
                }
            }
            self.pressed = None;
        }

        // Tastatur und Mausrad
        for ev in events {
            match ev {
                Event::Key { key, pressed: true, repeat: false, modifiers, .. } => {
                    let capturing = self.menu.as_ref().is_some_and(|m| m.capture);
                    if typing && !capturing {
                        continue;
                    }
                    if let Some(vk) = vk_from_key(key) {
                        self.key(vk, mods_bits(modifiers), modifiers);
                    }
                }
                Event::MouseWheel { unit, delta, modifiers, .. } if !over_menu => {
                    let notches = match unit {
                        egui::MouseWheelUnit::Line => delta.y,
                        egui::MouseWheelUnit::Page => delta.y * 3.0,
                        egui::MouseWheelUnit::Point => delta.y / 40.0,
                    };
                    let resize = if cfg!(target_os = "macos") { modifiers.mac_cmd } else { modifiers.ctrl };
                    self.wheel(notches, resize);
                }
                _ => {}
            }
        }
    }

    // -----------------------------------------------------------------------
    // Animationen und Zeichnen
    // -----------------------------------------------------------------------

    /// Animationen fortschreiben. Gibt zurück, ob noch etwas läuft.
    fn animate(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let mut busy = self.tip.is_some_and(|(_, t)| t.elapsed().as_secs_f32() < 0.7);
        if let Some(a) = &self.rot_anim {
            let (v, done) = a.value();
            self.angle = v;
            if done {
                self.rot_anim = None;
                if !self.fullscreen && !self.mini {
                    let s = self.window_size_for(self.landscape);
                    self.resize_centered(s);
                }
            } else {
                busy = true;
            }
        }
        let l = self.layout();
        let hovered = if self.hover { l.button_at(self.mouse) } else { None };
        let f = &mut self.fx;
        for (i, b) in ui::BUTTONS.iter().enumerate() {
            busy |= f.hover[i].step((hovered == Some(*b)) as u8 as f32, dt, 0.28, 1.0);
            let down = self.pressed == Some(*b) && hovered == Some(*b);
            busy |= if down { f.press[i].step(1.0, dt, 0.16, 1.0) } else { f.press[i].step(0.0, dt, 0.34, 0.55) };
        }
        let tl = matches!(hovered, Some(Button::Close | Button::Minimize | Button::Fullscreen));
        busy |= f.tl.step(tl as u8 as f32, dt, 0.25, 1.0);
        busy |= f.collapse.step(self.collapsed as u8 as f32, dt, 0.42, 0.86);
        busy |= f.pause.step(self.paused as u8 as f32, dt, 0.32, 0.8);
        busy |= f.volume.step(if self.muted { 0.0 } else { self.volume }, dt, 0.25, 1.0);
        busy |= f.intro.step(1.0, dt, 0.6, 0.78);
        if self.video.is_some() {
            busy |= f.video_in.step(1.0, dt, 0.5, 1.0);
        } else {
            f.video_in.snap(0.0);
        }
        let open = self.menu.is_some();
        if let Some(m) = &self.menu {
            self.menu_ghost = Some(m.clone());
        }
        busy |= f.menu.step(open as u8 as f32, dt, if open { 0.42 } else { 0.24 }, if open { 0.8 } else { 1.0 });
        if !open && f.menu.v <= 0.01 {
            self.menu_ghost = None;
        }
        let tip_on = self.tip.is_some_and(|(_, t)| t.elapsed().as_secs_f32() > 0.5);
        if let Some((b, _)) = self.tip {
            if tip_on {
                self.tip_btn = Some(b);
            }
        }
        busy |= f.tip.step(tip_on as u8 as f32, dt, if tip_on { 0.28 } else { 0.18 }, 1.0);
        if !tip_on && f.tip.v <= 0.01 {
            self.tip_btn = None;
        }
        let near = self.fullscreen && l.near_bar(self.mouse);
        let target = if self.hover && !self.fullscreen || near {
            1.0
        } else if self.fullscreen || self.mini {
            0.0
        } else {
            0.18
        };
        let diff = target - self.bar_alpha;
        if diff.abs() > 0.005 {
            self.bar_alpha += diff * (1.0 - (-dt * 10.0).exp());
            busy = true;
        } else {
            self.bar_alpha = target;
        }
        busy
    }

    fn message(&self) -> (String, String) {
        let last_audio = self.audio_at.load(Ordering::Relaxed);
        let audio_now = self.connected && sys::now_ns().saturating_sub(last_audio) < 2_000_000_000;
        let name = &self.settings.name;
        let en = english();
        if let Some(p) = &self.problem {
            return (tr("Problem", "Problem").to_string(), p.clone());
        }
        if self.connected {
            let who = self.client_name.clone().unwrap_or_else(|| "iPhone".into());
            return if self.stalled {
                if en {
                    ("Connection interrupted".into(), format!("Waiting for {who} …\nIs the Wi-Fi back?"))
                } else {
                    ("Verbindung unterbrochen".into(), format!("Warte auf {who} …\nIst das WLAN wieder da?"))
                }
            } else if audio_now {
                if en {
                    (format!("Audio from {who}"), "Only audio is being streamed".into())
                } else {
                    (format!("Ton von {who}"), "Es wird nur Ton übertragen".into())
                }
            } else if self.audio_session {
                if en {
                    (format!("Connected to {who}"), "Audio paused. Waiting for picture or sound …".into())
                } else {
                    (format!("Verbunden mit {who}"), "Ton pausiert. Warte auf Bild oder Ton …".into())
                }
            } else if en {
                (format!("Connecting to {who} …"), "Almost there".into())
            } else {
                (format!("Verbinde mit {who} …"), "Gleich geht's los".into())
            };
        }
        if let Some((title, t, _)) = self.pair_note.as_ref().filter(|(_, _, at)| at.elapsed() < Duration::from_secs(10)) {
            return (title.clone(), t.clone());
        }
        if let Some((who, _)) = self.lost.as_ref().filter(|_| self.bridge.is_some()) {
            return if en {
                ("Connection lost".into(), format!("SynqX is ready again.\nOn {who}: Screen Mirroring → {name}"))
            } else {
                ("Verbindung verloren".into(), format!("SynqX ist wieder bereit.\nAm {who}: Bildschirmsynchronisierung → {name}"))
            };
        }
        if let Some(n) = &self.notice {
            return (tr("Android-Handy", "Android phone").to_string(), n.clone());
        }
        if self.bridge.is_some() && self.need_hevc {
            return if en {
                ("iPhone sends H.265".into(), "This computer cannot play H.265.\nConnect without cable over Wi-Fi".into())
            } else {
                ("iPhone schickt H.265".into(), "Dieser Computer kann H.265 nicht abspielen.\nOhne Kabel per WLAN verbinden".into())
            };
        }
        if self.bridge.is_some() {
            let usb = self.usb.load(Ordering::Relaxed);
            return match (en, usb) {
                (true, false) => ("Waiting for iPhone …".into(), format!("Control Center → Screen Mirroring → {name}")),
                (false, false) => ("Warte auf iPhone …".into(), format!("Kontrollzentrum → Bildschirmsynchronisierung → {name}")),
                (true, true) => ("iPhone connected via USB".into(), format!("Control Center → Screen Mirroring → {name}\nThe picture comes over the cable")),
                (false, true) => ("iPhone per USB-Kabel erkannt".into(), format!("Kontrollzentrum → Bildschirmsynchronisierung → {name}\nDas Bild kommt übers Kabel")),
            };
        }
        (tr("Starte …", "Starting …").to_string(), String::new())
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let layout = self.layout();
        let last_audio = self.audio_at.load(Ordering::Relaxed);
        if self.connected && self.video.is_none() && sys::now_ns().saturating_sub(last_audio) < 2_000_000_000 {
            self.audio_session = true;
        }
        let fx = self.fx.values();
        let state = ui::DrawState {
            fx,
            pair_qr: self.pair_qr.as_ref(),
            angle: self.angle,
            turn: self.settings.turn,
            landscape: self.landscape,
            paused: self.paused,
            volume: if self.muted { 0.0 } else { self.volume },
            muted: self.muted,
            bar_alpha: self.bar_alpha,
            can_rotate: self.media_mode,
            tooltip: self.tip_btn.map(|b| (b, fx.tip.clamp(0.0, 1.0))),
            fullscreen_on: self.fullscreen,
            video: self.video.and_then(|(w, h)| self.texture.as_ref().map(|t| (t.id(), w, h))),
            crop: self.crop,
            message: self.message(),
            pin: if self.video.is_none() { self.pin.as_ref().map(|p| p.0.clone()) } else { None },
            update: if self.video.is_none() { self.update_text() } else { None },
            update_hover: layout.update_rect().is_some_and(|r| r.contains(self.mouse)),
            pair_hover: self.pair_qr.is_some() && self.menu.is_none() && layout.pair_close_hit(self.mouse),
            banner: self.banner.as_ref().filter(|_| self.video.is_some()).map(|(t, _)| t.clone()),
            mini_hover: layout.mini_exit_hit(self.mouse),
            mini_tip: format!("{} ({})", tr("Mini-Modus", "Mini mode"), key_name(self.settings.mini_key)),
        };
        let ppp = ui.ctx().pixels_per_point();
        ui::draw(ui.painter(), &layout, &state, ppp);

        // Einstellungsmenü (beim Schließen weich ausblenden)
        let menu_a = fx.menu.clamp(0.0, 1.0);
        let open = self.menu.is_some();
        if open || (self.menu_ghost.is_some() && menu_a > 0.01) {
            let colors: Vec<(&str, u32)> = self.shape.model.map(|m| m.farben.iter().map(|f| (f.name, f.rand)).collect()).unwrap_or_default();
            let info = menu::Info {
                chosen: self.settings.menu_choices(),
                model: self.shape.model.map(|m| m.name),
                colors,
                color: self.shape.color.map(|f| f.name),
                mini_key: key_name(self.settings.mini_key),
                airplay_name: self.settings.name.clone(),
                has_android: self.android.is_some(),
            };
            let area = layout.menu_area();
            let ctx = ui.ctx().clone();
            let mut st = if open { self.menu.take() } else { self.menu_ghost.clone() };
            if let Some(m) = st.as_mut() {
                let (acts, rect) = menu::show(&ctx, area, m, &info, if open { menu_a.max(0.05) } else { menu_a });
                if open {
                    self.menu = st;
                    self.menu_rect = Some(rect);
                    for a in acts {
                        self.menu_action(a);
                    }
                }
            }
        } else {
            self.menu_rect = None;
        }
    }

    /// Wann neu gezeichnet werden muss
    fn schedule(&self, busy: bool) {
        if busy || self.pending_frame.is_some() {
            self.ctx.request_repaint();
            return;
        }
        let mut wait = Duration::from_secs(3600);
        if let Some(due) = self.next_due() {
            wait = wait.min(Duration::from_nanos(due.saturating_sub(sys::now_ns())));
        }
        if self.restart_at.is_some() || self.snap_at.is_some() || self.pending.is_some() {
            wait = wait.min(Duration::from_millis(100));
        }
        if self.pin.is_some() || self.pair_note.is_some() || self.banner.is_some() || self.pair_qr.is_some() || (self.connected && self.video.is_none()) || self.update_text().is_some() {
            wait = wait.min(Duration::from_secs(1));
        }
        self.ctx.request_repaint_after(wait);
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.started {
            // Fenstergröße und Bildschirm kennen wir erst jetzt
            let (size, mon, outer) = ctx.input(|i| (i.viewport().inner_rect.map(|r| r.size()), i.viewport().monitor_size, i.viewport().outer_rect));
            self.win = size.unwrap_or_else(|| ctx.content_rect().size());
            if let Some(m) = mon.filter(|m| m.x > 100.0 && m.y > 100.0) {
                self.monitor = m;
            }
            self.outer = outer;
            self.start();
        }
        self.process_events();
        self.housekeeping();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_input(&ctx);
        if let Some(f) = self.pending_frame.take() {
            self.show_frame(f);
        }
        let busy = self.animate();
        self.draw(ui);
        self.schedule(busy);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.quitting = true;
        self.save_window();
        self.awake.set(false);
        self.bridge = None;
        self.settings.log("Beendet");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasten_wie_unter_windows() {
        assert_eq!(vk_from_key(Key::M), Some(0x4D));
        assert_eq!(vk_from_key(Key::Num0), Some(0x30));
        assert_eq!(vk_from_key(Key::F11), Some(0x7A));
        assert_eq!(vk_from_key(Key::Comma), Some(0xBC));
        assert_eq!(vk_from_key(Key::Space), Some(0x20));
        assert_eq!(vk_from_key(Key::Escape), Some(0x1B));
        // Standard-Kürzel für den Mini-Modus aus settings.rs
        assert_eq!(settings::MINI_KEY_DEFAULT, (settings::MOD_CTRL, vk_from_key(Key::M).unwrap()));
    }

    #[test]
    fn kuerzel_namen() {
        airplay::lang::set_english(true);
        let n = key_name((settings::MOD_CTRL | settings::MOD_SHIFT, 0x4D));
        assert!(n.ends_with("+ M"), "{n}");
        assert_eq!(vk_label(0x7A), "F11");
    }

    #[test]
    fn fenster_richtungen() {
        assert_eq!(resize_dir(10), Some(ResizeDirection::SouthEast));
        assert_eq!(resize_dir(5), Some(ResizeDirection::NorthWest));
        assert_eq!(resize_dir(0), None);
    }
}
