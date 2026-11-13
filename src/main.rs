// No console when compiled in release mode.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = grif::cli::run(&args) {
        std::process::exit(code);
    }
    grif::app::run();
}
