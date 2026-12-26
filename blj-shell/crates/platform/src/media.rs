//! What is playing, from whichever app plays it.
use crate::image::{self, Pixels};
use crate::Post;
use blj_shell_core::color::{album_palette_bgra, Color, DEFAULT_WAVE_PALETTE};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Media::MediaPlaybackAutoRepeatMode;
use windows::Storage::Streams::*;

type Session = GlobalSystemMediaTransportControlsSession;
type Manager = GlobalSystemMediaTransportControlsSessionManager;

#[derive(Clone, Debug)]
pub struct Track {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<Arc<Pixels>>,
    pub playing: bool,
    /// Seconds at the moment `at`.
    pub position: f64,
    pub duration: f64,
    pub at: Instant,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    pub shuffle: Option<bool>,
    /// 0 = Off, 1 = All, 2 = Track.
    pub repeat: u8,
    pub can_shuffle: bool,
    pub can_repeat: bool,
    /// How many apps offer something to play.
    pub sources: usize,
}
impl Track {
    pub fn now(&self) -> f64 {
        let p = self.position + if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 };
        if self.duration > 0.0 {
            p.min(self.duration)
        } else {
            p
        }
    }

    pub fn is_spotify(&self) -> bool {
        self.app.to_ascii_lowercase().contains("spotify")
    }
}
impl PartialEq for Track {
    fn eq(&self, o: &Self) -> bool {
        let same_cover = match (&self.cover, &o.cover) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same_cover
            && (&self.app, &self.title, &self.artist, &self.album, self.playing, self.duration)
                == (&o.app, &o.title, &o.artist, &o.album, o.playing, o.duration)
            && (self.can_next, self.can_prev, self.can_seek, self.shuffle, self.repeat, self.can_shuffle, self.can_repeat, self.sources)
                == (o.can_next, o.can_prev, o.can_seek, o.shuffle, o.repeat, o.can_shuffle, o.can_repeat, o.sources)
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
    Seek(f64),
    ToggleShuffle,
    CycleRepeat,
    OpenPlayer,
    /// Follow the next app that has something to play.
    Other,
    /// Explicitly select a session by its `Player::key`.
    Select(u64),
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

fn palette_cache() -> &'static Mutex<Vec<(Weak<Pixels>, [Color; 3])>> {
    static CACHE: OnceLock<Mutex<Vec<(Weak<Pixels>, [Color; 3])>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

fn cache_palette(cover: &Arc<Pixels>) -> [Color; 3] {
    let weak = Arc::downgrade(cover);
    if let Ok(mut guard) = palette_cache().lock() {
        guard.retain(|(w, _)| w.strong_count() > 0);
        if let Some((_, pal)) = guard.iter().find(|(w, _)| Weak::ptr_eq(w, &weak)) {
            return *pal;
        }
        let pal = album_palette_bgra(&cover.bgra);
        if guard.len() >= 8 {
            guard.remove(0);
        }
        guard.push((weak, pal));
        return pal;
    }
    album_palette_bgra(&cover.bgra)
}

/// Returns the cached 3-color vivid palette for an album cover, or `DEFAULT_WAVE_PALETTE` if absent.
pub fn cover_palette(cover: Option<&Arc<Pixels>>) -> [Color; 3] {
    cover.map(cache_palette).unwrap_or(DEFAULT_WAVE_PALETTE)
}

/// Returns the cached 3-color vivid palette for the given track's artwork, or `DEFAULT_WAVE_PALETTE`.
pub fn track_palette(track: Option<&Track>) -> [Color; 3] {
    cover_palette(track.and_then(|t| t.cover.as_ref()))
}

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

/// Launch a URI or shell target using the Windows `"open"` verb.
pub fn launch_uri(uri: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe {
        let _ = ShellExecuteW(None, w!("open"), &HSTRING::from(uri), None, None, SW_SHOWNORMAL);
    }
}

fn read(s: &Session, song: &(String, String, String, Option<Arc<Pixels>>), sources: usize) -> Result<Track> {
    let i = s.GetPlaybackInfo()?;
    let c = i.Controls()?;
    let t = s.GetTimelineProperties()?;
    let playing = i.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let end = t.EndTime()?.Duration as f64 / TICKS - t.StartTime()?.Duration as f64 / TICKS;
    // The position is as old as its timestamp says.
    let stamp = t.LastUpdatedTime()?.UniversalTime as f64 / TICKS - 11_644_473_600.0;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let age = if playing && stamp > 1e9 { (now - stamp).clamp(0.0, 6.0 * 3600.0) } else { 0.0 };
    let shuffle = i.IsShuffleActive().ok().and_then(|r| r.Value().ok());
    let repeat = match i.AutoRepeatMode().ok().and_then(|r| r.Value().ok()) {
        Some(MediaPlaybackAutoRepeatMode::List) => 1,
        Some(MediaPlaybackAutoRepeatMode::Track) => 2,
        _ => 0,
    };
    Ok(Track {
        app: s.SourceAppUserModelId()?.to_string(),
        title: song.0.clone(),
        artist: song.1.clone(),
        album: song.2.clone(),
        cover: song.3.clone(),
        playing,
        position: (t.Position()?.Duration as f64 / TICKS + age).max(0.0),
        duration: end.max(0.0),
        at: Instant::now(),
        can_next: c.IsNextEnabled()?,
        can_prev: c.IsPreviousEnabled()?,
        can_seek: c.IsPlaybackPositionEnabled()? && end > 0.0,
        shuffle,
        repeat,
        can_shuffle: c.IsShuffleEnabled()?,
        can_repeat: c.IsRepeatEnabled()?,
        sources,
    })
}

fn is_spotify_app(app: &str) -> bool {
    app.as_bytes().windows(7).any(|w| w.eq_ignore_ascii_case(b"spotify"))
}

/// Select the best SMTC session index from `(app_id, is_playing)` pairs.
///
/// Order:
/// 1. Explicit `picked` session if present.
/// 2. Playing Spotify.
/// 3. Playing `current_app` (tie-breaker among multiple playing non-Spotify sessions).
/// 4. Any playing session.
/// 5. Paused Spotify.
/// 6. `current_app` if present, else `0`.
pub fn select_session_index(sessions: &[(&str, bool)], picked: Option<&str>, current_app: Option<&str>) -> Option<usize> {
    if sessions.is_empty() {
        return None;
    }
    if let Some(p) = picked {
        if let Some(i) = sessions.iter().position(|(app, _)| app.eq_ignore_ascii_case(p)) {
            return Some(i);
        }
    }
    if let Some(i) = sessions.iter().position(|(app, playing)| *playing && is_spotify_app(app)) {
        return Some(i);
    }
    if let Some(cur) = current_app {
        if let Some(i) = sessions.iter().position(|(app, playing)| *playing && app.eq_ignore_ascii_case(cur)) {
            return Some(i);
        }
    }
    if let Some(i) = sessions.iter().position(|(_, playing)| *playing) {
        return Some(i);
    }
    if let Some(i) = sessions.iter().position(|(app, _)| is_spotify_app(app)) {
        return Some(i);
    }
    if let Some(cur) = current_app {
        if let Some(i) = sessions.iter().position(|(app, _)| app.eq_ignore_ascii_case(cur)) {
            return Some(i);
        }
    }
    Some(0)
}

/// Returns `true` when an explicit `picked` override should be cleared:
/// either `picked` transitioned from playing -> paused while another session is currently playing,
/// or `picked` is paused and another session transitioned from paused/absent -> playing.
/// Preserves explicit `Cmd::Select` on an already-paused session when no other session newly started playing.
fn should_clear_picked(picked_app: &str, old_players: &[Player], new_players: &[Player]) -> bool {
    let picked_now_paused = new_players.iter().find(|p| p.app.eq_ignore_ascii_case(picked_app)).is_some_and(|p| !p.playing);
    if !picked_now_paused {
        return false;
    }
    let picked_was_playing = old_players.iter().find(|p| p.app.eq_ignore_ascii_case(picked_app)).is_some_and(|p| p.playing);
    let other_now_playing = new_players.iter().any(|p| p.playing && !p.app.eq_ignore_ascii_case(picked_app));
    let other_started_playing = new_players.iter().any(|p| {
        p.playing
            && !p.app.eq_ignore_ascii_case(picked_app)
            && !old_players.iter().any(|old| old.app.eq_ignore_ascii_case(&p.app) && old.playing)
    });
    (picked_was_playing && other_now_playing) || other_started_playing
}

pub fn start(post: Post<Option<Track>>, post_players: Post<Vec<Player>>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("media", move || {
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
        let mut song: (String, String, String, Option<Arc<Pixels>>) = Default::default();
        let mut last: Option<Track> = None;
        let mut cmd = Cmd::Sessions;
        let mut transports = Vec::new();
        let mut players: Vec<Player> = Vec::new();
        let mut session_states: Vec<(String, bool)> = Vec::new();
        let mut sequence = 0;
        let mut all: Vec<Session> = vec![];
        let name = |s: &Session| s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
        loop {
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
                if let Some(p) = picked.as_deref() {
                    if !transports.iter().any(|t| t.app.eq_ignore_ascii_case(p)) {
                        picked = None;
                    }
                }
            }
            if let Cmd::Preview(key, button) = cmd {
                if let Some(p) = transports.iter().find(|p| p.key == key) {
                    let _ = p.press(button);
                }
            }
            if let Cmd::Select(key) = cmd {
                if let Some(p) = transports.iter().find(|p| p.key == key) {
                    picked = Some(p.app.clone());
                }
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Players) {
                let next: Vec<_> = transports.iter().filter_map(|p| p.state().ok()).collect();
                if let Some(picked_app) = picked.as_deref() {
                    if should_clear_picked(picked_app, &players, &next) {
                        picked = None;
                    }
                }
                if players != next {
                    players = next;
                    post_players(players.clone());
                }
            }
            if cmd == Cmd::Other && all.len() > 1 {
                let at = watch.as_ref().and_then(|w| all.iter().position(|s| name(s).eq_ignore_ascii_case(&name(&w.session)))).unwrap_or(0);
                picked = Some(name(&all[(at + 1) % all.len()]));
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Other | Cmd::Select(_) | Cmd::Players) || watch.is_none() {
                session_states.clear();
                for s in &all {
                    let app = name(s);
                    let playing = players
                        .iter()
                        .find(|p| p.app.eq_ignore_ascii_case(&app))
                        .map(|p| p.playing)
                        .unwrap_or_else(|| {
                            s.GetPlaybackInfo()
                                .and_then(|i| i.PlaybackStatus())
                                .is_ok_and(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                        });
                    session_states.push((app, playing));
                }
                let current_app = m.GetCurrentSession().ok().map(|s| name(&s));
                let chosen = {
                    let refs: Vec<(&str, bool)> = session_states.iter().map(|(a, p)| (a.as_str(), *p)).collect();
                    select_session_index(&refs, picked.as_deref(), current_app.as_deref())
                        .and_then(|idx| all.get(idx).cloned())
                };
                let same = matches!((&watch, &chosen), (Some(w), Some(c)) if w.session == *c);
                if !same {
                    watch = chosen.and_then(|c| Watch::new(c, &own).ok());
                    cmd = Cmd::Song;
                }
            }
            if let Some(w) = &watch {
                let s = &w.session;
                let _ = match cmd {
                    Cmd::Toggle => s.TryTogglePlayPauseAsync().map(|_| ()),
                    Cmd::Next => s.TrySkipNextAsync().map(|_| ()),
                    Cmd::Prev => s.TrySkipPreviousAsync().map(|_| ()),
                    Cmd::Seek(t) => s.TryChangePlaybackPositionAsync((t * TICKS) as i64).map(|_| ()),
                    Cmd::ToggleShuffle => {
                        let cur_shuffle = s
                            .GetPlaybackInfo()
                            .ok()
                            .and_then(|i| i.IsShuffleActive().ok())
                            .and_then(|r| r.Value().ok())
                            .unwrap_or(false);
                        s.TryChangeShuffleActiveAsync(!cur_shuffle).map(|_| ())
                    }
                    Cmd::CycleRepeat => {
                        let cur = s
                            .GetPlaybackInfo()
                            .ok()
                            .and_then(|i| i.AutoRepeatMode().ok())
                            .and_then(|r| r.Value().ok())
                            .unwrap_or(MediaPlaybackAutoRepeatMode::None);
                        let next = match cur {
                            MediaPlaybackAutoRepeatMode::None => MediaPlaybackAutoRepeatMode::List,
                            MediaPlaybackAutoRepeatMode::List => MediaPlaybackAutoRepeatMode::Track,
                            _ => MediaPlaybackAutoRepeatMode::None,
                        };
                        s.TryChangeAutoRepeatModeAsync(next).map(|_| ())
                    }
                    Cmd::OpenPlayer => {
                        let app = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
                        if app.to_ascii_lowercase().contains("spotify") {
                            launch_uri("spotify:");
                        } else if !app.is_empty() && !crate::util::open(&app) {
                            launch_uri(&format!("shell:AppsFolder\\{app}"));
                        }
                        Ok(())
                    }
                    _ => Ok(()),
                };
                if cmd == Cmd::Song {
                    if let Ok(p) = s.TryGetMediaPropertiesAsync().and_then(|a| a.join()) {
                        let title = p.Title().map(|t| t.to_string()).unwrap_or_default();
                        let artist = p.Artist().map(|t| t.to_string()).unwrap_or_default();
                        let album = p.AlbumTitle().map(|t| t.to_string()).unwrap_or_default();
                        let new = p.Thumbnail().ok().and_then(|t| cover(&t));
                        // Keep the same picture object when nothing changed, so nothing is redrawn.
                        let keep = song.0 == title && song.1 == artist && song.2 == album && song.3.as_deref() == new.as_ref();
                        if !keep {
                            let arc = new.map(|p| {
                                let a = Arc::new(p);
                                let _ = cache_palette(&a);
                                a
                            });
                            song = (title, artist, album, arc);
                        }
                    }
                }
            } else {
                song = Default::default();
            }
            let now = watch.as_ref().and_then(|w| read(&w.session, &song, all.len()).ok()).filter(|t| !t.title.is_empty());
            if now != last {
                last = now.clone();
                post(now);
            }
            cmd = match rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            };
            // Players announce every change several times over.
            while cmd == Cmd::Changed {
                match rx.try_recv() {
                    Ok(c) => cmd = c,
                    Err(_) => break,
                }
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_palette_caches_and_preserves_rgb() {
        assert_eq!(cover_palette(None), DEFAULT_WAVE_PALETTE);
        // Premultiplied BGRA pixels: Red (#EF4444 -> BGRA [0x44, 0x44, 0xEF, 0xFF])
        let mut bgra = Vec::new();
        bgra.extend([0x44, 0x44, 0xEF, 255].repeat(32));
        bgra.extend([0xF6, 0x82, 0x3B, 255].repeat(24));
        bgra.extend([0x5E, 0xC5, 0x22, 255].repeat(16));
        let px = Arc::new(Pixels { w: 9, h: 8, bgra });
        let first = cover_palette(Some(&px));
        let second = cover_palette(Some(&px));
        assert_eq!(first, second);
        assert!(first[0].r > first[0].b, "expected red dominant without R/B swap, got {:?}", first[0]);
    }

    #[test]
    fn session_priority_prefers_playing_spotify_then_any_playing_then_paused_spotify() {
        assert_eq!(select_session_index(&[], None, None), None);

        // Playing Spotify beats paused PotPlayer even when PotPlayer is current_app.
        let s = [("PotPlayerMini64.exe", false), ("Spotify.exe", true)];
        assert_eq!(select_session_index(&s, None, Some("PotPlayerMini64.exe")), Some(1));

        // Playing Spotify beats other playing apps (e.g. Chrome/PotPlayer).
        let s = [("chrome.exe", true), ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", true)];
        assert_eq!(select_session_index(&s, None, Some("chrome.exe")), Some(1));

        // Any playing app beats paused Spotify and paused PotPlayer.
        let s = [("Spotify.exe", false), ("PotPlayerMini64.exe", true)];
        assert_eq!(select_session_index(&s, None, Some("Spotify.exe")), Some(1));

        // Paused Spotify beats paused PotPlayer when nothing is playing.
        let s = [("PotPlayerMini64.exe", false), ("Spotify.exe", false)];
        assert_eq!(select_session_index(&s, None, Some("PotPlayerMini64.exe")), Some(1));

        // Explicit picked selection overrides automatic priority when user chooses it.
        let s = [("PotPlayerMini64.exe", false), ("Spotify.exe", true)];
        assert_eq!(select_session_index(&s, Some("PotPlayerMini64.exe"), None), Some(0));

        // Falls back to current_app when no Spotify and nothing is playing.
        let s = [("chrome.exe", false), ("PotPlayerMini64.exe", false)];
        assert_eq!(select_session_index(&s, None, Some("PotPlayerMini64.exe")), Some(1));

        // Disappeared picked session falls back to playing Spotify > playing other > paused Spotify.
        let s = [("PotPlayerMini64.exe", false), ("vlc.exe", true), ("Spotify.exe", true)];
        assert_eq!(select_session_index(&s, Some("GonePlayer.exe"), None), Some(2));
        // Case-insensitive picked match.
        assert_eq!(select_session_index(&s, Some("POTPLAYERMINI64.EXE"), None), Some(0));
        // Multiple playing non-Spotify sessions prefer playing current_app, then fall back to first playing.
        let s2 = [("PotPlayerMini64.exe", false), ("vlc.exe", true), ("chrome.exe", true)];
        assert_eq!(select_session_index(&s2, None, Some("chrome.exe")), Some(2));
        assert_eq!(select_session_index(&s2, None, Some("CHROME.EXE")), Some(2));
        // Paused current_app still loses to any playing session.
        assert_eq!(select_session_index(&s2, None, Some("PotPlayerMini64.exe")), Some(1));
        assert_eq!(select_session_index(&s2, None, None), Some(1));
    }

    #[test]
    fn picked_clears_on_pause_while_other_plays_and_matches_case_insensitively() {
        let p = |key, app: &str, playing| Player {
            key,
            app: app.into(),
            playing,
            can_play_pause: true,
            can_prev: true,
            can_next: true,
        };

        // Case-insensitive: picked transitions playing -> paused while another session is already playing -> clear.
        let old = [p(1, "Spotify.exe", true), p(2, "PotPlayerMini64.exe", true)];
        let next = [p(1, "Spotify.exe", true), p(2, "PotPlayerMini64.exe", false)];
        assert!(should_clear_picked("POTPLAYERMINI64.EXE", &old, &next));

        // Explicit selection of an already-paused session while another is already playing -> preserved.
        let old_paused = [p(1, "Spotify.exe", true), p(2, "PotPlayerMini64.exe", false)];
        let next_still_paused = [p(1, "Spotify.exe", true), p(2, "PotPlayerMini64.exe", false)];
        assert!(!should_clear_picked("PotPlayerMini64.exe", &old_paused, &next_still_paused));

        // Paused picked session cleared when another session transitions from paused -> playing.
        let old_both_paused = [p(1, "Spotify.exe", false), p(2, "PotPlayerMini64.exe", false)];
        let next_other_started = [p(1, "Spotify.exe", true), p(2, "PotPlayerMini64.exe", false)];
        assert!(should_clear_picked("potplayermini64.exe", &old_both_paused, &next_other_started));

        // Still playing picked session is never cleared.
        assert!(!should_clear_picked("PotPlayerMini64.exe", &old, &old));
    }
}
