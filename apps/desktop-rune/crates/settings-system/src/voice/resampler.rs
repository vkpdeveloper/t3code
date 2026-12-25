//! Any microphone rate to the 16 kHz mono the recognisers read. Port of
//! `apps/web/src/speech/pcmResampler.ts`.

pub const TARGET_RATE: u32 = 16_000;
const TAPS: usize = 63;
const HISTORY: usize = 64;
const PHASES: usize = 64;

/// Low-pass filters before going down, keeping its place between blocks. Slower rates, such as a
/// Bluetooth headset on its 8 kHz call profile, are interpolated up instead.
pub struct Resampler {
    ratio: f64,
    kernels: Vec<f32>,
    history: [f32; HISTORY],
    position: usize,
    phase: f64,
    previous: f32,
}

impl Resampler {
    pub fn new(rate: u32) -> Self {
        let ratio = f64::from(rate.max(1)) / f64::from(TARGET_RATE);
        let kernels = if rate > TARGET_RATE { kernels(f64::from(rate)) } else { Vec::new() };
        // Going up, the first sample out lands on the first sample in.
        let phase = if ratio < 1.0 { 1.0 } else { 0.0 };
        Self { ratio, kernels, history: [0.0; HISTORY], position: 0, phase, previous: 0.0 }
    }

    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        if self.ratio == 1.0 {
            out.extend(samples.iter().map(|sample| sample.clamp(-1.0, 1.0)));
        } else if self.ratio < 1.0 {
            self.up(samples, out);
        } else {
            self.down(samples, out);
        }
    }

    /// The last few samples, still inside the filter.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if !self.kernels.is_empty() {
            self.down(&[0.0; HISTORY - 1], out);
        }
    }

    fn up(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        for &sample in samples {
            let delta = sample - self.previous;
            while self.phase <= 1.0 {
                out.push((self.previous + delta * self.phase as f32).clamp(-1.0, 1.0));
                self.phase += self.ratio;
            }
            self.phase -= 1.0;
            self.previous = sample;
        }
    }

    fn down(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        for &sample in samples {
            self.history[self.position] = sample;
            self.phase += 1.0;
            if self.phase >= self.ratio {
                self.phase -= self.ratio;
                // The output instant lies `phase` input samples before the newest one.
                let offset = self.phase * PHASES as f64;
                let row = offset.floor() as usize * HISTORY;
                let blend = offset.fract() as f32;
                let value: f32 = (0..HISTORY)
                    .map(|tap| {
                        let low = self.kernels[row + tap];
                        let high = self.kernels[row + HISTORY + tap];
                        let at = (self.position + HISTORY - tap) % HISTORY;
                        self.history[at] * (low + (high - low) * blend)
                    })
                    .sum();
                out.push(value.clamp(-1.0, 1.0));
            }
            self.position = (self.position + 1) % HISTORY;
        }
    }
}

/// A windowed sinc at each fractional delay, so every output is filtered at its exact position.
fn kernels(rate: f64) -> Vec<f32> {
    use std::f64::consts::PI;
    let middle = (TAPS - 1) as f64 / 2.0;
    let cutoff = 7_200.0 / rate;
    let mut kernels = Vec::with_capacity((PHASES + 1) * HISTORY);
    for phase in 0..=PHASES {
        let tap = |tap: usize| {
            let x = tap as f64 - middle - phase as f64 / PHASES as f64;
            if x.abs() > middle {
                return 0.0;
            }
            let sinc =
                if x == 0.0 { 2.0 * cutoff } else { (2.0 * PI * cutoff * x).sin() / (PI * x) };
            sinc * (0.54 + 0.46 * (PI * x / middle).cos())
        };
        let row: Vec<f64> = (0..HISTORY).map(tap).collect();
        let sum: f64 = row.iter().sum();
        kernels.extend(row.iter().map(|value| (value / sum) as f32));
    }
    kernels
}

/// How loud the microphone is, 0 to 1, twenty times a second, with brief peaks softened.
pub struct Meter {
    rate: f32,
    energy: f32,
    samples: u32,
    level: f32,
}

impl Meter {
    pub fn new(rate: u32) -> Self {
        Self { rate: rate as f32, energy: 0.0, samples: 0, level: 0.0 }
    }

    pub fn push(&mut self, samples: &[f32], mut on_level: impl FnMut(f32)) {
        for sample in samples {
            self.energy += sample * sample;
            self.samples += 1;
            let count = self.samples as f32;
            if count >= self.rate / 20.0 {
                let target = ((self.energy / count).sqrt() * 4.0).min(1.0);
                let time = if target > self.level { 0.075 } else { 0.2 };
                let decay = (-count / self.rate / time).exp();
                self.level = target + (self.level - target) * decay;
                on_level(self.level);
                self.energy = 0.0;
                self.samples = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hertz: f32, seconds: f32) -> Vec<f32> {
        let count = (rate as f32 * seconds) as usize;
        let step = std::f32::consts::TAU * hertz / rate as f32;
        (0..count).map(|index| (index as f32 * step).sin() * 0.5).collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn resample(rate: u32, input: &[f32]) -> Vec<f32> {
        let mut resampler = Resampler::new(rate);
        let mut out = Vec::new();
        // Odd blocks, as a sound card delivers them.
        for block in input.chunks(441) {
            resampler.push(block, &mut out);
        }
        out
    }

    #[test]
    fn keeps_speech_and_drops_what_would_alias() {
        for rate in [44_100, 48_000, 96_000] {
            let speech = resample(rate, &tone(rate, 440.0, 1.0));
            assert!((speech.len() as i64 - 16_000).abs() < 4, "{rate}: {}", speech.len());
            assert!((rms(&speech[200..]) - 0.3535).abs() < 0.01, "{rate}");
            let hiss = resample(rate, &tone(rate, 12_000.0, 1.0));
            assert!(rms(&hiss[200..]) < 0.01, "{rate}: {}", rms(&hiss[200..]));
        }
    }

    #[test]
    fn interpolates_slow_microphones_and_clamps_loud_ones() {
        let slow = resample(8_000, &tone(8_000, 200.0, 1.0));
        assert!((slow.len() as i64 - 16_000).abs() < 4);
        assert!((rms(&slow) - 0.3535).abs() < 0.01);
        assert_eq!(resample(16_000, &[1.5, -2.0, 0.25]), [1.0, -1.0, 0.25]);
    }

    #[test]
    fn meter_rises_with_sound_and_falls_in_silence() {
        let mut meter = Meter::new(48_000);
        let mut levels = Vec::new();
        meter.push(&tone(48_000, 300.0, 0.5), |level| levels.push(level));
        let loud = *levels.last().unwrap();
        assert_eq!(levels.len(), 10);
        assert!(loud > 0.9);
        meter.push(&[0.0; 24_000], |level| levels.push(level));
        assert!(*levels.last().unwrap() < 0.1);
    }
}
