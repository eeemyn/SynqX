//! Dekodieren in einem eigenen Thread (Linux).
//!
//! Die Oberfläche schickt fällige Videopakete der Reihe nach hierher; der Thread dekodiert sie
//! mit FFmpeg, wandelt nach RGBA und legt immer nur das neueste Bild ab.
//! So bremst das Dekodieren nie das Zeichnen, und bei Rucklern stauen sich keine alten Bilder.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use egui::{Color32, ColorImage};

use crate::drehbild::Abbild;

pub enum Cmd {
    /// neuen Decoder anlegen (H.265 oder H.264); der alte wird verworfen
    Open { hevc: bool, epoch: u32 },
    /// Decoder schließen (Verbindung getrennt / zurückgesetzt)
    Close { epoch: u32 },
    Packet(Vec<u8>),
    /// So groß wird das Bild gezeichnet (Bildschirmpixel): Danach wird schon hier scharf verkleinert.
    /// (0, 0) = Originalgröße
    Size(u32, u32),
}

pub struct Frame {
    pub epoch: u32,
    /// Größe, wie sie das Gerät geschickt hat (`image` kann kleiner sein)
    pub width: u32,
    pub height: u32,
    pub image: ColorImage,
    /// Bereich ohne schwarze Ränder [x, y, Breite, Höhe] (für den Foto-Modus), höchstens alle 100 ms neu
    pub crop: Option<[f32; 4]>,
    /// für die Dreherkennung
    pub klein: Abbild,
}

pub enum Note {
    Ready { epoch: u32, hevc: bool, hardware: bool },
    Failed { epoch: u32, hevc: bool, error: String },
    DecodeError(String),
    /// seit Sekunden Pakete, aber kein Bild
    NoPicture { epoch: u32 },
}

#[derive(Default)]
pub struct Slot {
    pub frame: Option<Frame>,
    pub notes: Vec<Note>,
}

pub struct Worker {
    tx: Sender<Cmd>,
    pub slot: Arc<Mutex<Slot>>,
    vivid: Arc<AtomicBool>,
}

impl Worker {
    pub fn start(vivid: bool, wake: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let slot: Arc<Mutex<Slot>> = Default::default();
        let s = slot.clone();
        let vivid = Arc::new(AtomicBool::new(vivid));
        let v = vivid.clone();
        let _ = std::thread::Builder::new().name("video".into()).spawn(move || run(rx, s, v, wake));
        Worker { tx, slot, vivid }
    }

