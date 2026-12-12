//! Result window. When saved, the animated preview fills the top, with the name,
//! file details and actions below; "Copy file" is the only highlighted action (the most
//! common path is pasting the GIF into a chat). On error, show a title, message and Close in a smaller window.

use std::path::PathBuf;

use rune::{
    ClipboardContent, Cx, Drag, El, Phase, Pixels, SurfaceFit, TextEdit, Tx, col, el, row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::editor::{self, EditAction, Editor};
use super::kit;
use super::preview::{GifInfo, Playback, human_bytes, human_duration};
use super::selector::Sink;
use crate::session::Event;

/// Window sizes with preview (saved GIF) and without preview (error).
pub const SIZE: (f32, f32) = (520.0, 424.0);
pub const SIZE_FAILED: (f32, f32) = (520.0, 166.0);
/// Height of the preview area.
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

/// Shell actions performed outside the UI (open file/folder).
pub type Shell = std::sync::Arc<dyn Fn(ShellAction) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum ShellAction {
    Open(PathBuf),
    Reveal(PathBuf),
    Drag(PathBuf),
    RecordAgain,
    Rename(PathBuf, String),
    Recycle(PathBuf),
    Export(PathBuf, Export),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    Optimize(u64),
    Gif(crate::edit::EditOptions),
    Png(u64),
}

/// Preview state of the saved GIF.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PreviewState {
    Loading,
    Ready(GifInfo),
    Unavailable,
}

#[derive(Debug, Default, PartialEq)]
pub enum Panel {
    #[default]
    Main,
    Files,
    Rename,
    Recycle,
    Working,
    Optimize,
    Edit,
}

pub struct ResultUi {
    pub panel: Panel,
    pub editor: Editor,
    pub playback: std::sync::Arc<Playback>,
    pub notice: Option<String>,
    pub can_repeat: bool,
    pub name: TextEdit,
    size_limit: TextEdit,
    copied_path: bool,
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
            panel: Panel::Main,
            editor: Editor::new(0),
            playback: Default::default(),
            notice: None,
            can_repeat: false,
            copied_path: false,
            name: TextEdit::default(),
            size_limit: TextEdit::new("5"),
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
        self.copied_path = false;
        self.panel = Panel::Main;
        self.notice = None;
        self.name = TextEdit::default();
        self.preview_state = PreviewState::Loading;
        // Do not show the previous GIF's frame while the new one loads.
        self.preview.set(1, 1, vec![0, 0, 0, 0]);
    }

    pub fn begin_edit(&mut self) {
        if let PreviewState::Ready(info) = self.preview_state {
            self.editor = Editor::new(u64::from(info.total_cs));
            self.panel = Panel::Edit;
            self.submit_edit(EditAction::Seek(0));
        }
    }

    pub(crate) fn submit_edit(&mut self, action: EditAction) {
        self.notice = None;
        match action {
            EditAction::Seek(at) => self.playback.seek(Some(at)),
            EditAction::Save(options) => self.request_export(Export::Gif(options)),
            EditAction::Png(at) => self.request_export(Export::Png(at)),
            EditAction::Back => {
                self.panel = Panel::Main;
                self.playback.seek(None);
            }
        }
    }

    fn request_export(&mut self, job: Export) {
        if let Some(path) = self.path() {
            self.panel = Panel::Working;
            self.notice = None;
            (self.shell)(ShellAction::Export(path, job));
        }
    }

    fn target(&self) -> Option<u64> {
        let mb = self
            .size_limit
            .text
            .trim()
            .replace(',', ".")
            .parse::<f64>()
            .ok()?;
        (0.001..=4096.0)
            .contains(&mb)
            .then_some((mb * 1_000_000.0).floor() as u64)
    }

    pub fn path(&self) -> Option<PathBuf> {
        match &self.outcome {
            Some(Outcome::Saved(p)) => Some(p.clone()),
            _ => None,
        }
    }
}

fn action(key: &str, button: El) -> El {
    el().key(key.to_owned()).child(button)
}

