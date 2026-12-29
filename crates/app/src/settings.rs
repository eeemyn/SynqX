//! Einstellungen und Datenordner (%APPDATA%\SynqX, früher %APPDATA%\iPhoneSpiegel).
//!
//! `einstellungen.txt` (wird beim ersten Start angelegt):
//!   name=SynqX                Name, der am iPhone in der Liste erscheint
//!   aufloesung=auto           gemeldete Bildschirmgröße (auto = 2160x2160, beim iPad 2752x2160, damit das Gerät
//!                             hochkant und quer in hoher Auflösung sendet)
//!   fps=120                   maximale Bildrate (das iPhone schickt so viel, wie es kann)
//!   pin=an                    beim ersten Verbinden PIN abfragen (an/aus)
//!   drehrichtung=auto         Richtung, in die sich der Rahmen bei Querformat dreht (auto/links/rechts)
//!   drehrichtung_zuletzt=rechts  Rückfall für auto, solange das Gerät die Richtung nicht verrät
//!   glaettung=auto            Puffer gegen WLAN-Schwankungen (aus/auto/stark), auto passt sich an
//!   fotos_drehen=an           Fotos/Videos im Querformat quer anzeigen (an/aus)
//!   protokoll=normal          „ausführlich“ schreibt alles vom AirPlay-Dienst mit (Fehlersuche)
//!   fenster=x,y,breite        zuletzt benutzte Fensterposition (wird automatisch gespeichert)
//!   videoformat=auto          auto = H.265, wenn dieser PC es flüssig abspielt (schärfer und weniger Daten im WLAN; unter
//!                             Windows nur mit der HEVC-Videoerweiterung von Microsoft), sonst H.264. h264 = immer H.264
//!   sprache=auto             auto (Windows-Sprache bzw. Sprache aus dem Setup), de oder en
//!   updates=an               beim Start nach neuen Versionen suchen (GitHub), an/aus
//!   modell=iPhone18,1         zuletzt verbundenes iPhone (Rahmen passt schon beim Start)
//!   farbe_iphone18,1=Silber   gewählte Gehäusefarbe je Modell (im Menü wählbar)
//!   mini_taste=1,77           Tastenkürzel für den Mini-Modus: Umschalttasten (1 Strg, 2 Umschalt, 4 Alt), Tastencode
//!   mini_fenster=x,y,breite   zuletzt benutzte Position/Größe des Mini-Fensters (automatisch)
//!   praesentation_taste=1,80  Tastenkürzel für den Präsentationsmodus (wie mini_taste, Standard Strg + P)
//!   praesentation_hintergrund=dunkel   Hintergrund im Präsentationsmodus: dunkel, synqx oder schwarz
//!   leistungsanzeige=aus      kleine Statistik oben links im Bild (Bildrate, Lücken, Puffer …), an/aus (Strg + I)
//!   vordergrund=aus           Fenster immer im Vordergrund, an/aus (Strg + T)
//!   farben=kraeftig           kraeftig = sattere Farben, natuerlich = genau wie vom Gerät gesendet
//!   einrichtung=fertig        Einrichtungshilfe wurde schon gezeigt

