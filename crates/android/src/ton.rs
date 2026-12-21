//! Ton umrechnen: Android liefert 48 kHz, die Wiedergabe läuft (wie bei AirPlay) mit 44,1 kHz.
//!
//! Gefensterter Sinc-Filter mit festen Stützstellen (44 100 / 48 000 = 147 / 160). Das einfache lineare
//! Umrechnen vorher dämpfte die Höhen und erzeugte hörbare Nebentöne.

const UP: usize = 147;
const DOWN: usize = 160;
const TAPS: usize = 64;

pub struct Resampler {
    /// Filter je Zwischenstelle
    filter: Vec<[f32; TAPS]>,
    /// noch gebrauchte Eingangswerte (Stereo)
    buf: Vec<[f32; 2]>,
    /// nächster Ausgangswert: Stelle in `buf` und Zwischenstelle (0..UP)
    at: usize,
    phase: usize,
}

impl Default for Resampler {
    fn default() -> Self {
        // Grenze knapp unter der halben Zielrate, bezogen auf die Eingangsrate
        let cut = 0.5 * UP as f64 / DOWN as f64 * 0.95;
        let half = TAPS as f64 / 2.0;
        let filter = (0..UP)
            .map(|p| {
                let mut f = [0f64; TAPS];
                for (i, v) in f.iter_mut().enumerate() {
                    let x = i as f64 - (half - 1.0) - p as f64 / UP as f64;
                    let sinc = if x.abs() < 1e-9 { 2.0 * cut } else { (2.0 * std::f64::consts::PI * cut * x).sin() / (std::f64::consts::PI * x) };
                    let w = (x / half).clamp(-1.0, 1.0);
                    // Blackman-Fenster
                    let win = 0.42 + 0.5 * (std::f64::consts::PI * w).cos() + 0.08 * (2.0 * std::f64::consts::PI * w).cos();
                    *v = sinc * win;
                }
                let sum: f64 = f.iter().sum();
                f.map(|v| (v / sum) as f32)
            })
            .collect();
        Self { filter, buf: vec![[0.0; 2]; TAPS / 2 - 1], at: 0, phase: 0 }
    }
}

impl Resampler {
    /// Eingang und Ausgang: Stereo, abwechselnd links/rechts
    pub fn process(&mut self, input: &[i16]) -> Vec<i16> {
        self.buf.extend(input.chunks_exact(2).map(|s| [s[0] as f32, s[1] as f32]));
        let mut out = Vec::with_capacity(input.len() * UP / DOWN + 4);
        while self.at + TAPS <= self.buf.len() {
            let (mut l, mut r) = (0f32, 0f32);
            for (s, f) in self.buf[self.at..self.at + TAPS].iter().zip(&self.filter[self.phase]) {
                l += s[0] * f;
                r += s[1] * f;
            }
            out.push(l.round().clamp(-32768.0, 32767.0) as i16);
            out.push(r.round().clamp(-32768.0, 32767.0) as i16);
            self.phase += DOWN;
            self.at += self.phase / UP;
            self.phase %= UP;
        }
        let used = self.at.min(self.buf.len());
        self.buf.drain(..used);
        self.at -= used;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, secs: f64) -> Vec<i16> {
        (0..(48_000.0 * secs) as usize)
            .flat_map(|i| {
                let v = (20_000.0 * (2.0 * std::f64::consts::PI * hz * i as f64 / 48_000.0).sin()).round() as i16;
                [v, -v]
            })
            .collect()
    }

    /// Anteil des Tons `hz` (Amplitude) und Rest (Effektivwert) im umgerechneten Signal
    fn measure(out: &[i16], hz: f64) -> (f64, f64) {
        let l: Vec<f64> = out.chunks_exact(2).map(|s| s[0] as f64).skip(200).collect();
        let n = l.len() as f64;
        let w = 2.0 * std::f64::consts::PI * hz / 44_100.0;
        // kleinste Quadrate für a·sin + b·cos (über viele Schwingungen nahezu unabhängig)
        let a = l.iter().enumerate().map(|(i, v)| v * (w * i as f64).sin()).sum::<f64>() * 2.0 / n;
        let b = l.iter().enumerate().map(|(i, v)| v * (w * i as f64).cos()).sum::<f64>() * 2.0 / n;
        let rest = l.iter().enumerate().map(|(i, v)| (v - a * (w * i as f64).sin() - b * (w * i as f64).cos()).powi(2)).sum::<f64>() / n;
        ((a * a + b * b).sqrt(), rest.sqrt())
    }

    #[test]
    fn laenge_stimmt_in_kleinen_paketen() {
        let mut r = Resampler::default();
        let total: usize = (0..100).map(|_| r.process(&vec![1000i16; 960 * 2]).len() / 2).sum();
        // 2 s → 88 200 Werte bei 44,1 kHz (der Filter hält höchstens ein paar Werte zurück)
        assert!((total as i64 - 88_200).abs() <= 40, "{total}");
    }

    #[test]
    fn toene_bleiben_sauber_auch_die_hoehen() {
        for hz in [440.0, 5_000.0, 15_000.0] {
            let mut r = Resampler::default();
            // Paketgrenzen dürfen nicht hörbar sein: ungerade Paketgrößen
            let out: Vec<i16> = sine(hz, 1.0).chunks(2 * 333).flat_map(|p| r.process(p)).collect();
            let (amp, rest) = measure(&out, hz);
            assert!((amp - 20_000.0).abs() < 300.0, "{hz} Hz: Lautstärke {amp:.0}");
            assert!(rest < 30.0, "{hz} Hz: Störanteil {rest:.1}");
        }
    }

    #[test]
    fn zu_hohe_toene_werden_nicht_gespiegelt() {
        // 23,5 kHz gibt es bei 44,1 kHz nicht: muss verschwinden statt als 20,6-kHz-Ton aufzutauchen
        let mut r = Resampler::default();
        let out = r.process(&sine(23_500.0, 0.5));
        let peak = out.iter().skip(400).map(|v| v.unsigned_abs()).max().unwrap();
        assert!(peak < 200, "{peak}");
    }
}