/// File detail (dimensions, duration, size): subtle label, never clickable.
fn fact(k: &Kit, label: String) -> El {
    el().px(8.0)
        .py(3.0)
        .radius(k.radius.sm)
        .fill(k.c.layer_02)
        .child(text(label).font(k.ty.small).color(k.c.text_muted))
}

fn stage(s: &ResultUi, k: &Kit) -> El {
    let height = if s.panel == Panel::Edit {
        SIZE.1 - editor::HEIGHT
    } else {
        STAGE_H
    };
    let mut stage = el()
        .key("preview")
        .label(if s.panel == Panel::Main {
            "Drag the GIF to another app"
        } else {
            "GIF preview"
        })
        .on_drag(|s: &mut ResultUi, d: &mut Drag, _: &mut Tx| {
            if d.phase == Phase::Move
                && d.data == 0.0
                && d.dx.hypot(d.dy) > rune::drag_out::DRAG_THRESHOLD
                && s.panel == Panel::Main
                && let Some(path) = s.path()
            {
                d.data = 1.0;
                (s.shell)(ShellAction::Drag(path));
            }
        })
        .w_full()
        .h(height)
        .fill(k.c.black)
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .pixels_fit(&s.preview, SurfaceFit::Fit),
        );
    let caption = match s.preview_state {
        PreviewState::Loading => Some("Preparing preview…"),
        PreviewState::Unavailable => Some("Preview unavailable"),
        PreviewState::Ready(_) => None,
    };
    if let Some(caption) = caption {
        stage = stage.child(
            el().absolute(12.0, height - 30.0)
                .key("preview-caption")
                .child(text(caption).font(k.ty.small).color(k.c.text_faint)),
        );
    }
    stage.child(
        el().absolute(0.0, height - 1.0)
            .w_full()
            .h(1.0)
            .fill(k.c.border_muted)
            .a11y_hidden(),
    )
}

fn optimize_panel(s: &ResultUi, k: &Kit) -> El {
    let mut choices = row().center_y().gap(7.0);
    for mb in [2, 5, 10] {
        choices = choices.child(action(
            &format!("limit-{mb}"),
            Button::new(format!("{mb} MB"))
                .on_press(move |s: &mut ResultUi| {
                    s.size_limit = TextEdit::new(mb.to_string());
                })
                .build(k),
        ));
    }
    choices = choices
        .child(el().grow(1.0))
        .child(
            row().w(100.0).child(
                TextInput::new(&s.size_limit)
                    .width(Some(100.0))
                    .label("Maximum size in MB")
                    .placeholder("Custom")
                    .on_edit(|s: &mut ResultUi| &mut s.size_limit)
                    .build(k),
            ),
        )
        .child(text("MB").font(k.ty.ui_medium).color(k.c.text_base));
    let message = if s.target().is_none() {
        "Enter a size between 0.001 and 4096 MB.".to_string()
    } else if let PreviewState::Ready(info) = s.preview_state {
        format!(
            "Original {:.2} MB. Grif saves a separate copy.",
            info.bytes as f64 / 1_000_000.0
        )
    } else {
        "Grif saves a separate copy and keeps the original.".into()
    };
    col()
        .w_full()
        .grow(1.0)
        .px(18.0)
        .py(14.0)
        .gap(10.0)
        .child(
            text("Maximum file size")
                .font(rune::TextStyle::new(15.0, 600.0).lh(20.0))
                .color(k.c.text_base),
        )
        .child(text(message).font(k.ty.ui).color(k.c.text_muted))
        .child(choices)
        .child(el().grow(1.0))
        .child(
            row()
                .w_full()
                .child(action(
                    "back",
                    Button::new("Back")
                        .variant(ButtonVariant::Ghost)
                        .on_press(|s: &mut ResultUi| s.panel = Panel::Main)
                        .build(k),
                ))
                .child(el().grow(1.0))
                .child(action(
                    "optimize-save",
                    Button::new("Save optimized copy")
                        .variant(ButtonVariant::Contrast)
                        .disabled(s.target().is_none())
                        .on_press(|s: &mut ResultUi| {
                            if let Some(limit) = s.target() {
                                s.request_export(Export::Optimize(limit));
                            }
                        })
                        .build(k),
                )),
        )
}

