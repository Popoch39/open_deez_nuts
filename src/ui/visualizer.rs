//! The Visualizer: spectrum bars of what the player is producing.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::text::{Line, Span};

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

pub struct Visualizer {
    /// The levels last drawn, for the next frame to ease from.
    shown: RefCell<Option<Shown>>,
}

struct Shown {
    levels: Vec<f32>,
    at: Instant,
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
        let levels = self.ease(
            spectrum(&heard.samples, heard.sample_rate, usize::from(bars)),
            heard.at,
        );
        draw(frame, area, &levels, accent);
    }

    /// Moves the levels last drawn towards `targets`, by how much time has
    /// passed since, so that the bars move at the same pace whatever the
    /// frame rate.
    fn ease(&self, targets: Vec<f32>, at: Instant) -> Vec<f32> {
        let mut shown = self.shown.borrow_mut();
        let levels = match shown.as_ref() {
            Some(last) if last.levels.len() == targets.len() => {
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
            _ => targets,
        };
        *shown = Some(Shown {
            levels: levels.clone(),
            at,
        });
        levels
    }
}

fn draw(frame: &mut Frame, area: Rect, levels: &[f32], accent: Color) {
    let bars = levels.len() as u16;
    let heights: Vec<u32> = levels
        .iter()
        .map(|level| (level * f32::from(area.height) * 8.0).round() as u32)
        .collect();
    // Centred, so that the spare columns are split between both sides.
    let used = bars * (BAR_WIDTH + GAP) - GAP;
    let left = area.x + (area.width - used) / 2;
    let style = theme::title(accent);
    for row in 0..area.height {
        // Eighths of a bar below this row's bottom.
        let below = u32::from(area.height - 1 - row) * 8;
        let line: Vec<Span> = heights
            .iter()
            .enumerate()
            .flat_map(|(bar, &height)| {
                let cell = match height.saturating_sub(below) {
                    0 => ' ',
                    eighths => EIGHTHS[eighths.min(8) as usize - 1],
                };
                let gap = if bar + 1 < heights.len() {
                    " ".repeat(usize::from(GAP))
                } else {
                    String::new()
                };
                [
                    Span::styled(cell.to_string().repeat(usize::from(BAR_WIDTH)), style),
                    Span::raw(gap),
                ]
            })
            .collect();
        frame.render_widget(Line::from(line), Rect::new(left, area.y + row, used, 1));
    }
}
