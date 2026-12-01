//! The sign-in screen, shown until Deezer has accepted an ARL.

use std::time::Instant;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Flex, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};

use super::{icons, theme};
use crate::arl_store::ARL_VARIABLE;
use crate::deezer::{Arl, SignInError};

/// Where the ARL being checked came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArlSource {
    Environment,
    Stored,
    Pasted,
}

/// An ARL waiting for Deezer's verdict.
pub struct Candidate {
    pub arl: Arl,
    pub source: ArlSource,
}

pub struct SignInScreen {
    /// What the Listener typed or pasted. Never drawn: only its length is.
    field: String,
    status: Status,
}

enum Status {
    Editing {
        /// Why the last attempt failed, if it did.
        problem: Option<String>,
    },
    Checking {
        candidate: Candidate,
        /// When the check is due to be sent; `None` once it has been.
        send_at: Option<Instant>,
    },
}

impl SignInScreen {
    pub fn new() -> Self {
        Self {
            field: String::new(),
            status: Status::Editing { problem: None },
        }
    }

    /// Checks an ARL the Listener did not have to paste.
    pub fn checking(arl: Arl, source: ArlSource, now: Instant) -> Self {
        Self {
            field: String::new(),
            status: Status::Checking {
                candidate: Candidate { arl, source },
                send_at: Some(now),
            },
        }
    }

    pub fn with_problem(problem: String) -> Self {
        Self {
            field: String::new(),
            status: Status::Editing {
                problem: Some(problem),
            },
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent, now: Instant) {
        if matches!(self.status, Status::Checking { .. }) {
            return;
        }
        match key.code {
            KeyCode::Char(character) => self.field.push(character),
            KeyCode::Backspace => {
                self.field.pop();
            }
            KeyCode::Enter => self.submit(now),
            _ => {}
        }
    }

    pub fn paste(&mut self, text: &str) {
        if matches!(self.status, Status::Editing { .. }) {
            // A copied cookie value often comes with a line break or spaces
            // around it.
            self.field
                .extend(text.chars().filter(|character| !character.is_whitespace()));
        }
    }

    fn submit(&mut self, now: Instant) {
        let typed = std::mem::take(&mut self.field);
        self.status = match Arl::new(&typed) {
            Some(arl) => Status::Checking {
                candidate: Candidate {
                    arl,
                    source: ArlSource::Pasted,
                },
                send_at: Some(now),
            },
            None if typed.is_empty() => Status::Editing {
                problem: Some("Paste your ARL first.".to_owned()),
            },
            None => Status::Editing {
                problem: Some(
                    "That is not an ARL: an ARL is a long run of letters and digits.".to_owned(),
                ),
            },
        };
    }

    /// The ARL to check now, if one is due.
    pub fn due_check(&self, now: Instant) -> Option<&Arl> {
        match &self.status {
            Status::Checking {
                candidate,
                send_at: Some(send_at),
            } if *send_at <= now => Some(&candidate.arl),
            _ => None,
        }
    }

    pub fn check_sent(&mut self) {
        if let Status::Checking { send_at, .. } = &mut self.status {
            *send_at = None;
        }
    }

    pub fn check_postponed(&mut self, until: Instant) {
        if let Status::Checking { send_at, .. } = &mut self.status {
            *send_at = Some(until);
        }
    }

    /// Applies Deezer's verdict. Returns the accepted ARL, or keeps the
    /// screen up with the reason it was refused.
    pub fn finish(&mut self, verdict: Result<(), SignInError>) -> Option<Candidate> {
        let status = std::mem::replace(&mut self.status, Status::Editing { problem: None });
        let Status::Checking { candidate, .. } = status else {
            self.status = status;
            return None;
        };
        let problem = match verdict {
            Ok(()) => return Some(candidate),
            Err(SignInError::Rejected) if candidate.source == ArlSource::Environment => format!(
                "Deezer rejected the ARL in {ARL_VARIABLE}. It may have expired: paste a fresh one."
            ),
            Err(SignInError::Rejected) => {
                "Deezer rejected this ARL. It may have expired: paste a fresh one.".to_owned()
            }
            Err(SignInError::FreeAccount) => {
                "This is a free account: a paid Deezer subscription is required.".to_owned()
            }
            Err(SignInError::Failed(error)) => format!("Could not check the ARL. {error}"),
        };
        self.status = Status::Editing {
            problem: Some(problem),
        };
        None
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let [popup] = Layout::horizontal([Constraint::Max(72)])
            .flex(Flex::Center)
            .areas(area);
        let [popup] = Layout::vertical([Constraint::Length(18)])
            .flex(Flex::Center)
            .areas(popup);
        // Nothing plays before signing in, so no Cover can give an accent.
        let inner = theme::render_panel(frame, popup, theme::DEFAULT_ACCENT);

        let [name, title, _, help, field, _, status] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(9),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(2),
        ])
        .horizontal_margin(1)
        .areas(inner);
        frame.render_widget(
            Line::styled("odn", theme::title(theme::DEFAULT_ACCENT)).centered(),
            name,
        );
        frame.render_widget(
            Line::styled(format!("{} Sign in to Deezer", icons::KEY), theme::bold()).centered(),
            title,
        );
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled("Paste your ARL to sign in.", theme::bold()),
                Line::default(),
                Line::styled(
                    "The ARL is the cookie Deezer keeps your session in. To find it,",
                    theme::dimmed(),
                ),
                Line::styled(
                    "sign in at deezer.com in a browser, open its developer tools,",
                    theme::dimmed(),
                ),
                Line::styled(
                    "then Storage › Cookies › https://www.deezer.com, and copy the",
                    theme::dimmed(),
                ),
                Line::styled("value of the cookie named arl.", theme::dimmed()),
                Line::default(),
                Line::styled(
                    format!("To sign in from a script, set {ARL_VARIABLE} instead."),
                    theme::dimmed(),
                ),
            ])
            .wrap(Wrap { trim: true }),
            help,
        );
        self.render_field(frame, field);
        frame.render_widget(
            Paragraph::new(self.status_line()).wrap(Wrap { trim: true }),
            status,
        );
    }

    fn render_field(&self, frame: &mut Frame, area: Rect) {
        let prompt = format!("{} ", icons::KEY);
        let room = usize::from(area.width).saturating_sub(prompt.chars().count() + 1);
        let mask = "•".repeat(self.field.chars().count().min(room));
        let width = prompt.chars().count() + mask.chars().count();
        frame.render_widget(
            Block::new().style(Style::new().bg(theme::badge(theme::DEFAULT_ACCENT))),
            area,
        );
        frame.render_widget(
            Line::from(vec![
                Span::styled(prompt, theme::title(theme::DEFAULT_ACCENT)),
                Span::raw(mask),
            ]),
            area,
        );
        if matches!(self.status, Status::Editing { .. }) {
            let cursor_x = area
                .x
                .saturating_add(u16::try_from(width).unwrap_or(u16::MAX));
            frame.set_cursor_position(Position::new(cursor_x.min(area.right()), area.y));
        }
    }

    fn status_line(&self) -> Line<'_> {
        match &self.status {
            Status::Checking { .. } => Line::styled("Signing in…", theme::dimmed()),
            Status::Editing {
                problem: Some(problem),
            } => Line::styled(problem.as_str(), theme::title(theme::RED)),
            Status::Editing { problem: None } => {
                Line::styled("A paid Deezer subscription is required.", theme::dimmed())
            }
        }
    }
}
