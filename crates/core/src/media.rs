//! Matching a player to its mixer and interpreting the clocks exposed by players.
use std::time::{Duration, Instant};

/// Never pick the loudest session or a partial name for a volume change.
pub fn mixer<'a>(source: &str, windows: impl Iterator<Item = (&'a str, &'a str)> + Clone, sessions: impl Iterator<Item = (&'a str, &'a str)> + Clone) -> Option<usize> {
    if source.is_empty() {
        return None;
    }
    // For Store apps the window may belong to ApplicationFrameHost while the
    // audio process still carries the exact app id of the media session.
    let mut exact = sessions.clone().enumerate().filter(|(_, (id, path))| !path.is_empty() && source.eq_ignore_ascii_case(id));
    if let Some((index, _)) = exact.next() {
        return exact.next().is_none().then_some(index);
    }
    let apps = windows.filter(|(_, exe)| !exe.is_empty() && !exe.rsplit('\\').next().is_some_and(|s| s.eq_ignore_ascii_case("ApplicationFrameHost.exe")));
    let exe = crate::tasks::media_owner(source, apps.map(|(id, exe)| (exe, id, exe)));
    let mut matches = sessions.enumerate().filter(|(_, (_, path))| {
        if path.is_empty() {
            return false;
        }
        if let Some(exe) = exe {
            return path.eq_ignore_ascii_case(exe);
        }
        let name = path.rsplit('\\').next().unwrap_or(path);
        let stem = name.rsplit_once('.').filter(|(_, ext)| ext.eq_ignore_ascii_case("exe")).map_or(name, |(stem, _)| stem);
        [path, name, stem].iter().any(|s| source.eq_ignore_ascii_case(s))
    });
    let (first, _) = matches.next()?;
    matches.next().is_none().then_some(first)
}

/// A player's elapsed time or duration in M:SS or H:MM:SS.
pub fn seconds(label: &str) -> Option<f64> {
    let mut parts = label.trim().split(':');
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse::<u32>().ok()).flatten();
    let pair = |s: &str| digits(s).filter(|n| s.len() == 2 && *n < 60);
    let first = digits(parts.next()?)?;
    let second = pair(parts.next()?)?;
    let secs = if let Some(last) = parts.next() { first.checked_mul(3600)?.checked_add(second * 60 + pair(last)?)? } else { first.checked_mul(60)?.checked_add(second)? };
    parts.next().is_none().then_some(secs as f64)
}

/// A player can deliver old timeline events even after reporting a successful
/// seek. Keep the requested clock running until the next reliable sample.
pub struct SeekClock {
    key: u64,
    position: f64,
    playing: bool,
    at: Instant,
    until: Instant,
}

impl SeekClock {
    pub fn new(key: u64, position: f64, playing: bool, at: Instant) -> Self {
        Self { key, position, playing, at, until: at + Duration::from_millis(1500) }
    }

    /// Return the display position and time left before a final read. Moving
    /// the anchor on pause or resume must never extend the original deadline.
    pub fn sample(&mut self, key: u64, position: f64, playing: bool, at: Instant) -> Option<(f64, Duration)> {
        if self.key != key || at >= self.until {
            return None;
        }
        let expected = self.position + if self.playing { at.saturating_duration_since(self.at).as_secs_f64() } else { 0.0 };
        self.position = if (position - expected).abs() < 1.5 { position } else { expected };
        self.at = at;
        self.playing = playing;
        Some((self.position, self.until - at))
    }
}

/// The Store player reports whole seconds and may update its clock late.
/// Only retry a missed click if the clock is still on its original trajectory.
#[derive(Debug, PartialEq)]
pub enum SeekProgress {
    Reached,
    Unchanged,
    MovedElsewhere,
}

pub fn seek_progress(duration: f64, target: f64, before: f64, after: f64, playing_for: f64) -> SeekProgress {
    let tolerance = 1.0 + duration * 0.005;
    if after >= target - tolerance && after <= target + tolerance + playing_for {
        SeekProgress::Reached
    } else if (after - before - playing_for).abs() <= 1.5 {
        SeekProgress::Unchanged
    } else {
        SeekProgress::MovedElsewhere
    }
}

