//! Gespiegeltes Bild scharf auf die Größe im Fenster bringen.
//!
//! Das Handybild ist meist mehr als doppelt so groß wie auf dem Monitor. Der bisherige Weg (Pinsel mit
//! `HIGH_QUALITY_CUBIC`) verschluckt dabei rund 30 % des Kontrasts feiner Striche, Schrift wirkt weich
//! (gemessen, siehe Test). Der Direct2D-Effekt „Scale“ kann dasselbe mit einstellbarer Schärfe: Damit bleiben Details
//! erhalten, und es flimmert weniger. Er rechnet genau auf ganze Bildschirmpunkte, danach wird nichts mehr verzerrt.

use std::cell::RefCell;

use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows_numerics::Matrix3x2;

/// Schärfe des Effekts (0–1). Bei 0,5 bleiben Details bis 0,3 Perioden je Bildschirmpunkt auf ±10 % so stark wie
/// im Original; mehr würde Kanten überzeichnen (helle Säume um Schrift).
const SCHAERFE: f32 = 0.5;

/// Erst verkleinern, dann die Deckkraft auf voll setzen: Effekte lesen sie aus dem Videobild mit, obwohl sie dort
/// nichts bedeutet. Stünde dort 0, wäre das Bild durchsichtig.
#[derive(Clone)]
struct Kette {
    scale: ID2D1Effect,
    deckend: ID2D1Effect,
}

thread_local! {
    /// Effekte je Zeichenfläche: Anlegen kostet deutlich mehr als Benutzen
    static SCALE: RefCell<Option<(usize, Kette)>> = const { RefCell::new(None) };
}

unsafe fn kette(dc: &ID2D1DeviceContext) -> Result<Kette> {
    let key = dc.as_raw() as usize;
    if let Some((k, e)) = SCALE.with(|s| s.borrow().clone()) {
        if k == key {
            return Ok(e);
        }
    }
    let e = dc.CreateEffect(&CLSID_D2D1Scale)?;
    let set = |prop: D2D1_SCALE_PROP, typ, v: [u8; 4]| e.SetValue(prop.0 as u32, typ, &v);
    set(D2D1_SCALE_PROP_INTERPOLATION_MODE, D2D1_PROPERTY_TYPE_ENUM, D2D1_SCALE_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC.0.to_ne_bytes())?;
    set(D2D1_SCALE_PROP_BORDER_MODE, D2D1_PROPERTY_TYPE_ENUM, D2D1_BORDER_MODE_HARD.0.to_ne_bytes())?;
    set(D2D1_SCALE_PROP_SHARPNESS, D2D1_PROPERTY_TYPE_FLOAT, SCHAERFE.to_ne_bytes())?;
    let deckend = dc.CreateEffect(&CLSID_D2D1ColorMatrix)?;
    #[rustfmt::skip]
    let m: [f32; 20] = [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ];
    let m: Vec<u8> = m.iter().flat_map(|v| v.to_ne_bytes()).collect();
    deckend.SetValue(D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32, D2D1_PROPERTY_TYPE_MATRIX_5X4, &m)?;
    deckend.SetValue(D2D1_COLORMATRIX_PROP_ALPHA_MODE.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &D2D1_COLORMATRIX_ALPHA_MODE_STRAIGHT.0.to_ne_bytes())?;
    deckend.SetInput(0, &e.GetOutput()?, true);
    let k = Kette { scale: e, deckend };
    SCALE.with(|s| *s.borrow_mut() = Some((key, k.clone())));
    Ok(k)
}

/// Kleinste Fläche aus ganzen Bildschirmpunkten, die `ziel` bedeckt
fn ganze_punkte(ziel: D2D_RECT_F) -> D2D_RECT_F {
    let (l, t) = ((ziel.left + 0.01).floor(), (ziel.top + 0.01).floor());
    D2D_RECT_F { left: l, top: t, right: (ziel.right - 0.01).ceil().max(l + 1.0), bottom: (ziel.bottom - 0.01).ceil().max(t + 1.0) }
}

