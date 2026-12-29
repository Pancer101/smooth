//! The XAML slider accepts RangeValue.SetValue but only commits a pointer
//! gesture. Find the slider in the background and request focus only if the
//! click is obstructed. The position we report comes from the player's clock.
use super::{Inbox, Reader, Track, APP};
use crate::{util, wins};
use smooth_core::media::{same_seek_point, seek_progress, SeekProgress};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

mod mask;
pub use mask::recover_player;
pub(crate) use mask::seek_popup;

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

/// Start attaching a minimised CoreWindow while the button is still down.
/// The region stays empty and Smooth keeps focus and pointer capture. Dropping
/// this on cancellation or timeout restores the old state without a click.
pub(super) struct Ready {
    key: u64,
    player: HWND,
    origin: HWND,
    mask: mask::Mask,
    until: Instant,
}

impl Ready {
    pub(super) fn start(core: HWND, key: u64) -> Option<Self> {
        let player = frame(core)?;
        unsafe {
            let origin = GetForegroundWindow();
            if !IsIconic(player).as_bool() || wins::pid(origin) != std::process::id() {
                return None;
            }
            let mask = mask::Mask::prepare(player, true).ok()??;
            Some(Self { key, player, origin, mask, until: Instant::now() + Duration::from_secs(1) })
        }
    }

    pub(super) fn current(&self, key: u64) -> bool {
        key == self.key && Instant::now() < self.until
    }
}

struct Focus {
    player: HWND,
    previous: HWND,
    expected: HWND,
    mask: Option<mask::Mask>,
    lowered: bool,
}

impl Focus {
    fn prepare(player: HWND, ready: Option<Ready>) -> Option<Self> {
        unsafe {
            let previous = GetForegroundWindow();
            if previous.is_invalid() {
                return None;
            }
            let minimized = IsIconic(player).as_bool();
            let mask = match ready {
                Some(r) if r.player == player && r.origin == previous => Some(r.mask),
                Some(_) => return None,
                None => mask::Mask::prepare(player, minimized).ok()?,
            };
            if IsIconic(player).as_bool() || mask.as_ref().is_some_and(|m| !m.hidden()) {
                return None;
            }
            Some(Self { player, previous, expected: previous, mask, lowered: false })
        }
    }

    // A real click can itself activate the frame. Only ask Windows to
    // activate it ahead of the click if the slider is still covered.
    fn ready_to_click(&mut self, core: HWND, point: POINT) -> Option<bool> {
        unsafe {
            if GetForegroundWindow() != self.expected || self.mask.as_ref().is_some_and(|mask| !mask.expose(point)) {
                return None;
            }
            self.uncover(point);
            if WindowFromPoint(point) == core {
                return Some(true);
            }
            if self.expected != self.player {
                // Keep the frame fully clipped during activation. Recheck
                // the song and slider on the next pass before any input.
                if let Some(mask) = &self.mask {
                    mask.hide().ok()?;
                }
                if GetForegroundWindow() != self.previous {
                    return None;
                }
                RETURN_TO.store(util::id(self.previous), Relaxed);
                self.expected = self.player;
                let _ = SetForegroundWindow(self.player);
            }
            Some(false)
        }
    }

