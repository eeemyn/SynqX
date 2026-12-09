//! Ton-Ausgabe für iPhoneSpiegel: PCM (s16, Stereo, 44,1 kHz) über WASAPI.
//!
//! Eigener Thread, anpassender Puffer: klein bei gutem WLAN, größer wenn der Ton abreißt.
//! Läuft zu viel Ton auf, wird das Älteste verworfen, damit der Ton nie hinter dem Bild herläuft.
//! Lautstärke als 0..1 (wird mit einer Hörkurve angewendet), stumm = 0.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

const RATE: usize = 44_100;

#[derive(Clone)]
pub struct Player {
    tx: Sender<Cmd>,
    gain: Arc<AtomicU32>,
}

enum Cmd {
    Pcm(Vec<i16>),
    Flush,
}

impl Player {
    /// Startet den Ton-Thread. Fehlt ein Ausgabegerät, wird der Ton verworfen
    /// und später erneut versucht.
    pub fn start() -> Self {
        let (tx, rx) = channel();
        let gain = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let g = gain.clone();
        std::thread::Builder::new()
            .name("ton".into())
            .spawn(move || run(rx, g))
            .expect("Ton-Thread");
        Self { tx, gain }
    }

    /// Lautstärke 0..1 (linear auf dem Regler, intern mit Hörkurve).
    pub fn set_volume(&self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        // -40 dB .. 0 dB, 0 = stumm
        let g = if v <= 0.0 { 0.0 } else { 10f32.powf((v - 1.0) * 40.0 / 20.0) };
        self.gain.store(g.to_bits(), Ordering::Relaxed);
    }

    pub fn push(&self, samples: Vec<i16>) {
        let _ = self.tx.send(Cmd::Pcm(samples));
    }

    pub fn flush(&self) {
        let _ = self.tx.send(Cmd::Flush);
    }
}

#[cfg(not(windows))]
fn run(rx: Receiver<Cmd>, _gain: Arc<AtomicU32>) {
    while rx.recv().is_ok() {}
}

