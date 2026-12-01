//! The main screen, built around what is playing.

use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Margin, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::cover::{self, Cover};
use super::empty_state::EmptyState;
use super::visualizer::Visualizer;
use super::{icons, theme};
use crate::deezer::Track;
use crate::player::{HeardAudio, Progress, Volume};

/// What the screen shows about the Track that was last started.
pub struct NowPlaying<'a> {
    pub track: &'a Track,
    pub state: State<'a>,
    /// What the Visualizer shows; `None` while nothing is heard.
    pub heard_audio: Option<HeardAudio>,
    /// Eases the bars from one frame to the next.
    pub visualizer: &'a Visualizer,
    /// `None` while the Track names no Cover.
    pub cover: Option<&'a Cover>,
    /// Whether the Listener marked the Track as a Favorite.
    pub favorite: bool,
}

pub enum State<'a> {
    Loading,
    Playing(Progress),
    /// Playback could not start or went on; why, for the Listener.
    Failed(&'a str),
}

/// Columns kept clear on each side of the screen's content.
const MARGIN: u16 = 4;
/// Rows the Cover takes when the terminal has room for it: large enough to
/// be the heart of the screen, small enough to leave the Visualizer a band.
const COVER_HEIGHT: u16 = 12;
/// Rows under the Cover that are never given up: a gap, the details, a gap,
/// the state, the progress line, a gap and the next Track.
const FIXED_HEIGHT: u16 = 9;
/// Beyond this, a longer progress line only stretches away from the Cover.
const PROGRESS_WIDTH: u16 = 72;

/// `next`: the Track that plays after the current one, if one is known.
pub fn render(
    frame: &mut Frame,
    area: Rect,
    now_playing: Option<&NowPlaying<'_>>,
    next: Option<&Track>,
) {
    let accent = cover::accent(now_playing.and_then(|now_playing| now_playing.cover));
    // With no frame to hold them, the title and the volume take the first
    // and last rows, which the content keeps clear of.
    let inner = area.inner(Margin::new(1, 1));
    let [title_row] = Layout::vertical([Constraint::Length(1)]).areas(area);
    frame.render_widget(
        Span::styled(
            format!(" {} Now Playing ", icons::MUSIC),
            theme::title(accent),
        ),
        title_row,
    );

    let content = inner.inner(Margin::new(MARGIN, 0));
    // The Visualizer band gets only what the Cover leaves, so that it is the
    // first to go on a short terminal and the Cover shrinks only after it.
    let spare = content.height.saturating_sub(FIXED_HEIGHT);
    let cover_height = COVER_HEIGHT.min(spare).min(content.width / 2);
    let [
        cover_row,
        _,
        details,
        _,
        state,
        progress,
        _,
        next_row,
        visualizer_band,
    ] = Layout::vertical([
        Constraint::Length(cover_height),
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(content);
    // Twice as wide as high makes it square in most fonts.
    let [cover_area] = Layout::horizontal([Constraint::Length(cover_height * 2)])
        .flex(Flex::Center)
        .areas(cover_row);
    cover::render(
        frame,
        cover_area,
        now_playing.and_then(|now_playing| now_playing.cover),
    );

    let Some(now_playing) = now_playing else {
        render_empty_state(frame, details, accent);
        return;
    };
    let track = now_playing.track;
    frame.render_widget(
        Paragraph::new(vec![
            title_line(track, now_playing.favorite, accent),
            Line::raw(track.artist.as_str()),
            Line::styled(track.album.as_str(), theme::dimmed()),
        ])
        .centered(),
        details,
    );
    let [progress] = Layout::horizontal([Constraint::Max(PROGRESS_WIDTH)])
        .flex(Flex::Center)
        .areas(progress);
    match &now_playing.state {
        State::Loading => render_progress(
            frame,
            progress,
            accent,
            Duration::ZERO,
            Some(track.duration),
        ),
        State::Playing(playing) => render_progress(
            frame,
            progress,
            accent,
            playing.elapsed,
            playing.total.or(Some(track.duration)),
        ),
        State::Failed(_) => {}
    }
    // Without a progress line, a failure may wrap onto its row.
    let state = match now_playing.state {
        State::Failed(_) => state.union(progress),
        _ => state,
    };
    frame.render_widget(state_line(&now_playing.state, accent), state);
    if let Some(next) = next {
        frame.render_widget(
            Line::from(vec![
                Span::styled(format!("{} Next  ", icons::NEXT), theme::dimmed()),
                Span::raw(next.title.as_str()),
                Span::styled(format!(" · {}", next.artist), theme::dimmed()),
            ])
            .centered(),
            next_row,
        );
    }
    now_playing.visualizer.render(
        frame,
        visualizer_band,
        now_playing.heard_audio.as_ref(),
        accent,
    );
}

/// The Offline indicator on the top row and the volume on the bottom row,
/// apart from the rest of the screen so that they can be drawn over a
/// popup's dimming. `offline`: Deezer could not be reached the last time
/// it was asked.
pub fn render_indicators(
    frame: &mut Frame,
    area: Rect,
    volume: Volume,
    volume_problem: Option<&str>,
    offline: bool,
) {
    let [title_row] = Layout::vertical([Constraint::Length(1)]).areas(area);
    if offline {
        frame.render_widget(
            Line::styled(
                format!(" {} Offline ", icons::OFFLINE),
                theme::title(theme::RED),
            )
            .right_aligned(),
            title_row,
        );
    }
    frame.render_widget(volume_line(volume, volume_problem), theme::bottom_row(area));
}

/// `text` on the bottom row, for a notice about something the player
/// did on its own.
pub fn render_notice(frame: &mut Frame, area: Rect, text: &str) {
    let Some(row) = area.bottom().checked_sub(1) else {
        return;
    };
    let line = Rect::new(area.x + 2, row, area.width.saturating_sub(4), 1).intersection(area);
    frame.render_widget(
        Span::styled(format!(" {} {text} ", icons::WARNING), theme::base()),
        line,
    );
}

/// The Track's title, with a heart when it is a Favorite.
fn title_line(track: &Track, favorite: bool, accent: Color) -> Line<'_> {
    let mut spans = vec![Span::styled(track.title.as_str(), theme::title(accent))];
    if favorite {
        spans.push(Span::styled(
            format!(" {}", icons::HEART),
            theme::title(theme::RED),
        ));
    }
    Line::from(spans)
}

/// ` 󰕾 80% `, with what went wrong when it could not be remembered.
fn volume_line(volume: Volume, problem: Option<&str>) -> Line<'static> {
    let mut spans = vec![Span::styled(
        format!(" {} {}% ", icons::VOLUME, volume.percent()),
        theme::dimmed(),
    )];
    if let Some(problem) = problem {
        spans.push(Span::styled(
            format!("{} {problem} ", icons::WARNING),
            theme::title(theme::RED),
        ));
    }
    Line::from(spans).right_aligned()
}

