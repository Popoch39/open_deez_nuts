//! The main screen, built around what is playing.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};

use super::{icons, theme};

pub fn render(frame: &mut Frame, area: Rect) {
    let accent = theme::DEFAULT_ACCENT;
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border())
        .title(Span::styled(
            format!(" {} Now Playing ", icons::MUSIC),
            theme::title(accent),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [middle] = Layout::vertical([Constraint::Length(3)])
        .flex(ratatui::layout::Flex::Center)
        .areas(inner);
    let empty_state = Paragraph::new(vec![
        Line::styled(icons::MUSIC, theme::title(accent)),
        Line::default(),
        Line::styled("Nothing is playing", theme::dimmed()),
    ])
    .centered();
    frame.render_widget(empty_state, middle);
}