#[cfg(windows)]
fn run(rx: Receiver<Cmd>, gain: Arc<AtomicU32>) {
    use windows::Win32::System::Com::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut queue: VecDeque<i16> = VecDeque::with_capacity(RATE);
    loop {
        match wasapi::Out::open() {
            Ok(out) => {
                if !pump(&out, &rx, &gain, &mut queue) {
                    return; // App beendet
                }
                // Gerät weg (z. B. Kopfhörer abgesteckt): neu öffnen
            }
            Err(_) => {
                // kein Gerät: Ton verwerfen, in 1 s erneut versuchen
                let deadline = std::time::Instant::now() + Duration::from_secs(1);
                while std::time::Instant::now() < deadline {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                queue.clear();
            }
        }
    }
}

/// Gibt false zurück, wenn die App beendet wurde.
///
/// Anpassender Puffer: Bei gutem WLAN bleibt er klein (geringe Verzögerung). Reißt der Ton ab,
/// weil Pakete stoßweise kommen, wird er größer (bis 300 ms) und erst wieder abgespielt, wenn
/// genug da ist – statt ständig zu knacken. Nach 20 s ohne Aussetzer schrumpft er langsam zurück.
#[cfg(windows)]
fn pump(out: &wasapi::Out, rx: &Receiver<Cmd>, gain: &AtomicU32, queue: &mut VecDeque<i16>) -> bool {
    const MS: usize = RATE / 1000 * 2; // Werte pro Millisekunde (Stereo)
    const BASE: usize = 40 * MS;
    const MAX: usize = 300 * MS;
    let mut target = BASE;
    let mut playing = false;
    let mut calm = std::time::Instant::now();
    let mut checked = std::time::Instant::now();
    loop {
        // Standard-Ausgabegerät gewechselt (z. B. Kopfhörer eingesteckt)? Dann dorthin wechseln.
        if checked.elapsed() > Duration::from_secs(1) {
            checked = std::time::Instant::now();
            if wasapi::default_id().is_some_and(|id| id != out.id) {
                return true;
            }
        }
        let mut flushed = false;
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(Cmd::Pcm(s)) => queue.extend(s),
            Ok(Cmd::Flush) => flushed = true,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
        while let Ok(c) = rx.try_recv() {
            match c {
                Cmd::Pcm(s) => queue.extend(s),
                Cmd::Flush => {
                    queue.clear();
                    flushed = true;
                }
            }
        }
        if flushed {
            queue.clear();
            playing = false;
            target = BASE;
        }
        // Viel zu viel aufgelaufen (z. B. nach einem Stau): auf den Zielwert kürzen,
        // damit der Ton nicht hinter dem Bild herläuft
        if queue.len() > target + 150 * MS {
            let n = queue.len() - target;
            queue.drain(..n - n % 2);
        }
        if !playing {
            if queue.len() < target {
                continue; // erst genug sammeln, dann gleichmäßig abspielen
            }
            playing = true;
        }
        let g = f32::from_bits(gain.load(Ordering::Relaxed));
        let left = match out.write(queue, g) {
            Ok(l) => l,
            Err(_) => return true,
        };
        if queue.is_empty() && left < 5 {
            // Aussetzer: Puffer vergrößern und neu sammeln
            playing = false;
            target = (target + 40 * MS).min(MAX);
            calm = std::time::Instant::now();
        } else if target > BASE && calm.elapsed() > Duration::from_secs(20) {
            target -= 10 * MS;
            calm = std::time::Instant::now();
        }
    }
}

#[cfg(windows)]
mod wasapi {
    use super::*;
    use windows::core::*;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;

    /// Kennung des aktuellen Standard-Ausgabegeräts
    pub fn default_id() -> Option<String> {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            let p = dev.GetId().ok()?;
            let id = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            id
        }
    }

    pub struct Out {
        pub id: String,
        client: IAudioClient,
        render: IAudioRenderClient,
        frames: u32,
    }

    impl Out {
        pub fn open() -> Result<Self> {
            unsafe {
                let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
                let id = {
                    let p = dev.GetId()?;
                    let id = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    id
                };
                let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
                let fmt = WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_PCM as u16,
                    nChannels: 2,
                    nSamplesPerSec: RATE as u32,
                    nAvgBytesPerSec: (RATE * 4) as u32,
                    nBlockAlign: 4,
                    wBitsPerSample: 16,
                    cbSize: 0,
                };
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    400_000, // 40 ms
                    0,
                    &fmt,
                    None,
                )?;
                let frames = client.GetBufferSize()?;
                let render: IAudioRenderClient = client.GetService()?;
                client.Start()?;
                Ok(Self { id, client, render, frames })
            }
        }

        /// Schreibt so viel wie Platz ist. Gibt zurück, wie viele Millisekunden danach noch im
        /// Gerätepuffer liegen (0 = gleich ist Stille).
        pub fn write(&self, queue: &mut VecDeque<i16>, gain: f32) -> Result<u32> {
            unsafe {
                let padding = self.client.GetCurrentPadding()?;
                let free = self.frames.saturating_sub(padding);
                let n = free.min((queue.len() / 2) as u32);
                let left_ms = (padding + n) * 1000 / RATE as u32;
                if n == 0 {
                    return Ok(left_ms);
                }
                let p = self.render.GetBuffer(n)? as *mut i16;
                let out = std::slice::from_raw_parts_mut(p, n as usize * 2);
                for (o, s) in out.iter_mut().zip(queue.drain(..n as usize * 2)) {
                    *o = (s as f32 * gain).clamp(-32768.0, 32767.0) as i16;
                }
                self.render.ReleaseBuffer(n, 0)?;
                Ok(left_ms)
            }
        }
    }

    impl Drop for Out {
        fn drop(&mut self) {
            unsafe {
                let _ = self.client.Stop();
            }
        }
    }
}
