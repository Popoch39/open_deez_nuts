//! Tests that drive the whole application through the headless harness.
//! One binary for all of them, so that every part of the harness is used
//! somewhere and later features add a module here.

mod support;

mod accent;
mod album;
mod arl_expiry;
mod artist;
mod cover;
mod favorites;
mod harness;
mod library;
mod listens;
mod media_controls;
mod mix;
mod network_loss;
mod playback_screen;
mod playing;
mod preview;
mod previous;
mod quality;
mod queue_popup;
mod quitting;
mod search;
mod search_cap;
mod seek_and_volume;
mod sign_in;
mod sign_out;
mod streaming;
mod unplayable;
mod visual_language;
mod visualizer;