    // Smooth draws and receives input in separate windows. When Home covers
    // the rail, briefly move only our own input window behind the player.
    fn uncover(&mut self, point: POINT) {
        unsafe {
            if WindowFromPoint(point) == self.previous && wins::pid(self.previous) == std::process::id() && wins::is_topmost(util::id(self.previous)) {
                self.lowered |= self.reorder(HWND_BOTTOM);
            }
            // A transparent overlay can follow the player to the front. Raise
            // only the masked frame within its normal z-order band. The hit
            // must still resolve to the actual slider before sending input.
            let above = WindowFromPoint(point);
            if self.mask.is_some() && !above.is_invalid() && GetAncestor(above, GA_ROOT) != self.player {
                let style = WINDOW_EX_STYLE(GetWindowLongW(above, GWL_EXSTYLE) as u32);
                if style.contains(WS_EX_LAYERED | WS_EX_TRANSPARENT) && !style.contains(WS_EX_TOPMOST) {
                    let _ = SetWindowPos(self.player, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                }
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
            if returning_to(util::id(self.previous)) && GetForegroundWindow() == self.player && self.previous != self.player {
                let _ = SetForegroundWindow(self.previous);
            }
            drop(self.mask.take());
        }
        RETURN_TO.store(0, Relaxed);
    }
}

/// Clock checks run on the next media updates. A new command can replace this
/// request immediately instead of waiting for the old clock to time out.
pub(super) struct Pending {
    key: u64,
    duration: f64,
    before: f64,
    started: Instant,
    target: f64,
    until: Instant,
    can_retry: bool,
    origin: HWND,
    input: Option<u32>,
}

impl Pending {
    // The CoreWindow can detach between two samples as the frame minimises.
    // A missing clock is neither a failed seek nor permission to click again.
    pub(super) fn awaiting_sample(&self, key: u64, now: Instant) -> bool {
        self.key == key && now < self.until
    }

    fn waiting_for_clock(&mut self, position: f64, elapsed: f64, now: Instant) -> bool {
        let progress = seek_progress(self.duration, self.target, self.before, position, elapsed);
        // After consecutive clicks the clock may still report the first
        // target. Keep the latest preview, but never retry over a move.
        self.can_retry &= progress == SeekProgress::Unchanged;
        progress != SeekProgress::Reached && now < self.until
    }

    pub(super) fn check(mut self, reader: &Reader, core: HWND, track: &Track, inbox: &mut Inbox) -> Option<Self> {
        if track.key != self.key || track.duration != self.duration {
            return None;
        }
        let elapsed = if track.playing { self.started.elapsed().as_secs_f64() } else { 0.0 };
        if self.waiting_for_clock(track.position, elapsed, Instant::now()) {
            return Some(self);
        }
        if !self.can_retry || self.input.is_none() || last_input() != self.input || unsafe { GetForegroundWindow() } != self.origin || inbox.seek_replaced(track.key) {
            return None;
        }
        reader.seek(core, track, self.target, true, None, inbox)
    }
}

impl Reader {
    pub(super) fn seek(&self, core: HWND, track: &Track, position: f64, retry: bool, ready: Option<Ready>, inbox: &mut Inbox) -> Option<Pending> {
        let player = frame(core)?;
        let mut focus = Focus::prepare(player, ready)?;
        let fraction = (position / track.duration).clamp(0.0, 1.0);
        let started = Instant::now();
        let deadline = started + Duration::from_millis(950);
        let mut first = true;
        while Instant::now() < deadline && !inbox.seek_replaced(track.key) {
            if !first {
                sleep(Duration::from_millis(8));
            }
            first = false;
            let front = unsafe { GetForegroundWindow() };
            if front != focus.expected {
                if !front.is_invalid() && front != focus.previous {
                    return None;
                }
                continue;
            }
            if unsafe { GetAncestor(core, GA_ROOT) } != player {
                continue;
            }
            let Some(strip) = self.strip.read(core, &track.title, &track.artist) else { continue };
            let Some((slider, range)) = strip.slider else { continue };
            if strip.time.map(|(_, total)| total) != Some(track.duration) {
                return None;
            }
            let _tip;
            unsafe {
                let r = slider.CurrentBoundingRectangle().ok()?;
                let (width, height) = (r.right - r.left, r.bottom - r.top);
                if width < 100 || height < 1 {
                    continue;
                }
                // Allow for half the thumb on either end of the XAML rail.
                let inset = (8 * windows::Win32::UI::HiDpi::GetDpiForWindow(core) / 96) as i32;
                let point = POINT { x: r.left + inset + ((width - 2 * inset) as f64 * fraction).round() as i32, y: r.top + height / 2 };
                if inbox.seek_replaced(track.key) || !focus.ready_to_click(core, point)? {
                    continue;
                }
                let Ok(hit) = self.strip.ui.ElementFromPoint(point) else { continue };
                if !self.strip.ui.CompareElements(&slider, &hit).is_ok_and(|same| same.as_bool()) {
                    continue;
                }
                // The rail grows on hover. Its height can change without
                // changing either the hit target or the requested percentage.
                let now = slider.CurrentBoundingRectangle().ok()?;
                if !same_seek_point((r.left, r.right), (now.left, now.right), point.y, now.top, now.bottom) {
                    continue;
                }
                // The time label belongs to a separate XAML popup. Keep the
                // guard armed until the player has returned focus.
                _tip = mask::SliderTip::arm(core);
                RETURN_TO.store(util::id(focus.previous), Relaxed);
                if inbox.seek_replaced(track.key) || !click(core, focus.expected, point) {
                    return None;
                }
                // SendInput only queues the gesture. Minimising before XAML
                // consumes it can lose even the first click. As soon as the
                // thumb responds, return focus and check the clock separately.
                let release = Instant::now() + Duration::from_millis(160);
                while Instant::now() < release {
                    sleep(Duration::from_millis(8));
                    if range.CurrentValue().is_ok_and(|v| (v - fraction * 100.0).abs() <= 1.0) {
                        break;
                    }
                }
            }
            let origin = focus.previous;
            drop(focus);
            return Some(Pending {
                key: track.key,
                duration: track.duration,
                before: track.position,
                started: track.at,
                target: position,
                until: Instant::now() + Duration::from_millis(if retry { 1500 } else { 1100 }),
                can_retry: !retry,
                origin,
                input: last_input(),
            });
        }
        None
    }
}

fn last_input() -> Option<u32> {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
    unsafe { GetLastInputInfo(&mut info).as_bool().then_some(info.dwTime) }
}

fn click(core: HWND, expected: HWND, point: POINT) -> bool {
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
        GetForegroundWindow() == expected && WindowFromPoint(point) == core && SendInput(&input, size_of::<INPUT>() as i32) == input.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(now: Instant) -> Pending {
        Pending { key: 1, duration: 172., before: 45., started: now, target: 50., until: now + Duration::from_millis(1100), can_retry: true, origin: HWND::default(), input: Some(1) }
    }

    #[test]
    fn a_missing_clock_only_holds_the_current_tracks_preview_until_the_deadline() {
        let now = Instant::now();
        let seek = pending(now);
        assert!(seek.awaiting_sample(1, now + Duration::from_millis(120)));
        assert!(!seek.awaiting_sample(2, now));
        assert!(!seek.awaiting_sample(1, seek.until));
    }

    #[test]
    fn late_clock_from_the_first_click_does_not_replace_the_second_preview() {
        let now = Instant::now();
        let mut seek = pending(now);
        assert!(seek.waiting_for_clock(45., 0.2, now + Duration::from_millis(200)));
        assert!(seek.waiting_for_clock(34., 0.5, now + Duration::from_millis(500)));
        assert!(!seek.can_retry);
        assert!(!seek.waiting_for_clock(50., 0.95, now + Duration::from_millis(950)));
        assert!(!seek.can_retry);
    }

    #[test]
    fn only_a_missed_click_can_retry_after_the_deadline() {
        let now = Instant::now();
        let mut seek = pending(now);
        assert!(!seek.waiting_for_clock(50., 0.2, now + Duration::from_millis(200)));
        assert!(!seek.can_retry);
        for (position, retry) in [(46., true), (34., false), (50., false)] {
            let mut seek = pending(now);
            assert!(!seek.waiting_for_clock(position, 1.1, seek.until));
            assert_eq!(seek.can_retry, retry);
        }
    }
}
