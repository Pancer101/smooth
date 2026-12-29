//! What is playing, from whichever app plays it.
use crate::image::{self, Pixels};
use crate::Post;
use smooth_core::media::SeekClock;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::*;

use windows_future::{AsyncStatus, IAsyncOperation};

mod yandex;
pub(crate) use yandex::seek_popup;
pub use yandex::{recover_player, returning_to};

type Session = GlobalSystemMediaTransportControlsSession;
type Manager = GlobalSystemMediaTransportControlsSessionManager;

#[derive(Clone, Debug)]
pub struct Track {
    /// Changes with the session or song. A drag belongs to just one track.
    pub key: u64,
    pub app: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<Pixels>>,
    pub playing: bool,
    /// Seconds at the moment `at`.
    pub position: f64,
    pub duration: f64,
    pub at: Instant,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    pub can_like: bool,
    /// Unknown if the player exposes a button but no matching library entry.
    pub liked: Option<bool>,
    /// Its place among all that offer something to play, and how many these are.
    pub source: Option<usize>,
    pub sources: usize,
}
impl Track {
    pub fn needs_seek_preparation(&self) -> bool {
        self.can_seek && self.app.eq_ignore_ascii_case(yandex::APP)
    }

    pub fn now(&self) -> f64 {
        let p = self.position + if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 };
        if self.duration > 0.0 {
            p.min(self.duration)
        } else {
            p
        }
    }
}
impl PartialEq for Track {
    fn eq(&self, o: &Self) -> bool {
        let same_cover = match (&self.cover, &o.cover) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same_cover
            && (self.key, self.can_like, self.liked) == (o.key, o.can_like, o.liked)
            && (&self.app, &self.title, &self.artist, self.playing, self.duration, self.can_next, self.can_prev, self.can_seek)
                == (&o.app, &o.title, &o.artist, o.playing, o.duration, o.can_next, o.can_prev, o.can_seek)
            && (self.source, self.sources) == (o.source, o.sources)
            && (self.now() - o.now()).abs() < 1.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    /// Sessions came or went; look again.
    Sessions,
    /// Something about the current one changed.
    Changed,
    /// Title or cover changed.
    Song,
    Toggle,
    Next,
    Prev,
    PrepareSeek(u64),
    Seek(u64, f64),
    Like(u64, Option<bool>),
    /// The full player is visible. Only then consult app-specific controls.
    Panel(bool),
    /// Follow the one in this place.
    Source(usize),
    Players,
    Preview(u64, Button),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Previous,
    Play,
    Pause,
    Next,
}

/// Window previews need only the transport state, even for players that are not current.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub key: u64,
    pub app: String,
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_prev: bool,
    pub can_next: bool,
}

struct Transport {
    key: u64,
    app: String,
    session: Session,
    token: i64,
}
impl Transport {
    fn new(key: u64, session: Session, tx: &Sender<Cmd>) -> Result<Self> {
        let app = session.SourceAppUserModelId()?.to_string();
        let tx = tx.clone();
        let token = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx.send(Cmd::Players);
            Ok(())
        }))?;
        Ok(Self { key, app, session, token })
    }

    fn state(&self) -> Result<Player> {
        let info = self.session.GetPlaybackInfo()?;
        let c = info.Controls()?;
        let playing = info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        Ok(Player {
            key: self.key,
            app: self.app.clone(),
            playing,
            can_play_pause: c.IsPlayPauseToggleEnabled()? || if playing { c.IsPauseEnabled()? } else { c.IsPlayEnabled()? },
            can_prev: c.IsPreviousEnabled()?,
            can_next: c.IsNextEnabled()?,
        })
    }

    fn press(&self, button: Button) -> Result<()> {
        let s = &self.session;
        let info = s.GetPlaybackInfo()?;
        let c = info.Controls()?;
        let playing = info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        match button {
            Button::Previous if c.IsPreviousEnabled()? => {
                s.TrySkipPreviousAsync()?;
            }
            Button::Next if c.IsNextEnabled()? => {
                s.TrySkipNextAsync()?;
            }
            Button::Pause if playing && c.IsPauseEnabled()? => {
                s.TryPauseAsync()?;
            }
            Button::Play if !playing && c.IsPlayEnabled()? => {
                s.TryPlayAsync()?;
            }
            Button::Play | Button::Pause if playing == (button == Button::Pause) && c.IsPlayPauseToggleEnabled()? => {
                s.TryTogglePlayPauseAsync()?;
            }
            _ => {}
        }
        Ok(())
    }
}
impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.session.RemovePlaybackInfoChanged(self.token);
    }
}

