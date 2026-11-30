//! Spectrum computation on known sine waves.
//!
//! The bands are spaced logarithmically from 50 Hz to 16 kHz (or half the
//! sample rate, if lower), so with 16 bands each one spans a factor of
//! (16000 / 50)^(1/16) ≈ 1.434. Worked by hand: 1 kHz lies at
//! ln(1000 / 50) / ln(16000 / 50) × 16 ≈ 8.3, so in band 8; 5 kHz at
//! ln(5000 / 50) / ln(16000 / 50) × 16 ≈ 12.8, so in band 12; 85 Hz at
//! ln(85 / 50) / ln(16000 / 50) × 16 ≈ 1.5, so in band 1. Low bands are only
//! a bin or two of a 2048-sample window wide, so the low test frequency sits
//! mid-band rather than near an edge.

use std::f32::consts::TAU;

use odn::player::spectrum;

const SAMPLE_RATE: u32 = 44_100;
const WINDOW: usize = 2048;
const BANDS: usize = 16;

fn sine(frequency: f32, amplitude: f32) -> Vec<f32> {
    (0..WINDOW)
        .map(|index| amplitude * (TAU * frequency * index as f32 / SAMPLE_RATE as f32).sin())
        .collect()
}

fn tallest(levels: &[f32]) -> usize {
    levels
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(band, _)| band)
        .expect("at least one band")
}

#[test]
fn silence_leaves_every_band_at_rest() {
    let levels = spectrum(&vec![0.0; WINDOW], SAMPLE_RATE, BANDS);

    assert_eq!(levels, vec![0.0; BANDS]);
}

#[test]
fn there_is_one_level_per_band_asked_for() {
    for bands in [1, 7, 16, 60] {
        assert_eq!(
            spectrum(&sine(1000.0, 1.0), SAMPLE_RATE, bands).len(),
            bands
        );
    }
}

#[test]
fn a_sine_lifts_the_band_its_frequency_falls_in() {
    for (frequency, band) in [(85.0, 1), (1000.0, 8), (5000.0, 12)] {
        let levels = spectrum(&sine(frequency, 1.0), SAMPLE_RATE, BANDS);

        assert_eq!(tallest(&levels), band, "{frequency} Hz: {levels:?}");
    }
}

#[test]
fn a_full_scale_sine_reaches_the_top_and_leaves_distant_bands_at_rest() {
    let levels = spectrum(&sine(1000.0, 1.0), SAMPLE_RATE, BANDS);

    assert!(levels[8] > 0.9, "{levels:?}");
    assert!(levels[8] <= 1.0, "{levels:?}");
    for band in (0..=5).chain(11..BANDS) {
        assert_eq!(levels[band], 0.0, "band {band}: {levels:?}");
    }
}

#[test]
fn a_quieter_sine_lifts_its_band_less() {
    let loud = spectrum(&sine(1000.0, 1.0), SAMPLE_RATE, BANDS);
    let quiet = spectrum(&sine(1000.0, 0.1), SAMPLE_RATE, BANDS);

    assert!(quiet[8] > 0.0, "{quiet:?}");
    assert!(quiet[8] < loud[8], "{quiet:?} vs {loud:?}");
}

#[test]
fn no_samples_leave_every_band_at_rest() {
    assert_eq!(spectrum(&[], SAMPLE_RATE, BANDS), vec![0.0; BANDS]);
}
