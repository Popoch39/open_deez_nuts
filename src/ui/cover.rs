//! The Cover of what is playing, drawn as a real image where the terminal
//! supports one and as a half-block colour mosaic elsewhere.

use std::cell::RefCell;

use image::DynamicImage;
use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::Color;
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Paragraph};
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;
use ratatui_image::{Resize, StatefulImage};

use super::{accent_of, icons, theme};
use crate::deezer::CoverId;

/// A Cover, or an Artist's Picture drawn as one, held in memory only.
pub struct Cover {
    id: CoverId,
    image: Image,
    /// Taken from the image once it has arrived.
    accent: Option<Color>,
}

enum Image {
    Loading,
    /// Interior mutability because drawing re-encodes the image for the
    /// area it is given, and the screen is drawn from a shared reference.
    Loaded(Box<RefCell<StatefulProtocol>>),
    /// It could not be fetched or decoded: the placeholder stands in.
    Missing,
}

impl Cover {
    pub fn loading(id: CoverId) -> Self {
        Self {
            id,
            image: Image::Loading,
            accent: None,
        }
    }

    pub fn id(&self) -> &CoverId {
        &self.id
    }

    /// `None` until the image has arrived, and when it could not be had.
    pub fn accent(&self) -> Option<Color> {
        self.accent
    }

    /// `image` is `None` when the Cover could not be had.
    pub fn arrived(&mut self, image: Option<DynamicImage>, picker: &Picker) {
        self.accent = image.as_ref().map(accent_of);
        self.image = match image {
            Some(image) => Image::Loaded(Box::new(RefCell::new(picker.new_resize_protocol(image)))),
            None => Image::Missing,
        };
    }
}

/// The accent for whatever `cover` is held: the default one until a Cover
/// has arrived to take it from.
pub fn accent(cover: Option<&Cover>) -> Color {
    cover
        .and_then(Cover::accent)
        .unwrap_or(theme::DEFAULT_ACCENT)
}

/// The Cover in `area`, or a placeholder while there is none to show.
pub fn render(frame: &mut Frame, area: Rect, cover: Option<&Cover>) {
    let Some(Image::Loaded(protocol)) = cover.map(|cover| &cover.image) else {
        render_placeholder(frame, area);
        return;
    };
    let mut protocol = protocol.borrow_mut();
    frame.render_stateful_widget(
        StatefulImage::default().resize(Resize::Scale(None)),
        area,
        &mut *protocol,
    );
    if let Some(Err(_)) = protocol.last_encoding_result() {
        render_placeholder(frame, area);
    }
}

fn render_placeholder(frame: &mut Frame, area: Rect) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [middle] = Layout::vertical([Constraint::Length(1)])
        .flex(Flex::Center)
        .areas(inner);
    frame.render_widget(
        Paragraph::new(Line::styled(icons::COVER, theme::dimmed())).centered(),
        middle,
    );
}
