//! Read-only smoke test. Selection here is private to the test's media worker.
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
        eprintln!("{}: {:.1}/{:.1}, seek={}, like={}", t.app, t.position, t.duration, t.can_seek, t.can_like);
        if t.app.contains("Yandex.Music") {
            if t.can_like && t.can_seek && t.duration > 0.0 {
                break t;
            }
        } else {
            switched += 1;
            assert!(switched < t.sources, "no Yandex Music session");
            player.send(media::Cmd::Other).unwrap();
        }
    };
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
    let windows = wins::Lister::default().list();
    let session = sound.player(&track.app, &windows).expect("no mixer session for the player");
    assert!(session.exe.ends_with("Y.Music.exe"));
    assert!((0.0..=1.0).contains(&session.volume));
}