/// Under the Cover's placeholder, where the details of a Track would be:
/// the placeholder stands for its icon, and the footer lists its keys.
fn render_empty_state(frame: &mut Frame, area: Rect, accent: Color) {
    let empty_state = EmptyState {
        icon: None,
        title: "Nothing is playing".to_owned(),
        explanation: vec![Line::from(vec![
            Span::raw("Press "),
            Span::styled("/", theme::title(accent)),
            Span::raw(" to search"),
        ])],
        hints: Vec::new(),
    };
    empty_state.render(frame, area, accent);
}

fn state_line<'a>(state: &State<'a>, accent: Color) -> Paragraph<'a> {
    let line = match state {
        State::Loading => Line::styled(format!("{} Loading…", icons::LOADING), theme::dimmed()),
        State::Playing(Progress { paused: true, .. }) => {
            Line::styled(format!("{} Paused", icons::PAUSE), theme::title(accent))
        }
        State::Playing(_) => Line::styled(format!("{} Playing", icons::PLAY), theme::dimmed()),
        State::Failed(message) => Line::styled(
            format!("{} {message}", icons::WARNING),
            theme::title(theme::RED),
        ),
    };
    Paragraph::new(line).centered().wrap(Wrap { trim: true })
}

/// `0:42 ───────●──────────── 3:46`, brightening towards the knob.
fn render_progress(
    frame: &mut Frame,
    area: Rect,
    accent: Color,
    elapsed: Duration,
    total: Option<Duration>,
) {
    let elapsed_text = format_duration(elapsed);
    let total_text = total.map_or_else(|| "-:--".to_owned(), format_duration);
    let bar_width = usize::from(area.width)
        .saturating_sub(elapsed_text.chars().count() + total_text.chars().count() + 2);
    let ratio = match total {
        Some(total) if !total.is_zero() => (elapsed.as_secs_f64() / total.as_secs_f64()).min(1.0),
        _ => 0.0,
    };
    let Some(line_width) = bar_width.checked_sub(1) else {
        return;
    };
    let filled = (ratio * line_width as f64).round() as usize;
    let mut spans = vec![Span::raw(elapsed_text), Span::raw(" ")];
    spans.extend((0..filled).map(|cell| {
        let position = (cell + 1) as f32 / filled as f32;
        Span::styled("─", Style::new().fg(theme::gradient(accent, position)))
    }));
    spans.push(Span::styled("●", Style::new().fg(accent)));
    spans.push(Span::styled(
        "─".repeat(line_width - filled),
        theme::border(),
    ));
    spans.extend([Span::raw(" "), Span::raw(total_text)]);
    frame.render_widget(Line::from(spans), area);
}

fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
