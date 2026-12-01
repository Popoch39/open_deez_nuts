//! What a screen or a list shows while it has nothing to show: an icon, a
//! title, why it is empty and the keys that lead on.

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph, Wrap};

use super::footer::{self, KeyHint};
use super::theme;

pub struct EmptyState {
    /// Drawn on a tile above the title; `None` where something above
    /// already stands for it.
    pub icon: Option<&'static str>,
    pub title: String,
    /// Under the title, muted.
    pub explanation: Vec<Line<'static>>,
    pub hints: Vec<KeyHint>,
}

/// The icon's tile: wide enough to read as a square around its glyph.
const TILE_WIDTH: u16 = 7;
const TILE_HEIGHT: u16 = 3;

impl EmptyState {
    /// Centred in `area` both ways, tinted from `accent`. Where the height
    /// runs short the hints go first, then the explanation, then the
    /// icon's tile and then the icon itself, so that the title stays.
    pub fn render(self, frame: &mut Frame, area: Rect, accent: Color) {
        let hints = Line::from(footer::badges(&self.hints, accent));
        let hints_fit = !self.hints.is_empty() && hints.width() <= usize::from(area.width);
        // Each part but the title comes with the row that sets it apart.
        let mut icon_height = if self.icon.is_some() {
            TILE_HEIGHT + 1
        } else {
            0
        };
        let wrapped: usize = self
            .explanation
            .iter()
            .map(|line| wrapped_rows(&line.to_string(), area.width))
            .sum();
        let mut explanation_height = match wrapped {
            0 => 0,
            rows => u16::try_from(rows).unwrap_or(u16::MAX).saturating_add(1),
        };
        let mut hints_height = if hints_fit { 2 } else { 0 };
        let height = |icon: u16, explanation: u16, hints: u16| 1 + icon + explanation + hints;
        if height(icon_height, explanation_height, hints_height) > area.height {
            hints_height = 0;
        }
        if height(icon_height, explanation_height, hints_height) > area.height {
            explanation_height = 0;
        }
        if height(icon_height, explanation_height, hints_height) > area.height {
            icon_height = icon_height.min(2);
        }
        if height(icon_height, explanation_height, hints_height) > area.height {
            icon_height = 0;
        }
        let [block] = Layout::vertical([Constraint::Length(height(
            icon_height,
            explanation_height,
            hints_height,
        ))])
        .flex(Flex::Center)
        .areas(area);
        let [icon_area, title_area, explanation_area, hints_area] = Layout::vertical([
            Constraint::Length(icon_height),
            Constraint::Length(1),
            Constraint::Length(explanation_height),
            Constraint::Length(hints_height),
        ])
        .areas(block);

        if let Some(glyph) = self.icon.filter(|_| icon_height > 0) {
            let [tile, _] =
                Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(icon_area);
            if icon_height > 2 {
                let [tile] = Layout::horizontal([Constraint::Length(TILE_WIDTH)])
                    .flex(Flex::Center)
                    .areas(tile);
                frame.render_widget(
                    Block::new().style(Style::new().bg(theme::selection(accent))),
                    tile,
                );
            }
            let [glyph_row] = Layout::vertical([Constraint::Length(1)])
                .flex(Flex::Center)
                .areas(tile);
            frame.render_widget(
                Line::styled(glyph, theme::title(accent)).centered(),
                glyph_row,
            );
        }
        frame.render_widget(
            Line::styled(self.title, theme::bright_bold()).centered(),
            title_area,
        );
        if explanation_height > 0 {
            let [_, lines] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)])
                .areas(explanation_area);
            let explanation: Vec<_> = self
                .explanation
                .into_iter()
                .map(|line| line.patch_style(theme::dimmed()).centered())
                .collect();
            frame.render_widget(Paragraph::new(explanation).wrap(Wrap { trim: true }), lines);
        }
        if hints_height > 0 {
            let [_, row] =
                Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(hints_area);
            frame.render_widget(hints.centered(), row);
        }
    }
}

/// The rows `text` takes once wrapped at word boundaries to `width`.
fn wrapped_rows(text: &str, width: u16) -> usize {
    let width = usize::from(width).max(1);
    let mut rows = 1;
    let mut used = 0;
    for word in text.split_whitespace() {
        let length = word.chars().count();
        if used > 0 && used + 1 + length > width {
            rows += 1;
            used = 0;
        }
        let start = if used > 0 { used + 1 } else { 0 };
        // A word longer than a row is broken across as many as it needs.
        rows += (start + length).saturating_sub(1) / width;
        used = (start + length - 1) % width + 1;
    }
    rows
}
