//! What is playing, from whichever app plays it.
use crate::image::{self, Pixels};
use crate::Post;
use smooth_core::media::SeekClock;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::*;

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
    /// How many apps offer something to play.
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
            && self.key == o.key
            && self.can_like == o.can_like
            && self.liked == o.liked
            && (&self.app, &self.title, &self.artist, self.playing, self.duration, self.can_next, self.can_prev, self.can_seek, self.sources)
                == (&o.app, &o.title, &o.artist, o.playing, o.duration, o.can_next, o.can_prev, o.can_seek, o.sources)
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
    /// Follow the next app that has something to play.
    Other,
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

const TICKS: f64 = 1e7;

fn cover(r: &IRandomAccessStreamReference) -> Option<Pixels> {
    let s = r.OpenReadAsync().ok()?.join().ok()?;
    let n = s.Size().ok()?;
    if n == 0 || n > 20_000_000 {
        return None;
    }
    let rd = DataReader::CreateDataReader(&s.GetInputStreamAt(0).ok()?).ok()?;
    rd.LoadAsync(n as u32).ok()?.join().ok()?;
    let mut b = vec![0u8; n as usize];
    rd.ReadBytes(&mut b).ok()?;
    image::decode(&b, 400).ok()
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

fn read(s: &Session, song: &(String, String, Option<Arc<Pixels>>), sources: usize, key: u64, cmd: Cmd, clock: &mut Option<SeekClock>) -> Result<Track> {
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
        app: s.SourceAppUserModelId()?.to_string(),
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
        sources,
    };
    if let Cmd::Seek(k, pos) = cmd {
        if k == key && track.can_seek && pos.is_finite() {
            let pos = pos.clamp(0.0, duration);
            let ticks = (pos * TICKS) as i64;
            if s.TryChangePlaybackPositionAsync(start.saturating_add(ticks)).and_then(|op| op.join()).unwrap_or(false) {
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
            Cmd::Panel(false) | Cmd::Next | Cmd::Prev | Cmd::Other => true,
            _ => false,
        })
    }

    fn next(&mut self, poll: Option<Duration>) -> Option<Cmd> {
        loop {
            let mut cmd = match (self.queued.pop_front(), poll) {
                (Some(cmd), _) => cmd,
                (None, None) => self.rx.recv().ok()?,
                (None, Some(delay)) => match self.rx.recv_timeout(delay) {
                    Ok(cmd) => cmd,
                    Err(RecvTimeoutError::Timeout) => Cmd::Changed,
                    Err(RecvTimeoutError::Disconnected) => return None,
                },
            };
            // Players announce every change several times over.
            while cmd == Cmd::Changed {
                let Some(next) = self.queued.pop_front().or_else(|| self.rx.try_recv().ok()) else { break };
                cmd = next;
            }
            if let Cmd::PrepareSeek(key) | Cmd::Seek(key, _) = cmd {
                if self.seek_replaced(key) {
                    continue;
                }
            }
            return Some(cmd);
        }
    }
}

