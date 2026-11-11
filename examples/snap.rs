//! Renderiza as janelas de configurações e de resultado para revisão visual, com o
//! renderer real do Rune (`--snap ARQ.png`). Qual janela: `RECORTE_SNAP=settings|result|failed`.
//!
//! ```powershell
//! $env:RECORTE_SNAP="result"; cargo run --example snap -- --snap proof/ui/result.png
//! ```

use std::path::PathBuf;
use std::sync::Arc;

use recorte_gif::settings::Settings;
use recorte_gif::ui::kit;
use recorte_gif::ui::preview::GifInfo;
use recorte_gif::ui::result::{self, Outcome, PreviewState, ResultUi};
use recorte_gif::ui::settings_ui::{self, SettingsUi};
use rune::AppSpec;

fn settings_state() -> SettingsUi {
    let s = Settings {
        pasta: PathBuf::from(r"C:\Users\voce\Videos\Recorte GIF"),
        ..Default::default()
    };
    SettingsUi::new(s, std::rc::Rc::new(|_| Ok(())), Arc::new(|_| {}))
}

/// Um quadro com as faixas de cor da fixture e um degradê, no lugar de um GIF real.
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
            "Sem espaço em disco na pasta de saída. Libere espaço e grave de novo.".into(),
        ));
    } else {
        s.set(Outcome::Saved(PathBuf::from(
            r"C:\Users\voce\Videos\Recorte GIF\recorte-20261110-214933.gif",
        )));
        s.preview.set(480, 320, sample(480, 320));
        s.preview_state = PreviewState::Ready(GifInfo {
            width: 480,
            height: 320,
            frames: 12,
            total_cs: 578,
            bytes: 1_258_291,
        });
    }
    s
}

fn main() {
    let which = std::env::var("RECORTE_SNAP").unwrap_or_else(|_| "settings".into());
    match which.as_str() {
        "result" | "failed" => {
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
                ..AppSpec::new("Recorte GIF", size, init, result::view)
            });
        }
        _ => rune::run(AppSpec {
            fonts: kit::FONTS,
            families: kit::FAMILIES,
            ..AppSpec::new(
                "Recorte GIF — Configurações",
                settings_ui::SIZE,
                settings_state,
                settings_ui::view,
            )
        }),
    }
}
