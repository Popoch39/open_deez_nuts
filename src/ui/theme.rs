//! Tokyo Night, in true colour, and the tints derived from the accent.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Flex, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, Clear};

/// The dark tone tints are blended from: the player draws on the
/// terminal's own background, which it cannot read.
pub const BACKGROUND: Color = Color::Rgb(0x1a, 0x1b, 0x26);
pub const FOREGROUND: Color = Color::Rgb(0xc0, 0xca, 0xf5);
/// Names that are not selected: softer than the foreground, brighter
/// than the details under them.
pub const SOFT: Color = Color::Rgb(0xa9, 0xb1, 0xd6);
pub const COMMENT: Color = Color::Rgb(0x56, 0x5f, 0x89);
pub const BORDER: Color = Color::Rgb(0x3b, 0x42, 0x61);
pub const RED: Color = Color::Rgb(0xf7, 0x76, 0x8e);
/// The accent when nothing is playing, before any Cover can tint it.
pub const DEFAULT_ACCENT: Color = Color::Rgb(0x7a, 0xa2, 0xf7);

/// No background, so that the terminal's own shows through.
pub fn base() -> Style {
    Style::new().fg(FOREGROUND)
}

pub fn dimmed() -> Style {
    Style::new().fg(COMMENT)
}

pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

/// What stands out of a list: the selected name.
pub fn bright_bold() -> Style {
    Style::new().fg(FOREGROUND).add_modifier(Modifier::BOLD)
}

pub fn soft() -> Style {
    Style::new().fg(SOFT)
}

/// Section headings structure a list without competing with its names.
pub fn heading() -> Style {
    dimmed().add_modifier(Modifier::BOLD)
}

pub fn border() -> Style {
    Style::new().fg(BORDER)
}

pub fn title(accent: Color) -> Style {
    Style::new().fg(accent).add_modifier(Modifier::BOLD)
}

/// What a popup or a panel is painted with, set apart from what lies
/// around it by its tint rather than by a frame.
pub fn panel(accent: Color) -> Color {
    blend(BACKGROUND, accent, 0.08)
}

/// Behind the selected entry of a list: a few shades off the panel.
pub fn selection(accent: Color) -> Color {
    blend(BACKGROUND, accent, 0.22)
}

/// The bars of a placeholder card: between the panel and the selection.
pub fn placeholder(accent: Color) -> Color {
    blend(BACKGROUND, accent, 0.15)
}

/// The band sweeping across placeholders while they load: a faint shade
/// of the accent, brighter than the bars it passes over.
pub fn shimmer(accent: Color) -> Color {
    blend(BACKGROUND, accent, 0.28)
}

/// Behind a key in the footer.
pub fn badge(accent: Color) -> Color {
    blend(BACKGROUND, accent, 0.32)
}

/// What the screen behind a popup is painted with: darker than the panel,
/// so that the popup comes forward.
pub fn overlay(accent: Color) -> Color {
    blend(blend(BACKGROUND, Color::Rgb(0, 0, 0), 0.4), accent, 0.03)
}

/// A step along a gradient from a dark shade of the accent, at 0, to the
/// accent itself, at 1.
pub fn gradient(accent: Color, position: f32) -> Color {
    blend(
        blend(accent, BACKGROUND, 0.7),
        accent,
        position.clamp(0.0, 1.0),
    )
}

/// Dims what is already drawn in `area`, for a popup about to be drawn
/// over it.
pub fn dim(buffer: &mut Buffer, area: Rect, accent: Color) {
    let overlay = overlay(accent);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let Some(cell) = buffer.cell_mut((x, y)) else {
                continue;
            };
            // Text drawn in the terminal's own colour cannot be blended.
            let fg = match cell.fg {
                Color::Rgb(..) => blend(cell.fg, overlay, 0.6),
                _ => blend(FOREGROUND, overlay, 0.6),
            };
            cell.set_fg(fg).set_bg(overlay);
        }
    }
}

/// Clears `area` and paints it with the panel tint; what is left inside
/// once a row and a column are kept clear on each side, for its content.
pub fn render_panel(frame: &mut Frame, area: Rect, accent: Color) -> Rect {
    frame.render_widget(Clear, area);
    frame.render_widget(Block::new().style(Style::new().bg(panel(accent))), area);
    area.inner(Margin::new(1, 1))
}

/// A popup centred over `area`, painted as a panel with `title` on its top
/// row: the whole popup, and what is left inside for its content.
pub fn render_popup(frame: &mut Frame, area: Rect, title: String, accent: Color) -> (Rect, Rect) {
    let [popup] = Layout::horizontal([Constraint::Percentage(70)])
        .flex(Flex::Center)
        .areas(area);
    let [popup] = Layout::vertical([Constraint::Percentage(80)])
        .flex(Flex::Center)
        .areas(popup);
    let inner = render_panel(frame, popup, accent);
    frame.render_widget(Span::styled(title, self::title(accent)), popup);
    (popup, inner)
}

/// The last row of `area`.
pub fn bottom_row(area: Rect) -> Rect {
    Rect {
        y: area.bottom().saturating_sub(1),
        height: area.height.min(1),
        ..area
    }
}

/// `from` moved towards `to` by `amount`, from 0 to 1; `from` itself when
/// either is not a true colour.
pub fn blend(from: Color, to: Color, amount: f32) -> Color {
    let (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) = (from, to) else {
        return from;
    };
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    Color::Rgb(mix(r1, r2), mix(g1, g2), mix(b1, b2))
}
