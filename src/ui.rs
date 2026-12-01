//! The terminal UI. Depends on the player and the Deezer layer, never the
//! other way round.

mod accent;
mod app;
mod cover;
mod empty_state;
mod footer;
mod icons;
mod library_popup;
mod playback_screen;
mod queue_popup;
mod search_popup;
mod sign_in_screen;
mod theme;
mod visualizer;

pub use accent::accent_of;
pub use app::{App, Services};
