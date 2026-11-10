//! Janela de resultado: GIF salvo (abrir, abrir pasta, copiar arquivo) ou erro.

use std::path::PathBuf;

use rune::tok::{self, type_};
use rune::{ClipboardContent, Color, Cursor, Cx, El, Tx, col, el, row, text};

use super::selector::Sink;
use crate::session::Event;

pub const SIZE: (f32, f32) = (460.0, 170.0);

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Saved(PathBuf),
    Failed(String),
}

/// Ações de shell executadas fora da interface (abrir arquivo/pasta).
pub type Shell = std::sync::Arc<dyn Fn(ShellAction) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum ShellAction {
    Open(PathBuf),
    Reveal(PathBuf),
}

pub struct ResultUi {
    pub outcome: Option<Outcome>,
    pub copied: bool,
    pub sink: Sink,
    pub shell: Shell,
}

impl ResultUi {
    pub fn new(sink: Sink, shell: Shell) -> Self {
        Self {
            outcome: None,
            copied: false,
            sink,
            shell,
        }
    }

    pub fn set(&mut self, outcome: Outcome) {
        self.outcome = Some(outcome);
        self.copied = false;
    }

    fn path(&self) -> Option<PathBuf> {
        match &self.outcome {
            Some(Outcome::Saved(p)) => Some(p.clone()),
            _ => None,
        }
    }
}

fn button(key: &'static str, label: &'static str, primary: bool) -> El {
    let t = tok::theme(true);
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .px(12.0)
        .py(7.0)
        .radius(7.0)
        .fill(if primary {
            tok::accent(0, true)
        } else {
            t.control_off
        })
        .child(text(label).font(type_::TITLE).color(Color::WHITE))
}

pub fn view(s: &ResultUi, _: &mut Cx<ResultUi>) -> El {
    let t = tok::theme(true);
    let (title, detail) = match &s.outcome {
        Some(Outcome::Saved(p)) => ("GIF salvo".to_string(), p.display().to_string()),
        Some(Outcome::Failed(e)) => ("Não foi possível gerar o GIF".to_string(), e.clone()),
        None => (String::new(), String::new()),
    };
    let mut actions = row().gap(8.0);
    if s.path().is_some() {
        actions = actions
            .child(button("open", "Abrir", true).on_press(|s: &mut ResultUi| {
                if let Some(p) = s.path() {
                    (s.shell)(ShellAction::Open(p));
                }
            }))
            .child(
                button("reveal", "Abrir pasta", false).on_press(|s: &mut ResultUi| {
                    if let Some(p) = s.path() {
                        (s.shell)(ShellAction::Reveal(p));
                    }
                }),
            )
            .child(
                button(
                    "copy",
                    if s.copied {
                        "Copiado ✓"
                    } else {
                        "Copiar arquivo"
                    },
                    false,
                )
                .on_press_tx(|s: &mut ResultUi, tx: &mut Tx| {
                    if let Some(p) = s.path() {
                        tx.copy_rich(ClipboardContent::default().with_files([p]));
                        s.copied = true;
                    }
                }),
            );
    }
    actions = actions
        .child(el().grow(1.0))
        .child(
            button("close", "Fechar", false).on_press_tx(|s: &mut ResultUi, tx: &mut Tx| {
                (s.sink)(Event::Dismiss);
                tx.close_window();
            }),
        );
    col()
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(10.0)
        .fill(t.bg)
        .child(
            text(title)
                .key("title")
                .font(type_::TITLE.lh(22.0))
                .color(t.text),
        )
        .child(
            text(detail)
                .key("detail")
                .font(type_::BODY)
                .color(t.text_secondary),
        )
        .child(el().grow(1.0))
        .child(actions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::{Arc, Mutex};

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
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(s, view, SIZE, env);
        rt.frame(0.0);
        for key in ["open", "reveal", "copy", "close"] {
            let (x, y) = rt.find(key).unwrap();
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
    fn erro_nao_mostra_acoes_de_arquivo() {
        let mut s = ResultUi::new(Arc::new(|_| {}), Arc::new(|_| {}));
        s.set(Outcome::Failed("disco cheio".into()));
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(s, view, SIZE, env);
        rt.frame(0.0);
        assert!(rt.find("open").is_none());
        assert!(rt.find("close").is_some());
    }
}
