//! The XAML slider accepts RangeValue.SetValue but only commits a pointer
//! gesture. Recheck the song and the actual hit target after restoring the
//! frame. The position we report comes from the player's clock.
use super::{Reader, Track, APP};
use crate::{util, wins};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

mod mask;
pub use mask::recover_player;

// Only the media worker borrows focus, for one explicit seek at a time.
static RETURN_TO: AtomicIsize = AtomicIsize::new(0);

pub fn returning_to(window: isize) -> bool {
    window != 0 && RETURN_TO.load(Relaxed) == window
}

fn frame(core: HWND) -> Option<HWND> {
    // When minimised, the CoreWindow is detached from its ApplicationFrameWindow.
    unsafe {
        let parent = GetAncestor(core, GA_ROOT);
        if parent != core && !parent.is_invalid() {
            return Some(parent);
        }
        let mut previous = None;
        while let Ok(h) = FindWindowExW(None, previous, w!("ApplicationFrameWindow"), None) {
            if wins::window_aumid(h).is_some_and(|id| id.eq_ignore_ascii_case(APP)) {
                return Some(h);
            }
            previous = Some(h);
        }
        Some(core)
    }
}

struct Focus {
    player: HWND,
    previous: HWND,
    mask: Option<mask::Mask>,
    lowered: bool,
}

impl Focus {
    fn borrow(player: HWND) -> Option<Self> {
        unsafe {
            let previous = GetForegroundWindow();
            if previous.is_invalid() {
                return None;
            }
            let minimized = IsIconic(player).as_bool();
            let mask = mask::Mask::prepare(player, minimized).ok()?;
            RETURN_TO.store(util::id(previous), Relaxed);
            if minimized {
                let _ = ShowWindow(player, SW_RESTORE);
            }
            if previous != player && GetForegroundWindow() == previous {
                let _ = SetForegroundWindow(player);
            }
            Some(Self { player, previous, mask, lowered: false })
        }
    }

    // Smooth draws and receives input in separate windows. When Home covers
    // the rail, briefly move only our own input window behind the player.
    fn uncover(&mut self, point: POINT) {
        unsafe {
            if WindowFromPoint(point) == self.previous && wins::pid(self.previous) == std::process::id() && wins::is_topmost(util::id(self.previous)) {
                self.lowered |= self.reorder(HWND_BOTTOM);
            }
        }
    }

    fn reorder(&self, after: HWND) -> bool {
        unsafe { SetWindowPos(self.previous, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER).is_ok() }
    }
}

impl Drop for Focus {
    fn drop(&mut self) {
        unsafe {
            if self.lowered && wins::pid(self.previous) == std::process::id() {
                self.reorder(HWND_TOPMOST);
            }
            // Don't take the keyboard back from a third app the user switched to.
            if GetForegroundWindow() == self.player && self.previous != self.player {
                let _ = SetForegroundWindow(self.previous);
            }
            drop(self.mask.take());
        }
        RETURN_TO.store(0, Relaxed);
    }
}

impl Reader {
    pub(super) fn seek(&self, core: HWND, track: &mut Track, position: f64) {
        let Some(player) = frame(core) else { return };
        let Some(mut focus) = Focus::borrow(player) else { return };
        let fraction = (position / track.duration).clamp(0.0, 1.0);
        let deadline = Instant::now() + Duration::from_millis(850);
        while Instant::now() < deadline {
            sleep(Duration::from_millis(25));
            let front = unsafe { GetForegroundWindow() };
            if front != player {
                if front != focus.previous {
                    return;
                }
                continue;
            }
            if unsafe { GetAncestor(core, GA_ROOT) } != player {
                continue;
            }
            let Some(strip) = self.read(core, &track.title, &track.artist) else { return };
            let Some(slider) = strip.slider else { return };
            if strip.time.map(|(_, total)| total) != Some(track.duration) {
                return;
            }
            unsafe {
                let Ok(r) = slider.CurrentBoundingRectangle() else { return };
                let (width, height) = (r.right - r.left, r.bottom - r.top);
                if width < 100 || height < 1 {
                    continue;
                }
                // Allow for half the thumb on either end of the XAML rail.
                let inset = (8 * windows::Win32::UI::HiDpi::GetDpiForWindow(core) / 96) as i32;
                let point = POINT { x: r.left + inset + ((width - 2 * inset) as f64 * fraction).round() as i32, y: r.top + height / 2 };
                if focus.mask.as_ref().is_some_and(|mask| !mask.expose(point)) {
                    return;
                }
                focus.uncover(point);
                if WindowFromPoint(point) != core {
                    continue;
                }
                let Ok(hit) = self.ui.ElementFromPoint(point) else { return };
                if !self.ui.CompareElements(&slider, &hit).is_ok_and(|same| same.as_bool()) {
                    continue;
                }
                if !click(core, player, point) {
                    return;
                }
            }
            sleep(Duration::from_millis(100));
            drop(focus);
            // The thumb moves before the player has actually sought. Wait for
            // its clock, allowing for the one-percent steps of the XAML rail.
            let until = Instant::now() + Duration::from_millis(1500);
            while Instant::now() < until {
                sleep(Duration::from_millis(150));
                let Some((pos, total)) = self.read(core, &track.title, &track.artist).and_then(|s| s.time) else { continue };
                (track.position, track.duration, track.at) = (pos, total, Instant::now());
                if (pos - position).abs() <= total * 0.01 + 2.0 {
                    break;
                }
            }
            return;
        }
    }
}

fn click(core: HWND, player: HWND, point: POINT) -> bool {
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let mut old = POINT::default();
        if w <= 0 || h <= 0 || GetCursorPos(&mut old).is_err() || [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0) {
            return false;
        }
        let mouse = |flags, dx, dy| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, dx, dy, ..Default::default() } } };
        let at = |p: POINT| {
            let pixel = |n: i32, size: i32| (((n as f64 + 0.5) * 65536.0) / size as f64) as i32;
            mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, pixel(p.x - x, w), pixel(p.y - y, h))
        };
        // Submit one uninterrupted sequence and leave the cursor where it was.
        let input = [at(point), mouse(MOUSEEVENTF_LEFTDOWN, 0, 0), mouse(MOUSEEVENTF_LEFTUP, 0, 0), at(old)];
        GetForegroundWindow() == player && WindowFromPoint(point) == core && SendInput(&input, size_of::<INPUT>() as i32) == input.len() as u32
    }
}
