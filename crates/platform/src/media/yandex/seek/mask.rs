//! A minimised XAML slider has no input surface. Restore its frame with an
//! empty region, expose just the slider pixel, then put the window back before
//! removing the region. Never replace a custom region supplied by the player.
use crate::{util, wins};
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const OWNER: PCWSTR = w!("Smooth.Yandex.Seek");

// XAML creates a separate top-level time label on each press. Mask it at
// CREATE, before XAML gives it its first non-empty rectangle.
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

impl Mask {
    pub fn prepare(player: HWND, minimized: bool) -> Result<Option<Self>, ()> {
        let above = if minimized { None } else { covering(player) };
        if !minimized && above.is_none() {
            return Ok(None);
        }
        unsafe {
            if GetWindowRgnBox(player, &mut RECT::default()) != RGN_ERROR || !GetPropW(player, OWNER).is_invalid() {
                return Err(());
            }
            let transition = wins::TransitionGuard::acquire(util::id(player)).ok_or(())?;
            let owner = HANDLE(std::process::id() as usize as _);
            SetPropW(player, OWNER, Some(owner)).map_err(|_| ())?;
            let mask = Self { player, minimized, above, _transition: transition };
            if !clip(player, 0, 0, 0) || GetWindowRgnBox(player, &mut RECT::default()) != NULLREGION {
                return Err(());
            }
            Ok(Some(mask))
        }
    }

    pub fn expose(&self, point: POINT) -> bool {
        unsafe {
            let mut r = RECT::default();
            GetWindowRect(self.player, &mut r).is_ok() && clip(self.player, point.x - r.left, point.y - r.top, 1)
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
                    SetWindowRgn(h, None, true);
                    if frame {
                        wins::TransitionGuard::set(util::id(h), false);
                    }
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
    fn only_the_players_tip_is_masked_until_hide() {
        unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, msg, w, l) }
        }
        unsafe {
            // Hidden windows exercise the real owner, class and region checks.
            let instance = GetModuleHandleW(None).unwrap().into();
            let class = w!("Xaml_WindowedPopupClass");
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: class, ..Default::default() };
            assert_ne!(RegisterClassW(&wc), 0);
            let core = CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), None, WS_POPUP, 0, 0, 200, 80, None, None, None, None).unwrap();
            let make = |owner| CreateWindowExW(WS_EX_NOACTIVATE, class, None, WS_POPUP, 0, 0, 46, 30, owner, None, Some(instance), None).unwrap();
            let tip = make(Some(core));
            let other = make(None);
            let region = |h| GetWindowRgnBox(h, &mut RECT::default());
            seek_popup(tip, true);
            assert_eq!(region(tip), RGN_ERROR);
            let arm = SliderTip::arm(core);
            seek_popup(other, true);
            assert_eq!(region(other), RGN_ERROR);
            seek_popup(tip, true);
            drop(arm);
            assert_eq!(region(tip), NULLREGION);
            seek_popup(tip, false);
            seek_popup(tip, true);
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