/// The Store player exposes a whole-second clock and no track ID. Two releases
/// with the same metadata can be saved independently, so don't guess on a tie.
pub fn saved<'a>(artist: &str, duration: f64, tracks: impl Iterator<Item = (&'a str, i64, bool)>) -> Option<bool> {
    // The playback strip and the local library can list a duet in opposite orders.
    let credits = |s: &str| {
        let mut names: Vec<_> = s.split(", ").map(|n| n.trim().to_lowercase()).collect();
        names.sort_unstable();
        names
    };
    if artist.trim().is_empty() || duration <= 0.0 {
        return None;
    }
    let artist = credits(artist);
    let mut matches = tracks.filter(|(name, millis, _)| (*millis as f64 / 1000.0 - duration).abs() < 1.0 && credits(name) == artist);
    let (_, _, liked) = matches.next()?;
    matches.all(|(_, _, other)| liked == other).then_some(liked)
}

/// An Invoke button toggles, so issuing it twice before a library write can
/// undo the user's choice. Keep only the latest intent until the first write lands.
#[derive(Default)]
pub struct Likes(Option<Pending>);

struct Pending {
    key: u64,
    // With no initial library state there is no safe prediction or reversal.
    change: Option<Change>,
    started: Instant,
}

struct Change {
    sent: bool,
    wanted: bool,
}

const LIKE_SETTLE: Duration = Duration::from_millis(900);

impl Likes {
    pub fn pending(&self, key: u64, now: Instant) -> bool {
        self.0.as_ref().is_some_and(|p| {
            let timeout = if p.change.is_some() { Duration::from_secs(3) } else { LIKE_SETTLE };
            p.key == key && now.duration_since(p.started) < timeout
        })
    }

    pub fn queued(&self) -> bool {
        self.0.as_ref().and_then(|p| p.change.as_ref()).is_some_and(|c| c.sent != c.wanted)
    }