use std::fs;
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Settings {
    pub dir: PathBuf,
    pub name: String,
    pub size: (u32, u32),
    pub fps: u32,
    pub pin: bool,
    /// Drehrichtung selbst erkennen; sonst gilt immer `turn`
    pub turn_auto: bool,
    /// Querlage: -90 (links herum) oder 90 (rechts herum). Bei `turn_auto` nur, solange das Gerät nichts verrät
    pub turn: f32,
    /// Glättung: 0 = aus, 1 = auto (passt sich an), 2 = stark
    pub smooth: u8,
    /// Fotos/Videos im Querformat auch quer anzeigen
    pub media_rotate: bool,
    /// Fensterposition und Handybreite (x, y, Breite in Pixeln)
    pub window: Option<(i32, i32, f32)>,
    /// ausführliches Protokoll des AirPlay-Dienstes (zur Fehlersuche)
    pub debug_log: bool,
    /// Lautstärke der App (0..1), wird beim Beenden gespeichert
    pub volume: f32,
    /// zuletzt verbundenes iPhone (Modellkennung, z. B. "iPhone18,1")
    pub last_model: Option<String>,
    /// Gehäusefarbe je Modellkennung (Kennung klein geschrieben, Farbname)
    pub colors: Vec<(String, String)>,
    /// beim Start auf GitHub nach einer neuen Version suchen
    pub updates: bool,
    /// dem iPhone H.265 anbieten
    pub h265: bool,
    /// Sprache: 0 = automatisch, 1 = Deutsch, 2 = Englisch
    pub lang: u8,
    /// Tastenkürzel Mini-Modus: (Umschalttasten-Bits, virtueller Tastencode)
    pub mini_key: (u8, u16),
    /// Mini-Fenster: (x, y, kurze Seite in Pixeln)
    pub mini: Option<(i32, i32, f32)>,
    /// Tastenkürzel Präsentationsmodus: (Umschalttasten-Bits, virtueller Tastencode)
    pub present_key: (u8, u16),
    /// Hintergrund im Präsentationsmodus: 0 = dunkel, 1 = SynqX (lila), 2 = schwarz
    pub present_bg: u8,
    /// Leistungsanzeige oben links im Bild (Strg + I)
    pub perf_overlay: bool,
    /// Fenster immer im Vordergrund (Strg + T)
    pub topmost: bool,
    /// kräftigere Farben im gespiegelten Bild
    pub vivid: bool,
    /// Einrichtungshilfe schon gezeigt (bzw. bestehende Installation)
    pub setup_done: bool,
}

/// Größere Protokolle werden zu `.alt.log`
const MAX_LOG: u64 = 5 << 20;

/// Umschalttasten für Tastenkürzel
pub const MOD_CTRL: u8 = 1;
pub const MOD_SHIFT: u8 = 2;
pub const MOD_ALT: u8 = 4;
/// Standard für den Mini-Modus: Strg + M
pub const MINI_KEY_DEFAULT: (u8, u16) = (MOD_CTRL, 0x4D);
/// Standard für den Präsentationsmodus: Strg + P
pub const PRESENT_KEY_DEFAULT: (u8, u16) = (MOD_CTRL, 0x50);
/// Ersatz, falls Strg + P schon für den Mini-Modus vergeben ist: Strg + Umschalt + P
pub const PRESENT_KEY_ALT: (u8, u16) = (MOD_CTRL | MOD_SHIFT, 0x50);
/// Feste Kürzel: Leistungsanzeige (Strg + I) und Immer im Vordergrund (Strg + T)
pub const PERF_KEY: (u8, u16) = (MOD_CTRL, 0x49);
pub const TOPMOST_KEY: (u8, u16) = (MOD_CTRL, 0x54);
/// Namen der Hintergründe im Präsentationsmodus (Index = `Settings::present_bg`)
pub const PRESENT_BG_NAMES: [&str; 3] = ["dunkel", "synqx", "schwarz"];

/// Schalter „an“ (an/ein/ja/1/on/true), alles andere ist aus
fn is_on(v: &str) -> bool {
    matches!(v.to_lowercase().as_str(), "an" | "ein" | "ja" | "1" | "on" | "true" | "yes")
}

/// Drehrichtung in Grad
fn turn_of(v: &str) -> f32 {
    if matches!(v.to_lowercase().as_str(), "links" | "left") { -90.0 } else { 90.0 }
}

/// Tastenkürzel aus „Umschalttasten,Tastencode“ lesen (z. B. „1,77“ = Strg + M)
fn parse_key(v: &str) -> Option<(u8, u16)> {
    let (m, k) = v.split_once(',')?;
    let (m, k) = (m.trim().parse::<u8>().ok()?, k.trim().parse::<u16>().ok()?);
    (k > 0 && k < 256).then_some((m & (MOD_CTRL | MOD_SHIFT | MOD_ALT), k))
}

/// Quadratisch: Das iPhone passt sein Bild in diese Fläche ein, hochkant wie quer.
pub const AUTO_SIZE: (u32, u32) = (2160, 2160);

const DEFAULT: &str = "# Einstellungen für SynqX (nach Änderung App neu starten)\n\
name=SynqX\n\
aufloesung=auto\n\
fps=120\n\
pin=an\n\
drehrichtung=auto\n\
glaettung=auto\n\
fotos_drehen=an\n";

/// Ordner für Einstellungen und Protokolle (darin der Unterordner „SynqX“):
/// Windows %APPDATA%, Linux $XDG_CONFIG_HOME bzw. ~/.config
pub fn config_base() -> PathBuf {
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config"))
}

