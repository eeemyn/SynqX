//! Video-Dekodierung unter Linux: FFmpeg über `shim.c`.
//!
//! Gleiche Aufgabe wie `mf.rs` unter Windows: eine Zugriffseinheit (Annex B) rein, neuestes Bild raus.
//! Hier liegt das Bild als RGBA im Speicher (die Oberfläche lädt es als Textur hoch).

use std::ffi::{c_char, c_int, CStr};

#[repr(C)]
struct Raw {
    _p: [u8; 0],
}

extern "C" {
    fn synqx_dec_open(hevc: c_int, use_hw: c_int, err: *mut c_char, errlen: c_int) -> *mut Raw;
    fn synqx_dec_close(d: *mut Raw);
    fn synqx_dec_hw(d: *const Raw) -> c_int;
    fn synqx_dec_decode(d: *mut Raw, data: *const u8, len: c_int, err: *mut c_char, errlen: c_int) -> c_int;
    fn synqx_dec_size(d: *const Raw, w: *mut c_int, h: *mut c_int) -> c_int;
    fn synqx_dec_rgba(d: *mut Raw, tw: c_int, th: c_int, out: *mut *const u8, w: *mut c_int, h: *mut c_int, err: *mut c_char, errlen: c_int) -> c_int;
    fn synqx_dec_p3(d: *const Raw) -> c_int;
    fn synqx_dec_hevc_available() -> c_int;
}

/// Fertiges Bild: RGBA, 4 Bytes je Pixel, ohne Zeilen-Ränder
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct Decoder {
    raw: *mut Raw,
    hevc: bool,
}

// Der Decoder wird nur von einem Thread zur Zeit benutzt.
unsafe impl Send for Decoder {}

fn err_text(buf: &[c_char]) -> String {
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
}

/// Ob H.265 dekodiert werden kann (FFmpeg ist fest eingebaut: ja, sofern mit HEVC gebaut)
pub fn hevc_available() -> bool {
    unsafe { synqx_dec_hevc_available() != 0 }
}

impl Decoder {
    pub fn new_h264() -> Result<Self, String> {
        Self::new(false)
    }

    /// Decoder für H.264 (`hevc` = false) oder H.265 (`hevc` = true).
    /// Dekodiert in Software (FFmpeg).
    pub fn new(hevc: bool) -> Result<Self, String> {
        let mut err = [0 as c_char; 256];
        let raw = unsafe { synqx_dec_open(hevc as c_int, 1, err.as_mut_ptr(), err.len() as c_int) };
        if raw.is_null() {
            let mut e = err_text(&err);
            if e.is_empty() {
                e = "Decoder startet nicht".into();
            }
            return Err(e);
        }
        Ok(Self { raw, hevc })
    }

    pub fn hardware(&self) -> bool {
        unsafe { synqx_dec_hw(self.raw) != 0 }
    }

    pub fn is_hevc(&self) -> bool {
        self.hevc
    }

    /// Farben des neuesten Bildes sind Display P3 statt sRGB (siehe `Look::p3`)
    pub fn p3(&self) -> bool {
        unsafe { synqx_dec_p3(self.raw) != 0 }
    }

    /// Eine Zugriffseinheit (ein Bild, Annex B) dekodieren.
    /// Gibt das neueste fertige Bild zurück (oder None, wenn noch keins fertig ist).
    pub fn decode(&mut self, data: &[u8]) -> Result<Option<Frame>, String> {
        if !self.feed(data)? {
            return Ok(None);
        }
        self.rgba()
    }

    /// Nur dekodieren, ohne nach RGBA umzuwandeln. Gibt zurück, ob ein neues Bild fertig ist.
    /// (Stauen sich Pakete, wird nur das letzte Bild umgewandelt – das spart viel Zeit.)
    pub fn feed(&mut self, data: &[u8]) -> Result<bool, String> {
        let mut err = [0 as c_char; 256];
        let len = c_int::try_from(data.len()).map_err(|_| "Paket zu groß".to_string())?;
        let r = unsafe { synqx_dec_decode(self.raw, data.as_ptr(), len, err.as_mut_ptr(), err.len() as c_int) };
        if r < 0 {
            return Err(err_text(&err));
        }
        Ok(r > 0)
    }

    /// Zuletzt dekodiertes Bild als RGBA (Deckkraft immer 255)
    pub fn rgba(&mut self) -> Result<Option<Frame>, String> {
        self.with_rgba((0, 0), |rgba, width, height| Frame { width, height, rgba: rgba.to_vec() })
    }

    /// Größe des zuletzt dekodierten Bildes, wie es das Gerät geschickt hat
    pub fn size(&self) -> Option<(u32, u32)> {
        let (mut w, mut h) = (0 as c_int, 0 as c_int);
        (unsafe { synqx_dec_size(self.raw, &mut w, &mut h) } != 0 && w > 0 && h > 0).then_some((w as u32, h as u32))
    }

