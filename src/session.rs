//! Máquina de estados da sessão de gravação.
//!
//! `step` não executa nada: devolve efeitos que o controlador executa.
//! Toda resposta assíncrona carrega o [`SessionId`]; respostas de sessões antigas são ignoradas
//! (ou, se for uma captura que começou tarde, são canceladas).

use std::path::PathBuf;

use crate::geometry::{MonitorGeometry, MonitorRect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(pub u64);

/// O que será gravado: monitor identificado pelo `HMONITOR` e o recorte em pixels do monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub hmonitor: isize,
    pub monitor: MonitorGeometry,
    pub rect: MonitorRect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Selecting { id: SessionId },
    Starting { id: SessionId, target: Target },
    Recording { id: SessionId, target: Target },
    Finishing { id: SessionId },
    Done { id: SessionId, path: PathBuf },
    Error { message: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Atalho global ou item "Gravar" da bandeja.
    Hotkey,
    SelectionConfirmed {
        id: SessionId,
        target: Target,
    },
    SelectionCancelled {
        id: SessionId,
    },
    CaptureStarted {
        id: SessionId,
    },
    CaptureFailed {
        id: SessionId,
        message: String,
    },
    /// Botão Parar do indicador ou limite de duração.
    StopRequested {
        id: SessionId,
    },
    /// Esc durante a gravação: descarta sem gerar GIF.
    CancelRequested {
        id: SessionId,
    },
    Finished {
        id: SessionId,
        path: PathBuf,
    },
    FinishFailed {
        id: SessionId,
        message: String,
    },
    /// Fechar a janela de resultado/erro.
    Dismiss,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    OpenSelector {
        id: SessionId,
    },
    CloseSelector,
    StartCapture {
        id: SessionId,
        target: Target,
    },
    /// Para e finaliza o GIF (resposta: `Finished` ou `FinishFailed`).
    StopCapture {
        id: SessionId,
    },
    /// Interrompe e descarta (sem GIF).
    CancelCapture {
        id: SessionId,
    },
    ShowIndicator {
        id: SessionId,
        target: Target,
    },
    HideIndicator,
    ShowResult {
        path: PathBuf,
    },
    ShowError {
        message: String,
    },
    HideResult,
}

#[derive(Debug)]
pub struct Session {
    pub phase: Phase,
    next_id: u64,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            next_id: 1,
        }
    }
}

impl Session {
    pub fn current_id(&self) -> Option<SessionId> {
        match &self.phase {
            Phase::Selecting { id }
            | Phase::Starting { id, .. }
            | Phase::Recording { id, .. }
            | Phase::Finishing { id }
            | Phase::Done { id, .. } => Some(*id),
            Phase::Idle | Phase::Error { .. } => None,
        }
    }

