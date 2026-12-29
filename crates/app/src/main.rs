//! SynqX – spiegelt iPhone (AirPlay) und Android (scrcpy) auf den Windows-PC.
//!
//! Ein rahmenloses, transparentes Fenster zeigt ein schwebendes iPhone (Rahmen passend
//! zum erkannten Modell) mit gläserner, minimalistischer Seitenleiste rechts.
//! Das Bild kommt von `airplay-bridge.exe` (UxPlay-Protokollkern), wird auf der
//! Grafikkarte dekodiert und ohne Umweg über DirectComposition angezeigt.
//!
//! Bedienung:
//!   Leertaste  Pause an/aus
//!   F11 / Doppelklick aufs Handy   Vollbild an/aus,  Esc  Vollbild/Präsentation/Menü verlassen
//!   Strg + P (änderbar)  Präsentationsmodus: Handy mit Rahmen mittig vor ruhigem Hintergrund, Esc beendet ihn
//!   Strg + I  Leistungsanzeige an/aus,  Strg + T  immer im Vordergrund an/aus
//!   Pfeil hoch/runter oder Mausrad über dem Lautsprecher  Lautstärke,  Klick darauf  stumm
//!   Schieberegler-Symbol  Einstellungsmenü;  Tray-Symbol  Anzeigen/Einstellungen/Beenden

#![windows_subsystem = "windows"]

mod absturz;
mod anim;
mod bericht;
mod drehbild;
mod drehung;
mod farbe;
mod glanz;
mod kabel;
mod leistung;
mod modelle;
mod netz;
mod rahmen;
mod schaerfe;
mod settings;
mod tray;
mod ui;
mod update;
mod verkleinern;
#[cfg(test)]
mod vorschau;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use airplay::cable::{Cable, Device};
use airplay::lang::{english, tr};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, CreateWaitableTimerExW, GetCurrentProcess, ProcessPowerThrottling, SetEvent, SetPriorityClass, SetProcessInformation,
    SetWaitableTimer, ABOVE_NORMAL_PRIORITY_CLASS, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::*;

use settings::{log_line, Settings};
use ui::{Button, Layout, Shape, Style};

/// Eingaben, die die Fensterprozedur sammelt und die Hauptschleife abarbeitet.
/// So wird der App-Zustand nie innerhalb der Fensterprozedur verändert
/// (SetWindowPos ruft die Prozedur verschachtelt auf).
#[derive(Clone, Copy, Debug)]
enum Input {
    MouseMove(f32, f32),
    MouseLeave,
    /// Maustaste gedrückt (für die Drück-Animation der Knöpfe)
    Down(f32, f32),
    Click(f32, f32),
    /// Mausrad, und ob Strg dabei gehalten war
    Wheel(f32, f32, i16, bool),
    /// Taste, die beim Drücken gehaltenen Umschalttasten (settings::MOD_CTRL | MOD_SHIFT | MOD_ALT) und ob es
    /// eine automatische Tastenwiederholung ist (Taste wird gehalten, lparam Bit 30)
    Key(u16, u8, bool),
    Char(u16),
    DoubleClickPhone,
    Resized,
    /// Verschieben/Größe ändern beendet: Position merken
    MoveEnd,
    /// Explorer neu gestartet: Tray-Symbol wieder anlegen
    TrayReadd,
    /// Bildschirmauflösung / Monitore geändert
    DisplayChanged,
    DpiChanged(u32, RECT),
    Close,
    TrayShow,
    TraySettings,
    /// Minimieren über die Taskleiste / das Fenstermenü (mit Animation)
    Minimize,
}

thread_local! {
    static INPUTS: RefCell<Vec<Input>> = const { RefCell::new(Vec::new()) };
    /// Aktuelles Layout (Kopie) für Hit-Tests und Seitenverhältnis in der Fensterprozedur.
    static LAYOUT: Cell<Option<Layout>> = const { Cell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    /// Größe ändern per Maus: (Kanten-Bits, Mausposition beim Start, Fensterrechteck beim Start)
    static RESIZE: Cell<Option<(u8, POINT, RECT)>> = const { Cell::new(None) };
    /// Fenster verschieben per Maus (siehe `Drag`)
    static DRAG: Cell<Option<Drag>> = const { Cell::new(None) };
    /// Nachricht „TaskbarCreated“ (Explorer neu gestartet)
    static TASKBAR_MSG: Cell<u32> = const { Cell::new(0) };
    /// Präsentationsmodus: Mauszeiger ausgeblendet, solange er an dieser Stelle steht
    static CURSOR_HIDDEN: Cell<Option<POINT>> = const { Cell::new(None) };
    /// Minimier-Animation: vorbereitetes Ausblenden fürs Wiederherstellen (siehe `hide_for_restore`)
    static RESTORE_FADE: RefCell<Option<RestoreFade>> = const { RefCell::new(None) };
    /// … von der Fensterprozedur ausgeführt: dieser Deckkraft-Effekt liegt jetzt auf dem Visual
    static RESTORE_HIDDEN: RefCell<Option<IDCompositionEffectGroup>> = const { RefCell::new(None) };
}

/// Verschieben machen wir selbst: Windows' eigenes Verschieben hält die Hauptschleife an, solange die Maustaste
/// gedrückt ist – das Handybild stünde still und liefe danach dem Rückstand hinterher.
#[derive(Clone, Copy)]
struct Drag {
    /// Mausposition beim Drücken
    start: POINT,
    /// Griffpunkt als Anteil der Fenstergröße (stimmt auch, wenn sich die Größe unterwegs ändert, z. B. auf
    /// einem Monitor mit anderer Skalierung)
    grip: (f32, f32),
    /// die Maus hat sich weit genug bewegt (sonst ist es nur ein Klick)
    moved: bool,
}

impl Drag {
    fn new(p: POINT, r: &RECT) -> Self {
        let (w, h) = ((r.right - r.left).max(1) as f32, (r.bottom - r.top).max(1) as f32);
        Drag { start: p, grip: ((p.x - r.left) as f32 / w, (p.y - r.top) as f32 / h), moved: false }
    }

    /// Neue linke obere Ecke, damit der Griffpunkt unter der Maus bleibt
    fn target(&self, p: POINT, r: &RECT) -> (i32, i32) {
        let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        (p.x - (self.grip.0 * w).round() as i32, p.y - (self.grip.1 * h).round() as i32)
    }
}

/// Fenster ist nach der Minimier-Animation minimiert und für die Taskleisten-Vorschau / Alt + Tab wieder normal
/// sichtbar. Damit es beim Wiederherstellen nicht kurz voll aufblitzt und dann erst einblendet, setzt die
/// Fensterprozedur das Visual schon auf unsichtbar, bevor Windows das Fenster wieder zeigt (die Hauptschleife
/// blendet danach weich ein).
struct RestoreFade {
    dcomp: IDCompositionDevice,
    visual: IDCompositionVisual,
    effect: IDCompositionEffectGroup,
    w: f32,
    h: f32,
}

/// Aus der Fensterprozedur (Fenster ist noch minimiert und wird gleich wiederhergestellt): Inhalt sofort
/// unsichtbar und klein stellen. Nur einmal je Minimieren; die Hauptschleife übernimmt den Zustand
/// (`App::adopt_restore_hide`) und blendet ein, sobald das Fenster nicht mehr minimiert ist – bleibt es doch
/// minimiert, macht sie es nach kurzer Zeit wieder sichtbar. So bleibt nichts unsichtbar hängen.
unsafe fn hide_for_restore() {
    let Some(f) = RESTORE_FADE.with(|c| c.borrow_mut().take()) else { return };
    let _ = (|| -> Result<()> {
        f.effect.SetOpacity2(0.0)?;
        f.visual.SetEffect(&f.effect)?;
        f.visual.SetTransform2(&window_fx_matrix(f.w, f.h, 0.0))?;
        f.dcomp.Commit()
    })();
    // auch wenn ein Schritt fehlschlug: die Hauptschleife setzt das Visual danach in jedem Fall wieder sauber
    RESTORE_HIDDEN.with(|c| *c.borrow_mut() = Some(f.effect));
}

/// Mauszeiger ausblenden (Präsentationsmodus, Maus steht still). Bewegt sich die Maus, kommt er wieder.
unsafe fn hide_cursor() {
    // Position nicht lesbar (z. B. gesperrter Bildschirm): trotzdem als ausgeblendet merken, sonst versucht es
    // die Hauptschleife alle 50 ms erneut. Die nächste echte Mausbewegung zeigt den Zeiger wieder.
    let mut p = POINT::default();
    if GetCursorPos(&mut p).is_err() {
        p = POINT::default();
    }
    CURSOR_HIDDEN.with(|c| c.set(Some(p)));
    SetCursor(None);
}

/// Mauszeiger wieder zeigen (falls er ausgeblendet war)
unsafe fn show_cursor() {
    if CURSOR_HIDDEN.with(|c| c.take()).is_some() {
        if let Ok(c) = LoadCursorW(None, IDC_ARROW) {
            SetCursor(Some(c));
        }
    }
}

fn cursor_hidden() -> bool {
    CURSOR_HIDDEN.with(|c| c.get()).is_some()
}

/// Verschiebung/Skalierung des Fensterinhalts bei der Minimier-Animation (`v` = 1 normal, 0 ganz minimiert):
/// schrumpft um die Mitte der Unterkante (Richtung Taskleiste) und rutscht dabei etwas nach unten
fn window_fx_matrix(w: f32, h: f32, v: f32) -> windows_numerics::Matrix3x2 {
    let v = v.clamp(0.0, 1.0);
    let k = 0.8 + 0.2 * v;
    let dy = (1.0 - v) * h * 0.05;
    windows_numerics::Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: (1.0 - k) * w / 2.0, M32: (1.0 - k) * h + dy }
}

/// Sind Fenster-Animationen in Windows eingeschaltet? (Einstellungen → Barrierefreiheit → Animationseffekte
/// bzw. „Animation beim Minimieren und Maximieren“). Sonst wird ohne Animation minimiert.
unsafe fn window_animations() -> bool {
    let mut client: i32 = 1;
    let client_ok = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut client as *mut i32 as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok();
    let mut ai = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 1 };
    let ai_ok = SystemParametersInfoW(SPI_GETANIMATION, ai.cbSize, Some(&mut ai as *mut ANIMATIONINFO as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok();
    // Abfrage fehlgeschlagen: wie bisher animieren
    (!client_ok || client != 0) && (!ai_ok || ai.iMinAnimate != 0)
}

/// Ist das Tastenkürzel schon vergeben (feste Kürzel der App oder `other`, das andere änderbare Kürzel)?
fn shortcut_taken(mods: u8, vk: u16, other: (u8, u16)) -> bool {
    let k = VIRTUAL_KEY(vk);
    let plain = mods & (settings::MOD_CTRL | settings::MOD_ALT) == 0;
    let ctrl = mods & settings::MOD_CTRL != 0 && mods & settings::MOD_ALT == 0;
    let alt = mods & settings::MOD_ALT != 0;
    (mods, vk) == other
        || (plain && matches!(k, VK_SPACE | VK_F11 | VK_M | VK_RETURN | VK_TAB | VK_BACK | VK_ESCAPE | VK_UP | VK_DOWN))
        || (ctrl && matches!(k, VK_0 | VK_NUMPAD0 | VK_F | VK_OEM_COMMA | VK_I | VK_T))
        || (alt && matches!(k, VK_F4 | VK_SPACE | VK_TAB))
}

/// Kanten-Bits (1 links, 2 rechts, 4 oben, 8 unten) → WMSZ_*
fn wmsz(e: u8) -> u32 {
    match e {
        1 => WMSZ_LEFT,
        2 => WMSZ_RIGHT,
        4 => WMSZ_TOP,
        8 => WMSZ_BOTTOM,
        5 => WMSZ_TOPLEFT,
        6 => WMSZ_TOPRIGHT,
        9 => WMSZ_BOTTOMLEFT,
        _ => WMSZ_BOTTOMRIGHT,
    }
}

/// Mauszeiger für eine Kante/Ecke
fn resize_cursor(e: u8) -> PCWSTR {
    match e {
        1 | 2 => IDC_SIZEWE,
        4 | 8 => IDC_SIZENS,
        5 | 10 => IDC_SIZENWSE,
        _ => IDC_SIZENESW,
    }
}

/// Fensterrechteck so anpassen, dass das Handy seine Form behält. `edge` ist die gezogene
/// Kante (WMSZ_*), die gegenüberliegende Seite bleibt stehen. Bei Ecken entscheidet
/// `by_height`, ob die Höhe oder die Breite die Größe vorgibt.
fn fit_rect(l: &Layout, edge: u32, by_height: bool, r: &mut RECT) {
    let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
    let ratio = l.shape.ratio();
    let vertical_only = edge == WMSZ_TOP || edge == WMSZ_BOTTOM;
    let horizontal_only = edge == WMSZ_LEFT || edge == WMSZ_RIGHT;
    let use_h = vertical_only || (!horizontal_only && by_height);
    let (nw, nh) = if l.mini {
        // Mini-Fenster: nur der Bildschirm, kurze Seite aus der gezogenen Kante
        let a = l.shape.aspect.max(1.0);
        let short = match (use_h, l.landscape) {
            (true, false) => h / a,
            (true, true) => h,
            (false, false) => w,
            (false, true) => w / a,
        };
        Layout::mini_size(short.max(48.0), a, l.landscape)
    } else {
        let pw = if use_h {
            Layout::phone_w_from_height(l.scale, h, ratio, l.landscape)
        } else {
            Layout::phone_w_from_window(l.scale, w, f32::MAX, ratio, l.landscape)
        };
        Layout::window_size(l.scale, pw, ratio, l.landscape)
    };
    let (nw, nh) = (nw.round() as i32, nh.round() as i32);
    if matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
        r.left = r.right - nw;
    } else if horizontal_only || !vertical_only {
        r.right = r.left + nw;
    } else {
        // nur oben/unten gezogen: Breite gleichmäßig um die Mitte ändern
        let cx = (r.left + r.right) / 2;
        r.left = cx - nw / 2;
        r.right = r.left + nw;
    }
    if matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
        r.top = r.bottom - nh;
    } else if horizontal_only {
        // nur links/rechts gezogen: Höhe gleichmäßig um die Mitte ändern
        let cy = (r.top + r.bottom) / 2;
        r.top = cy - nh / 2;
        r.bottom = r.top + nh;
    } else {
        r.bottom = r.top + nh;
    }
}

/// So lange wartet ein neuer Nutzer, bis der Warte-Bildschirm die häufigsten Gründe nennt
const FIRST_HINT: Duration = Duration::from_secs(45);

/// Nach so vielen Zeichenfehlern in Folge wird die Grafik neu aufgebaut
const RENDER_FAILS: u32 = 8;

const WM_MOUSELEAVE: u32 = 0x02A3;

/// Präsentationsmodus: so lange steht der Hinweis „Esc zum Beenden“ (inkl. Ausblenden) …
const PRESENT_HINT_SECS: f32 = 2.5;
/// … und nach so vielen Sekunden Stillstand verschwindet der Mauszeiger
const PRESENT_CURSOR_SECS: f32 = 2.0;
/// Minimier-Animation: so lange nach dem Minimieren bleibt der Inhalt unsichtbar (Windows' eigene
/// Minimier-Animation zeigt sonst kurz das volle Fenster), danach ist er für die Vorschau wieder normal
const MIN_RESET_MS: u64 = 600;

/// Ereignisse vom Android-Handy tragen diese Kennung statt der AirPlay-Generation
const ANDROID_GEN: u32 = u32::MAX;

/// Längste Bildseite für Android: „Auto“ reicht für jedes Handy in voller Auflösung (die meisten haben 2340 bis 2520,
/// die größten 3200 Punkte). Mit H.264 und im WLAN begrenzt der Android-Teil selbst, siehe `params` dort;
/// Handys mit schwachem Encoder verkleinert scrcpy.
fn android_size(s: &Settings) -> u32 {
    match s.size {
        (1920, 1080) => 1920,
        (2560, 1440) => 2304,
        _ => 3200,
    }
}

/// Monotone Uhr in Nanosekunden (QueryPerformanceCounter, wie in airplay-bridge)
fn qpc_ns() -> u64 {
    let (mut c, mut f) = (0i64, 0i64);
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    let f = f.max(1) as u64;
    let c = c.max(0) as u64;
    (c / f) * 1_000_000_000 + (c % f) * 1_000_000_000 / f
}

/// App-Symbol zur Laufzeit zeichnen: kleines iPhone mit Farbverlauf und Dynamic Island
unsafe fn make_icon(size: i32) -> HICON {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else { return HICON::default() };
    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
    let s = size as f32;
    // Abstand zu einem abgerundeten Rechteck (negativ = innen)
    let sdf = |x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32| {
        let qx = (x - cx).abs() - (hw - r);
        let qy = (y - cy).abs() - (hh - r);
        let ox = qx.max(0.0);
        let oy = qy.max(0.0);
        (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
    };
    let (cx, cy, hw, hh, r) = (s / 2.0, s / 2.0, s * 0.27, s * 0.46, s * 0.12);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d_body = sdf(fx, fy, cx, cy, hw, hh, r);
            let d_screen = sdf(fx, fy, cx, cy, hw - s * 0.045, hh - s * 0.045, r * 0.75);
            let d_island = sdf(fx, fy, cx, cy - hh + s * 0.1, s * 0.08, s * 0.03, s * 0.03);
            let a_body = (0.5 - d_body).clamp(0.0, 1.0);
            let a_screen = (0.5 - d_screen).clamp(0.0, 1.0);
            let a_island = (0.5 - d_island).clamp(0.0, 1.0);
            // Rahmen hellgrau, Bildschirm Verlauf lila → petrol, Island schwarz
            let t = (fy / s).clamp(0.0, 1.0);
            let scr = [0x2b as f32 * (1.0 - t) + 0x0b as f32 * t, 0x1f as f32 * (1.0 - t) + 0x5d as f32 * t, 0x5c as f32 * (1.0 - t) + 0x7a as f32 * t];
            let frame = [0xd8 as f32, 0xda as f32, 0xde as f32];
            let mut c = [0f32; 3];
            for i in 0..3 {
                c[i] = frame[i] * (1.0 - a_screen) + scr[i] * a_screen;
                c[i] *= 1.0 - a_island;
            }
            let a = a_body;
            // vormultipliziertes BGRA
            px[(y * size + x) as usize] = ((a * 255.0) as u32) << 24
                | ((c[0] * a) as u32) << 16
                | ((c[1] * a) as u32) << 8
                | (c[2] * a) as u32;
        }
    }
    let mask = CreateBitmap(size, size, 1, 1, None);
    let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let icon = CreateIconIndirect(&info).unwrap_or_default();
    let _ = DeleteObject(color.into());
    let _ = DeleteObject(mask.into());
    icon
}

/// App-Symbol aus der .exe (Ressource 1, Emins Icon). Ersatz: zur Laufzeit gezeichnetes Symbol.
unsafe fn app_icon(size: i32) -> HICON {
    if let Ok(inst) = GetModuleHandleW(None) {
        #[allow(clippy::manual_dangling_ptr)] // MAKEINTRESOURCE(1)
        let id = PCWSTR(1usize as *const u16);
        if let Ok(h) = LoadImageW(Some(inst.into()), id, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) {
            return HICON(h.0);
        }
    }
    make_icon(size)
}

const WM_TRAY: u32 = WM_APP + 1;
/// Wahl im Menü am Symbol neben der Uhr (WPARAM = TRAY_…)
const WM_TRAY_CHOICE: u32 = WM_APP + 0x51;
const TRAY_SHOW: usize = 1;
const TRAY_SETTINGS: usize = 2;
const TRAY_QUIT: usize = 3;

fn push(i: Input) {
    INPUTS.with(|q| q.borrow_mut().push(i));
}

/// Datenordner für Absturzmeldungen (gleicher Ort wie in settings.rs)
fn data_dir() -> std::path::PathBuf {
    std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(".")).join("SynqX")
}

/// Absturz außerhalb von Rust: protokollieren, neu starten, danach normale Windows-Behandlung
unsafe extern "system" fn native_crash(info: *const EXCEPTION_POINTERS) -> i32 {
    let (code, at) = match info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) {
        Some(r) => (r.ExceptionCode.0 as u32, r.ExceptionAddress as usize),
        None => (0, 0),
    };
    let neu = absturz::restart();
    log_line(&data_dir(), &format!("ABSTURZ (Ausnahme {code:#010x} bei {at:#x}){}", if neu { " (SynqX startet neu)" } else { "" }));
    0 // EXCEPTION_CONTINUE_SEARCH
}

/// Bilder pünktlich zeigen, auch wenn ein anderes Programm (Spiel, Download) den PC auslastet: etwas Vorrang und keine
/// Stromspar-Bremse, die Windows 11 sonst Fenstern im Hintergrund auferlegt. Gibt zurück, ob beides klappte.
fn vorrang() -> bool {
    unsafe {
        let me = GetCurrentProcess();
        // Windows 10 kennt den Teil mit den Zeitgebern noch nicht
        let bremse_aus = [PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED]
            .into_iter()
            .any(|mask| {
                let st = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: mask, StateMask: 0 };
                SetProcessInformation(me, ProcessPowerThrottling, &st as *const _ as *const _, std::mem::size_of_val(&st) as u32).is_ok()
            });
        SetPriorityClass(me, ABOVE_NORMAL_PRIORITY_CLASS).is_ok() && bremse_aus
    }
}

fn main() -> Result<()> {
    absturz::begin();
    // Absturz: Ursache ins app.log schreiben, damit sie sich später finden lässt
    std::panic::set_hook(Box::new(|info| {
        let wo = info.location().map(|l| format!(" ({}:{})", l.file(), l.line())).unwrap_or_default();
        let was = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let neu = absturz::restart();
        log_line(&data_dir(), &format!("ABSTURZ{wo}: {was}{}", if neu { " (SynqX startet neu)" } else { "" }));
    }));
    unsafe {
        // Abstürze außerhalb von Rust (z. B. im Grafiktreiber)
        SetUnhandledExceptionFilter(Some(native_crash));
    }
    vorrang();
    let r = run_app();
    if let Err(e) = &r {
        // Fehler beim Start (z. B. Grafiktreiber): melden statt still zu verschwinden
        log_line(&data_dir(), &format!("Fehler: {e}"));
        let text: Vec<u16> = format!("{}\n\n{e}\0", tr("SynqX konnte nicht starten.", "SynqX could not start.")).encode_utf16().collect();
        unsafe {
            MessageBoxW(None, PCWSTR(text.as_ptr()), w!("SynqX"), MB_OK | MB_ICONERROR);
        }
    }
    r
}

/// Läuft SynqX schon? Dann dieses Fenster nach vorne holen und true zurückgeben.
/// Zwei Instanzen würden sich um den AirPlay-Empfang streiten.
unsafe fn already_running() -> bool {
    // Handle bei Erfolg bewusst offen lassen: gilt bis zum Beenden der App
    let taken = || {
        let m = CreateMutexW(None, true, w!("Local\\SynqX-Instanz"));
        let exists = m.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS;
        if let (Ok(m), true) = (m, exists) {
            let _ = CloseHandle(m); // sonst hielte diese App den Namen selbst fest
        }
        exists
    };
    if absturz::other_running(taken) {
        if let Ok(h) = FindWindowW(w!("SynqXWindow"), None) {
            // „Async“: Hängt die laufende App gerade, soll dieser Start nicht mit ihr hängen
            let _ = ShowWindowAsync(h, SW_SHOW);
            let _ = ShowWindowAsync(h, SW_RESTORE);
            let _ = SetForegroundWindow(h);
        }
        return true;
    }
    false
}

fn run_app() -> Result<()> {
    unsafe {
        if already_running() {
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        decoder::startup()?;
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("SynqXWindow");
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);

        // Startgröße wird nach dem Erzeugen anhand der DPI gesetzt.
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
            class,
            w!("SynqX"),
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            400,
            800,
            None,
            None,
            Some(instance),
            None,
        )?;

        let mut app = App::new(hwnd)?;
        app.place_initial()?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        if app.settings.topmost {
            app.apply_topmost();
        }
        TASKBAR_MSG.with(|m| m.set(RegisterWindowMessageW(w!("TaskbarCreated"))));
        app.tray(true);
        // Fenster-/Taskleisten-Symbol
        let big = app_icon(GetSystemMetrics(SM_CXICON).max(32));
        let small = app_icon(GetSystemMetrics(SM_CXSMICON).max(16));
        SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(big.0 as isize)));
        SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(small.0 as isize)));
        app.start_bridge();
        app.start_android();
        let wake = app.wake.0 as isize;
        netz::watch(app.public_net.clone(), app.usb.clone(), move || {
            let _ = SetEvent(HANDLE(wake as *mut core::ffi::c_void));
        });
        if absturz::restarted() {
            app.pair_note = Some((
                ui::WaitIcon::Warning,
                tr("SynqX wurde neu gestartet", "SynqX was restarted").into(),
                tr("Es gab einen Fehler. Bitte am Gerät neu verbinden.", "There was a problem. Please reconnect on your device.").into(),
                Instant::now(),
            ));
            app.settings.log("Neustart nach Absturz");
        }
        // erster Start: Einrichtungshilfe zeigen
        if !app.settings.setup_done {
            app.open_setup();
        }
        app.run()
    }
}

// ---------------------------------------------------------------------------
// Grafik
// ---------------------------------------------------------------------------

struct Gfx {
    d3d: ID3D11Device,
    swapchain: IDXGISwapChain1,
    dc: ID2D1DeviceContext,
    dcomp: IDCompositionDevice,
    _target: Option<IDCompositionTarget>,
    visual: IDCompositionVisual,
    /// Deckkraft des ganzen Fensters (nur während der Minimier-Animation gesetzt)
    effect: Option<IDCompositionEffectGroup>,
    dwrite: IDWriteFactory,
    /// Farbtabelle für das gespiegelte Bild
    farbe: farbe::Farbe,
    width: u32,
    height: u32,
    /// ohne Grafikkarte (nur wenn es beim Start nicht anders ging)
    software: bool,
}

