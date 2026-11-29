//! The running build's version and whether it came from the packaging script.
//!
//! `GRIF_RELEASE` is set by `scripts/package-windows.ps1`; a plain `cargo build` leaves it
//! unset, so development copies say so in the About window and skip update checks later.

/// The Rune revision pinned in `Cargo.toml`, for bug reports.
pub const RUNE_REV: &str = "29aacb6";

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Whether this executable was built for distribution (`GRIF_RELEASE` set at compile time).
pub fn is_packaged() -> bool {
    option_env!("GRIF_RELEASE").is_some_and(|value| !value.trim().is_empty())
}

/// `0.1.0`, or `0.1.0 (development)` for a plain `cargo build`.
pub fn label() -> String {
    if is_packaged() {
        current().into()
    } else {
        format!("{} (development)", current())
    }
}

/// One line for a bug report: app, platform and Rune revision.
pub fn details() -> String {
    format!(
        "Grif {} · {} {} · Rune {}",
        label(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        RUNE_REV
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_label_names_the_cargo_version() {
        assert!(label().starts_with(current()));
        assert!(details().starts_with("Grif "));
        assert!(details().contains(RUNE_REV));
    }
}
