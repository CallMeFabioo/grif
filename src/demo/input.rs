//! A recording owns its observer. Only button presses and wheel directions use
//! a mouse hook. Shortcuts are sampled as complete chords, never registered.

use std::cell::OnceCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WAIT_FAILED, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_C, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V,
    VK_Z,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetPhysicalCursorPos, GetWindowRect, HC_ACTION, MSG,
    MSLLHOOKSTRUCT, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW,
    QS_ALLINPUT, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WM_LBUTTONDOWN,
    WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN,
};

use super::{Button, DemoOptions, DesktopRect, Direction, Event, Point, Shortcut};

const CAPACITY: usize = 16;

pub(super) struct Observer {
    rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Observer {
    pub(super) fn channel() -> (Self, SyncSender<Event>) {
        let (tx, rx) = sync_channel(CAPACITY);
        let observer = Self {
            rx,
            stop: Arc::default(),
            worker: None,
        };
        (observer, tx)
    }

    pub fn start(area: DesktopRect, options: DemoOptions) -> Result<Self, String> {
        let (mut observer, tx) = Self::channel();
        let mouse = options.clicks || options.zoom || options.scroll;
        if !mouse && !options.shortcuts {
            return Ok(observer); // Only the halo needs the current pointer at render time.
        }
        let stop = observer.stop.clone();
        let (ready, started) = sync_channel(1);
        observer.worker = Some(
            thread::Builder::new()
                .name("grif-demo".into())
                .spawn(move || {
                    let hook = if mouse {
                        MOUSE.with(|slot| {
                            slot.get_or_init(|| Mouse {
                                area,
                                options,
                                tx: tx.clone(),
                            });
                        });
                        // SAFETY: the low-level callback runs on this thread while it pumps messages.
                        let installed = unsafe {
                            GetModuleHandleW(None).and_then(|module| {
                                SetWindowsHookExW(
                                    WH_MOUSE_LL,
                                    Some(on_mouse),
                                    Some(module.into()),
                                    0,
                                )
                            })
                        };
                        match installed {
                            Ok(hook) => Some(hook),
                            Err(e) => {
                                let _ = ready
                                    .send(Err(format!("could not observe demo mouse events: {e}")));
                                return;
                            }
                        }
                    } else {
                        None
                    };
                    if ready.send(Ok(())).is_ok() {
                        observe(area, options.shortcuts, &tx, &stop);
                    }
                    if let Some(hook) = hook {
                        // SAFETY: this thread owns the installed hook and is done pumping.
                        let _ = unsafe { UnhookWindowsHookEx(hook) };
                    }
                })
                .map_err(|e| format!("could not start demo input: {e}"))?,
        );
        started.recv().map_err(|_| "demo input failed to start")??;
        Ok(observer)
    }

    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.rx.try_iter().take(CAPACITY)
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn observe(area: DesktopRect, shortcuts: bool, tx: &SyncSender<Event>, stop: &AtomicBool) {
    let mut next = Instant::now();
    let mut previous = None;
    while !stop.load(Ordering::Acquire) {
        // Pump sent hook messages immediately. Timeout bounds the idle wait on teardown.
        let mut msg = MSG::default();
        // SAFETY: this thread owns no windows and msg is valid writable storage.
        unsafe {
            if MsgWaitForMultipleObjectsEx(None, 16, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
                == WAIT_FAILED
                || (PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool()
                    && msg.message == WM_QUIT)
            {
                break;
            }
        }
        if shortcuts && Instant::now() >= next && !stop.load(Ordering::Acquire) {
            next = Instant::now() + Duration::from_millis(15);
            // Establish a baseline on entry so a held chord from outside isn't replayed.
            let current = shortcut_in_area(area);
            if let (Some(last), Some(Some(key))) = (previous, current)
                && last != Some(key)
            {
                let _ = tx.try_send(Event::Shortcut(key));
            }
            previous = current;
        }
    }
}

fn local(area: DesktopRect, point: POINT) -> Option<Point> {
    let x = point.x.checked_sub(area.x)?;
    let y = point.y.checked_sub(area.y)?;
    (x >= 0 && y >= 0 && (x as u32) < area.w && (y as u32) < area.h).then_some((x, y))
}

fn pointer() -> Option<POINT> {
    let mut point = POINT::default();
    // SAFETY: the output is a local POINT. A failed read has no fallback position.
    unsafe { GetPhysicalCursorPos(&mut point) }.ok()?;
    Some(point)
}

pub(super) fn cursor(area: DesktopRect) -> Option<Point> {
    local(area, pointer()?)
}

/// None outside the focused selection, Some(None) inside with no shortcut.
fn shortcut_in_area(area: DesktopRect) -> Option<Option<Shortcut>> {
    let point = pointer()?;
    local(area, point)?;
    // Grif's click-through indicator covers the crop. Hit testing the topmost
    // window can return that overlay, so intersect with the foreground bounds.
    let mut bounds = RECT::default();
    // SAFETY: valid output RECT. Do not read titles, controls or text.
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.is_invalid()
            || GetWindowRect(foreground, &mut bounds).is_err()
            || !(bounds.left..bounds.right).contains(&point.x)
            || !(bounds.top..bounds.bottom).contains(&point.y)
        {
            return None;
        }
        // Only the high bit indicates a currently held key.
        Some(chord(|key| GetAsyncKeyState(i32::from(key.0)) < 0))
    }
}

fn chord(down: impl Fn(VIRTUAL_KEY) -> bool) -> Option<Shortcut> {
    if !down(VK_CONTROL) || [VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].into_iter().any(&down) {
        return None;
    }
    match (down(VK_C), down(VK_V), down(VK_Z)) {
        (true, false, false) => Some(Shortcut::Copy),
        (false, true, false) => Some(Shortcut::Paste),
        (false, false, true) => Some(Shortcut::Undo),
        _ => None,
    }
}

struct Mouse {
    area: DesktopRect,
    options: DemoOptions,
    tx: SyncSender<Event>,
}

thread_local! {
    static MOUSE: OnceCell<Mouse> = const { OnceCell::new() };
}

impl Mouse {
    fn event(&self, message: u32, data: &MSLLHOOKSTRUCT) -> Option<Event> {
        let at = local(self.area, data.pt)?;
        let delta = (data.mouseData >> 16) as i16;
        match message {
            WM_LBUTTONDOWN if self.options.clicks || self.options.zoom => {
                Some(Event::Click(at, Button::Left))
            }
            WM_RBUTTONDOWN if self.options.clicks || self.options.zoom => {
                Some(Event::Click(at, Button::Right))
            }
            WM_MOUSEWHEEL if self.options.scroll && delta != 0 => Some(Event::Scroll(
                at,
                if delta > 0 {
                    Direction::Up
                } else {
                    Direction::Down
                },
            )),
            WM_MOUSEHWHEEL if self.options.scroll && delta != 0 => Some(Event::Scroll(
                at,
                if delta > 0 {
                    Direction::Right
                } else {
                    Direction::Left
                },
            )),
            _ => None,
        }
    }
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let message = w.0 as u32;
    if code == HC_ACTION as i32
        && matches!(
            message,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL
        )
    {
        // SAFETY: for HC_ACTION Windows supplies a mouse struct valid during the callback.
        let data = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
        let _ = MOUSE.try_with(|slot| {
            if let Some(mouse) = slot.get()
                && let Some(event) = mouse.event(message, data)
            {
                let _ = mouse.tx.try_send(event);
            }
        });
    }
    // SAFETY: always forward the original input, including negative hook codes.
    unsafe { CallNextHookEx(None, code, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{MonitorGeometry, MonitorRect};

    #[test]
    fn plain_typing_never_queries_letters_and_extra_modifiers_do_not_match() {
        assert!(
            chord(|key| {
                assert_eq!(key, VK_CONTROL);
                false
            })
            .is_none()
        );
        for extra in [VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_V] {
            assert!(chord(|k| [VK_CONTROL, extra, VK_C].contains(&k)).is_none());
        }
        for (key, expected) in [
            (VK_C, Shortcut::Copy),
            (VK_V, Shortcut::Paste),
            (VK_Z, Shortcut::Undo),
        ] {
            assert!(chord(|k| [VK_CONTROL, key].contains(&k)) == Some(expected));
        }
    }

    #[test]
    fn physical_mouse_filter_uses_half_open_crop_and_signed_wheel_deltas() {
        let monitor = MonitorGeometry {
            origin: (-1920, -150),
            size: (1920, 1080),
            scale: 1.5,
        };
        let area = monitor.to_desktop(MonitorRect {
            x: 20,
            y: 35,
            w: 300,
            h: 150,
        });
        let mut mouse = Mouse {
            area,
            options: DemoOptions {
                scroll: true,
                ..Default::default()
            },
            tx: sync_channel(1).0,
        };
        let mut data = MSLLHOOKSTRUCT {
            pt: POINT { x: -1900, y: -115 },
            mouseData: (-120i32 as u32) << 16,
            ..Default::default()
        };
        assert!(mouse.event(WM_LBUTTONDOWN, &data).is_none());
        assert!(matches!(
            mouse.event(WM_MOUSEWHEEL, &data),
            Some(Event::Scroll((0, 0), Direction::Down))
        ));
        data.mouseData = 120 << 16;
        assert!(matches!(
            mouse.event(WM_MOUSEHWHEEL, &data),
            Some(Event::Scroll((0, 0), Direction::Right))
        ));
        mouse.options = DemoOptions {
            zoom: true,
            ..Default::default()
        };
        assert!(mouse.event(WM_MOUSEWHEEL, &data).is_none());
        data.pt = POINT { x: -1601, y: 34 };
        assert!(matches!(
            mouse.event(WM_RBUTTONDOWN, &data),
            Some(Event::Click((299, 149), Button::Right))
        ));
        for (x, y) in [(-1901, 0), (-1600, 0), (-1800, -116), (-1800, 35)] {
            data.pt = POINT { x, y };
            assert!(mouse.event(WM_LBUTTONDOWN, &data).is_none());
        }
    }
}