impl Gfx {
    /// `software`: ohne Grafikkarte zeichnen (virtuelle Maschine, fehlender Treiber). Nur als Ausweg beim Start:
    /// Nach einem Treiber-Neustart würde die App sonst dauerhaft langsam bleiben.
    unsafe fn new(hwnd: HWND, width: u32, height: u32, software: bool) -> Result<Self> {
        let mut d3d: Option<ID3D11Device> = None;
        D3D11CreateDevice(
            None,
            if software { D3D_DRIVER_TYPE_WARP } else { D3D_DRIVER_TYPE_HARDWARE },
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d3d),
            None,
            None,
        )?;
        let d3d = d3d.ok_or_else(|| Error::from(E_FAIL))?;
        let dxgi_device: IDXGIDevice = d3d.cast()?;
        if let Ok(d1) = d3d.cast::<IDXGIDevice1>() {
            // höchstens 1 Bild in der Warteschlange → geringe Verzögerung
            let _ = d1.SetMaximumFrameLatency(1);
        }
        let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;

        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width.max(1),
            Height: height.max(1),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        let swapchain = factory.CreateSwapChainForComposition(&dxgi_device, &desc, None)?;

        let d2d_factory: ID2D1Factory1 =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
        let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

        let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
        let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
        let visual = dcomp.CreateVisual()?;
        visual.SetContent(&swapchain)?;
        target.SetRoot(&visual)?;
        dcomp.Commit()?;

        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

        let gfx = Self {
            d3d,
            swapchain,
            dc,
            dcomp,
            _target: Some(target),
            visual,
            effect: None,
            dwrite,
            farbe: Default::default(),
            width: width.max(1),
            height: height.max(1),
            software,
        };
        gfx.bind_target()?;
        Ok(gfx)
    }

    unsafe fn bind_target(&self) -> Result<()> {
        let surface: IDXGISurface = self.swapchain.GetBuffer(0)?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let bitmap = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
        self.dc.SetTarget(&bitmap);
        Ok(())
    }

    /// Ganzes Fenster per DirectComposition verkleinern und ausblenden (Minimier-Animation), ohne neu zu zeichnen.
    /// `v` = 1: unverändert (Einheitsmatrix, kein Effekt), 0: klein, nach unten gerutscht und unsichtbar.
    unsafe fn set_window_fx(&mut self, v: f32) -> Result<()> {
        let v = v.clamp(0.0, 1.0);
        if v >= 1.0 {
            // exakt wie vorher: keine Verschiebung/Skalierung, Deckkraft-Effekt wieder entfernen
            self.visual.SetTransform2(&windows_numerics::Matrix3x2::identity())?;
            if self.effect.take().is_some() {
                self.visual.SetEffect(None)?;
            }
        } else {
            self.visual.SetTransform2(&window_fx_matrix(self.width as f32, self.height as f32, v))?;
            let e = match &self.effect {
                Some(e) => e.clone(),
                None => {
                    let e = self.dcomp.CreateEffectGroup()?;
                    self.visual.SetEffect(&e)?;
                    self.effect = Some(e.clone());
                    e
                }
            };
            e.SetOpacity2(v)?;
        }
        self.dcomp.Commit()
    }

    unsafe fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        let (width, height) = (width.max(1), height.max(1));
        if width == self.width && height == self.height {
            return Ok(());
        }
        self.dc.SetTarget(None);
        self.swapchain.ResizeBuffers(
            0,
            width,
            height,
            DXGI_FORMAT_UNKNOWN,
            DXGI_SWAP_CHAIN_FLAG(0),
        )?;
        self.width = width;
        self.height = height;
        self.bind_target()
    }
}

// ---------------------------------------------------------------------------
// App-Zustand
// ---------------------------------------------------------------------------

struct Anim {
    from: f32,
    to: f32,
    start: Instant,
    dur: f32,
}

impl Anim {
    fn value(&self) -> (f32, bool) {
        let t = (self.start.elapsed().as_secs_f32() / self.dur).min(1.0);
        (self.mix(self.from, self.to), t >= 1.0)
    }

    /// Zwischenwert zweier Größen im gleichen Verlauf wie die Drehung
    fn mix(&self, from: f32, to: f32) -> f32 {
        let t = (self.start.elapsed().as_secs_f32() / self.dur).min(1.0);
        // easeInOutCubic
        let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
        from + (to - from) * e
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
    seg: [anim::Spring; ui::MENU_N],
    tip: anim::Spring,
    page: anim::Spring,
    pulse: anim::Spring,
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
            seg: [z; ui::MENU_N],
            tip: z,
            page: anim::Spring::new(1.0),
            pulse: z,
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
            seg: self.seg.map(|s| s.v),
            tip: self.tip.v,
            page: self.page.v,
            pulse: self.pulse.v,
        }
    }
}

/// Einrichtungshilfe: (Netzwerk privat?, Name des öffentlichen Netzes, Firewall-Freigabe da?)
type SetupCheck = std::sync::Arc<std::sync::Mutex<(Option<bool>, String, Option<bool>)>>;

pub struct App {
    hwnd: HWND,
    gfx: Gfx,
    scale: f32,
    /// Breite des Handy-Körpers im Hochformat, in Pixeln.
    phone_w: f32,
    landscape: bool,
    /// Lage des Geräts samt laufender Dreh-Animation
    dreh: drehung::Drehung,
    /// Seite, auf die sich das Gerät quer dreht (−90 = links herum, 90 = rechts herum)
    turn: f32,
    /// Lage, die das Gerät selbst meldet (nur Android), im Bild erkannt (iPhone, iPad) oder von Hand gewählt, in Vierteldrehungen im Uhrzeigersinn
    lage: Option<i8>,
    /// Bild vor dem letzten Formatwechsel: wird beim Drehen weich überblendet
    vorbild: Option<Vorbild>,
    /// Drehrichtung aus dem Bild (iPhone und iPad), kleine Bilder dafür und Uhr
    erkenner: drehbild::Erkenner,
    verkleinerer: verkleinern::Verkleinerer,
    erkenner_uhr: Instant,
    /// zuletzt gesehene Bildgröße (für das Log)
    last_size: (u32, u32),
    /// Foto-/Video-Modus von iOS: sichtbarer Ausschnitt ohne schwarze Ränder
    crop: Option<[f32; 4]>,
    /// offenes Einstellungsmenü
    menu: Option<ui::MenuState>,
    /// Netz-Statistik: Ankunftszeit des letzten Videopakets (ns) und größte Lücke (ms)
    net_last: u64,
    /// Zeitpunkt der Verbindungsanfrage (für „erstes Bild nach … ms“)
    connect_at: Option<Instant>,
    net_gap: f32,
    /// empfangene Bilder und Bytes seit der letzten Zeile „Bildrate“ im Protokoll
    net_frames: u32,
    net_bytes: u64,
    /// wann jedes Bild gezeigt wird (gleicht WLAN-Schwankungen aus)
    takt: airplay::takt::Takt,
    crop_at: Option<Instant>,
    /// iOS zeigt ein Foto/Video formatfüllend (Haltung unbekannt)
    media_mode: bool,
    /// im Foto-Modus von Hand gedreht: nicht automatisch zurückdrehen
    manual_rot: bool,
    /// Knopf unter der Maus und seit wann (für den Hinweistext)
    tip: Option<(Button, Instant)>,
    /// zuletzt gezeigter Hinweis (bleibt beim Ausblenden stehen)
    tip_btn: Option<Button>,
    /// Knopf, auf dem die Maustaste gerade gedrückt ist
    pressed: Option<Button>,
    /// letzter Zustand des Menüs, damit es beim Schließen weich ausblenden kann
    menu_ghost: Option<ui::MenuState>,
    menu_was_open: bool,
    fx: FxSprings,
    /// Startzeit (Takt der Wellen auf dem Warte-Bildschirm)
    started: Instant,
    /// noch nie ein iPhone/iPad verbunden und schon eine Weile gewartet: Tipp anzeigen
    first_hint: bool,
    /// Windows erlaubt Animationen (Einstellungen → Bedienungshilfen)
    animate: bool,
    /// in dieser Verbindung kam schon Ton ohne Bild
    audio_session: bool,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    /// Kopie fürs Rand-Erkennen läuft noch auf der Grafikkarte (Ergebnis beim nächsten Mal abholen)
    crop_pending: bool,
    /// Statistik fürs Log: Bilder und größte Lücke
    stat_start: Instant,
    stat_frames: u32,
    stat_gap: f32,
    stat_last: Option<Instant>,
    /// zuletzt von `resize_window_centered` gesetzte Fenstergröße
    own_size: (i32, i32),
    /// Handygröße beim Drehen (begrenzt auf den Bildschirm, danach wieder wie gewünscht)
    rot_size: anim::DrehGroesse,
    paused: bool,
    fullscreen: bool,
    saved_rect: RECT,
    /// Handybreite vor dem Vollbild
    saved_pw: f32,
    collapsed: bool,
    volume: f32,
    muted: bool,
    hover: bool,
    mouse: (f32, f32),
    bar_alpha: f32,
    last_frame: Instant,
    running: bool,
    // ---- Verbindung ----
    settings: Settings,
    shape: Shape,
    /// (Generation, Ereignis): Ereignisse eines alten, beendeten Dienstes werden ignoriert
    events: Receiver<(u32, airplay::Event)>,
    event_tx: std::sync::mpsc::Sender<(u32, airplay::Event)>,
    generation: u32,
    wake: HANDLE,
    /// genauer Wecker für die gleichmäßige Bildausgabe
    timer: HANDLE,
    /// letzter Ton vom iPhone (QPC-ns)
    audio_at: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Bilder, die auf ihren Anzeigezeitpunkt warten: (Aufnahme-ns, Ankunft-ns, Daten)
    vq: VecDeque<(u64, u64, Vec<u8>)>,
    bridge: Option<airplay::Bridge>,
    /// wartet auf Android-Handys per USB (nur wenn adb + scrcpy-Server mitgeliefert sind)
    android: Option<android::Watcher>,
    /// gerade wird ein Android-Handy gespiegelt
    android_on: bool,
    /// wie `android_on`, für die Ton-Threads: Es spielt immer nur der Ton des gezeigten Handys
    android_live: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// ein iPhone hat sich verbunden, während Android gespiegelt wird
    iphone_waiting: bool,
    /// `lost` meint ein Android-Handy (verbindet sich von selbst wieder)
    lost_android: bool,
    /// Hinweis für den Warte-Bildschirm (z. B. USB-Debugging bestätigen)
    notice: Option<String>,
    /// Android kabellos koppeln: QR-Code, solange gekoppelt wird
    pair_qr: Option<(usize, Vec<bool>)>,
    /// Ergebnis des Koppelns (wird ein paar Sekunden gezeigt)
    /// kurzer Hinweis (Titel, Text), wird 10 s auf dem Warte-Bildschirm gezeigt
    pair_note: Option<(ui::WaitIcon, String, String, Instant)>,
    restart_at: Option<Instant>,
    /// Neustarts des AirPlay-Dienstes nach Abstürzen (wachsende Wartezeit)
    restarts: airplay::Restarts,
    player: audio::Player,
    decoder: Option<decoder::Decoder>,
    /// der Decoder hat schon Daten bekommen
    decoder_used: bool,
    /// hängenden Decoder erkennen und neu anlegen
    dec_recovery: decoder::Recovery,
    /// Pakete ohne ein einziges Bild
    silence: decoder::Silence,
    video: Option<Video>,
    pin: Option<(String, Instant)>,
    client_name: Option<String>,
    connected: bool,
    problem: Option<String>,
    /// Name, unter dem der Dienst sich zuletzt gemeldet hat (leer = noch nie)
    shown_name: String,
    /// nächstes Zeichen nicht ins Namensfeld übernehmen
    skip_char: bool,
    /// erste Hälfte eines Zeichens, das Windows in zwei Teilen schickt (Emoji)
    half_char: Option<u16>,
    dirty: bool,
    /// sucht im Hintergrund nach Updates und installiert sie auf Wunsch
    update: update::Updater,
    /// Netzwerk steht auf „Öffentlich“ (wird vom Hintergrund-Thread gesetzt)
    public_net: netz::Shared,
    /// das iPhone sendet H.265
    stream_h265: bool,
    /// Grafikkarte kann die Farbtabelle nicht anwenden: Bild unverändert zeigen
    color_failed: bool,
    /// Bildgröße laut Videostrom (für den H.265-Decoder)
    stream_size: (u32, u32),
    /// H.265 ließ sich auf diesem PC nicht abspielen: bis zum Neustart nur noch H.264 anbieten
    hevc_broken: bool,
    /// der laufende AirPlay-Dienst bietet H.265 an
    bridge_h265: bool,
    /// das iPhone hat in dieser Sitzung H.265 verlangt: ab jetzt immer anbieten
    want_h265: bool,
    /// das iPhone verlangt H.265, das lässt sich hier aber nicht abspielen (Hinweis auf dem Warte-Bildschirm)
    need_hevc: bool,
    /// USB-Kabel ein-/ausgesteckt: prüfen, ob der Dienst mit/ohne H.265 neu starten muss
    h265_check: bool,
    /// Decoder ließ sich für diesen Videostrom nicht anlegen (nicht bei jedem Bild neu versuchen)
    decoder_failed: bool,
    /// Standby/Bildschirmschoner gerade gesperrt
    awake: bool,
    // ---- Mini-Modus ----
    mini: bool,
    /// Fensterrechteck vor dem Mini-Modus (Mitte wird beim Zurückkehren wieder benutzt)
    mini_saved: (RECT, f32),
    /// kurze Seite des Bildschirms im Mini-Fenster (Pixel)
    mini_w: f32,
    // ---- Präsentationsmodus ----
    present: bool,
    /// Fensterrechteck und Gehäusehöhe vor dem Präsentationsmodus (für die Rückkehr)
    present_saved: (RECT, f32),
    /// Handybreite im Präsentationsmodus (gleitet weich bei anderem Modell)
    present_pw: anim::Spring,
    /// Einschaltzeit für den kurzen Hinweis „Esc zum Beenden“
    present_hint: Option<Instant>,
    /// letzte Mausbewegung (Mauszeiger nach 2 s Stillstand ausblenden)
    present_mouse_at: Instant,
    /// Hintergrund ließ sich für diese Größe/diesen Stil nicht vorbereiten (Breite, Höhe, Stil):
    /// nicht bei jedem Bild erneut versuchen, bei neuer Größe/neuem Stil oder neuer Grafik aber schon
    present_bg_failed: Option<(u32, u32, u8)>,
    /// Monitor/DPI änderte sich, während das Fenster minimiert war: beim Wiederherstellen neu einpassen
    present_refit: bool,
    /// Zeichnen schlug so oft in Folge fehl
    render_fails: u32,
    /// letzter Versuch, die Grafik neu aufzubauen
    rebuilt_at: Option<Instant>,
    // ---- Leistungsanzeige (Strg + I) ----
    /// zählt dekodierte Bilder und Lücken für die Anzeige
    perf: leistung::Meter,
    /// angezeigter Text (None = Anzeige gerade nicht sichtbar); nur bei geänderten Werten neu erzeugt
    perf_text: Option<String>,
    /// zuletzt angezeigte Messwerte
    perf_values: leistung::Werte,
    /// kurze Rückmeldung beim Umschalten (Text, bis wann), unten im Bild wie der Verbindungs-Hinweis
    toast: Option<(String, Instant)>,
    // ---- Minimier-Animation ----
    /// laufende Animation (Ziel 0 = ausblenden und dann minimieren, 1 = nach dem Wiederherstellen einblenden)
    min_anim: Option<Anim>,
    /// aktuelle Sichtbarkeit des Fensters (1 = normal)
    min_v: f32,
    /// Fenster ist ausgeblendet minimiert: beim Wiederherstellen einblenden
    min_hidden: bool,
    /// minimiert mit unsichtbarem Inhalt: ab hier wieder sichtbar machen (Taskleisten-Vorschau, Alt + Tab)
    min_reset_at: Option<Instant>,
    // ---- Verbindung unterbrochen / wiederhergestellt ----
    /// das iPhone meldet sich gerade nicht (WLAN kurz weg?)
    stalled: bool,
    /// Verbindung ging unerwartet verloren: (Gerätename, seit wann)
    lost: Option<(String, Instant)>,
    /// kurzer Hinweis unten im Bild: (Text, bis wann; None = bis auf Weiteres)
    banner: Option<(String, Option<Instant>)>,
    /// iPhone/iPad am USB-Kabel (wird vom Netz-Thread gesetzt)
    usb: std::sync::Arc<airplay::cable::Shared>,
    usb_logged: airplay::cable::Cable,
    /// Weg der laufenden bzw. letzten AirPlay-Verbindung
    link: Option<airplay::Link>,
    /// Einrichtungshilfe: Prüfergebnisse aus dem Hintergrund (Netz privat, Name, Firewall)
    setup_check: SetupCheck,
    /// zuletzt gesehener Netzwerk-Status (Einrichtungshilfe prüft bei einer Änderung neu)
    setup_net_seen: Option<String>,
}

/// Letztes Bild vor einem Formatwechsel (siehe `App::vorbild`)
pub struct Vorbild {
    pub bitmap: ID2D1Bitmap1,
    pub width: u32,
    pub height: u32,
    pub crop: Option<[f32; 4]>,
    /// Lage, in der es zu sehen war
    pub landscape: bool,
    pub turn: f32,
    seit: Instant,
}

struct Video {
    /// das, was gezeichnet wird (mit angepassten Farben, sonst dasselbe wie `raw`)
    bitmap: ID2D1Bitmap1,
    /// Bild vom Decoder, Farben unverändert
    raw: ID2D1Bitmap1,
    /// Farben sind Display P3 statt sRGB
    p3: bool,
    texture: ID3D11Texture2D,
    width: u32,
    height: u32,
}

/// Sprache festlegen: Einstellung, sonst die Sprache aus dem Setup (sprache.txt neben der exe),
/// sonst die Windows-Sprache. Deutsch für deutschsprachiges Windows, sonst Englisch.
fn apply_language(settings: &Settings) {
    let en = match settings.lang {
        1 => false,
        2 => true,
        _ => {
            let from_setup = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("sprache.txt")))
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|t| t.trim().to_lowercase());
            match from_setup.as_deref() {
                Some("de") => false,
                Some("en") => true,
                // LANG_GERMAN = 0x07 (Deutschland, Österreich, Schweiz, …)
                _ => (unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff) != 0x07,
            }
        }
    };
    airplay::lang::set_english(en);
}

