//! The bottom line listing the keys available in the current context.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::{icons, theme};

pub struct KeyHint {
    pub key: &'static str,
    pub action: &'static str,
}

/// `playing`: whether there is a Track to pause and seek in; `next`:
/// whether there is one to skip to.
pub fn playback_keys(playing: bool, next: bool) -> Vec<KeyHint> {
    let skip = KeyHint {
        key: "n",
        action: "Next",
    };
    let playing_keys = [
        KeyHint {
            key: "Space",
            action: "Pause",
        },
        KeyHint {
            key: "←→",
            action: "Seek",
        },
    ];
    playing
        .then_some(playing_keys)
        .into_iter()
        .flatten()
        .chain(next.then_some(skip))
        .chain([
            KeyHint {
                key: "+/-",
                action: "Volume",
            },
            KeyHint {
                key: "/",
                action: "Search",
            },
            KeyHint {
                key: "q",
                action: "Quit",
            },
        ])
        .collect()
}

/// No single letters: the field takes them all.
pub fn sign_in_keys() -> Vec<KeyHint> {
    vec![
        KeyHint {
            key: "Enter",
            action: "Sign in",
        },
        KeyHint {
            key: "Ctrl+C",
            action: "Quit",
        },
    ]
}

/// No single letters: while the field has focus they are text. `enter`:
/// what Enter does to the selected result.
pub fn search_field_keys(enter: &'static str) -> Vec<KeyHint> {
    vec![
        KeyHint {
            key: "↑↓",
            action: "Select",
        },
        KeyHint {
            key: "Enter",
            action: enter,
        },
        KeyHint {
            key: "Tab",
            action: "Results",
        },
        KeyHint {
            key: "Esc",
            action: "Close",
        },
    ]
}

pub fn search_results_keys(enter: &'static str) -> Vec<KeyHint> {
    vec![
        KeyHint {
            key: "↑↓/jk",
            action: "Select",
        },
        KeyHint {
            key: "Enter",
            action: enter,
        },
        KeyHint {
            key: "Tab",
            action: "Search",
        },
        KeyHint {
            key: "Esc",
            action: "Close",
        },
        KeyHint {
            key: "q",
            action: "Quit",
        },
    ]
}

/// Inside an opened Album.
pub fn album_keys() -> Vec<KeyHint> {
    vec![
        KeyHint {
            key: "↑↓/jk",
            action: "Select",
        },
        KeyHint {
            key: "Enter",
            action: "Play",
        },
        KeyHint {
            key: "Esc",
            action: "Back",
        },
        KeyHint {
            key: "q",
            action: "Quit",
        },
    ]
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
