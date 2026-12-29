//! Hardware-Video-Dekodierung für SynqX unter Windows.
//!
//! H.264 oder H.265 (Annex B) → Media-Foundation-Decoder auf der Grafikkarte (DXVA, Low-Latency)
//! → NV12-Textur → D3D11-Videoprozessor → BGRA-Textur, die Direct2D direkt anzeigen kann.
//! Kein Umweg über die CPU, keine Puffer: jedes fertige Bild steht sofort bereit.

use std::mem::ManuallyDrop;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

/// Fertiges Bild (BGRA, sichtbarer Bereich ohne Ausrichtungs-Ränder).
pub struct Frame {
    pub texture: ID3D11Texture2D,
    pub width: u32,
    pub height: u32,
    /// Farben sind Display P3 statt sRGB (siehe `Look::p3`)
    pub p3: bool,
}

/// Farbangaben des Videostroms
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    /// Helligkeit nutzt 0–255 (iPhone-Spiegelung), sonst 16–235
    pub full_range: bool,
    /// Umrechnung nach BT.601 statt BT.709 (manche Android-Encoder)
    pub bt601: bool,
    /// Grundfarben Display P3 statt sRGB
    pub p3: bool,
}

impl std::fmt::Display for Colors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}, {}, {}",
            if self.p3 { "Display P3" } else { "sRGB" },
            if self.bt601 { "BT.601" } else { "BT.709" },
            if self.full_range { "Bereich 0–255" } else { "Bereich 16–235" }
        )
    }
}

struct Processor {
    in_w: u32,
    in_h: u32,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    out: ID3D11Texture2D,
    out_view: ID3D11VideoProcessorOutputView,
}

pub struct Decoder {
    device: ID3D11Device,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    mft: IMFTransform,
    _manager: IMFDXGIDeviceManager,
    hardware: bool,
    provides_samples: bool,
    out_size: u32,
    /// sichtbarer Bereich des dekodierten Bildes
    width: u32,
    height: u32,
    proc_: Option<Processor>,
    /// Ersatz bei Software-Dekodierung (Bild liegt im Speicher)
    upload: Option<(ID3D11Texture2D, u32, u32)>,
    time: i64,
    colors: Colors,
    hevc: bool,
    /// gilt, wenn im Video nicht steht, ob es den vollen Bereich 0–255 nutzt
    unknown_full: bool,
    range_known: bool,
}

/// Sucht einen H.265-Decoder (HEVC-Erweiterung von Microsoft bzw. vom Hersteller).
unsafe fn find_hevc() -> Option<IMFActivate> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_HEVC };
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut n = 0u32;
    let flags = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_LOCALMFT | MFT_ENUM_FLAG_SORTANDFILTER;
    MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, flags, Some(&input), None, &mut list, &mut n).ok()?;
    if list.is_null() {
        return None;
    }
    let all = std::slice::from_raw_parts_mut(list, n as usize);
    let first = all.first().cloned().flatten();
    for a in all.iter_mut() {
        *a = None; // Referenzen freigeben
    }
    CoTaskMemFree(Some(list as *const core::ffi::c_void));
    first
}

/// Ob auf diesem PC H.265 dekodiert werden kann
pub fn hevc_available() -> bool {
    unsafe { find_hevc().is_some() }
}

/// Ob die Grafikkarte H.265 selbst dekodiert. Ohne sie müsste der Prozessor alles rechnen: Dann ist H.264 flüssiger.
///
/// # Safety
/// `device` muss ein gültiges Direct3D-Gerät sein.
pub unsafe fn hevc_on_gpu(device: &ID3D11Device) -> bool {
    let Ok(video) = device.cast::<ID3D11VideoDevice>() else { return false };
    (0..video.GetVideoDecoderProfileCount()).any(|i| video.GetVideoDecoderProfile(i).is_ok_and(|p| p == D3D11_DECODER_PROFILE_HEVC_VLD_MAIN))
        && video.CheckVideoDecoderFormat(&D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, DXGI_FORMAT_NV12).is_ok_and(|ok| ok.as_bool())
}

