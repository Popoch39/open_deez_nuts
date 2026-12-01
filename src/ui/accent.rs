//! The accent colour, taken from the Cover of what is playing.

use std::ops::RangeInclusive;

use image::DynamicImage;
use ratatui::style::Color;

use super::theme;

/// Covers are scaled down to this many pixels a side before being read:
/// enough to find their main colour, cheap enough to do on every Track.
const SAMPLE_SIZE: u32 = 32;
/// Below this chroma a pixel reads as black, white or grey, whose hue says
/// nothing about the Cover's colour.
const MIN_CHROMA: f32 = 0.1;
/// Hue buckets of 15 degrees: wide enough that one colour lands in one
/// bucket, narrow enough that distinct colours do not mix.
const HUE_BUCKETS: usize = 24;
const LIGHTNESS: RangeInclusive<f32> = 0.6..=0.8;
const SATURATION: RangeInclusive<f32> = 0.45..=0.9;
/// WCAG AA for normal text, against the Tokyo Night background.
const MIN_CONTRAST: f32 = 4.5;

/// The accent for `cover`: its most widespread colour, brought into a
/// lightness and saturation range that reads on the Tokyo Night
/// background. A Cover with no colour to speak of keeps the default accent.
pub fn accent_of(cover: &DynamicImage) -> Color {
    let sample = cover.thumbnail(SAMPLE_SIZE, SAMPLE_SIZE).to_rgb8();
    let mut buckets = [HueBucket::default(); HUE_BUCKETS];
    for pixel in sample.pixels() {
        let color = pixel.0.map(|channel| f32::from(channel) / 255.0);
        let Some(hue) = hue_of(color) else {
            continue;
        };
        let bucket = &mut buckets[(hue / 360.0 * HUE_BUCKETS as f32) as usize % HUE_BUCKETS];
        for (sum, channel) in bucket.sums.iter_mut().zip(color) {
            *sum += channel;
        }
        bucket.count += 1;
    }
    let Some(HueBucket { sums, count }) = buckets
        .into_iter()
        .filter(|bucket| bucket.count > 0)
        .max_by_key(|bucket| bucket.count)
    else {
        return theme::DEFAULT_ACCENT;
    };
    let mean = sums.map(|sum| sum / count as f32);
    let (hue, saturation, lightness) = hsl(mean);
    let saturation = saturation.clamp(*SATURATION.start(), *SATURATION.end());
    let mut lightness = lightness.clamp(*LIGHTNESS.start(), *LIGHTNESS.end());
    let mut accent = to_bytes(rgb(hue, saturation, lightness));
    // Some hues, blue above all, are too dark at the lowest lightness.
    while contrast_with_background(accent) < MIN_CONTRAST && lightness < *LIGHTNESS.end() {
        lightness = (lightness + 0.01).min(*LIGHTNESS.end());
        accent = to_bytes(rgb(hue, saturation, lightness));
    }
    let [red, green, blue] = accent;
    Color::Rgb(red, green, blue)
}

/// The pixels of one hue range: the sum of their colours, and how many.
#[derive(Clone, Copy, Default)]
struct HueBucket {
    sums: [f32; 3],
    count: u32,
}

/// Hue in degrees, or `None` for a colour too close to grey to have one.
fn hue_of(color: [f32; 3]) -> Option<f32> {
    let [r, g, b] = color;
    let max = r.max(g).max(b);
    let chroma = max - r.min(g).min(b);
    if chroma < MIN_CHROMA {
        return None;
    }
    let sector = if max == r {
        ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    Some(60.0 * sector)
}

/// Hue in degrees (0 for greys), saturation and lightness in 0..1.
fn hsl(color: [f32; 3]) -> (f32, f32, f32) {
    let [r, g, b] = color;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let chroma = max - min;
    let saturation = if chroma == 0.0 {
        0.0
    } else {
        chroma / (1.0 - (2.0 * lightness - 1.0).abs())
    };
    let hue = hue_of(color).unwrap_or(0.0);
    (hue, saturation, lightness)
}

fn rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let sector = hue / 60.0;
    let second = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match sector as u32 {
        0 => (chroma, second, 0.0),
        1 => (second, chroma, 0.0),
        2 => (0.0, chroma, second),
        3 => (0.0, second, chroma),
        4 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };
    let lowest = lightness - chroma / 2.0;
    [r + lowest, g + lowest, b + lowest]
}

fn to_bytes(color: [f32; 3]) -> [u8; 3] {
    color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Measured on the bytes drawn, since rounding can tip it under the bound.
fn contrast_with_background(color: [u8; 3]) -> f32 {
    let Color::Rgb(red, green, blue) = theme::BACKGROUND else {
        unreachable!("the Tokyo Night background is a true colour");
    };
    let (a, b) = (
        relative_luminance(color),
        relative_luminance([red, green, blue]),
    );
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn relative_luminance(color: [u8; 3]) -> f32 {
    let [r, g, b] = color.map(|channel| {
        let channel = f32::from(channel) / 255.0;
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}
