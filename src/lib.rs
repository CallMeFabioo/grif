//! Recorte GIF: seleciona uma região da tela, grava e gera um GIF.

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod cli;
pub mod encoder;
pub mod geometry;
pub mod output;
pub mod pipeline;
#[cfg(windows)]
pub mod platform;
pub mod session;
pub mod settings;
pub mod timeline;
pub mod ui;
