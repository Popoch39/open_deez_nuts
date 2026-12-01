//! The Visualizer: spectrum bars of what the player is producing, rising
//! from a baseline over their reflection, with peak caps.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Color;

use super::theme;
use crate::player::{HeardAudio, spectrum};

const BAR_WIDTH: u16 = 2;
const GAP: u16 = 1;
/// A bar's top row, from one eighth full to full.
const EIGHTHS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// How quickly a bar closes in on its level. Each frame analyses a fresh
/// window, so bars that jumped straight to it would flicker: they rise
/// fast enough to keep beats sharp, and fall back slowly.
const RISE_TIME: Duration = Duration::from_millis(20);
const FALL_TIME: Duration = Duration::from_millis(250);
/// How long a peak cap stays where its bar peaked before it falls, and
/// how fast it then falls, in band heights a second: slower than the bars,
/// so that a beat stays readable once it has passed.
const CAP_HOLD: Duration = Duration::from_millis(300);
const CAP_FALL_SPEED: f32 = 1.0;
/// What a peak cap is drawn with: flush on a bar whose top row is full.
const CAP: char = '▁';
/// The share of the band the reflection takes, under the bars.
const REFLECTION_SHARE: u16 = 3;
/// How far the gradient goes from the accent towards the background, at
/// the top of the band.
const TOP_FADE: f32 = 0.7;
/// How much darker the reflection is than the bar it mirrors.
const REFLECTION_FADE: f32 = 0.6;

pub struct Visualizer {
    /// The levels last drawn, for the next frame to ease from.
    shown: RefCell<Option<Shown>>,
}

struct Shown {
    levels: Vec<f32>,
    caps: Vec<Cap>,
    at: Instant,
}

#[derive(Clone, Copy)]
struct Cap {
    level: f32,
    /// When its bar last reached it, for it to hold there a while.
    peaked_at: Instant,
}

impl Visualizer {
    pub fn new() -> Self {
        Self {
            shown: RefCell::new(None),
        }
    }

    /// Draws one bar per few columns of `area`, at rest when nothing is
    /// heard.
    pub fn render(&self, frame: &mut Frame, area: Rect, heard: Option<&HeardAudio>, accent: Color) {
        let Some(heard) = heard else {
            self.shown.take();
            return;
        };
        if area.is_empty() {
            return;
        }
        let bars = (area.width + GAP) / (BAR_WIDTH + GAP);
        let (levels, caps) = self.ease(
            spectrum(&heard.samples, heard.sample_rate, usize::from(bars)),
            heard.at,
        );
        draw(frame, area, &levels, &caps, accent);
    }

    /// Moves the levels last drawn towards `targets`, by how much time has
    /// passed since, so that the bars move at the same pace whatever the
    /// frame rate; the caps follow the same clock.
    fn ease(&self, targets: Vec<f32>, at: Instant) -> (Vec<f32>, Vec<f32>) {
        let mut shown = self.shown.borrow_mut();
        let last = shown
            .as_ref()
            .filter(|last| last.levels.len() == targets.len());
        let levels: Vec<f32> = match last {
            Some(last) => {
                let elapsed = at.saturating_duration_since(last.at).as_secs_f32();
                targets
                    .iter()
                    .zip(&last.levels)
                    .map(|(&target, &last)| {
                        let time = if target > last { RISE_TIME } else { FALL_TIME };
                        target + (last - target) * (-elapsed / time.as_secs_f32()).exp()
                    })
                    .collect()
            }
            // Nothing to ease from, or a resize changed the bars.
            None => targets,
        };
        let caps: Vec<Cap> = match last {
            Some(last) => levels
                .iter()
                .zip(&last.caps)
                .map(|(&level, &cap)| fall(cap, level, last.at, at))
                .collect(),
            _ => levels
                .iter()
                .map(|&level| Cap {
                    level,
                    peaked_at: at,
                })
                .collect(),
        };
        let cap_levels = caps.iter().map(|cap| cap.level).collect();
        *shown = Some(Shown {
            levels: levels.clone(),
            caps,
            at,
        });
        (levels, cap_levels)
    }
}

/// `cap` moved on from `last` to `now`: pushed up by a bar that reached it,
/// held for a while, then falling at a steady pace.
fn fall(cap: Cap, level: f32, last: Instant, now: Instant) -> Cap {
    if level >= cap.level {
        return Cap {
            level,
            peaked_at: now,
        };
    }
    let falling_since = last.max(cap.peaked_at + CAP_HOLD);
    let falling = now.saturating_duration_since(falling_since).as_secs_f32();
    Cap {
        level: (cap.level - falling * CAP_FALL_SPEED).max(level),
        ..cap
    }
}

fn draw(frame: &mut Frame, area: Rect, levels: &[f32], caps: &[f32], accent: Color) {
    let bars = levels.len() as u16;
    let reflection_rows = area.height / REFLECTION_SHARE;
    let bar_rows = area.height - reflection_rows;
    // The row the bars stand on, the lowest of theirs.
    let baseline = area.y + bar_rows - 1;
    let eighths = |level: f32| (level * f32::from(bar_rows) * 8.0).round() as u32;
    // Centred, so that the spare columns are split between both sides.
    let used = bars * (BAR_WIDTH + GAP) - GAP;
    let left = area.x + (area.width - used) / 2;
    let buffer = frame.buffer_mut();
    let mut put = |x: u16, y: u16, symbol: char, colour: Color| {
        for column in x..x + BAR_WIDTH {
            if let Some(cell) = buffer.cell_mut((column, y)) {
                cell.set_char(symbol).set_fg(colour);
            }
        }
    };
    for (bar, (&level, &cap)) in levels.iter().zip(caps).enumerate() {
        let x = left + bar as u16 * (BAR_WIDTH + GAP);
        let height = eighths(level);
        for row in 0..bar_rows {
            let colour = gradient(accent, row, bar_rows);
            match height.saturating_sub(u32::from(row) * 8) {
                0 => {}
                filled => put(
                    x,
                    baseline - row,
                    EIGHTHS[filled.min(8) as usize - 1],
                    colour,
                ),
            }
            // Half as tall, so that it reads as a reflection on a floor and
            // not as a second set of bars.
            if row < reflection_rows && u32::from(row + 1) * 16 <= height {
                let dimmed = theme::blend(colour, theme::BACKGROUND, REFLECTION_FADE);
                put(x, baseline + 1 + row, EIGHTHS[7], dimmed);
            }
        }
        // On the row above the one the cap's level falls in, so that it
        // never hides the top of its bar.
        let cap_row = eighths(cap).div_ceil(8);
        if cap_row > 0 && cap_row < u32::from(bar_rows) {
            put(x, baseline - cap_row as u16, CAP, accent);
        }
    }
}

/// The colour of the bars on `row` above the baseline: the accent there,
/// darker towards the top of the band.
fn gradient(accent: Color, row: u16, bar_rows: u16) -> Color {
    let height = f32::from(row) / f32::from(bar_rows.saturating_sub(1).max(1));
    theme::blend(accent, theme::BACKGROUND, TOP_FADE * height)
}
