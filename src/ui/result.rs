//! Janela de resultado. Salvo: a prévia animada ocupa o topo de ponta a ponta, com o nome,
//! os fatos do arquivo e as ações abaixo; "Copiar arquivo" é a única ação em destaque (o caminho
//! mais comum é colar o GIF num chat). Erro: título, mensagem e Fechar, numa janela menor.

use std::path::PathBuf;

use rune::{ClipboardContent, Cx, El, Pixels, SurfaceFit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::kit;
use super::preview::{GifInfo, human_bytes, human_duration};
use super::selector::Sink;
use crate::session::Event;

/// Janela com prévia (GIF salvo) e sem prévia (erro).
pub const SIZE: (f32, f32) = (480.0, 396.0);
pub const SIZE_FAILED: (f32, f32) = (480.0, 150.0);
/// Altura da área da prévia.
pub const STAGE_H: f32 = 252.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Saved(PathBuf),
    Failed(String),
}

impl Outcome {
    pub fn size(&self) -> (f32, f32) {
        match self {
            Outcome::Saved(_) => SIZE,
            Outcome::Failed(_) => SIZE_FAILED,
        }
    }
}

/// Ações de shell executadas fora da interface (abrir arquivo/pasta).
pub type Shell = std::sync::Arc<dyn Fn(ShellAction) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum ShellAction {
    Open(PathBuf),
    Reveal(PathBuf),
}

/// Estado da prévia do GIF salvo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PreviewState {
    Loading,
    Ready(GifInfo),
    Unavailable,
}

pub struct ResultUi {
    pub outcome: Option<Outcome>,
    pub copied: bool,
    pub preview: Pixels,
    pub preview_state: PreviewState,
    pub sink: Sink,
    pub shell: Shell,
}

impl ResultUi {
    pub fn new(sink: Sink, shell: Shell) -> Self {
        Self {
            outcome: None,
            copied: false,
            preview: Pixels::new(),
            preview_state: PreviewState::Loading,
            sink,
            shell,
        }
    }

    pub fn set(&mut self, outcome: Outcome) {
        self.outcome = Some(outcome);
        self.copied = false;
        self.preview_state = PreviewState::Loading;
        // Não mostrar o quadro do GIF anterior enquanto o novo carrega.
        self.preview.set(1, 1, vec![0, 0, 0, 0]);
    }

    fn path(&self) -> Option<PathBuf> {
        match &self.outcome {
            Some(Outcome::Saved(p)) => Some(p.clone()),
            _ => None,
        }
    }
}

fn action(key: &'static str, button: El) -> El {
    el().key(key).child(button)
}

/// Fato do arquivo (dimensões, duração, tamanho): etiqueta discreta, nunca clicável.
fn fact(k: &Kit, label: String) -> El {
    el().px(8.0)
        .py(3.0)
        .radius(k.radius.sm)
        .fill(k.c.layer_02)
        .child(text(label).font(k.ty.small).color(k.c.text_muted))
}

fn stage(s: &ResultUi, k: &Kit) -> El {
    let mut stage = el()
        .key("preview")
        .w_full()
        .h(STAGE_H)
        .fill(k.c.black)
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .pixels_fit(&s.preview, SurfaceFit::Fit),
        );
    let caption = match s.preview_state {
        PreviewState::Loading => Some("Preparando prévia…"),
        PreviewState::Unavailable => Some("Prévia indisponível"),
        PreviewState::Ready(_) => None,
    };
    if let Some(caption) = caption {
        stage = stage.child(
            el().absolute(12.0, STAGE_H - 30.0)
                .key("preview-caption")
                .child(text(caption).font(k.ty.small).color(k.c.text_faint)),
        );
    }
    stage.child(
        el().absolute(0.0, STAGE_H - 1.0)
            .w_full()
            .h(1.0)
            .fill(k.c.border_muted)
            .a11y_hidden(),
    )
}

fn saved(s: &ResultUi, k: &Kit, path: &std::path::Path) -> El {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut facts = row().key("facts").gap(6.0);
    if let PreviewState::Ready(info) = s.preview_state {
        facts = facts
            .child(fact(k, format!("{} × {} px", info.width, info.height)))
            .child(fact(k, human_duration(info.total_cs)))
            .child(fact(k, human_bytes(info.bytes)));
    }
    let copy = Button::new(if s.copied {
        "Copiado"
    } else {
        "Copiar arquivo"
    })
    .variant(ButtonVariant::Contrast)
    .control_size(ControlSize::Regular)
    .on_press_tx(|s: &mut ResultUi, tx: &mut Tx| {
        if let Some(p) = s.path() {
            tx.copy_rich(ClipboardContent::default().with_files([p]));
            s.copied = true;
        }
    })
    .build(k);
    let open = Button::new("Abrir")
        .variant(ButtonVariant::Neutral)
        .on_press(|s: &mut ResultUi| {
            if let Some(p) = s.path() {
                (s.shell)(ShellAction::Open(p));
            }
        })
        .build(k);
    let reveal = Button::new("Mostrar na pasta")
        .variant(ButtonVariant::Neutral)
        .on_press(|s: &mut ResultUi| {
            if let Some(p) = s.path() {
                (s.shell)(ShellAction::Reveal(p));
            }
        })
        .build(k);
    col()
        .w_full()
        .h_full()
        .fill(k.c.bg_deep)
        .child(stage(s, k))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .px(20.0)
                .pt(16.0)
                .pb(18.0)
                .gap(12.0)
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("GIF salvo")
                                .key("title")
                                .role("heading")
                                .level(1)
                                .font(rune::TextStyle::new(15.0, 600.0).lh(20.0))
                                .color(k.c.text_base),
                        )
                        .child(
                            text(name)
                                .key("detail")
                                .font(k.ty.ui)
                                .color(k.c.text_muted)
                                .truncate(),
                        ),
                )
                .child(facts)
                .child(el().grow(1.0))
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(action("copy", copy))
                        .child(action("open", open))
                        .child(action("reveal", reveal))
                        .child(el().grow(1.0))
                        .child(close(k)),
                ),
        )
}

