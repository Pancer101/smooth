//! The Store player publishes transport buttons but no Windows timeline.
//! Its playback strip is a direct child of the app's CoreWindow. Keep out of
//! the page below it, where every row in a playlist may have its own heart.
use super::{Cmd, Track};
use crate::{sqlite::Db, wins};
use smooth_core::media::{saved, seconds, Likes};
use std::path::PathBuf;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;

mod seek;
pub(crate) use seek::seek_popup;
pub use seek::{recover_player, returning_to};

pub(super) const APP: &str = "A025C540.Yandex.Music_vfvw9svesycw6!App";

// LikeButton only exposes Invoke. Read the player's local Favorites playlist
// without opening the account settings, holding a connection or writing to it.
fn library() -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let dir = local.join("Packages").join(APP.strip_suffix("!App")?).join("LocalState");
    let mut files = std::fs::read_dir(dir).ok()?.flatten().map(|f| f.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|s| s.starts_with("musicdb_") && s.ends_with(".sqlite")));
    let first = files.next()?;
    // Never mix up two accounts.
    files.next().is_none().then_some(first)
}

fn liked(track: &Track) -> Option<bool> {
    let db = Db::open(&library()?)?;
    // The Store app displays "Title☺version" as "Title (version)".
    let rows = db.rows_text(
        c"SELECT (SELECT group_concat(a.Name, ', ') FROM T_TrackArtist ta
                  JOIN T_Artist a ON a.Id = ta.ArtistId WHERE ta.TrackId = t.Id),
                 t.DurationMillis,
                 EXISTS (SELECT 1 FROM T_PlaylistTrack pt
                         WHERE pt.Kind = p.Kind AND pt.TrackId = t.Id)
          FROM T_Track t JOIN T_Playlist p ON p.Title = 'Favorites'
          WHERE t.Title = ?1 OR (instr(t.Title, '☺') > 0 AND replace(t.Title, '☺', ' (') || ')' = ?1)",
        &track.title,
    )?;
    let candidates = rows.iter().filter_map(|row| {
        let [artist, millis, member] = row.as_slice() else { return None };
        Some((artist.as_str(), millis.parse().ok()?, member == "1"))
    });
    saved(&track.artist, track.duration, candidates)
}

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

pub(super) struct Reader {
    ui: IUIAutomation2,
    likes: Likes,
    ready: Option<seek::Ready>,
    pending: Option<seek::Pending>,
}

#[derive(Default)]
struct Controls {
    time: Option<(f64, f64)>,
    slider: Option<(IUIAutomationElement, IUIAutomationRangeValuePattern)>,
    like: Option<IUIAutomationInvokePattern>,
}

impl Reader {
    pub fn new() -> Option<Self> {
        unsafe {
            let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            ui.SetConnectionTimeout(400).ok()?;
            ui.SetTransactionTimeout(500).ok()?;
            Some(Self { ui, likes: Likes::default(), ready: None, pending: None })
        }
    }

    pub fn confirming_like(&self, key: u64, panel: bool) -> bool {
        (panel || self.likes.queued()) && self.likes.pending(key, Instant::now())
    }

    pub fn seeking(&self) -> bool {
        self.ready.is_some() || self.pending.is_some()
    }

    pub fn update(&mut self, track: &mut Track, cmd: Cmd) {
        let pending = self.pending.take();
        let ready = self.ready.take().filter(|r| r.current(track.key));
        if ready.is_some() && matches!(cmd, Cmd::Changed | Cmd::Players | Cmd::Sessions | Cmd::Song) {
            self.ready = ready;
            return;
        }
        let Some(core) = window() else { return };
        let Some(controls) = self.read(core, &track.title, &track.artist) else { return };
        if !track.can_seek {
            if let Some((pos, total)) = controls.time {
                (track.position, track.duration, track.at) = (pos, total, Instant::now());
                track.can_seek = controls.slider.is_some();
                if track.can_seek {
                    match cmd {
                        Cmd::PrepareSeek(key) if key == track.key => self.ready = seek::Ready::start(core, key),
                        Cmd::Seek(key, position) if key == track.key && position.is_finite() => self.pending = self.seek(core, track, position, false, ready),
                        Cmd::Changed | Cmd::Players | Cmd::Song | Cmd::Sessions => self.pending = pending.and_then(|p| p.check(self, core, track)),
                        _ => {}
                    }
                    if self.seeking() {
                        return;
                    }
                }
            }
        }
        track.can_like = controls.like.is_some();
        if let Some(like) = controls.like {
            let click = match cmd {
                Cmd::Like(key, expected) if key == track.key => Some(expected),
                _ => None,
            };
            track.liked = self.likes.update(track.key, liked(track), click, Instant::now(), || unsafe { like.Invoke() }.is_ok());
        }
    }

    fn read(&self, core: HWND, title: &str, artist: &str) -> Option<Controls> {
        let ui = &self.ui;
        let mut out = Controls::default();
        let (mut elapsed, mut duration) = (None, None);
        let (mut track, mut performer) = (String::new(), String::new());
        unsafe {
            let root = ui.ElementFromHandle(core).ok()?;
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
                                out.slider = Some((item, range));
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
