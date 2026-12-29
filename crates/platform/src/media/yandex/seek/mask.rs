//! A minimised XAML slider needs an attached frame for keyboard input.
//! Keep the region empty until the window is back in place. Never replace
//! a custom region supplied by the player.
use crate::{util, wins};
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const OWNER: PCWSTR = w!("Smooth.Yandex.Seek");
const FRAME: PCWSTR = w!("Smooth.Yandex.Seek.Frame");

// XAML creates a separate top-level time label when the slider gains focus.
// Catch it at CREATE, before it gets its first non-empty rectangle.
static SLIDER_CORE: AtomicIsize = AtomicIsize::new(0);
thread_local! {
    static CLIPPED: Cell<Option<HWND>> = const { Cell::new(None) };
}

pub(super) struct SliderTip;

impl SliderTip {
    pub(super) fn arm(core: HWND) -> Self {
        SLIDER_CORE.store(util::id(core), Relaxed);
        Self
    }
}

impl Drop for SliderTip {
    fn drop(&mut self) {
        SLIDER_CORE.store(0, Relaxed);
    }
}

/// The window watcher owns the popup mask. A late HIDE can arrive after
/// the media worker has already returned focus to Smooth.
pub(crate) fn seek_popup(popup: HWND, shown: bool) {
    unsafe {
        if !shown {
            if CLIPPED.get() != Some(popup) {
                return;
            }
            CLIPPED.set(None);
            if GetPropW(popup, OWNER).0 as usize == std::process::id() as usize && SetWindowRgn(popup, None, false) != 0 {
                let _ = RemovePropW(popup, OWNER);
            }
            return;
        }
        // CREATE can arrive before XAML shows the popup. Repeat the hide
        // on SHOW only for the exact window we already claimed.
        if CLIPPED.get() == Some(popup) && GetPropW(popup, OWNER).0 as usize == std::process::id() as usize {
            let _ = ShowWindowAsync(popup, SW_HIDE);
            return;
        }
        let core = util::hwnd(SLIDER_CORE.load(Relaxed));
        if core.is_invalid() || GetWindow(popup, GW_OWNER).ok() != Some(GetAncestor(core, GA_ROOT)) {
            return;
        }
        let thread = GetWindowThreadProcessId(core, None);
        if thread == 0 || thread != GetWindowThreadProcessId(popup, None) || wins::class(popup) != "Xaml_WindowedPopupClass" {
            return;
        }
        if !WINDOW_EX_STYLE(GetWindowLongW(popup, GWL_EXSTYLE) as u32).contains(WS_EX_NOACTIVATE) {
            return;
        }
        let mut r = RECT::default();
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(core);
        if GetWindowRect(popup, &mut r).is_err() || !tip_size(r.right - r.left, r.bottom - r.top, dpi) {
            return;
        }
        if GetWindowRgnBox(popup, &mut r) != RGN_ERROR || !GetPropW(popup, OWNER).is_invalid() {
            return;
        }
        let owner = HANDLE(std::process::id() as usize as _);
        // Claim only one label per gesture. CREATE and SHOW can both arrive
        // for it, and other menus may open while the player gives up focus.
        if SLIDER_CORE.compare_exchange(util::id(core), 0, Relaxed, Relaxed).is_ok() && SetPropW(popup, OWNER, Some(owner)).is_ok() {
            CLIPPED.set(Some(popup));
            // An empty region clips the digits but XAML can still paint
            // the backdrop. Queue the hide before SetWindowRgn can block
            // on the player's UI thread. Keep clipping until HIDE.
            let _ = ShowWindowAsync(popup, SW_HIDE);
            if !clip(popup, 0, 0, 0) {
                CLIPPED.set(None);
                let _ = RemovePropW(popup, OWNER);
            }
        }
    }
}

fn tip_size(width: i32, height: i32, dpi: u32) -> bool {
    dpi != 0 && (0..=128 * dpi as i32 / 96).contains(&width) && (0..=48 * dpi as i32 / 96).contains(&height)
}

pub(super) struct Mask {
    player: HWND,
    minimized: bool,
    above: Option<HWND>,
    _transition: wins::TransitionGuard,
}

// A player already in view should stay there. For a background window, save
// the closest overlapping application so it can go back underneath it.
fn covering(player: HWND) -> Option<HWND> {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(player, &mut r).ok()?;
        let mut window = player;
        while let Ok(h) = GetWindow(window, GW_HWNDPREV) {
            window = h;
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || wins::is_topmost(util::id(h)) || wins::cloaked(h) {
                continue;
            }
            let mut other = RECT::default();
            if GetWindowRect(h, &mut other).is_ok() && IntersectRect(&mut RECT::default(), &r, &other).as_bool() {
                return Some(h);
            }
        }
        None
    }
}