fn close(k: &Kit) -> El {
    action(
        "close",
        Button::new("Fechar")
            .variant(ButtonVariant::Ghost)
            .on_press_tx(|s: &mut ResultUi, tx: &mut Tx| {
                (s.sink)(Event::Dismiss);
                tx.close_window();
            })
            .build(k),
    )
}

fn failed(k: &Kit, message: &str) -> El {
    col()
        .w_full()
        .h_full()
        .fill(k.c.bg_deep)
        .px(20.0)
        .pt(18.0)
        .pb(18.0)
        .gap(6.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(el().size(8.0, 8.0).radius(4.0).fill(k.c.danger.fg))
                .child(
                    text("Não foi possível gerar o GIF")
                        .key("title")
                        .role("heading")
                        .level(1)
                        .font(rune::TextStyle::new(15.0, 600.0).lh(20.0))
                        .color(k.c.text_base),
                ),
        )
        .child(
            text(message.to_string())
                .key("detail")
                .font(k.ty.ui)
                .color(k.c.text_muted),
        )
        .child(el().grow(1.0))
        .child(row().child(el().grow(1.0)).child(close(k)))
}

pub fn view(s: &ResultUi, cx: &mut Cx<ResultUi>) -> El {
    let k = kit::kit(cx.system_dark());
    match &s.outcome {
        Some(Outcome::Saved(p)) => saved(s, k, p),
        Some(Outcome::Failed(e)) => failed(k, e),
        None => el().w_full().h_full().fill(k.c.bg_deep),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::{Arc, Mutex};

    fn env() -> Env {
        Env {
            system_dark: true,
            scale: 1.0,
        }
    }

    #[test]
    fn botoes_abrem_arquivo_e_pasta_e_fechar_dispensa() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let actions = Arc::new(Mutex::new(Vec::new()));
        let (e2, a2) = (events.clone(), actions.clone());
        let mut s = ResultUi::new(
            Arc::new(move |e| e2.lock().unwrap().push(e)),
            Arc::new(move |a| a2.lock().unwrap().push(a)),
        );
        let p = PathBuf::from(r"C:\x\recorte.gif");
        s.set(Outcome::Saved(p.clone()));
        let mut rt = Runtime::new(s, view, SIZE, env());
        rt.frame(0.0);
        for key in ["open", "reveal", "copy", "close"] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.1);
        }
        assert_eq!(
            *actions.lock().unwrap(),
            vec![ShellAction::Open(p.clone()), ShellAction::Reveal(p)]
        );
        assert!(rt.state.copied);
        assert_eq!(*events.lock().unwrap(), vec![Event::Dismiss]);
    }

    #[test]
    fn previa_carregando_e_depois_fatos_do_arquivo() {
        let mut s = ResultUi::new(Arc::new(|_| {}), Arc::new(|_| {}));
        s.set(Outcome::Saved(PathBuf::from(r"C:\x\recorte.gif")));
        let mut rt = Runtime::new(s, view, SIZE, env());
        rt.frame(0.0);
        assert!(rt.find("preview").is_some());
        assert!(
            rt.find("preview-caption").is_some(),
            "legenda enquanto carrega"
        );
        rt.update(|s, _| {
            s.preview_state = PreviewState::Ready(GifInfo {
                width: 480,
                height: 320,
                frames: 12,
                total_cs: 578,
                bytes: 1_258_291,
            })
        });
        rt.frame(0.1);
        assert!(rt.find("preview-caption").is_none());
        let (_, fy) = rt.find("facts").unwrap();
        let (_, by) = rt.find("copy").unwrap();
        assert!(
            fy > STAGE_H && by > fy && by < SIZE.1,
            "ordem: prévia, fatos, ações"
        );
    }

    #[test]
    fn erro_nao_mostra_acoes_de_arquivo() {
        let mut s = ResultUi::new(Arc::new(|_| {}), Arc::new(|_| {}));
        s.set(Outcome::Failed("disco cheio".into()));
        let mut rt = Runtime::new(s, view, SIZE_FAILED, env());
        rt.frame(0.0);
        assert!(rt.find("open").is_none());
        assert!(rt.find("preview").is_none());
        let (_, y) = rt.find("close").unwrap();
        assert!(y < SIZE_FAILED.1);
    }
}