fn saved(s: &ResultUi, k: &Kit, path: &std::path::Path) -> El {
    if matches!(s.panel, Panel::Optimize | Panel::Edit) {
        return col()
            .w_full()
            .h_full()
            .fill(k.c.bg_deep)
            .child(stage(s, k))
            .child(if s.panel == Panel::Edit {
                editor::controls(s, k)
            } else {
                optimize_panel(s, k)
            });
    }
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
    let copy = Button::new(if s.copied { "Copied" } else { "Copy file" })
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Regular)
        .on_press_tx(|s: &mut ResultUi, tx: &mut Tx| {
            if let Some(p) = s.path() {
                tx.copy_rich(ClipboardContent::default().with_files([p]));
                s.copied = true;
                s.copied_path = false;
            }
        })
        .build(k);
    let open = Button::new("Open")
        .variant(ButtonVariant::Neutral)
        .on_press(|s: &mut ResultUi| {
            if let Some(p) = s.path() {
                (s.shell)(ShellAction::Open(p));
            }
        })
        .build(k);
    let reveal = Button::new("Show in folder")
        .variant(ButtonVariant::Neutral)
        .on_press(|s: &mut ResultUi| {
            if let Some(p) = s.path() {
                (s.shell)(ShellAction::Reveal(p));
            }
        })
        .build(k);
    let mut controls = col().w_full().grow(1.0).px(18.0).py(14.0).gap(10.0);
    let title = match s.panel {
        Panel::Rename => "Rename GIF",
        Panel::Recycle => "Move this GIF to the Recycle Bin?",
        Panel::Working => "Working…",
        _ => "GIF saved",
    };
    let mut heading = row()
        .w_full()
        .center_y()
        .child(
            text(title)
                .key("title")
                .role("heading")
                .level(1)
                .font(rune::TextStyle::new(15.0, 600.0).lh(20.0))
                .color(k.c.text_base),
        )
        .child(el().grow(1.0));
    if s.panel == Panel::Main {
        heading = heading.child(
            text("Drag the preview to share")
                .font(k.ty.small)
                .color(k.c.text_muted)
                .mx(12.0),
        );
        if s.can_repeat {
            heading = heading.child(action(
                "again",
                Button::new("Record again")
                    .control_size(ControlSize::Small)
                    .variant(ButtonVariant::Neutral)
                    .on_press(|s: &mut ResultUi| (s.shell)(ShellAction::RecordAgain))
                    .build(k),
            ));
        }
    }
    controls = controls.child(heading);
    if s.panel == Panel::Rename {
        controls = controls.child(
            row().w_full().child(
                TextInput::new(&s.name)
                    .width(Some(484.0))
                    .label("File name")
                    .placeholder("File name")
                    .on_edit(|s: &mut ResultUi| &mut s.name)
                    .build(k),
            ),
        );
    } else {
        controls = controls.child(
            text(name)
                .key("detail")
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .truncate(),
        );
    }
    if let Some(note) = &s.notice {
        controls = controls.child(
            text(note.clone())
                .key("notice")
                .font(k.ty.small)
                .color(k.c.danger.fg)
                .truncate(),
        );
    } else if matches!(s.panel, Panel::Main | Panel::Files) {
        controls = controls.child(facts);
    }
    let back = || {
        action(
            "back",
            Button::new("Back")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut ResultUi| {
                    s.panel = Panel::Main;
                    s.notice = None;
                })
                .build(k),
        )
    };
    let buttons = row().gap(7.0).center_y().w_full();
    let buttons = match s.panel {
        Panel::Main => {
            let mut bar = buttons
                .child(action("copy", copy))
                .child(action("open", open))
                .child(action(
                    "edit",
                    Button::new("Edit")
                        .disabled(!matches!(s.preview_state, PreviewState::Ready(_)))
                        .on_press(|s: &mut ResultUi| s.begin_edit())
                        .build(k),
                ))
                .child(action(
                    "files",
                    Button::new("File actions")
                        .on_press(|s: &mut ResultUi| {
                            s.panel = Panel::Files;
                            s.notice = None;
                        })
                        .build(k),
                ));
            bar = bar.child(action(
                "optimize",
                Button::new("Optimize")
                    .on_press(|s: &mut ResultUi| {
                        s.panel = Panel::Optimize;
                        s.notice = None;
                    })
                    .build(k),
            ));
            bar.child(el().grow(1.0)).child(close(k))
        }
        Panel::Files => buttons
            .child(back())
            .child(action("reveal", reveal))
            .child(action(
                "copy-path",
                Button::new(if s.copied_path { "Copied" } else { "Copy path" })
                    .on_press_tx(|s: &mut ResultUi, tx: &mut Tx| {
                        if let Some(path) = s.path() {
                            tx.copy(path.to_string_lossy().to_string());
                            s.copied_path = true;
                            s.copied = false;
                        }
                    })
                    .build(k),
            ))
            .child(action(
                "rename",
                Button::new("Rename")
                    .on_press(|s: &mut ResultUi| {
                        s.name = TextEdit::new(
                            s.path()
                                .and_then(|p| {
                                    p.file_stem().map(|n| n.to_string_lossy().to_string())
                                })
                                .unwrap_or_default(),
                        );
                        s.name.set_selection(0, s.name.text.len());
                        s.panel = Panel::Rename;
                    })
                    .build(k),
            ))
            .child(el().grow(1.0))
            .child(action(
                "delete",
                Button::new("Delete…")
                    .variant(ButtonVariant::Danger)
                    .on_press(|s: &mut ResultUi| s.panel = Panel::Recycle)
                    .build(k),
            )),
        Panel::Rename | Panel::Recycle => {
            let rename = s.panel == Panel::Rename;
            buttons.child(back()).child(el().grow(1.0)).child(action(
                "confirm",
                Button::new(if rename {
                    "Save name"
                } else {
                    "Move to Recycle Bin"
                })
                .variant(if rename {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::Danger
                })
                .disabled(rename && s.name.text.trim().is_empty())
                .on_press(move |s: &mut ResultUi| {
                    if let Some(path) = s.path() {
                        s.panel = Panel::Working;
                        s.notice = None;
                        (s.shell)(if rename {
                            ShellAction::Rename(path, s.name.text.clone())
                        } else {
                            ShellAction::Recycle(path)
                        });
                    }
                })
                .build(k),
            ))
        }
        Panel::Optimize | Panel::Edit => unreachable!(),
        Panel::Working => buttons.child(el().grow(1.0)).child(close(k)),
    };
    col()
        .w_full()
        .h_full()
        .fill(k.c.bg_deep)
        .child(stage(s, k))
        .child(controls.child(el().grow(1.0)).child(buttons))
}

