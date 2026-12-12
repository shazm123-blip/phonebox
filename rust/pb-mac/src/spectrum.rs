//! Demand-gated audio spectrum analyzer (`SpectrumAnalyzer.cs` macOS behavior + pure Rust 2048-pt FFT).

use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

use serde::Serialize;

use crate::util::{enabled_widgets, widget_type};

pub const WIDGET_TYPE: &str = "spectrum";
pub const BANDS: usize = 48;
pub const FPS: i32 = 30;
pub const FFT_SIZE: usize = 2048;
const MIN_HZ: f64 = 40.0;
const MAX_HZ: f64 = 16_000.0;
const FLOOR_DB: f64 = -66.0;
const TOP_DB: f64 = -6.0;
const SLOPE_DB_PER_OCTAVE: f64 = 3.0;

#[derive(Debug, Clone, Serialize)]
pub struct SpectrumResponse {
    pub shown: bool,
    pub active: bool,
    pub fps: i32,
    pub b: Option<Vec<i32>>,
}

pub struct SpectrumAnalyzer {
    config: Arc<pb_config::ConfigStore>,
}

impl SpectrumAnalyzer {
    pub fn new(config: Arc<pb_config::ConfigStore>) -> Arc<Self> {
        Arc::new(Self { config })
    }

    pub fn shown(&self) -> bool {
        let (cfg, _) = self.config.get_cached();
        enabled_widgets(&cfg)
            .into_iter()
            .any(|w| widget_type(w) == WIDGET_TYPE)
    }

    /// On macOS, `SpectrumAnalyzer` stays inactive (`active: false`, `b: null`), matching `SpectrumAnalyzer.cs:12-17`.
    pub fn want(&self) -> SpectrumResponse {
        SpectrumResponse {
            shown: self.shown(),
            active: self.active(),
            fps: FPS,
            b: self.frame(),
        }
    }

    pub fn active(&self) -> bool {
        false
    }

    pub fn frame(&self) -> Option<Vec<i32>> {
        None
    }
}

fn hann_window() -> &'static [f64; FFT_SIZE] {
    static WIN: OnceLock<[f64; FFT_SIZE]> = OnceLock::new();
    WIN.get_or_init(|| {
        let mut w = [0.0f64; FFT_SIZE];
        for (i, slot) in w.iter_mut().enumerate() {
            *slot = 0.5 * (1.0 - (2.0 * PI * i as f64 / (FFT_SIZE - 1) as f64).cos());
        }
        w
    })
}

fn fft_in_place(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = -2.0 * PI / len as f64;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let half = len / 2;
        for start in (0..n).step_by(len) {
            let (mut w_re, mut w_im) = (1.0f64, 0.0f64);
            for k in 0..half {
                let u_re = re[start + k];
                let u_im = im[start + k];
                let v_re = re[start + k + half] * w_re - im[start + k + half] * w_im;
                let v_im = re[start + k + half] * w_im + im[start + k + half] * w_re;
                re[start + k] = u_re + v_re;
                im[start + k] = u_im + v_im;
                re[start + k + half] = u_re - v_re;
                im[start + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
        }
        len <<= 1;
    }
}

/// Computes 48 log-spaced band levels (0–100) from 2048 mono samples (`SpectrumAnalyzer.Analyze`).
pub fn analyze(samples: &[f32], sample_rate: u32) -> Option<[i32; BANDS]> {
    if samples.len() != FFT_SIZE || sample_rate == 0 {
        return None;
    }
    let win = hann_window();
    let mut re = [0.0f64; FFT_SIZE];
    let mut im = [0.0f64; FFT_SIZE];
    for i in 0..FFT_SIZE {
        let s = samples[i];
        re[i] = if s.is_finite() {
            s as f64 * win[i]
        } else {
            0.0
        };
    }
    fft_in_place(&mut re, &mut im);
    let bin_hz = sample_rate as f64 / FFT_SIZE as f64;
    let top = MAX_HZ.min(sample_rate as f64 / 2.0 * 0.95);
    let mut bands = [0i32; BANDS];
    for (b, slot) in bands.iter_mut().enumerate() {
        let lo = MIN_HZ * (top / MIN_HZ).powf(b as f64 / BANDS as f64);
        let hi = MIN_HZ * (top / MIN_HZ).powf((b + 1) as f64 / BANDS as f64);
        let i0 = ((lo / bin_hz).floor() as usize).max(1);
        let i1 = (((hi / bin_hz).ceil() as usize).saturating_sub(1))
            .min(FFT_SIZE / 2 - 1)
            .max(i0);
        let mut peak = 0.0f64;
        for i in i0..=i1 {
            peak = peak.max((re[i] * re[i] + im[i] * im[i]).sqrt());
        }
        let amp = peak * 4.0 / FFT_SIZE as f64;
        let db =
            20.0 * (amp + 1e-9).log10() + SLOPE_DB_PER_OCTAVE * ((lo * hi).sqrt() / 1000.0).log2();
        *slot = (((db - FLOOR_DB) / (TOP_DB - FLOOR_DB)).clamp(0.0, 1.0) * 100.0).round() as i32;
    }
    Some(bands)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyze_detects_1khz_sine_peak() {
        let sr = 48_000u32;
        let samples: Vec<f32> = (0..FFT_SIZE)
            .map(|i| (2.0 * PI * 1000.0 * i as f64 / sr as f64).sin() as f32 * 0.5)
            .collect();
        let bands = analyze(&samples, sr).expect("fft bands");
        // 1000 Hz sits around band ~25 in 40..16000 Hz log scale
        let max_band = bands
            .iter()
            .enumerate()
            .max_by_key(|(_, v)| **v)
            .map(|(i, v)| (i, *v))
            .unwrap();
        assert!(
            (22..=28).contains(&max_band.0),
            "peak at band {}",
            max_band.0
        );
        assert!(max_band.1 >= 80, "peak level {}", max_band.1);
        assert_eq!(bands[0], 0);
    }
}
