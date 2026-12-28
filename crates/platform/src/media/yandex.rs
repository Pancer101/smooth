//! The Store player publishes transport buttons but no Windows timeline.
//! Its playback strip is a direct child of the app's CoreWindow. Keep out of
//! the page below it, where every row in a playlist may have its own heart.
use super::{Cmd, Track};
use crate::wins;
use smooth_core::media::seconds;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;

pub(super) const APP: &str = "A025C540.Yandex.Music_vfvw9svesycw6!App";

fn window() -> Option<HWND> {
    // Depending on the Windows version, a Store window may live inside a frame.
    for framed in [false, true] {
        let mut previous = None;
        let class = if framed { w!("ApplicationFrameWindow") } else { w!("Windows.UI.Core.CoreWindow") };
        while let Ok(h) = unsafe { FindWindowExW(None, previous, class, None) } {
            previous = Some(h);
            let core = if framed {
                let Ok(child) = (unsafe { FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None) }) else { continue };
                child
            } else {
                h
            };
            if wins::process_aumid(wins::pid(core)).is_some_and(|s| s.eq_ignore_ascii_case(APP)) {
                return Some(core);
            }
        }
    }
    None
}

pub(super) struct Reader(IUIAutomation2);

#[derive(Default)]
struct Controls {
    time: Option<(f64, f64)>,
    slider: Option<IUIAutomationRangeValuePattern>,
    // The Store app exposes Invoke, not Toggle. It doesn't report the saved state.
    like: Option<IUIAutomationInvokePattern>,
}

impl Reader {
    pub fn new() -> Option<Self> {
        unsafe {
            let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            ui.SetConnectionTimeout(400).ok()?;
            ui.SetTransactionTimeout(500).ok()?;
            Some(Self(ui))
        }
    }

    pub fn update(&self, track: &mut Track, cmd: Cmd) {
        let Some(controls) = self.read(&track.title, &track.artist) else { return };
        track.can_like = controls.like.is_some();
        if matches!(cmd, Cmd::Like(k) if k == track.key) {
            if let Some(like) = controls.like {
                let _ = unsafe { like.Invoke() };
            }
        }
        // Prefer Windows whenever the player supports native seeking.
        if track.can_seek {
            return;
        }
        let Some((pos, total)) = controls.time else { return };
        (track.position, track.duration, track.at) = (pos, total, Instant::now());
        track.can_seek = controls.slider.is_some();
        if let (Cmd::Seek(key, position), Some(slider)) = (cmd, controls.slider) {
            if key == track.key && unsafe { slider.SetValue((position / total).clamp(0.0, 1.0) * 100.0) }.is_ok() {
                track.position = position;
            }
        }
    }

    fn read(&self, title: &str, artist: &str) -> Option<Controls> {
        let ui = &self.0;
        let mut out = Controls::default();
        let (mut elapsed, mut duration) = (None, None);
        let (mut track, mut performer) = (String::new(), String::new());
        unsafe {
            let root = ui.ElementFromHandle(window()?).ok()?;
            let cache = ui.CreateCacheRequest().ok()?;
            for property in [UIA_AutomationIdPropertyId, UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_IsEnabledPropertyId] {
                cache.AddProperty(property).ok()?;
            }
            let items = root.FindAllBuildCache(TreeScope_Children, &ui.CreateTrueCondition().ok()?, &cache).ok()?;
            for i in 0..items.Length().ok()? {
                let item = items.GetElement(i).ok()?;
                let id = item.CachedAutomationId().ok()?.to_string();
                let name = item.CachedName().ok()?.to_string();
                match id.as_str() {
                    "TitleButton" => track = name,
                    "ArtistButton" => performer = name,
                    "Time" => elapsed = seconds(&name),
                    "" if item.CachedControlType().ok()? == UIA_TextControlTypeId => {
                        if let Some(total) = seconds(&name) {
                            duration = Some(total);
                        }
                    }
                    "Slider" if item.CachedIsEnabled().ok()?.as_bool() => {
                        if let Ok(range) = item.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) {
                            if range.CurrentMinimum().ok() == Some(0.0) && range.CurrentMaximum().ok() == Some(100.0) && range.CurrentIsReadOnly().is_ok_and(|r| !r.as_bool()) {
                                out.slider = Some(range);
                            }
                        }
                    }
                    "LikeButton" if item.CachedIsEnabled().ok()?.as_bool() => out.like = item.GetCurrentPatternAs(UIA_InvokePatternId).ok(),
                    _ => {}
                }
            }
        }
        // A track change can arrive here before it reaches the media session.
        if track.is_empty() || track.trim() != title.trim() || !artist.is_empty() && performer.trim() != artist.trim() {
            return None;
        }
        out.time = elapsed.zip(duration).filter(|(pos, end)| *end > 0.0 && pos <= end);
        Some(out)
    }
}
