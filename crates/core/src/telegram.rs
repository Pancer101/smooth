//! Telegram Desktop draws each custom notification in a separate Qt tool window.

pub fn executable(path: &str) -> bool {
    path.rsplit(['\\', '/']).next().is_some_and(|s| s.eq_ignore_ascii_case("Telegram.exe"))
}

/// Telegram's window.style uses 320 × 80, 6 pixels from the side of the
/// work area. Allow rounding and different interface scales. The separate
/// "Hide all" button is 320 × 36, and the reply editor expands the window.
pub fn banner(width: i32, height: i32, side_gap: i32) -> bool {
    (240..=1600).contains(&width) && (60..=400).contains(&height) && (width - 4 * height).abs() <= 6 && (0..=width / 16).contains(&side_gap)
}

/// Separate the single heading from up to two preview lines. If the heading
/// was unreadable, keep a message in the body instead of making it a name.
pub fn preview(lines: impl IntoIterator<Item = (f32, String)>) -> Option<(String, String)> {
    let (mut heading, mut body) = (Vec::new(), Vec::new());
    for (top, line) in lines {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if top < 0.30 {
            heading.push(line.to_owned());
        } else {
            body.push(line.to_owned());
        }
    }
    if heading.is_empty() && body.is_empty() {
        return None;
    }
    let title = if heading.is_empty() { "Telegram".into() } else { heading.join(" ") };
    Some((title, body.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_scaled_telegram_banner_at_the_edge() {
        assert!(executable(r"C:\Apps\TELEGRAM.EXE"));
        assert!(!executable(r"C:\Telegram.exe\OtherTelegram.exe"));
        for (w, h, gap) in [(320, 80, 6), (400, 100, 8), (639, 160, 12)] {
            assert!(banner(w, h, gap));
        }
        for (w, h, gap) in [(320, 36, 6), (320, 120, 6), (320, 80, 280), (1920, 480, 0), (0, 0, 0)] {
            assert!(!banner(w, h, gap));
        }
    }

    #[test]
    fn keeps_only_the_visible_preview() {
        let lines = [(0.12, " Анна ".into()), (0.36, "Первая строка".into()), (0.60, "вторая".into())];
        assert_eq!(preview(lines), Some(("Анна".into(), "Первая строка\nвторая".into())));
        assert_eq!(preview([(0.40, "New message".into())]), Some(("Telegram".into(), "New message".into())));
        assert_eq!(preview([(0.11, " ".into())]), None);
    }

    #[test]
    fn reading_popups_requires_opt_in_and_somewhere_to_show_them() {
        let mut cfg = crate::config::Config::default();
        assert!(!cfg.reads_telegram());
        cfg.alerts.telegram = true;
        assert!(cfg.reads_telegram());
        cfg.home.notifications = false;
        cfg.alerts.in_pill = false;
        assert!(!cfg.reads_telegram());
        cfg.alerts.in_pill = true;
        assert!(cfg.reads_telegram());
        cfg.alerts.in_pill = false;
        cfg.home.notifications = true;
        assert!(cfg.reads_telegram());
    }
}
