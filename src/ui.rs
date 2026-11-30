//! The terminal UI. Depends on the player and the Deezer layer, never the
//! other way round.

mod app;
mod footer;
mod icons;
mod playback_screen;
mod search_popup;
mod theme;

pub use app::{App, Services};
