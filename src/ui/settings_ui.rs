//! Janela de configurações: atalho (gravado com o `ShortcutRecorder` do rune-kit), FPS,
//! cursor e duração máxima. Cada mudança é aplicada e salva na hora.

use std::rc::Rc;
use std::sync::Arc;

use rune::tok::{self, type_};
use rune::{Color, Cursor, Cx, El, Shortcut, ShortcutError, Tx, col, el, row, text};
use rune_kit::{Kit, ShortcutRecorder, ShortcutRecorderState};

use crate::settings::Settings;

pub const SIZE: (f32, f32) = (560.0, 340.0);

/// Registra o novo atalho antes de liberar o anterior; erro mantém o anterior.
pub type Register = Rc<dyn Fn(Option<&Shortcut>) -> Result<(), ShortcutError>>;
/// Persiste e aplica as configurações (no controlador).
pub type Save = Arc<dyn Fn(Settings) + Send + Sync>;

pub struct SettingsUi {
    pub settings: Settings,
    pub recorder: ShortcutRecorderState,
    pub register: Register,
    pub save: Save,
    pub open_folder: Arc<dyn Fn(&std::path::Path) + Send + Sync>,
}

impl SettingsUi {
    pub fn new(settings: Settings, register: Register, save: Save) -> Self {
        let recorder = ShortcutRecorderState::new(settings.atalho.parse().ok());
        Self {
            settings,
            recorder,
            register,
            save,
            open_folder: Arc::new(|_| {}),
        }
    }

    fn commit(&mut self) {
        (self.save)(self.settings.clone());
    }

    pub fn set_fps(&mut self, fps: u32) {
        self.settings.fps = fps;
        self.commit();
    }

    pub fn set_cursor(&mut self, on: bool) {
        self.settings.cursor = on;
        self.commit();
    }

    pub fn set_max(&mut self, secs: u32) {
        self.settings.duracao_max_s = secs;
        self.commit();
    }

    pub fn change_shortcut(&mut self, next: Option<&Shortcut>) -> Result<(), ShortcutError> {
        (self.register)(next)?;
        self.settings.atalho = next.map(|s| s.to_string()).unwrap_or_default();
        self.commit();
        Ok(())
    }
}

fn chip(key: String, label: String, on: bool) -> El {
    let t = tok::theme(true);
    el().key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .px(10.0)
        .py(5.0)
        .radius(6.0)
        .fill(if on {
            tok::accent(0, true)
        } else {
            t.control_off
        })
        .child(text(label).font(type_::LABEL).color(Color::WHITE))
}

/// Mantém o fim do caminho (a parte que identifica a pasta) e marca o corte com "…".
pub fn shorten(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max {
        return path.to_string();
    }
    let tail: String = path.chars().skip(n - (max - 1)).collect();
    format!("…{tail}")
}

fn line(label: &str, control: El) -> El {
    let t = tok::theme(true);
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            el().w(150.0)
                .child(text(label.to_string()).font(type_::BODY).color(t.text)),
        )
        .child(control)
}