fn clip(player: HWND, x: i32, y: i32, size: i32) -> bool {
    unsafe {
        let region = CreateRectRgn(x, y, x + size, y + size);
        if region.is_invalid() {
            return false;
        }
        if SetWindowRgn(player, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
            return false;
        }
        true // Windows owns the region.
    }
}

// DWM can draw the shadow of the full active window even when its client
// region is empty. Changing the non-client policy can rebuild that region,
// so suppress the frame before clipping and restore it only after hiding.
fn frame_enabled(player: HWND) -> Result<bool, ()> {
    let mut value = BOOL::default();
    unsafe { DwmGetWindowAttribute(player, DWMWA_NCRENDERING_ENABLED, &mut value as *mut _ as _, size_of::<BOOL>() as u32) }.map_err(|_| ())?;
    Ok(value.as_bool())
}

fn set_frame(player: HWND, policy: DWMNCRENDERINGPOLICY) -> Result<(), ()> {
    unsafe { DwmSetWindowAttribute(player, DWMWA_NCRENDERING_POLICY, &policy as *const _ as _, size_of::<DWMNCRENDERINGPOLICY>() as u32) }.map_err(|_| ())
}

fn restore_frame(player: HWND, pid: u32) {
    unsafe {
        if GetPropW(player, FRAME).0 as usize != pid as usize {
            return;
        }
        // Windows exposes the effective setting, not the original policy.
        // Prefer normal style-based rendering if it restores that setting.
        if set_frame(player, DWMNCRP_USEWINDOWSTYLE).is_err() || frame_enabled(player) != Ok(true) {
            let _ = set_frame(player, DWMNCRP_ENABLED);
        }
        let _ = RemovePropW(player, FRAME);
    }
}

impl Mask {
    pub fn prepare(player: HWND, minimized: bool) -> Result<Option<Self>, ()> {
        let above = if minimized { None } else { covering(player) };
        if !minimized && above.is_none() {
            return Ok(None);
        }
        Self::apply(player, minimized, above).map(Some)
    }

    fn apply(player: HWND, minimized: bool, above: Option<HWND>) -> Result<Self, ()> {
        unsafe {
            if GetWindowRgnBox(player, &mut RECT::default()) != RGN_ERROR || !GetPropW(player, OWNER).is_invalid() || !GetPropW(player, FRAME).is_invalid() {
                return Err(());
            }
            let transition = wins::TransitionGuard::acquire(util::id(player)).ok_or(())?;
            let owner = HANDLE(std::process::id() as usize as _);
            SetPropW(player, OWNER, Some(owner)).map_err(|_| ())?;
            let mask = Self { player, minimized, above, _transition: transition };
            if frame_enabled(player)? {
                SetPropW(player, FRAME, Some(owner)).map_err(|_| ())?;
                set_frame(player, DWMNCRP_DISABLED)?;
                // The frame host can still post its rounded region after
                // the policy call returns. Let that update land first.
                DwmFlush().map_err(|_| ())?;
                if frame_enabled(player)? {
                    return Err(());
                }
            }
            mask.hide()?;
            if minimized {
                // The frame host replaces the region when resizing back from
                // its iconic bounds. Reapply it before activating the frame.
                let _ = ShowWindow(player, SW_SHOWNOACTIVATE);
                mask.hide()?;
            }
            Ok(mask)
        }
    }

    // A prepared window may have been resized again while the user dragged.
    pub fn hidden(&self) -> bool {
        unsafe { GetWindowRgnBox(self.player, &mut RECT::default()) == NULLREGION && frame_enabled(self.player) == Ok(false) }
    }

    fn hide(&self) -> Result<(), ()> {
        unsafe {
            if !clip(self.player, 0, 0, 0) {
                return Err(());
            }
            DwmFlush().map_err(|_| ())?;
            self.hidden().then_some(()).ok_or(())
        }
    }
}

