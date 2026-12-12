//! Renders the settings, About, and result windows for visual review with the real Rune
//! renderer (`--snap FILE.png`). Select the window with
//! `GRIF_SNAP=settings|files|demo|profiles|about|about-update|result|actions|optimize|editor|failed`.
//!
//! ```powershell
//! $env:GRIF_SNAP="result"; cargo run --example snap -- --snap proof/ui/result.png
//! ```

use std::path::PathBuf;
use std::sync::Arc;

use grif::settings::Settings;
use grif::ui::about::{self, About};
use grif::ui::kit;
use grif::ui::preview::GifInfo;
use grif::ui::result::{self, Outcome, PreviewState, ResultUi};
use grif::ui::settings_ui::{self, SettingsUi};
use rune::AppSpec;

fn settings_state() -> SettingsUi {
    let s = Settings {
        output_dir: PathBuf::from(r"C:\Users\you\Videos\Grif"),
        ..Default::default()
    };
    let mut state = SettingsUi::new(s, std::rc::Rc::new(|_| Ok(())), Arc::new(|_| {}));
    state.tab = match std::env::var("GRIF_SNAP").as_deref() {
        Ok("files") => 1,
        Ok("demo") => 2,
        Ok("profiles") => {
            state.settings.save_profile("Screen recordings");
            state.settings.demo.clicks = true;
            state.settings.countdown_secs = 3;
            state.settings.save_profile("Product demo");
            3
        }
        _ => 0,
    };
    state
}

/// A frame with the fixture's color bands and a gradient, in place of a real GIF.
fn sample(w: u32, h: u32) -> Vec<u8> {
    let bands = [
        [235, 64, 52],
        [52, 168, 83],
        [66, 133, 244],
        [251, 188, 5],
        [171, 71, 188],
    ];
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let b = bands[(x * bands.len() as u32 / w) as usize];
            let shade = 0.55 + 0.45 * (1.0 - y as f32 / h as f32);
            px.extend(b.map(|c| (c as f32 * shade) as u8));
            px.push(255);
        }
    }
    px
}

fn result_state(failed: bool) -> ResultUi {
    let mut s = ResultUi::new(Arc::new(|_| {}), Arc::new(|_| {}));
    if failed {
        s.set(Outcome::Failed(
            "Not enough disk space in the output folder. Free some space and record again.".into(),
        ));
    } else {
        s.set(Outcome::Saved(PathBuf::from(
            r"C:\Users\you\Videos\Grif\grif-20261110-214933.gif",
        )));
        s.preview.set(480, 320, sample(480, 320));
        s.preview_state = PreviewState::Ready(GifInfo {
            width: 480,
            height: 320,
            frames: 12,
            total_cs: 578,
            bytes: 1_258_291,
        });
        s.can_repeat = true;
        match std::env::var("GRIF_SNAP").as_deref() {
            Ok("editor") => s.begin_edit(),
            Ok("actions") => s.panel = result::Panel::Files,
            Ok("optimize") => s.panel = result::Panel::Optimize,
            _ => {}
        }
    }
    s
}

fn about_state() -> About {
    About::new(
        &Settings {
            output_dir: PathBuf::from(r"C:\Users\you\Videos\Grif"),
            ..Default::default()
        },
        PathBuf::from(r"C:\Users\you\AppData\Roaming\Grif\config.json"),
    )
}

/// An About window with a release on offer, for the update layout.
fn about_update_state() -> About {
    let mut about = about_state();
    about.set_update(grif::update::Release {
        version: "0.1.1".parse().expect("sample version"),
        installer: "Grif-0.1.1-windows-x64-setup.exe".into(),
        size: 11_375_294,
        sha256: "0".repeat(64),
        notes: "Faster startup and a new icon".into(),
    });
    about
}

fn main() {
    let which = std::env::var("GRIF_SNAP").unwrap_or_else(|_| "settings".into());
    match which.as_str() {
        "about" => rune::run(AppSpec {
            fonts: kit::FONTS,
            families: kit::FAMILIES,
            ..AppSpec::new("Grif — About", about::SIZE, about_state, about::view)
        }),
        "about-update" => rune::run(AppSpec {
            fonts: kit::FONTS,
            families: kit::FAMILIES,
            ..AppSpec::new("Grif — About", about::SIZE, about_update_state, about::view)
        }),
        "result" | "actions" | "editor" | "optimize" | "failed" => {
            let failed = which == "failed";
            let size = if failed {
                result::SIZE_FAILED
            } else {
                result::SIZE
            };
            let init: fn() -> ResultUi = if failed {
                || result_state(true)
            } else {
                || result_state(false)
            };
            rune::run(AppSpec {
                fonts: kit::FONTS,
                families: kit::FAMILIES,
                ..AppSpec::new("Grif", size, init, result::view)
            });
        }
        _ => rune::run(AppSpec {
            fonts: kit::FONTS,
            families: kit::FAMILIES,
            ..AppSpec::new(
                "Grif — Settings",
                settings_ui::SIZE,
                settings_state,
                settings_ui::view,
            )
        }),
    }
}