pub fn view(s: &SettingsUi, _: &mut Cx<SettingsUi>) -> El {
    let t = tok::theme(true);
    let k = Kit::neutral(true);
    let recorder =
        ShortcutRecorder::new("atalho", &s.recorder, |s: &mut SettingsUi| &mut s.recorder)
            .label("Atalho para gravar")
            .on_change(|s: &mut SettingsUi, next: Option<&Shortcut>, _: &mut Tx| {
                s.change_shortcut(next)
            })
            .build(&k);

    let mut fps = row().gap(6.0);
    for v in [10u32, 15, 20, 30] {
        fps = fps.child(
            chip(format!("fps-{v}"), v.to_string(), s.settings.fps == v)
                .on_press(move |s: &mut SettingsUi| s.set_fps(v)),
        );
    }
    let mut max = row().gap(6.0);
    for v in [30u32, 60, 120, 300] {
        max = max.child(
            chip(
                format!("max-{v}"),
                format!("{v} s"),
                s.settings.duracao_max_s == v,
            )
            .on_press(move |s: &mut SettingsUi| s.set_max(v)),
        );
    }
    let cursor = row()
        .gap(6.0)
        .child(
            chip("cursor-sim".into(), "Sim".into(), s.settings.cursor)
                .on_press(|s: &mut SettingsUi| s.set_cursor(true)),
        )
        .child(
            chip("cursor-nao".into(), "Não".into(), !s.settings.cursor)
                .on_press(|s: &mut SettingsUi| s.set_cursor(false)),
        );
    let folder = row()
        .gap(8.0)
        .center_y()
        .child(
            el().w(260.0).child(
                text(shorten(&s.settings.pasta.display().to_string(), 40))
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            ),
        )
        .child(
            chip("abrir-pasta".into(), "Abrir".into(), false).on_press(|s: &mut SettingsUi| {
                let _ = std::fs::create_dir_all(&s.settings.pasta);
                (s.open_folder)(&s.settings.pasta)
            }),
        );
    col()
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(14.0)
        .fill(t.bg)
        .child(
            text("Configurações")
                .font(type_::TITLE.lh(22.0))
                .color(t.text),
        )
        .child(line("Atalho", recorder))
        .child(line("Quadros por segundo", fps))
        .child(line("Mostrar cursor", cursor))
        .child(line("Duração máxima", max))
        .child(line("Pasta dos GIFs", folder))
        .child(el().grow(1.0))
        .child(
            text("As mudanças são salvas na hora e valem para a próxima gravação.")
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::cell::RefCell;
    use std::sync::Mutex;

    type Setup = (
        Runtime<SettingsUi>,
        Arc<Mutex<Vec<Settings>>>,
        Rc<RefCell<Vec<String>>>,
    );

    fn setup(fail: bool) -> Setup {
        let saved = Arc::new(Mutex::new(Vec::new()));
        let registered = Rc::new(RefCell::new(Vec::new()));
        let (s2, r2) = (saved.clone(), registered.clone());
        let register: Register = Rc::new(move |next: Option<&Shortcut>| {
            if fail {
                return Err(ShortcutError::Conflict);
            }
            r2.borrow_mut()
                .push(next.map(|s| s.to_string()).unwrap_or_default());
            Ok(())
        });
        let ui = SettingsUi::new(
            Settings::default(),
            register,
            Arc::new(move |s| s2.lock().unwrap().push(s)),
        );
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(ui, view, SIZE, env);
        rt.frame(0.0);
        (rt, saved, registered)
    }

    fn press(rt: &mut Runtime<SettingsUi>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
    }

    #[test]
    fn caminho_longo_e_encurtado_pelo_inicio() {
        assert_eq!(shorten(r"C:\a", 40), r"C:\a");
        let long = r"C:\Users\alguem\Projects\recorte-gif\proof\e2e\gifs";
        let s = shorten(long, 20);
        assert_eq!(s.chars().count(), 20);
        assert!(s.starts_with('…') && s.ends_with(r"e2e\gifs"));
    }

    #[test]
    fn escolhas_sao_salvas_na_hora() {
        let (mut rt, saved, _) = setup(false);
        press(&mut rt, "fps-30");
        press(&mut rt, "cursor-nao");
        press(&mut rt, "max-120");
        let last = saved.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (last.fps, last.cursor, last.duracao_max_s),
            (30, false, 120)
        );
        assert_eq!(saved.lock().unwrap().len(), 3);
    }

    #[test]
    fn trocar_atalho_registra_e_salva() {
        let (mut rt, saved, registered) = setup(false);
        let next: Shortcut = "ctrl+shift+f9".parse().unwrap();
        rt.state.change_shortcut(Some(&next)).unwrap();
        assert_eq!(*registered.borrow(), vec!["ctrl+shift+f9".to_string()]);
        assert_eq!(saved.lock().unwrap()[0].atalho, "ctrl+shift+f9");
    }

    #[test]
    fn conflito_mantem_o_atalho_anterior() {
        let (mut rt, saved, _) = setup(true);
        let next: Shortcut = "ctrl+shift+f9".parse().unwrap();
        assert_eq!(
            rt.state.change_shortcut(Some(&next)),
            Err(ShortcutError::Conflict)
        );
        assert_eq!(rt.state.settings.atalho, "ctrl+alt+g");
        assert!(saved.lock().unwrap().is_empty());
    }
}
