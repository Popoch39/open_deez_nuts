//! Accent extraction and clamping on small synthetic Covers.
//!
//! Bounds are in HSL. The accent is drawn as text and bars on the Tokyo
//! Night background, so it must stay legible there: a WCAG contrast of at
//! least 4.5 against it, a lightness between 0.6 and 0.8 so it is neither
//! dim nor washed out, and a saturation between 0.45 and 0.9 so it reads as
//! a colour without glaring.

use image::{DynamicImage, Rgb, RgbImage};
use odn::ui::accent_of;
use ratatui::style::Color;

const TOKYO_NIGHT_BLUE: Color = Color::Rgb(0x7a, 0xa2, 0xf7);
const TOKYO_NIGHT_BACKGROUND: [u8; 3] = [0x1a, 0x1b, 0x26];

fn cover_of(color: [u8; 3]) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_pixel(16, 16, Rgb(color)))
}

/// A Cover of `background`, with its top `rows` rows in `patch`.
fn cover_with_band(background: [u8; 3], patch: [u8; 3], rows: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(16, 16, |_, y| {
        Rgb(if y < rows { patch } else { background })
    }))
}

fn rgb(color: Color) -> [u8; 3] {
    match color {
        Color::Rgb(red, green, blue) => [red, green, blue],
        other => panic!("{other:?} is not a true colour"),
    }
}

/// Hue in degrees, saturation and lightness in 0..1.
fn hsl([red, green, blue]: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = [red, green, blue].map(|channel| f32::from(channel) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let chroma = max - min;
    if chroma == 0.0 {
        return (0.0, 0.0, lightness);
    }
    let saturation = chroma / (1.0 - (2.0 * lightness - 1.0).abs());
    let hue = if max == r {
        60.0 * ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / chroma + 2.0)
    } else {
        60.0 * ((r - g) / chroma + 4.0)
    };
    (hue, saturation, lightness)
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

fn contrast_with_background(color: [u8; 3]) -> f32 {
    let (a, b) = (
        relative_luminance(color),
        relative_luminance(TOKYO_NIGHT_BACKGROUND),
    );
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn hue_distance(a: f32, b: f32) -> f32 {
    let distance = (a - b).abs() % 360.0;
    distance.min(360.0 - distance)
}

/// Asserts that `accent` is legible and keeps the hue of `source`.
fn assert_legible_with_hue_of(accent: Color, source: [u8; 3]) {
    let accent = rgb(accent);
    let (hue, saturation, lightness) = hsl(accent);
    let (source_hue, _, _) = hsl(source);
    assert!(
        hue_distance(hue, source_hue) <= 6.0,
        "{accent:?} has hue {hue}, {source:?} has {source_hue}"
    );
    assert!(
        (0.6 - 0.01..=0.8 + 0.01).contains(&lightness),
        "{accent:?} has lightness {lightness}"
    );
    assert!(
        (0.45 - 0.01..=0.9 + 0.01).contains(&saturation),
        "{accent:?} has saturation {saturation}"
    );
    let contrast = contrast_with_background(accent);
    assert!(contrast >= 4.5, "{accent:?} has contrast {contrast}");
}

#[test]
fn a_vivid_cover_gives_an_accent_of_its_hue() {
    let red = [200, 30, 60];

    assert_legible_with_hue_of(accent_of(&cover_of(red)), red);
}

#[test]
fn a_dark_blue_cover_is_lightened_until_it_reads_on_the_background() {
    let navy = [10, 20, 140];

    assert_legible_with_hue_of(accent_of(&cover_of(navy)), navy);
}

#[test]
fn a_near_black_cover_with_a_tint_keeps_its_hue_and_is_lightened() {
    let near_black_red = [40, 6, 10];

    assert_legible_with_hue_of(accent_of(&cover_of(near_black_red)), near_black_red);
}

#[test]
fn a_pale_cover_is_darkened_and_saturated() {
    let pale_pink = [255, 225, 232];

    assert_legible_with_hue_of(accent_of(&cover_of(pale_pink)), pale_pink);
}

#[test]
fn a_garish_cover_is_toned_down() {
    let neon_green = [0, 255, 0];

    assert_legible_with_hue_of(accent_of(&cover_of(neon_green)), neon_green);
}

#[test]
fn a_near_black_cover_gives_the_default_accent() {
    assert_eq!(accent_of(&cover_of([8, 8, 10])), TOKYO_NIGHT_BLUE);
}

#[test]
fn a_near_white_cover_gives_the_default_accent() {
    assert_eq!(accent_of(&cover_of([248, 248, 246])), TOKYO_NIGHT_BLUE);
}

#[test]
fn a_grey_cover_gives_the_default_accent() {
    assert_eq!(accent_of(&cover_of([128, 128, 128])), TOKYO_NIGHT_BLUE);
}

#[test]
fn a_colour_on_a_black_and_white_cover_wins_over_the_black_and_white() {
    let orange = [230, 120, 20];
    let black_and_orange = cover_with_band([0, 0, 0], orange, 3);
    let white_and_orange = cover_with_band([255, 255, 255], orange, 3);

    assert_legible_with_hue_of(accent_of(&black_and_orange), orange);
    assert_legible_with_hue_of(accent_of(&white_and_orange), orange);
}

#[test]
fn the_colour_covering_most_of_the_cover_wins_over_a_small_patch() {
    let teal = [20, 160, 150];
    let magenta = [200, 30, 160];

    assert_legible_with_hue_of(accent_of(&cover_with_band(teal, magenta, 4)), teal);
}
