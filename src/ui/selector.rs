//! Focused, topmost selector on one monitor. Release to record, or press E to edit first.

#[cfg(test)]
mod tests;
mod view;
#[cfg(windows)]
mod window;

use std::sync::Arc;

use rune::{Drag, Key, KeyEvent, Phase, Tx};

use crate::geometry::{LogicalPoint, MIN_SIDE, MonitorGeometry, MonitorRect};
use crate::session::{Event, SessionId, Target};

pub use view::{MASK, view};

pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;
/// A single selection result. Masks use physical pixels relative to the crop.
pub struct Confirmation {
    pub id: SessionId,
    pub target: Target,
    pub masks: Vec<MonitorRect>,
    pub favorite: bool,
    pub replay_secs: Option<u32>,
}
pub type Confirm = Arc<dyn Fn(Confirmation) + Send + Sync>;

#[derive(Default, PartialEq)]
enum Mode {
    #[default]
    Quick,
    Edit,
    Mask,
}

#[derive(Default)]
struct Draft {
    mode: Mode,
    rect: Option<MonitorRect>,
    masks: Vec<MonitorRect>,
    favorite: bool,
    toolbar_top: bool,
}

pub struct Selector {
    pub id: Option<SessionId>,
    pub hmonitor: isize,
    pub monitor: MonitorGeometry,
    pub max: (u32, u32),
    pub drag: Option<(LogicalPoint, LogicalPoint)>,
    pub message: Option<String>,
    pub sink: Sink,
    confirmation: Option<Confirm>,
    pub replay_secs: Option<u32>,
    pub favorites_full: bool,
    hover: Option<MonitorRect>,
    locked: bool,
    draft: Draft,
}

impl Selector {
    pub fn new(sink: Sink) -> Self {
        Self {
            id: None,
            hmonitor: 0,
            monitor: MonitorGeometry {
                origin: (0, 0),
                size: (1920, 1080),
                scale: 1.0,
            },
            max: (1920, 1200),
            drag: None,
            message: None,
            sink,
            confirmation: None,
            replay_secs: None,
            favorites_full: false,
            hover: None,
            locked: false,
            draft: Draft::default(),
        }
    }

    pub fn with_confirmation(mut self, confirmation: Confirm) -> Self {
        self.confirmation = Some(confirmation);
        self
    }

    pub fn reset(
        &mut self,
        id: SessionId,
        hmonitor: isize,
        monitor: MonitorGeometry,
        max: (u32, u32),
    ) {
        self.id = Some(id);
        self.hmonitor = hmonitor;
        self.monitor = monitor;
        self.max = max;
        self.clear();
    }

    fn clear(&mut self) {
        self.drag = None;
        self.locked = false;
        self.replay_secs = None;
        self.message = None;
        self.hover = None;
        self.draft = Draft::default();
    }

    fn validate(&self, rect: MonitorRect, masks: &[MonitorRect]) -> Result<(), String> {
        rect.validate_size(self.max).map_err(|e| e.to_string())?;
        if !rect.fits(self.monitor.size) {
            return Err("This area does not fit on this display.".into());
        }
        crate::geometry::validate_masks(rect, masks)
    }

    /// Call after reset on the matching monitor. Never start recording or discard an invalid mask.
    pub fn load_favorite(
        &mut self,
        rect: MonitorRect,
        masks: Vec<MonitorRect>,
    ) -> Result<(), String> {
        if self.id.is_none() || self.confirmation.is_none() {
            return Err("Favorites require an active selector with a confirmation handler.".into());
        }
        self.validate(rect, &masks)?;
        self.clear();
        self.draft = Draft {
            mode: Mode::Edit,
            rect: Some(rect),
            masks,
            favorite: true,
            toolbar_top: false,
        };
        Ok(())
    }

    pub fn cancel(&mut self) {
        if let Some(id) = self.id.take() {
            self.clear();
            (self.sink)(Event::SelectionCancelled { id });
        }
    }

