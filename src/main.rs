// Sem console quando compilado em release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = recorte_gif::cli::run(&args) {
        std::process::exit(code);
    }
    recorte_gif::app::run();
}