    /// A click carries the state shown when it was pressed. An unknown state
    /// can be toggled, but can't safely be predicted.
    pub fn update(&mut self, key: u64, saved: Option<bool>, click: Option<Option<bool>>, now: Instant, invoke: impl FnOnce() -> bool) -> Option<bool> {
        let current = self.pending(key, now);
        let wanted = if let Some(mut pending) = self.0.take().filter(|_| current) {
            let Some(change) = &mut pending.change else {
                // Two blind toggles can cancel each other before the library
                // has reported anything. A second press never extends the wait.
                if saved.is_none() {
                    self.0 = Some(pending);
                }
                return saved;
            };
            if click == Some(Some(change.wanted)) {
                change.wanted = !change.wanted;
            }
            // The Store player may publish a local change immediately, yet
            // ignore the next Invoke while it is still syncing that change.
            if saved != Some(change.sent) || now.duration_since(pending.started) < LIKE_SETTLE {
                let shown = change.wanted;
                self.0 = Some(pending);
                return Some(shown);
            }
            change.wanted
        } else {
            let Some(expected) = click else { return saved };
            if expected != saved {
                return saved;
            }
            let Some(was) = expected else {
                if invoke() {
                    self.0 = Some(Pending { key, change: None, started: now });
                }
                return None;
            };
            !was
        };
        if saved == Some(wanted) || !invoke() {
            return saved;
        }
        self.0 = Some(Pending { key, change: Some(Change { sent: wanted, wanted }), started: now });
        Some(wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_clock_updates_do_not_undo_a_seek() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut clock = SeekClock::new(1, 50.0, true, start);
        assert_eq!(clock.sample(1, 5.0, true, at(250)), Some((50.25, Duration::from_millis(1250))));
        assert_eq!(clock.sample(1, 50.75, false, at(500)).unwrap().0, 50.75);
        assert_eq!(clock.sample(1, 6.0, true, at(1000)).unwrap().0, 50.75);
        assert_eq!(clock.sample(1, 6.0, true, at(1250)).unwrap().0, 51.0);
        assert_eq!(clock.sample(1, 7.0, true, at(1500)), None);
    }

    #[test]
    fn a_seek_belongs_only_to_the_current_track() {
        let at = Instant::now();
        let mut clock = SeekClock::new(4, 90.0, false, at);
        assert_eq!(clock.sample(4, 30.0, false, at).unwrap().0, 90.0);
        assert_eq!(clock.sample(5, 0.0, true, at), None);
    }

    #[test]
    fn player_clocks() {
        assert_eq!(seconds("1:18"), Some(78.0));
        assert_eq!(seconds(" 3:49 "), Some(229.0));
        assert_eq!(seconds("0:00"), Some(0.0));
        assert_eq!(seconds("1:02:03"), Some(3723.0));
        for bad in ["", "1", "-1:12", "2:4", "1:60", "a:00", "1:01:00:00", "4294967295:00"] {
            assert_eq!(seconds(bad), None);
        }
    }

    #[test]
    fn a_rail_click_must_move_the_player_clock() {
        use SeekProgress::*;
        assert_eq!(seek_progress(225., 110., 128., 129., 1.2), Unchanged);
        assert_eq!(seek_progress(225., 110., 128., 111., 1.2), Reached);
        assert_eq!(seek_progress(225., 110., 128., 94., 1.2), MovedElsewhere);
        assert_eq!(seek_progress(225., 170., 128., 128., 0.), Unchanged);
        assert_eq!(seek_progress(225., 170., 128., 169., 0.), Reached);
        assert_eq!(seek_progress(225., 129., 128., 129., 1.), Reached);
    }

    #[test]
    fn saved_state_matches_the_recording() {
        let saved_track = ("Дуэт", 249_280, true);
        let other = ("Дуэт", 203_024, false);
        let cover = ("Cover", 249_280, false);
        let tracks = [other, cover, saved_track];
        assert_eq!(saved("ДУЭТ", 249.0, tracks.into_iter()), Some(true));
        assert_eq!(saved("Дуэт", 203.0, tracks.into_iter()), Some(false));
        assert_eq!(saved("Cover", 249.0, tracks.into_iter()), Some(false));
        assert_eq!(saved("Дуэт", 245.0, tracks.into_iter()), None);
        assert_eq!(saved("Дуэт", 249.0, [saved_track, ("Дуэт", 249_280, false)].into_iter()), None);
        assert_eq!(saved("", 249.0, tracks.into_iter()), None);
        assert_eq!(saved("B, A", 235.0, [("A, B", 235_890, true)].into_iter()), Some(true));
        assert_eq!(saved("B, C", 235.0, [("A, B", 235_890, true)].into_iter()), None);
    }

    #[test]
    fn two_unknown_presses_only_invoke_once_until_the_player_settles() {
        let mut likes = Likes::default();
        let now = Instant::now();
        assert_eq!(likes.update(7, None, Some(None), now, || true), None);
        assert!(likes.pending(7, now));
        assert!(!likes.queued());
        assert_eq!(likes.update(7, None, Some(None), now + Duration::from_millis(80), || panic!("duplicate toggle")), None);
        assert_eq!(likes.update(7, None, None, now + Duration::from_millis(300), || panic!()), None);
        assert!(!likes.pending(7, now + Duration::from_secs(1)));
        let mut clicked = false;
        likes.update(7, None, Some(None), now + Duration::from_secs(1), || {
            clicked = true;
            true
        });
        assert!(clicked);
    }

    #[test]
    fn an_unknown_press_recovers_on_confirmation_failure_or_song_change() {
        let mut likes = Likes::default();
        let now = Instant::now();
        likes.update(7, None, Some(None), now, || false);
        assert!(!likes.pending(7, now));
        likes.update(7, None, Some(None), now, || true);
        assert_eq!(likes.update(7, Some(true), Some(None), now + Duration::from_millis(80), || panic!()), Some(true));
        assert!(!likes.pending(7, now));
        likes.update(7, None, Some(None), now, || true);
        likes.update(8, None, Some(None), now, || true);
        assert!(likes.pending(8, now));
        assert!(!likes.pending(7, now));
    }

    #[test]
    fn late_unlike_does_not_flash_or_toggle_twice() {
        let mut likes = Likes::default();
        let now = Instant::now();
        let (on, off) = (Some(true), Some(false));
        assert_eq!(likes.update(7, on, Some(on), now, || true), off);
        for saved in [on, None, on, off] {
            assert_eq!(likes.update(7, saved, None, now, || panic!()), off);
        }
        assert_eq!(likes.update(7, off, None, now + Duration::from_secs(1), || panic!()), off);
        assert!(!likes.pending(7, now));
        assert_eq!(likes.update(7, off, Some(on), now, || panic!()), off);
    }

    #[test]
    fn opposite_click_waits_for_the_first_write() {
        let mut likes = Likes::default();
        let now = Instant::now();
        let (on, off) = (Some(true), Some(false));
        assert_eq!(likes.update(1, off, Some(off), now, || true), on);
        assert_eq!(likes.update(1, off, Some(on), now, || panic!()), off);
        assert!(likes.queued());
        assert_eq!(likes.update(1, on, None, now + Duration::from_millis(74), || panic!()), off);
        assert_eq!(likes.update(1, on, None, now + Duration::from_secs(1), || true), off);
        assert!(!likes.queued());
        assert_eq!(likes.update(1, off, None, now + Duration::from_secs(2), || panic!()), off);
        assert!(!likes.pending(1, now));
    }

    #[test]
    fn a_fast_local_confirmation_does_not_lose_the_second_press() {
        let mut likes = Likes::default();
        let now = Instant::now();
        let (on, off) = (Some(true), Some(false));
        assert_eq!(likes.update(1, off, Some(off), now, || true), on);
        assert_eq!(likes.update(1, on, None, now + Duration::from_millis(74), || panic!()), on);
        assert_eq!(likes.update(1, on, Some(on), now + Duration::from_millis(90), || panic!()), off);
        assert!(likes.queued());
        assert_eq!(likes.update(1, on, None, now + Duration::from_secs(1), || true), off);
        assert_eq!(likes.update(1, on, None, now + Duration::from_millis(1600), || panic!()), off);
        assert_eq!(likes.update(1, off, None, now + Duration::from_secs(2), || panic!()), off);
        assert!(!likes.pending(1, now));
    }

    #[test]
    fn refused_expired_or_replaced_likes_follow_the_library() {
        let mut likes = Likes::default();
        let now = Instant::now();
        let (on, off) = (Some(true), Some(false));
        assert_eq!(likes.update(7, on, Some(on), now, || false), on);
        assert_eq!(likes.update(7, on, Some(on), now, || true), off);
        assert_eq!(likes.update(7, on, None, now + Duration::from_secs(4), || panic!()), on);
        assert_eq!(likes.update(7, on, Some(on), now, || true), off);
        assert_eq!(likes.update(8, on, None, now, || panic!()), on);
        assert!(!likes.pending(8, now));
    }

    #[test]
    fn volume_only_controls_the_identified_program() {
        let app = "A025C540.Yandex.Music_vfvw9svesycw6!App";
        let music = r"C:\Store\Y.Music.exe";
        let edge = r"C:\Browser\msedge.exe";
        let frame = r"C:\Windows\System32\ApplicationFrameHost.exe";
        let windows = [(app, frame), ("Browser.Work", edge)];
        let find = |name| mixer(name, windows.into_iter(), [("", ""), (app, music), ("", edge)].into_iter());
        assert_eq!(find(app), Some(1));
        assert_eq!(find("MSEdge"), Some(2));
        assert_eq!(find("msedge.exe"), Some(2));
        assert_eq!(find("Browser.Work"), Some(2));
        assert_eq!(find("Music"), None);
        assert_eq!(find(""), None);
        assert_eq!(mixer("MSEdge", windows.into_iter(), [("", edge), ("", r"D:\Other\msedge.exe")].into_iter()), None);
        assert_eq!(mixer(app, windows.into_iter(), [("", frame)].into_iter()), None);
        assert_eq!(mixer(app, windows.into_iter(), [(app, music), (app, edge)].into_iter()), None);
    }
}