fn close(k: &Kit) -> El {
    action(
        "close",
        Button::new("Close")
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
                    text("Grif needs your attention")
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
    fn buttons_open_file_and_folder_and_close_dismisses() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let actions = Arc::new(Mutex::new(Vec::new()));
        let (e2, a2) = (events.clone(), actions.clone());
        let mut s = ResultUi::new(
            Arc::new(move |e| e2.lock().unwrap().push(e)),
            Arc::new(move |a| a2.lock().unwrap().push(a)),
        );
        let p = PathBuf::from(r"C:\x\grif.gif");
        s.set(Outcome::Saved(p.clone()));
        let mut rt = Runtime::new(s, view, SIZE, env());
        rt.frame(0.0);
        for key in ["open", "files", "reveal", "back", "copy", "close"] {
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
    fn deleting_needs_a_second_click_and_dragging_sends_a_single_file() {
        let actions = Arc::new(Mutex::new(Vec::new()));
        let out = actions.clone();
        let mut s = ResultUi::new(
            Arc::new(|_| {}),
            Arc::new(move |a| out.lock().unwrap().push(a)),
        );
        let path = PathBuf::from("sample.gif");
        s.set(Outcome::Saved(path.clone()));
        let mut rt = Runtime::new(s, view, SIZE, env());
        rt.frame(0.0);
        let (x, y) = rt.find("preview").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_move(x + 10.0, y);
        rt.pointer_move(x + 20.0, y);
        rt.pointer_up(x + 20.0, y);
        rt.frame(0.1);
        assert_eq!(
            *actions.lock().unwrap(),
            vec![ShellAction::Drag(path.clone())]
        );
        for key in ["files", "delete", "back", "files", "delete", "confirm"] {
            assert_eq!(actions.lock().unwrap().len(), 1);
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.2);
        }
        assert_eq!(actions.lock().unwrap()[1], ShellAction::Recycle(path));
    }

    #[test]
    fn custom_export_checks_limits_and_passes_an_exact_byte_budget() {
        let actions = Arc::new(Mutex::new(Vec::new()));
        let out = actions.clone();
        let mut s = ResultUi::new(
            Arc::new(|_| {}),
            Arc::new(move |a| out.lock().unwrap().push(a)),
        );
        let path = PathBuf::from("recording.gif");
        s.set(Outcome::Saved(path.clone()));
        s.size_limit = TextEdit::new("NaN");
        let mut rt = Runtime::new(s, view, SIZE, env());
        rt.frame(0.0);
        for key in ["optimize", "optimize-save"] {
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.1);
        }
        assert!(actions.lock().unwrap().is_empty());
        rt.update(|s, _| s.size_limit = TextEdit::new("1,25"));
        rt.frame(0.1);
        let (x, y) = rt.find("optimize-save").unwrap();
        assert_eq!(rt.state.target(), Some(1_250_000));
        assert!(x < SIZE.0 && y < SIZE.1, "save button at {x},{y}");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(
            *actions.lock().unwrap(),
            vec![ShellAction::Export(path, Export::Optimize(1_250_000))]
        );
    }

    #[test]
    fn edit_seeks_the_source_and_exports_only_the_selected_frame() {
        let actions = Arc::new(Mutex::new(vec![]));
        let out = actions.clone();
        let mut s = ResultUi::new(
            Arc::new(|_| {}),
            Arc::new(move |a| out.lock().unwrap().push(a)),
        );
        let path = PathBuf::from("input.gif");
        s.set(Outcome::Saved(path.clone()));
        s.can_repeat = true;
        s.preview_state = PreviewState::Ready(GifInfo {
            width: 240,
            height: 100,
            total_cs: 400,
            frames: 10,
            bytes: 1400,
        });
        let mut rt = Runtime::new(s, view, SIZE, env());
        rt.frame(0.);
        let click = |rt: &mut Runtime<ResultUi>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(x < SIZE.0 && y < SIZE.1);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.1);
        };
        click(&mut rt, "edit");
        assert_eq!(rt.state.playback.position(), Some(0));
        click(&mut rt, "back");
        assert_eq!(rt.state.playback.position(), None);
        click(&mut rt, "edit");
        click(&mut rt, "timeline");
        assert_eq!(rt.state.playback.position(), Some(200));
        click(&mut rt, "png");
        assert_eq!(rt.state.panel, Panel::Working);
        assert_eq!(
            *actions.lock().unwrap(),
            vec![ShellAction::Export(path, Export::Png(200))]
        );
    }

    #[test]
    fn preview_shows_loading_then_file_facts() {
        let mut s = ResultUi::new(Arc::new(|_| {}), Arc::new(|_| {}));
        s.set(Outcome::Saved(PathBuf::from(r"C:\x\grif.gif")));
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
            "order: preview, facts, actions"
        );
    }

    #[test]
    fn error_does_not_show_file_actions() {
        let mut s = ResultUi::new(Arc::new(|_| {}), Arc::new(|_| {}));
        s.set(Outcome::Failed("disk full".into()));
        let mut rt = Runtime::new(s, view, SIZE_FAILED, env());
        rt.frame(0.0);
        assert!(rt.find("open").is_none());
        assert!(rt.find("preview").is_none());
        let (_, y) = rt.find("close").unwrap();
        assert!(y < SIZE_FAILED.1);
    }
}
