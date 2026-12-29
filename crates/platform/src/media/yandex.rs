//! The Store player publishes transport buttons but no Windows timeline.
//! Its playback strip is a direct child of the app's CoreWindow. Keep out of
//! the page below it, where every row in a playlist may have its own heart.
use super::{Cmd, Inbox, Track};
use crate::{sqlite::Db, wins};
use smooth_core::media::{saved, seconds, Likes};
use std::path::PathBuf;
use std::time::{Duration, Instant};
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
    strip: Strip,
    likes: Likes,
    ready: Option<seek::Ready>,
    pending: Option<seek::Pending>,
}

// Reuse the request, never the values or controls from an earlier song.
struct Strip {
    ui: IUIAutomation2,
    cache: IUIAutomationCacheRequest,
    all: IUIAutomationCondition,
}

#[derive(Default)]
struct Controls {
    time: Option<(f64, f64)>,
    slider: Option<(IUIAutomationElement, IUIAutomationRangeValuePattern)>,
    has_heart: bool,
    like: Option<IUIAutomationInvokePattern>,
}

impl Controls {
    fn heart(&self, likes: &mut Likes, key: u64, cmd: Cmd, saved: impl FnOnce() -> Option<bool>, invoke: impl FnOnce() -> bool) -> (bool, Option<bool>) {
        // A disabled or temporarily missing LikeButton can mean the player
        // is saving a change. Keep the requested fill and any queued reversal.
        let confirming = likes.pending(key, Instant::now());
        if !self.has_heart && !confirming {
            return (false, None);
        }
        let click = match cmd {
            Cmd::Like(k, expected) if k == key => Some(expected),
            _ => None,
        };
        let saved = if confirming && self.like.is_none() { None } else { saved() };
        let shown = likes.update(key, saved, click, Instant::now(), || self.like.is_some() && invoke());
        (true, shown)
    }
}

impl Reader {
    pub fn new() -> Option<Self> {
        unsafe {
            let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            // Reading controls must not bring the player forward. Only an
            // explicit seek may need to activate its window.
            ui.SetAutoSetFocus(false).ok()?;
            ui.SetConnectionTimeout(400).ok()?;
            ui.SetTransactionTimeout(500).ok()?;
            let strip = Strip::new(ui)?;
            Some(Self { strip, likes: Likes::default(), ready: None, pending: None })
        }
    }

    pub fn confirming_like(&self, key: u64, panel: bool) -> bool {
        (panel || self.likes.queued()) && self.likes.pending(key, Instant::now())
    }

    pub fn seeking(&self) -> bool {
        self.ready.is_some() || self.pending.is_some()
    }

    pub fn confirming_seek(&self) -> bool {
        self.pending.is_some()
    }

    pub fn on_close(mut self, key: u64) -> Option<Self> {
        self.ready = None;
        self.pending = None;
        // Reopening Home must not turn a second press into a blind toggle.
        self.likes.pending(key, Instant::now()).then_some(self)
    }

    pub fn update(&mut self, track: &mut Track, cmd: Cmd, inbox: &mut Inbox) {
        // Keep a pending seek through a partial UIA sample while the player
        // returns to its minimised state. A new gesture supersedes it.
        if track.can_seek || !matches!(cmd, Cmd::Changed | Cmd::Players | Cmd::Sessions | Cmd::Song | Cmd::Like(..)) {
            self.pending = None;
        }
        let ready = self.ready.take().filter(|r| r.current(track.key));
        if ready.is_some() && matches!(cmd, Cmd::Changed | Cmd::Players | Cmd::Sessions | Cmd::Song | Cmd::PrepareSeek(_)) {
            self.ready = ready;
            return;
        }
        let Some((core, controls)) = self.sample(track, cmd, inbox) else {
            self.keep_preview(track.key);
            return;
        };
        if controls.time.is_none() || controls.slider.is_none() {
            self.keep_preview(track.key);
        }
        if !track.can_seek {
            if let Some((pos, total)) = controls.time {
                (track.position, track.duration, track.at) = (pos, total, Instant::now());
                track.can_seek = controls.slider.is_some();
                if track.can_seek {
                    match cmd {
                        Cmd::PrepareSeek(key) if key == track.key => self.ready = seek::Ready::start(core, key),
                        Cmd::Seek(key, position) if key == track.key && position.is_finite() => {
                            if inbox.seek_replaced(key) {
                                self.ready = ready;
                                return;
                            }
                            self.pending = self.seek(core, track, position, false, ready, inbox);
                        }
                        Cmd::Changed | Cmd::Players | Cmd::Song | Cmd::Sessions => self.pending = self.pending.take().and_then(|p| p.check(self, core, track, inbox)),
                        _ => {}
                    }
                    if self.seeking() && !matches!(cmd, Cmd::Like(..)) && !self.likes.queued() {
                        return;
                    }
                }
            }
        }
        (track.can_like, track.liked) = controls.heart(
            &mut self.likes,
            track.key,
            cmd,
            || liked(track),
            || {
                // The lookup can outlive the song. Check the strip again.
                self.strip
                    .read(core, &track.title, &track.artist)
                    .filter(|strip| strip.time.map(|(_, total)| total) == controls.time.map(|(_, total)| total))
                    .and_then(|strip| strip.like)
                    .is_some_and(|like| unsafe { like.Invoke() }.is_ok())
            },
        );
    }

