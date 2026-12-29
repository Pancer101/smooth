//! Read-only by default. Selection here is private to the test's media worker.
use smooth_platform::{audio, media, wins};
use std::sync::{mpsc::channel, Arc};
use std::time::{Duration, Instant};

#[test]
#[ignore = "requires a desktop with Yandex Music (Store) playing on the default output"]
fn store_player() {
    let (tx, rx) = channel();
    let player = media::start(
        Arc::new(move |t| {
            let _ = tx.send(t);
        }),
        Arc::new(|_| {}),
    );
    player.send(media::Cmd::Panel(true)).unwrap();
    let timeout = Duration::from_secs(5);
    let deadline = Instant::now() + timeout;
    let mut switched = 0;
    let track = loop {
        let t = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).expect("no media update").expect("no media session");
        eprintln!("{}: {:.1}/{:.1}, seek={}, like={}, saved={:?}", t.app, t.position, t.duration, t.can_seek, t.can_like, t.liked);
        if t.app.contains("Yandex.Music") {
            if t.can_like && t.can_seek && t.duration > 0.0 {
                break t;
            }
        } else {
            switched += 1;
            assert!(switched < t.sources, "no Yandex Music session");
            player.send(media::Cmd::Source(t.source.map_or(0, |i| (i + 1) % t.sources))).unwrap();
        }
    };
    if std::env::var("SMOOTH_TEST_YANDEX_SEEK").as_deref() == Ok("1") {
        assert!(track.duration > 45.0);
        let target = if track.position > 20.0 { track.position - 10.0 } else { track.position + 10.0 };
        player.send(media::Cmd::Seek(track.key, target)).unwrap();
        let after = rx.recv_timeout(timeout).unwrap().unwrap();
        assert_eq!(after.key, track.key);
        eprintln!("Seek to {target}, clock now {}", after.position);
        assert!((after.position - target).abs() < 2.0 + track.duration * 0.01);
    }
    player.send(media::Cmd::Panel(false)).unwrap();
    let closed = rx.recv_timeout(timeout).unwrap().unwrap();
    assert!(!closed.can_like, "the hidden card should stop reading the player's controls");

    let (tx, rx) = channel();
    let mixer = audio::start(Arc::new(move |s| {
        let _ = tx.send(s);
    }));
    mixer.send(audio::Cmd::Watch(true)).unwrap();
    let mut sound = rx.recv_timeout(timeout).unwrap();
    if sound.sessions.is_empty() {
        sound = rx.recv_timeout(timeout).unwrap();
    }
    mixer.send(audio::Cmd::Watch(false)).unwrap();
    let windows = wins::Lister::default().list(true);
    let programs = windows.iter().map(|(w, _)| (w.aumid.as_str(), w.exe.as_str()));
    let sessions = sound.sessions.iter().map(|s| (s.app.as_str(), s.exe.as_str()));
    let exe = smooth_core::tasks::media_audio(&track.app, sessions, programs, "").expect("no mixer session for the player");
    let session = sound.sessions.iter().find(|s| s.exe == exe).unwrap();
    assert!(session.exe.ends_with("Y.Music.exe"));
    assert!((0.0..=1.0).contains(&session.volume));
}