/// Zu großes Protokoll nach `.alt.log` verschieben
fn rotate(dir: &std::path::Path, name: &str) {
    let f = dir.join(name);
    if fs::metadata(&f).map(|m| m.len() > MAX_LOG).unwrap_or(false) {
        let _ = fs::rename(&f, dir.join(name.replace(".log", ".alt.log")));
    }
}

/// Textdatei lesen, auch wenn sie von Hand in einer anderen Kodierung gespeichert wurde (UTF-16, Windows-1252):
/// Sonst gälten Standardwerte, und das nächste Speichern überschriebe alle Einstellungen damit.
fn read_text(file: &std::path::Path) -> Option<String> {
    let b = fs::read(file).ok()?;
    Some(match b.as_slice() {
        [0xff, 0xfe, rest @ ..] => String::from_utf16_lossy(&rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => match String::from_utf8(b) {
            Ok(t) => t,
            Err(e) => e.into_bytes().iter().map(|c| *c as char).collect(), // Latin-1
        },
    })
}

impl Settings {
    /// Alles, was einen Neustart des AirPlay-Dienstes braucht, wenn es sich ändert
    pub fn service(&self) -> impl PartialEq {
        (self.size, self.fps, self.pin, self.h265)
    }

    /// Protokoll zum Anhängen öffnen. Läuft die App wochenlang, wird es auch dabei nicht größer als erlaubt.
    pub fn open_log(&self, name: &str) -> Option<fs::File> {
        rotate(&self.dir, name);
        fs::OpenOptions::new().create(true).append(true).open(self.dir.join(name)).ok()
    }

    /// Alten Datenordner übernehmen (umbenennen; klappt das nicht, z. B. weil eine Datei offen ist,
    /// werden die Dateien kopiert). Wichtig sind einstellungen.txt, gekoppelte_iphones.txt und
    /// server.pem (Schlüssel, mit dem das iPhone den PC wiedererkennt).
    fn take_over(old: &std::path::Path, new: &std::path::Path) -> bool {
        if fs::rename(old, new).is_ok() {
            return true;
        }
        if fs::create_dir_all(new).is_err() {
            return false;
        }
        if let Ok(rd) = fs::read_dir(old) {
            for e in rd.flatten() {
                if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    let _ = fs::copy(e.path(), new.join(e.file_name()));
                }
            }
        }
        true
    }

    pub fn load() -> Self {
        let base = config_base();
        let dir = base.join("SynqX");
        // Umbenennung iPhoneSpiegel → SynqX: Einstellungen, gekoppelte iPhones und Farben mitnehmen
        let old = base.join("iPhoneSpiegel");
        if !dir.exists() && old.is_dir() && Self::take_over(&old, &dir) {
            let f = dir.join("einstellungen.txt");
            if let Ok(t) = fs::read_to_string(&f) {
                let t = t.replace("Einstellungen für iPhoneSpiegel", "Einstellungen für SynqX");
                // nur den alten Standardnamen ersetzen, einen selbst gewählten Namen behalten
                let t = t.lines().map(|l| if l.trim() == "name=iPhoneSpiegel" { "name=SynqX" } else { l }).collect::<Vec<_>>().join("\n") + "\n";
                let _ = fs::write(&f, t);
            }
        }
        let _ = fs::create_dir_all(&dir);
        // Protokolle klein halten: über 5 MB → in .alt.log verschieben
        for name in ["airplay.log", "app.log"] {
            rotate(&dir, name);
        }
        let file = dir.join("einstellungen.txt");
        let fresh = !file.exists();
        if fresh {
            let _ = fs::write(&file, DEFAULT);
        }
        let mut text = read_text(&file).unwrap_or_else(|| DEFAULT.to_string());
        // Alte Standardwerte (vor 09.12.2026) auf die neuen umstellen
        if text.contains("aufloesung=1920x1080") && text.contains("fps=60") && !text.contains("drehrichtung") {
            text = text
                .replace("aufloesung=1920x1080", "aufloesung=auto")
                .replace("fps=60", "fps=120");
            text.push_str("drehrichtung=auto\n");
            let _ = fs::write(&file, &text);
        }
        Self::parse(dir, &text, fresh)
    }

    /// Inhalt von `einstellungen.txt` auswerten (fehlende oder unbekannte Schlüssel = Standardwerte)
    fn parse(dir: PathBuf, text: &str, fresh: bool) -> Self {
        let mut s = Settings { dir, name: "SynqX".into(), size: AUTO_SIZE, fps: 120, pin: true, turn_auto: true, turn: 90.0, smooth: 1, media_rotate: true, window: None, debug_log: false, volume: 0.8, last_model: None, colors: Vec::new(), updates: true, h265: true, lang: 0, mini_key: MINI_KEY_DEFAULT, mini: None, present_key: PRESENT_KEY_DEFAULT, present_bg: 0, perf_overlay: false, topmost: false, vivid: true, setup_done: false };
        // Bestehende Installation (Datei schon von einer älteren Version gespeichert, die „einrichtung“ noch
        // nicht kannte): keine Einrichtungshilfe mehr. Neue Versionen schreiben immer einrichtung=fertig/offen.
        let mut setup_seen = !fresh && text.contains("lautstaerke=");
        let (mut alt_turn, mut letzte_turn) = (None, None);
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim().to_lowercase().as_str() {
                "name" if !v.is_empty() => s.name = airplay::fit_name(v).into(),
                "aufloesung" if v.eq_ignore_ascii_case("auto") => s.size = AUTO_SIZE,
                "aufloesung" if v.eq_ignore_ascii_case("max") || v.eq_ignore_ascii_case("maximal") => s.size = AUTO_SIZE, // „Maximal“ gab es kurz in 1.2.0, iOS sendet trotzdem höchstens 2160 Zeilen
                "aufloesung" => {
                    if let Some((w, h)) = v.split_once(['x', 'X']) {
                        if let (Ok(w), Ok(h)) = (w.trim().parse(), h.trim().parse()) {
                            // unsinnige Werte (Tippfehler in der Datei) würden den AirPlay-Dienst durcheinanderbringen
                            if (320..=4096).contains(&w) && (320..=4096).contains(&h) {
                                s.size = (w, h);
                            }
                        }
                    }
                }
                "fps" => s.fps = v.parse().unwrap_or(60).clamp(15, 120),
                "pin" => s.pin = !matches!(v.to_lowercase().as_str(), "aus" | "off" | "nein" | "0"),
                "drehrichtung" => {
                    alt_turn = Some(turn_of(v));
                    s.turn_auto = v.eq_ignore_ascii_case("auto") || v.eq_ignore_ascii_case("automatisch");
                }
                "drehrichtung_zuletzt" => letzte_turn = Some(turn_of(v)),
                "glaettung" => {
                    s.smooth = match v.to_lowercase().as_str() {
                        "aus" | "0" => 0,
                        "stark" | "2" => 2,
                        _ => 1,
                    }
                }
                "lautstaerke" => s.volume = v.parse::<f32>().ok().filter(|x| x.is_finite()).map_or(0.8, |x| x / 100.0).clamp(0.0, 1.0),
                "protokoll" => s.debug_log = v.to_lowercase().starts_with("ausf"),
                "videoformat" => s.h265 = !v.to_lowercase().contains("264"),
                "sprache" | "language" => {
                    s.lang = match v.to_lowercase().as_str() {
                        "de" | "deutsch" | "german" => 1,
                        "en" | "englisch" | "english" => 2,
                        _ => 0,
                    }
                }
                "updates" => s.updates = !matches!(v.to_lowercase().as_str(), "aus" | "nein" | "0"),
                "modell" if ["iPhone", "iPad", "Android"].iter().any(|k| v.starts_with(k)) => s.last_model = Some(v.to_string()),
                k if k.starts_with("farbe_") && !v.is_empty() => s.colors.push((k["farbe_".len()..].to_string(), v.to_string())),
                "fotos_drehen" => s.media_rotate = !matches!(v.to_lowercase().as_str(), "aus" | "nein" | "0"),
                "einrichtung" => setup_seen = v.eq_ignore_ascii_case("fertig"),
                "mini_taste" => {
                    if let Some(k) = parse_key(v) {
                        s.mini_key = k;
                    }
                }
                "praesentation_taste" => {
                    if let Some(k) = parse_key(v) {
                        s.present_key = k;
                    }
                }
                "praesentation_hintergrund" => {
                    if let Some(i) = PRESENT_BG_NAMES.iter().position(|n| n.eq_ignore_ascii_case(v)) {
                        s.present_bg = i as u8;
                    }
                }
                "leistungsanzeige" => s.perf_overlay = is_on(v),
                "vordergrund" => s.topmost = is_on(v),
                "farben" => s.vivid = !v.to_lowercase().starts_with("nat"),
                "mini_fenster" => {
                    let p: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).filter(|x: &f32| x.is_finite()).collect();
                    if p.len() == 3 && p[2] > 40.0 {
                        s.mini = Some((p[0] as i32, p[1] as i32, p[2]));
                    }
                }
                "fenster" => {
                    let p: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).filter(|x: &f32| x.is_finite()).collect();
                    if p.len() == 3 && p[2] > 50.0 {
                        s.window = Some((p[0] as i32, p[1] as i32, p[2]));
                    }
                }
                _ => {}
            }
        }
        s.setup_done = setup_seen;
        // Bis 2.1 gab es nur links/rechts, und gespeichert wurde immer etwas, auch ohne bewusste Wahl.
        // Solche Dateien kennen „zuletzt“ noch nicht: ab jetzt automatisch, der alte Wert bleibt als Rückfall.
        s.turn_auto |= letzte_turn.is_none();
        s.turn = if s.turn_auto { letzte_turn.or(alt_turn) } else { alt_turn }.unwrap_or(90.0);
        // änderbare Kürzel dürfen die festen Kürzel (Strg + I, Strg + T) nicht verdecken
        if [PERF_KEY, TOPMOST_KEY].contains(&s.mini_key) {
            s.mini_key = MINI_KEY_DEFAULT;
        }
        if [PERF_KEY, TOPMOST_KEY].contains(&s.present_key) {
            s.present_key = PRESENT_KEY_DEFAULT;
        }
        // beide Kürzel gleich (z. B. Mini-Modus auf Strg + P gelegt): Präsentationsmodus weicht aus
        if s.present_key == s.mini_key {
            s.present_key = if s.mini_key == PRESENT_KEY_DEFAULT { PRESENT_KEY_ALT } else { PRESENT_KEY_DEFAULT };
        }
        s
    }

    /// Alle Werte in `einstellungen.txt` schreiben (vom Einstellungsmenü aus)
    pub fn save(&self) {
        write_atomic(&self.dir.join("einstellungen.txt"), &self.to_text());
    }

    /// Inhalt für `einstellungen.txt`
    fn to_text(&self) -> String {
        let size = match self.size {
            AUTO_SIZE => "auto".to_string(),
            (w, h) => format!("{w}x{h}"),
        };
        let turn = if self.turn < 0.0 { "links" } else { "rechts" };
        let text = format!(
            "# Einstellungen für SynqX (werden auch im Menü in der App geändert)\n\
             name={}\naufloesung={}\nfps={}\npin={}\ndrehrichtung={}\ndrehrichtung_zuletzt={}\nglaettung={}\nfotos_drehen={}\nlautstaerke={}\n{}",
            self.name,
            size,
            self.fps,
            if self.pin { "an" } else { "aus" },
            if self.turn_auto { "auto" } else { turn },
            turn,
            ["aus", "auto", "stark"][self.smooth.min(2) as usize],
            if self.media_rotate { "an" } else { "aus" },
            (self.volume * 100.0).round() as i32,
            self.window.map(|(x, y, w)| format!("fenster={x},{y},{w:.0}\n")).unwrap_or_default()
        );
        let mut text = if self.debug_log { text + "protokoll=ausführlich\n" } else { text };
        if !self.updates {
            text += "updates=aus\n";
        }
        if !self.h265 {
            text += "videoformat=h264\n";
        }
        text += match self.lang {
            1 => "sprache=de\n",
            2 => "sprache=en\n",
            _ => "sprache=auto\n",
        };
        if let Some(m) = &self.last_model {
            text += &format!("modell={m}\n");
        }
        if self.mini_key != MINI_KEY_DEFAULT {
            text += &format!("mini_taste={},{}\n", self.mini_key.0, self.mini_key.1);
        }
        if let Some((x, y, w)) = self.mini {
            text += &format!("mini_fenster={x},{y},{w:.0}\n");
        }
        if self.present_key != PRESENT_KEY_DEFAULT {
            text += &format!("praesentation_taste={},{}\n", self.present_key.0, self.present_key.1);
        }
        text += &format!("praesentation_hintergrund={}\n", PRESENT_BG_NAMES[self.present_bg.min(2) as usize]);
        text += if self.perf_overlay { "leistungsanzeige=an\n" } else { "leistungsanzeige=aus\n" };
        text += if self.topmost { "vordergrund=an\n" } else { "vordergrund=aus\n" };
        text += if self.vivid { "farben=kraeftig\n" } else { "farben=natuerlich\n" };
        text += if self.setup_done { "einrichtung=fertig\n" } else { "einrichtung=offen\n" };
        for (id, name) in &self.colors {
            text += &format!("farbe_{id}={name}\n");
        }
        text
    }

    /// Ausgewählte Optionen für das Menü (Reihenfolge wie `ui::MENU_ROWS`)
    pub fn menu_choices(&self) -> [u8; 9] {
        let res = match self.size {
            AUTO_SIZE => 0,
            (1920, 1080) => 1,
            (2560, 1440) => 2,
            _ => 255,
        };
        let fps = if self.fps >= 120 { 1 } else if self.fps == 60 { 0 } else { 255 };
        [
            res,
            fps,
            self.smooth.min(2),
            if self.turn_auto { 0 } else if self.turn < 0.0 { 1 } else { 2 },
            self.media_rotate as u8,
            if self.pin { 0 } else { 1 },
            if self.updates { 0 } else { 1 },
            self.h265 as u8,
            self.lang.min(2),
        ]
    }

    /// gespeicherte Gehäusefarbe für ein Modell
    pub fn color_for(&self, id: &str) -> Option<&str> {
        let id = id.to_lowercase();
        self.colors.iter().find(|(k, _)| *k == id).map(|(_, v)| v.as_str())
    }

    pub fn set_color(&mut self, id: &str, name: &str) {
        let id = id.to_lowercase();
        self.colors.retain(|(k, _)| *k != id);
        self.colors.push((id, name.to_string()));
    }

    pub fn log(&self, msg: &str) {
        log_line(&self.dir, msg);
    }
}