    pub fn step(&mut self, event: Event) -> Vec<Effect> {
        use Effect as E;
        let phase = std::mem::replace(&mut self.phase, Phase::Idle);
        let (next, effects) = match (phase, event) {
            // Iniciar uma nova sessão (a partir de ocioso, resultado ou erro).
            (Phase::Idle | Phase::Done { .. } | Phase::Error { .. }, Event::Hotkey) => {
                let id = SessionId(self.next_id);
                self.next_id += 1;
                (
                    Phase::Selecting { id },
                    vec![E::HideResult, E::OpenSelector { id }],
                )
            }
            // O atalho durante a seleção cancela (equivale a Esc).
            (Phase::Selecting { .. }, Event::Hotkey) => (Phase::Idle, vec![E::CloseSelector]),
            (Phase::Selecting { id }, Event::SelectionConfirmed { id: got, target })
                if got == id =>
            {
                (
                    Phase::Starting { id, target },
                    vec![E::CloseSelector, E::StartCapture { id, target }],
                )
            }
            (Phase::Selecting { id }, Event::SelectionCancelled { id: got }) if got == id => {
                (Phase::Idle, vec![E::CloseSelector])
            }
            (Phase::Starting { id, target }, Event::CaptureStarted { id: got }) if got == id => (
                Phase::Recording { id, target },
                vec![E::ShowIndicator { id, target }],
            ),
            (Phase::Starting { id, .. }, Event::CaptureFailed { id: got, message })
                if got == id =>
            {
                (
                    Phase::Error {
                        message: message.clone(),
                    },
                    vec![E::ShowError { message }],
                )
            }
            // Parar enquanto ainda inicia: descarta, não há nada gravado.
            (Phase::Starting { id, .. }, Event::Hotkey) => {
                (Phase::Idle, vec![E::CancelCapture { id }])
            }
            (Phase::Recording { id, .. }, Event::Hotkey) => (
                Phase::Finishing { id },
                vec![E::HideIndicator, E::StopCapture { id }],
            ),
            (
                Phase::Starting { id, .. } | Phase::Recording { id, .. },
                Event::CancelRequested { id: got },
            ) if got == id => (Phase::Idle, vec![E::HideIndicator, E::CancelCapture { id }]),
            (Phase::Recording { id, .. }, Event::StopRequested { id: got }) if got == id => (
                Phase::Finishing { id },
                vec![E::HideIndicator, E::StopCapture { id }],
            ),
            // A captura pode falhar durante a gravação (monitor desconectado, por exemplo).
            (Phase::Recording { id, .. }, Event::CaptureFailed { id: got, message })
                if got == id =>
            {
                (
                    Phase::Error {
                        message: message.clone(),
                    },
                    vec![
                        E::HideIndicator,
                        E::CancelCapture { id },
                        E::ShowError { message },
                    ],
                )
            }
            (Phase::Finishing { id }, Event::Finished { id: got, path }) if got == id => (
                Phase::Done {
                    id,
                    path: path.clone(),
                },
                vec![E::ShowResult { path }],
            ),
            (Phase::Finishing { id }, Event::FinishFailed { id: got, message }) if got == id => (
                Phase::Error {
                    message: message.clone(),
                },
                vec![E::ShowError { message }],
            ),
            (Phase::Done { .. } | Phase::Error { .. }, Event::Dismiss) => {
                (Phase::Idle, vec![E::HideResult])
            }
            // Uma captura que começou depois de a sessão ter sido abandonada é cancelada.
            (phase, Event::CaptureStarted { id }) => (phase, vec![E::CancelCapture { id }]),
            // Qualquer outra combinação (eventos atrasados, duplicados ou de outra sessão) é ignorada.
            (phase, _) => (phase, vec![]),
        };
        self.phase = next;
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        Target {
            hmonitor: 42,
            monitor: MonitorGeometry {
                origin: (0, 0),
                size: (1920, 1080),
                scale: 1.0,
            },
            rect: MonitorRect {
                x: 10,
                y: 10,
                w: 100,
                h: 100,
            },
        }
    }

    fn started() -> (Session, SessionId) {
        let mut s = Session::default();
        s.step(Event::Hotkey);
        let id = s.current_id().unwrap();
        s.step(Event::SelectionConfirmed {
            id,
            target: target(),
        });
        s.step(Event::CaptureStarted { id });
        (s, id)
    }

    #[test]
    fn esc_durante_a_gravacao_descarta_sem_gif() {
        let (mut s, id) = started();
        let fx = s.step(Event::CancelRequested { id });
        assert_eq!(
            fx,
            vec![Effect::HideIndicator, Effect::CancelCapture { id }]
        );
        assert_eq!(s.phase, Phase::Idle);
        // Um Parar atrasado da mesma sessão não faz nada.
        assert!(s.step(Event::StopRequested { id }).is_empty());
        // Cancelamento de outra sessão é ignorado.
        let (mut s, id) = started();
        assert!(
            s.step(Event::CancelRequested {
                id: SessionId(id.0 + 7)
            })
            .is_empty()
        );
        assert!(matches!(s.phase, Phase::Recording { .. }));
    }