/// What Windows announced since the last look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct News {
    sessions: bool,
    players: bool,
    song: bool,
}
/// Players announce every change several times over, and Windows does it on threads of its own that are still busy with the session
/// when the first word arrives. So let it finish before asking the same session about it.
const SETTLE: Duration = Duration::from_millis(40);

/// All the news of a moment, up to the first thing the user wants, which does not wait.
fn gather(first: Cmd, inbox: &mut Inbox) -> (News, Option<Cmd>) {
    let (mut news, mut next, until) = (News::default(), first, Instant::now() + SETTLE);
    loop {
        match next {
            Cmd::Sessions => news.sessions = true,
            Cmd::Players => news.players = true,
            Cmd::Song => news.song = true,
            Cmd::Changed => {}
            wish => return (news, Some(wish)),
        }
        match inbox.queued.pop_front().map(Ok).unwrap_or_else(|| inbox.rx.recv_timeout(until.saturating_duration_since(Instant::now()))) {
            Ok(c) => next = c,
            Err(_) => return (news, None),
        }
    }
}

/// The answer of a player or of Windows. One that hangs must not keep this thread for ever.
fn answer<T: RuntimeType + 'static>(asked: Result<IAsyncOperation<T>>) -> Result<T> {
    let (asked, until) = (asked?, Instant::now() + Duration::from_secs(3));
    while asked.Status()? == AsyncStatus::Started {
        if Instant::now() > until {
            let _ = asked.Cancel();
            return Err(Error::from_hresult(windows::Win32::Foundation::E_ABORT));
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    asked.GetResults()
}
/// Windows refuses while players come and go. Without another try there would be no music until the next start.
fn manager() -> Option<Manager> {
    [0, 1, 2, 5, 15, 60, 300].into_iter().find_map(|wait| {
        std::thread::sleep(Duration::from_secs(wait));
        answer(Manager::RequestAsync()).ok()
    })
}

const TICKS: f64 = 1e7;

fn cover(r: &IRandomAccessStreamReference) -> Option<Pixels> {
    let s = answer(r.OpenReadAsync()).ok()?;
    let rd = DataReader::CreateDataReader(&s.GetInputStreamAt(0).ok()?).ok()?;
    // Some players do not know the size beforehand, or hand it over in pieces.
    let mut b = vec![];
    loop {
        let (at, n) = (b.len(), answer::<u32>(rd.LoadAsync(1 << 16).and_then(|a| a.cast())).ok()? as usize);
        if n == 0 {
            return image::decode(&b, 400).ok();
        }
        if at + n > 20_000_000 {
            return None;
        }
        b.resize(at + n, 0);
        rd.ReadBytes(&mut b[at..]).ok()?;
    }
}

static QUIET: Mutex<Vec<String>> = Mutex::new(vec![]);
/// These players only come up when no other one plays. `Cmd::Sessions` makes it count at once.
pub fn quiet(players: &[String]) {
    *QUIET.lock().unwrap() = players.to_vec();
}
/// Whose music to follow. Windows says who is `current`; if that is a quiet one, whoever plays comes first, or the one `before`.
fn follow<'a>(current: &'a str, before: &'a str, players: &'a [Player], quiet: &[String]) -> &'a str {
    let loud = |p: &&Player| !quiet.contains(&p.app);
    if !quiet.iter().any(|q| q == current) {
        return current;
    }
    let plays = players.iter().filter(loud).find(|p| p.playing);
    plays.or_else(|| players.iter().filter(loud).find(|p| p.app == before)).map_or(current, |p| &p.app)
}