impl App {
    unsafe fn new(hwnd: HWND) -> Result<Self> {
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let settings = Settings::load();
        apply_language(&settings);
        settings.log("Start");
        let gfx = match Gfx::new(hwnd, 400, 800, false) {
            Ok(g) => g,
            Err(e) => {
                settings.log(&format!("Keine nutzbare Grafikkarte ({e}), zeichne ohne sie"));
                Gfx::new(hwnd, 400, 800, true)?
            }
        };
        {
            // Bildwiederholrate des Hauptmonitors (wichtig für gleichmäßiges Scrollen)
            let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
            if EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
                settings.log(&format!("Monitor: {}x{} mit {} Hz", dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency));
            }
        }
        let (event_tx, events) = channel();
        let wake = CreateEventW(None, false, false, None)?;
        let timer = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
            .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))?;
        let player = audio::Player::start();
        let settings_volume = settings.volume;
        // zuletzt verbundenes iPhone: Rahmen gleich beim Start passend zeichnen
        let start_shape = settings.last_model.clone().map(|id| model_shape(&id, &settings, Shape::DEFAULT.aspect)).unwrap_or(Shape::DEFAULT);
        player.set_volume(settings.volume);
        let updater = {
            let dir = settings.dir.clone();
            let wake = wake.0 as isize;
            update::Updater::start(
                settings.updates,
                move |m| log_line(&dir, m),
                move || {
                    let _ = SetEvent(HANDLE(wake as *mut core::ffi::c_void));
                },
            )
        };
        Ok(Self {
            hwnd,
            gfx,
            scale,
            phone_w: 300.0 * scale,
            landscape: false,
            dreh: Default::default(),
            turn: settings.turn,
            lage: None,
            vorbild: None,
            erkenner: Default::default(),
            verkleinerer: Default::default(),
            erkenner_uhr: Instant::now(),
            last_size: (0, 0),
            crop: None,
            menu: None,
            net_last: 0,
            connect_at: None,
            net_gap: 0.0,
            net_frames: 0,
            net_bytes: 0,
            takt: Default::default(),
            crop_at: None,
            media_mode: false,
            manual_rot: false,
            tip: None,
            tip_btn: None,
            pressed: None,
            menu_ghost: None,
            menu_was_open: false,
            fx: FxSprings::new(),
            started: Instant::now(),
            first_hint: false,
            animate: window_animations(),
            audio_session: false,
            staging: None,
            crop_pending: false,
            stat_start: Instant::now(),
            stat_frames: 0,
            stat_gap: 0.0,
            stat_last: None,
            own_size: (0, 0),
            rot_size: Default::default(),
            paused: false,
            fullscreen: false,
            saved_rect: RECT::default(),
            saved_pw: 0.0,
            collapsed: false,
            volume: settings_volume,
            muted: false,
            hover: false,
            mouse: (-1.0, -1.0),
            bar_alpha: 1.0,
            last_frame: Instant::now(),
            running: true,
            settings,
            shape: start_shape,
            events,
            event_tx,
            generation: 0,
            wake,
            timer,
            audio_at: Default::default(),
            vq: VecDeque::new(),
            bridge: None,
            android: None,
            android_on: false,
            android_live: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            iphone_waiting: false,
            lost_android: false,
            notice: None,
            pair_qr: None,
            pair_note: None,
            restart_at: None,
            restarts: Default::default(),
            player,
            decoder: None,
            decoder_used: false,
            dec_recovery: Default::default(),
            silence: Default::default(),
            video: None,
            pin: None,
            client_name: None,
            connected: false,
            problem: None,
            shown_name: String::new(),
            half_char: None,
            skip_char: false,
            dirty: true,
            update: updater,
            public_net: std::sync::Arc::new(std::sync::Mutex::new(None)),
            stream_h265: false,
            color_failed: false,
            stream_size: (0, 0),
            hevc_broken: false,
            bridge_h265: false,
            want_h265: false,
            need_hevc: false,
            h265_check: false,
            decoder_failed: false,
            awake: false,
            mini: false,
            mini_saved: (RECT::default(), 0.0),
            mini_w: 0.0,
            present: false,
            present_saved: (RECT::default(), 0.0),
            present_pw: anim::Spring::new(0.0),
            present_hint: None,
            present_mouse_at: Instant::now(),
            present_bg_failed: None,
            present_refit: false,
            render_fails: 0,
            rebuilt_at: None,
            perf: leistung::Meter::default(),
            perf_text: None,
            perf_values: leistung::Werte::default(),
            toast: None,
            min_anim: None,
            min_v: 1.0,
            min_hidden: false,
            min_reset_at: None,
            stalled: false,
            lost: None,
            banner: None,
            usb: Default::default(),
            usb_logged: Default::default(),
            link: None,
            setup_check: Default::default(),
            setup_net_seen: None,
        })
    }

    fn layout(&self) -> Layout {
        let (w, h) = (self.gfx.width as f32, self.gfx.height as f32);
        let mut l = Layout::new(w, h, self.scale, self.phone_w, self.shape, self.landscape, self.fullscreen, self.collapsed);
        l.menu = self.menu.is_some();
        l.menu_page = self.menu.as_ref().or(self.menu_ghost.as_ref()).map(|m| m.page).unwrap_or(0);
        l.menu_step = self.menu.as_ref().or(self.menu_ghost.as_ref()).map(|m| m.step).unwrap_or(0);
        l.update = self.video.is_none() && self.update.text().is_some();
        l.pair = self.pair_qr.is_some();
        if self.mini {
            l.set_mini();
        } else if self.present {
            l.set_present();
        }
        if self.dreh.laeuft() {
            l.set_drehung(self.dreh.grad(), self.dreh.zoom());
        }
        l
    }

    /// Fenstergröße für ein Format (ohne Animation).
    fn window_size_for(&self, landscape: bool) -> (i32, i32) {
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let wh = unsafe {
            let ok = GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool();
            if ok { (mi.rcWork.bottom - mi.rcWork.top) as f32 } else { f32::MAX }
        };
        self.window_size_on(landscape, wh)
    }

    /// Fenstergröße auf einem Monitor mit der Arbeitsflächen-Höhe `wh`
    fn window_size_on(&self, landscape: bool, wh: f32) -> (i32, i32) {
        let (w, h) = Layout::window_size_on(self.scale, self.phone_w, self.shape.ratio(), landscape, wh);
        (w.round() as i32, h.round() as i32)
    }

    /// Fenstergröße zurücksetzen: Handy ca. 75 % der Bildschirmhöhe, Handy mittig auf dem aktuellen Monitor
    unsafe fn reset_size(&mut self) -> Result<()> {
        self.stop_rotation();
        if self.mini {
            self.exit_mini()?;
        }
        if self.present {
            self.exit_present()?;
        }
        if self.fullscreen {
            self.toggle_fullscreen()?;
        }
        let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let (ww, wh) = ((work.right - work.left) as f32, (work.bottom - work.top) as f32);
        self.phone_w = if self.landscape { (ww * 0.7).min(wh * 0.75 * self.shape.ratio()) / self.shape.ratio() } else { (wh * 0.75) / self.shape.ratio() };
        let (w, h) = self.window_size_for(self.landscape);
        let (x, y) = Layout::centered_pos(self.scale, (work.left, work.top, work.right, work.bottom), w, h);
        SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
        self.apply_pending_resize()?;
        self.save_window();
        self.settings.log("Fenstergröße zurückgesetzt");
        self.dirty = true;
        Ok(())
    }

    /// An Bildschirm anpassen: Handy so groß wie möglich, bis knapp über die Taskleiste, genau mittig auf dem aktuellen Monitor
    unsafe fn fit_screen(&mut self) -> Result<()> {
        self.stop_rotation();
        if self.mini {
            self.exit_mini()?;
        }
        if self.present {
            self.exit_present()?;
        }
        if self.fullscreen {
            self.toggle_fullscreen()?;
        }
        let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let (ww, wh) = ((work.right - work.left) as f32, (work.bottom - work.top) as f32);
        // Handy genau in die Mitte der Arbeitsfläche (ohne Taskleiste), die Leiste rechts daneben
        self.phone_w = Layout::fit_phone_w(self.scale, ww, wh, self.shape.ratio(), self.landscape);
        let (w, h) = self.window_size_for(self.landscape);
        let w = w.min(work.right - work.left);
        let (x, y) = Layout::centered_pos(self.scale, (work.left, work.top, work.right, work.bottom), w, h);
        SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
        self.apply_pending_resize()?;
        self.save_window();
        self.settings.log("An Bildschirm angepasst");
        self.dirty = true;
        Ok(())
    }

    unsafe fn place_initial(&mut self) -> Result<()> {
        // Handyhöhe ca. 75 % der Arbeitsfläche.
        let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let work_h = (work.bottom - work.top) as f32;
        self.phone_w = (work_h * 0.75) / self.shape.ratio();
        let (mut w, mut h) = self.window_size_for(false);
        let mut x = work.left + ((work.right - work.left) - w) / 2;
        let mut y = work.top + ((work.bottom - work.top) - h) / 2;
        // Zuletzt benutzte Position/Größe, falls sie noch auf einem Monitor liegt
        if let Some((sx, sy, pw)) = self.settings.window {
            let phone_w = pw.clamp(120.0, 2000.0);
            let old = self.phone_w;
            self.phone_w = phone_w;
            let (nw, mut nh) = self.window_size_for(false);
            let center = POINT { x: sx + nw / 2, y: sy + nh / 2 };
            let m = MonitorFromPoint(center, MONITOR_DEFAULTTONULL);
            if !m.is_invalid() {
                (x, y, w, h) = (sx, sy, nw, nh);
                // Monitor inzwischen kleiner (andere Auflösung)? Dann passend verkleinern.
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                if GetMonitorInfoW(m, &mut mi).as_bool() {
                    let wh = (mi.rcWork.bottom - mi.rcWork.top) as f32;
                    nh = self.window_size_on(false, wh).1;
                    (x, y, w, h) = (sx, center.y - nh / 2, nw, nh);
                    if nh as f32 > wh {
                        self.phone_w *= wh * 0.9 / nh as f32;
                        let (fw, fh) = self.window_size_for(false);
                        (w, h) = (fw, fh);
                        x = center.x - fw / 2;
                        y = mi.rcWork.top + ((mi.rcWork.bottom - mi.rcWork.top) - fh) / 2;
                    }
                }
            } else {
                self.phone_w = old;
            }
        }
        SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
        self.apply_pending_resize()?;
        Ok(())
    }

    unsafe fn apply_pending_resize(&mut self) -> Result<()> {
        let mut rc = RECT::default();
        GetClientRect(self.hwnd, &mut rc)?;
        self.gfx.resize((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32)?;
        LAYOUT.with(|l| l.set(Some(self.layout())));
        Ok(())
    }

    /// Grafik nach Treiber-Neustart, Standby o. Ä. neu aufbauen
    unsafe fn recover_graphics(&mut self) {
        // klappt es nicht (Treiber noch nicht wieder da), nicht bei jedem Bild erneut versuchen
        if self.rebuilt_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.rebuilt_at = Some(Instant::now());
        self.render_fails = 0;
        self.settings.log("Grafik wird neu aufgebaut");
        self.gfx._target = None; // Fenster für die neue Darstellung freigeben
        let (w, h) = (self.gfx.width, self.gfx.height);
        match Gfx::new(self.hwnd, w, h, self.gfx.software) {
            Ok(g) => {
                self.gfx = g;
                self.vorbild = None;
                self.verkleinerer = Default::default();
                self.erkenner.leeren();
                self.color_failed = false;
                // vorbereitetes Ausblenden gehört zum alten Gerät; hatte die Fensterprozedur schon ausgeblendet,
                // gilt das Fenster als unsichtbar (wird gleich wieder eingeblendet)
                RESTORE_FADE.with(|c| c.borrow_mut().take());
                if RESTORE_HIDDEN.with(|c| c.borrow_mut().take()).is_some() {
                    self.min_v = 0.0;
                    self.min_anim = None;
                    self.min_hidden = true;
                }
                // Minimier-Animation: neues Visual gleich auf den aktuellen Stand, damit nichts aufblitzt
                if self.min_v < 1.0 {
                    if let Err(e) = self.gfx.set_window_fx(self.min_v) {
                        self.settings.log(&format!("Minimier-Animation: {e}"));
                    }
                } else if self.min_hidden && IsIconic(self.hwnd).as_bool() {
                    self.arm_restore_fade();
                }
                // Präsentations-Hintergrund hing am alten Gerät: neu berechnen
                ui::release_present_bg();
                self.present_bg_failed = None;
                self.decoder = None;
                self.video = None;
                self.staging = None;
                self.crop_pending = false;
                self.dirty = true;
                // Ohne Schlüsselbild kann der neue Decoder nicht weitermachen: Verbindung neu aufbauen
                if self.android_on {
                    self.vq.clear();
                    if let Some(a) = &self.android {
                        a.refresh();
                    }
                } else if self.connected {
                    self.bridge = None;
                    self.on_disconnected();
                    self.start_bridge();
                }
            }
            Err(e) => self.settings.log(&format!("Grafik-Neuaufbau fehlgeschlagen: {e}")),
        }
    }

    /// Ein Durchlauf der Hauptschleife
    unsafe fn step(&mut self) -> Result<()> {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                self.running = false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if !self.running {
            return Ok(());
        }
        self.adopt_restore_hide();
        let inputs: Vec<Input> = INPUTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
        // Ein Fehler bei einer Eingabe darf die übrigen nicht verschlucken (z. B. „Schließen“)
        let mut failed = None;
        for i in inputs {
            if let Err(e) = self.handle(i) {
                failed.get_or_insert(e);
            }
            self.dirty = true;
        }
        // Fenster geschlossen / Beenden: sofort raus, nicht erst zeichnen und warten
        if !self.running {
            return Ok(());
        }
        if let Some(e) = failed {
            return Err(e);
        }
        let new_frame = self.process_events()?;
        self.housekeeping();
        // Während gespiegelt wird: kein Standby, kein Bildschirmschoner
        let want_awake = self.video.is_some();
        if want_awake != self.awake {
            self.awake = want_awake;
            let flags = if want_awake { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
            SetThreadExecutionState(flags);
        }
        if self.update.done() {
            self.running = false;
            return Ok(());
        }
        // Nach dem Trennen wieder hochkant
        if !self.connected && self.video.is_none() && self.landscape {
            self.rotate_to(false)?;
        }
        if let Some(t) = self.restart_at {
            if Instant::now() >= t {
                self.restart_at = None;
                self.start_bridge();
            }
        }

        if IsIconic(self.hwnd).as_bool() {
            // Minimiert (auch mitten in der Minimier-Animation, z. B. per Win + D): beim
            // Wiederherstellen weich einblenden statt die Animation fortzusetzen
            if self.min_anim.take().is_some() || self.min_v < 1.0 {
                self.min_hidden = true;
            }
            let mut timeout = INFINITE;
            if self.min_v < 1.0 {
                // Inhalt ist noch unsichtbar: sobald Windows' eigene Minimier-Animation vorbei ist, wieder normal
                // zeigen, sonst sind Taskleisten-Vorschau und Alt + Tab leer. Beim Wiederherstellen blendet
                // `hide_for_restore` rechtzeitig aus, danach wird weich eingeblendet.
                let now = Instant::now();
                let at = *self.min_reset_at.get_or_insert(now + Duration::from_millis(MIN_RESET_MS));
                if now >= at {
                    self.min_reset_at = None;
                    self.set_min_v(1.0);
                    self.arm_restore_fade();
                } else {
                    timeout = ((at - now).as_millis() as u32).saturating_add(1);
                }
            }
            // geplanter Neustart des AirPlay-Dienstes (Absturz/Hänger) auch minimiert rechtzeitig ausführen
            if let Some(t) = self.restart_at {
                timeout = timeout.min((t.saturating_duration_since(Instant::now()).as_millis() as u32).saturating_add(1));
            }
            // Minimiert: nichts zeichnen, nur auf Nachrichten/Videodaten warten.
            self.wait(timeout);
            return Ok(());
        }

        // Monitor/DPI hatte sich im minimierten Zustand geändert: Vollbild/Präsentation jetzt neu einpassen
        if self.present_refit {
            self.present_refit = false;
            if self.present || self.fullscreen {
                self.present_fit()?;
            }
        }

        let busy = self.update()?;
        if busy || self.dirty || new_frame {
            self.render(new_frame)?;
            self.dirty = false;
        }
        if !busy {
            // Nichts animiert: schlafen bis Eingabe oder neues Bild vom iPhone.
            let timeout = if self.restart_at.is_some() {
                250
            } else if self.pin.is_some() || self.pair_note.is_some() || self.banner.is_some() || (self.connected && self.video.is_none()) {
                1000 // Warte-Bildschirm regelmäßig auffrischen (PIN, „nur Ton“)
            } else if !self.first_hint && self.settings.last_model.is_none() {
                FIRST_HINT.saturating_sub(self.started.elapsed()).as_millis() as u32 + 1
            } else {
                INFINITE
            };
            // Präsentationsmodus: rechtzeitig aufwachen, um den Mauszeiger auszublenden
            let timeout = match self.present_cursor_wait() {
                Some(ms) => timeout.min(ms.max(50)),
                None => timeout,
            };
            // Leistungsanzeige auffrischen, Rückmeldung rechtzeitig ausblenden
            let timeout = match self.perf_wait() {
                Some(ms) => timeout.min(ms),
                None => timeout,
            };
            self.wait(timeout);
        }
        Ok(())
    }

    unsafe fn run(&mut self) -> Result<()> {
        let mut errors: Vec<Instant> = vec![];
        while self.running {
            if let Err(e) = self.step() {
                // Fehler nicht die ganze App beenden lassen: protokollieren und weitermachen
                self.settings.log(&format!("Fehler: {e}"));
                self.dirty = true; // gleich noch einmal zeichnen, statt mit altem Bild zu schlafen
                let code = e.code();
                let lost = code == DXGI_ERROR_DEVICE_REMOVED || code == DXGI_ERROR_DEVICE_RESET || code == D2DERR_RECREATE_TARGET;
                // auch andere Grafikfehler dürfen kein eingefrorenes Fenster hinterlassen
                let stuck = self.render_fails >= RENDER_FAILS && self.rebuilt_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10));
                if lost || stuck {
                    self.recover_graphics();
                }
                errors.retain(|t| t.elapsed() < Duration::from_secs(5));
                errors.push(Instant::now());
                if errors.len() > 20 {
                    // Fehler-Schleife: kurz durchatmen statt die CPU zu belasten
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
        self.save_window();
        self.tray(false);
        Ok(())
    }

    /// Kleinkram je Durchlauf: Hinweise ablaufen lassen, USB-Wechsel protokollieren, Prüfergebnisse übernehmen
    fn housekeeping(&mut self) {
        if let Some(a) = &self.android {
            // Spiegelt ein iPhone, wartet Android; danach kommt es von selbst dran
            a.hold(self.connected && !self.android_on);
            let paused = a.paused();
            if let Some(m) = self.menu.as_mut().filter(|m| m.android_paused != paused) {
                m.android_paused = paused;
                self.dirty = true;
            }
        }
        if self.banner.as_ref().is_some_and(|(_, until)| until.is_some_and(|t| Instant::now() >= t)) {
            self.banner = None;
            self.dirty = true;
        }
        if self.lost.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(if self.lost_android { 60 } else { 600 })) {
            self.lost = None;
            self.dirty = true;
        }
        // Neuling, und nach einer Weile ist noch nichts verbunden: Tipp auf dem Warte-Bildschirm
        if !self.first_hint && self.settings.last_model.is_none() && self.started.elapsed() >= FIRST_HINT {
            self.first_hint = true;
            self.dirty = true;
        }
        let cable = kabel::switch();
        if let Some(m) = self.menu.as_mut().filter(|m| m.cable != cable) {
            m.cable = cable;
            self.dirty = true;
        }
        if let Some(note) = kabel::take_note() {
            self.settings.log(&format!("Kabel ohne Hotspot: {note}"));
            if let Some(m) = self.menu.as_mut() {
                m.note = note.into();
                self.dirty = true;
            }
        }
        let usb = self.usb.get();
        if usb != self.usb_logged {
            self.usb_logged = usb;
            self.settings.log(usb.log_text());
            self.h265_check = true;
            if usb != Cable::Ready {
                self.need_hevc = false;
            }
            self.dirty = true;
        }
        // Per USB-Kabel schickt das iPhone (ab iOS 27) nur H.265: Dienst passend neu starten,
        // aber nie mitten in einer Verbindung (dann beim nächsten Durchlauf nach dem Trennen)
        if self.h265_check && !self.connected && !self.android_on && self.bridge.is_some() && self.restart_at.is_none() {
            self.h265_check = false;
            let want = self.offer_h265();
            if want != self.bridge_h265 {
                self.settings.log(if want { "AirPlay-Dienst startet mit H.265 neu (USB-Kabel)" } else { "AirPlay-Dienst startet ohne H.265 neu" });
                self.bridge = None;
                self.start_bridge();
            }
        }
        if self.menu.as_ref().is_some_and(|m| m.page == 2) {
            // Netzwerk in Windows umgestellt (der Netz-Thread meldet das): gleich neu prüfen
            let net = self.public_net.lock().ok().and_then(|n| n.clone());
            if net != self.setup_net_seen {
                self.setup_net_seen = net;
                self.start_setup_check();
            }
        }
        if let Some(m) = self.menu.as_mut().filter(|m| m.page == 2) {
            if let Ok(c) = self.setup_check.lock() {
                if (m.net_ok, &m.net_name, m.fw_ok) != (c.0, &c.1, c.2) {
                    m.net_ok = c.0;
                    m.net_name = c.1.clone();
                    m.fw_ok = c.2;
                    self.dirty = true;
                }
            }
        }
    }

    /// Fensterposition und Handygröße für den nächsten Start merken (immer hochkant gespeichert)
    unsafe fn save_window(&mut self) {
        // Bei Vollbild/Präsentation/minimiert bleibt die letzte normale Position gespeichert
        let mut rc = RECT::default();
        if self.mini {
            self.save_mini();
        } else if !self.fullscreen && !self.present && !IsIconic(self.hwnd).as_bool() && GetWindowRect(self.hwnd, &mut rc).is_ok() {
            // auf Hochformat umrechnen, Mittelpunkt bleibt
            let (w, h) = self.window_size_for(false);
            let cx = (rc.left + rc.right) / 2;
            let cy = (rc.top + rc.bottom) / 2;
            self.settings.window = Some((cx - w / 2, cy - h / 2, self.phone_w));
        }
        self.settings.volume = self.volume;
        self.settings.save();
    }

    /// Tray-Symbol hinzufügen oder entfernen
    unsafe fn tray(&self, add: bool) {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: app_icon(GetSystemMetrics(SM_CXSMICON).max(16)),
            ..Default::default()
        };
        let tip: Vec<u16> = "SynqX".encode_utf16().collect();
        nid.szTip[..tip.len()].copy_from_slice(&tip);
        let _ = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &nid);
    }

    /// Fenster aus dem Tray wieder anzeigen
    unsafe fn show_from_tray(&mut self) {
        let _ = ShowWindow(self.hwnd, if IsIconic(self.hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
        let _ = SetForegroundWindow(self.hwnd);
        self.dirty = true;
    }

    /// Animationen fortschreiben. Gibt zurück, ob noch etwas läuft.
    unsafe fn update(&mut self) -> Result<bool> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let mut busy = false;
        // Hinweistext einblenden (nach 0,5 s)
        if self.tip.is_some_and(|(_, t)| t.elapsed().as_secs_f32() < 0.7) {
            busy = true;
        }

        if self.dreh.laeuft() {
            if self.dreh.schritt(dt) {
                self.vorbild = None;
                if !self.fullscreen && !self.mini && !self.present {
                    // Endgröße des Fensters setzen, Mittelpunkt bleibt.
                    let (w, h) = self.window_size_for(self.landscape);
                    self.resize_window_centered(w, h)?;
                }
            }
            busy = true;
        }

        busy |= self.step_fx(dt);
        busy |= self.step_present(dt);
        self.step_perf();
        busy |= self.step_minimize();

        let target = if self.present {
            // Präsentationsmodus: Leiste nur, wenn die Maus an den rechten Rand kommt
            if self.hover && !cursor_hidden() && self.layout().near_bar(self.mouse) { 1.0 } else { 0.0 }
        } else if self.hover || self.fullscreen && self.layout().near_bar(self.mouse) {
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
        Ok(busy)
    }

    /// Federn der Oberfläche fortschreiben (Apple-artige Animationen). Gibt zurück, ob noch etwas läuft.
    fn step_fx(&mut self, dt: f32) -> bool {
        let l = self.layout();
        let hovered = if self.hover { l.button_at(self.mouse.0, self.mouse.1) } else { None };
        let pulse = self.pulse_on();
        let f = &mut self.fx;
        // Wellen laufen endlos, solange sie sichtbar sind
        let mut busy = f.pulse.step(pulse as u8 as f32, dt, 0.6, 1.0) || pulse;
        for (i, b) in ui::BUTTONS_ALL.iter().enumerate() {
            busy |= f.hover[i].step((hovered == Some(*b)) as u8 as f32, dt, 0.28, 1.0);
            let down = self.pressed == Some(*b) && hovered == Some(*b);
            // runter schnell, beim Loslassen leicht federnd zurück
            busy |= if down { f.press[i].step(1.0, dt, 0.16, 1.0) } else { f.press[i].step(0.0, dt, 0.34, 0.55) };
        }
        let tl = matches!(hovered, Some(Button::Close | Button::Minimize | Button::Fullscreen));
        busy |= f.tl.step(tl as u8 as f32, dt, 0.25, 1.0);
        busy |= f.collapse.step(self.collapsed as u8 as f32, dt, 0.42, 0.86);
        busy |= f.pause.step(self.paused as u8 as f32, dt, 0.32, 0.8);
        busy |= f.volume.step(if self.muted { 0.0 } else { self.volume }, dt, 0.25, 1.0);
        busy |= f.page.step(1.0, dt, 0.36, 0.95);
        busy |= f.intro.step(1.0, dt, 0.6, 0.78);
        // Videobild: beim ersten Bild einblenden, beim Trennen sofort zurück
        if self.video.is_some() {
            busy |= f.video_in.step(1.0, dt, 0.5, 1.0);
        } else {
            f.video_in.snap(0.0);
        }
        // Menü: beim Öffnen Schieber sofort richtig setzen, beim Schließen weich ausblenden
        let open = self.menu.is_some();
        if let Some(m) = &self.menu {
            if !self.menu_was_open {
                for (i, c) in m.chosen.iter().enumerate() {
                    if *c != 255 {
                        f.seg[i].snap(*c as f32);
                    }
                }
            }
            for (i, c) in m.chosen.iter().enumerate() {
                if *c != 255 {
                    busy |= f.seg[i].step(*c as f32, dt, 0.32, 0.78);
                }
            }
            self.menu_ghost = Some(m.clone());
        }
        self.menu_was_open = open;
        busy |= f.menu.step(open as u8 as f32, dt, if open { 0.42 } else { 0.24 }, if open { 0.8 } else { 1.0 });
        if !open && f.menu.v <= 0.01 {
            self.menu_ghost = None;
        }
        // Hinweis: nach 0,5 s Verweilen einblenden, sonst weich ausblenden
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
        busy
    }

    /// Fenstergröße ändern, das Handy bleibt dabei auf den Pixel genau stehen
    unsafe fn resize_window_centered(&mut self, w: i32, h: i32) -> Result<()> {
        let mut rc = RECT::default();
        GetWindowRect(self.hwnd, &mut rc)?;
        // Bei ungerader Differenz läge die Mitte um einen halben Pixel daneben: dann ein Pixel mehr
        let w = w + ((rc.right - rc.left - w) & 1);
        let h = h + ((rc.bottom - rc.top - h) & 1);
        let (x, y) = ((rc.left + rc.right - w) / 2, (rc.top + rc.bottom - h) / 2);
        // Erst fertig zeichnen, dann Bild und Fenster direkt nacheinander gleich nach einem Bildwechsel übergeben:
        // Beides erscheint zusammen. Sonst springt das Handy für einen Augenblick an die alte Stelle im neuen Fenster.
        self.own_size = (w, h);
        self.gfx.resize(w as u32, h as u32)?;
        self.paint()?;
        let _ = DwmFlush();
        self.gfx.swapchain.Present(0, DXGI_PRESENT(0)).ok()?;
        SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_NOREDRAW)?;
        // Windows kann eine andere Größe durchgesetzt haben
        self.apply_pending_resize()?;
        if (self.gfx.width, self.gfx.height) != (w as u32, h as u32) {
            self.render(false)?;
        }
        Ok(())
    }

    /// Aktuelles Bild kopieren (der Decoder überschreibt es mit dem nächsten)
    unsafe fn copy_picture(&self) -> Result<Option<Vorbild>> {
        let Some(v) = &self.video else { return Ok(None) };
        let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: v.bitmap.GetPixelFormat(), dpiX: 96.0, dpiY: 96.0, ..Default::default() };
        let bitmap = self.gfx.dc.CreateBitmap(v.bitmap.GetPixelSize(), None, 0, &props)?;
        bitmap.CopyFromBitmap(None, &v.bitmap, None)?;
        Ok(Some(Vorbild { bitmap, width: v.width, height: v.height, crop: self.crop, landscape: self.landscape, turn: self.turn, seit: Instant::now() }))
    }

    /// Laufende Drehung sofort beenden (andere Fenstergröße oder anderer Modus)
    fn stop_rotation(&mut self) {
        self.dreh.beenden();
        self.vorbild = None;
    }

    /// iPad mit Kamera auf der langen Seite: Quer gehört sie nach oben
    fn camera_long_side(&self) -> bool {
        self.shape.display().is_some_and(|d| d.kamera_laengs())
    }

    /// Seite, auf die sich das Gerät quer dreht
    fn side(&self) -> f32 {
        let fest = (!self.settings.turn_auto).then_some(self.settings.turn);
        drehung::seite(fest, self.lage, self.camera_long_side(), self.settings.turn)
    }

    /// Von Hand auf die andere Seite drehen: nur quer, und nur wenn das Gerät die Seite nicht selbst meldet
    fn can_flip(&self) -> bool {
        self.landscape && self.settings.turn_auto && self.connected && (!self.android_on || self.lage.is_none())
    }

    /// iPhone und iPad melden nicht, auf welcher Seite sie liegen: am Bild erkennen. Android meldet es.
    fn read_side(&self) -> bool {
        self.connected && !self.android_on
    }

    /// Kleines Abbild des aktuellen Bildes, `None` bei einem Fehler
    unsafe fn small_picture(&mut self, w: u32, h: u32) -> Option<drehbild::Abbild> {
        let v = self.video.as_ref()?;
        self.verkleinerer.abbild(&self.gfx.dc, &v.bitmap, w, h).ok()
    }

    /// Seite im Bild erkannt: fürs nächste Mal merken (gespeichert wird beim Beenden)
    fn set_side(&mut self, grad: f32) {
        self.lage = Some(grad.signum() as i8);
        if self.settings.turn_auto && !self.camera_long_side() {
            self.settings.turn = grad;
        }
    }

    /// Das Gerät schickt Bilder in der neuen Lage
    unsafe fn turned(&mut self, landscape: bool, w: u32, h: u32) -> Result<()> {
        self.erkenner.leeren();
        if self.read_side() {
            if let Some(v) = &self.vorbild {
                if let Ok(alt) = self.verkleinerer.abbild(&self.gfx.dc, &v.bitmap, v.width, v.height) {
                    self.erkenner.wechsel(alt);
                    if let Some(neu) = self.small_picture(w, h) {
                        if let drehbild::Fund::Viertel { richtung, steht } = self.erkenner.viertel(&neu) {
                            return self.turned_by(landscape, richtung, steht);
                        }
                    }
                }
            }
        }
        self.rotate_to(landscape)
    }

    /// Vierteldrehung im Bild erkannt (`richtung`: 1 = im Uhrzeigersinn)
    unsafe fn turned_by(&mut self, landscape: bool, richtung: i8, steht: bool) -> Result<()> {
        let weg = 90.0 * richtung as f32;
        // zurück nach hochkant verrät die Richtung, auf welcher Seite das Gerät vorher lag
        let seite = if landscape { weg } else { -weg };
        self.set_side(seite);
        self.settings.log(&format!("Drehrichtung erkannt: {}", if seite < 0.0 { "links" } else { "rechts" }));
        if !landscape && self.settings.turn_auto && self.turn != seite && !self.dreh.laeuft() {
            // lag anders als angenommen (z. B. quer verbunden)
            self.turn = seite;
            self.dreh.setzen(seite);
        }
        // fest eingestellte Seite, die nicht zur echten passt: überblenden statt mitdrehen
        let passt = (if landscape { self.side() } else { self.turn }) == seite;
        self.rotate(landscape, passt.then_some(weg))?;
        if passt && !steht {
            self.dreh.los(drehung::BEGINN);
        }
        Ok(())
    }

    /// Weitere Bilder in derselben Lage: Beginnt die Animation, war die Richtung noch offen, wurde quer umgedreht?
    unsafe fn watch_turn(&mut self, w: u32, h: u32) -> Result<()> {
        use drehbild::Fund;
        if !self.read_side() {
            return Ok(());
        }
        if self.erkenner.wartet() {
            let Some(neu) = self.small_picture(w, h) else { return Ok(()) };
            match self.erkenner.viertel(&neu) {
                Fund::Los => self.dreh.los(drehung::BEGINN),
                Fund::Viertel { richtung, .. } => {
                    // erst jetzt erkannt, das Gerät dreht sich schon
                    self.set_side(if self.landscape { 90.0 } else { -90.0 } * richtung as f32);
                    self.update_side()?;
                }
                _ => {}
            }
            return Ok(());
        }
        // Quer umgedreht? Das Format bleibt dabei gleich, also jedes Bild ansehen.
        if !self.landscape || !self.settings.turn_auto || (self.dreh.laeuft() && !self.erkenner.kopfstand()) {
            if self.landscape {
                self.erkenner.leeren();
                self.verkleinerer.vergessen();
            }
            return Ok(());
        }
        let fertig = self.verkleinerer.abholen();
        if let Some(v) = &self.video {
            let _ = self.verkleinerer.bestellen(&self.gfx.dc, &v.bitmap, w, h);
        }
        let Some(Ok(bild)) = fertig else { return Ok(()) };
        let ms = self.erkenner_uhr.elapsed().as_millis() as u64;
        match self.erkenner.halb(bild, ms) {
            Fund::Kopf => {
                self.set_side(-self.turn);
                self.rotate(true, Some(-180.0))?;
            }
            Fund::Halb { grad } => {
                // iOS dreht sein Bild, der Rahmen hält dagegen
                if grad < 0.0 {
                    self.dreh.andersherum();
                }
                self.settings.log("Quer umgedreht");
                let dauer = drehung::ios_dauer(self.shape.style.is_ipad(), 180.0);
                self.dreh.los(drehung::ios_zeit(grad, 180.0, dauer) + 1.0 / 60.0);
            }
            Fund::Zurueck => {
                self.set_side(-self.turn);
                self.turn = -self.turn;
                self.dreh.nach(self.turn, 1.0); // steht schon dort, das Fenster bekommt wieder seine Größe
                self.dirty = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// Andere Seite gemeldet oder eingestellt: Liegt das Gerät schon quer, dreht es sich gleich um.
    unsafe fn update_side(&mut self) -> Result<()> {
        if self.landscape && self.side() != self.turn {
            self.rotate_to(true)?;
        }
        Ok(())
    }

    /// Gerät weich hochkant oder quer drehen. Geht jederzeit, auch mitten in einer laufenden Drehung.
    unsafe fn rotate_to(&mut self, landscape: bool) -> Result<()> {
        self.rotate(landscape, None)
    }

    /// `mit`: im Gleichschritt mit der Animation im Bild des Geräts, um so viel Grad ab der bisherigen Lage
    unsafe fn rotate(&mut self, landscape: bool, mit: Option<f32>) -> Result<()> {
        let quer = std::mem::replace(&mut self.landscape, landscape);
        let bisher = if quer { self.turn } else { 0.0 };
        if mit.is_some() {
            // das neue Bild schließt nahtlos an das alte an
            self.vorbild = None;
        }
        if landscape {
            let seite = self.side();
            if quer && !self.dreh.laeuft() && mit.is_none() {
                // von quer nach quer: Das Bild bleibt gleich groß, das neue steht gegenüber dem alten auf dem Kopf
                self.vorbild = self.copy_picture().unwrap_or_default();
            }
            self.turn = seite;
        }
        let grad = if landscape { self.turn } else { 0.0 };
        if self.mini {
            // Mini-Fenster: ohne Dreh-Animation, Fenster nimmt sofort das neue Format an
            self.dreh.setzen(grad);
            self.vorbild = None;
            return self.resize_mini();
        }
        // aktuelle (evtl. noch gleitende) Größe, damit nichts springt
        let shown = self.phone_w * self.dreh.zoom();
        let mut zoom = self.dreh.zoom();
        if self.fullscreen {
            // Vollbild: quer ist der Bildschirminhalt größer als hochkant, auch das gleitet
            let (w, h) = (self.gfx.width as f32, self.gfx.height as f32);
            zoom *= Layout::full_scale(w, h, self.shape.aspect, quer) / Layout::full_scale(w, h, self.shape.aspect, landscape);
        } else if self.present {
            let pw = Layout::present_phone_w(self.gfx.width as f32, self.gfx.height as f32, self.scale, self.shape.ratio(), landscape);
            self.present_pw.snap(pw);
            self.phone_w = pw;
            zoom = shown / pw;
        } else if quer != landscape {
            // Passt das Gerät in der neuen Lage nicht auf den Bildschirm (z. B. iPad quer angepasst,
            // dann ein Hochformat-Foto), wird es kleiner und beim Zurückdrehen wieder so groß wie vorher.
            let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                let (ww, wh) = ((mi.rcWork.right - mi.rcWork.left) as f32, (mi.rcWork.bottom - mi.rcWork.top) as f32);
                let max = Layout::fit_phone_w(self.scale, ww, wh, self.shape.ratio(), self.landscape);
                self.phone_w = self.rot_size.drehen(self.phone_w, max);
                zoom = shown / self.phone_w;
            }
        }
        match mit {
            Some(weg) => {
                let halt = if quer == landscape { drehbild::WARTEN_MS as f32 / 1000.0 + 0.1 } else { drehung::HALT };
                self.dreh.folgen(bisher + weg, zoom, drehung::ios_dauer(self.shape.style.is_ipad(), weg), halt);
            }
            None => self.dreh.nach(grad, zoom),
        }
        if !self.fullscreen && !self.present {
            // Während der Drehung: Fenster groß genug für jeden Winkel und beide Größen
            let (w, h) = Layout::window_size_turning(self.scale, shown.max(self.phone_w), self.shape.ratio());
            self.resize_window_centered(w.ceil() as i32, h.ceil() as i32)?;
        }
        // Die Animation beginnt erst jetzt: Das Vergrößern des Fensters soll keinen Teil davon verschlucken
        self.last_frame = Instant::now();
        self.dirty = true;
        Ok(())
    }

    unsafe fn toggle_fullscreen(&mut self) -> Result<()> {
        self.stop_rotation();
        if self.mini {
            // aus dem Mini-Modus direkt ins Vollbild
            self.exit_mini()?;
        }
        if self.present {
            // aus dem Präsentationsmodus direkt ins Vollbild (gemerkt wird die normale Fenstergröße)
            self.exit_present()?;
        }
        if self.fullscreen {
            self.fullscreen = false;
            // Alte Größe und Mitte wiederherstellen, passend zur aktuellen Lage
            // (das Handy kann im Vollbild gedreht worden sein)
            let r = self.saved_rect;
            if self.saved_pw > 0.0 {
                self.phone_w = self.saved_pw;
            }
            // im Vollbild gedreht: nicht größer als der Bildschirm zurückkommen
            self.clamp_to_screen();
            let (w, h) = self.window_size_for(self.landscape);
            let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            SetWindowPos(self.hwnd, None, cx - w / 2, cy - h / 2, w, h, SWP_NOZORDER)?;
            self.apply_pending_resize()?;
            return self.keep_reachable(); // der Monitor von vorher kann inzwischen abgesteckt sein
        } else {
            GetWindowRect(self.hwnd, &mut self.saved_rect)?;
            self.saved_pw = self.phone_w;
            let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let r = mi.rcMonitor;
            self.fullscreen = true;
            SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER)?;
        }
        self.apply_pending_resize()
    }

    unsafe fn handle(&mut self, input: Input) -> Result<()> {
        match input {
            Input::MouseMove(x, y) => {
                let moved = (x, y) != self.mouse;
                if moved {
                    self.present_mouse_at = Instant::now();
                }
                self.mouse = (x, y);
                self.hover = true;
                let l = self.layout();
                if let Some(m) = self.menu.as_mut() {
                    // Windows meldet die Maus auch, ohne dass sie sich bewegt: Tastatur-Auswahl dann behalten
                    if moved || !m.focus {
                        m.hovered = l.menu_at(x, y);
                        m.focus = false;
                    }
                }
                let b = l.button_at(x, y);
                if b != self.tip.map(|(b, _)| b) {
                    self.tip = b.map(|b| (b, Instant::now()));
                }
            }
            Input::MouseLeave => {
                self.pressed = None;
                self.tip = None;
                self.hover = false;
                self.mouse = (-1.0, -1.0);
            }
            Input::Down(x, y) => {
                self.pressed = self.layout().button_at(x, y);
                self.dirty = true;
            }
            Input::Click(x, y) => {
                let pressed = self.pressed.take();
                self.tip = None;
                let l = self.layout();
                if l.mini_exit_hit(x, y) {
                    self.exit_mini()?;
                } else if l.update_rect().is_some_and(|r| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
                    self.update.install();
                } else if let Some(b) = l.button_at(x, y) {
                    // nur, wenn die Maustaste auch auf diesem Knopf gedrückt wurde: woanders gedrückt und
                    // hier losgelassen (oder das Fenster änderte sich dazwischen) ist kein Klick
                    if pressed == Some(b) {
                        self.press(b)?;
                    }
                } else if self.pair_qr.is_some() && self.menu.is_none() {
                    // Klick aufs Handy (QR-Code, ×, daneben) bricht das Koppeln ab
                    self.cancel_pairing();
                } else if self.menu.is_some() {
                    match l.menu_at(x, y) {
                        Some(h) => self.menu_press(h)?,
                        None => {
                            // Klick neben das Namensfeld beendet die Eingabe
                            self.finish_name_edit(true);
                        }
                    }
                }
            }
            // Eingabe-/Leertaste hat das Namensfeld gerade erst geöffnet: gehört nicht zum Namen
            Input::Char(_) if std::mem::take(&mut self.skip_char) => {}
            Input::Char(c) => {
                if let Some(m) = self.menu.as_mut().filter(|m| m.editing) {
                    match c {
                        8 => {
                            m.name.pop();
                        }
                        13 => self.finish_name_edit(true),
                        27 => self.finish_name_edit(false),
                        c if c >= 32 => {
                            // Emojis kommen in zwei Hälften: erst mit der zweiten ist das Zeichen vollständig
                            let first = self.half_char.take();
                            let whole = first.map_or([c, 0], |f| [f, c]);
                            let units = &whole[..if first.is_some() { 2 } else { 1 }];
                            match char::decode_utf16(units.iter().copied()).next() {
                                Some(Ok(ch)) if ch != ',' && m.name.len() + ch.len_utf8() <= airplay::NAME_BYTES => m.name.push(ch),
                                Some(Err(_)) if (0xD800..0xDC00).contains(&c) => self.half_char = Some(c),
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
            }
            Input::Key(..) if self.menu.as_ref().is_some_and(|m| m.editing) => {}
            // Gehaltene Taste: Umschalter (Esc, Mini-/Präsentations-Kürzel, Neues Kürzel aufnehmen) nur einmal auslösen,
            // sonst schaltet die Tastenwiederholung ständig hin und her
            Input::Key(vk, mods, false) if self.menu.as_ref().is_some_and(|m| m.capture) => self.capture_key(vk, mods),
            Input::Key(_, _, true) if self.menu.as_ref().is_some_and(|m| m.capture) => {}
            Input::Key(vk, _, true) if VIRTUAL_KEY(vk) == VK_ESCAPE => {}
            Input::Key(vk, mods, true) if (mods, vk) == self.settings.mini_key || (mods, vk) == self.settings.present_key => {}
            // Unterseite: Esc geht zurück zur Übersicht
            Input::Key(vk, _, _) if self.menu.as_ref().is_some_and(|m| m.page != 0 && m.page != ui::PAGE_SETUP) && VIRTUAL_KEY(vk) == VK_ESCAPE => {
                let from = self.menu.as_ref().filter(|m| m.focus).map(|m| m.page);
                self.menu_page(0);
                if let Some(p) = from {
                    self.focus_menu(Some(ui::MenuHit::Page(p)));
                }
            }
            Input::Key(vk, _, _) if self.menu.is_some() && VIRTUAL_KEY(vk) == VK_ESCAPE => self.close_menu(),
            Input::Key(vk, _, _) if self.pair_qr.is_some() && VIRTUAL_KEY(vk) == VK_ESCAPE => self.cancel_pairing(),
            Input::Key(vk, _, _) if self.mini && VIRTUAL_KEY(vk) == VK_ESCAPE => self.exit_mini()?,
            Input::Key(vk, _, _) if self.present && VIRTUAL_KEY(vk) == VK_ESCAPE => self.exit_present()?,
            Input::Key(vk, mods, repeat) if self.menu.is_some() && self.menu_key(vk, mods, repeat)? => {}
            // eigenes Tastenkürzel für den Mini-Modus (in den Einstellungen änderbar)
            Input::Key(vk, mods, _) if (mods, vk) == self.settings.mini_key => self.toggle_mini()?,
            // eigenes Tastenkürzel für den Präsentationsmodus (in den Einstellungen änderbar)
            Input::Key(vk, mods, _) if (mods, vk) == self.settings.present_key => self.toggle_present()?,
            Input::Wheel(_, _, delta, true) if self.mini => {
                // Strg + Mausrad im Mini-Fenster: größer/kleiner
                let k = 1.06f32.powf(delta as f32 / 120.0);
                self.mini_w = (self.mini_w * k).clamp(80.0 * self.scale, 4000.0);
                self.resize_mini()?;
                self.save_mini();
            }
            Input::Wheel(x, y, delta, true) if !self.fullscreen && !self.present => {
                // Strg + Mausrad: Fenster samt Handy größer/kleiner
                let _ = (x, y);
                self.stop_rotation();
                let k = 1.06f32.powf(delta as f32 / 120.0);
                let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(mon, &mut mi);
                let max_h = Layout::max_height(self.scale, (mi.rcWork.bottom - mi.rcWork.top) as f32);
                let max_pw = if self.landscape { max_h } else { max_h / self.shape.ratio() };
                self.phone_w = (self.phone_w * k).clamp(90.0 * self.scale, max_pw.max(90.0 * self.scale));
                let (w, h) = self.window_size_for(self.landscape);
                self.resize_window_centered(w, h)?;
                self.save_window();
            }
            Input::Wheel(x, y, delta, _) => {
                if self.layout().button_at(x, y) == Some(Button::Volume) {
                    self.change_volume(delta as f32 / 120.0 * 0.05);
                }
            }
            // Pfeil hoch / runter: lauter / leiser (gehalten läuft es weiter)
            Input::Key(vk, 0, _) if matches!(VIRTUAL_KEY(vk), VK_UP | VK_DOWN) => {
                self.change_volume(if VIRTUAL_KEY(vk) == VK_UP { 0.05 } else { -0.05 });
                self.show_toast(format!("{} {:.0} %", tr("Lautstärke", "Volume"), self.volume * 100.0));
            }
            Input::Key(vk, mods, repeat) if mods & settings::MOD_CTRL != 0 && mods & settings::MOD_ALT == 0 => match VIRTUAL_KEY(vk) {
                // Strg + 0: Fenstergröße zurücksetzen, Strg + F: an Bildschirm anpassen, Strg + Komma: Einstellungen
                VK_0 | VK_NUMPAD0 => self.reset_size()?,
                VK_F => self.fit_screen()?,
                // öffnet/schließt das Menü: gehalten nur einmal
                VK_OEM_COMMA if !repeat => {
                    self.press(Button::Settings)?;
                    // mit der Tastatur geöffnet: gleich mit ihr weiter
                    self.focus_menu(None);
                }
                // Strg + I: Leistungsanzeige, Strg + T: immer im Vordergrund (Umschalter: gehalten nur einmal)
                VK_I if !repeat => self.toggle_perf_overlay(),
                VK_T if !repeat => self.toggle_topmost(),
                _ => {}
            },
            // Umschalter (stumm, Pause, Vollbild) reagieren nicht auf die Tastenwiederholung
            Input::Key(vk, mods, false) if mods & (settings::MOD_CTRL | settings::MOD_ALT) == 0 => match VIRTUAL_KEY(vk) {
                VK_M => {
                    self.muted = !self.muted;
                    self.apply_volume();
                }
                VK_SPACE => self.toggle_pause()?,
                VK_F11 => self.toggle_fullscreen()?,
                VK_ESCAPE if self.fullscreen => self.toggle_fullscreen()?,
                _ => {}
            },
            Input::Key(..) => {}
            Input::DoubleClickPhone if self.mini => self.exit_mini()?,
            Input::DoubleClickPhone => self.toggle_fullscreen()?,
            Input::Resized if self.mini => {
                // Mini-Fenster vom Benutzer größer/kleiner gezogen
                let mut rc = RECT::default();
                GetClientRect(self.hwnd, &mut rc)?;
                let (w, h) = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
                self.mini_w = w.min(h).max(40.0);
                self.apply_pending_resize()?;
            }
            Input::Resized => {
                if !self.fullscreen && !self.present && !self.dreh.laeuft() {
                    // Größe vom Benutzer geändert: Handybreite aus Fenstergröße ableiten.
                    let mut rc = RECT::default();
                    GetClientRect(self.hwnd, &mut rc)?;
                    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
                    // selbst gesetzt: Zurückrechnen aus ganzen Pixeln ließe das Handy mit jeder Drehung etwas wachsen
                    if self.own_size != (w, h) {
                        self.own_size = (0, 0);
                        self.phone_w = Layout::phone_w_from_window(self.scale, w as f32, h as f32, self.shape.ratio(), self.landscape);
                    }
                }
                self.apply_pending_resize()?;
            }
            Input::DpiChanged(dpi, r) => {
                let old = self.scale;
                self.scale = dpi as f32 / 96.0;
                self.phone_w *= self.scale / old;
                self.mini_w *= self.scale / old;
                self.saved_pw *= self.scale / old;
                if self.present || self.fullscreen {
                    // Vollbild/Präsentation: wieder den ganzen Monitor füllen (die Handygröße folgt von selbst);
                    // minimiert erst beim Wiederherstellen (kein SetWindowPos auf ein minimiertes Fenster)
                    self.present_saved.1 *= self.scale / old;
                    self.refit_monitor()?;
                } else {
                    SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE)?;
                    self.apply_pending_resize()?;
                }
            }
            Input::DisplayChanged => {
                if self.present || self.fullscreen {
                    self.refit_monitor()?;
                } else {
                    self.keep_reachable()?;
                }
            }
            Input::MoveEnd if self.mini => self.save_mini(),
            Input::MoveEnd => self.save_window(),
            Input::TrayReadd => self.tray(true),
            Input::Close => self.running = false,
            Input::TrayShow => self.show_from_tray(),
            Input::Minimize => self.minimize(),
            Input::TraySettings => {
                self.show_from_tray();
                if self.menu.is_none() {
                    self.press(Button::Settings)?;
                }
            }
        }
        Ok(())
    }

    /// Klick im Einstellungsmenü
    unsafe fn menu_press(&mut self, h: ui::MenuHit) -> Result<()> {
        use ui::MenuHit::*;
        // anderer Klick im Menü beendet das Warten auf ein neues Tastenkürzel
        if !matches!(h, MiniKey | PresentKey) {
            if let Some(m) = self.menu.as_mut().filter(|m| m.capture) {
                m.capture = false;
                m.capture_present = false;
                m.note = String::new();
            }
        }
        match h {
            Close => {
                self.finish_name_edit(true);
                self.close_menu();
            }
            Name => {
                if let Some(m) = self.menu.as_mut() {
                    m.editing = true;
                }
            }
            Toggle(row) => {
                let cur = self.menu.as_ref().map(|m| m.chosen[row as usize]).unwrap_or(0);
                return self.menu_press(Choice(row, if cur == 0 { 1 } else { 0 }));
            }
            Choice(row, opt) => {
                self.finish_name_edit(true);
                let before = self.settings.service();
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
                    (4, o) => {
                        restart = false;
                        self.settings.media_rotate = o == 1;
                        self.last_size = (0, 0);
                    }
                    (3, o) => {
                        restart = false;
                        self.settings.turn_auto = o == 0;
                        if o > 0 {
                            self.settings.turn = if o == 1 { -90.0 } else { 90.0 };
                        }
                        self.update_side()?; // sofort in die neue Richtung drehen
                    }
                    (5, o) => self.settings.pin = o == 0,
                    (7, o) => self.settings.h265 = o == 1,
                    (8, o) => {
                        restart = false;
                        self.settings.lang = o;
                        apply_language(&self.settings);
                    }
                    (9, o) => {
                        restart = false;
                        self.settings.present_bg = o.min(2);
                    }
                    (10, o) => {
                        restart = false;
                        self.set_perf_overlay(o == 1);
                    }
                    (11, o) => {
                        restart = false;
                        self.set_topmost(o == 1);
                    }
                    (12, o) => {
                        restart = false;
                        self.settings.vivid = o == 1;
                        self.color_failed = false;
                        self.update_colors();
                        self.dirty = true;
                    }
                    (6, o) => {
                        restart = false;
                        self.settings.updates = o == 0;
                        self.update.set_enabled(self.settings.updates);
                    }
                    _ => restart = false,
                }
                // schon Gewähltes noch einmal angeklickt: dafür nicht die Verbindung trennen
                self.apply_settings(restart && self.settings.service() != before);
                if (row, opt) == (7, 1) && !decoder::hevc_available() {
                    if let Some(m) = self.menu.as_mut() {
                        m.note = tr("H.265 braucht die HEVC-Videoerweiterung aus dem Microsoft Store", "H.265 needs the HEVC Video Extensions from the Microsoft Store").into();
                    }
                }
            }
            Color(j) => {
                self.finish_name_edit(true);
                if let Some(f) = self.shape.model.and_then(|m| m.farben.get(j as usize)).copied() {
                    if let Some(id) = self.settings.last_model.clone() {
                        self.settings.set_color(&id, f.name);
                    }
                    self.set_shape(Shape { color: Some(f), ..self.shape })?;
                    self.apply_settings(false);
                }
            }
            PairAndroid => {
                self.finish_name_edit(true);
                match &self.android {
                    Some(a) if a.paused() => {
                        a.resume();
                        self.pair_note = None;
                        self.menu = None;
                        self.settings.log("Android: wieder verbinden");
                    }
                    Some(a) => {
                        let qr = a.start_pairing();
                        self.pair_qr = android::qr_matrix(&qr);
                        self.pair_note = None;
                        self.menu = None;
                        self.settings.log("Android: Koppeln per QR-Code gestartet");
                    }
                    None => {
                        if let Some(m) = self.menu.as_mut() {
                            m.note = tr("Android-Werkzeuge fehlen (adb). Bitte neu installieren", "Android tools missing (adb). Please reinstall").into();
                        }
                    }
                }
            }
            CableHelper => {
                self.finish_name_edit(true);
                self.settings.log("Kabel ohne Hotspot: Umschalten angefragt");
                let note = kabel::toggle();
                if let Some(m) = self.menu.as_mut() {
                    m.note = note.into();
                    m.cable = kabel::switch();
                }
            }
            FitScreen => {
                self.finish_name_edit(true);
                self.fit_screen()?;
            }
            ResetSize => {
                self.finish_name_edit(true);
                self.reset_size()?;
            }
            Page(p) => {
                self.finish_name_edit(true);
                self.menu_page(p);
            }
            Back => self.menu_page(0),
            Forget => {
                let gone = std::fs::remove_file(self.settings.dir.join("gekoppelte_iphones.txt"));
                let ok = gone.as_ref().map_or_else(|e| e.kind() == std::io::ErrorKind::NotFound, |_| true);
                self.settings.log(&format!("gekoppelte Geräte vergessen: {}", if ok { "ok".into() } else { format!("{gone:?}") }));
                if let Some(m) = self.menu.as_mut() {
                    m.note = if ok {
                        tr("Erledigt: beim nächsten Verbinden wieder PIN", "Done: PIN will be asked again on next connection").into()
                    } else {
                        tr("Hat nicht geklappt, bitte noch einmal versuchen", "That did not work, please try again").into()
                    };
                }
            }
            OpenFile => {
                let file = self.settings.dir.join("einstellungen.txt");
                let _ = std::process::Command::new("notepad.exe").arg(file).spawn();
            }
            MiniKey | PresentKey => {
                self.finish_name_edit(true);
                let present = h == PresentKey;
                if let Some(m) = self.menu.as_mut() {
                    // nochmal auf dieselbe Zeile: Warten abbrechen; andere Zeile: dort warten
                    let same = m.capture && m.capture_present == present;
                    m.capture = !same;
                    m.capture_present = present && m.capture;
                    m.note = if m.capture { tr("Neues Kürzel drücken · Esc = abbrechen", "Press the new shortcut · Esc = cancel").into() } else { String::new() };
                }
            }
            PresentStart => {
                self.finish_name_edit(true);
                self.close_menu();
                self.toggle_present()?;
            }
            Setup => {
                self.finish_name_edit(true);
                self.open_setup();
            }
            Report => {
                self.finish_name_edit(true);
                self.make_report();
            }
            SetupBack => {
                if let Some(m) = self.menu.as_mut() {
                    m.step = m.step.saturating_sub(1);
                    m.hovered = None;
                }
                self.start_setup_check();
            }
            SetupNext => {
                let done = self.menu.as_ref().is_some_and(|m| m.step + 1 >= ui::SETUP_STEPS);
                if done {
                    self.close_menu();
                } else {
                    if let Some(m) = self.menu.as_mut() {
                        m.step += 1;
                        m.hovered = None;
                    }
                    // nach einer Änderung in den Windows-Einstellungen neu prüfen
                    self.start_setup_check();
                }
            }
            SetupAction => {
                let step = self.menu.as_ref().map(|m| m.step).unwrap_or(0);
                // Windows-Einstellungen bzw. Firewall-Systemsteuerung öffnen
                let (exe, arg) = if step == 0 { ("explorer.exe", "ms-settings:network-status") } else { ("control.exe", "firewall.cpl") };
                let _ = std::process::Command::new(exe).arg(arg).spawn();
                self.settings.log(&format!("Einrichtung: {arg} geöffnet"));
            }
        }
        Ok(())
    }

    /// Tastatur auf eine Stelle im offenen Menü setzen (None = erste Zeile)
    fn focus_menu(&mut self, hit: Option<ui::MenuHit>) {
        let l = self.layout();
        if let Some(m) = self.menu.as_mut() {
            m.hovered = hit.or_else(|| l.menu_step_focus(None, &m.chosen, false));
            m.focus = true;
        }
    }

    /// Menü mit der Tastatur bedienen: Tab wählt, danach Pfeile, Eingabe und Leertaste. Ohne Tab behalten die
    /// Tasten ihre übliche Bedeutung (Lautstärke, Pause). Gibt zurück, ob die Taste hier verbraucht wurde.
    unsafe fn menu_key(&mut self, vk: u16, mods: u8, repeat: bool) -> Result<bool> {
        let k = VIRTUAL_KEY(vk);
        let Some(m) = self.menu.as_ref() else { return Ok(false) };
        let (focus, now, page) = (m.focus, m.hovered, m.page);
        if mods & (settings::MOD_CTRL | settings::MOD_ALT) != 0 || !(focus || k == VK_TAB) {
            return Ok(false);
        }
        let l = self.layout();
        match k {
            VK_TAB | VK_UP | VK_DOWN => {
                let back = k == VK_UP || k == VK_TAB && mods & settings::MOD_SHIFT != 0;
                let next = l.menu_step_focus(now, &m.chosen, back);
                self.focus_menu(next);
            }
            VK_LEFT | VK_RIGHT => {
                if let Some(next) = now.and_then(|h| l.menu_side(h, k == VK_RIGHT)) {
                    self.menu_press(next)?;
                    self.focus_menu(Some(next));
                }
            }
            VK_RETURN | VK_SPACE if !repeat => {
                let Some(h) = now else { return Ok(true) };
                self.menu_press(h)?;
                self.skip_char = self.menu.as_ref().is_some_and(|m| m.editing);
                // neue Seite oder neuer Schritt: oben weiter, beim Zurückgehen auf der Zeile, von der man kam
                match self.menu.as_ref().map(|m| (m.page, m.hovered)) {
                    Some((0, _)) if page != 0 => self.focus_menu(Some(ui::MenuHit::Page(page))),
                    Some((ui::PAGE_SETUP, None)) => self.focus_menu(Some(ui::MenuHit::SetupNext)),
                    Some((p, None)) if p != page => self.focus_menu(None),
                    _ => {}
                }
            }
            VK_RETURN | VK_SPACE => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Im offenen Menü auf eine andere Seite blättern (mit Übergang)
    fn menu_page(&mut self, page: u8) {
        if let Some(m) = self.menu.as_mut().filter(|m| m.page != page) {
            m.from = m.page;
            m.page = page;
            m.hovered = None;
            m.note = String::new();
            self.fx.page.snap(0.0);
            self.dirty = true;
        }
    }

    /// Menü schließen. Die Einrichtungshilfe gilt danach als gesehen.
    fn close_menu(&mut self) {
        if self.menu.as_ref().is_some_and(|m| m.page == 2) && !self.settings.setup_done {
            self.settings.setup_done = true;
            self.settings.save();
            self.settings.log("Einrichtungshilfe abgeschlossen");
        }
        self.menu = None;
    }

    /// Neuer Menüzustand (Einstellungen, Seite 0)
    fn new_menu(&self) -> ui::MenuState {
        ui::MenuState {
            name: self.settings.name.clone(),
            editing: false,
            chosen: self.menu_chosen(),
            note: String::new(),
            hovered: None,
            focus: false,
            page: 0,
            from: 0,
            mini_key: key_name(self.settings.mini_key),
            capture: false,
            present_key: key_name(self.settings.present_key),
            capture_present: false,
            step: 0,
            net_ok: None,
            net_name: String::new(),
            fw_ok: None,
            airplay_name: self.shown_name().into(),
            cable: kabel::switch(),
            android_paused: self.android.as_ref().is_some_and(|a| a.paused()),
        }
    }

    /// Gewählte Optionen für das Menü: die Einstellungen (wie in der Linux-App) plus Hintergrund der Präsentation
    fn menu_chosen(&self) -> [u8; ui::MENU_N] {
        let mut c = [255u8; ui::MENU_N];
        c[..9].copy_from_slice(&self.settings.menu_choices());
        c[9] = self.settings.present_bg.min(2);
        c[10] = self.settings.perf_overlay as u8;
        c[11] = self.settings.topmost as u8;
        c[12] = self.settings.vivid as u8;
        c
    }

    /// Einrichtungshilfe öffnen (beim ersten Start automatisch, sonst über die Einstellungen)
    unsafe fn open_setup(&mut self) {
        if self.mini {
            let _ = self.exit_mini();
        }
        let mut m = self.menu.take().unwrap_or_else(|| self.new_menu());
        m.from = ui::PAGE_SETUP;
        m.page = ui::PAGE_SETUP;
        m.step = 0;
        m.hovered = None;
        m.capture = false;
        m.capture_present = false;
        m.note = String::new();
        self.menu = Some(m);
        self.start_setup_check();
        self.settings.log("Einrichtungshilfe geöffnet");
    }

    /// Netzwerk (privat?) und Firewall-Freigabe im Hintergrund prüfen
    fn start_setup_check(&self) {
        let shared = self.setup_check.clone();
        let wake = self.wake.0 as isize;
        let _ = std::thread::Builder::new().name("einrichtung".into()).spawn(move || unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let public = netz::public_network();
            let fw = netz::firewall_rule();
            if let Ok(mut s) = shared.lock() {
                *s = (Some(public.is_none()), public.unwrap_or_default(), fw);
            }
            let _ = SetEvent(HANDLE(wake as *mut core::ffi::c_void));
        });
    }

    /// Fehlerbericht als ZIP auf dem Desktop speichern und im Explorer zeigen
    unsafe fn make_report(&mut self) {
        let mut extra = vec![];
        if let Ok(dev) = self.gfx.d3d.cast::<IDXGIDevice>() {
            if let Ok(desc) = dev.GetAdapter().and_then(|a| a.GetDesc()) {
                let n = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
                extra.push(format!("Grafikkarte: {} ({} MB)", String::from_utf16_lossy(&desc.Description[..n]), desc.DedicatedVideoMemory / (1 << 20)));
            }
        }
        let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        if EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            extra.push(format!("Monitor: {}x{} mit {} Hz, Skalierung {:.0} %", dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency, self.scale * 100.0));
        }
        let public = self.public_net.lock().ok().and_then(|n| n.clone());
        extra.push(format!("Netzwerk öffentlich: {}", public.as_deref().unwrap_or("nein")));
        extra.push(format!("USB-Kabel: {}", self.usb.get().log_text()));
        extra.push(format!("Kabel ohne Hotspot: {}", if kabel::switch() == kabel::Switch::On { "an" } else { "aus" }));
        extra.push(format!("Android-Werkzeuge: {}", if self.android.is_some() { "ja" } else { "nein" }));
        extra.push(format!("Verbunden: {} ({})", if self.connected { "ja" } else { "nein" }, self.client_name.as_deref().unwrap_or("-")));
        extra.push(format!("H.265 verfügbar: {}", if decoder::hevc_available() { "ja" } else { "nein" }));
        extra.push(format!("H.265 auf der Grafikkarte: {}", if unsafe { decoder::hevc_on_gpu(&self.gfx.d3d) } { "ja" } else { "nein" }));
        self.settings.log("Fehlerbericht wird erstellt");
        let note = match bericht::create(&self.settings.dir, &extra) {
            Ok(path) => {
                self.settings.log(&format!("Fehlerbericht gespeichert: {}", path.display()));
                // im Explorer mit markierter Datei zeigen
                {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
                }
                tr("Fehlerbericht auf dem Desktop gespeichert", "Error report saved to the desktop").to_string()
            }
            Err(e) => {
                self.settings.log(&format!("Fehlerbericht fehlgeschlagen: {e}"));
                format!("{} {e}", tr("Fehlerbericht fehlgeschlagen:", "Error report failed:"))
            }
        };
        if let Some(m) = self.menu.as_mut() {
            m.note = note;
        }
    }

    /// Neues Tastenkürzel für den Mini- bzw. Präsentationsmodus übernehmen (Seite Einstellungen, Abschnitt „Fenster“)
    fn capture_key(&mut self, vk: u16, mods: u8) {
        let k = VIRTUAL_KEY(vk);
        // Umschalttasten allein zählen nicht: auf die eigentliche Taste warten
        if matches!(k, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK) {
            return;
        }
        let Some(m) = self.menu.as_mut() else { return };
        if k == VK_ESCAPE {
            m.capture = false;
            m.capture_present = false;
            m.note = String::new();
            return;
        }
        let present = m.capture_present;
        // das jeweils andere änderbare Kürzel ist ebenfalls belegt
        let other = if present { self.settings.mini_key } else { self.settings.present_key };
        let name = key_name((mods, vk));
        if shortcut_taken(mods, vk, other) {
            m.note = if english() { format!("{name} is already used – choose another") } else { format!("{name} ist schon belegt – bitte ein anderes") };
            return;
        }
        m.capture = false;
        m.capture_present = false;
        let what = if present { tr("Präsentationsmodus", "Presentation mode") } else { tr("Mini-Modus", "Mini mode") };
        m.note = format!("{what}: {name}");
        if present {
            m.present_key = name.clone();
            self.settings.present_key = (mods, vk);
        } else {
            m.mini_key = name.clone();
            self.settings.mini_key = (mods, vk);
        }
        self.settings.save();
        self.settings.log(&format!("Tastenkürzel {}: {name}", if present { "Präsentationsmodus" } else { "Mini-Modus" }));
    }

    // -----------------------------------------------------------------------
    // Mini-Modus: kleines randloses Fenster nur mit dem Bild (kein „immer im Vordergrund“)
    // -----------------------------------------------------------------------

    unsafe fn toggle_mini(&mut self) -> Result<()> {
        if self.mini {
            self.exit_mini()
        } else {
            self.enter_mini()
        }
    }

    /// Größe des Mini-Fensters für die aktuelle Lage
    fn mini_size(&self) -> (i32, i32) {
        let (w, h) = Layout::mini_size(self.mini_w, self.shape.aspect, self.landscape);
        (w.round() as i32, h.round() as i32)
    }

    unsafe fn enter_mini(&mut self) -> Result<()> {
        if self.mini {
            return Ok(());
        }
        if self.fullscreen {
            self.toggle_fullscreen()?;
        }
        if self.present {
            self.exit_present()?;
        }
        self.finish_name_edit(true);
        if self.menu.is_some() {
            self.close_menu();
        }
        self.cancel_pairing();
        self.stop_rotation();
        let mut rc = RECT::default();
        GetWindowRect(self.hwnd, &mut rc)?;
        self.mini_saved = (rc, self.phone_w);
        self.mini = true;
        self.collapsed_tip_reset();
        let aspect = self.shape.aspect.max(1.0);
        // zuletzt benutzte Größe/Position (falls der Monitor noch da ist), sonst unten rechts mit ca. 40 % der Bildschirmhöhe
        let saved = self.settings.mini.and_then(|(x, y, w)| {
            let m = MonitorFromPoint(POINT { x: x + (w / 2.0) as i32, y: y + (w / 2.0) as i32 }, MONITOR_DEFAULTTONULL);
            (!m.is_invalid()).then_some(((x, y, w), m))
        });
        let mon = saved.map(|s| s.1).unwrap_or_else(|| MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST));
        let saved = saved.map(|s| s.0);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let (mut x, mut y) = match saved {
            Some((x, y, w)) => {
                self.mini_w = w;
                (x, y)
            }
            None => {
                let wh = (work.bottom - work.top) as f32;
                self.mini_w = if self.landscape { wh * 0.3 } else { wh * 0.4 / aspect }.max(80.0 * self.scale);
                let (w, h) = self.mini_size();
                let m = (16.0 * self.scale) as i32;
                (work.right - w - m, work.bottom - h - m)
            }
        };
        let (mut w, mut h) = self.mini_size();
        // nie größer als der Bildschirm (z. B. gespeicherte Größe, jetzt quer)
        let (ww, wh) = ((work.right - work.left) as f32, (work.bottom - work.top) as f32);
        if w as f32 > ww || h as f32 > wh {
            let k = (ww / w as f32).min(wh / h as f32);
            self.mini_w *= k;
            (w, h) = self.mini_size();
            (x, y) = (work.right - w, work.bottom - h);
        }
        // ganz auf dem Bildschirm halten
        let x = x.clamp(work.left, (work.right - w).max(work.left));
        let y = y.clamp(work.top, (work.bottom - h).max(work.top));
        SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
        self.apply_pending_resize()?;
        self.save_mini();
        self.settings.log("Mini-Modus an");
        self.dirty = true;
        Ok(())
    }

    unsafe fn exit_mini(&mut self) -> Result<()> {
        if !self.mini {
            return Ok(());
        }
        self.save_mini();
        self.mini = false;
        // phone_w bleibt im Mini-Modus unverändert (passt sich nur einem neuen Modell an)
        let r = self.mini_saved.0;
        let (w, h) = self.window_size_for(self.landscape);
        let (cx, cy) = if r.right > r.left { ((r.left + r.right) / 2, (r.top + r.bottom) / 2) } else {
            let mut rc = RECT::default();
            GetWindowRect(self.hwnd, &mut rc)?;
            ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2)
        };
        SetWindowPos(self.hwnd, None, cx - w / 2, cy - h / 2, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
        self.apply_pending_resize()?;
        self.keep_reachable()?; // der Monitor von vorher kann inzwischen abgesteckt sein
        self.settings.log("Mini-Modus aus");
        self.dirty = true;
        Ok(())
    }

    /// Mini-Fenster an neue Größe/Lage anpassen; die Ecke, an der es klebt, bleibt stehen
    unsafe fn resize_mini(&mut self) -> Result<()> {
        let mut rc = RECT::default();
        GetWindowRect(self.hwnd, &mut rc)?;
        let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let (mut w, mut h) = self.mini_size();
        // nie größer als der Bildschirm
        let (ww, wh) = (work.right - work.left, work.bottom - work.top);
        if w > ww || h > wh {
            let k = (ww as f32 / w as f32).min(wh as f32 / h as f32);
            self.mini_w *= k;
            (w, h) = self.mini_size();
        }
        let right = (rc.left + rc.right) / 2 > (work.left + work.right) / 2;
        let bottom = (rc.top + rc.bottom) / 2 > (work.top + work.bottom) / 2;
        let x = if right { rc.right - w } else { rc.left };
        let y = if bottom { rc.bottom - h } else { rc.top };
        let x = x.clamp(work.left, (work.right - w).max(work.left));
        let y = y.clamp(work.top, (work.bottom - h).max(work.top));
        SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
        self.apply_pending_resize()?;
        self.dirty = true;
        Ok(())
    }

    /// Position und Größe des Mini-Fensters merken
    unsafe fn save_mini(&mut self) {
        let mut rc = RECT::default();
        if self.mini && !IsIconic(self.hwnd).as_bool() && GetWindowRect(self.hwnd, &mut rc).is_ok() {
            self.settings.mini = Some((rc.left, rc.top, self.mini_w));
            self.settings.save();
        }
    }

    // -----------------------------------------------------------------------
    // Präsentationsmodus: ganzer Monitor, Handy mit Rahmen groß in der Mitte vor ruhigem Hintergrund
    // (für Vorführungen und Bildschirmaufnahmen). Leiste nur am rechten Rand, Mauszeiger blendet aus.
    // -----------------------------------------------------------------------

    unsafe fn toggle_present(&mut self) -> Result<()> {
        if self.present {
            self.exit_present()
        } else {
            self.enter_present()
        }
    }

    unsafe fn enter_present(&mut self) -> Result<()> {
        if self.present {
            return Ok(());
        }
        self.stop_rotation();
        // aus Mini-Modus oder Vollbild: erst zur normalen Fenstergröße zurück, die wird gemerkt
        if self.mini {
            self.exit_mini()?;
        }
        if self.fullscreen {
            self.toggle_fullscreen()?;
        }
        let mut rc = RECT::default();
        GetWindowRect(self.hwnd, &mut rc)?;
        // Gehäusehöhe merken (bleibt auch gleich, wenn sich unterdessen das Modell ändert)
        self.present_saved = (rc, self.phone_w * self.shape.ratio());
        self.present = true;
        self.present_bg_failed = None;
        self.present_refit = false;
        self.collapsed_tip_reset();
        self.present_hint = Some(Instant::now());
        self.present_mouse_at = Instant::now();
        self.present_fit()?;
        let pw = Layout::present_phone_w(self.gfx.width as f32, self.gfx.height as f32, self.scale, self.shape.ratio(), self.landscape);
        self.present_pw.snap(pw);
        self.phone_w = pw;
        LAYOUT.with(|l| l.set(Some(self.layout())));
        self.settings.log("Präsentationsmodus an");
        self.dirty = true;
        Ok(())
    }

    unsafe fn exit_present(&mut self) -> Result<()> {
        if !self.present {
            return Ok(());
        }
        self.stop_rotation();
        self.present = false;
        self.present_hint = None;
        self.present_refit = false;
        show_cursor();
        ui::release_present_bg();
        // alte Größe und Mitte, passend zur aktuellen Lage und zum (evtl. neuen) Modell
        let (r, h) = self.present_saved;
        if h > 0.0 {
            self.phone_w = h / self.shape.ratio();
        }
        self.clamp_to_screen();
        let (w, h) = self.window_size_for(self.landscape);
        let (cx, cy) = if r.right > r.left {
            ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
        } else {
            let mut rc = RECT::default();
            GetWindowRect(self.hwnd, &mut rc)?;
            ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2)
        };
        SetWindowPos(self.hwnd, None, cx - w / 2, cy - h / 2, w, h, SWP_NOZORDER)?;
        self.apply_pending_resize()?;
        self.keep_reachable()?; // der Monitor von vorher kann inzwischen abgesteckt sein
        self.settings.log("Präsentationsmodus aus");
        self.dirty = true;
        Ok(())
    }

    /// Fenster auf den ganzen aktuellen Monitor legen (beim Einschalten, nach DPI-/Auflösungswechsel)
    unsafe fn present_fit(&mut self) -> Result<()> {
        let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return Ok(());
        }
        let r = mi.rcMonitor;
        SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER)?;
        self.apply_pending_resize()
    }

    /// Auflösung/Skalierung geändert, während das Fenster den ganzen Monitor füllt: neu einpassen
    /// (minimiert erst beim Wiederherstellen)
    unsafe fn refit_monitor(&mut self) -> Result<()> {
        if IsIconic(self.hwnd).as_bool() {
            self.present_refit = true;
            return Ok(());
        }
        self.present_fit()
    }

    /// Monitor abgesteckt oder Auflösung verkleinert: Liegt die Fenstermitte auf keinem Monitor mehr, das Fenster
    /// auf den nächsten holen (es hat keine Titelleiste, an der man es sonst zurückziehen könnte)
    unsafe fn keep_reachable(&mut self) -> Result<()> {
        let mut rc = RECT::default();
        if IsIconic(self.hwnd).as_bool() || GetWindowRect(self.hwnd, &mut rc).is_err() {
            return Ok(());
        }
        let center = POINT { x: (rc.left + rc.right) / 2, y: (rc.top + rc.bottom) / 2 };
        if !MonitorFromPoint(center, MONITOR_DEFAULTTONULL).is_invalid() {
            return Ok(());
        }
        self.settings.log("Fenster lag außerhalb der Monitore, wird zurückgeholt");
        if self.mini {
            return self.resize_mini();
        }
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return Ok(());
        }
        self.clamp_to_screen();
        let work = mi.rcWork;
        let (w, h) = self.window_size_for(self.landscape);
        let (x, y) = Layout::centered_pos(self.scale, (work.left, work.top, work.right, work.bottom), w, h);
        SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
        self.apply_pending_resize()?;
        self.save_window();
        Ok(())
    }

    /// Präsentationsmodus fortschreiben: Handygröße, Hinweis, Mauszeiger. Gibt zurück, ob noch etwas läuft.
    unsafe fn step_present(&mut self, dt: f32) -> bool {
        if !self.present {
            show_cursor();
            return false;
        }
        let mut busy = false;
        // Handy füllt die Höhe; bei anderem Modell gleitet die Größe (beim Drehen siehe `rotate_to`)
        let target = Layout::present_phone_w(self.gfx.width as f32, self.gfx.height as f32, self.scale, self.shape.ratio(), self.landscape);
        busy |= self.present_pw.step(target, dt, 0.36, 1.0);
        self.phone_w = self.present_pw.v;
        if let Some(t) = self.present_hint {
            if t.elapsed().as_secs_f32() < PRESENT_HINT_SECS {
                busy = true;
            } else {
                self.present_hint = None;
                self.dirty = true;
            }
        }
        // Mauszeiger: nach 2 s Stillstand ausblenden (nicht über der Leiste und nicht bei offenem Menü)
        if self.menu.is_some() {
            show_cursor();
        } else if self.present_cursor_wait() == Some(0) {
            hide_cursor();
            self.dirty = true;
        }
        busy
    }

    /// Millisekunden, bis der Mauszeiger ausgeblendet werden soll (None = gerade nicht nötig)
    fn present_cursor_wait(&self) -> Option<u32> {
        if !self.present || !self.hover || self.menu.is_some() || self.pressed.is_some() || cursor_hidden() || self.layout().near_bar(self.mouse) {
            return None;
        }
        let left = PRESENT_CURSOR_SECS - self.present_mouse_at.elapsed().as_secs_f32();
        Some((left.max(0.0) * 1000.0).ceil() as u32)
    }

    /// Deckkraft des Hinweises „Esc zum Beenden“: kurz einblenden, stehen lassen, weich ausblenden
    fn present_hint_alpha(&self) -> f32 {
        let Some(t) = self.present_hint.filter(|_| self.present) else { return 0.0 };
        let e = t.elapsed().as_secs_f32();
        (e / 0.25).min(1.0) * (1.0 - ((e - (PRESENT_HINT_SECS - 0.5)) / 0.5).clamp(0.0, 1.0))
    }

    // -----------------------------------------------------------------------
    // Leistungsanzeige (Strg + I) und Immer im Vordergrund (Strg + T)
    // -----------------------------------------------------------------------

    /// Leistungsanzeige gerade sichtbar? Nur mit Videobild und nie im Präsentationsmodus (der ist für Aufnahmen)
    fn perf_visible(&self) -> bool {
        self.settings.perf_overlay && !self.present && self.video.is_some()
    }

    /// Leistungsanzeige fortschreiben: etwa zweimal pro Sekunde neue Werte, Text nur bei Änderung neu erzeugen
    fn step_perf(&mut self) {
        if self.toast.as_ref().is_some_and(|(_, until)| Instant::now() >= *until) {
            self.toast = None;
            self.dirty = true;
        }
        if !self.perf_visible() {
            if self.perf_text.take().is_some() {
                self.dirty = true;
            }
            return;
        }
        let now = Instant::now();
        let mut v = self.perf_values;
        if self.perf_text.is_none() {
            // gerade eingeblendet: alte Messung verwerfen, sofort mit „– fps“ beginnen
            self.perf.reset();
            self.perf.tick(now);
            v.fps = None;
            v.gap_ms = None;
        } else if let Some((fps, gap)) = self.perf.tick(now) {
            v.fps = Some(fps);
            v.gap_ms = gap;
        }
        v.buffer_ms = self.takt.puffer_ns() as f32 / 1e6;
        v.hevc = self.decoder.as_ref().map(|d| d.is_hevc());
        v.hardware = self.decoder.as_ref().map(|d| d.hardware());
        v.link = self.link.filter(|_| !self.android_on).map(|l| match l {
            airplay::Link::Network => tr("WLAN/LAN", "Wi-Fi/LAN"),
            airplay::Link::Usb | airplay::Link::Unplugged => "USB",
        });
        v.en = english();
        v.size = self.video.as_ref().map(|v| (v.width, v.height)).unwrap_or((0, 0));
        // Werte auf die angezeigte Genauigkeit runden: kleine Schwankungen erzeugen keinen neuen Text
        let shown = |x: Option<f32>| x.map(|x| x.round());
        let old = self.perf_values;
        let same = self.perf_text.is_some()
            && shown(v.fps) == shown(old.fps)
            && shown(v.gap_ms) == shown(old.gap_ms)
            && v.buffer_ms.round() == old.buffer_ms.round()
            && (v.hevc, v.hardware, v.link, v.size, v.en) == (old.hevc, old.hardware, old.link, old.size, old.en);
        if !same {
            self.perf_values = v;
            self.perf_text = Some(leistung::text(&v));
            self.dirty = true;
        }
    }

    /// Millisekunden bis zum nächsten Auffrischen der Leistungsanzeige bzw. Ausblenden der Rückmeldung
    fn perf_wait(&self) -> Option<u32> {
        let toast = self.toast.as_ref().map(|(_, until)| until.saturating_duration_since(Instant::now()).as_millis() as u32 + 1);
        let perf = self.perf_visible().then_some(leistung::INTERVAL.as_millis() as u32);
        match (toast, perf) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Kurze Rückmeldung unten im Bild (und im offenen Menü)
    fn show_toast(&mut self, t: String) {
        if let Some(m) = self.menu.as_mut() {
            m.note = t.clone();
        }
        self.toast = Some((t, Instant::now() + Duration::from_millis(1600)));
        self.dirty = true;
    }

    fn set_perf_overlay(&mut self, on: bool) {
        if self.settings.perf_overlay == on {
            return;
        }
        self.settings.perf_overlay = on;
        self.settings.save();
        self.settings.log(if on { "Leistungsanzeige an" } else { "Leistungsanzeige aus" });
        let chosen = self.menu_chosen();
        if let Some(m) = self.menu.as_mut() {
            m.chosen = chosen;
        }
        self.dirty = true;
    }

    fn toggle_perf_overlay(&mut self) {
        let on = !self.settings.perf_overlay;
        self.set_perf_overlay(on);
        let mut t = if on { tr("Leistungsanzeige an", "Performance overlay on") } else { tr("Leistungsanzeige aus", "Performance overlay off") }.to_string();
        if on && self.present {
            t += tr(" (im Präsentationsmodus ausgeblendet)", " (hidden in presentation mode)");
        }
        self.show_toast(t);
    }

    /// Fenster immer im Vordergrund bzw. wieder normal. Alle übrigen SetWindowPos-Aufrufe nutzen
    /// SWP_NOZORDER, daher bleibt die Einstellung bei Vollbild, Präsentation, Mini-Modus und Minimieren erhalten.
    unsafe fn apply_topmost(&self) {
        let after = if self.settings.topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        if let Err(e) = SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) {
            self.settings.log(&format!("Immer im Vordergrund: {e}"));
        }
    }

    fn set_topmost(&mut self, on: bool) {
        if self.settings.topmost == on {
            return;
        }
        self.settings.topmost = on;
        unsafe { self.apply_topmost() };
        self.settings.save();
        self.settings.log(if on { "Immer im Vordergrund an" } else { "Immer im Vordergrund aus" });
        let chosen = self.menu_chosen();
        if let Some(m) = self.menu.as_mut() {
            m.chosen = chosen;
        }
        self.dirty = true;
    }

    fn toggle_topmost(&mut self) {
        let on = !self.settings.topmost;
        self.set_topmost(on);
        self.show_toast(if on { tr("Immer im Vordergrund: an", "Always on top: on") } else { tr("Immer im Vordergrund: aus", "Always on top: off") }.into());
    }

    // -----------------------------------------------------------------------
    // Minimier-Animation: Fenster schrumpft Richtung Taskleiste und blendet aus, danach minimieren;
    // beim Wiederherstellen umgekehrt. Läuft über DirectComposition (Videobild läuft normal weiter).
    // -----------------------------------------------------------------------

    /// Minimieren (gelber Knopf, Taskleiste, Fenstermenü): mit kurzer Animation, wenn Windows animiert
    unsafe fn minimize(&mut self) {
        if IsIconic(self.hwnd).as_bool() {
            return;
        }
        // läuft schon (z. B. Doppelklick auf den gelben Knopf): nichts tun
        if self.min_anim.as_ref().is_some_and(|a| a.to == 0.0) {
            return;
        }
        if !window_animations() {
            self.min_anim = None;
            self.set_min_v(1.0);
            let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            return;
        }
        // auch mitten im Einblenden: von der aktuellen Sichtbarkeit aus weiter
        self.min_anim = Some(Anim { from: self.min_v, to: 0.0, start: Instant::now(), dur: 0.2 });
        self.dirty = true;
    }

    /// Minimier-Animation fortschreiben. Gibt zurück, ob sie noch läuft.
    unsafe fn step_minimize(&mut self) -> bool {
        // z. B. Tray / zweite Instanz: ShowWindow(SW_RESTORE) lief erst nach dem Übernehmen am Anfang des Durchlaufs
        self.adopt_restore_hide();
        if self.min_hidden {
            // wiederhergestellt (Taskleiste, Tray, zweite Instanz): weich einblenden und wachsen
            // (von 0, wenn `hide_for_restore` rechtzeitig ausgeblendet hat, sonst ist es schon sichtbar)
            self.min_hidden = false;
            self.min_reset_at = None;
            RESTORE_FADE.with(|c| c.borrow_mut().take());
            if window_animations() {
                self.min_anim = Some(Anim { from: self.min_v.min(1.0), to: 1.0, start: Instant::now(), dur: 0.24 });
            } else {
                self.min_anim = None;
                self.set_min_v(1.0);
            }
        }
        let Some(a) = &self.min_anim else { return false };
        let (v, done) = a.value();
        let to = a.to;
        if !done {
            self.set_min_v(v);
            return true;
        }
        self.min_anim = None;
        if to == 0.0 {
            self.set_min_v(0.0);
            // ausgeblendet minimieren; klappt das nicht, blendet der nächste Durchlauf wieder ein.
            // Minimiert macht die Hauptschleife den Inhalt kurz danach wieder sichtbar (Vorschaubild).
            self.min_hidden = true;
            self.min_reset_at = None;
            let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
        } else {
            // wieder exakt wie vorher (Deckkraft 1, keine Skalierung/Verschiebung)
            self.set_min_v(1.0);
        }
        false
    }

    /// Ausblenden fürs Wiederherstellen vorbereiten (Fenster ist minimiert, Inhalt wieder sichtbar)
    unsafe fn arm_restore_fade(&self) {
        match self.gfx.dcomp.CreateEffectGroup() {
            Ok(effect) => RESTORE_FADE.with(|c| {
                *c.borrow_mut() = Some(RestoreFade {
                    dcomp: self.gfx.dcomp.clone(),
                    visual: self.gfx.visual.clone(),
                    effect,
                    w: self.gfx.width as f32,
                    h: self.gfx.height as f32,
                })
            }),
            // ohne Vorbereitung erscheint das Fenster beim Wiederherstellen einfach direkt
            Err(e) => self.settings.log(&format!("Minimier-Animation: {e}")),
        }
    }

    /// Hat die Fensterprozedur beim Wiederherstellen schon ausgeblendet (`hide_for_restore`)? Dann diesen Zustand
    /// übernehmen: unsichtbar, beim nächsten nicht minimierten Durchlauf weich einblenden.
    fn adopt_restore_hide(&mut self) {
        if let Some(e) = RESTORE_HIDDEN.with(|c| c.borrow_mut().take()) {
            self.gfx.effect = Some(e);
            self.min_v = 0.0;
            self.min_anim = None;
            self.min_hidden = true;
            self.min_reset_at = None;
            self.dirty = true;
        }
    }

    /// Sichtbarkeit des ganzen Fensters setzen (1 = normal)
    unsafe fn set_min_v(&mut self, v: f32) {
        if v >= 1.0 && self.min_v >= 1.0 && self.gfx.effect.is_none() {
            return;
        }
        self.min_v = v.clamp(0.0, 1.0);
        if let Err(e) = self.gfx.set_window_fx(self.min_v) {
            self.settings.log(&format!("Minimier-Animation: {e}"));
        }
    }

    /// Hinweise der Leiste zurücksetzen (im Mini-Modus gibt es keine Leiste)
    fn collapsed_tip_reset(&mut self) {
        self.tip = None;
        self.tip_btn = None;
        self.pressed = None;
    }

    /// Namenseingabe beenden (übernehmen oder verwerfen)
    /// Android-Koppeln abbrechen und den QR-Code ausblenden
    fn cancel_pairing(&mut self) {
        if self.pair_qr.is_some() {
            self.settings.log("Android: Koppeln abgebrochen");
        }
        self.pair_qr = None;
        self.dirty = true;
        if let Some(a) = &self.android {
            a.cancel_pairing();
        }
    }

    fn finish_name_edit(&mut self, keep: bool) {
        let Some(m) = self.menu.as_mut().filter(|m| m.editing) else { return };
        m.editing = false;
        let name = m.name.trim().to_string();
        if keep && !name.is_empty() && name != self.settings.name {
            self.settings.name = name;
            self.apply_settings(true);
        } else {
            m.name = self.settings.name.clone();
        }
    }

    /// Einstellungen speichern; Änderungen am AirPlay-Dienst brauchen einen Neustart des Dienstes.
    fn apply_settings(&mut self, restart_bridge: bool) {
        self.settings.save();
        let note = if restart_bridge && self.connected && !self.android_on {
            tr("Gespeichert. Bitte am Gerät neu verbinden.", "Saved. Please reconnect on your device.")
        } else {
            tr("Gespeichert", "Saved")
        };
        let chosen = self.menu_chosen();
        if let Some(m) = self.menu.as_mut() {
            m.chosen = chosen;
            m.name = self.settings.name.clone();
            m.note = note.into();
        }
        if restart_bridge {
            self.bridge = None;
            // Android hängt nicht am AirPlay-Dienst und läuft weiter
            if !self.android_on {
                self.on_disconnected();
            }
            self.start_bridge();
        }
        if let Some(a) = &self.android {
            a.set_options(self.settings.fps, android_size(&self.settings), self.android_h265());
        }
    }

    /// Android-Spiegelung beginnt/endet
    fn set_android(&mut self, on: bool) {
        self.android_on = on;
        self.android_live.store(on, std::sync::atomic::Ordering::Relaxed);
        if on {
            self.iphone_waiting = false;
        } else if std::mem::take(&mut self.iphone_waiting) {
            // Das iPhone glaubt, es wird gezeigt, sein Bildanfang ist aber verpasst: Dienst neu starten,
            // dann merkt es das und kann sich neu verbinden
            self.settings.log("iPhone wartete während der Android-Spiegelung, AirPlay-Dienst startet neu");
            self.bridge = None;
            self.restart_at = Some(Instant::now() + Duration::from_millis(300));
        }
    }

    unsafe fn press(&mut self, b: Button) -> Result<()> {
        match b {
            Button::Minimize => self.minimize(),
            Button::Close => self.running = false,
            Button::Fullscreen => self.toggle_fullscreen()?,
            Button::Pause => self.toggle_pause()?,
            Button::Volume => {
                self.muted = !self.muted;
                self.apply_volume();
            }
            Button::Settings => {
                if self.mini {
                    self.exit_mini()?;
                }
                if self.menu.is_some() {
                    self.finish_name_edit(true);
                    self.close_menu();
                } else {
                    self.menu = Some(self.new_menu());
                }
            }
            Button::Mini => self.toggle_mini()?,
            Button::Disconnect => {
                if self.android_on {
                    // Android trennen: erst nach erneutem Einstecken wieder verbinden
                    if let Some(a) = &self.android {
                        a.disconnect();
                    }
                    self.set_android(false);
                    self.pair_note = Some((
                        ui::WaitIcon::Android,
                        tr("Android getrennt", "Android disconnected").into(),
                        tr("Neu einstecken oder Einstellungen → Verbindung →\n„Android wieder verbinden“", "Plug in again or Settings → Connection →\n“Reconnect Android”").into(),
                        Instant::now(),
                    ));
                    self.on_disconnected();
                } else {
                    // Verbindung trennen: Dienst neu starten
                    self.bridge = None;
                    self.on_disconnected();
                    self.start_bridge();
                }
            }
            Button::Collapse => self.collapsed = !self.collapsed,
            Button::Rotate => {
                // Im Foto-/Video-Modus verrät iOS nicht, wie das Handy gehalten wird, sonst quer nicht, auf welcher Seite
                if self.media_mode {
                    self.manual_rot = true;
                    self.rotate_to(!self.landscape)?;
                } else if self.can_flip() {
                    self.lage = Some(if self.turn > 0.0 { -1 } else { 1 });
                    // fürs nächste Mal merken, außer die Kameraseite gibt die Richtung schon vor
                    if !self.camera_long_side() {
                        self.settings.turn = -self.turn;
                        self.settings.save();
                    }
                    self.update_side()?;
                }
            }
        }
        LAYOUT.with(|l| l.set(Some(self.layout())));
        Ok(())
    }

    /// Name, unter dem der PC am iPhone steht: „SynqX (2)“, wenn ein anderer PC im Netz schon „SynqX“ heißt
    fn shown_name(&self) -> &str {
        if self.shown_name.is_empty() { &self.settings.name } else { &self.shown_name }
    }

    /// Was der Warte-Bildschirm gerade zeigt (`audio_now`: es kommt gerade Ton an)
    fn wait_screen(&self, audio_now: bool) -> ui::Wait {
        use ui::{Wait, WaitIcon::*};
        let name = self.shown_name();
        let en = english();
        let steps = vec![
            tr("Kontrollzentrum öffnen", "Open Control Center").to_string(),
            tr("Bildschirmsynchronisierung", "Screen Mirroring").to_string(),
            if en { format!("Choose “{name}”") } else { format!("„{name}“ auswählen") },
        ];
        if let Some(p) = &self.problem {
            return Wait::new(Warning, tr("Problem", "Problem"), p.clone());
        }
        if self.connected {
            let who = self.client_name.clone().unwrap_or_else(|| "iPhone".into());
            let cable = matches!(self.link, Some(airplay::Link::Usb | airplay::Link::Unplugged));
            return if self.stalled {
                Wait::new(
                    Warning,
                    tr("Verbindung unterbrochen", "Connection interrupted"),
                    match (en, cable) {
                        (true, true) => format!("Waiting for {who} …\nIs the cable plugged in?"),
                        (true, false) => format!("Waiting for {who} …\nIs the Wi-Fi back?"),
                        (false, true) => format!("Warte auf {who} …\nSteckt das Kabel noch?"),
                        (false, false) => format!("Warte auf {who} …\nIst das WLAN wieder da?"),
                    },
                )
            } else if audio_now {
                Wait::new(Audio, if en { format!("Audio from {who}") } else { format!("Ton von {who}") }, tr("Es wird nur Ton übertragen", "Only audio is being streamed"))
            } else if self.audio_session {
                Wait::new(
                    Audio,
                    if en { format!("Connected to {who}") } else { format!("Verbunden mit {who}") },
                    tr("Ton pausiert. Warte auf Bild oder Ton …", "Audio paused. Waiting for picture or sound …"),
                )
            } else {
                Wait::new(Mirror, if en { format!("Connecting to {who} …") } else { format!("Verbinde mit {who} …") }, tr("Gleich geht's los", "Almost there"))
            };
        }
        if let Some((icon, title, t, _)) = self.pair_note.as_ref().filter(|(_, _, _, at)| at.elapsed() < Duration::from_secs(10)) {
            return Wait::new(*icon, title.clone(), t.clone());
        }
        if let Some((who, _)) = self.lost.as_ref().filter(|_| self.lost_android) {
            return Wait::new(
                Warning,
                tr("Verbindung verloren", "Connection lost"),
                if en { format!("Plug in {who} or check the Wi-Fi.\nSynqX then reconnects by itself.") } else { format!("{who} einstecken oder WLAN prüfen.\nSynqX verbindet sich dann von selbst.") },
            );
        }
        if let Some((who, _)) = self.lost.as_ref().filter(|_| self.bridge.is_some()) {
            // Verbindung ging unterwegs verloren (WLAN weg): SynqX ist sofort wieder bereit
            let title = if self.link == Some(airplay::Link::Unplugged) { tr("Kabel abgezogen", "Cable unplugged") } else { tr("Verbindung verloren", "Connection lost") };
            return Wait::new(Warning, title, if en { format!("Reconnect {who} any time") } else { format!("{who} kann sich sofort wieder verbinden") })
                .with_steps(steps);
        }
        if let Some(n) = &self.notice {
            return Wait::new(Android, tr("Android-Handy", "Android phone"), n.clone());
        }
        if let Some(net) = self.bridge.as_ref().and(self.public_net.lock().ok()).and_then(|n| n.clone()) {
            return Wait::new(
                Warning,
                tr("Netzwerk steht auf „Öffentlich“", "Network is set to “Public”"),
                if en { format!("Your device may not find this PC on “{net}”.") } else { format!("In „{net}“ findet das Gerät den PC evtl. nicht.") },
            )
            .with_steps(vec![
                tr("Windows: Netzwerk und Internet", "Windows: Network & internet").into(),
                tr("Eigenschaften", "Properties").into(),
                tr("„Privates Netzwerk“ wählen", "Choose “Private network”").into(),
            ]);
        }
        if self.bridge.is_none() {
            return Wait::new(Mirror, tr("Starte …", "Starting …"), "");
        }
        if self.need_hevc {
            // iPhone schickt H.265 (per USB-Kabel ab iOS 27), dieser PC kann es nicht abspielen
            return Wait::new(
                Warning,
                tr("iPhone schickt H.265", "iPhone sends H.265"),
                tr(
                    "„HEVC-Videoerweiterungen“ aus dem Microsoft Store installieren\noder ohne Kabel per WLAN verbinden",
                    "Install “HEVC Video Extensions” from the Microsoft Store\nor connect without cable over Wi-Fi",
                ),
            );
        }
        match self.usb.get() {
            // noch nie verbunden und es dauert: die zwei häufigsten Gründe nennen
            Cable::None if self.first_hint && self.settings.last_model.is_none() => Wait::new(
                Mirror,
                tr("Warte auf Gerät …", "Waiting for device …"),
                tr("Nicht in der Liste? Gerät und PC ins selbe Netz bringen und VPN ausschalten.", "Not in the list? Put device and PC on the same network and turn off any VPN."),
            ),
            Cable::None => Wait::new(Mirror, tr("Warte auf Gerät …", "Waiting for device …"), ""),
            Cable::Ready => Wait::new(Usb, tr("USB-Kabel bereit", "USB cable ready"), tr("Das Bild kommt übers Kabel", "The picture comes over the cable")),
            // am Kabel, aber noch ohne Netzwerk darüber: sagen, was fehlt (WLAN geht trotzdem)
            plugged @ (Cable::Plugged { device, .. } | Cable::Helper { device, .. }) => {
                let who = if device == Device::IPad { "iPad" } else { "iPhone" };
                Wait::new(Usb, if en { format!("Waiting for {who} …") } else { format!("Warte auf {who} …") }, plugged.hint(true).unwrap_or_default())
            }
        }
        .with_steps(steps)
    }

    /// Wellen um das Symbol des Warte-Bildschirms: nur wenn jemand hinschaut (Maus über dem Fenster) oder gerade
    /// eine Verbindung entsteht. Sonst zeichnet SynqX im Leerlauf nichts und braucht keinen Strom.
    fn pulse_on(&self) -> bool {
        self.video.is_none()
            && self.pin.is_none()
            && self.pair_qr.is_none()
            && self.menu.is_none()
            && !self.mini
            && self.problem.is_none()
            && !self.stalled
            && self.animate
            && (self.hover || self.connected && !self.audio_session)
    }

    /// Fenster zeichnen; zählt Fehler in Folge (siehe `RENDER_FAILS`)
    unsafe fn render(&mut self, new_frame: bool) -> Result<()> {
        let r = self.draw_window(new_frame);
        self.render_fails = if r.is_ok() { 0 } else { self.render_fails.saturating_add(1) };
        r
    }

    unsafe fn draw_window(&mut self, new_frame: bool) -> Result<()> {
        self.paint()?;
        // Neues Videobild: sofort abgeben, nicht auf V-Sync warten. Beim Drehen zählt der gleichmäßige Takt mehr.
        let sync = if new_frame && !self.dreh.laeuft() { 0 } else { 1 };
        self.gfx.swapchain.Present(sync, DXGI_PRESENT(0)).ok()
    }

    /// Fensterinhalt zeichnen, ohne ihn anzuzeigen
    unsafe fn paint(&mut self) -> Result<()> {
        let layout = self.layout();
        // Trefferprüfung von Windows (WM_NCHITTEST) immer mit dem gezeichneten Stand füttern,
        // sonst greift z. B. nach dem Seitenwechsel im Menü noch die alte Menügröße
        LAYOUT.with(|l| l.set(Some(layout)));
        let last_audio = self.audio_at.load(std::sync::atomic::Ordering::Relaxed);
        let audio_now = self.connected && qpc_ns().saturating_sub(last_audio) < 2_000_000_000;
        if audio_now && self.video.is_none() {
            self.audio_session = true;
        }
        let wait = self.wait_screen(audio_now);
        let fx = self.fx.values();
        let state = ui::DrawState {
            fx,
            pair_qr: self.pair_qr.as_ref(),
            angle: self.dreh.grad(),
            turn: self.turn,
            vorbild: self.vorbild.as_ref().filter(|_| self.dreh.laeuft()).map(|v| (v, 1.0 - self.dreh.blende())),
            landscape: self.landscape,
            paused: self.paused,
            volume: if self.muted { 0.0 } else { self.volume },
            muted: self.muted,
            bar_alpha: self.bar_alpha,
            can_rotate: self.media_mode || self.can_flip(),
            flip: !self.media_mode && self.can_flip(),
            tooltip: self.tip_btn.map(|b| (b, fx.tip.clamp(0.0, 1.0))),
            fullscreen_on: self.fullscreen,
            video: self.video.as_ref().map(|v| (&v.bitmap, v.width, v.height)),
            crop: self.crop,
            menu: self.menu.as_ref().or(self.menu_ghost.as_ref().filter(|_| fx.menu > 0.01)),
            wait,
            time: self.started.elapsed().as_secs_f32(),
            pin: if self.video.is_none() { self.pin.as_ref().map(|p| p.0.clone()) } else { None },
            update: if self.video.is_none() { self.update.text() } else { None },
            update_hover: layout.update_rect().is_some_and(|r| {
                let (x, y) = self.mouse;
                x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
            }),
            pair_hover: self.pair_qr.is_some() && self.menu.is_none() && layout.pair_close_hit(self.mouse.0, self.mouse.1),
            // kurze Rückmeldung (Strg + I / Strg + T) vor dem Verbindungs-Hinweis
            banner: match &self.toast {
                Some((t, until)) if Instant::now() < *until => Some(t.clone()),
                _ => self.banner.as_ref().filter(|_| self.video.is_some()).map(|(t, _)| t.clone()),
            },
            mini_hover: layout.mini_exit_hit(self.mouse.0, self.mouse.1),
            mini_tip: format!("{} ({})", tr("Mini-Modus", "Mini mode"), key_name(self.settings.mini_key)),
            present_bg: self.settings.present_bg,
            present_hint: self.present_hint_alpha(),
            perf: self.perf_text.as_deref(),
        };
        let bg_key = (self.gfx.width, self.gfx.height, self.settings.present_bg);
        if layout.present && self.present_bg_failed != Some(bg_key) {
            // Hintergrund nur bei neuer Größe/neuem Stil berechnen (sonst nur kopieren)
            if let Err(e) = ui::prepare_present_bg(&self.gfx.dc, self.gfx.width, self.gfx.height, self.settings.present_bg) {
                self.settings.log(&format!("Präsentations-Hintergrund: {e}"));
                self.present_bg_failed = Some(bg_key);
            }
        }
        let dc = &self.gfx.dc;
        dc.BeginDraw();
        // EndDraw auch nach einem Fehler, sonst scheitert jedes weitere Bild
        let drawn = ui::draw(dc, &self.gfx.dwrite, &layout, &state);
        dc.EndDraw(None, None)?;
        drawn
    }

    // -----------------------------------------------------------------------
    // Verbindung zum iPhone
    // -----------------------------------------------------------------------

    /// Android-Unterstützung starten, falls adb.exe und scrcpy-Server neben der App liegen
    fn start_android(&mut self) {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_default();
        let Some(tools) = android::find_tools(&exe_dir) else {
            self.settings.log("Android: adb/scrcpy-Server nicht mitgeliefert, Android aus");
            return;
        };
        let opts = android::Options {
            tools,
            max_fps: self.settings.fps,
            max_size: android_size(&self.settings),
            h265: self.android_h265(),
        };
        let tx = std::sync::Mutex::new(self.event_tx.clone());
        let wake = self.wake.0 as isize;
        let player = self.player.clone();
        let live = self.android_live.clone();
        let audio_at = self.audio_at.clone();
        let log_dir = self.settings.dir.clone();
        self.android = Some(android::Watcher::start(
            opts,
            qpc_ns,
            move |ev| {
                if let Ok(tx) = tx.lock() {
                    let _ = tx.send((ANDROID_GEN, ev));
                }
                unsafe {
                    let _ = SetEvent(HANDLE(wake as *mut core::ffi::c_void));
                }
            },
            move |pcm| {
                if !live.load(std::sync::atomic::Ordering::Relaxed) {
                    return; // wartet, solange ein iPhone spiegelt
                }
                audio_at.store(qpc_ns(), std::sync::atomic::Ordering::Relaxed);
                player.push(pcm)
            },
            move |msg| log_line(&log_dir, msg),
        ));
    }

    /// Soll das Android-Handy H.265 schicken? Nur, wenn dieser PC es flüssig abspielt
    fn android_h265(&self) -> bool {
        self.h265_smooth() && !self.hevc_broken
    }

    /// Einstellung „Auto“ und die Grafikkarte dekodiert H.265 selbst (und Windows hat den Decoder dafür)
    fn h265_smooth(&self) -> bool {
        self.settings.h265 && unsafe { decoder::hevc_on_gpu(&self.gfx.d3d) } && decoder::hevc_available()
    }

    /// Soll der AirPlay-Dienst H.265 anbieten? Ja, wenn die Grafikkarte es dekodiert (Einstellung „Auto“), wenn das iPhone per USB-Kabel
    /// verbunden ist (iOS 27 schickt dort nur H.265) oder wenn das iPhone es schon einmal verlangt hat –
    /// aber nur, wenn dieser PC H.265 abspielen kann.
    fn offer_h265(&self) -> bool {
        // schon während das Kabel ohne Hotspot aufgebaut wird: Dann ist der Dienst fertig, bevor das Gerät fragt
        let cable = matches!(self.usb.get(), Cable::Ready | Cable::Helper { failed: false, .. });
        let wanted = self.h265_smooth() || self.want_h265 || cable;
        wanted && !self.hevc_broken && decoder::hevc_available()
    }

    fn start_bridge(&mut self) {
        // ein (Neu-)Start ersetzt einen geplanten Neustart; der alte Dienst muss vorher weg (gleicher Port)
        self.restart_at = None;
        self.bridge = None;
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_default();
        let Some(path) = airplay::find_bridge(&exe_dir) else {
            self.problem = Some(
                tr(
                    "AirPlay-Dienst (airplay-bridge.exe) nicht gefunden.\nBitte neu installieren.",
                    "AirPlay service (airplay-bridge.exe) not found.\nPlease reinstall.",
                )
                .into(),
            );
            self.settings.log("airplay-bridge.exe nicht gefunden");
            return;
        };
        let mut dll_dirs = vec![];
        let msys = std::path::PathBuf::from(r"C:\msys64\ucrt64\bin");
        if msys.exists() {
            dll_dirs.push(msys);
        }
        let opts = airplay::Options {
            bridge: path,
            name: self.settings.name.clone(),
            data_dir: self.settings.dir.clone(),
            pin: self.settings.pin,
            size: self.settings.size,
            widths: if self.settings.size == settings::AUTO_SIZE { modelle::breiten() } else { String::new() },
            fps: self.settings.fps,
            h265: self.offer_h265(),
            debug: self.settings.debug_log,
            dll_dirs,
        };
        let log = self.settings.open_log("airplay.log");
        self.generation += 1;
        let gen = self.generation;
        let tx = self.event_tx.clone();
        let wake = self.wake.0 as isize;
        let player = self.player.clone();
        let android_live = self.android_live.clone();
        let audio_at = self.audio_at.clone();
        let result = airplay::Bridge::start(
            &opts,
            log,
            move |ev| {
                let _ = tx.send((gen, ev));
                unsafe {
                    let _ = SetEvent(HANDLE(wake as *mut core::ffi::c_void));
                }
            },
            move |pcm| {
                if android_live.load(std::sync::atomic::Ordering::Relaxed) {
                    return; // gerade wird ein Android-Handy gezeigt
                }
                // Ton ohne Bild (z. B. Musik per AirPlay): Anzeige einmal aufwecken
                let now = qpc_ns();
                let before = audio_at.swap(now, std::sync::atomic::Ordering::Relaxed);
                if now.saturating_sub(before) > 2_000_000_000 {
                    unsafe {
                        let _ = SetEvent(HANDLE(wake as *mut core::ffi::c_void));
                    }
                }
                player.push(pcm)
            },
        );
        match result {
            Ok(b) => {
                self.bridge = Some(b);
                self.bridge_h265 = opts.h265;
                self.restarts.started(Instant::now());
                // nach wiederholten Abstürzen bleibt der Hinweis stehen, bis der Dienst bereit ist
                self.problem = self.restarts.notice().map(Into::into);
                self.settings.log(if opts.h265 { "AirPlay-Dienst gestartet (mit H.265)" } else { "AirPlay-Dienst gestartet" });
            }
            Err(e) => {
                self.problem = Some(format!("{} {e}", tr("AirPlay-Dienst startet nicht:", "AirPlay service does not start:")));
                self.settings.log(&format!("Start fehlgeschlagen: {e}"));
                self.schedule_bridge_restart();
            }
        }
        self.dirty = true;
    }

    /// AirPlay-Dienst abgestürzt, hängend beendet oder Start fehlgeschlagen: mit wachsender
    /// Wartezeit neu starten (0,5, 2, 4 … höchstens 30 s), damit keine schnelle Schleife entsteht.
    fn schedule_bridge_restart(&mut self) {
        let wait = self.restarts.failed(Instant::now());
        self.restart_at = Some(Instant::now() + wait);
        self.settings.log(&format!("AirPlay-Dienst: neuer Versuch in {} s ({}. Fehlschlag in Folge)", wait.as_secs_f32(), self.restarts.fails()));
    }

    /// Der AirPlay-Dienst hat sich beendet (Lese-Thread meldet Exited)
    fn on_bridge_exited(&mut self, why: &str) {
        self.settings.log(&format!("AirPlay-Dienst beendet: {why}"));
        // absichtlich beendet (z. B. Umstellung auf H.265, Neustart schon geplant) oder App wird beendet
        let planned = self.bridge.is_none() && self.restart_at.is_some();
        if !self.running || planned {
            return;
        }
        self.bridge = None;
        // ein gerade gespiegeltes Android-Handy hängt nicht am AirPlay-Dienst: nicht trennen
        if !self.android_on {
            self.on_disconnected();
        }
        self.schedule_bridge_restart();
        let note = self.restarts.notice().unwrap_or(tr("AirPlay-Dienst neu starten …", "Restarting AirPlay service …"));
        self.problem = Some(note.into());
        self.dirty = true;
    }

    unsafe fn wait(&self, timeout: u32) {
        // Nächstes gepuffertes Bild: genauen Wecker stellen
        if let Some(due) = self.next_due() {
            let now = qpc_ns();
            if due <= now {
                return;
            }
            let rel = -(((due - now) / 100) as i64).max(1); // 100-ns-Einheiten, negativ = relativ
            let _ = SetWaitableTimer(self.timer, &rel, 0, None, None, false);
            let _ = MsgWaitForMultipleObjects(Some(&[self.wake, self.timer]), false, timeout, QS_ALLINPUT);
            return;
        }
        let _ = MsgWaitForMultipleObjects(Some(&[self.wake]), false, timeout, QS_ALLINPUT);
    }

    /// Lauter (+) oder leiser (−), hebt „stumm“ auf
    fn change_volume(&mut self, by: f32) {
        self.volume = (self.volume + by).clamp(0.0, 1.0);
        self.muted = false;
        self.apply_volume();
    }

    fn apply_volume(&self) {
        self.player.set_volume(if self.muted { 0.0 } else { self.volume });
    }

    fn on_disconnected(&mut self) {
        // PIN bleibt stehen: das iPhone baut für die Eingabe eine neue Verbindung auf
        self.vq.clear();
        self.takt.getrennt();
        self.decoder = None;
        self.video = None;
        self.crop = None;
        self.last_size = (0, 0);
        self.media_mode = false;
        self.manual_rot = false;
        self.lage = None;
        self.vorbild = None;
        self.erkenner.leeren();
        self.connected = false;
        self.audio_session = false;
        self.client_name = None;
        self.stream_h265 = false;
        self.decoder_failed = false;
        self.dec_recovery.clear();
        self.silence.restart();
        self.paused = false;
        self.stalled = false;
        self.banner = None;
        self.player.flush();
        self.dirty = true;
    }

    /// Pause: aktuelles Bild einfrieren. Der Decoder schreibt immer in dieselbe Textur,
    /// darum wird das Bild für die Pause in eine eigene Textur kopiert.
    unsafe fn toggle_pause(&mut self) -> Result<()> {
        self.paused = !self.paused;
        if !self.paused {
            return Ok(()); // das nächste Bild vom Decoder ersetzt das eingefrorene
        }
        let Some(v) = &self.video else { return Ok(()) };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        v.texture.GetDesc(&mut desc);
        desc.BindFlags = D3D11_BIND_SHADER_RESOURCE.0 as u32;
        desc.MiscFlags = 0;
        desc.CPUAccessFlags = 0;
        desc.Usage = D3D11_USAGE_DEFAULT;
        let mut frozen = None;
        self.gfx.d3d.CreateTexture2D(&desc, None, Some(&mut frozen))?;
        let frozen = frozen.ok_or_else(|| Error::from(E_FAIL))?;
        self.gfx.d3d.GetImmediateContext()?.CopyResource(&frozen, &v.texture);
        let surface: IDXGISurface = frozen.cast()?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: desc.Format, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            ..Default::default()
        };
        let bitmap = self.gfx.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
        let (width, height, p3) = (v.width, v.height, v.p3);
        self.video = Some(Video { bitmap: bitmap.clone(), raw: bitmap, p3, texture: frozen, width, height });
        self.update_colors();
        Ok(())
    }

    /// Alle fälligen Bilder dekodieren (in Reihenfolge), das letzte zurückgeben
    unsafe fn drain_video(&mut self) -> Option<decoder::Frame> {
        let now = qpc_ns();
        let mut latest = None;
        while let Some((remote, arrival, _)) = self.vq.front() {
            let newest = self.vq.back().map_or(*arrival, |(_, a, _)| *a);
            if !self.takt.dran(*remote, *arrival, newest, now) {
                break;
            }
            let (_, _, data) = self.vq.pop_front().unwrap();
            if let Some(f) = self.decode_packet(&data) {
                latest = Some(f);
            }
        }
        latest
    }

    /// Wann das nächste Bild fällig ist (ns, QPC-Uhr)
    fn next_due(&self) -> Option<u64> {
        self.vq.front().map(|(r, a, _)| self.takt.zeigen_um(*r, *a))
    }

    /// Grafikkarte nicht mehr da (Treiber-Neustart)? Dann liegt ein Decoder-Fehler nicht am Videoformat.
    unsafe fn device_lost(&self) -> bool {
        self.gfx.d3d.GetDeviceRemovedReason().is_err()
    }

    unsafe fn decode_packet(&mut self, data: &[u8]) -> Option<decoder::Frame> {
        if self.decoder.is_none() {
            if self.decoder_failed {
                return None;
            }
            match decoder::Decoder::new(&self.gfx.d3d, self.stream_h265, self.stream_size) {
                Ok(mut d) => {
                    d.unknown_range(self.stream_h265 && !self.android_on);
                    self.settings.log(&format!(
                        "Decoder bereit ({}, Grafikkarte: {})",
                        if d.is_hevc() { "H.265" } else { "H.264" },
                        if d.hardware() { "ja" } else { "nein" }
                    ));
                    self.decoder = Some(d);
                }
                Err(_) if self.device_lost() => {
                    self.recover_graphics();
                    return None;
                }
                Err(e) => {
                    self.decoder_failed = true;
                    self.settings.log(&format!("Video-Decoder: {e}"));
                    if self.stream_h265 {
                        self.hevc_failed();
                    } else {
                        self.problem = Some(format!("Video-Decoder: {e}"));
                    }
                    return None;
                }
            }
        }
        let dec = self.decoder.as_mut()?;
        self.decoder_used = true;
        let data = self.dec_recovery.prepare(data, self.stream_h265);
        let decoded = dec.decode(&data);
        if self.silence.packet(Instant::now(), matches!(decoded, Ok(Some(_)))) && !self.device_lost() {
            self.no_picture();
            return None;
        }
        match decoded {
            Ok(Some(f)) => {
                self.dec_recovery.frame();
                Some(f)
            }
            Ok(None) => None,
            Err(_) if self.device_lost() => {
                self.recover_graphics();
                None
            }
            Err(e) => {
                self.settings.log(&format!("Dekodierfehler: {e}"));
                if self.dec_recovery.error(Instant::now()) {
                    // nur noch Fehler, kein Bild: Decoder beim nächsten Paket frisch anlegen
                    self.settings.log("Decoder hängt (seit Sekunden nur Fehler), wird neu angelegt");
                    self.decoder = None;
                    if let Some(a) = self.android.as_ref().filter(|_| self.android_on) {
                        a.refresh(); // gleich ein Schlüsselbild holen
                    }
                }
                None
            }
        }
    }

    /// H.265 lässt sich hier nicht abspielen: automatisch auf H.264 zurück
    fn hevc_failed(&mut self) {
        self.settings.log("H.265 geht nicht, weiter mit H.264");
        self.hevc_broken = true;
        if self.android_on {
            // das Handy schickt gleich H.264, ohne die Verbindung zu trennen
            if let Some(a) = &self.android {
                a.set_options(self.settings.fps, android_size(&self.settings), false);
            }
            self.h265_check = true; // den AirPlay-Dienst danach ohne H.265 neu starten
            return;
        }
        // Dienst ohne H.265 neu starten, das iPhone verbindet dann mit H.264 neu
        self.restart_at = Some(Instant::now() + Duration::from_millis(300));
        self.bridge = None;
        self.on_disconnected();
        self.pair_note = Some((
            ui::WaitIcon::Warning,
            tr("H.265 geht hier nicht", "H.265 does not work here").into(),
            tr("Es wird H.264 benutzt. Bitte am Gerät neu verbinden.", "Using H.264 instead. Please reconnect on your device.").into(),
            Instant::now(),
        ));
    }

    /// Seit Sekunden kommen Videodaten, aber kein Bild: neues Schlüsselbild besorgen
    fn no_picture(&mut self) {
        self.settings.log("Videodaten ohne Bild, Verbindung wird neu aufgebaut");
        if self.stream_h265 && self.video.is_none() {
            // von Anfang an kein Bild: Der H.265-Decoder taugt hier nichts, meldet es aber nicht
            return self.hevc_failed();
        }
        if self.android_on {
            self.vq.clear();
            self.decoder = None;
            if let Some(a) = &self.android {
                a.refresh();
            }
            return;
        }
        // Das iPhone schickt nur am Anfang ein Schlüsselbild: Verbindung trennen, damit es neu beginnt
        self.bridge = None;
        self.on_disconnected();
        self.restart_at = Some(Instant::now() + Duration::from_millis(300));
        self.pair_note = Some((
            ui::WaitIcon::Warning,
            tr("Es kam kein Bild an", "No picture arrived").into(),
            tr("Bitte am Gerät neu verbinden.", "Please reconnect on your device.").into(),
            Instant::now(),
        ));
    }

    /// Ereignisse vom iPhone abarbeiten. Gibt zurück, ob ein neues Bild da ist.
    unsafe fn process_events(&mut self) -> Result<bool> {
        let mut latest: Option<decoder::Frame> = None;
        while let Ok((gen, ev)) = self.events.try_recv() {
            let from_android = gen == ANDROID_GEN;
            if gen != self.generation && !from_android {
                continue;
            }
            self.dirty = true;
            // Immer nur ein Handy: Android und iPhone sollen sich nicht gegenseitig ins Bild funken
            if from_android {
                match &ev {
                    airplay::Event::Notice(_) => {}
                    airplay::Event::Client { name, .. } if self.connected && !self.android_on => {
                        // kommt von selbst wieder, sobald das iPhone fertig ist (siehe `hold` in housekeeping)
                        self.settings.log(&format!("Android-Handy {name} wartet: iPhone spiegelt gerade"));
                        continue;
                    }
                    airplay::Event::Client { .. } => {
                        self.set_android(true);
                        self.pair_qr = None;
                    }
                    // Nachzügler eines getrennten oder wartenden Handys
                    _ if !self.android_on => continue,
                    airplay::Event::Disconnected => self.set_android(false),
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
                        | airplay::Event::Stall(_)
                )
            {
                match ev {
                    airplay::Event::Client { .. } | airplay::Event::Video { .. } => self.iphone_waiting = true,
                    airplay::Event::Disconnected => self.iphone_waiting = false,
                    _ => {}
                }
                continue; // iPhone während Android-Spiegelung ignorieren
            }
            match ev {
                airplay::Event::Notice(n) => {
                    self.notice = n.filter(|t| !t.is_empty());
                    // Koppeln fertig? Ergebnis anzeigen, QR-Code weg
                    if let Some(a) = &self.android {
                        match a.pairing() {
                            android::Pairing::Done(t) | android::Pairing::Failed(t) => {
                                self.settings.log(&format!("Android: {t}"));
                                self.pair_note = Some((ui::WaitIcon::Android, tr("Android kabellos", "Android wireless").into(), t, Instant::now()));
                                self.pair_qr = None;
                                a.cancel_pairing();
                            }
                            android::Pairing::None => self.pair_qr = None,
                            android::Pairing::Waiting { .. } => {}
                        }
                    }
                }
                airplay::Event::Ready(n) => {
                    self.problem = None;
                    self.shown_name = n;
                    let shown = self.shown_name().to_string();
                    if let Some(m) = self.menu.as_mut() {
                        m.airplay_name = shown;
                    }
                }
                airplay::Event::NeedH265 => {
                    // Das iPhone schickt kein H.264 (z. B. per USB-Kabel ab iOS 27), der Dienst bot H.265 nicht an:
                    // ohne Bild bricht das iPhone nach ~30 s ab. Gleich trennen und mit H.265 neu starten.
                    let can = !self.hevc_broken && decoder::hevc_available();
                    if can && !self.bridge_h265 {
                        self.settings.log("iPhone verlangt H.265, AirPlay-Dienst startet mit H.265 neu");
                        self.want_h265 = true;
                        self.pair_note = Some((
                            ui::WaitIcon::Warning,
                            tr("Umstellung auf H.265", "Switching to H.265").into(),
                            tr("Das iPhone schickt H.265. Bitte am iPhone neu verbinden.", "The iPhone sends H.265. Please reconnect on the iPhone.").into(),
                            Instant::now(),
                        ));
                    } else {
                        self.settings.log(if self.hevc_broken {
                            "iPhone verlangt H.265, das lässt sich auf diesem PC nicht abspielen"
                        } else {
                            "iPhone verlangt H.265, aber die HEVC-Videoerweiterung fehlt"
                        });
                        self.need_hevc = true;
                    }
                    self.bridge = None;
                    self.on_disconnected();
                    self.restart_at = Some(Instant::now() + Duration::from_millis(300));
                }
                airplay::Event::Link(l) => {
                    self.settings.log(match l {
                        airplay::Link::Usb => "Verbindung über USB-Kabel (Persönlicher Hotspot)",
                        airplay::Link::Network => "Verbindung über WLAN/LAN",
                        airplay::Link::Unplugged => "USB-Kabel abgezogen oder Hotspot aus",
                    });
                    self.link = Some(l);
                }
                airplay::Event::Connected => self.connected = true,
                airplay::Event::Turned(l) => {
                    self.lage = Some(l);
                    self.update_side()?;
                }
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
                    // Verbindung während einer Funkstille verloren: Hinweis zum erneuten Verbinden zeigen
                    let lost = self.stalled.then(|| self.client_name.clone().unwrap_or_else(|| "iPhone".into()));
                    self.on_disconnected();
                    if let Some(who) = lost {
                        self.settings.log("Verbindung verloren, warte auf neue Verbindung");
                        self.lost = Some((who, Instant::now()));
                        self.lost_android = from_android;
                    }
                }
                airplay::Event::Reset => {
                    self.vq.clear();
                    self.takt.neuer_strom();
                    self.decoder = None;
                    self.video = None;
                }
                airplay::Event::Pin(p) => self.pin = Some((p, Instant::now())),
                airplay::Event::Client { model, name, .. } => {
                    self.settings.log(&format!("{}: {name} ({model})", if from_android { "Handy" } else { "Gerät" }));
                    self.lost = None;
                    // iPhone verbindet sich: offenes Android-Koppeln nicht im Vordergrund stehen lassen
                    if !from_android && self.pair_qr.is_some() {
                        self.cancel_pairing();
                    }
                    self.client_name = Some(name);
                    self.connect_at = Some(Instant::now());
                    // Decoder schon jetzt anlegen, nicht erst beim ersten Bild (spart Zeit beim Verbinden).
                    // Der für H.265 braucht die Bildgröße und entsteht darum erst, wenn sie bekannt ist.
                    let h265 = if from_android { self.android_h265() } else { self.bridge_h265 };
                    if self.decoder.is_none() && !h265 {
                        if let Ok(d) = decoder::Decoder::new_h264(&self.gfx.d3d) {
                            self.decoder = Some(d);
                            self.decoder_used = false;
                        }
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
                    self.set_shape(shape)?;
                }
                airplay::Event::Codec { h265, width, height } => {
                    self.need_hevc = false;
                    self.stream_size = (width as u32, height as u32);
                    self.decoder_failed = false;
                    self.silence.restart();
                    self.settings.log(if h265 { "Videoformat: H.265" } else { "Videoformat: H.264" });
                    if h265 != self.stream_h265 {
                        self.vq.clear(); // Rest des alten Stroms, der neue Decoder kann damit nichts anfangen
                        self.dec_recovery.clear();
                    }
                    self.stream_h265 = h265;
                    let fits = self.decoder.as_ref().is_some_and(|d| d.is_hevc() == h265);
                    if !fits || self.decoder_used {
                        // neuer Videostrom: frischen Decoder sofort bereitstellen
                        // (der beim Verbinden vorbereitete bleibt, wenn er noch unbenutzt ist und passt)
                        self.decoder = decoder::Decoder::new(&self.gfx.d3d, h265, self.stream_size).ok();
                        self.decoder_used = false;
                    }
                    if let Some(d) = self.decoder.as_mut() {
                        d.unknown_range(h265 && !self.android_on);
                    }
                }
                airplay::Event::Video { data, arrival_ns, remote_ns } => {
                    if self.net_last != 0 && arrival_ns > self.net_last {
                        self.net_gap = self.net_gap.max((arrival_ns - self.net_last) as f32 / 1e6);
                    }
                    self.net_last = arrival_ns;
                    // Falls die Uhren nicht zusammenpassen: Empfangszeit hier in der App nehmen
                    let now = qpc_ns();
                    let arrival = if now.abs_diff(arrival_ns) > 2_000_000_000 { now } else { arrival_ns };
                    self.takt.glaettung(airplay::takt::Glaettung::aus_zahl(self.settings.smooth));
                    self.takt.angekommen(arrival, remote_ns);
                    self.net_frames += 1;
                    self.net_bytes += data.len() as u64;
                    self.vq.push_back((remote_ns, arrival, data));
                }
                airplay::Event::Volume(v) => {
                    // „lautlos“ am Gerät nur als stumm merken: sonst bliebe auch der nächste Start ohne Ton
                    self.muted = v <= 0.0;
                    if !self.muted {
                        self.volume = v;
                    }
                    self.apply_volume();
                }
                airplay::Event::Exited(why) => self.on_bridge_exited(&why),
            }
        }
        if self.pair_note.as_ref().is_some_and(|(_, _, _, t)| t.elapsed() > Duration::from_secs(10)) {
            self.pair_note = None;
            self.dirty = true;
        }
        // PIN nach 2 Minuten ausblenden
        if matches!(&self.pin, Some((_, t)) if t.elapsed() > Duration::from_secs(120)) {
            self.pin = None;
            self.dirty = true;
        }
        if let Some(f) = self.drain_video() {
            latest = Some(f);
        }
        let Some(frame) = latest else { return Ok(false) };
        if let Some(t) = self.connect_at.take() {
            self.settings.log(&format!("Erstes Bild {} ms nach der Verbindungsanfrage", t.elapsed().as_millis()));
        }
        self.pin = None;
        self.connected = true;
        self.lost = None;
        // erstes Bild: Einrichtungshilfe hat ihren Zweck erfüllt
        if self.menu.as_ref().is_some_and(|m| m.page == 2) {
            self.close_menu();
        }
        self.count_frame();
        self.show_frame(frame)?;
        Ok(!self.paused)
    }

    /// Farben des aktuellen Bildes anpassen (nach jedem neuen Bild und nach dem Umschalten in den Einstellungen).
    /// Klappt es nicht, bleibt das Bild unverändert sichtbar.
    unsafe fn update_colors(&mut self) {
        let Some(v) = self.video.as_mut() else { return };
        let look = decoder::Look { vivid: self.settings.vivid && !self.color_failed, p3: v.p3 && !self.color_failed };
        match self.gfx.farbe.apply(&self.gfx.dc, &v.raw, v.width, v.height, look) {
            Ok(b) => v.bitmap = b,
            Err(e) => {
                v.bitmap = v.raw.clone();
                if !self.device_lost() {
                    self.color_failed = true;
                    self.settings.log(&format!("Farben anpassen geht nicht, Bild bleibt unverändert: {e}"));
                }
            }
        }
    }

    unsafe fn show_frame(&mut self, f: decoder::Frame) -> Result<()> {
        if self.paused && self.video.is_some() {
            return Ok(()); // Pause: letztes Bild stehen lassen
        }
        let reuse = matches!(&self.video, Some(v) if v.texture == f.texture);
        if self.vorbild.as_ref().is_some_and(|v| !self.dreh.laeuft() && v.seit.elapsed() > Duration::from_millis(500)) {
            self.vorbild = None;
        }
        if let Some(v) = self.video.as_ref().filter(|v| (v.width, v.height) != (f.width, f.height)) {
            self.vorbild = Some(Vorbild {
                bitmap: v.bitmap.clone(),
                width: v.width,
                height: v.height,
                crop: self.crop,
                landscape: self.landscape,
                turn: self.turn,
                seit: Instant::now(),
            });
        }
        if !reuse {
            let surface: IDXGISurface = f.texture.cast()?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                ..Default::default()
            };
            let bitmap = self.gfx.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.video = Some(Video { bitmap: bitmap.clone(), raw: bitmap, p3: f.p3, texture: f.texture.clone(), width: f.width, height: f.height });
        }
        self.update_colors();
        // Lage und Form aus dem Bild ableiten.
        // Nur ein Hochformat-Bild verrät die echte Bildschirmform des iPhones. Ein Querformat-Bild
        // zählt nur dann als „Handy gedreht“, wenn es dieselbe Form hat. Andere Querformate
        // (z. B. Fotos/Videos, die iOS formatfüllend schickt) werden ohne Drehen eingepasst.
        let landscape = f.width > f.height;
        let aspect = f.width.max(f.height) as f32 / f.width.min(f.height).max(1) as f32;
        if self.last_size != (f.width, f.height) {
            self.last_size = (f.width, f.height);
            self.settings.log(&format!("Bildgröße {}x{} (Form {:.3}, Rahmen {:.3})", f.width, f.height, aspect, self.shape.aspect));
            if let Some(d) = &self.decoder {
                self.settings.log(&format!("Farben im Video: {}", d.colors()));
            }
        }
        let faltbar = self.shape.model.and_then(|m| m.innen.map(|i| (m.aussen.aspect(), i.aspect())));
        if let Some((ao, ai)) = faltbar {
            // Faltbares iPhone: am Bildformat erkennen, ob es zu- oder aufgeklappt ist
            let inner = (aspect - ai).abs() < (aspect - ao).abs();
            let soll = if inner { ai } else { ao };
            if (aspect - soll).abs() < 0.03 && (inner != self.shape.inner || (aspect - self.shape.aspect).abs() > 0.005) {
                self.settings.log(if inner { "iPhone aufgeklappt" } else { "iPhone zugeklappt" });
                self.set_shape(Shape { inner, aspect, ..self.shape })?;
            }
        } else if self.shape.style.is_ipad() {
            if let Some(aspect) = modelle::ipad_form(self.shape.model, self.shape.aspect, aspect) {
                self.set_shape(Shape { aspect, ..self.shape })?;
            }
        } else if !landscape && aspect > 1.6 && (aspect - self.shape.aspect).abs() > 0.01 {
            self.set_shape(Shape { aspect, ..self.shape })?;
        }
        let tol = if faltbar.is_some() || self.shape.style.is_ipad() { modelle::FORM_TOL_ENG } else { 0.06 };
        let phone_shape = (aspect - self.shape.aspect).abs() < tol;
        if phone_shape != !self.media_mode {
            self.dirty = true;
        }
        self.media_mode = !phone_shape;
        if phone_shape {
            self.manual_rot = false;
            self.crop = None;
            self.crop_at = None;
            if landscape != self.landscape {
                self.turned(landscape, f.width, f.height)?; // automatische Dreh-Animation
            } else {
                self.watch_turn(f.width, f.height)?;
            }
        } else {
            // Foto-/Video-Modus: nicht drehen, schwarze Ränder abschneiden und groß anzeigen
            // Anfangs schnell (Ergebnis kommt eine Runde später), danach alle 300 ms
            let every = if self.crop.is_none() { 30 } else { 300 };
            let due = self.crop_at.is_none_or(|t| t.elapsed() > Duration::from_millis(every));
            if due {
                self.crop_at = Some(Instant::now());
                let tex = f.texture.clone();
                match self.detect_crop(&tex, f.width, f.height) {
                    Ok(c) => self.crop = c,
                    Err(e) => self.settings.log(&format!("Ausschnitt-Erkennung: {e}")),
                }
            }
            // Das iPhone verrät in diesem Modus nicht, wie es gehalten wird. Darum richtet sich
            // der Rahmen nach dem Inhalt: Querformat-Foto → quer, Hochformat-Foto → hochkant.
            if self.settings.media_rotate && !self.manual_rot {
                if let Some([_, _, cw, ch]) = self.crop {
                    let r = cw / ch.max(1.0);
                    let want = if r > 1.15 { Some(true) } else if r < 0.87 { Some(false) } else { None };
                    if let Some(want) = want {
                        if want != self.landscape {
                            self.rotate_to(want)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Ein Bild wird gezeigt (Bilder, die gemeinsam zu spät kamen, zählen nur einmal)
    fn count_frame(&mut self) {
        let now = Instant::now();
        if let Some(prev) = self.stat_last {
            self.stat_gap = self.stat_gap.max(now.duration_since(prev).as_secs_f32() * 1000.0);
        }
        self.stat_last = Some(now);
        self.stat_frames += 1;
        self.perf.frame(now);
        let el = self.stat_start.elapsed().as_secs_f32();
        if el >= 10.0 {
            self.settings.log(&format!(
                "Bildrate {:.0}/s (empfangen {:.0}/s, {:.1} Mbit/s), größte Lücke {:.0} ms (davon Netz/iPhone: {:.0} ms), Puffer {:.0} ms",
                self.stat_frames as f32 / el,
                self.net_frames as f32 / el,
                self.net_bytes as f32 * 8.0 / 1e6 / el,
                self.stat_gap,
                self.net_gap,
                self.takt.puffer_ns() as f64 / 1e6
            ));
            self.net_gap = 0.0;
            self.net_frames = 0;
            self.net_bytes = 0;
            self.stat_start = now;
            self.stat_frames = 0;
            self.stat_gap = 0.0;
        }
    }

    /// Sucht im Bild den Bereich ohne schwarze Ränder (Foto-Modus von iOS).
    /// Ohne Warten auf die Grafikkarte: Diesmal wird das Bild nur kopiert, ausgewertet wird
    /// die Kopie beim nächsten Aufruf. So ruckelt das Bild beim Erkennen nicht.
    unsafe fn detect_crop(&mut self, tex: &ID3D11Texture2D, w: u32, h: u32) -> Result<Option<[f32; 4]>> {
        let ctx = self.gfx.d3d.GetImmediateContext()?;
        let mut result = self.crop;
        if self.crop_pending {
            if let Some((staging, sw, sh)) = &self.staging {
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                match ctx.Map(staging, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut m)) {
                    Ok(()) => {
                        let (sw, sh) = (*sw, *sh);
                        let found = scan_content(m.pData as *const u8, m.RowPitch, sw, sh);
                        ctx.Unmap(staging, 0);
                        self.crop_pending = false;
                        if (sw, sh) == (w, h) {
                            if let Some(c) = found {
                                // kleine Schwankungen ignorieren, damit das Bild nicht zittert
                                let steady = self.crop.is_some_and(|old| old.iter().zip(c.iter()).all(|(a, b)| (a - b).abs() < 8.0));
                                if !steady {
                                    result = Some(c);
                                }
                            }
                        }
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => return Ok(self.crop),
                    Err(e) => {
                        self.crop_pending = false;
                        return Err(e);
                    }
                }
            } else {
                self.crop_pending = false;
            }
        }
        if !matches!(&self.staging, Some((_, sw, sh)) if *sw == w && *sh == h) {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            desc.MipLevels = 1;
            desc.ArraySize = 1;
            let mut st = None;
            self.gfx.d3d.CreateTexture2D(&desc, None, Some(&mut st))?;
            self.staging = st.map(|t| (t, w, h));
        }
        if let Some((staging, _, _)) = &self.staging {
            ctx.CopyResource(staging, tex);
            self.crop_pending = true;
        }
        Ok(result)
    }

    /// Handy nie größer als der Bildschirm (Arbeitsfläche) werden lassen
    unsafe fn clamp_to_screen(&mut self) {
        let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return;
        }
        let max_h = (mi.rcWork.bottom - mi.rcWork.top) as f32;
        let max_w = (mi.rcWork.right - mi.rcWork.left) as f32;
        let max = Layout::phone_w_from_window(self.scale, max_w, max_h, self.shape.ratio(), self.landscape);
        if self.phone_w > max {
            self.phone_w = max.max(90.0 * self.scale);
        }
    }

    /// Neue Gehäuseform: Handyhöhe bleibt gleich, Fenster passt sich an.
    unsafe fn set_shape(&mut self, shape: Shape) -> Result<()> {
        let same_model = shape.model.map(|m| m.name) == self.shape.model.map(|m| m.name);
        if shape.style == self.shape.style && same_model && shape.inner == self.shape.inner && (shape.aspect - self.shape.aspect).abs() < 0.001 {
            // nur die Farbe hat sich geändert: kein neues Fenstermaß nötig
            self.shape = shape;
            self.dirty = true;
            LAYOUT.with(|l| l.set(Some(self.layout())));
            return Ok(());
        }
        let fold_switch = same_model && shape.inner != self.shape.inner;
        if fold_switch {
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
            self.resize_mini()?;
        } else if !self.fullscreen && !self.present && !self.dreh.laeuft() {
            let (w, h) = self.window_size_for(self.landscape);
            self.resize_window_centered(w, h)?;
        } else {
            LAYOUT.with(|l| l.set(Some(self.layout())));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Fensterprozedur
// ---------------------------------------------------------------------------

/// Gerade gehaltene Umschalttasten (Strg, Umschalt, Alt) als Bits
unsafe fn key_mods() -> u8 {
    let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
    (if down(VK_CONTROL) { settings::MOD_CTRL } else { 0 })
        | (if down(VK_SHIFT) { settings::MOD_SHIFT } else { 0 })
        | (if down(VK_MENU) { settings::MOD_ALT } else { 0 })
}

/// WM_KEYDOWN / WM_SYSKEYDOWN: Taste war schon gedrückt (automatische Wiederholung, lparam Bit 30)
fn key_repeat(lparam: LPARAM) -> bool {
    lparam.0 & (1 << 30) != 0
}

fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCALCSIZE if wparam.0 != 0 => LRESULT(0),
            WM_NCHITTEST => {
                let (sx, sy) = lparam_xy(lparam);
                let mut pt = POINT { x: sx, y: sy };
                let _ = ScreenToClient(hwnd, &mut pt);
                let hit = LAYOUT.with(|l| l.get()).map(|l| l.hit_test(pt.x as f32, pt.y as f32));
                LRESULT(match hit {
                    Some(ui::Hit::Caption) => HTCAPTION,
                    // Größe ändern machen wir selbst (WM_LBUTTONDOWN): Das rahmenlose Fenster hat
                    // keinen Systemrahmen, Windows würde HTLEFT/HTRIGHT … sonst ignorieren.
                    Some(ui::Hit::Resize(_)) => HTCLIENT,
                    _ => HTCLIENT,
                } as isize)
            }
            WM_NCLBUTTONDOWN if wparam.0 == HTCAPTION as usize => {
                let (mut p, mut r) = (POINT::default(), RECT::default());
                if GetCursorPos(&mut p).is_err() || GetWindowRect(hwnd, &mut r).is_err() {
                    return DefWindowProcW(hwnd, msg, wparam, lparam);
                }
                let _ = SetForegroundWindow(hwnd);
                DRAG.with(|d| d.set(Some(Drag::new(p, &r))));
                SetCapture(hwnd);
                LRESULT(0)
            }
            WM_MOUSEMOVE if DRAG.with(|d| d.get()).is_some() => {
                const MK_LBUTTON: usize = 0x0001;
                if wparam.0 & MK_LBUTTON == 0 {
                    // Loslassen verpasst: Verschieben beenden
                    let _ = ReleaseCapture();
                    push(Input::MoveEnd);
                    return LRESULT(0);
                }
                let (mut p, mut r) = (POINT::default(), RECT::default());
                if let (Some(mut d), true) = (DRAG.with(|d| d.get()), GetCursorPos(&mut p).is_ok() && GetWindowRect(hwnd, &mut r).is_ok()) {
                    if !d.moved && (p.x - d.start.x).abs() < GetSystemMetrics(SM_CXDRAG) && (p.y - d.start.y).abs() < GetSystemMetrics(SM_CYDRAG) {
                        return LRESULT(0);
                    }
                    d.moved = true;
                    DRAG.with(|c| c.set(Some(d)));
                    let (x, y) = d.target(p, &r);
                    let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP if DRAG.with(|d| d.get()).is_some() => {
                let moved = DRAG.with(|d| d.take()).is_some_and(|d| d.moved);
                let _ = ReleaseCapture();
                if moved {
                    push(Input::MoveEnd);
                }
                LRESULT(0)
            }
            WM_NCLBUTTONDBLCLK => {
                push(Input::DoubleClickPhone);
                LRESULT(0)
            }
            WM_SIZING => {
                // Falls Windows selbst die Größe ändert: Handyform festhalten.
                if let Some(l) = LAYOUT.with(|l| l.get()) {
                    if !l.fullscreen && !l.present {
                        fit_rect(&l, wparam.0 as u32, false, &mut *(lparam.0 as *mut RECT)); // auch im Mini-Modus
                    }
                }
                LRESULT(1)
            }
            WM_WINDOWPOSCHANGING => {
                // Fenster verlässt gleich den minimierten Zustand (auch Tray, Alt + Tab, zweite Instanz):
                // Inhalt ausblenden, bevor Windows es wieder zeigt. 0x8000 = SWP_STATECHANGED (undokumentiert);
                // ein Verschieben im minimierten Zustand kommt praktisch nur beim Wiederherstellen vor.
                // Fehlalarm ist harmlos: die Hauptschleife macht ein minimiertes Fenster wieder sichtbar.
                if IsIconic(hwnd).as_bool() {
                    let wp = &*(lparam.0 as *const WINDOWPOS);
                    if wp.flags.0 & 0x8000 != 0 || wp.flags.0 & SWP_NOMOVE.0 == 0 {
                        hide_for_restore();
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_SIZE => {
                let w = (lparam.0 & 0xFFFF) as u32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                if wparam.0 as u32 != SIZE_MINIMIZED {
                    let _ = (w, h);
                    push(Input::Resized);
                }
                LRESULT(0)
            }
            WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT && cursor_hidden() => {
                // Präsentationsmodus: Mauszeiger bleibt weg, bis sich die Maus bewegt
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                if CURSOR_HIDDEN.with(|c| c.get()).is_some_and(|p| p.x == pt.x && p.y == pt.y) {
                    SetCursor(None);
                    LRESULT(1)
                } else {
                    CURSOR_HIDDEN.with(|c| c.set(None));
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT => {
                // Größen-Pfeile an Kanten und Ecken des Handys
                let edge = RESIZE.with(|r| r.get()).map(|r| r.0).or_else(|| {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = ScreenToClient(hwnd, &mut pt);
                    match LAYOUT.with(|l| l.get()).map(|l| l.hit_test(pt.x as f32, pt.y as f32)) {
                        Some(ui::Hit::Resize(e)) => Some(e),
                        _ => None,
                    }
                });
                match edge.and_then(|e| LoadCursorW(None, resize_cursor(e)).ok()) {
                    Some(c) => {
                        SetCursor(Some(c));
                        LRESULT(1)
                    }
                    None => DefWindowProcW(hwnd, msg, wparam, lparam),
                }
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_xy(lparam);
                if let Some(l) = LAYOUT.with(|l| l.get()) {
                    if let ui::Hit::Resize(e) = l.hit_test(x as f32, y as f32) {
                        let mut r = RECT::default();
                        let mut p = POINT::default();
                        if GetWindowRect(hwnd, &mut r).is_ok() && GetCursorPos(&mut p).is_ok() {
                            if !l.mini {
                                // sehr großes Handy: Fenster hat oben/unten weniger Rand, gerechnet wird mit dem vollen
                                let voll = Layout::window_size(l.scale, l.phone_w, l.shape.ratio(), l.landscape).1.round() as i32;
                                let fehlt = (voll - (r.bottom - r.top)).max(0);
                                r.top -= fehlt / 2;
                                r.bottom += fehlt - fehlt / 2;
                            }
                            RESIZE.with(|c| c.set(Some((e, p, r))));
                            SetCapture(hwnd);
                            return LRESULT(0);
                        }
                    }
                }
                push(Input::Down(x as f32, y as f32));
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_MOUSEMOVE if RESIZE.with(|r| r.get()).is_some() => {
                if let (Some((e, p0, r0)), Some(l)) = (RESIZE.with(|r| r.get()), LAYOUT.with(|l| l.get())) {
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    let (dx, dy) = (p.x - p0.x, p.y - p0.y);
                    let mut r = r0;
                    if e & 1 != 0 { r.left += dx; }
                    if e & 2 != 0 { r.right += dx; }
                    if e & 4 != 0 { r.top += dy; }
                    if e & 8 != 0 { r.bottom += dy; }
                    let (w0, h0) = ((r0.right - r0.left).max(1) as f32, (r0.bottom - r0.top).max(1) as f32);
                    let by_height = (dy.abs() as f32 / h0) > (dx.abs() as f32 / w0);
                    fit_rect(&l, wmsz(e), by_height, &mut r);
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP if RESIZE.with(|r| r.get()).is_some() => {
                RESIZE.with(|r| r.set(None));
                let _ = ReleaseCapture();
                push(Input::Resized);
                push(Input::MoveEnd);
                LRESULT(0)
            }
            WM_EXITSIZEMOVE => {
                push(Input::MoveEnd);
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                DRAG.with(|d| d.set(None));
                RESIZE.with(|r| r.set(None));
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                if let Some(p) = CURSOR_HIDDEN.with(|c| c.get()) {
                    // Maus bewegt: Zeiger wieder zeigen
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() && (pt.x != p.x || pt.y != p.y) {
                        show_cursor();
                    }
                }
                if !TRACKING.with(|t| t.get()) {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    TRACKING.with(|t| t.set(true));
                }
                let (x, y) = lparam_xy(lparam);
                push(Input::MouseMove(x as f32, y as f32));
                LRESULT(0)
            }
            WM_NCMOUSEMOVE => {
                // Über dem Handy (HTCAPTION) kommen Nicht-Client-Nachrichten.
                let (sx, sy) = lparam_xy(lparam);
                let mut pt = POINT { x: sx, y: sy };
                let _ = ScreenToClient(hwnd, &mut pt);
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                push(Input::MouseMove(pt.x as f32, pt.y as f32));
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                TRACKING.with(|t| t.set(false));
                // Prüfen, ob die Maus wirklich draußen ist (Wechsel Client <-> Nicht-Client).
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                if WindowFromPoint(pt) != hwnd {
                    push(Input::MouseLeave);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_xy(lparam);
                push(Input::Click(x as f32, y as f32));
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                let (x, y) = lparam_xy(lparam);
                let on_phone = LAYOUT
                    .with(|l| l.get())
                    .map(|l| l.fullscreen && !l.menu && l.button_at(x as f32, y as f32).is_none())
                    .unwrap_or(false);
                if on_phone {
                    push(Input::DoubleClickPhone);
                } else {
                    // schneller zweiter Klick auf einen Knopf zählt wie ein normaler
                    push(Input::Down(x as f32, y as f32));
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let (sx, sy) = lparam_xy(lparam);
                let mut pt = POINT { x: sx, y: sy };
                let _ = ScreenToClient(hwnd, &mut pt);
                let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
                push(Input::Wheel(pt.x as f32, pt.y as f32, delta, wparam.0 & 0x0008 != 0));
                LRESULT(0)
            }
            WM_KEYDOWN => {
                push(Input::Key(wparam.0 as u16, key_mods(), key_repeat(lparam)));
                LRESULT(0)
            }
            WM_SYSKEYDOWN => {
                // Alt + Taste (und F10): für eigene Tastenkürzel melden, Windows behält Alt+F4 / Alt+Leertaste
                push(Input::Key(wparam.0 as u16, key_mods(), key_repeat(lparam)));
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_SYSCHAR if wparam.0 != 0x20 => LRESULT(0), // kein Warnton bei Alt + Buchstabe
            // Alt allein / F10 öffnet sonst das unsichtbare Systemmenü und schluckt die nächste Taste
            WM_SYSCOMMAND if (wparam.0 & 0xFFF0) == SC_KEYMENU as usize && lparam.0 == 0 => LRESULT(0),
            // Minimieren über Taskleiste / Fenstermenü: selbst minimieren (mit Animation), sonst wie bisher
            WM_SYSCOMMAND if (wparam.0 & 0xFFF0) == SC_MINIMIZE as usize && !IsIconic(hwnd).as_bool() && window_animations() => {
                push(Input::Minimize);
                LRESULT(0)
            }
            // Wiederherstellen per Taskleiste / Fenstermenü: Inhalt schon jetzt ausblenden (danach weich einblenden)
            WM_SYSCOMMAND if (wparam.0 & 0xFFF0) == SC_RESTORE as usize && IsIconic(hwnd).as_bool() => {
                hide_for_restore();
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CHAR => {
                push(Input::Char(wparam.0 as u16));
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                push(Input::DisplayChanged);
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_DPICHANGED => {
                let dpi = (wparam.0 & 0xFFFF) as u32;
                let r = *(lparam.0 as *const RECT);
                push(Input::DpiChanged(dpi, r));
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                let mini = LAYOUT.with(|l| l.get()).is_some_and(|l| l.mini);
                mmi.ptMinTrackSize = if mini { POINT { x: 48, y: 48 } } else { POINT { x: 160, y: 200 } };
                // beim Drehen kann das (durchsichtige) Fenster kurz größer sein als der Bildschirm
                mmi.ptMaxTrackSize = POINT { x: 16384, y: 16384 };
                LRESULT(0)
            }
            WM_CLOSE => {
                push(Input::Close);
                LRESULT(0)
            }
            WM_TRAY => {
                match (lparam.0 & 0xFFFF) as u32 {
                    WM_LBUTTONUP => push(Input::TrayShow),
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let items = vec![
                            (tr("Anzeigen", "Show"), TRAY_SHOW),
                            (tr("Einstellungen", "Settings"), TRAY_SETTINGS),
                            ("", 0),
                            (tr("Beenden", "Quit"), TRAY_QUIT),
                        ];
                        tray::open_menu(hwnd, WM_TRAY_CHOICE, items);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_TRAY_CHOICE => {
                match wparam.0 {
                    TRAY_SHOW => push(Input::TrayShow),
                    TRAY_SETTINGS => push(Input::TraySettings),
                    TRAY_QUIT => push(Input::Close),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            m if m != 0 && m == TASKBAR_MSG.with(|t| t.get()) => {
                push(Input::TrayReadd);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}


/// Rahmen für eine Modellkennung: exakte Maße und gespeicherte Farbe, sonst Bauform aus der Kennung.
fn model_shape(id: &str, settings: &Settings, aspect: f32) -> Shape {
    match modelle::finden(id) {
        Some(m) => {
            let color = settings
                .color_for(id)
                .and_then(|name| m.farben.iter().find(|f| f.name == name))
                .or(m.farben.first())
                .copied();
            Shape { style: m.style, aspect: m.aussen.aspect(), model: Some(m), android: None, inner: false, color }
        }
        None => {
            let style = Style::from_model(id);
            Shape { style, aspect: modelle::start_form(style, aspect), model: None, android: modelle::Android::aus_kennung(id), inner: false, color: None }
        }
    }
}

/// Bereich mit Inhalt (nicht fast schwarz) in einem BGRA-Bild suchen: [x, y, Breite, Höhe]
unsafe fn scan_content(base: *const u8, pitch: u32, w: u32, h: u32) -> Option<[f32; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for y in (0..h).step_by(3) {
        let row = base.add((y * pitch) as usize);
        for x in (0..w).step_by(3) {
            let p = row.add((x * 4) as usize);
            if *p > 18 || *p.add(1) > 18 || *p.add(2) > 18 {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    if x0 == u32::MAX || x1 <= x0 + 16 || y1 <= y0 + 16 {
        return None; // (fast) schwarz: bisherigen Ausschnitt beibehalten
    }
    Some([x0 as f32, y0 as f32, (x1 + 3).min(w) as f32 - x0 as f32, (y1 + 3).min(h) as f32 - y0 as f32])
}

/// Name eines Tastenkürzels für die Anzeige, z. B. „Strg + Umschalt + M“
fn key_name((mods, vk): (u8, u16)) -> String {
    let mut parts: Vec<String> = vec![];
    if mods & settings::MOD_CTRL != 0 {
        parts.push(tr("Strg", "Ctrl").into());
    }
    if mods & settings::MOD_SHIFT != 0 {
        parts.push(tr("Umschalt", "Shift").into());
    }
    if mods & settings::MOD_ALT != 0 {
        parts.push("Alt".into());
    }
    let key = match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        _ => unsafe {
            // Name der Taste vom Tastaturlayout (z. B. „Pos1“, „Ü“, „Bild auf“)
            let sc = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC);
            let ext = matches!(vk, 0x21..=0x2E | 0x5B | 0x5C | 0x6F | 0x90); // Navigationstasten, Win, Num-/, Num-Lock
            let lp = ((sc as i32) << 16) | if ext { 1 << 24 } else { 0 };
            let mut buf = [0u16; 64];
            let n = GetKeyNameTextW(lp, &mut buf);
            if n > 0 {
                String::from_utf16_lossy(&buf[..n as usize])
            } else {
                format!("#{vk}")
            }
        },
    };
    parts.push(key);
    parts.join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use settings::{MINI_KEY_DEFAULT, MOD_ALT, MOD_CTRL, MOD_SHIFT, PRESENT_KEY_ALT, PRESENT_KEY_DEFAULT};

    #[test]
    fn kuerzel_konflikte() {
        // das jeweils andere änderbare Kürzel ist belegt
        assert!(shortcut_taken(MOD_CTRL, 0x4D, MINI_KEY_DEFAULT));
        assert!(shortcut_taken(MOD_CTRL, 0x50, PRESENT_KEY_DEFAULT));
        // feste Kürzel der App
        assert!(shortcut_taken(0, VK_SPACE.0, MINI_KEY_DEFAULT));
        assert!(shortcut_taken(0, VK_F11.0, MINI_KEY_DEFAULT));
        assert!(shortcut_taken(0, VK_ESCAPE.0, MINI_KEY_DEFAULT));
        assert!(shortcut_taken(0, VK_UP.0, MINI_KEY_DEFAULT));
        assert!(!shortcut_taken(MOD_CTRL, VK_UP.0, MINI_KEY_DEFAULT));
        assert!(shortcut_taken(MOD_CTRL, VK_F.0, MINI_KEY_DEFAULT));
        assert!(shortcut_taken(MOD_CTRL, VK_OEM_COMMA.0, MINI_KEY_DEFAULT));
        assert!(shortcut_taken(MOD_ALT, VK_F4.0, MINI_KEY_DEFAULT));
        // Standard-Kürzel stören sich und die festen Kürzel nicht
        assert!(!shortcut_taken(PRESENT_KEY_DEFAULT.0, PRESENT_KEY_DEFAULT.1, MINI_KEY_DEFAULT));
        assert!(!shortcut_taken(MINI_KEY_DEFAULT.0, MINI_KEY_DEFAULT.1, PRESENT_KEY_DEFAULT));
        assert!(!shortcut_taken(PRESENT_KEY_ALT.0, PRESENT_KEY_ALT.1, MINI_KEY_DEFAULT));
        assert!(!shortcut_taken(MOD_CTRL | MOD_SHIFT, 0x4D, MINI_KEY_DEFAULT));
        // feste Kürzel Leistungsanzeige (Strg + I) und Immer im Vordergrund (Strg + T)
        for k in [settings::PERF_KEY, settings::TOPMOST_KEY] {
            assert!(shortcut_taken(k.0, k.1, MINI_KEY_DEFAULT));
            assert!(shortcut_taken(k.0, k.1, PRESENT_KEY_DEFAULT));
            assert!(![MINI_KEY_DEFAULT, PRESENT_KEY_DEFAULT, PRESENT_KEY_ALT].contains(&k));
        }
        assert_eq!(settings::PERF_KEY, (MOD_CTRL, VK_I.0));
        assert_eq!(settings::TOPMOST_KEY, (MOD_CTRL, VK_T.0));
        // ohne Strg bzw. mit Alt bleiben I und T frei
        assert!(!shortcut_taken(0, VK_I.0, MINI_KEY_DEFAULT));
        assert!(!shortcut_taken(MOD_ALT, VK_T.0, MINI_KEY_DEFAULT));
    }

    #[test]
    fn verschieben_haelt_griffpunkt() {
        let r = RECT { left: 100, top: 200, right: 500, bottom: 1000 };
        let d = Drag::new(POINT { x: 200, y: 400 }, &r);
        // Maus um (30, −50) bewegt: Fenster geht genauso weit mit
        assert_eq!(d.target(POINT { x: 230, y: 350 }, &r), (130, 150));
        // Fenster wurde doppelt so groß (anderer Monitor): Griffpunkt bleibt unter der Maus
        let big = RECT { left: 100, top: 200, right: 900, bottom: 1800 };
        assert_eq!(d.target(POINT { x: 1000, y: 1000 }, &big), (800, 600));
    }

    #[test]
    fn minimier_animation_matrix() {
        // sichtbar: exakt die Einheitsmatrix
        let m = window_fx_matrix(800.0, 600.0, 1.0);
        assert_eq!((m.M11, m.M12, m.M21, m.M22, m.M31, m.M32), (1.0, 0.0, 0.0, 1.0, 0.0, 0.0));
        // ausgeblendet: kleiner, Mitte der Unterkante bleibt waagerecht stehen und rutscht nach unten
        let m = window_fx_matrix(800.0, 600.0, 0.0);
        assert!(m.M11 < 1.0 && m.M11 > 0.5);
        let x = 400.0 * m.M11 + m.M31;
        let y = 600.0 * m.M22 + m.M32;
        assert!((x - 400.0).abs() < 0.01);
        assert!(y > 600.0);
    }

    #[test]
    fn vorrang_klappt() {
        assert!(vorrang() || std::env::var_os("WINEPREFIX").is_some());
    }
}
