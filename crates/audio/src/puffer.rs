//! Puffer zwischen Handy und Lautsprecher, für Windows und Linux gleich.
//!
//! Er sammelt anfangs 40 ms und wird bei Aussetzern größer (bis 300 ms), damit der Ton nicht ständig knackt.
//! Nach einem Stau im WLAN liegt aber mehr Ton bereit als nötig, und ohne Gegenmaßnahme liefe er bis zum Ende
//! der Verbindung hinter dem Bild her. Darum wird gemessen, wie viel auch im ungünstigsten Moment übrig bleibt.
//! Ist das zu viel, läuft der Ton unhörbar schneller (0,5 %, weniger als ein Zehntel eines Halbtons), bis er
//! wieder zum Bild passt. Wird es knapp, läuft er etwas langsamer: So gleichen sich auch die Uhren von Handy und
//! PC an, die nie genau gleich schnell gehen.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::RATE;

/// Zeitpunkte (Stereo-Paare) pro Millisekunde
const MS: usize = RATE / 1000;
const BASE: usize = 40 * MS;
const MAX: usize = 300 * MS;
/// mehr als so viel über dem Zielwert: nicht aufholen, sondern gleich kürzen
const TOO_MUCH: usize = 150 * MS;
/// so lange wird der niedrigste Stand gemessen, bevor sich das Tempo ändert
const WINDOW: usize = 2 * RATE;
/// so lange ohne Aussetzer, dann wird der Puffer wieder etwas kleiner
const CALM: usize = 20 * RATE;
/// darunter droht ein Aussetzer
const SCARCE: usize = 5 * MS;
/// Pause im Ton vom Handy (nichts zu hören), kein Aussetzer: Dafür braucht es keinen größeren Puffer
const PAUSE: Duration = Duration::from_millis(500);
const FASTER: f64 = 1.005;
const SLOWER: f64 = 0.997;

const TAPS: usize = 32;
const PHASES: usize = 256;

pub struct Buffer {
    data: VecDeque<[f32; 2]>,
    /// so viel wird gesammelt, bevor es (wieder) losgeht
    target: usize,
    playing: bool,
    /// Zielwert vor dem letzten Aussetzer (falls es doch nur eine Pause war)
    before: usize,
    arrived: Option<Instant>,
    /// gespielt seit dem letzten Aussetzer bzw. der letzten Verkleinerung
    calm: usize,
    /// niedrigster Stand im laufenden Messfenster und wie lange es schon läuft
    low: usize,
    window: usize,
    /// Tempo zum Aufholen (1 = normal)
    speed: f64,
    /// Eingangswerte je Ausgangswert (1 = das Gerät läuft auch mit 44,1 kHz)
    step: f64,
    /// Stelle zwischen zwei Eingangswerten (0..1)
    phase: f64,
    /// Gewichte je Zwischenstelle (gefensterter Sinc)
    filter: Vec<[f32; TAPS]>,
}

impl Buffer {
    pub fn new() -> Self {
        let mut b = Self {
            data: VecDeque::with_capacity(RATE),
            target: BASE,
            playing: false,
            before: BASE,
            arrived: None,
            calm: 0,
            low: usize::MAX,
            window: 0,
            speed: 1.0,
            step: 1.0,
            phase: 0.0,
            filter: vec![],
        };
        b.set_rate(RATE as u32);
        b
    }

    /// Rate des Ausgabegeräts: Weicht sie von 44,1 kHz ab, wird gleich mit umgerechnet
    pub fn set_rate(&mut self, rate: u32) {
        self.step = RATE as f64 / rate.max(1) as f64;
        self.filter = filter(0.48 / self.step.max(1.0));
    }

    pub fn clear(&mut self) {
        self.data.clear();
        self.playing = false;
        self.target = BASE;
        self.before = BASE;
        self.speed = 1.0;
        self.phase = 0.0;
        self.calm = 0;
        self.restart_window();
    }

    fn restart_window(&mut self) {
        self.low = usize::MAX;
        self.window = 0;
    }

    /// Ton vom Handy (Stereo, links und rechts abwechselnd)
    pub fn push(&mut self, s: &[i16]) {
        let now = Instant::now();
        let gap = self.arrived.replace(now).map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        self.add(s, gap);
    }

    /// `gap`: so lange kam vorher nichts
    fn add(&mut self, s: &[i16], gap: Duration) {
        if !self.playing && gap > PAUSE {
            self.target = self.before;
        }
        self.data.extend(s.chunks_exact(2).map(|p| [p[0] as f32 / 32768.0, p[1] as f32 / 32768.0]));
        if self.data.len() > self.target + TOO_MUCH {
            let n = self.data.len() - self.target;
            self.data.drain(..n);
        }
    }