/// Zeile mit Datum und Uhrzeit (Ortszeit) ins app.log schreiben, auch aus Hintergrund-Threads
pub fn log_line(dir: &std::path::Path, msg: &str) {
    let file = dir.join("app.log");
    // läuft die App wochenlang, darf das Protokoll nicht endlos wachsen
    if fs::metadata(&file).is_ok_and(|m| m.len() > MAX_LOG) {
        let _ = fs::rename(&file, dir.join("app.alt.log"));
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "[{}] {msg}", local_time());
    }
}

/// Ortszeit als „2026-12-21 21:45:46“
#[cfg(windows)]
fn local_time() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

#[cfg(not(windows))]
fn local_time() -> String {
    let tm = unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// Erst daneben schreiben, dann austauschen: Wird die App mitten im Speichern beendet (z. B. vom
/// Update-Setup), bleibt die alte Datei ganz, statt leer oder halb geschrieben zu sein.
fn write_atomic(file: &std::path::Path, text: &str) {
    let tmp = file.with_extension("neu");
    if fs::write(&tmp, text).is_ok() && fs::rename(&tmp, file).is_ok() {
        return;
    }
    // Austauschen geht nicht (z. B. Datei gerade gesperrt): wie früher direkt schreiben
    let _ = fs::remove_file(&tmp);
    let _ = fs::write(file, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Settings {
        Settings::parse(PathBuf::from("."), text, false)
    }

    #[test]
    fn speichern_ersetzt_ganz() {
        let dir = std::env::temp_dir().join(format!("synqx-settings-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("einstellungen.txt"), "x".repeat(5000)).unwrap();
        let mut s = Settings::parse(dir.clone(), DEFAULT, false);
        s.name = "Büro".into();
        s.save();
        let t = fs::read_to_string(dir.join("einstellungen.txt")).unwrap();
        assert_eq!(t, s.to_text());
        assert_eq!(parse(&t).name, "Büro");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "keine Zwischendatei übrig");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn fremde_kodierung_behaelt_die_einstellungen() {
        let dir = std::env::temp_dir().join(format!("synqx-kodierung-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("einstellungen.txt");
        let text = "name=Büro\nfps=60\npin=aus\n";
        let latin1: Vec<u8> = text.chars().map(|c| c as u8).collect();
        let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let bom: Vec<u8> = [0xef, 0xbb, 0xbf].into_iter().chain(text.bytes()).collect();
        for b in [text.as_bytes().to_vec(), latin1, utf16, bom] {
            fs::write(&f, b).unwrap();
            let s = parse(&read_text(&f).unwrap());
            assert_eq!((s.name.as_str(), s.fps, s.pin), ("Büro", 60, false));
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn protokoll_wird_beim_oeffnen_begrenzt() {
        let dir = std::env::temp_dir().join(format!("synqx-protokoll-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let s = Settings::parse(dir.clone(), "", false);
        fs::write(dir.join("airplay.log"), vec![b'x'; MAX_LOG as usize + 1]).unwrap();
        let f = s.open_log("airplay.log").unwrap();
        assert_eq!(f.metadata().unwrap().len(), 0);
        assert_eq!(fs::metadata(dir.join("airplay.alt.log")).unwrap().len(), MAX_LOG + 1);
        drop(f);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn letztes_geraet_auch_bei_android() {
        for id in ["iPhone18,1", "iPad13,18", "Android:0.0944:64.0:google", "Android"] {
            let mut s = parse("");
            s.last_model = Some(id.into());
            assert_eq!(parse(&s.to_text()).last_model.as_deref(), Some(id));
        }
        assert_eq!(parse("modell=Unsinn\n").last_model, None);
    }

    #[test]
    fn unsinnige_zahlen() {
        assert_eq!(parse("lautstaerke=nan\n").volume, 0.8);
        assert_eq!(parse("lautstaerke=inf\n").volume, 0.8);
        assert_eq!(parse("fenster=1,2,inf\n").window, None);
    }

    #[test]
    fn unsinnige_aufloesung_wird_ignoriert() {
        assert_eq!(parse("aufloesung=0x0\n").size, AUTO_SIZE);
        assert_eq!(parse("aufloesung=99999x1080\n").size, AUTO_SIZE);
        assert_eq!(parse("aufloesung=2560x1440\n").size, (2560, 1440));
    }

    #[test]
    fn drehrichtung_automatisch_oder_fest() {
        // Datei einer älteren Version: automatisch, der alte Wert ist der Rückfall
        let s = parse("drehrichtung=links\n");
        assert_eq!((s.turn_auto, s.turn, s.menu_choices()[3]), (true, -90.0, 0));
        assert_eq!((parse("").turn_auto, parse("").turn), (true, 90.0));
        for (auto, turn, wahl) in [(true, -90.0, 0), (true, 90.0, 0), (false, -90.0, 1), (false, 90.0, 2)] {
            let r = parse(&Settings { turn_auto: auto, turn, ..parse("") }.to_text());
            assert_eq!((r.turn_auto, r.turn, r.menu_choices()[3]), (auto, turn, wahl));
        }
    }

    #[test]
    fn protokoll_mit_ortszeit() {
        // „2026-12-21 21:45:46“
        let t = local_time();
        assert_eq!(t.len(), 19, "{t}");
        assert!(t.starts_with("20") && t.as_bytes()[10] == b' ' && t.as_bytes()[13] == b':');
    }

    #[test]
    fn praesentation_standardwerte() {
        // ältere Datei ohne die neuen Schlüssel: Standardwerte
        let s = parse(DEFAULT);
        assert_eq!(s.present_key, PRESENT_KEY_DEFAULT);
        assert_eq!(s.present_bg, 0);
        assert_eq!(s.mini_key, MINI_KEY_DEFAULT);
    }

    #[test]
    fn praesentation_lesen_und_schreiben() {
        let mut s = parse(DEFAULT);
        s.present_key = (MOD_ALT | MOD_SHIFT, 0x70);
        s.present_bg = 1;
        s.mini_key = (MOD_CTRL, 0x4B);
        let t = s.to_text();
        assert!(t.contains("praesentation_taste=6,112\n"));
        assert!(t.contains("praesentation_hintergrund=synqx\n"));
        let r = parse(&t);
        assert_eq!(r.present_key, (MOD_ALT | MOD_SHIFT, 0x70));
        assert_eq!(r.present_bg, 1);
        assert_eq!(r.mini_key, (MOD_CTRL, 0x4B));
        // Standard-Kürzel wird nicht geschrieben, der Hintergrund immer
        s.present_key = PRESENT_KEY_DEFAULT;
        s.present_bg = 2;
        let t = s.to_text();
        assert!(!t.contains("praesentation_taste"));
        assert_eq!(parse(&t).present_bg, 2);
        assert_eq!(parse(&t).present_key, PRESENT_KEY_DEFAULT);
    }

    #[test]
    fn praesentation_ungueltige_werte() {
        let s = parse("praesentation_taste=1,0\npraesentation_hintergrund=bunt\n");
        assert_eq!(s.present_key, PRESENT_KEY_DEFAULT);
        assert_eq!(s.present_bg, 0);
        let s = parse("praesentation_taste=x\npraesentation_hintergrund=SynqX\n");
        assert_eq!(s.present_key, PRESENT_KEY_DEFAULT);
        assert_eq!(s.present_bg, 1);
        // unbekannte Umschalt-Bits werden ausgefiltert
        assert_eq!(parse("praesentation_taste=255,80\n").present_key, (MOD_CTRL | MOD_SHIFT | MOD_ALT, 0x50));
    }

    #[test]
    fn leistungsanzeige_und_vordergrund() {
        // ältere Datei ohne die Schlüssel: beides aus
        let s = parse(DEFAULT);
        assert!(!s.perf_overlay);
        assert!(!s.topmost);
        // lesen und schreiben
        let mut s = parse("leistungsanzeige=an\nvordergrund=AN\n");
        assert!(s.perf_overlay);
        assert!(s.topmost);
        let t = s.to_text();
        assert!(t.contains("leistungsanzeige=an\n") && t.contains("vordergrund=an\n"));
        let r = parse(&t);
        assert!(r.perf_overlay && r.topmost);
        s.perf_overlay = false;
        s.topmost = false;
        let t = s.to_text();
        assert!(t.contains("leistungsanzeige=aus\n") && t.contains("vordergrund=aus\n"));
        let r = parse(&t);
        assert!(!r.perf_overlay && !r.topmost);
        // unbekannte Werte = aus
        let s = parse("leistungsanzeige=vielleicht\nvordergrund=\n");
        assert!(!s.perf_overlay && !s.topmost);
    }

    #[test]
    fn farben_kraeftig_oder_natuerlich() {
        // ältere Datei ohne den Schlüssel: kräftig
        let mut s = parse(DEFAULT);
        assert!(s.vivid);
        s.vivid = false;
        assert!(!parse(&s.to_text()).vivid);
        s.vivid = true;
        assert!(parse(&s.to_text()).vivid);
        assert!(!parse("farben=Natürlich\n").vivid);
        // Gehäusefarben (farbe_…) werden nicht verwechselt
        assert!(parse("farbe_iphone18,1=Natur\n").vivid);
    }

    #[test]
    fn feste_kuerzel_nicht_ueberdeckt() {
        // Mini-/Präsentations-Kürzel von Hand auf Strg + I bzw. Strg + T gelegt: zurück auf den Standard
        let s = parse("mini_taste=1,73\npraesentation_taste=1,84\n");
        assert_eq!(s.mini_key, MINI_KEY_DEFAULT);
        assert_eq!(s.present_key, PRESENT_KEY_DEFAULT);
        let s = parse("mini_taste=1,84\npraesentation_taste=1,73\n");
        assert_eq!(s.mini_key, MINI_KEY_DEFAULT);
        assert_eq!(s.present_key, PRESENT_KEY_DEFAULT);
        // mit Umschalt bleiben sie erlaubt
        let s = parse("mini_taste=3,73\n");
        assert_eq!(s.mini_key, (MOD_CTRL | MOD_SHIFT, 0x49));
        // Standard-Kürzel weichen den festen nicht aus
        for k in [MINI_KEY_DEFAULT, PRESENT_KEY_DEFAULT, PRESENT_KEY_ALT] {
            assert!(![PERF_KEY, TOPMOST_KEY].contains(&k));
        }
    }

    #[test]
    fn praesentation_kuerzel_kollidiert_nicht_mit_mini() {
        // Mini-Modus wurde früher auf Strg + P gelegt: Präsentation weicht auf Strg + Umschalt + P aus
        let s = parse("mini_taste=1,80\n");
        assert_eq!(s.mini_key, PRESENT_KEY_DEFAULT);
        assert_eq!(s.present_key, PRESENT_KEY_ALT);
        // beide gleich gesetzt (Datei von Hand geändert): Präsentation zurück auf den Standard
        let s = parse("mini_taste=3,80\npraesentation_taste=3,80\n");
        assert_eq!(s.present_key, PRESENT_KEY_DEFAULT);
        assert_ne!(s.present_key, s.mini_key);
    }
}
