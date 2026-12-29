//! Vorschaubilder der Oberfläche: zeichnet echte `ui::draw`-Zustände ohne Fenster in BMP-Dateien.
//! Damit lässt sich das Aussehen prüfen, ohne ein Handy anzuschließen:
//!   set SYNQX_VORSCHAU=C:\Ordner  &&  cargo test -p app vorschau -- --ignored
//! Ist die Variable nicht gesetzt, landen die Bilder in `target\vorschau`.

use std::path::{Path, PathBuf};

use windows::core::*;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

use crate::ui::{self, DrawState, Fx, Layout, MenuState, Shape, Wait, WaitIcon};

struct Flaeche {
    d3d: ID3D11Device,
    dc: ID2D1DeviceContext,
    dw: IDWriteFactory,
}

impl Flaeche {
    unsafe fn neu() -> Result<Self> {
        let mut dev: Option<ID3D11Device> = None;
        // ohne Grafikkarte (CI) rechnet WARP
        let geht = [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP].into_iter().any(|t| {
            D3D11CreateDevice(None, t, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None).is_ok()
        });
        assert!(geht, "kein Direct3D 11");
        let d3d = dev.unwrap();
        let fac: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dc = fac.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        Ok(Flaeche { d3d, dc, dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? })
    }

    /// Einen Zustand zeichnen und über `hinter` (Farbe des gedachten Desktops) gelegt als BMP speichern
    unsafe fn bild(&self, l: &Layout, st: &DrawState, hinter: [u8; 3], ziel: &Path) -> Result<()> {
        let (w, h) = (l.w as u32, l.h as u32);
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut tex = None;
        self.d3d.CreateTexture2D(&desc, None, Some(&mut tex))?;
        let tex = tex.unwrap();
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let bmp = self.dc.CreateBitmapFromDxgiSurface(&tex.cast::<IDXGISurface>()?, Some(&props))?;
        self.dc.SetTarget(&bmp);
        self.dc.BeginDraw();
        ui::draw(&self.dc, &self.dw, l, st)?;
        self.dc.EndDraw(None, None)?;
        self.dc.SetTarget(None);

        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut lesen = None;
        self.d3d.CreateTexture2D(&desc, None, Some(&mut lesen))?;
        let lesen = lesen.unwrap();
        let ctx = self.d3d.GetImmediateContext()?;
        ctx.CopyResource(&lesen, &tex);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&lesen, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let groesse = 54 + (w * h * 4) as usize;
        let mut aus = Vec::with_capacity(groesse);
        aus.extend_from_slice(b"BM");
        for v in [groesse as u32, 0, 54, 40, w, (h as i32).wrapping_neg() as u32, 1 | 32 << 16, 0, w * h * 4, 0, 0, 0, 0] {
            aus.extend_from_slice(&v.to_le_bytes());
        }
        for y in 0..h as usize {
            let zeile = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w as usize * 4);
            for p in zeile.chunks_exact(4) {
                let rest = 255 - p[3] as u32;
                for i in 0..3 {
                    aus.push((p[i] as u32 + hinter[2 - i] as u32 * rest / 255).min(255) as u8);
                }
                aus.push(255);
            }
        }
        ctx.Unmap(&lesen, 0);
        std::fs::write(ziel, aus).unwrap();
        Ok(())
    }
}

fn fx(menue: bool) -> Fx {
    Fx {
        hover: [0.0; ui::NB],
        press: [0.0; ui::NB],
        tl: 0.0,
        collapse: 0.0,
        pause: 0.0,
        volume: 0.8,
        menu: menue as u8 as f32,
        video_in: 1.0,
        intro: 1.0,
        seg: [0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0],
        tip: 0.0,
        page: 1.0,
        pulse: 1.0,
    }
}