pub fn start(post: Post<Option<Track>>, post_players: Post<Vec<Player>>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("media", move || {
        let mut inbox = Inbox { rx, queued: VecDeque::new() };
        let Ok(m) = Manager::RequestAsync().and_then(|a| a.join()) else { return };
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
        let mut picked: Option<String> = None;
        let mut song = (String::new(), String::new(), None);
        let mut last: Option<Track> = None;
        let mut cmd = Cmd::Sessions;
        let mut transports = Vec::new();
        let mut players = Vec::new();
        let mut sequence = 0;
        let mut key = 0;
        let mut panel = false;
        let mut reader: Option<yandex::Reader> = None;
        let mut clock = None;
        let mut all: Vec<Session> = vec![];
        loop {
            if let Cmd::Panel(open) = cmd {
                panel = open;
            }
            if cmd == Cmd::Sessions {
                all = m.GetSessions().map(|v| v.into_iter().collect()).unwrap_or_default();
                // A stale preview click must never control a replacement session.
                transports = all
                    .iter()
                    .filter_map(|s| {
                        sequence += 1;
                        Transport::new(sequence, s.clone(), &own).ok()
                    })
                    .collect();
            }
            if let Cmd::Preview(key, button) = cmd {
                if let Some(p) = transports.iter().find(|p| p.key == key) {
                    let _ = p.press(button);
                }
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Players) {
                let next: Vec<_> = transports.iter().filter_map(|p| p.state().ok()).collect();
                if players != next {
                    players = next;
                    post_players(players.clone());
                }
            }
            let name = |s: &Session| s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
            if cmd == Cmd::Other && all.len() > 1 {
                let at = watch.as_ref().and_then(|w| all.iter().position(|s| name(s) == name(&w.session))).unwrap_or(0);
                picked = Some(name(&all[(at + 1) % all.len()]));
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Other) || watch.is_none() {
                let chosen = picked.as_ref().and_then(|p| all.iter().find(|s| name(s) == *p).cloned()).or_else(|| m.GetCurrentSession().ok());
                let same = matches!((&watch, &chosen), (Some(w), Some(c)) if w.session == *c);
                if !same {
                    watch = chosen.and_then(|c| Watch::new(c, &own).ok());
                    song = Default::default();
                    key += 1;
                    cmd = Cmd::Song;
                }
            }
            if let Some(w) = &watch {
                let s = &w.session;
                let _ = match cmd {
                    Cmd::Toggle => s.TryTogglePlayPauseAsync().map(|_| ()),
                    Cmd::Next => s.TrySkipNextAsync().map(|_| ()),
                    Cmd::Prev => s.TrySkipPreviousAsync().map(|_| ()),
                    _ => Ok(()),
                };
                if cmd == Cmd::Song {
                    if let Ok(p) = s.TryGetMediaPropertiesAsync().and_then(|a| a.join()) {
                        let title = p.Title().map(|t| t.to_string()).unwrap_or_default();
                        let artist = p.Artist().map(|t| t.to_string()).unwrap_or_default();
                        let new = p.Thumbnail().ok().and_then(|t| cover(&t));
                        // Keep the same picture object when nothing changed, so nothing is redrawn.
                        let keep = song.0 == title && song.1 == artist && song.2.as_deref() == new.as_ref();
                        if !keep {
                            if song.0 != title || song.1 != artist {
                                key += 1;
                            }
                            song = (title, artist, new.map(Arc::new));
                        }
                    }
                }
            } else {
                song = Default::default();
            }
            if matches!(cmd, Cmd::Seek(..) | Cmd::Next | Cmd::Prev | Cmd::Other | Cmd::Panel(false)) {
                clock = None;
            }
            let mut now = watch.as_ref().and_then(|w| read(&w.session, &song, all.len(), key, cmd, &mut clock).ok()).filter(|t| !t.title.is_empty());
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
                        // Finish a queued second click even if Home just closed.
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
            // original time when deciding whether a missed click needs a retry.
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
            cmd = next;
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_seek_survives_without_losing_other_commands() {
        let (tx, rx) = channel();
        let mut inbox = Inbox { rx, queued: VecDeque::new() };
        for cmd in [Cmd::PrepareSeek(1), Cmd::Seek(1, 15.), Cmd::Changed, Cmd::Players, Cmd::Like(1, Some(false)), Cmd::PrepareSeek(1), Cmd::Seek(1, 90.)] {
            tx.send(cmd).unwrap();
        }
        drop(tx);
        assert_eq!(inbox.next(None), Some(Cmd::Players));
        assert_eq!(inbox.next(None), Some(Cmd::Like(1, Some(false))));
        assert_eq!(inbox.next(None), Some(Cmd::Seek(1, 90.)));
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
        assert_eq!(inbox.next(None), Some(Cmd::Panel(false)));
    }
}
