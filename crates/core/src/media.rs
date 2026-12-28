//! Matching a player to its mixer and interpreting the clocks exposed by players.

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

/// The Store player exposes a whole-second clock and no track ID. Two releases
/// with the same metadata can be saved independently, so don't guess on a tie.
pub fn saved<'a>(artist: &str, duration: f64, tracks: impl Iterator<Item = (&'a str, i64, bool)>) -> Option<bool> {
    let artist = artist.trim().to_lowercase();
    if artist.is_empty() || duration <= 0.0 {
        return None;
    }
    let mut matches = tracks.filter(|(name, millis, _)| (*millis as f64 / 1000.0 - duration).abs() < 1.0 && name.trim().to_lowercase() == artist);
    let (_, _, liked) = matches.next()?;
    matches.all(|(_, _, other)| liked == other).then_some(liked)
}

#[cfg(test)]
mod tests {
    use super::*;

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