fn zustand<'a>(menue: Option<&'a MenuState>, quer: bool) -> DrawState<'a> {
    DrawState {
        fx: fx(menue.is_some()),
        pair_qr: None,
        angle: if quer { 90.0 } else { 0.0 },
        turn: 90.0,
        landscape: quer,
        vorbild: None,
        paused: false,
        volume: 0.8,
        muted: false,
        bar_alpha: 1.0,
        can_rotate: false,
        flip: false,
        tooltip: None,
        fullscreen_on: false,
        video: None,
        crop: None,
        wait: Wait::new(WaitIcon::Mirror, "Warte auf Gerät …", "").with_steps(vec!["Kontrollzentrum öffnen".into(), "Bildschirmsynchronisierung".into(), "„SynqX“ auswählen".into()]),
        time: 1.0,
        pin: None,
        menu: menue,
        update: None,
        update_hover: false,
        pair_hover: false,
        banner: None,
        mini_hover: false,
        mini_tip: "Mini-Modus (Strg + M)".into(),
        present_bg: 1,
        present_hint: 0.0,
        perf: None,
    }
}

fn menue(seite: u8, schritt: u8) -> MenuState {
    MenuState {
        name: "SynqX".into(),
        editing: false,
        chosen: [0, 1, 1, 0, 0, 0, 0, 0, 0, 1, 0, 1, 1],
        note: String::new(),
        hovered: None,
        focus: false,
        page: seite,
        from: seite,
        mini_key: "Strg + M".into(),
        capture: false,
        present_key: "Strg + P".into(),
        capture_present: false,
        step: schritt,
        net_ok: Some(true),
        net_name: "Heimnetz".into(),
        fw_ok: Some(false),
        airplay_name: "SynqX".into(),
        android_paused: false,
        cable: Default::default(),
    }
}

fn form(id: &str) -> Shape {
    let m = crate::modelle::finden(id).unwrap();
    Shape { style: m.style, aspect: m.aussen.aspect(), model: Some(m), android: None, inner: false, color: m.farben.get(1).copied() }
}

fn layout(skala: f32, pw: f32, form: Shape, quer: bool, m: Option<&MenuState>) -> Layout {
    let (w, h) = Layout::window_size(skala, pw * skala, form.ratio(), quer);
    let mut l = Layout::new(w.round(), h.round(), skala, pw * skala, form, quer, false, false);
    if let Some(m) = m {
        l.menu = true;
        l.menu_page = m.page;
        l.menu_step = m.step;
    }
    l
}

/// Testbild mit Verlauf, Streifen oben und farbigem Feld oben links: zeigt Lage, Verzerrung und Überblendung
unsafe fn testbild(f: &Flaeche, w: u32, h: u32, ton: u32) -> ID2D1Bitmap1 {
    let mut px = vec![0u32; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let hell = 60 + 120 * y / h;
            let mut c = 0xff000000 | hell << 16 | (hell / 2 + ton) << 8 | (200 - hell / 2);
            if y < h / 16 {
                c = 0xffffffff;
            }
            if x < w / 5 && y < h / 5 {
                c = 0xffe03030;
            }
            if x.is_multiple_of(200) || y.is_multiple_of(200) {
                c = 0xff101010;
            }
            px[(y * w + x) as usize] = c;
        }
    }
    let format = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    f.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as *const _), w * 4, &format).unwrap()
}

/// Einzelbilder der Drehung je Geräteart, so wie die App sie rechnet (`SYNQX_VORSCHAU` wie oben)
#[test]
#[ignore = "schreibt Bilder; nur von Hand und in der CI"]
fn vorschau_drehung() {
    let ziel = std::env::var_os("SYNQX_VORSCHAU").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/vorschau"));
    std::fs::create_dir_all(&ziel).unwrap();
    unsafe {
        let f = Flaeche::neu().unwrap();
        for (name, id, pw, turn, zoom) in [
            ("iphone", "iPhone18,1", 260.0f32, -90.0f32, 1.0f32),
            ("ipad", "iPad13,18", 330.0, 90.0, 1.25),
            ("duo", "iPhone19,4", 260.0, 90.0, 1.0),
            ("android", "", 250.0, -90.0, 1.0),
        ] {
            let form = if id.is_empty() { Shape { style: ui::Style::Android, aspect: 20.0 / 9.0, model: None, color: None, ..form("iPhone18,1") } } else { form(id) };
            let (hw, hh) = (900u32, (900.0 * form.aspect) as u32);
            let (hoch, quer) = (testbild(&f, hw, hh, 0), testbild(&f, hh, hw, 60));
            let mut d = crate::drehung::Drehung::default();
            d.nach(turn, zoom);
            let (w, h) = Layout::window_size_turning(1.0, pw * zoom.max(1.0), form.ratio());
            let vorher = crate::Vorbild { bitmap: hoch, width: hw, height: hh, crop: None, landscape: false, turn: 0.0, seit: std::time::Instant::now() };
            let mut n = 0;
            loop {
                let mut l = Layout::new(w.ceil(), h.ceil(), 1.0, pw, form, true, false, false);
                l.set_drehung(d.grad(), d.zoom());
                if n % 4 == 0 {
                    let st = DrawState { angle: d.grad(), turn, vorbild: Some((&vorher, 1.0 - d.blende())), video: Some((&quer, hh, hw)), ..zustand(None, true) };
                    f.bild(&l, &st, [0x50, 0x54, 0x5c], &ziel.join(format!("drehung-{name}-{n:02}.bmp"))).unwrap();
                }
                if n > 28 || d.schritt(1.0 / 60.0) {
                    break;
                }
                n += 1;
            }
        }
    }
}