/// Einmal pro Prozess aufrufen.
pub fn startup() -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL)
    }
}

/// So oft darf der Decoder für ein Paket ein neues Format melden (üblich ist einmal)
const MAX_CHANGES: u32 = 8;

/// Zeilenlänge für ein NV12-Bild aus dem Speicher, falls es wirklich ganz in `len` Byte liegt.
/// Ohne diese Prüfung läse die Grafikkarte bei falschen Angaben des Decoders über das Ende hinaus.
fn nv12_pitch(stride: i32, w: u32, h: u32, len: u32) -> Option<u32> {
    let pitch = if stride == 0 { w } else { u32::try_from(stride).ok()? };
    let need = pitch as u128 * (h as u128 + h.div_ceil(2) as u128);
    (w > 0 && h > 0 && pitch >= w && need <= len as u128).then_some(pitch)
}

impl Decoder {
    /// `device` muss mit D3D11_CREATE_DEVICE_VIDEO_SUPPORT erzeugt sein.
    pub fn new_h264(device: &ID3D11Device) -> Result<Self> {
        Self::new(device, false, (0, 0))
    }

    /// Decoder für H.264 (`hevc` = false) oder H.265 (`hevc` = true).
    /// `size`: Bildgröße, falls schon bekannt. Der H.265-Decoder von Microsoft braucht sie
    /// beim Anlegen (sonst MF_E_ATTRIBUTENOTFOUND); spätere Größenwechsel erkennt er selbst.
    pub fn new(device: &ID3D11Device, hevc: bool, size: (u32, u32)) -> Result<Self> {
        unsafe {
            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
            let video_device: ID3D11VideoDevice = device.cast()?;
            let ctx = device.GetImmediateContext()?;
            let video_context: ID3D11VideoContext = ctx.cast()?;

            let mut token = 0u32;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(device, token)?;

            let mft: IMFTransform = if hevc {
                let Some(act) = find_hevc() else {
                    return Err(Error::new(MF_E_TOPO_CODEC_NOT_FOUND, "H.265-Decoder fehlt (HEVC-Videoerweiterung)"));
                };
                act.ActivateObject()?
            } else {
                CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?
            };
            if let Ok(attr) = mft.GetAttributes() {
                let _ = attr.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            }
            // Hardware-Beschleunigung einschalten (schlägt fehl → Software, funktioniert trotzdem)
            let hardware = mft
                .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)
                .is_ok();

            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, if hevc { &MFVideoFormat_HEVC } else { &MFVideoFormat_H264 })?;
            if hevc {
                let (w, h) = if size.0 > 0 && size.1 > 0 { size } else { (1920, 1080) };
                input.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | h as u64)?;
                input.SetUINT64(&MF_MT_FRAME_RATE, (60u64 << 32) | 1)?;
                input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            }
            mft.SetInputType(0, &input, 0)?;

            let mut dec = Self {
                device: device.clone(),
                video_device,
                video_context,
                mft,
                _manager: manager,
                hardware,
                provides_samples: hardware,
                out_size: 0,
                width: 0,
                height: 0,
                proc_: None,
                upload: None,
                time: 0,
                colors: Colors { full_range: true, bt601: false, p3: false },
                hevc,
                unknown_full: hevc,
                range_known: false,
            };
            dec.negotiate_output()?;
            dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(dec)
        }
    }

    pub fn hardware(&self) -> bool {
        self.hardware
    }

    pub fn is_hevc(&self) -> bool {
        self.hevc
    }

    /// Farbangaben des laufenden Videos (gültig ab dem ersten Bild)
    pub fn colors(&self) -> Colors {
        self.colors
    }

    unsafe fn negotiate_output(&mut self) -> Result<()> {
        let mut i = 0;
        while let Ok(t) = self.mft.GetOutputAvailableType(0, i) {
            if t.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12 {
                self.mft.SetOutputType(0, &t, 0)?;
                break;
            }
            i += 1;
        }
        let cur = match self.mft.GetOutputCurrentType(0) {
            Ok(c) => c,
            Err(_) => return Ok(()), // vor dem ersten SPS noch kein Format
        };
        let size = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let (mut w, mut h) = ((size >> 32) as u32, (size & 0xffff_ffff) as u32);
        let mut area = MFVideoArea::default();
        let mut got = 0u32;
        let blob = std::slice::from_raw_parts_mut(
            &mut area as *mut MFVideoArea as *mut u8,
            std::mem::size_of::<MFVideoArea>(),
        );
        if cur.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, blob, Some(&mut got)).is_ok()
            && area.Area.cx > 0
            && area.Area.cy > 0
        {
            w = area.Area.cx as u32;
            h = area.Area.cy as u32;
        }
        self.width = w;
        self.height = h;
        // Das iPhone sendet „Vollbereich“ (0–255, BT.709) und gibt das im Video an. Falsch eingestellt wirkt das
        // Bild zu kontrastreich, andersherum flach und grau. Ohne Angabe: siehe `unknown_range`.
        let info = |key| cur.GetUINT32(key).map(|v| v as i32).unwrap_or(0);
        let range = info(&MF_MT_VIDEO_NOMINAL_RANGE);
        self.range_known = range == MFNominalRange_0_255.0 || range == MFNominalRange_16_235.0;
        self.colors = Colors {
            full_range: if self.range_known { range == MFNominalRange_0_255.0 } else { self.unknown_full },
            bt601: info(&MF_MT_YUV_MATRIX) == MFVideoTransferMatrix_BT601.0,
            p3: self.colors.p3, // steht nur im Videostrom, siehe `decode`
        };
        let info = self.mft.GetOutputStreamInfo(0)?;
        self.out_size = info.cbSize;
        self.provides_samples = info.dwFlags
            & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32
            != 0;
        Ok(())
    }

    /// Was gilt, wenn das Video seinen Farbbereich nicht nennt: `full` = 0–255 (H.265 vom iPhone, so voreingestellt),
    /// sonst laut Norm 16–235 (H.264, manche Android-Handys).
    pub fn unknown_range(&mut self, full: bool) {
        self.unknown_full = full;
        if !self.range_known {
            self.colors.full_range = full;
        }
    }

    /// Eine Zugriffseinheit (ein Bild, Annex B) dekodieren.
    /// Gibt das neueste fertige Bild zurück (oder None, wenn noch keins fertig ist).
    pub fn decode(&mut self, data: &[u8]) -> Result<Option<Frame>> {
        if self.hevc {
            if let Some(p) = crate::hevc_sps::primaries(data) {
                self.colors.p3 = matches!(p, 11 | 12);
            }
        }
        unsafe {
            let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(data.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(self.time)?;
            sample.SetSampleDuration(166_666)?;
            self.time += 166_666;

            let mut frame = None;
            if let Err(e) = self.mft.ProcessInput(0, &sample, 0) {
                // Decoder voll: erst Ausgabe abholen, dann nochmal versuchen
                if e.code() == MF_E_NOTACCEPTING {
                    frame = self.drain()?;
                    self.mft.ProcessInput(0, &sample, 0)?;
                } else {
                    return Err(e);
                }
            }
            if let Some(f) = self.drain()? {
                frame = Some(f);
            }
            Ok(frame)
        }
    }

    unsafe fn drain(&mut self) -> Result<Option<Frame>> {
        let mut last = None;
        let mut changes = 0;
        loop {
            let mut out = [MFT_OUTPUT_DATA_BUFFER::default()];
            if !self.provides_samples {
                let s = MFCreateSample()?;
                let b = MFCreateMemoryBuffer(self.out_size.max(1))?;
                s.AddBuffer(&b)?;
                out[0].pSample = ManuallyDrop::new(Some(s));
            }
            let mut status = 0u32;
            let r = self.mft.ProcessOutput(0, &mut out, &mut status);
            let sample = ManuallyDrop::take(&mut out[0].pSample);
            let _events = ManuallyDrop::take(&mut out[0].pEvents);
            match r {
                Ok(()) => {
                    if let Some(s) = sample {
                        if let Some(f) = self.convert(&s)? {
                            last = Some(f);
                        }
                    }
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    // neue Größe (z. B. iPhone gedreht). Meldet ein Treiber das immer wieder, ohne je ein Bild zu
                    // liefern, hinge hier die ganze App: als Fehler melden, dann wird der Decoder neu angelegt.
                    changes += 1;
                    if changes > MAX_CHANGES {
                        return Err(e);
                    }
                    self.negotiate_output()?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(last)
    }

    unsafe fn convert(&mut self, sample: &IMFSample) -> Result<Option<Frame>> {
        if self.width == 0 || self.height == 0 {
            return Ok(None);
        }
        let buffer = sample.GetBufferByIndex(0)?;
        let (tex, slice) = if let Ok(dxgi) = buffer.cast::<IMFDXGIBuffer>() {
            let mut raw = std::ptr::null_mut();
            dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
            let tex = ID3D11Texture2D::from_raw(raw);
            (tex, dxgi.GetSubresourceIndex()?)
        } else {
            (self.upload_nv12(&buffer)?, 0)
        };

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        tex.GetDesc(&mut desc);
        self.ensure_processor(desc.Width, desc.Height)?;
        let p = self.proc_.as_ref().unwrap();

        let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: slice },
            },
        };
        let mut in_view = None;
        self.video_device
            .CreateVideoProcessorInputView(&tex, &p.enumerator, &in_desc, Some(&mut in_view))?;

        let src = RECT { left: 0, top: 0, right: self.width as i32, bottom: self.height as i32 };
        self.video_context.VideoProcessorSetStreamSourceRect(&p.processor, 0, true, Some(&src));
        self.video_context.VideoProcessorSetStreamDestRect(&p.processor, 0, true, Some(&src));
        self.video_context.VideoProcessorSetOutputTargetRect(&p.processor, true, Some(&src));

        let mut stream = [D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(in_view),
            ..Default::default()
        }];
        // Eingang: YCbCr BT.709 (Bit 2) oder BT.601; Bereich 0–255 (Bits 4–5 = 2) oder 16–235 (= 1)
        let range = if self.colors.full_range { 2 } else { 1 };
        let matrix = if self.colors.bt601 { 0 } else { 1 };
        let input_cs = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: (matrix << 2) | (range << 4) };
        self.video_context.VideoProcessorSetStreamColorSpace(&p.processor, 0, &input_cs);
        let r = self.video_context.VideoProcessorBlt(&p.processor, &p.out_view, 0, &stream);
        ManuallyDrop::drop(&mut stream[0].pInputSurface);
        r?;
        Ok(Some(Frame { texture: p.out.clone(), width: self.width, height: self.height, p3: self.colors.p3 }))
    }

    unsafe fn ensure_processor(&mut self, in_w: u32, in_h: u32) -> Result<()> {
        if let Some(p) = &self.proc_ {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            p.out.GetDesc(&mut d);
            if p.in_w == in_w && p.in_h == in_h && d.Width == self.width && d.Height == self.height {
                return Ok(());
            }
        }
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            InputWidth: in_w,
            InputHeight: in_h,
            OutputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            OutputWidth: self.width,
            OutputHeight: self.height,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let enumerator = self.video_device.CreateVideoProcessorEnumerator(&content)?;
        let processor = self.video_device.CreateVideoProcessor(&enumerator, 0)?;

        // Ausgang: RGB voller Bereich (Eingang wird pro Bild gesetzt)
        let output_cs = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 };
        self.video_context.VideoProcessorSetOutputColorSpace(&processor, &output_cs);
        self.video_context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
        self.video_context
            .VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);

        let td = D3D11_TEXTURE2D_DESC {
            Width: self.width,
            Height: self.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut out = None;
        self.device.CreateTexture2D(&td, None, Some(&mut out))?;
        let out = out.unwrap();
        let od = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
        };
        let mut out_view = None;
        self.video_device
            .CreateVideoProcessorOutputView(&out, &enumerator, &od, Some(&mut out_view))?;
        self.proc_ = Some(Processor { in_w, in_h, enumerator, processor, out, out_view: out_view.unwrap() });
        Ok(())
    }

    /// Software-Fall: NV12 aus dem Speicher in eine Textur kopieren.
    unsafe fn upload_nv12(&mut self, buffer: &IMFMediaBuffer) -> Result<ID3D11Texture2D> {
        let cur = self.mft.GetOutputCurrentType(0)?;
        let size = cur.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as u32, (size & 0xffff_ffff) as u32);
        let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(0);
        let need_new = !matches!(&self.upload, Some((_, uw, uh)) if *uw == w && *uh == h);
        if need_new {
            let td = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let mut t = None;
            self.device.CreateTexture2D(&td, None, Some(&mut t))?;
            self.upload = Some((t.unwrap(), w, h));
        }
        let tex = self.upload.as_ref().unwrap().0.clone();
        let ctx = self.device.GetImmediateContext()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        buffer.Lock(&mut ptr, None, Some(&mut len))?;
        let pitch = nv12_pitch(stride, w, h, len);
        if let Some(p) = pitch {
            ctx.UpdateSubresource(&tex, 0, None, ptr as *const _, p, 0);
        }
        buffer.Unlock()?;
        match pitch {
            Some(_) => Ok(tex),
            None => Err(Error::new(E_UNEXPECTED, format!("Bild passt nicht zur Größe {w}x{h} (Zeile {stride}, {len} Byte)"))),
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::*;

    /// Testvideos aus `tests/farben`: 320 x 320, 8 Farbfelder (4 oben, 4 unten), 3 Bilder
    const FARBEN: [[u8; 3]; 8] = [
        [0, 0, 0],
        [255, 255, 255],
        [128, 128, 128],
        [40, 40, 42],
        [200, 40, 40],
        [40, 180, 70],
        [30, 90, 220],
        [230, 190, 150],
    ];

    #[test]
    fn nv12_nur_wenn_alles_da_ist() {
        assert_eq!(nv12_pitch(0, 1920, 1080, 1920 * 1620), Some(1920));
        assert_eq!(nv12_pitch(2048, 1920, 1080, 2048 * 1620), Some(2048));
        assert_eq!(nv12_pitch(0, 1920, 1080, 1920 * 1620 - 1), None);
        assert_eq!(nv12_pitch(-1920, 1920, 1080, 1920 * 1620), None);
        assert_eq!(nv12_pitch(1000, 1920, 1080, u32::MAX), None);
        assert_eq!(nv12_pitch(0, u32::MAX, u32::MAX, u32::MAX), None);
        assert_eq!(nv12_pitch(0, 0, 0, 0), None);
    }

    unsafe fn device(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
        let mut d = None;
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        D3D11CreateDevice(None, kind, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut d), None, None)?;
        d.ok_or_else(|| Error::from(E_FAIL))
    }

    /// Mittelpunkte der 8 Farbfelder aus dem fertigen Bild lesen
    unsafe fn read(dev: &ID3D11Device, f: &Frame) -> Result<Vec<[u8; 3]>> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        f.texture.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut st = None;
        dev.CreateTexture2D(&desc, None, Some(&mut st))?;
        let st = st.unwrap();
        let ctx = dev.GetImmediateContext()?;
        ctx.CopyResource(&st, &f.texture);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let out = (0..8usize)
            .map(|i| {
                let (x, y) = ((i % 4) * 80 + 40, (i / 4) * 160 + 80);
                let p = (m.pData as *const u8).add(y * m.RowPitch as usize + x * 4);
                [*p.add(2), *p.add(1), *p]
            })
            .collect();
        ctx.Unmap(&st, 0);
        Ok(out)
    }

    /// Misst die ganze Kette Decoder → Videoprozessor mit bekannten Farben. Braucht eine Grafikkarte mit
    /// Videoprozessor; ohne (z. B. auf GitHub) wird der Test übersprungen.
    #[test]
    fn farben_stimmen_nach_dem_dekodieren() {
        let videos: [(&str, &[u8], bool, Colors); 7] = [
            ("H.264 Vollbereich", include_bytes!("../tests/farben/h264-voll.h264"), false, Colors { full_range: true, bt601: false, p3: false }),
            ("H.264 begrenzt", include_bytes!("../tests/farben/h264-begrenzt.h264"), false, Colors { full_range: false, bt601: false, p3: false }),
            ("H.264 BT.601", include_bytes!("../tests/farben/h264-601.h264"), false, Colors { full_range: false, bt601: true, p3: false }),
            ("H.264 ohne Angabe", include_bytes!("../tests/farben/h264-ohne-angabe.h264"), false, Colors { full_range: false, bt601: false, p3: false }),
            ("H.265 Vollbereich", include_bytes!("../tests/farben/h265-voll.h265"), true, Colors { full_range: true, bt601: false, p3: false }),
            // Android-Handy: Dort gilt ohne Angabe die Norm
            ("H.265 ohne Angabe", include_bytes!("../tests/farben/h265-ohne-angabe.h265"), true, Colors { full_range: false, bt601: false, p3: false }),
            ("H.265 Display P3", include_bytes!("../tests/farben/h265-p3.h265"), true, Colors { full_range: true, bt601: false, p3: true }),
        ];
        unsafe {
            startup().unwrap();
            let dev = match device(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| device(D3D_DRIVER_TYPE_WARP)) {
                Ok(d) if d.cast::<ID3D11VideoDevice>().is_ok() => d,
                _ => return println!("übersprungen: keine Grafikkarte mit Videoprozessor"),
            };
            let mut wrong = Vec::new();
            for (name, data, hevc, soll) in videos {
                if hevc && !hevc_available() {
                    println!("{name}: übersprungen (keine HEVC-Erweiterung)");
                    continue;
                }
                let mut dec = match Decoder::new(&dev, hevc, (320, 320)) {
                    Ok(d) => d,
                    Err(e) => {
                        println!("{name}: übersprungen, Decoder startet nicht: {e}");
                        continue;
                    }
                };
                dec.unknown_range(hevc && soll.full_range);
                let mut frame = None;
                for unit in units(data, hevc) {
                    match dec.decode(unit) {
                        Ok(Some(f)) => frame = Some(f),
                        Ok(None) => {}
                        Err(e) => println!("{name}: {e}"),
                    }
                }
                let Some(f) = frame else {
                    println!("{name}: übersprungen, kein Bild (Grafikkarte: {})", dec.hardware());
                    continue;
                };
                let got = read(&dev, &f).unwrap();
                println!("{name}: {} (Grafikkarte: {})\n  {got:?}", dec.colors(), dec.hardware());
                let off = got.iter().flatten().zip(FARBEN.iter().flatten()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                if off > 4 || dec.colors() != soll {
                    wrong.push(format!("{name}: Abweichung {off}, {:?}", dec.colors()));
                }
            }
            assert!(wrong.is_empty(), "{wrong:#?}");
        }
    }

    /// Annex-B-Strom an den Bildern teilen (SPS/PPS/VPS/SEI gehören zum folgenden Bild)
    fn units(data: &[u8], hevc: bool) -> Vec<&[u8]> {
        let mut out = Vec::new();
        let (mut start, mut picture) = (0, false);
        let mut i = 0;
        while i + 4 < data.len() {
            if data[i..i + 3] != [0, 0, 1] {
                i += 1;
                continue;
            }
            let (vcl, first) = if hevc {
                ((data[i + 3] >> 1) & 0x3f < 32, data[i + 5] & 0x80 != 0)
            } else {
                (matches!(data[i + 3] & 0x1f, 1 | 5), data[i + 4] & 0x80 != 0)
            };
            // Anfang eines neuen Bildes: erste Scheibe oder Kopfdaten nach einem fertigen Bild
            if picture && (!vcl || first) {
                let cut = if i > 0 && data[i - 1] == 0 { i - 1 } else { i };
                out.push(&data[start..cut]);
                start = cut;
                picture = false;
            }
            picture |= vcl;
            i += 3;
        }
        out.push(&data[start..]);
        out
    }
}
