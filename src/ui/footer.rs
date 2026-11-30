//! The bottom line listing the keys available in the current context.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::{icons, theme};

pub struct KeyHint {
    pub key: &'static str,
    pub action: &'static str,
}

pub fn playback_keys() -> Vec<KeyHint> {
    vec![KeyHint {
        key: "q",
        action: "Quit",
    }]
}

pub fn render(frame: &mut Frame, area: Rect, hints: &[KeyHint]) {
    let mut spans = vec![Span::styled(
        format!(" {} ", icons::KEYBOARD),
        theme::dimmed(),
    )];
    for (index, hint) in hints.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled("  ·  ", theme::dimmed()));
        }
        spans.push(Span::styled(hint.key, theme::title(theme::DEFAULT_ACCENT)));
        spans.push(Span::styled(format!(" {}", hint.action), theme::dimmed()));
    }
    frame.render_widget(Line::from(spans), area);
}