    /// kräftige Farben an/aus (ab dem nächsten Bild)
    pub fn set_vivid(&self, on: bool) {
        self.vivid.store(on, Ordering::Relaxed);
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    /// neuestes Bild und Meldungen abholen
    pub fn take(&self) -> (Option<Frame>, Vec<Note>) {
        let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        (s.frame.take(), std::mem::take(&mut s.notes))
    }
}

fn run(rx: Receiver<Cmd>, slot: Arc<Mutex<Slot>>, vivid: Arc<AtomicBool>, wake: impl Fn()) {
    let mut colors: Option<(decoder::Look, decoder::Table)> = None;
    let mut dec: Option<decoder::Decoder> = None;
    let mut epoch = 0u32;
    let mut silence = decoder::Silence::default();
    let mut crop: Option<[f32; 4]> = None;
    let mut crop_at: Option<Instant> = None;
    let mut target = (0u32, 0u32);
    let note = |n: Note| {
        slot.lock().unwrap_or_else(|e| e.into_inner()).notes.push(n);
        wake();
    };
    while let Ok(first) = rx.recv() {
        // alles nehmen, was schon wartet: bei einem Stau nur das letzte Bild umwandeln
        let mut batch = vec![first];
        batch.extend(rx.try_iter());
        let mut fresh = false;
        for cmd in batch {
            match cmd {
                Cmd::Open { hevc, epoch: e } => {
                    epoch = e;
                    dec = None;
                    fresh = false;
                    crop = None;
                    crop_at = None;
                    silence.restart();
                    match decoder::Decoder::new(hevc) {
                        Ok(d) => {
                            note(Note::Ready { epoch, hevc: d.is_hevc(), hardware: d.hardware() });
                            dec = Some(d);
                        }
                        Err(error) => note(Note::Failed { epoch, hevc, error }),
                    }
                }
                Cmd::Close { epoch: e } => {
                    epoch = e;
                    dec = None;
                    fresh = false;
                    crop = None;
                }
                Cmd::Size(w, h) => {
                    if target != (w, h) {
                        target = (w, h);
                        fresh = dec.is_some(); // auch ein stehendes Bild in der neuen Größe zeigen
                    }
                }
                Cmd::Packet(data) => {
                    let Some(d) = dec.as_mut() else { continue };
                    let fed = d.feed(&data);
                    if silence.packet(Instant::now(), matches!(fed, Ok(true))) {
                        note(Note::NoPicture { epoch });
                    }
                    match fed {
                        Ok(got) => fresh |= got,
                        Err(e) => note(Note::DecodeError(e)),
                    }
                }
            }
        }
        let Some(d) = dec.as_mut().filter(|_| fresh) else { continue };
        let scan = crop_at.is_none_or(|t| t.elapsed().as_millis() >= 100);
        let look = decoder::Look { vivid: vivid.load(Ordering::Relaxed), p3: d.p3() };
        if look.is_neutral() {
            colors = None;
        } else if colors.as_ref().is_none_or(|(l, _)| *l != look) {
            colors = Some((look, decoder::Table::new(look)));
        }
        let Some((width, height)) = d.size() else { continue };
        let r = d.with_rgba(fitting(target, (width, height)), |rgba, w, h| {
            // im verkleinerten Bild jeden Punkt ansehen, damit der Rand genauso genau bleibt
            let found = if scan { scan_content(rgba, w, h, if w < width { 1 } else { 3 }) } else { None };
            let (kx, ky) = (width as f32 / w as f32, height as f32 / h as f32);
            let found = found.map(|[x, y, cw, ch]| [x * kx, y * ky, cw * kx, ch * ky]);
            let pixels: Vec<Color32> = match &colors {
                Some((_, t)) => rgba.chunks_exact(4).map(|p| t.apply(p[0], p[1], p[2])).map(|[r, g, b]| Color32::from_rgb(r, g, b)).collect(),
                None => rgba.chunks_exact(4).map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect(),
            };
            let hell = |i: usize| (pixels[i].r() as u32 * 77 + pixels[i].g() as u32 * 150 + pixels[i].b() as u32 * 29) >> 8;
            let klein = Abbild::aus_bild(width, height, w as usize, h as usize, hell);
            (ColorImage::new([w as usize, h as usize], pixels), found, klein)
        });
        match r {
            Ok(Some((image, found, klein))) => {
                if scan {
                    crop_at = Some(Instant::now());
                    if let Some(c) = found {
                        // kleine Schwankungen ignorieren, damit das Bild nicht zittert
                        let steady = crop.is_some_and(|old| old.iter().zip(c.iter()).all(|(a, b)| (a - b).abs() < 8.0));
                        if !steady {
                            crop = Some(c);
                        }
                    }
                }
                slot.lock().unwrap_or_else(|e| e.into_inner()).frame = Some(Frame { epoch, width, height, image, crop, klein });
                wake();
            }
            Ok(None) => {}
            Err(e) => note(Note::DecodeError(e)),
        }
    }
}

/// Zielgröße nur nutzen, wenn sie zum Bild passt. Gleich nach dem Drehen gilt sie noch für die alte Lage
fn fitting(target: (u32, u32), video: (u32, u32)) -> (u32, u32) {
    let (kx, ky) = (target.0 as f32 / video.0.max(1) as f32, target.1 as f32 / video.1.max(1) as f32);
    if kx > 0.0 && (kx / ky - 1.0).abs() < 0.03 {
        target
    } else if target.0 > 0 && (target.1 as f32 * video.1 as f32 / (target.0 as f32 * video.0 as f32) - 1.0).abs() < 0.03 {
        (target.1, target.0) // gerade gedreht: Das Gerät bleibt gleich groß
    } else {
        (0, 0)
    }
}

/// Bereich mit Inhalt (nicht fast schwarz) in einem RGBA-Bild suchen: [x, y, Breite, Höhe]. Prüft jeden `step`-ten Punkt.
pub fn scan_content(rgba: &[u8], w: u32, h: u32, step: u32) -> Option<[f32; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    if rgba.len() < (w * h * 4) as usize {
        return None;
    }
    for y in (0..h).step_by(step as usize) {
        let row = (y * w * 4) as usize;
        for x in (0..w).step_by(step as usize) {
            let p = row + (x * 4) as usize;
            if rgba[p] > 18 || rgba[p + 1] > 18 || rgba[p + 2] > 18 {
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
    Some([x0 as f32, y0 as f32, (x1 + step).min(w) as f32 - x0 as f32, (y1 + step).min(h) as f32 - y0 as f32])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nur Folgebilder, das erste Schlüsselbild fehlt: nach einigen Sekunden melden statt ewig zu warten
    #[test]
    fn pakete_ohne_schluesselbild() {
        let w = Worker::start(false, || ());
        w.send(Cmd::Open { hevc: false, epoch: 7 });
        let begin = Instant::now();
        let mut told = None;
        while told.is_none() && begin.elapsed().as_secs() < 12 {
            w.send(Cmd::Packet(vec![0, 0, 0, 1, 0x41, 0x9a, 0x24, 0x6c, 0x41, 0x4f, 0xfe]));
            std::thread::sleep(std::time::Duration::from_millis(30));
            told = w.take().1.into_iter().find_map(|n| if let Note::NoPicture { epoch } = n { Some(epoch) } else { None });
        }
        assert_eq!(told, Some(7));
        assert!(begin.elapsed() >= decoder::Silence::AFTER);
    }

    #[test]
    fn rand_erkennen() {
        // 100×60, schwarz, mit hellem Bereich x 20..80, y 10..50
        let (w, h) = (100u32, 60u32);
        let mut img = vec![0u8; (w * h * 4) as usize];
        for y in 10..50 {
            for x in 20..80 {
                let p = ((y * w + x) * 4) as usize;
                img[p] = 200;
            }
        }
        let c = scan_content(&img, w, h, 3).unwrap();
        assert!((c[0] - 21.0).abs() <= 3.0 && (c[1] - 12.0).abs() <= 3.0, "{c:?}");
        assert!((c[2] - 60.0).abs() <= 4.0 && (c[3] - 40.0).abs() <= 4.0, "{c:?}");
        assert!(scan_content(&vec![0u8; (w * h * 4) as usize], w, h, 3).is_none());
        let c = scan_content(&img, w, h, 1).unwrap();
        assert_eq!(c, [20.0, 10.0, 60.0, 40.0]);
    }

    #[test]
    fn zielgroesse_nur_wenn_sie_passt() {
        assert_eq!(fitting((600, 1303), (1320, 2868)), (600, 1303));
        assert_eq!(fitting((600, 1303), (2868, 1320)), (1303, 600));
        assert_eq!(fitting((600, 1303), (2064, 2752)), (0, 0));
        assert_eq!(fitting((0, 0), (1320, 2868)), (0, 0));
    }
}
