//! The XAML slider accepts RangeValue.SetValue but only commits a pointer
//! gesture. Recheck the song and the actual hit target after restoring the
//! frame. The position we report comes from the player's clock.
use super::{Reader, Track, APP};
use crate::{util, wins};
use smooth_core::media::{seek_progress, SeekProgress};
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
        let origin = unsafe { GetForegroundWindow() };
        for attempt in 0..2 {
            let before = track.position;
            let started = track.at;
            if self.press_rail(core, player, track, position).is_none() {
                return;
            }
            // SendInput success only means Windows queued the gesture. Check
            // the elapsed-time label, not the thumb that optimistically moved.
            let until = Instant::now() + Duration::from_millis(if attempt == 0 { 900 } else { 1500 });
            let input = last_input();
            let mut missed = false;
            while Instant::now() < until {
                sleep(Duration::from_millis(120));
                let Some((pos, total)) = self.read(core, &track.title, &track.artist).and_then(|s| s.time) else { continue };
                if total != track.duration {
                    return;
                }
                (track.position, track.at) = (pos, Instant::now());
                let elapsed = if track.playing { started.elapsed().as_secs_f64() } else { 0.0 };
                match seek_progress(total, position, before, pos, elapsed) {
                    SeekProgress::Reached | SeekProgress::MovedElsewhere => return,
                    SeekProgress::Unchanged => missed = true,
                }
            }
            // Never replay over a newer user action or after a focus change.
            if !missed || input.is_none() || last_input() != input || unsafe { GetForegroundWindow() } != origin {
                return;
            }
        }
    }

    fn press_rail(&self, core: HWND, player: HWND, track: &Track, position: f64) -> Option<()> {
        let mut focus = Focus::borrow(player)?;
        let fraction = (position / track.duration).clamp(0.0, 1.0);
        let started = Instant::now();
        let deadline = started + Duration::from_millis(950);
        while Instant::now() < deadline {
            sleep(Duration::from_millis(25));
            let front = unsafe { GetForegroundWindow() };
            if front != player {
                if !front.is_invalid() && front != focus.previous {
                    return None;
                }
                continue;
            }
            if unsafe { GetAncestor(core, GA_ROOT) } != player {
                continue;
            }
            let Some(strip) = self.read(core, &track.title, &track.artist) else { continue };
            let Some(slider) = strip.slider else { continue };
            if strip.time.map(|(_, total)| total) != Some(track.duration) {
                return None;
            }
            unsafe {
                let r = slider.CurrentBoundingRectangle().ok()?;
                let (width, height) = (r.right - r.left, r.bottom - r.top);
                if width < 100 || height < 1 {
                    continue;
                }
                // Allow for half the thumb on either end of the XAML rail.
                let inset = (8 * windows::Win32::UI::HiDpi::GetDpiForWindow(core) / 96) as i32;
                let point = POINT { x: r.left + inset + ((width - 2 * inset) as f64 * fraction).round() as i32, y: r.top + height / 2 };
                if focus.mask.as_ref().is_some_and(|mask| !mask.expose(point)) {
                    return None;
                }
                focus.uncover(point);
                // Both the XAML rail and the user's mouse can still be moving
                // immediately after a tap. Let the input region settle first.
                let input = last_input();
                sleep(Duration::from_millis(35));
                if last_input() != input && started.elapsed() < Duration::from_millis(600) {
                    continue;
                }
                if slider.CurrentBoundingRectangle().ok() != Some(r) || WindowFromPoint(point) != core {
                    continue;
                }
                let Ok(hit) = self.ui.ElementFromPoint(point) else { continue };
                if !self.ui.CompareElements(&slider, &hit).is_ok_and(|same| same.as_bool()) {
                    continue;
                }
                if !click(core, player, point) {
                    return None;
                }
            }
            sleep(Duration::from_millis(160));
            return Some(());
        }
        None
    }
}

fn last_input() -> Option<u32> {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
    unsafe { GetLastInputInfo(&mut info).as_bool().then_some(info.dwTime) }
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
        let at = |p: POINT, flags| {
            let pixel = |n: i32, size: i32| (((n as f64 + 0.5) * 65536.0) / size as f64) as i32;
            mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | MOUSEEVENTF_MOVE_NOCOALESCE | flags, pixel(p.x - x, w), pixel(p.y - y, h))
        };
        // Anchor both button events to the target, even when the user has
        // already moved away from the card. Keep restoration in the same batch.
        let input = [at(point, MOUSE_EVENT_FLAGS(0)), at(point, MOUSEEVENTF_LEFTDOWN), at(point, MOUSEEVENTF_LEFTUP), at(old, MOUSE_EVENT_FLAGS(0))];
        GetForegroundWindow() == player && WindowFromPoint(point) == core && SendInput(&input, size_of::<INPUT>() as i32) == input.len() as u32
    }
}
