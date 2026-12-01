//! `odn`: a terminal music player for paying Deezer subscribers.
//!
//! The Deezer layer and the player never depend on the UI, so they can be
//! split out into a daemon later without a rewrite.

pub mod arl_store;
pub mod clock;
pub mod config;
pub mod data_home;
pub mod deezer;
pub mod media;
pub mod media_controls;
pub mod player;
pub mod queue;
pub mod search_cap;
pub mod ui;
pub mod volume_store;