    /// Bis zu `frames` Werte abholen. `device`: so viele liegen noch ungespielt im Ausgabegerät (0 = unbekannt).
    /// Kommt weniger zurück, reicht der Ton gerade nicht.
    pub fn pull(&mut self, frames: usize, device: usize, out: &mut Vec<[f32; 2]>) {
        out.clear();
        if !self.playing {
            if self.data.len() < self.target.max(TAPS) {
                return; // erst genug sammeln, dann gleichmäßig abspielen
            }
            self.playing = true;
            self.restart_window();
        }
        let step = self.step * self.speed;
        while out.len() < frames && self.data.len() >= TAPS {
            out.push(if self.phase == 0.0 && step == 1.0 { self.data[TAPS / 2 - 1] } else { self.between() });
            self.phase += step;
            let n = self.phase as usize;
            self.phase -= n as f64;
            self.data.drain(..n.min(self.data.len()));
        }
        let left = self.data.len().saturating_sub(TAPS) + device + if device > 0 { out.len() } else { 0 };
        let short = if device > 0 { left < SCARCE && self.data.len() < TAPS } else { out.len() < frames };
        if short {
            // Aussetzer: Puffer vergrößern und neu sammeln
            self.playing = false;
            self.before = self.target;
            self.target = (self.target + 40 * MS).min(MAX);
            self.calm = 0;
            self.speed = 1.0;
            return;
        }
        self.pace(left, (out.len() as f64 * self.step) as usize);
    }

    /// Tempo nach dem niedrigsten Stand der letzten zwei Sekunden richten
    fn pace(&mut self, left: usize, played: usize) {
        self.calm += played;
        if self.target > BASE && self.calm > CALM {
            self.target -= 10 * MS;
            self.calm = 0;
        }
        self.low = self.low.min(left);
        self.window += played;
        if self.window >= WINDOW {
            self.speed = match self.low {
                l if l > self.target => FASTER,
                l if l < SCARCE => SLOWER,
                _ => 1.0,
            };
            self.restart_window();
        }
    }

    /// Wert an der Stelle `phase` zwischen zwei Eingangswerten
    fn between(&self) -> [f32; 2] {
        let x = self.phase * PHASES as f64;
        let i = (x as usize).min(PHASES - 1);
        let t = (x - i as f64) as f32;
        let (a, b) = (&self.filter[i], &self.filter[i + 1]);
        let (mut l, mut r) = (0.0, 0.0);
        for (s, (a, b)) in self.data.iter().zip(a.iter().zip(b)) {
            let w = a + (b - a) * t;
            l += s[0] * w;
            r += s[1] * w;
        }
        [l, r]
    }
}