impl Drop for Mask {
    fn drop(&mut self) {
        unsafe {
            if GetPropW(self.player, OWNER).0 as usize != std::process::id() as usize {
                return;
            }
            if self.minimized {
                let _ = ShowWindow(self.player, SW_SHOWMINNOACTIVE);
            } else if let Some(h) = self.above {
                let _ = SetWindowPos(self.player, Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            }
            let _ = DwmFlush();
            restore_frame(self.player, std::process::id());
            if SetWindowRgn(self.player, None, true) != 0 {
                let _ = RemovePropW(self.player, OWNER);
            }
        }
    }
}

/// Called by Smooth's watcher only after the owner has exited.
pub fn recover_player(pid: u32) {
    unsafe {
        for (class, frame) in [(w!("ApplicationFrameWindow"), true), (w!("Xaml_WindowedPopupClass"), false)] {
            let mut previous = None;
            while let Ok(h) = FindWindowExW(None, previous, class, None) {
                previous = Some(h);
                if pid != 0 && GetPropW(h, OWNER).0 as usize == pid as usize {
                    if frame {
                        restore_frame(h, pid);
                        wins::TransitionGuard::set(util::id(h), false);
                    }
                    SetWindowRgn(h, None, true);
                    let _ = RemovePropW(h, OWNER);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;

    #[test]
    fn a_masked_frame_has_no_shadow_and_restores_its_rendering() {
        unsafe {
            // Exercise the same policy and region changes without showing a window.
            let h = CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), None, WS_OVERLAPPEDWINDOW, 0, 0, 320, 200, None, None, None, None).unwrap();
            for expected in [true, false] {
                set_frame(h, if expected { DWMNCRP_ENABLED } else { DWMNCRP_DISABLED }).unwrap();
                DwmFlush().unwrap();
                SetWindowRgn(h, None, false);
                assert_eq!(frame_enabled(h), Ok(expected));
                let mask = Mask::apply(h, false, None).unwrap();
                assert!(mask.hidden());
                assert!(clip(h, 0, 0, 160));
                assert!(!mask.hidden());
                mask.hide().unwrap();
                assert!(mask.hidden());
                drop(mask);
                assert_eq!(frame_enabled(h), Ok(expected));
                assert!(GetPropW(h, FRAME).is_invalid());
                assert!(GetPropW(h, OWNER).is_invalid());
            }
            DestroyWindow(h).unwrap();
        }
    }

    #[test]
    fn only_the_players_tip_is_masked_until_hide() {
        unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, msg, w, l) }
        }
        unsafe {
            // Keep the popup off screen while exercising real visibility changes.
            let instance = GetModuleHandleW(None).unwrap().into();
            let class = w!("Xaml_WindowedPopupClass");
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: class, ..Default::default() };
            assert_ne!(RegisterClassW(&wc), 0);
            let core = CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), None, WS_POPUP, 0, 0, 200, 80, None, None, None, None).unwrap();
            let make = |owner| CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class, None, WS_POPUP, -32000, -32000, 46, 30, owner, None, Some(instance), None).unwrap();
            let tip = make(Some(core));
            let other = make(None);
            let region = |h| GetWindowRgnBox(h, &mut RECT::default());
            seek_popup(tip, true);
            assert_eq!(region(tip), RGN_ERROR);
            let arm = SliderTip::arm(core);
            seek_popup(other, true);
            assert_eq!(region(other), RGN_ERROR);
            seek_popup(tip, true);
            // XAML can show the window after the CREATE notification.
            let _ = ShowWindow(tip, SW_SHOWNOACTIVATE);
            assert!(IsWindowVisible(tip).as_bool());
            seek_popup(tip, true);
            // The test owns the popup, so it must run the UI message loop
            // that normally processes ShowWindowAsync in the player.
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
            let mut msg = MSG::default();
            while IsWindowVisible(tip).as_bool() && std::time::Instant::now() < deadline {
                if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            assert!(!IsWindowVisible(tip).as_bool());
            drop(arm);
            assert_eq!(region(tip), NULLREGION);
            seek_popup(tip, false);
            let _ = ShowWindow(tip, SW_SHOWNOACTIVATE);
            seek_popup(tip, true);
            assert!(IsWindowVisible(tip).as_bool());
            assert_eq!(region(tip), RGN_ERROR);
            assert!(GetPropW(tip, OWNER).is_invalid());
            DestroyWindow(other).unwrap();
            DestroyWindow(core).unwrap();
            UnregisterClassW(class, Some(instance)).unwrap();
        }
    }

    #[test]
    fn slider_tip_starts_empty_and_scales_with_the_player() {
        assert!(tip_size(0, 0, 96));
        assert!(tip_size(46, 30, 96));
        assert!(tip_size(92, 60, 192));
        assert!(!tip_size(320, 30, 96));
        assert!(!tip_size(46, 120, 96));
        assert!(!tip_size(0, 0, 0));
    }
}