/// Pinsel, der den Ausschnitt `quelle` (x, y, Breite, Höhe) des Bildes scharf auf `ziel` abbildet. Gilt nur ohne Drehung.
/// Fehler: Der Aufrufer nimmt den einfachen Pinsel.
pub unsafe fn pinsel(dc: &ID2D1DeviceContext, bild: &ID2D1Bitmap1, quelle: [f32; 4], ziel: D2D_RECT_F) -> Result<ID2D1Brush> {
    let z = ganze_punkte(ziel);
    let [qx, qy, qw, qh] = quelle;
    let (kx, ky) = ((z.right - z.left) / qw, (z.bottom - z.top) / qh);
    if kx == 1.0 && ky == 1.0 {
        // Punkt für Punkt: nichts umrechnen
        let props = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR };
        let b = dc.CreateBitmapBrush(bild, Some(&props), None)?;
        b.SetTransform(&Matrix3x2::translation(z.left - qx.round(), z.top - qy.round()));
        return b.cast();
    }
    let Kette { scale, deckend } = kette(dc)?;
    scale.SetInput(0, bild, true);
    let k: Vec<u8> = [kx, ky].iter().flat_map(|v| v.to_ne_bytes()).collect();
    scale.SetValue(D2D1_SCALE_PROP_SCALE.0 as u32, D2D1_PROPERTY_TYPE_VECTOR2, &k)?;
    let (x, y) = ((qx * kx).round(), (qy * ky).round());
    let props = D2D1_IMAGE_BRUSH_PROPERTIES {
        sourceRectangle: D2D_RECT_F { left: x, top: y, right: x + z.right - z.left, bottom: y + z.bottom - z.top },
        extendModeX: D2D1_EXTEND_MODE_CLAMP,
        extendModeY: D2D1_EXTEND_MODE_CLAMP,
        interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
    };
    let b = dc.CreateImageBrush(&deckend.GetOutput()?, &props, None)?;
    b.SetTransform(&Matrix3x2::translation(z.left, z.top));
    b.cast()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;

    #[test]
    fn deckt_immer_ganze_punkte() {
        let r = |l, t, r, b| D2D_RECT_F { left: l, top: t, right: r, bottom: b };
        assert_eq!(ganze_punkte(r(10.4, 20.0, 99.6, 80.0)), r(10.0, 20.0, 100.0, 80.0));
        // Rundungsfehler machen die Fläche nicht größer
        assert_eq!(ganze_punkte(r(9.9999, 20.0001, 100.0001, 79.9999)), r(10.0, 20.0, 100.0, 80.0));
    }

    const W: u32 = 1200;
    const H: u32 = 64;

    unsafe fn bitmap(dc: &ID2D1DeviceContext, w: u32, h: u32, px: Option<&[u8]>, alpha: D2D1_ALPHA_MODE, opt: D2D1_BITMAP_OPTIONS) -> ID2D1Bitmap1 {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: opt,
            ..Default::default()
        };
        dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, px.map(|p| p.as_ptr() as *const _), w * 4, &props).unwrap()
    }

    /// Streifen mit `f` Perioden je Bildschirmpunkt, um `k` verkleinert: (gebliebener Kontrast, Helligkeit, kleinste Deckkraft)
    unsafe fn streifen(dc: &ID2D1DeviceContext, k: f32, f: f32, scharf: bool) -> Option<(f32, f32, u8)> {
        let mut px = vec![0u8; (W * H * 4) as usize]; // Deckkraft 0 wie beim Videoprozessor möglich: darf nicht zählen
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            let x = (i as u32 % W) as f32 + 0.5;
            p[..3].fill((127.5 + 100.0 * (std::f32::consts::TAU * f * k * x).cos()).round() as u8);
        }
        let src = bitmap(dc, W, H, Some(&px), D2D1_ALPHA_MODE_IGNORE, D2D1_BITMAP_OPTIONS_NONE);
        let (ow, oh) = ((W as f32 * k) as u32, (H as f32 * k) as u32);
        let out = bitmap(dc, ow + 4, oh, None, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BITMAP_OPTIONS_TARGET);
        // Lage zwischen zwei Bildschirmpunkten wie bei einem beliebig großen Fenster
        let ziel = D2D_RECT_F { left: 1.3, top: 0.0, right: 1.3 + W as f32 * k, bottom: oh as f32 };
        let b = if scharf {
            pinsel(dc, &src, [0.0, 0.0, W as f32, H as f32], ziel).ok()?
        } else {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
            let b = dc.CreateBitmapBrush(&src, Some(&props), None).unwrap();
            b.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: 1.3, M32: 0.0 });
            b.cast().unwrap()
        };
        dc.SetTarget(&out);
        dc.BeginDraw();
        dc.Clear(None);
        dc.FillRectangle(&ziel, &b);
        dc.EndDraw(None, None).unwrap();
        dc.SetTarget(None);
        let read = bitmap(dc, ow + 4, oh, None, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
        read.CopyFromBitmap(None, &out, None).unwrap();
        let m = read.Map(D2D1_MAP_OPTIONS_READ).unwrap();
        let row = m.bits.add((oh / 2) as usize * m.pitch as usize);
        let vals: Vec<f32> = (20..ow as usize - 20).map(|x| *row.add(x * 4) as f32).collect();
        let alpha = (2..ow as usize).map(|x| *row.add(x * 4 + 3)).min().unwrap();
        read.Unmap().unwrap();
        let mean = vals.iter().sum::<f32>() / vals.len() as f32;
        let rms = (vals.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / vals.len() as f32).sqrt();
        Some((rms * 2f32.sqrt() / 100.0, mean, alpha))
    }

    /// Misst, wie viel Kontrast feiner Streifen beim Verkleinern bleibt: neuer Weg gegen den alten
    #[test]
    fn feine_details_bleiben() {
        unsafe {
            let mut dev = None;
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None).unwrap();
            let fac: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let dc = fac.CreateDevice(&dev.unwrap().cast::<IDXGIDevice>().unwrap()).unwrap().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).unwrap();
            if dc.cast::<ID2D1DeviceContext2>().is_err() {
                return println!("übersprungen: Direct2D ohne diesen Effekt (Wine)");
            }
            for k in [0.35, 0.45, 0.5, 0.6, 0.75, 0.9, 1.0, 1.2] {
                for (f, von, bis) in [(0.05, 0.97, 1.03), (0.2, 0.95, 1.12), (0.3, 0.92, 1.12), (0.4, 0.68, 1.01), (0.7, 0.0, 0.15)] {
                    if f * k > 0.45 {
                        continue; // gröber als das Original geht es nicht
                    }
                    let (neu, hell, alpha) = streifen(&dc, k, f, true).unwrap();
                    let alt = streifen(&dc, k, f, false).unwrap().0;
                    println!("Maßstab {k:.2}, Feinheit {f:.2}: {neu:.2} (vorher {alt:.2}), Helligkeit {hell:.1}, Deckkraft {alpha}");
                    assert!((von..=bis).contains(&neu), "Maßstab {k}, Feinheit {f}: {neu}");
                    assert!((hell - 127.5).abs() < 2.0, "Maßstab {k}, Feinheit {f}: Helligkeit {hell}");
                    assert_eq!(alpha, 255, "Maßstab {k}: Bild durchsichtig");
                    assert!(f != 0.3 || k == 1.0 || neu > alt, "Maßstab {k}: nicht schärfer als vorher");
                }
            }
        }
    }
}