struct Watch {
    session: Session,
    tokens: [i64; 3],
}
impl Watch {
    fn new(session: Session, tx: &Sender<Cmd>) -> Result<Watch> {
        let send = |c: Cmd| {
            let tx = tx.clone();
            move || {
                let _ = tx.send(c);
                Ok(())
            }
        };
        let (a, b, c) = (send(Cmd::Song), send(Cmd::Changed), send(Cmd::Changed));
        let tokens = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| a()))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| b()))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| c()))?,
        ];
        Ok(Watch { session, tokens })
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}

fn name(s: &Session) -> String {
    s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default()
}
/// The place of a player among all of them. Windows may hand out another object for the same one; then its name tells, if it is
/// the only one of that name. A browser can have several.
fn place<T: PartialEq>(all: &[T], one: &T, app: &str, name: impl Fn(&T) -> String) -> Option<usize> {
    all.iter().position(|x| x == one).or_else(|| {
        let mut same = (0..all.len()).filter(|i| name(&all[*i]) == app);
        same.next().filter(|_| same.next().is_none())
    })
}

fn read(s: &Session, song: &(String, String, Option<Arc<Pixels>>), all: &[Session], key: u64, cmd: Cmd, clock: &mut Option<SeekClock>) -> Result<Track> {
    let i = s.GetPlaybackInfo()?;
    let c = i.Controls()?;
    let t = s.GetTimelineProperties()?;
    let playing = i.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let start = t.StartTime()?.Duration;
    let end = t.EndTime()?.Duration;
    let end = if end > start { end } else { t.MaxSeekTime()?.Duration };
    let duration = end.saturating_sub(start).max(0) as f64 / TICKS;
    // The position is as old as its timestamp says.
    let stamp = t.LastUpdatedTime()?.UniversalTime as f64 / TICKS - 11_644_473_600.0;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let age = if playing && stamp > 1e9 { (now - stamp).clamp(0.0, 6.0 * 3600.0) } else { 0.0 };
    let mut track = Track {
        key,
        app: name(s),
        title: song.0.clone(),
        artist: song.1.clone(),
        cover: song.2.clone(),
        playing,
        position: (t.Position()?.Duration.saturating_sub(start) as f64 / TICKS + age).max(0.0),
        duration,
        at: Instant::now(),
        can_next: c.IsNextEnabled()?,
        can_prev: c.IsPreviousEnabled()?,
        can_seek: c.IsPlaybackPositionEnabled()? && duration > 0.0,
        can_like: false,
        liked: None,
        source: place(all, s, &name(s), name),
        sources: all.len(),
    };
    if let Cmd::Seek(k, pos) = cmd {
        if k == key && track.can_seek && pos.is_finite() {
            let pos = pos.clamp(0.0, duration);
            let ticks = (pos * TICKS) as i64;
            if answer(s.TryChangePlaybackPositionAsync(start.saturating_add(ticks))).unwrap_or(false) {
                (track.position, track.at) = (pos, Instant::now());
                *clock = Some(SeekClock::new(key, pos, playing, track.at));
            }
        }
    }
    Ok(track)
}

// A seek may be waiting for a window to attach while the user clicks again.
// Look ahead without consuming unrelated commands or reordering notifications.
struct Inbox {
    rx: Receiver<Cmd>,
    queued: VecDeque<Cmd>,
}

impl Inbox {
    fn seek_replaced(&mut self, key: u64) -> bool {
        self.queued.extend(self.rx.try_iter());
        self.queued.iter().any(|cmd| match *cmd {
            Cmd::PrepareSeek(k) | Cmd::Seek(k, _) => k == key,
            Cmd::Panel(false) | Cmd::Next | Cmd::Prev | Cmd::Source(_) => true,
            _ => false,
        })
    }

