//! Ton-Ausgabe für SynqX: PCM (s16, Stereo, 44,1 kHz) über WASAPI (Windows) bzw. cpal (Linux).
//!
//! Eigener Thread, anpassender Puffer: klein bei gutem WLAN, größer wenn der Ton abreißt.
//! Das Ausgabegerät ist nur offen, solange Ton kommt: Ein laufender (auch stiller) Tonstrom hält den
//! Computer sonst wach, obwohl SynqX nur im Hintergrund auf ein Handy wartet.
//! Läuft nach einem Stau zu viel Ton auf, holt er unhörbar auf, damit er nicht hinter dem Bild herläuft (`puffer`).
//! Lautstärke als 0..1 (wird mit einer Hörkurve angewendet), stumm = 0.

mod puffer;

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

/// Linux: Ausgabe über cpal (ALSA/PulseAudio/PipeWire)
#[cfg(not(windows))]
fn run(rx: Receiver<Cmd>, gain: Arc<AtomicU32>) {
    use std::sync::Mutex;
    let shared = Arc::new(Mutex::new(unix::Queue::new()));
    let mut quick = 0u32;
    let mut sleeping = true;
    loop {
        if sleeping {
            let Some(s) = wait_for_sound(&rx) else { return };
            shared.lock().unwrap_or_else(|e| e.into_inner()).buf.push(&s);
            sleeping = false;
        }
        let Some(out) = unix::open(shared.clone(), gain.clone()) else {
            // kein Gerät: Ton verwerfen, in 1 s erneut versuchen
            if !idle(&rx, Duration::from_secs(1)) {
                return;
            }
            if let Ok(mut q) = shared.lock() {
                q.buf.clear();
            }
            sleeping = true;
            continue;
        };
        let opened = std::time::Instant::now();
        let mut heard = opened;
        loop {
            let cmd = match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if matches!(cmd, Some(Cmd::Pcm(_))) {
                heard = std::time::Instant::now();
            }
            let mut q = shared.lock().unwrap_or_else(|e| e.into_inner());
            match cmd {
                Some(Cmd::Pcm(s)) => q.buf.push(&s),
                Some(Cmd::Flush) => q.buf.clear(),
                None => {}
            }
            while let Ok(c) = rx.try_recv() {
                match c {
                    Cmd::Pcm(s) => q.buf.push(&s),
                    Cmd::Flush => q.buf.clear(),
                }
            }
            if q.failed {
                // Gerät weg (z. B. Kopfhörer abgesteckt): neu öffnen
                q.failed = false;
                break;
            }
            if heard.elapsed() > IDLE_CLOSE {
                q.buf.clear();
                sleeping = true;
                break;
            }
        }
        drop(out);
        if sleeping {
            continue;
        }
        // Gerät fällt gleich nach dem Öffnen wieder aus: nicht ständig neu öffnen
        let wait = reopen_wait(&mut quick, opened.elapsed());
        if !wait.is_zero() && !idle(&rx, wait) {
            return;
        }
    }
}

/// So lange ohne neuen Ton bleibt das Ausgabegerät offen (kurze Pausen sollen nichts verzögern)
const IDLE_CLOSE: Duration = Duration::from_secs(10);

/// Schläft, bis Ton kommt. None = die App wurde beendet.
fn wait_for_sound(rx: &Receiver<Cmd>) -> Option<Vec<i16>> {
    loop {
        match rx.recv().ok()? {
            Cmd::Pcm(s) if !s.is_empty() => return Some(s),
            _ => {}
        }
    }
}

/// Wartet (Ton wird verworfen). Gibt false zurück, wenn die App beendet wurde.
fn idle(rx: &Receiver<Cmd>, wait: Duration) -> bool {
    let deadline = std::time::Instant::now() + wait;
    while std::time::Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
    true
}

