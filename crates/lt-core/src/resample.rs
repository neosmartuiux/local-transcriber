//! Streaming resampler from the microphone's rate to 16 kHz (windowed sinc).

const OUT: usize = 16_000;
/// Zero crossings on each side.
const ZEROS: f64 = 16.0;

pub struct Resampler {
    /// Output sample n sits at input time n * step / phases.
    step: usize,
    phases: usize,
    /// One filter per phase, `2 * half` taps.
    taps: Vec<Vec<f32>>,
    half: usize,
    buf: Vec<f32>,
    /// Position of the next output in `buf`: whole samples, and phase.
    at: usize,
    phase: usize,
}

impl Resampler {
    pub fn new(rate: u32) -> Self {
        let rate = (rate as usize).max(1);
        let g = gcd(rate, OUT);
        let (step, phases) = (rate / g, OUT / g);
        let scale = (OUT as f64 / rate as f64).min(1.0);
        let half = (ZEROS / scale).ceil() as usize;
        let cut = scale * 0.94; // room for the filter's slope below the new Nyquist
        let taps = (0..phases)
            .map(|p| {
                let frac = p as f64 / phases as f64;
                let mut t: Vec<f64> = (0..2 * half)
                    .map(|i| {
                        let x = i as f64 - (half as f64 - 1.0) - frac;
                        let w = (std::f64::consts::FRAC_PI_2 * (x / half as f64).clamp(-1.0, 1.0)).cos().powi(2);
                        let a = std::f64::consts::PI * x * cut;
                        w * if a.abs() < 1e-9 { 1.0 } else { a.sin() / a }
                    })
                    .collect();
                let sum: f64 = t.iter().sum();
                t.iter_mut().for_each(|v| *v /= sum);
                t.into_iter().map(|v| v as f32).collect()
            })
            .collect();
        Self { step, phases, taps, half, buf: vec![0.0; half - 1], at: half - 1, phase: 0 }
    }

    pub fn push(&mut self, x: &[f32]) -> Vec<f32> {
        if self.step == self.phases {
            return x.to_vec();
        }
        self.buf.extend_from_slice(x);
        let mut out = Vec::with_capacity(x.len() * self.phases / self.step + 1);
        while self.at + self.half < self.buf.len() {
            let from = self.at + 1 - self.half;
            let seg = &self.buf[from..from + 2 * self.half];
            out.push(seg.iter().zip(&self.taps[self.phase]).map(|(a, b)| a * b).sum());
            self.phase += self.step;
            self.at += self.phase / self.phases;
            self.phase %= self.phases;
        }
        let drop = (self.at + 1 - self.half).min(self.buf.len());
        self.buf.drain(..drop);
        self.at -= drop;
        out
    }
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: u32, secs: f64) -> Vec<f32> {
        (0..(rate as f64 * secs) as usize).map(|i| (std::f64::consts::TAU * hz * i as f64 / rate as f64).sin() as f32).collect()
    }
    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn keeps_speech_and_removes_what_would_alias() {
        for rate in [8000, 16000, 22050, 44100, 48000, 96000] {
            let mut r = Resampler::new(rate);
            let out: Vec<f32> = tone(1000.0, rate, 1.0).chunks(441).flat_map(|c| r.push(c)).collect();
            assert!((out.len() as i64 - 16000).abs() < 150, "{rate}: {}", out.len());
            let want = tone(1000.0, 16000, 1.0);
            let err: Vec<f32> = out[200..15000].iter().zip(&want[200..]).map(|(a, b)| a - b).collect();
            assert!(rms(&err) < 0.01, "{rate}: error {}", rms(&err));
        }
        let mut r = Resampler::new(48000);
        let out = r.push(&tone(11000.0, 48000, 1.0));
        assert!(rms(&out[200..]) < 0.01, "alias {}", rms(&out[200..]));
    }
}