    #[test]
    fn fluxo_completo_do_atalho_ao_gif() {
        let mut s = Session::default();
        let fx = s.step(Event::Hotkey);
        let id = SessionId(1);
        assert_eq!(fx, vec![Effect::HideResult, Effect::OpenSelector { id }]);
        let fx = s.step(Event::SelectionConfirmed {
            id,
            target: target(),
        });
        assert_eq!(
            fx,
            vec![
                Effect::CloseSelector,
                Effect::StartCapture {
                    id,
                    target: target()
                }
            ]
        );
        let fx = s.step(Event::CaptureStarted { id });
        assert_eq!(
            fx,
            vec![Effect::ShowIndicator {
                id,
                target: target()
            }]
        );
        let fx = s.step(Event::Hotkey);
        assert_eq!(fx, vec![Effect::HideIndicator, Effect::StopCapture { id }]);
        assert_eq!(s.phase, Phase::Finishing { id });
        let path = PathBuf::from("a.gif");
        let fx = s.step(Event::Finished {
            id,
            path: path.clone(),
        });
        assert_eq!(fx, vec![Effect::ShowResult { path: path.clone() }]);
        assert_eq!(s.phase, Phase::Done { id, path });
        assert_eq!(s.step(Event::Dismiss), vec![Effect::HideResult]);
        assert_eq!(s.phase, Phase::Idle);
    }

    #[test]
    fn esc_cancela_a_selecao() {
        let mut s = Session::default();
        s.step(Event::Hotkey);
        let id = s.current_id().unwrap();
        assert_eq!(
            s.step(Event::SelectionCancelled { id }),
            vec![Effect::CloseSelector]
        );
        assert_eq!(s.phase, Phase::Idle);
    }

    #[test]
    fn nao_ha_sessoes_simultaneas() {
        let (mut s, id) = started();
        // Botão parar duplicado: o segundo é ignorado.
        s.step(Event::StopRequested { id });
        assert_eq!(s.step(Event::StopRequested { id }), vec![]);
        assert_eq!(s.phase, Phase::Finishing { id });
        // Atalho durante a finalização não abre outra seleção.
        assert_eq!(s.step(Event::Hotkey), vec![]);
    }

    #[test]
    fn eventos_de_sessoes_antigas_sao_ignorados() {
        let mut s = Session::default();
        s.step(Event::Hotkey);
        let old = s.current_id().unwrap();
        s.step(Event::SelectionCancelled { id: old });
        s.step(Event::Hotkey);
        let new = s.current_id().unwrap();
        assert_ne!(old, new);
        assert_eq!(
            s.step(Event::SelectionConfirmed {
                id: old,
                target: target()
            }),
            vec![]
        );
        assert_eq!(s.phase, Phase::Selecting { id: new });
        assert_eq!(
            s.step(Event::Finished {
                id: old,
                path: "x".into()
            }),
            vec![]
        );
        assert_eq!(
            s.step(Event::StopRequested { id: old }),
            vec![],
            "parar de outra sessão não faz nada"
        );
    }

    #[test]
    fn captura_que_inicia_tarde_e_cancelada() {
        let mut s = Session::default();
        s.step(Event::Hotkey);
        let id = s.current_id().unwrap();
        s.step(Event::SelectionConfirmed {
            id,
            target: target(),
        });
        // Usuário apertou o atalho antes de a captura iniciar.
        assert_eq!(s.step(Event::Hotkey), vec![Effect::CancelCapture { id }]);
        assert_eq!(s.phase, Phase::Idle);
        assert_eq!(
            s.step(Event::CaptureStarted { id }),
            vec![Effect::CancelCapture { id }]
        );
        assert_eq!(s.phase, Phase::Idle);
    }

    #[test]
    fn falhas_levam_a_erro_e_permitem_nova_sessao() {
        let (mut s, id) = started();
        let fx = s.step(Event::CaptureFailed {
            id,
            message: "monitor removido".into(),
        });
        assert!(fx.contains(&Effect::CancelCapture { id }));
        assert!(matches!(s.phase, Phase::Error { .. }));
        let fx = s.step(Event::Hotkey);
        assert!(matches!(fx[1], Effect::OpenSelector { .. }));

        let (mut s, id) = started();
        s.step(Event::Hotkey);
        s.step(Event::FinishFailed {
            id,
            message: "disco cheio".into(),
        });
        assert_eq!(
            s.phase,
            Phase::Error {
                message: "disco cheio".into()
            }
        );
    }
}