/// Pause vor dem erneuten Öffnen: lief das Gerät nur kurz (unter 2 s), wächst sie (0,5 s, 1 s … höchstens 5 s),
/// sonst sofort neu öffnen (normaler Gerätewechsel). `quick` zählt kurze Läufe in Folge.
fn reopen_wait(quick: &mut u32, ran: Duration) -> Duration {
    if ran >= Duration::from_secs(2) {
        *quick = 0;
        return Duration::ZERO;
    }
    *quick = quick.saturating_add(1);
    Duration::from_millis(500u64.saturating_mul(*quick as u64).min(5000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schlaeft_bis_ton_kommt() {
        let (tx, rx) = channel();
        tx.send(Cmd::Flush).unwrap();
        tx.send(Cmd::Pcm(vec![])).unwrap();
        tx.send(Cmd::Pcm(vec![1, 2])).unwrap();
        assert_eq!(wait_for_sound(&rx), Some(vec![1, 2]));
        drop(tx);
        assert_eq!(wait_for_sound(&rx), None);
    }

    #[test]
    fn neu_oeffnen_ohne_dauerschleife() {
        let mut q = 0;
        // normaler Wechsel (Kopfhörer eingesteckt): sofort
        assert_eq!(reopen_wait(&mut q, Duration::from_secs(30)), Duration::ZERO);
        // fällt immer gleich wieder aus: wachsende Pause, höchstens 5 s
        let w: Vec<u64> = (0..12).map(|_| reopen_wait(&mut q, Duration::from_millis(10)).as_millis() as u64).collect();
        assert_eq!(&w[..3], &[500, 1000, 1500]);
        assert_eq!(*w.last().unwrap(), 5000);
        // läuft wieder stabil: zurückgesetzt
        assert_eq!(reopen_wait(&mut q, Duration::from_secs(3)), Duration::ZERO);
        assert_eq!(reopen_wait(&mut q, Duration::ZERO).as_millis(), 500);
    }
}

#[cfg(not(windows))]
mod unix {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::sync::Mutex;

    use crate::puffer::Buffer;

    pub struct Queue {
        pub buf: Buffer,
        out: Vec<[f32; 2]>,
        pub failed: bool,
    }

    impl Queue {
        pub fn new() -> Self {
            Self { buf: Buffer::new(), out: vec![], failed: false }
        }

        /// Gerätepuffer füllen: `out` hat `channels` Kanäle, Quelle ist immer Stereo. Fehlt Ton, kommt Stille.
        pub fn fill(&mut self, out: &mut [f32], channels: usize, gain: f32) {
            self.buf.pull(out.len() / channels, 0, &mut self.out);
            out.fill(0.0);
            for (o, [l, r]) in out.chunks_exact_mut(channels).zip(&self.out) {
                if channels == 1 {
                    o[0] = (l + r) * 0.5 * gain;
                } else {
                    o[0] = l * gain;
                    o[1] = r * gain;
                }
            }
        }
    }

    /// Standard-Ausgabegerät mit 44,1 kHz öffnen (sonst mit dessen Rate, dann wird umgerechnet)
    pub fn open(q: Arc<Mutex<Queue>>, gain: Arc<AtomicU32>) -> Option<cpal::Stream> {
        let host = cpal::default_host();
        let dev = host.default_output_device()?;
        let def = dev.default_output_config().ok()?;
        let channels = def.channels().max(1);
        // 44,1 kHz, wenn das Gerät es kann; sonst die Geräterate mit einfacher Umrechnung
        let can_44 = dev
            .supported_output_configs()
            .ok()?
            .any(|c| c.channels() == channels && c.min_sample_rate() <= RATE as u32 && c.max_sample_rate() >= RATE as u32);
        let rate = if can_44 { RATE as u32 } else { def.sample_rate() };
        let config = cpal::StreamConfig { channels, sample_rate: rate, buffer_size: cpal::BufferSize::Default };
        let q2 = q.clone();
        q.lock().unwrap_or_else(|e| e.into_inner()).buf.set_rate(rate);
        let stream = dev
            .build_output_stream(
                config,
                move |out: &mut [f32], _| {
                    let g = f32::from_bits(gain.load(Ordering::Relaxed));
                    q.lock().unwrap_or_else(|e| e.into_inner()).fill(out, channels as usize, g);
                },
                move |_e| {
                    if let Ok(mut q) = q2.lock() {
                        q.failed = true;
                    }
                },
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(stream)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn kanaele_und_stille() {
            let mut q = Queue::new();
            let mut out = vec![1.0f32; 64];
            q.fill(&mut out, 2, 1.0);
            assert!(out.iter().all(|x| *x == 0.0));
            q.buf.push(&[16384, 0].repeat(RATE / 10));
            let mut six = vec![1.0f32; 60];
            q.fill(&mut six, 6, 0.5);
            assert_eq!(&six[..6], &[0.25, 0.0, 0.0, 0.0, 0.0, 0.0]);
            q.fill(&mut out, 1, 1.0);
            assert!(out.iter().all(|x| *x == 0.25));
        }
    }
}

#[cfg(windows)]
fn run(rx: Receiver<Cmd>, gain: Arc<AtomicU32>) {
    use windows::Win32::System::Com::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut queue = puffer::Buffer::new();
    let mut quick = 0u32;
    let mut sleeping = true;
    loop {
        if sleeping {
            let Some(s) = wait_for_sound(&rx) else { return };
            queue.push(&s);
            sleeping = false;
        }
        match wasapi::Out::open() {
            Ok(out) => {
                let opened = std::time::Instant::now();
                match pump(&out, &rx, &gain, &mut queue) {
                    End::Quit => return,
                    End::Idle => {
                        queue.clear();
                        sleeping = true;
                        continue;
                    }
                    End::Reopen => {}
                }
                // Gerät weg (z. B. Kopfhörer abgesteckt, AUDCLNT_E_DEVICE_INVALIDATED) oder anderes
                // Standardgerät: neu öffnen. Fällt es gleich wieder aus, erst kurz warten (keine Dauerschleife).
                drop(out);
                let wait = reopen_wait(&mut quick, opened.elapsed());
                if !wait.is_zero() {
                    if !idle(&rx, wait) {
                        return;
                    }
                    queue.clear();
                }
            }
            Err(_) => {
                // kein Gerät: Ton verwerfen, in 1 s erneut versuchen
                if !idle(&rx, Duration::from_secs(1)) {
                    return;
                }
                queue.clear();
                sleeping = true;
            }
        }
    }
}

/// Warum `pump` aufgehört hat
#[cfg(windows)]
enum End {
    /// App beendet
    Quit,
    /// Gerät weg oder anderes Standardgerät: neu öffnen
    Reopen,
    /// seit `IDLE_CLOSE` kein Ton mehr: Gerät schließen
    Idle,
}

/// Ton abspielen, bis einer der Gründe in `End` eintritt (Größe und Tempo des Puffers: siehe `puffer`)
#[cfg(windows)]
fn pump(out: &wasapi::Out, rx: &Receiver<Cmd>, gain: &AtomicU32, queue: &mut puffer::Buffer) -> End {
    let mut frames = vec![];
    let mut checked = std::time::Instant::now();
    let mut heard = std::time::Instant::now();
    loop {
        // Standard-Ausgabegerät gewechselt (z. B. Kopfhörer eingesteckt)? Dann dorthin wechseln.
        if checked.elapsed() > Duration::from_secs(1) {
            checked = std::time::Instant::now();
            if wasapi::default_id().is_some_and(|id| id != out.id) {
                return End::Reopen;
            }
        }
        if heard.elapsed() > IDLE_CLOSE {
            return End::Idle;
        }
        let first = match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return End::Quit,
        };
        for c in first.into_iter().chain(rx.try_iter()) {
            match c {
                Cmd::Pcm(s) => {
                    queue.push(&s);
                    heard = std::time::Instant::now();
                }
                Cmd::Flush => queue.clear(),
            }
        }
        let g = f32::from_bits(gain.load(Ordering::Relaxed));
        if out.write(queue, &mut frames, g).is_err() {
            return End::Reopen;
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

        /// Schreibt so viel wie Platz ist (`tmp`: Zwischenspeicher)
        pub fn write(&self, queue: &mut puffer::Buffer, tmp: &mut Vec<[f32; 2]>, gain: f32) -> Result<()> {
            unsafe {
                let padding = self.client.GetCurrentPadding()?;
                // mindestens 1: ein leer gelaufenes Gerät ist nicht „unbekannt“
                queue.pull(self.frames.saturating_sub(padding) as usize, padding.max(1) as usize, tmp);
                if tmp.is_empty() {
                    return Ok(());
                }
                let n = tmp.len() as u32;
                let p = self.render.GetBuffer(n)? as *mut i16;
                let out = std::slice::from_raw_parts_mut(p, n as usize * 2);
                for (o, s) in out.iter_mut().zip(tmp.iter().flatten()) {
                    *o = (s * gain * 32768.0).clamp(-32768.0, 32767.0) as i16;
                }
                self.render.ReleaseBuffer(n, 0)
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
