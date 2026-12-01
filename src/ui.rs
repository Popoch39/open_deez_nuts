//! The terminal UI. Depends on the player and the Deezer layer, never the
//! other way round.

mod app;
mod cover;
mod footer;
mod icons;
mod playback_screen;
mod queue_popup;
mod search_popup;
mod sign_in_screen;
mod theme;
mod visualizer;

pub use app::{App, Services};