    fn confirm(&mut self) {
        let (Some(id), Some(rect), None) = (self.id, self.draft.rect, self.drag) else {
            return;
        };
        let target = Target {
            hmonitor: self.hmonitor,
            monitor: self.monitor,
            rect,
        };
        self.id = None;
        let draft = std::mem::take(&mut self.draft);
        let replay_secs = self.replay_secs;
        self.clear();
        if let Some(send) = &self.confirmation {
            send(Confirmation {
                id,
                target,
                masks: draft.masks,
                favorite: draft.favorite,
                replay_secs,
            });
        } else {
            (self.sink)(Event::SelectionConfirmed { id, target });
        }
    }

    fn select(&mut self, rect: MonitorRect) {
        if let Err(message) = self.validate(rect, &self.draft.masks) {
            self.message = Some(message);
            return;
        }
        self.message = None;
        self.hover = None;
        self.draft.rect = Some(rect);
        if self.draft.mode == Mode::Quick {
            self.confirm();
        }
    }

    fn preset(&mut self, w: u32, h: u32) {
        if !self.draft.masks.is_empty() {
            self.message = Some("Undo masks before changing presets.".into());
            return;
        }
        let (mw, mh) = self.monitor.size;
        let x = mw.saturating_sub(w) / 2;
        let y = mh.saturating_sub(h) / 2;
        self.draft.mode = Mode::Edit;
        self.select(MonitorRect { x, y, w, h });
    }

    fn adjust(&mut self, dx: i32, dy: i32, resize: bool) {
        let Some(mut rect) = self.draft.rect else {
            return;
        };
        if resize {
            rect.w = rect.w.saturating_add_signed(dx);
            rect.h = rect.h.saturating_add_signed(dy);
        } else {
            rect.x = rect.x.saturating_add_signed(dx);
            rect.y = rect.y.saturating_add_signed(dy);
        }
        self.select(rect);
    }

    fn toggle_mask(&mut self) {
        self.message = None;
        self.draft.mode = if self.draft.mode == Mode::Mask {
            Mode::Edit
        } else {
            Mode::Mask
        };
    }

    fn undo(&mut self) {
        self.message = None;
        self.draft.masks.pop();
    }

    fn star(&mut self) {
        self.draft.favorite = !self.draft.favorite;
        self.message = (self.draft.favorite && self.favorites_full)
            .then(|| "Saving replaces the oldest of four favorites.".to_string());
    }

    fn replay(&mut self) {
        self.replay_secs = match self.replay_secs {
            None => Some(10),
            Some(10) => Some(20),
            Some(20) => Some(30),
            Some(_) => None,
        }
    }

    /// For a preset or edited region, drag inside to reposition. Drag outside to redraw
    /// only when that cannot silently reuse or discard a privacy mask.
    fn drag_rect(&self, a: LogicalPoint, b: LogicalPoint) -> Option<MonitorRect> {
        let start = self.monitor.pixel(a);
        let end = self.monitor.pixel(b);
        if let Some(r) = self.draft.rect {
            let inside =
                (r.x..r.right()).contains(&start.0) && (r.y..r.bottom()).contains(&start.1);
            if self.draft.mode == Mode::Mask {
                let local = |(x, y): (u32, u32)| {
                    (
                        x.saturating_sub(r.x).min(r.w),
                        y.saturating_sub(r.y).min(r.h),
                    )
                };
                return inside.then(|| MonitorRect::between(local(start), local(end)));
            }
            if inside {
                let slide = |origin, from, to, limit| {
                    (i64::from(origin) + i64::from(to) - i64::from(from)).clamp(0, i64::from(limit))
                        as u32
                };
                let x = slide(r.x, start.0, end.0, self.monitor.size.0 - r.w);
                let y = slide(r.y, start.1, end.1, self.monitor.size.1 - r.h);
                return Some(MonitorRect { x, y, ..r });
            }
            if !self.draft.masks.is_empty() {
                return None;
            }
        }
        let mut rect = MonitorRect::between(start, end);
        if self.locked {
            // Whole 16:9 blocks keep the ratio exact in every drag direction, even at the edge.
            let units = (rect.w / 16).min(rect.h / 9);
            rect.w = units * 16;
            rect.h = units * 9;
            if end.0 < start.0 {
                rect.x = start.0 - rect.w;
            }
            if end.1 < start.1 {
                rect.y = start.1 - rect.h;
            }
        }
        Some(rect)
    }