    /// Zuletzt dekodiertes Bild als RGBA ausleihen (ohne Kopie): `f(rgba, breite, höhe)`.
    /// `ziel`: gleich scharf auf diese Größe verkleinern; (0, 0) oder größer als das Bild = Originalgröße
    pub fn with_rgba<T>(&mut self, ziel: (u32, u32), f: impl FnOnce(&[u8], u32, u32) -> T) -> Result<Option<T>, String> {
        let mut err = [0 as c_char; 256];
        let mut p: *const u8 = std::ptr::null();
        let (mut w, mut h) = (0 as c_int, 0 as c_int);
        let r = unsafe { synqx_dec_rgba(self.raw, ziel.0 as c_int, ziel.1 as c_int, &mut p, &mut w, &mut h, err.as_mut_ptr(), err.len() as c_int) };
        if r < 0 {
            return Err(err_text(&err));
        }
        if r == 0 || p.is_null() || w <= 0 || h <= 0 {
            return Ok(None);
        }
        let n = w as usize * h as usize * 4;
        let rgba = unsafe { std::slice::from_raw_parts(p, n) };
        Ok(Some(f(rgba, w as u32, h as u32)))
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { synqx_dec_close(self.raw) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_startet() {
        assert!(Decoder::new(false).is_ok());
        assert!(hevc_available());
        assert!(Decoder::new(true).is_ok());
        // Unsinn darf nicht abstürzen
        let mut d = Decoder::new(false).unwrap();
        let _ = d.decode(&[0, 0, 0, 1, 0x65, 1, 2, 3]);
        assert!(d.decode(&[]).unwrap().is_none());
    }

    /// Verkleinern ändert weder die Farben noch die gemeldete Größe; vergrößert wird nie
    #[test]
    fn verkleinert_farbtreu() {
        let mut d = Decoder::new(true).unwrap();
        assert!(d.size().is_none());
        assert!(d.feed(include_bytes!("../tests/farben/h265-voll.h265")).unwrap());
        let voll = d.rgba().unwrap().unwrap();
        assert_eq!(d.with_rgba((400, 400), |_, w, h| (w, h)).unwrap(), Some((320, 320)));
        let (klein, w, h) = d.with_rgba((144, 150), |p, w, h| (p.to_vec(), w, h)).unwrap().unwrap();
        assert_eq!((w, h, d.size()), (144, 150, Some((320, 320))));
        for i in 0..8 {
            let (fx, fy) = ((i % 4) * 2 + 1, (i / 4) * 2 + 1); // Mitte des Farbfelds in Achteln bzw. Vierteln
            let a = (fy * 80 * 320 + fx * 40) * 4;
            let b = ((fy * 150 / 4) * 144 + fx * 144 / 8) * 4;
            let off = (0..4).map(|k| voll.rgba[a + k].abs_diff(klein[b + k])).max().unwrap();
            assert!(off <= 3, "Feld {i}: {:?} statt {:?}", &klein[b..b + 4], &voll.rgba[a..a + 4]);
        }
    }

    /// Ganze Kette mit bekannten Farben (Testvideos: 320 x 320, 8 Farbfelder, siehe auch `mf.rs`)
    #[test]
    fn farben_stimmen_nach_dem_dekodieren() {
        let want: [[u8; 3]; 8] =
            [[0, 0, 0], [255, 255, 255], [128, 128, 128], [40, 40, 42], [200, 40, 40], [40, 180, 70], [30, 90, 220], [230, 190, 150]];
        let videos: [(&str, &[u8], bool, bool); 7] = [
            ("H.264 Vollbereich", include_bytes!("../tests/farben/h264-voll.h264"), false, false),
            ("H.264 begrenzt", include_bytes!("../tests/farben/h264-begrenzt.h264"), false, false),
            ("H.264 BT.601", include_bytes!("../tests/farben/h264-601.h264"), false, false),
            ("H.264 ohne Angabe", include_bytes!("../tests/farben/h264-ohne-angabe.h264"), false, false),
            ("H.265 Vollbereich", include_bytes!("../tests/farben/h265-voll.h265"), true, false),
            ("H.265 ohne Angabe", include_bytes!("../tests/farben/h265-ohne-angabe.h265"), true, false),
            ("H.265 Display P3", include_bytes!("../tests/farben/h265-p3.h265"), true, true),
        ];
        for (name, data, hevc, p3) in videos {
            let mut d = Decoder::new(hevc).unwrap();
            let f = d.decode(data).unwrap().unwrap_or_else(|| panic!("{name}: kein Bild"));
            assert_eq!((f.width, f.height, d.p3()), (320, 320, p3), "{name}");
            for (i, w) in want.iter().enumerate() {
                let p = (((i / 4) * 160 + 80) * 320 + (i % 4) * 80 + 40) * 4;
                let got = &f.rgba[p..p + 3];
                assert!(got.iter().zip(w).all(|(a, b)| a.abs_diff(*b) <= 4), "{name}, Feld {i}: {got:?} statt {w:?}");
            }
        }
    }
}
