//! A minimised XAML slider has no input surface. Restore its frame with an
//! empty region, expose just the slider pixel, then put the window back before
//! removing the region. Never replace a custom region supplied by the player.
use crate::{util, wins};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const OWNER: PCWSTR = w!("Smooth.Yandex.Seek");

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
        let mut previous = None;
        while let Ok(h) = FindWindowExW(None, previous, w!("ApplicationFrameWindow"), None) {
            previous = Some(h);
            if pid != 0 && GetPropW(h, OWNER).0 as usize == pid as usize {
                SetWindowRgn(h, None, true);
                wins::TransitionGuard::set(util::id(h), false);
                let _ = RemovePropW(h, OWNER);
            }
        }
    }
}
