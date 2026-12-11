//! Reads an update feed the way an installed Grif does, with the signature check, and prints
//! what it offers. Without an argument it reads the GitHub releases feed.
//!
//! ```powershell
//! cargo run --example update_check
//! cargo run --example update_check -- dist\updates
//! ```

use grif::update::{self, Feed};

fn main() {
    let source = std::env::args()
        .nth(1)
        .unwrap_or_else(|| update::GITHUB_FEED.to_string());
    let feed = match Feed::parse(&source) {
        Ok(feed) => feed,
        Err(e) => {
            eprintln!("update_check: {e}");
            std::process::exit(2);
        }
    };
    println!("feed: {}", feed.describe());
    match update::latest(&feed) {
        Ok(release) => {
            println!(
                "latest: {} ({}, {} bytes, sha256 {}) signature: valid",
                release.label(),
                release.installer,
                release.size,
                release.sha256
            );
            let current = update::current_version();
            println!(
                "this build: {current} -> {}",
                if release.is_newer_than(&current) {
                    "update offered"
                } else {
                    "up to date"
                }
            );
        }
        Err(e) => {
            eprintln!("update_check: {e}");
            std::process::exit(1);
        }
    }
}
