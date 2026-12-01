//! The bottom line listing the keys available in the current context.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::text::{Line, Span};

use super::{icons, theme};

pub struct KeyHint {
    pub key: &'static str,
    pub action: &'static str,
}

/// `playing`: whether there is a Track to pause and seek in; `next`:
/// whether there is one to skip to.
pub fn playback_keys(playing: bool, next: bool) -> Vec<KeyHint> {
    let queue = KeyHint {
        key: "u",
        action: "Queue",
    };
    control_keys(playing, next)
        .chain([queue, library_key(), search_key(), quit_key()])
        .collect()
}

/// Playback keys still work under the popup, so that the Listener can watch
/// the Queue move as they skip.
pub fn queue_keys(playing: bool, next: bool) -> Vec<KeyHint> {
    let scroll = KeyHint {
        key: "↑↓/jk",
        action: "Scroll",
    };
    let close = KeyHint {
        key: "Esc",
        action: "Close",
    };
    [scroll, close]
        .into_iter()
        .chain(control_keys(playing, next))
        .chain([search_key(), quit_key()])
        .collect()
}

fn control_keys(playing: bool, next: bool) -> impl Iterator<Item = KeyHint> {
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
        KeyHint {
            key: "p",
            action: "Previous",
        },
        KeyHint {
            key: "f",
            action: "Favorite",
        },
    ];
    let volume = KeyHint {
        key: "+/-",
        action: "Volume",
    };
    playing
        .then_some(playing_keys)
        .into_iter()
        .flatten()
        .chain(next.then_some(skip))
        .chain([volume])
}

fn library_key() -> KeyHint {
    KeyHint {
        key: "b",
        action: "Library",
    }
}

fn search_key() -> KeyHint {
    KeyHint {
        key: "/",
        action: "Search",
    }
}

fn quit_key() -> KeyHint {
    KeyHint {
        key: "q",
        action: "Quit",
    }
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

/// `opened`: whether an entry's Tracks are shown, rather than the
/// entries.
pub fn library_keys(opened: bool) -> Vec<KeyHint> {
    let (enter, escape) = if opened {
        ("Play", "Back")
    } else {
        ("Open", "Close")
    };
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
            key: "Esc",
            action: escape,
        },
        quit_key(),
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

/// Inside an opened Artist. `enter`: what Enter does to the selected
/// entry.
pub fn artist_keys(enter: &'static str) -> Vec<KeyHint> {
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
            key: "s",
            action: "Start Artist",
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

/// Only the hints that fit whole are drawn, the first ones first: a hint
/// cut short would show a key without what it does.
pub fn render(frame: &mut Frame, area: Rect, hints: &[KeyHint], accent: Color) {
    let icon = Span::styled(format!(" {} ", icons::KEYBOARD), theme::dimmed());
    let mut width = icon.width();
    let fitting = hints
        .iter()
        .take_while(|hint| {
            let separator = if width > icon.width() { 2 } else { 0 };
            width += separator + Span::raw(hint.key).width() + 2 + Span::raw(hint.action).width();
            width <= usize::from(area.width)
        })
        .count();
    let mut spans = vec![icon];
    spans.extend(badges(&hints[..fitting], accent));
    frame.render_widget(Line::from(spans), area);
}

/// Each key on a badge tinted from `accent`, its action in muted text.
pub fn badges(hints: &[KeyHint], accent: Color) -> Vec<Span<'static>> {
    let badge = theme::title(accent).bg(theme::badge(accent));
    let mut spans = Vec::new();
    for (index, hint) in hints.iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw("  "));
        }
        // The badge's own padding sets the action apart from its key.
        spans.push(Span::styled(format!(" {} ", hint.key), badge));
        spans.push(Span::styled(hint.action, theme::dimmed()));
    }
    spans
}