    fn next(&mut self, poll: Option<Duration>) -> Option<(News, Option<Cmd>)> {
        loop {
            let first = match (self.queued.pop_front(), poll) {
                (Some(cmd), _) => cmd,
                (None, None) => self.rx.recv().ok()?,
                (None, Some(delay)) => match self.rx.recv_timeout(delay) {
                    Ok(cmd) => cmd,
                    Err(RecvTimeoutError::Timeout) => return Some((News::default(), None)),
                    Err(RecvTimeoutError::Disconnected) => return None,
                },
            };
            let (news, wish) = gather(first, self);
            if let Some(Cmd::PrepareSeek(key) | Cmd::Seek(key, _)) = wish {
                if self.seek_replaced(key) {
                    if news != News::default() {
                        return Some((news, None));
                    }
                    continue;
                }
            }
            return Some((news, wish));
        }
    }
}

pub fn start(post: Post<Option<Track>>, post_players: Post<Vec<Player>>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("media", move || {
        let Some(m) = manager() else { return };
        let send = own.clone();
        let _ = m.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = send.send(Cmd::Sessions);
            Ok(())
        }));
        let send = own.clone();
        let _ = m.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            let _ = send.send(Cmd::Sessions);
            Ok(())
        }));
        let mut watch: Option<Watch> = None;
        let mut picked: Option<(Session, String)> = None;
        let mut song = (String::new(), String::new(), None);
        // Has a missing cover been asked for a second time?
        let mut again = false;
        let mut last: Option<Track> = None;
        let (mut news, mut wish) = (News { sessions: true, ..Default::default() }, None);
        let mut transports = Vec::new();
        let mut players = Vec::new();
        let mut sequence = 0;
        let mut inbox = Inbox { rx, queued: VecDeque::new() };
        let mut key = 0;
        let mut panel = false;
        let mut reader: Option<yandex::Reader> = None;
        let mut clock = None;
        let mut all: Vec<Session> = vec![];
        loop {
            if let Some(Cmd::Panel(open)) = wish {
                panel = open;
            }
            if news.sessions {
                all = m.GetSessions().map(|v| v.into_iter().collect()).unwrap_or_default();
                // Windows also says so when only the current player changes: a session that is still there keeps its key
                // and its subscription. A stale preview click must never control a replacement session.
                let mut old = std::mem::take(&mut transports);
                transports = all
                    .iter()
                    .filter_map(|s| match old.iter().position(|t: &Transport| t.session == *s) {
                        Some(i) => Some(old.swap_remove(i)),
                        None => {
                            sequence += 1;
                            Transport::new(sequence, s.clone(), &own).ok()
                        }
                    })
                    .collect();
            }
            if let Some(Cmd::Preview(key, button)) = wish {
                if let Some(p) = transports.iter().find(|p| p.key == key) {
                    let _ = p.press(button);
                }
            }
            if news.sessions || news.players {
                let next: Vec<_> = transports.iter().filter_map(|p| p.state().ok()).collect();
                if players != next {
                    players = next;
                    post_players(players.clone());
                }
            }
            let other = match wish {
                Some(Cmd::Source(i)) => all.get(i).map(|s| (s.clone(), name(s))),
                _ => None,
            };
            let turn = other.is_some();
            picked = other.or(picked);
            let quiet = QUIET.lock().unwrap().clone();
            if news.sessions || turn || watch.is_none() || news.players && !quiet.is_empty() {
                let of = |app: &str| all.iter().find(|s| name(s) == app).cloned();
                let before = watch.as_ref().map(|w| name(&w.session)).unwrap_or_default();
                let chosen = picked.as_ref().and_then(|(s, app)| Some(all[place(&all, s, app, name)?].clone())).or_else(|| {
                    let current = m.GetCurrentSession().ok()?;
                    let id = name(&current);
                    let app = follow(&id, &before, &players, &quiet);
                    if app == id {
                        Some(current)
                    } else {
                        of(app)
                    }
                });
                // Without news of sessions they are the ones they were, whatever object Windows hands out for them.
                let same = matches!((&watch, &chosen), (Some(w), Some(c)) if w.session == *c || !news.sessions && !turn && name(c) == before);
                if !same {
                    key += 1;
                    song = Default::default();
                    watch = chosen.and_then(|c| Watch::new(c, &own).ok());
                    news.song = true;
                }
            }
            if let Some(w) = &watch {
                let s = &w.session;
                let _ = match wish {
                    Some(Cmd::Toggle) => s.TryTogglePlayPauseAsync().map(|_| ()),
                    Some(Cmd::Next) => s.TrySkipNextAsync().map(|_| ()),
                    Some(Cmd::Prev) => s.TrySkipPreviousAsync().map(|_| ()),
                    _ => Ok(()),
                };
                if !(news.song || again || song.0.is_empty()) && song.2.is_none() {
                    (news.song, again) = (true, true);
                }
                if news.song {
                    if let Ok(p) = answer(s.TryGetMediaPropertiesAsync()) {
                        let title = p.Title().map(|t| t.to_string()).unwrap_or_default();
                        let artist = p.Artist().map(|t| t.to_string()).unwrap_or_default();
                        let new = p.Thumbnail().ok().and_then(|t| cover(&t));
                        // Keep the same picture object when nothing changed, so nothing is redrawn.
                        let keep = song.0 == title && song.1 == artist && song.2.as_deref() == new.as_ref();
                        if !keep {
                            if song.0 != title || song.1 != artist {
                                key += 1;
                            }
                            again &= song.0 == title && song.1 == artist;
                            song = (title, artist, new.map(Arc::new));
                        }
                    }
                }
            } else {
                song = Default::default();
            }
            let cmd = wish.unwrap_or(Cmd::Changed);
            if matches!(cmd, Cmd::Seek(..) | Cmd::Next | Cmd::Prev | Cmd::Source(_) | Cmd::Panel(false)) {
                clock = None;
            }
            let mut now = watch.as_ref().and_then(|w| read(&w.session, &song, &all, key, cmd, &mut clock).ok()).filter(|t| !t.title.is_empty());
            let mut poll = None;
            let mut waiting = false;
            let mut force = matches!(cmd, Cmd::Seek(..) | Cmd::Like(..));
            if let Some(track) = now.as_mut().filter(|t| t.app.eq_ignore_ascii_case(yandex::APP)) {
                if panel && (track.playing || matches!(cmd, Cmd::Like(..) | Cmd::Seek(..))) {
                    poll = Some(Duration::from_secs(2));
                }
                if panel && reader.is_none() {
                    reader = yandex::Reader::new();
                }
                if let Some(reader) = &mut reader {
                    if panel {
                        force |= reader.seeking();
                        reader.update(track, cmd, &mut inbox);
                        if let Cmd::Seek(k, pos) = cmd {
                            if k == key && reader.confirming_seek() {
                                clock = Some(SeekClock::new(key, pos, track.playing, Instant::now()));
                            }
                        }
                        // Don't send the old clock over a newer local preview.
                        waiting = reader.seeking() || (!track.can_like && reader.confirming_like(key, true)) || (force && inbox.seek_replaced(key));
                    } else if reader.confirming_like(key, false) {
                        // Finish a queued second click even if the player card just closed.
                        // Keep the hidden card free of app-specific controls.
                        reader.update(&mut track.clone(), Cmd::Panel(false), &mut inbox);
                    }
                    if waiting {
                        // Keep servicing new commands while the player's clock catches up.
                        poll = Some(Duration::from_millis(60));
                    } else if reader.confirming_like(key, panel) {
                        poll = Some(Duration::from_millis(100));
                    }
                }
                if !panel && poll.is_none() {
                    reader = reader.and_then(|r| r.on_close(key));
                }
            } else {
                reader = None;
            }
            // Correct only the display clock. The Store reader must see the
            // original time when deciding whether a seek needs a retry.
            if !waiting {
                if let (Some(guard), Some(t)) = (&mut clock, &mut now) {
                    if let Some((pos, left)) = guard.sample(t.key, t.position, t.playing, t.at) {
                        t.position = pos;
                        poll = Some(poll.map_or(left, |delay| delay.min(left)));
                    } else {
                        clock = None;
                        force = true;
                    }
                } else {
                    clock = None;
                }
            }
            // Hold the preview until confirmed. A refusal must replace it even
            // when the clock hasn't moved since our last message.
            if !waiting && (now != last || force) {
                last = now.clone();
                post(now);
            }
            let Some(next) = inbox.next(poll) else { break };
            (news, wish) = next;
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_quiet_player_leaves_the_place_to_another() {
        let player = |app: &str, playing| Player { key: 0, app: app.into(), playing, can_play_pause: true, can_prev: true, can_next: true };
        let quiet = ["video".to_string()];
        let both = [player("video", true), player("songs", true)];
        assert_eq!(follow("video", "", &both, &[]), "video");
        assert_eq!(follow("video", "", &both, &quiet), "songs");
        assert_eq!(follow("songs", "", &both, &quiet), "songs");
        // Paused, it stays until something else plays.
        let paused = [player("video", true), player("songs", false), player("radio", false)];
        assert_eq!(follow("video", "songs", &paused, &quiet), "songs");
        assert_eq!(follow("video", "", &paused, &quiet), "video");
    }
    #[test]
    fn a_player_is_found_by_its_name_only_if_that_is_its_own() {
        let name = |s: &(i32, &str)| s.1.to_string();
        let all = [(1, "browser"), (2, "browser"), (3, "songs")];
        assert_eq!(place(&all, &(2, "browser"), "browser", name), Some(1));
        assert_eq!(place(&all, &(7, "songs"), "songs", name), Some(2));
        assert_eq!(place(&all, &(7, "browser"), "browser", name), None);
        assert_eq!(place(&all, &(7, "radio"), "radio", name), None);
    }
    #[test]
    fn news_come_together_and_wishes_at_once() {
        let (tx, rx) = channel();
        let mut inbox = Inbox { rx, queued: VecDeque::new() };
        [Cmd::Players, Cmd::Changed, Cmd::Song, Cmd::Changed].iter().for_each(|c| tx.send(*c).unwrap());
        assert_eq!(gather(Cmd::Changed, &mut inbox), (News { players: true, song: true, sessions: false }, None));
        [Cmd::Toggle, Cmd::Changed].iter().for_each(|c| tx.send(*c).unwrap());
        assert_eq!(gather(Cmd::Sessions, &mut inbox), (News { sessions: true, ..Default::default() }, Some(Cmd::Toggle)));
        assert_eq!(inbox.rx.try_recv(), Ok(Cmd::Changed), "what came later is still there");
    }
    #[test]
    fn only_the_last_seek_survives_without_losing_other_commands() {
        let (tx, rx) = channel();
        let mut inbox = Inbox { rx, queued: VecDeque::new() };
        for cmd in [Cmd::PrepareSeek(1), Cmd::Seek(1, 15.), Cmd::Changed, Cmd::Players, Cmd::Like(1, Some(false)), Cmd::PrepareSeek(1), Cmd::Seek(1, 90.)] {
            tx.send(cmd).unwrap();
        }
        drop(tx);
        assert_eq!(inbox.next(None), Some((News { players: true, ..Default::default() }, Some(Cmd::Like(1, Some(false))))));
        assert_eq!(inbox.next(None), Some((News::default(), Some(Cmd::Seek(1, 90.)))));
        assert_eq!(inbox.next(None), None);
    }

    #[test]
    fn an_in_flight_seek_can_be_cancelled_before_the_click() {
        let (tx, rx) = channel();
        let mut inbox = Inbox { rx, queued: VecDeque::new() };
        tx.send(Cmd::Seek(2, 20.)).unwrap();
        assert!(!inbox.seek_replaced(1));
        tx.send(Cmd::PrepareSeek(1)).unwrap();
        assert!(inbox.seek_replaced(1));
        tx.send(Cmd::Panel(false)).unwrap();
        assert!(inbox.seek_replaced(2));
        assert_eq!(inbox.next(None), Some((News::default(), Some(Cmd::Panel(false)))));
    }
}
