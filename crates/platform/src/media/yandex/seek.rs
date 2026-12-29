//! Changing the XAML range moves the thumb. Yandex commits that value when
//! the focused slider receives a Right arrow press. Keep the masked window
//! fully clipped and confirm the result from the player's clock.
use super::{Inbox, Reader, Track, APP};
use crate::{keys, util, wins};
use smooth_core::media::{seek_progress, SeekProgress};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::IUIAutomationElement;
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
/// this on cancellation or timeout restores the old state without sending input.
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
            Some(Self { player, previous, expected: previous, mask })
        }
    }

    // Never unclip the frame. The player can take keyboard focus even
    // with an empty region. Re-read the strip after switching windows.
    fn activate(&mut self) -> Option<bool> {
        unsafe {
            if self.mask.as_ref().is_some_and(|m| !m.hidden()) || GetForegroundWindow() != self.expected {
                return None;
            }
            if self.expected == self.player {
                return Some(true);
            }
            RETURN_TO.store(util::id(self.previous), Relaxed);
            self.expected = self.player;
            let _ = SetForegroundWindow(self.player);
            Some(false)
        }
    }
}

impl Drop for Focus {
    fn drop(&mut self) {
        unsafe {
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
    // A missing clock is neither a failed seek nor permission to seek again.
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
        // Restoring keyboard focus can show the previous time before we
        // set the new value. Keep one guard across activation, the slider
        // checks and the return to Smooth, including early exits.
        let _tip = mask::SliderTip::arm(core);
        let mut focus = Focus::prepare(player, ready)?;
        let target = (position / track.duration).clamp(0.0, 1.0) * 100.0;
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
            if inbox.seek_replaced(track.key) || input_busy() {
                return None;
            }
            if !focus.activate()? {
                continue;
            }

            unsafe {
                if !slider.CurrentHasKeyboardFocus().ok()?.as_bool() {
                    slider.SetFocus().ok()?;
                    // Focus can change the page or the slider instance.
                    continue;
                }
                if !self.slider_focused(player, &slider) || inbox.seek_replaced(track.key) {
                    return None;
                }
                range.SetValue(target).ok()?;
                // The playback timer can update the slider between UIA calls.
                // Re-read the song and value before committing on the keyboard.
                let current = self.strip.read(core, &track.title, &track.artist)?;
                let (same, range) = current.slider?;
                if current.time?.1 != track.duration || !self.strip.ui.CompareElements(&slider, &same).ok()?.as_bool() {
                    return None;
                }
                if (range.CurrentValue().ok()? - target).abs() > 0.01 {
                    continue;
                }
                if !self.slider_focused(player, &slider) || inbox.seek_replaced(track.key) || !confirm(player) {
                    return None;
                }
            }
            // SetValue already changed the thumb. Give XAML time to dispatch
            // the key before minimising, then check the clock asynchronously.
            sleep(Duration::from_millis(60));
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

    fn slider_focused(&self, player: HWND, slider: &IUIAutomationElement) -> bool {
        unsafe { self.strip.ui.GetFocusedElement().and_then(|el| self.strip.ui.CompareElements(slider, &el)).is_ok_and(|same| same.as_bool()) && GetForegroundWindow() == player }
    }
}

fn last_input() -> Option<u32> {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
    unsafe { GetLastInputInfo(&mut info).as_bool().then_some(info.dwTime) }
}

fn input_busy() -> bool {
    conflicts_with_arrow(|key| unsafe { GetAsyncKeyState(key.0 as i32) } < 0)
}

fn conflicts_with_arrow(held: impl FnMut(VIRTUAL_KEY) -> bool) -> bool {
    [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_LEFT, VK_RIGHT, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].into_iter().any(held)
}

fn confirmation() -> [INPUT; 2] {
    [KEYEVENTF_EXTENDEDKEY, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP]
        .map(|flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_RIGHT, dwFlags: flags, dwExtraInfo: keys::OURS, ..Default::default() } } })
}

fn confirm(player: HWND) -> bool {
    let events = confirmation();
    unsafe {
        // SendInput follows the foreground window. Never send a shortcut
        // or interfere with a physical key or button that is still down.
        if input_busy() || GetForegroundWindow() != player {
            return false;
        }
        let count = SendInput(&events, size_of::<INPUT>() as i32);
        if count == 1 {
            SendInput(&events[1..], size_of::<INPUT>() as i32);
        }
        count == 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_only_presses_and_releases_the_right_arrow() {
        let [down, up] = confirmation().map(|event| {
            assert_eq!(event.r#type, INPUT_KEYBOARD);
            let key = unsafe { event.Anonymous.ki };
            assert_eq!(key.wVk, VK_RIGHT);
            assert_eq!(key.dwExtraInfo, keys::OURS);
            key.dwFlags
        });
        assert_eq!(down, KEYEVENTF_EXTENDEDKEY);
        assert_eq!(up, down | KEYEVENTF_KEYUP);
    }

    #[test]
    fn a_seek_cannot_turn_into_a_shortcut_or_interrupt_a_drag() {
        assert!(!conflicts_with_arrow(|_| false));
        for held in [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_LEFT, VK_RIGHT, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON] {
            assert!(conflicts_with_arrow(|key| key == held));
        }
    }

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
