//! Optional effects for one active recording. Always pass a fresh copy of the
//! masked crop, including on timer ticks between Windows capture frames.

mod input;
mod paint;
#[cfg(test)]
mod tests;
mod zoom;

use std::collections::VecDeque;
use std::time::Duration;

use crate::encoder::RgbaFrame;
use crate::geometry::DesktopRect;
use crate::session::Target;
use input::Observer;
use zoom::Zoom;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct DemoOptions {
    pub cursor_highlight: bool,
    pub clicks: bool,
    pub scroll: bool,
    pub shortcuts: bool,
    pub zoom: bool,
}

impl DemoOptions {
    pub fn enabled(self) -> bool {
        self != Self::default()
    }
}

/// Physical pixels relative to the top left of the selected region.
type Point = (i32, i32);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shortcut {
    Copy,
    Paste,
    Undo,
}

#[derive(Clone, Copy)]
enum Event {
    Click(Point, Button),
    Scroll(Point, Direction),
    Shortcut(Shortcut),
}

pub struct Demo {
    area: DesktopRect,
    options: DemoOptions,
    observer: Option<Observer>,
    effects: Effects,
}

impl Demo {
    /// Start only when recording is active. Drop on stop, failure or cancellation.
    pub fn new(target: Target, options: DemoOptions) -> Result<Self, String> {
        let area = target.monitor.to_desktop(target.rect);
        let mut demo = Self {
            area,
            options,
            observer: None,
            effects: Effects::default(),
        };
        demo.resume()?;
        Ok(demo)
    }

    /// Stop observing input and discard all pending events and animations.
    pub fn pause(&mut self) {
        self.observer = None;
        self.effects = Effects::default();
    }

    pub fn resume(&mut self) -> Result<(), String> {
        if self.options.enabled() && self.observer.is_none() {
            self.observer = Some(Observer::start(self.area, self.options)?);
        }
        Ok(())
    }

    /// `elapsed` is recording time excluding pauses. Output dimensions stay fixed.
    pub fn apply(&mut self, frame: &mut RgbaFrame, elapsed: Duration) {
        let Some(observer) = &self.observer else {
            return;
        };
        if (frame.width, frame.height) != (self.area.w, self.area.h)
            || frame.width == 0
            || frame.height == 0
            || frame.bytes() != frame.width as usize * frame.height as usize * 4
        {
            return;
        }
        for event in observer.events() {
            self.effects.accept(event, self.options, elapsed);
        }
        let cursor = if self.options.cursor_highlight {
            input::cursor(self.area)
        } else {
            None
        };
        self.effects.render(frame, cursor, elapsed);
    }
}

#[derive(Default)]
struct Effects {
    rings: VecDeque<(Duration, Point, Button)>,
    scroll: Option<(Duration, Point, Direction)>,
    badge: Option<(Duration, Shortcut)>,
    zoom: Zoom,
}

impl Effects {
    fn accept(&mut self, event: Event, options: DemoOptions, now: Duration) {
        match event {
            Event::Click(point, button) => {
                if options.clicks {
                    if self.rings.len() == 8 {
                        self.rings.pop_front();
                    }
                    self.rings.push_back((now, point, button));
                }
                if options.zoom {
                    self.zoom.focus(point, now);
                }
            }
            Event::Scroll(point, direction) => self.scroll = Some((now, point, direction)),
            Event::Shortcut(key) => self.badge = Some((now, key)),
        }
    }

    fn render(&mut self, frame: &mut RgbaFrame, cursor: Option<Point>, now: Duration) {
        let view = self.zoom.apply(frame, now);
        if let Some(point) = cursor {
            paint::halo(frame, view.project(point));
        }
        self.rings.retain(|&(start, point, button)| {
            let phase = now.saturating_sub(start).as_secs_f32() / 0.48;
            if phase < 1.0 {
                paint::ring(frame, view.project(point), button, phase);
            }
            phase < 1.0
        });
        if let Some((start, point, direction)) = self.scroll {
            let phase = now.saturating_sub(start).as_secs_f32() / 0.45;
            if phase < 1.0 {
                paint::arrow(frame, view.project(point), direction, phase);
            } else {
                self.scroll = None;
            }
        }
        if let Some((start, key)) = self.badge {
            let age = now.saturating_sub(start).as_secs_f32();
            if age < 1.2 {
                paint::badge(frame, key, ((1.2 - age) / 0.2).min(1.0));
            } else {
                self.badge = None;
            }
        }
    }
}