#[test]
#[ignore = "schreibt Bilder; nur von Hand und in der CI"]
fn vorschau() {
    let ziel = std::env::var_os("SYNQX_VORSCHAU").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/vorschau"));
    std::fs::create_dir_all(&ziel).unwrap();
    const DUNKEL: [u8; 3] = [0x1c, 0x1c, 0x1e];
    const HELL: [u8; 3] = [0xe8, 0xea, 0xf0];
    unsafe {
        let f = Flaeche::neu().unwrap();
        let handy = form("iPhone18,1");
        let sichern = |name: &str, l: &Layout, st: &DrawState, hinter| f.bild(l, st, hinter, &ziel.join(format!("{name}.bmp"))).unwrap();
        let l = layout(1.5, 370.0, handy, false, None);
        sichern("warten", &l, &zustand(None, false), DUNKEL);
        sichern("warten-hell", &l, &zustand(None, false), HELL);
        let mut st = zustand(None, false);
        st.pin = Some("4827".into());
        sichern("pin", &l, &st, DUNKEL);
        sichern("pin-quer", &layout(1.5, 370.0, handy, true, None), &DrawState { pin: Some("4827".into()), ..zustand(None, true) }, DUNKEL);
        let warnung = Wait::new(WaitIcon::Warning, "Netzwerk steht auf „Öffentlich“", "In „FRITZ!Box 7590“ findet das Gerät den PC evtl. nicht.").with_steps(vec![
            "Windows: Netzwerk und Internet".into(),
            "Eigenschaften".into(),
            "„Privates Netzwerk“ wählen".into(),
        ]);
        let kabel = Wait::new(WaitIcon::Usb, "USB-Kabel bereit", "Das Bild kommt übers Kabel").with_steps(zustand(None, false).wait.steps);
        // längster Hinweis: iPad am Kabel ohne Hotspot
        let stecker = Wait::new(WaitIcon::Usb, "Warte auf iPad …", "Übers Kabel nur mit „Persönlicher Hotspot“ (iPad mit Mobilfunk), sonst WLAN").with_steps(zustand(None, false).wait.steps);
        let weg = Wait::new(WaitIcon::Warning, "Verbindung verloren", "Galaxy S24 einstecken oder WLAN prüfen.\nSynqX verbindet sich dann von selbst.");
        let ton = Wait::new(WaitIcon::Audio, "Ton von Emins iPhone", "Es wird nur Ton übertragen");
        let android = Wait::new(WaitIcon::Android, "Android-Handy", "Bitte am Handy „USB-Debugging zulassen“ bestätigen");
        let tipp = Wait::new(WaitIcon::Mirror, "Warte auf Gerät …", "Nicht in der Liste? Gerät und PC ins selbe Netz bringen und VPN ausschalten.").with_steps(zustand(None, false).wait.steps);
        for (name, w) in [("warten-tipp", tipp), ("warten-netz", warnung), ("warten-usb", kabel), ("warten-stecker", stecker), ("warten-verloren", weg), ("warten-ton", ton), ("warten-android", android)] {
            sichern(name, &l, &DrawState { wait: w.clone(), ..zustand(None, false) }, DUNKEL);
            // quer zusammen mit dem Update-Knopf: der engste Fall
            let mut lq = layout(1.5, 370.0, handy, true, None);
            lq.update = true;
            sichern(&format!("{name}-quer"), &lq, &DrawState { wait: w, update: Some("Update auf 2.0.0 installieren".into()), ..zustand(None, true) }, DUNKEL);
        }
        let mut lu = l;
        lu.update = true;
        let tipp = DrawState { update: Some("Update auf 2.0.0 installieren".into()), tooltip: Some((ui::Button::Pause, 1.0)), can_rotate: true, ..zustand(None, false) };
        sichern("update", &lu, &tipp, HELL);
        let mut st = zustand(None, false);
        st.paused = true;
        st.banner = Some("Verbindung unterbrochen …".into());
        sichern("pause", &l, &st, DUNKEL);
        let qr = android::qr_matrix("WIFI:T:ADB;S:synqx-vorschau;P:123456;;").unwrap();
        let mut lp = l;
        lp.pair = true;
        sichern("koppeln", &lp, &DrawState { pair_qr: Some(&qr), ..zustand(None, false) }, DUNKEL);
        let pad = form("iPad13,18");
        sichern("ipad", &layout(1.0, 560.0, pad, false, None), &zustand(None, false), DUNKEL);
        let m = menue(ui::PAGE_WINDOW, 0);
        sichern("ipad-quer-menue", &layout(1.0, 560.0, pad, true, Some(&m)), &zustand(Some(&m), true), DUNKEL);
        // iPhone Duo zugeklappt: Kameraloch nur im Warte-Bildschirm, nicht über dem Bild (graue Fläche als Ersatz)
        let duo = layout(1.5, 370.0, form("iPhone19,4"), false, None);
        sichern("duo", &duo, &zustand(None, false), DUNKEL);
        let (bw, bh) = (1398u32, 2034u32);
        let grau = vec![0xffb0b0b0u32; (bw * bh) as usize];
        let format = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let bild = f.dc.CreateBitmap(D2D_SIZE_U { width: bw, height: bh }, Some(grau.as_ptr() as *const _), bw * 4, &format).unwrap();
        sichern("duo-bild", &duo, &DrawState { video: Some((&bild, bw, bh)), ..zustand(None, false) }, DUNKEL);
        // Ausschnitt des Bildes im Seitenverhältnis des Geräts
        let ausschnitt = |l: &Layout| {
            let w = (bh as f32 / l.shape.aspect).min(bw as f32);
            [0.0, 0.0, w, (w * l.shape.aspect).min(bh as f32)]
        };
        // Menü und Pause über dem laufenden Bild: Milchglas und Abdunkeln müssen genau in die Bildschirmecken passen
        let m = menue(0, 0);
        let lm = layout(1.5, 370.0, handy, false, Some(&m));
        sichern("menue-bild", &lm, &DrawState { video: Some((&bild, bw, bh)), crop: Some(ausschnitt(&lm)), ..zustand(Some(&m), false) }, HELL);
        sichern("pause-bild", &l, &DrawState { video: Some((&bild, bw, bh)), crop: Some(ausschnitt(&l)), paused: true, ..zustand(None, false) }, HELL);
        // Geräterahmen je Bauform mit Bild darin, auch quer und klein
        for (name, id, pw, quer) in [
            ("rahmen-17pro", "iPhone18,1", 370.0, false),
            ("rahmen-17pro-quer", "iPhone18,1", 370.0, true),
            ("rahmen-17pro-klein", "iPhone18,1", 170.0, false),
            ("rahmen-18pro", "iPhone19,2", 370.0, false),
            ("rahmen-16pro", "iPhone17,1", 370.0, false),
            ("rahmen-air", "iPhone18,4", 370.0, false),
            ("rahmen-14pro", "iPhone15,2", 370.0, false),
            ("rahmen-15", "iPhone15,4", 370.0, false),
            ("rahmen-13", "iPhone14,5", 370.0, false),
            ("rahmen-x", "iPhone10,3", 370.0, false),
            ("rahmen-se", "iPhone14,6", 370.0, false),
            ("rahmen-ipad", "iPad13,18", 440.0, false),
            ("rahmen-ipad-home", "iPad7,5", 440.0, false),
        ] {
            let l = layout(1.5, pw, form(id), quer, None);
            sichern(name, &l, &zustand(None, quer), DUNKEL);
            sichern(&format!("{name}-bild"), &l, &DrawState { video: Some((&bild, bw, bh)), crop: (!quer).then(|| ausschnitt(&l)), ..zustand(None, quer) }, HELL);
        }
        // Android (Modell unbekannt), iPhone Duo aufgeklappt, mitten in der Drehung
        let android = Shape { style: crate::ui::Style::Android, aspect: 2.22, android: crate::modelle::Android::aus_kennung("Android:0.0944:64.0:google"), ..Shape::DEFAULT };
        let duo_offen = Shape { inner: true, aspect: 2670.0 / 1878.0, ..form("iPhone19,4") };
        for (name, form, pw) in [("rahmen-android", android, 370.0), ("rahmen-duo-offen", duo_offen, 440.0)] {
            sichern(name, &layout(1.5, pw, form, false, None), &zustand(None, false), DUNKEL);
            sichern(&format!("{name}-quer"), &layout(1.5, pw, form, true, None), &zustand(None, true), HELL);
        }
        let mut dreh = layout(1.5, 370.0, handy, false, None);
        (dreh.w, dreh.cx) = (dreh.h, dreh.h / 2.0);
        dreh.collapsed = true;
        sichern("rahmen-drehung", &dreh, &DrawState { angle: 50.0, video: Some((&bild, bw, bh)), bar_alpha: 0.0, ..zustand(None, false) }, HELL);
        let klein = layout(1.0, 170.0, handy, false, None);
        sichern("klein", &klein, &zustand(None, false), DUNKEL);
        sichern("warten-quer", &layout(1.5, 370.0, handy, true, None), &zustand(None, true), DUNKEL);
        let seiten = [
            ("einstellungen", menue(0, 0)),
            ("tastenkuerzel", menue(ui::PAGE_KEYS, 0)),
            ("einrichtung", menue(ui::PAGE_SETUP, 1)),
            ("bild", menue(ui::PAGE_PICTURE, 0)),
            ("fenster", menue(ui::PAGE_WINDOW, 0)),
            ("allgemein", menue(ui::PAGE_GENERAL, 0)),
            ("verbindung", menue(ui::PAGE_CONNECT, 0)),
            ("hilfe", menue(ui::PAGE_HELP, 0)),
        ];
        // mit der Tastatur ausgewählte Zeilen
        for (name, seite, hit) in [("tastatur-zeile", ui::PAGE_CONNECT, ui::MenuHit::Toggle(5)), ("tastatur-auswahl", ui::PAGE_PICTURE, ui::MenuHit::Choice(0, 0)), ("tastatur-farbe", 0, ui::MenuHit::Color(1))] {
            let m = MenuState { hovered: Some(hit), focus: true, ..menue(seite, 0) };
            sichern(name, &layout(1.5, 370.0, handy, false, Some(&m)), &zustand(Some(&m), false), DUNKEL);
        }
        for (name, m) in &seiten {
            airplay::lang::set_english(true);
            let m = &MenuState { mini_key: "Ctrl + M".into(), present_key: "Ctrl + P".into(), ..m.clone() };
            sichern(&format!("{name}-en"), &layout(1.5, 370.0, handy, false, Some(m)), &zustand(Some(m), false), DUNKEL);
            airplay::lang::set_english(false);
        }
        // Bilder fürs README (englisch)
        airplay::lang::set_english(true);
        let wait = Wait::new(WaitIcon::Mirror, "Waiting for device …", "").with_steps(vec!["Open Control Center".into(), "Screen Mirroring".into(), "Choose “SynqX”".into()]);
        let en = || DrawState { wait: wait.clone(), mini_tip: "Mini mode (Ctrl + M)".into(), ..zustand(None, false) };
        sichern("warten-en", &l, &en(), DUNKEL);
        sichern("pin-en", &l, &DrawState { pin: Some("4827".into()), ..en() }, DUNKEL);
        sichern("tooltip-en", &l, &DrawState { tooltip: Some((ui::Button::Pause, 1.0)), ..en() }, DUNKEL);
        sichern("koppeln-en", &lp, &DrawState { pair_qr: Some(&qr), ..en() }, DUNKEL);
        airplay::lang::set_english(false);
        for (name, m) in seiten {
            sichern(name, &layout(1.5, 370.0, handy, false, Some(&m)), &zustand(Some(&m), false), DUNKEL);
            sichern(&format!("{name}-quer"), &layout(1.5, 370.0, handy, true, Some(&m)), &zustand(Some(&m), true), DUNKEL);
        }
    }
}
