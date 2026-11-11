//! Peças de layout no estilo do Hex (anomalyco/hex, `rune_ui/controls.rs`), sobre o
//! `rune-kit` com o tema OpenCode: página, seção com rótulo, card elevado com separadores
//! e linha de configuração (título, descrição, controle). Cores, tipos e raios vêm só do kit.

use rune::{El, TextStyle, col, el, row, text};
use rune_kit::Kit;

/// Fontes do tema (Inter e IBM Plex Mono) para `AppSpec::fonts`/`families`.
pub use rune_theme_opencode::{FAMILIES, FONTS};

/// Medidas da página (as mesmas do Hex).
pub const GUTTER: f32 = 32.0;
pub const SECTION_GAP: f32 = 20.0;
pub const LABEL_GAP: f32 = 8.0;
pub const ROW_PX: f32 = 16.0;
pub const ROW_H: f32 = 48.0;
pub const ROW_H_DESCRIBED: f32 = 60.0;

/// Descrições e textos secundários.
pub const DESCRIPTION: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0);

pub fn kit(dark: bool) -> &'static Kit {
    rune_theme_opencode::kit(dark)
}

/// Coluna de seções; os cards passam `ROW_PX` da margem, então o texto das linhas
/// fica alinhado ao título da página.
pub fn page(k: &Kit, title: &str) -> El {
    col()
        .w_full()
        .h_full()
        .fill(k.c.bg_deep)
        .pt(20.0)
        .pb(GUTTER)
        .px(GUTTER - ROW_PX)
        .gap(SECTION_GAP)
        .child(
            text(title.to_string())
                .key("page-title")
                .role("heading")
                .level(1)
                .font(TextStyle::new(17.0, 600.0).lh(24.0))
                .color(k.c.text_base)
                .mx(ROW_PX),
        )
}

/// Seção: rótulo discreto acima de um card com as linhas.
pub fn section(k: &Kit, key: &str, title: &str, rows: Vec<El>) -> El {
    col()
        .key(key)
        .gap(LABEL_GAP)
        .child(
            text(title.to_string())
                .role("heading")
                .level(2)
                .font(k.ty.ui_medium.lh(16.0))
                .color(k.c.text_muted)
                .mx(ROW_PX),
        )
        .child(card(k, rows))
}

/// Card elevado com separadores finos entre as linhas.
pub fn card(k: &Kit, rows: Vec<El>) -> El {
    let mut surface = col().key("card").fill(k.c.bg_base).radius(k.radius.lg);
    for shadow in &k.elevation.raised {
        surface = surface.box_shadow(*shadow);
    }
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            surface = surface.child(
                el().key(format!("sep{i}"))
                    .h(1.0)
                    .mx(ROW_PX)
                    .fill(k.c.border_muted)
                    .a11y_hidden(),
            );
        }
        surface = surface.child(r);
    }
    surface
}

/// Linha de configuração: título e descrição opcional à esquerda, controle à direita.
pub fn setting_row(k: &Kit, key: &str, title: &str, description: Option<&str>, control: El) -> El {
    let mut copy = col().grow(1.0).shrink().gap(2.0).child(
        text(title.to_string())
            .font(k.ty.ui_medium)
            .color(k.c.text_base),
    );
    if let Some(d) = description {
        copy = copy.child(text(d.to_string()).font(DESCRIPTION).color(k.c.text_muted));
    }
    row()
        .key(key)
        .label(title.to_string())
        .min_h(if description.is_some() {
            ROW_H_DESCRIBED
        } else {
            ROW_H
        })
        .px(ROW_PX)
        .py(8.0)
        .gap(16.0)
        .center_y()
        .child(copy)
        .child(control)
}
