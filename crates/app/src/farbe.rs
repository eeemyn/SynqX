//! Farben des gespiegelten Bildes anpassen (siehe `decoder::Look`).
//!
//! Die Farbtabelle wird einmal berechnet; die Grafikkarte wendet sie auf jedes neue Bild an
//! (Direct2D-Effekt „LookupTable3D“) und legt das Ergebnis in einem eigenen Bild ab.

use decoder::{Look, LUT_N};
use windows::core::*;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

/// Gehört zu einem Direct2D-Gerät; nach einem Grafik-Neuaufbau neu anlegen.
#[derive(Default)]
pub struct Farbe {
    effect: Option<(Look, ID2D1Effect)>,
    out: Option<(ID2D1Bitmap1, u32, u32)>,
}

impl Farbe {
    /// `src` umgerechnet zurückgeben. Nicht zwischen `BeginDraw` und `EndDraw` aufrufen.
    /// Das Ergebnis gilt bis zum nächsten Aufruf.
    pub unsafe fn apply(&mut self, dc: &ID2D1DeviceContext, src: &ID2D1Bitmap1, w: u32, h: u32, look: Look) -> Result<ID2D1Bitmap1> {
        if look.is_neutral() {
            return Ok(src.clone());
        }
        let effect = match &self.effect {
            Some((l, e)) if *l == look => e.clone(),
            _ => {
                let e = lut_effect(dc, look)?;
                self.effect = Some((look, e.clone()));
                e
            }
        };
        let out = match &self.out {
            Some((b, ow, oh)) if (*ow, *oh) == (w, h) => b.clone(),
            _ => {
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                    ..Default::default()
                };
                let b = dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props)?;
                self.out = Some((b.clone(), w, h));
                b
            }
        };
        effect.SetInput(0, src, true);
        let target = dc.GetTarget().ok();
        let mut before = windows_numerics::Matrix3x2::identity();
        dc.GetTransform(&mut before);
        dc.SetTarget(&out);
        dc.BeginDraw();
        dc.SetTransform(&windows_numerics::Matrix3x2::identity());
        dc.DrawImage(&effect.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_COMPOSITE_MODE_SOURCE_COPY);
        let done = dc.EndDraw(None, None);
        // in jedem Fall zurück auf das Fenster, sonst zeichnet die App ins falsche Bild
        dc.SetTransform(&before);
        dc.SetTarget(target.as_ref());
        effect.SetInput(0, None, true);
        done?;
        Ok(out)
    }
}

unsafe fn lut_effect(dc: &ID2D1DeviceContext, look: Look) -> Result<ID2D1Effect> {
    let n = LUT_N as u32;
    let lut = look.lut();
    let bytes = std::slice::from_raw_parts(lut.as_ptr() as *const u8, std::mem::size_of_val(&lut[..]));
    // Zeilenabstände: eine Stufe Grün, eine Stufe Blau
    let strides = [n * 16, n * n * 16];
    let table = dc.cast::<ID2D1DeviceContext2>()?.CreateLookupTable3D(D2D1_BUFFER_PRECISION_32BPC_FLOAT, &[n, n, n], bytes, &strides)?;
    let effect = dc.CreateEffect(&CLSID_D2D1LookupTable3D)?;
    let raw = table.as_raw() as usize;
    effect.SetValue(D2D1_LOOKUPTABLE3D_PROP_LUT.0 as u32, D2D1_PROPERTY_TYPE_IUNKNOWN, &raw.to_ne_bytes())?;
    let alpha = D2D1_ALPHA_MODE_IGNORE.0;
    let _ = effect.SetValue(D2D1_LOOKUPTABLE3D_PROP_ALPHA_MODE.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &alpha.to_ne_bytes());
    if effect.GetInputCount() != 1 {
        return Err(E_FAIL.into());
    }
    Ok(effect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;

    /// Echte Farbtabelle auf der Grafikkarte (oder WARP) gegen die Rechnung prüfen:
    /// deckt vertauschte Farbachsen, falsche Abstände und eine falsche Zielfläche auf.
    #[test]
    fn grafikkarte_rechnet_wie_die_tabelle() {
        const N: u32 = 64;
        unsafe {
            let mut dev = None;
            let ok = [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP].into_iter().any(|t| {
                D3D11CreateDevice(None, t, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None).is_ok()
            });
            assert!(ok, "kein Direct3D 11");
            let fac: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let dc = fac
                .CreateDevice(&dev.unwrap().cast::<IDXGIDevice>().unwrap())
                .unwrap()
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .unwrap();
            if dc.cast::<ID2D1DeviceContext2>().is_err() {
                return println!("übersprungen: Direct2D ohne Farbtabellen (Wine)");
            }
            // Farbwürfel: 16 x 16 Kacheln à 4 Pixel; Rot und Grün laufen, Blau wechselt je Kachel-Pixel
            let mut px = Vec::new();
            for y in 0..N {
                for x in 0..N {
                    let (r, g) = ((x / 4) * 17, (y / 4) * 17);
                    let b = ((x % 4) + (y % 4) * 4) * 17;
                    px.extend_from_slice(&[b as u8, g as u8, r as u8, 255]);
                }
            }
            let mut props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let size = D2D_SIZE_U { width: N, height: N };
            let src = dc.CreateBitmap(size, Some(px.as_ptr() as *const _), N * 4, &props).unwrap();
            let mut f = Farbe::default();
            // Natürlich: das Bild selbst, ohne Umweg
            assert_eq!(f.apply(&dc, &src, N, N, Look::default()).unwrap(), src);
            for look in [Look { vivid: true, p3: false }, Look { vivid: false, p3: true }] {
                let out = f.apply(&dc, &src, N, N, look).unwrap();
                assert!(dc.GetTarget().is_err(), "Zielfläche nicht zurückgesetzt");
                props.bitmapOptions = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
                let read = dc.CreateBitmap(size, None, 0, &props).unwrap();
                read.CopyFromBitmap(None, &out, None).unwrap();
                let m = read.Map(D2D1_MAP_OPTIONS_READ).unwrap();
                let (mut sum, mut worst) = (0u64, 0u8);
                for y in 0..N as usize {
                    for x in 0..N as usize {
                        let p = m.bits.add(y * m.pitch as usize + x * 4);
                        let i = (y * N as usize + x) * 4;
                        let want = look.apply([px[i + 2], px[i + 1], px[i]].map(|v| v as f32 / 255.0));
                        for (k, w) in want.iter().enumerate() {
                            let d = (*p.add(2 - k)).abs_diff((w * 255.0).round() as u8);
                            sum += d as u64;
                            worst = worst.max(d);
                        }
                    }
                }
                read.Unmap().unwrap();
                let mean = sum as f32 / (N * N * 3) as f32;
                println!("{look:?}: im Mittel {mean:.2}, höchstens {worst}");
                assert!(mean < 1.0 && worst <= 12, "{look:?}: im Mittel {mean}, höchstens {worst}");
            }
        }
    }
}
