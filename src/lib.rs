//! Grif: selects a screen region, records, and generates a GIF.

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod cli;
pub mod controller;
pub mod demo;
pub mod edit;
pub mod encoder;
#[cfg(windows)]
mod favorites;
#[cfg(windows)]
pub mod file_actions;
pub mod geometry;
pub mod icon;
pub mod net;
pub mod optimize;
pub mod output;
pub mod pipeline;
#[cfg(windows)]
pub mod platform;
#[cfg(windows)]
mod recent;
pub mod replay;
pub mod session;
pub mod settings;
pub mod timeline;
pub mod ui;
pub mod update;
pub mod version;
