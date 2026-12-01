//! The Visualizer: spectrum bars of what the player is producing.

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

/// Draws one bar per few columns of `area`, at rest when nothing is heard.
pub fn render(frame: &mut Frame, area: Rect, heard: Option<&HeardAudio>, accent: Color) {
    let Some(heard) = heard else {
        return;
    };
    if area.is_empty() {
        return;
    }
    let bars = (area.width + GAP) / (BAR_WIDTH + GAP);
    let levels = spectrum(&heard.samples, heard.sample_rate, usize::from(bars));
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
