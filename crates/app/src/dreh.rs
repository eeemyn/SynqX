//! Drehung des Geräts: kleine Graustufen-Abbilder des Videobildes, um links- und rechtsherum zu unterscheiden.

use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

/// Verkleinertes Graustufenbild
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Abbild {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// Verkleinert Bilder auf der Grafikkarte und liest nur das kleine Ergebnis zurück.
/// Gehört zu einem Direct2D-Gerät; nach einem Grafik-Neuaufbau neu anlegen.
#[derive(Default)]
pub struct Verkleinerer {
    /// Zielbild und lesbare Kopie je Größe (hochkant und quer)
    flaechen: Vec<(u32, u32, ID2D1Bitmap1, ID2D1Bitmap1)>,
}

impl Verkleinerer {
    /// Abbild von `src` (`w` × `h`), lange Seite `lang` Pixel. Nicht zwischen `BeginDraw` und `EndDraw` aufrufen.
    pub unsafe fn abbild(&mut self, dc: &ID2D1DeviceContext, src: &ID2D1Bitmap1, w: u32, h: u32, lang: u32) -> Result<Abbild> {
        let k = lang as f32 / w.max(h).max(1) as f32;
        let (tw, th) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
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
        let m = lesen.Map(D2D1_MAP_OPTIONS_READ)?;
        let mut px = Vec::with_capacity((tw * th) as usize);
        for y in 0..th as usize {
            for x in 0..tw as usize {
                let p = m.bits.add(y * m.pitch as usize + x * 4);
                let (b, g, r) = (*p as u32, *p.add(1) as u32, *p.add(2) as u32);
                px.push(((b * 29 + g * 150 + r * 77) >> 8) as u8);
            }
        }
        lesen.Unmap()?;
        Ok(Abbild { w: tw as usize, h: th as usize, px })
    }
}