    fn on_drag(&mut self, d: &Drag, shift: bool) {
        if self.id.is_none() {
            return;
        }
        let p = LogicalPoint { x: d.x, y: d.y };
        let click = d.dx.abs() <= 2.0 && d.dy.abs() <= 2.0;
        self.locked = shift;
        match d.phase {
            Phase::Down => {
                self.message = None;
                self.drag = Some((p, p));
                // A shortcut can open the selector under a stationary pointer.
                #[cfg(windows)]
                if self.draft.rect.is_none()
                    && let Some(point) = d.screen_point()
                {
                    self.hover = window::at(self.monitor, point);
                }
            }
            Phase::Move => {
                if let Some((a, _)) = self.drag {
                    if !click {
                        // Returning to the anchor after dragging must not record a whole window.
                        self.hover = None;
                    }
                    self.drag = Some((a, p));
                }
            }
            Phase::Up => {
                let Some((a, _)) = self.drag.take() else {
                    return;
                };
                if d.cancelled() {
                    self.cancel();
                    return;
                }
                if click && let Some(rect) = self.hover.take() {
                    #[cfg(windows)]
                    if let Some(point) = d.screen_point()
                        && window::at(self.monitor, point) != Some(rect)
                    {
                        self.message = Some("The window moved. Select it again.".into());
                        return;
                    }
                    self.select(rect);
                    return;
                }
                self.hover = None;
                let Some(rect) = self.drag_rect(a, p) else {
                    self.message = Some("Start inside the selection.".into());
                    return;
                };
                if self.draft.mode == Mode::Mask {
                    if rect.w > 0 && rect.h > 0 {
                        if self.draft.masks.len() >= crate::geometry::MAX_MASKS {
                            self.message =
                                Some("Up to 32 masks. Undo a mask before adding another.".into());
                        } else {
                            self.draft.masks.push(rect);
                        }
                    }
                } else if rect.w >= MIN_SIDE && rect.h >= MIN_SIDE {
                    self.select(rect);
                }
            }
        }
    }
}

pub fn on_key(s: &mut Selector, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.id.is_none() {
        return false;
    }
    let extras = s.confirmation.is_some() && s.draft.rect.is_some();
    match &ev.key {
        Key::Escape => s.cancel(),
        Key::Text(key) if key.eq_ignore_ascii_case("e") && s.draft.rect.is_none() => {
            if !tx.key_repeat() {
                s.draft.mode = if s.draft.mode == Mode::Quick {
                    Mode::Edit
                } else {
                    Mode::Quick
                };
            }
        }
        _ if s.drag.is_some() => return false,
        Key::Enter => s.confirm(),
        Key::Left => s.adjust(-1, 0, ev.mods.shift),
        Key::Right => s.adjust(1, 0, ev.mods.shift),
        Key::Up => s.adjust(0, -1, ev.mods.shift),
        Key::Down => s.adjust(0, 1, ev.mods.shift),
        _ if tx.key_repeat() => return false,
        Key::Command('z') if extras => s.undo(),
        Key::Text(key) => match key.to_ascii_lowercase().as_str() {
            "1" => s.preset(640, 360),
            "2" => s.preset(800, 600),
            "3" => s.preset(1280, 720),
            "r" if s.confirmation.is_some() => s.replay(),
            "m" if extras => s.toggle_mask(),
            "f" if extras => s.star(),
            "h" => s.draft.toolbar_top = !s.draft.toolbar_top,
            _ => return false,
        },
        _ => return false,
    }
    true
}
