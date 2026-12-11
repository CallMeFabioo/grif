//! Grif: selects a screen region, records, and generates a GIF.

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod cli;
pub mod controller;
pub mod encoder;
pub mod geometry;
pub mod icon;
pub mod net;
pub mod output;
pub mod pipeline;
#[cfg(windows)]
pub mod platform;
pub mod session;
pub mod settings;
pub mod timeline;
pub mod ui;
pub mod update;
pub mod version;
