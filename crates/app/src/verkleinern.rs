//! Kleine Graustufenbilder des Videobildes für die Dreherkennung (siehe `drehbild`), auf der Grafikkarte gerechnet.

use windows::core::*;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use crate::drehbild::Abbild;

/// Verkleinert Bilder auf der Grafikkarte und liest nur das kleine Ergebnis zurück.
/// Gehört zu einem Direct2D-Gerät; nach einem Grafik-Neuaufbau neu anlegen.
#[derive(Default)]
pub struct Verkleinerer {
    /// Zielbild und lesbare Kopie je Größe (hochkant und quer)
    flaechen: Vec<(u32, u32, ID2D1Bitmap1, ID2D1Bitmap1)>,
    /// verkleinert, aber noch nicht gelesen
    bestellt: Option<(u32, u32, ID2D1Bitmap1)>,
}

impl Verkleinerer {
    /// Abbild von `src` (`w` × `h`) sofort. Wartet auf die Grafikkarte, darum nur bei einem Formatwechsel.
    /// Nicht zwischen `BeginDraw` und `EndDraw` aufrufen.
    pub unsafe fn abbild(&mut self, dc: &ID2D1DeviceContext, src: &ID2D1Bitmap1, w: u32, h: u32) -> Result<Abbild> {
        self.bestellen(dc, src, w, h)?;
        self.abholen().unwrap_or_else(|| Err(E_FAIL.into()))
    }

    /// Verkleinern beauftragen, ohne zu warten: Ein Bild später ist die Grafikkarte damit längst fertig.
    pub unsafe fn bestellen(&mut self, dc: &ID2D1DeviceContext, src: &ID2D1Bitmap1, w: u32, h: u32) -> Result<()> {
        self.bestellt = None;
        let (tw, th) = Abbild::groesse(w, h);
        let (ziel, lesen) = match self.flaechen.iter().find(|f| (f.0, f.1) == (tw, th)) {
            Some(f) => (f.2.clone(), f.3.clone()),
            None => {
                let mut props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                    ..Default::default()
                };
                let size = D2D_SIZE_U { width: tw, height: th };
                let ziel = dc.CreateBitmap(size, None, 0, &props)?;
                props.bitmapOptions = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
                let lesen = dc.CreateBitmap(size, None, 0, &props)?;
                if self.flaechen.len() >= 4 {
                    self.flaechen.remove(0);
                }
                self.flaechen.push((tw, th, ziel.clone(), lesen.clone()));
                (ziel, lesen)
            }
        };
        let vorher = dc.GetTarget().ok();
        let mut lage = windows_numerics::Matrix3x2::identity();
        dc.GetTransform(&mut lage);
        dc.SetTarget(&ziel);
        dc.BeginDraw();
        dc.SetTransform(&windows_numerics::Matrix3x2::identity());
        let r = D2D_RECT_F { left: 0.0, top: 0.0, right: tw as f32, bottom: th as f32 };
        dc.DrawBitmap(src, Some(&r), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
        let fertig = dc.EndDraw(None, None);
        // in jedem Fall zurück auf das Fenster, sonst zeichnet die App ins falsche Bild
        dc.SetTransform(&lage);
        dc.SetTarget(vorher.as_ref());
        fertig?;
        lesen.CopyFromBitmap(None, &ziel, None)?;
        self.bestellt = Some((tw, th, lesen));
        Ok(())
    }

    pub fn vergessen(&mut self) {
        self.bestellt = None;
    }

    /// Ergebnis des letzten Auftrags
    pub unsafe fn abholen(&mut self) -> Option<Result<Abbild>> {
        let (w, h, b) = self.bestellt.take()?;
        Some(lesen(&b, w as usize, h as usize))
    }
}

unsafe fn lesen(bild: &ID2D1Bitmap1, w: usize, h: usize) -> Result<Abbild> {
    let m = bild.Map(D2D1_MAP_OPTIONS_READ)?;
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let p = m.bits.add(y * m.pitch as usize + x * 4);
            let (b, g, r) = (*p as u32, *p.add(1) as u32, *p.add(2) as u32);
            px.push(((b * 29 + g * 150 + r * 77) >> 8) as u8);
        }
    }
    bild.Unmap()?;
    Ok(Abbild { w, h, px })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drehbild::{Erkenner, Fund};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;

    /// Bildschirm mit Leiste oben und ungleich langen Zeilen, `quelle` rechnet auf das Hochformat um
    unsafe fn bild(dc: &ID2D1DeviceContext, w: u32, h: u32, quelle: impl Fn(u32, u32) -> (u32, u32)) -> ID2D1Bitmap1 {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            let (x, y) = quelle(i as u32 % w, i as u32 / w);
            p[..3].fill(if y < 90 { 40 } else if (y / 20) % 2 == 0 && x < 200 + y / 5 { 90 } else { 230 });
        }
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as *const _), w * 4, &props).unwrap()
    }

    #[test]
    fn erkennt_die_seite_auf_der_grafikkarte() {
        unsafe {
            let mut dev = None;
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None).unwrap();
            let fac: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let dc = fac.CreateDevice(&dev.unwrap().cast::<IDXGIDevice>().unwrap()).unwrap().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).unwrap();
            let (w, h) = (497, 1080);
            let hoch = bild(&dc, w, h, |x, y| (x, y));
            let links = bild(&dc, h, w, |x, y| (w - 1 - y, x));
            let rechts = bild(&dc, h, w, |x, y| (y, h - 1 - x));
            let mut v = Verkleinerer::default();
            assert!(v.abholen().is_none());
            for (quer, richtung) in [(links, -1), (rechts, 1)] {
                let mut e = Erkenner::default();
                e.wechsel(v.abbild(&dc, &hoch, w, h).unwrap());
                v.bestellen(&dc, &quer, h, w).unwrap();
                let neu = v.abholen().unwrap().unwrap();
                assert_eq!((neu.w, neu.h), (96, 44));
                assert_eq!(e.viertel(&neu), Fund::Viertel { richtung, steht: true });
            }
        }
    }
}