/// Gewichte für `PHASES` + 1 Stellen zwischen zwei Werten; `cut`: Grenze bezogen auf die Eingangsrate
fn filter(cut: f64) -> Vec<[f32; TAPS]> {
    use std::f64::consts::PI;
    let half = TAPS as f64 / 2.0;
    (0..=PHASES)
        .map(|p| {
            let mut f = [0f64; TAPS];
            for (i, v) in f.iter_mut().enumerate() {
                let x = i as f64 - (half - 1.0) - p as f64 / PHASES as f64;
                let sinc = if x.abs() < 1e-9 { 2.0 * cut } else { (2.0 * PI * cut * x).sin() / (PI * x) };
                let w = (x / half).clamp(-1.0, 1.0);
                *v = sinc * (0.42 + 0.5 * (PI * w).cos() + 0.08 * (2.0 * PI * w).cos()); // Blackman-Fenster
            }
            let sum: f64 = f.iter().sum();
            f.map(|v| (v / sum) as f32)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKET: usize = 480;

    fn tone(hz: f64, from: usize, n: usize) -> Vec<i16> {
        (from..from + n)
            .flat_map(|i| {
                let v = (16_000.0 * (2.0 * std::f64::consts::PI * hz * i as f64 / RATE as f64).sin()) as i16;
                [v, v]
            })
            .collect()
    }

    /// Verbindung nachspielen: Pakete vom Handy (Uhr um `drift` schneller als die des PCs), alle 10 ms holt das
    /// Gerät Ton. `stall`: von wann bis wann nichts ankommt (danach alles auf einmal).
    /// Rückgabe: Rückstand in ms je Sekunde und Anzahl der Aussetzer
    fn play(secs: usize, rate: u32, drift: f64, stall: std::ops::Range<f64>) -> (Vec<usize>, usize) {
        let mut b = Buffer::new();
        b.set_rate(rate);
        let (mut next, mut held, mut gaps, mut delay) = (0.0, 0, 0, vec![]);
        let mut out = vec![];
        let chunk = rate as usize / 100;
        for tick in 0..secs * 100 {
            let t = tick as f64 / 100.0;
            while next <= t {
                held += 1;
                if !stall.contains(&next) {
                    (0..std::mem::take(&mut held)).for_each(|_| b.add(&[1000; PACKET * 2], Duration::ZERO));
                }
                next += PACKET as f64 / RATE as f64 / (1.0 + drift);
            }
            let was = b.playing;
            b.pull(chunk, 0, &mut out);
            gaps += (was && !b.playing) as usize;
            if tick % 100 == 99 {
                delay.push(b.data.len() / MS);
            }
        }
        (delay, gaps)
    }

    #[test]
    fn nach_einem_stau_holt_der_ton_wieder_auf() {
        let (delay, gaps) = play(180, 44_100, 0.0, 5.0..5.15);
        assert_eq!(gaps, 1);
        assert!(delay[3] <= 45, "{delay:?}");
        assert!(delay[6] >= 100, "{delay:?}");
        assert!(delay[30] <= 90, "{delay:?}");
        assert!(delay[170] <= 55, "{delay:?}");
    }

    #[test]
    fn verschieden_schnelle_uhren_ohne_aussetzer() {
        for drift in [-0.001, 0.001] {
            let (delay, gaps) = play(240, 44_100, drift, 0.0..0.0);
            assert_eq!(gaps, 0, "{drift}");
            assert!(delay.iter().all(|d| *d <= 60), "{drift}: {:?}", delay.iter().max());
        }
    }

    #[test]
    fn andere_geraeterate_laeuft_nicht_leer() {
        for rate in [48_000, 96_000, 16_000] {
            let (delay, gaps) = play(60, rate, 0.0, 0.0..0.0);
            assert_eq!(gaps, 0, "{rate} Hz");
            assert!(delay.iter().all(|d| *d <= 60), "{rate} Hz: {:?}", delay.iter().max());
        }
    }

    /// Ton durch den Puffer schicken und den Anteil messen, der nicht dazugehört (in dB unter dem Ton)
    fn noise(rate: u32, speed: f64, hz: f64) -> f64 {
        let mut b = Buffer::new();
        b.set_rate(rate);
        b.speed = speed;
        let (mut out, mut all, mut fed) = (vec![], vec![], 0);
        while all.len() < rate as usize {
            while b.data.len() < BASE + 1000 {
                b.push(&tone(hz, fed, PACKET));
                fed += PACKET;
            }
            b.window = 0; // Tempo festhalten
            b.pull(441, 0, &mut out);
            all.extend(out.iter().map(|s| s[0] as f64));
        }
        let s = &all[1000..];
        let w = 2.0 * std::f64::consts::PI * hz * b.step * speed / RATE as f64;
        let n = s.len() as f64;
        let a = s.iter().enumerate().map(|(i, v)| v * (w * i as f64).sin()).sum::<f64>() * 2.0 / n;
        let c = s.iter().enumerate().map(|(i, v)| v * (w * i as f64).cos()).sum::<f64>() * 2.0 / n;
        let rest = s.iter().enumerate().map(|(i, v)| (v - a * (w * i as f64).sin() - c * (w * i as f64).cos()).powi(2)).sum::<f64>() / n;
        10.0 * ((a * a + c * c) / 2.0 / rest).log10()
    }

    #[test]
    fn umrechnen_bleibt_sauber() {
        for (rate, speed) in [(44_100, 1.0), (44_100, FASTER), (44_100, SLOWER), (48_000, 1.0), (48_000, FASTER)] {
            for hz in [440.0, 5_000.0, 12_000.0] {
                let db = noise(rate, speed, hz);
                assert!(db > 60.0, "{rate} Hz, Tempo {speed}, Ton {hz} Hz: nur {db:.0} dB");
            }
        }
    }

    #[test]
    fn sammelt_erst_und_kuerzt_zu_viel() {
        let mut b = Buffer::new();
        let mut out = vec![];
        b.push(&[1000; 100]);
        b.pull(64, 0, &mut out);
        assert!(out.is_empty(), "unter 40 ms: Stille");
        b.push(&vec![16384; BASE * 2]);
        b.pull(64, 0, &mut out);
        assert_eq!(out.len(), 64);
        b.push(&vec![1; (BASE + 400 * MS) * 2]);
        assert_eq!(b.data.len(), BASE);
        b.clear();
        b.pull(64, 0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn pausen_im_ton_vergroessern_den_puffer_nicht() {
        let mut b = Buffer::new();
        let mut out = vec![];
        for (gap, target) in [(3000, BASE), (3000, BASE), (100, BASE + 40 * MS), (3000, BASE + 40 * MS), (100, BASE + 80 * MS)] {
            b.add(&vec![1; MAX * 2], Duration::ZERO);
            b.pull(MAX * 2, 0, &mut out);
            assert!(!b.playing);
            b.add(&[1; 2], Duration::from_millis(gap));
            assert_eq!(b.target, target);
        }
    }

    /// Mit gemeldetem Gerätepuffer (Windows): leer ist es erst, wenn auch dort nichts mehr liegt
    #[test]
    fn geraetepuffer_zaehlt_mit() {
        let mut b = Buffer::new();
        let mut out = vec![];
        b.push(&vec![1; BASE * 2]);
        b.pull(BASE, 0, &mut out);
        let mut b = Buffer { playing: true, ..b };
        b.pull(BASE, 20 * MS, &mut out);
        assert!(b.playing);
        b.pull(BASE, 2 * MS, &mut out);
        assert!(!b.playing);
    }
}
