//! The Visualizer's spectrum: how loud each frequency band is in a window
//! of audio.

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

const LOWEST_FREQUENCY: f32 = 50.0;
const HIGHEST_FREQUENCY: f32 = 16_000.0;
/// How far below a full-scale sine a band reads as silent. Hearing is
/// logarithmic, so levels are spread over decibels rather than amplitude.
const FLOOR_DB: f32 = -60.0;

/// The level of each of `bands` frequency bands in mono `samples`, from 0
/// (silent) to 1 (a full-scale sine). Bands are spaced logarithmically, as
/// pitch is heard, from 50 Hz to 16 kHz or half the sample rate.
pub fn spectrum(samples: &[f32], sample_rate: u32, bands: usize) -> Vec<f32> {
    let length = samples.len();
    if length == 0 {
        return vec![0.0; bands];
    }
    let mut bins: Vec<Complex<f32>> = samples
        .iter()
        .enumerate()
        .map(|(index, &sample)| Complex::new(sample * hann(index, length), 0.0))
        .collect();
    FftPlanner::new()
        .plan_fft_forward(length)
        .process(&mut bins);
    // Under a Hann window, a full-scale sine peaks at a quarter of the
    // window's length.
    let full_scale = length as f32 / 4.0;
    let bin_width = sample_rate as f32 / length as f32;
    let useful_bins = length / 2 + 1;
    let highest = HIGHEST_FREQUENCY.min(sample_rate as f32 / 2.0);
    let ratio = (highest / LOWEST_FREQUENCY).powf(1.0 / bands as f32);
    (0..bands)
        .map(|band| {
            let low = LOWEST_FREQUENCY * ratio.powi(band as i32);
            let high = low * ratio;
            let first = (low / bin_width).ceil() as usize;
            let end = ((high / bin_width).ceil() as usize).min(useful_bins);
            // A band narrower than a bin still shows the bin it lies in.
            let range = if first < end {
                first..end
            } else {
                let middle =
                    (((low * high).sqrt() / bin_width).round() as usize).min(useful_bins - 1);
                middle..middle + 1
            };
            let magnitude = bins[range].iter().map(|bin| bin.norm()).fold(0.0, f32::max);
            level(magnitude / full_scale)
        })
        .collect()
}

/// Tapers the window's edges, so that a sine leaks little into the bands
/// around its own.
fn hann(index: usize, length: usize) -> f32 {
    0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / length as f32).cos()
}

fn level(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        return 0.0;
    }
    ((20.0 * amplitude.log10() - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}