    fn sample(&self, track: &Track, cmd: Cmd, inbox: &mut Inbox) -> Option<(HWND, Controls)> {
        // A quick tap can release while the CoreWindow is still attaching.
        // Retry only the read, before any click, and only for this release.
        let seek = matches!(cmd, Cmd::Seek(key, _) if key == track.key) && !track.can_seek;
        let until = Instant::now() + Duration::from_millis(160);
        loop {
            let sample = window().and_then(|core| self.strip.read(core, &track.title, &track.artist).map(|controls| (core, controls)));
            if !seek || sample.as_ref().is_some_and(|(_, c)| c.time.is_some() && c.slider.is_some()) || Instant::now() >= until || inbox.seek_replaced(track.key) {
                return sample;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn keep_preview(&mut self, key: u64) {
        self.pending = self.pending.take().filter(|p| p.awaiting_sample(key, Instant::now()));
    }
}

impl Strip {
    fn new(ui: IUIAutomation2) -> Option<Self> {
        unsafe {
            let cache = ui.CreateCacheRequest().ok()?;
            // One cross-process snapshot for the controls and range limits.
            // The live focus is checked separately before a seek.
            cache.AddPattern(UIA_RangeValuePatternId).ok()?;
            cache.AddPattern(UIA_InvokePatternId).ok()?;
            for property in [
                UIA_AutomationIdPropertyId,
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_IsEnabledPropertyId,
                UIA_RangeValueMinimumPropertyId,
                UIA_RangeValueMaximumPropertyId,
                UIA_RangeValueIsReadOnlyPropertyId,
            ] {
                cache.AddProperty(property).ok()?;
            }
            let all = ui.CreateTrueCondition().ok()?;
            Some(Self { ui, cache, all })
        }
    }

    fn read(&self, core: HWND, title: &str, artist: &str) -> Option<Controls> {
        let mut out = Controls::default();
        let (mut elapsed, mut duration) = (None, None);
        let (mut track, mut performer) = (String::new(), String::new());
        unsafe {
            let root = self.ui.ElementFromHandle(core).ok()?;
            let items = root.FindAllBuildCache(TreeScope_Children, &self.all, &self.cache).ok()?;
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
                        if let Ok(range) = item.GetCachedPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) {
                            if range.CachedMinimum().ok() == Some(0.0) && range.CachedMaximum().ok() == Some(100.0) && range.CachedIsReadOnly().is_ok_and(|r| !r.as_bool()) {
                                out.slider = Some((item, range));
                            }
                        }
                    }
                    "LikeButton" => {
                        out.has_heart = true;
                        if item.CachedIsEnabled().is_ok_and(|enabled| enabled.as_bool()) {
                            out.like = item.GetCachedPatternAs(UIA_InvokePatternId).ok();
                        }
                    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    // The app has one automation client on its media thread. Configuring
    // two CUIAutomation8 clients concurrently in the same process can fail.
    static AUTOMATION: Mutex<()> = Mutex::new(());

    #[test]
    fn a_busy_heart_keeps_its_place_and_fill_while_saving_or_removing() {
        for was in [false, true] {
            let mut likes = Likes::default();
            let now = Instant::now();
            likes.update(1, Some(was), Some(Some(was)), now, || true);
            for has_heart in [true, false, true] {
                let busy = Controls { has_heart, ..Default::default() };
                assert_eq!(busy.heart(&mut likes, 1, Cmd::Changed, || panic!(), || panic!()), (true, Some(!was)));
            }
            let missing = Controls::default();
            assert_eq!(missing.heart(&mut likes, 2, Cmd::Changed, || panic!(), || panic!()), (false, None));
            let disabled = Controls { has_heart: true, ..Default::default() };
            assert_eq!(disabled.heart(&mut likes, 1, Cmd::Like(1, Some(!was)), || panic!(), || panic!()), (true, Some(was)));
            assert!(likes.queued());
        }
    }

    #[test]
    fn player_automation_leaves_focus_alone() {
        let _guard = AUTOMATION.lock().unwrap();
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let reader = Reader::new().unwrap();
            assert!(!reader.strip.ui.AutoSetFocus().unwrap().as_bool());
            drop(reader);
            CoUninitialize();
        }
    }

    #[test]
    fn reopening_home_does_not_repeat_an_unconfirmed_toggle() {
        let _guard = AUTOMATION.lock().unwrap();
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        let mut reader = Reader::new().unwrap();
        let now = Instant::now();
        reader.likes.update(1, None, Some(None), now, || true);
        let mut reader = reader.on_close(1).unwrap();
        assert!(!reader.confirming_like(1, false));
        assert!(reader.confirming_like(1, true));
        reader.likes.update(1, None, Some(None), now, || panic!("duplicate toggle"));
        assert!(reader.on_close(2).is_none());
        unsafe { CoUninitialize() };
    }
}
