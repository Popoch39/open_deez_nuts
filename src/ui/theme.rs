//! Tokyo Night, in true colour.

use ratatui::style::{Color, Modifier, Style};

pub const BACKGROUND: Color = Color::Rgb(0x1a, 0x1b, 0x26);
pub const FOREGROUND: Color = Color::Rgb(0xc0, 0xca, 0xf5);
pub const COMMENT: Color = Color::Rgb(0x56, 0x5f, 0x89);
pub const BORDER: Color = Color::Rgb(0x3b, 0x42, 0x61);
pub const RED: Color = Color::Rgb(0xf7, 0x76, 0x8e);
/// The accent when nothing is playing, before any Cover can tint it.
pub const DEFAULT_ACCENT: Color = Color::Rgb(0x7a, 0xa2, 0xf7);

pub fn base() -> Style {
    Style::new().fg(FOREGROUND).bg(BACKGROUND)
}

pub fn dimmed() -> Style {
    Style::new().fg(COMMENT)
}

pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

pub fn border() -> Style {
    Style::new().fg(BORDER)
}

pub fn title(accent: Color) -> Style {
    Style::new().fg(accent).add_modifier(Modifier::BOLD)
}
