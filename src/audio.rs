//! Playback through Windows.Media.Playback.MediaPlayer (MP3, AAC, HE-AAC and HLS without bundled
//! codecs), which also provides the system media overlay and the keyboard media keys.
//!
//! One worker thread owns the player. The UI and the WinRT event handlers only send it messages,
//! so nothing here can block the UI and no handler ever runs under a lock.
use crate::live::{self, Download};
use crate::stations::Station;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::core::{Ref, Result, HSTRING};
use windows::Foundation::{TypedEventHandler, Uri};
use windows::Media::Core::{MediaSource, MediaSourceState};
use windows::Media::MediaPlaybackType;
use windows::Media::Playback::{
    IMediaPlaybackSource, MediaCommandEnablingRule,
    MediaPlaybackCommandManagerNextReceivedEventArgs as NextArgs,
    MediaPlaybackCommandManagerPauseReceivedEventArgs as PauseArgs,
    MediaPlaybackCommandManagerPlayReceivedEventArgs as PlayArgs,
    MediaPlaybackCommandManagerPreviousReceivedEventArgs as PreviousArgs, MediaPlaybackItem,
    MediaPlaybackState, MediaPlayer, MediaPlayerAudioCategory,
};

/// Some servers need more than 20 s to answer.
const OPEN_TIMEOUT: Duration = Duration::from_secs(30);
/// Waits before the automatic reconnects of a stream that dropped.
const RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(5)];
/// Long enough to hear, short enough that the buttons still feel immediate.
const FADE_IN: Duration = Duration::from_millis(900);
pub const FADE_OUT: Duration = Duration::from_millis(450);
const FADE_STEP: Duration = Duration::from_millis(15);
/// Skipping quickly through stations opens at most one stream per this time.
const OPEN_GAP: Duration = Duration::from_secs(1);
/// A Windows media call that takes longer counts as hung.
const HUNG: Duration = Duration::from_secs(10);
/// After playing this long a new drop gets its reconnects again.
const STABLE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Stopped,
    Opening,
    Buffering,
    Playing,
    Paused,
    /// Could not open, or a running stream died. Stays until the next play(), toggle() or stop().
    Error,
}

/// Next/Previous pressed on the media keys or the system overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaCommand {
    Next,
    Previous,
}

enum Msg {
    Play(u64, Station),
    Stop(u64),
    Toggle,
    Resume,
    Pause,
    Volume(f32),
    Muted(bool),
    Title(Option<String>),
    /// Text inside the stream of the numbered open(), whose sound is about to play.
    StreamTitle(u64, String),
    /// A connection made for the numbered open(); None leaves the address to Windows.
    Connected(u64, Option<(MediaSource, Download)>),
    /// The player or its source changed state.
    Check,
    Failed,
    Ended,
    Quit,
    #[cfg(test)]
    Position(Sender<Duration>),
    #[cfg(test)]
    Level(Sender<f64>),
}

struct Shared {
    state: PlayState,
    /// Counts play() and stop(). The worker may publish only once it has reached the latest
    /// one, so a station the user already left cannot touch the state.
    request: u64,
    commands: VecDeque<MediaCommand>,
    /// Latest text inside the stream of this request, until the UI takes it.
    stream_title: Option<String>,
    /// Since when the worker has been inside one step; None while it waits for messages.
    busy_since: Option<Instant>,
}

impl Shared {
    /// The worker's own timers cannot fire while Windows blocks it, so the UI side checks.
    fn visible_state(&self) -> PlayState {
        let hung = self.busy_since.is_some_and(|since| since.elapsed() > HUNG);
        match self.state {
            PlayState::Opening | PlayState::Buffering | PlayState::Playing if hung => {
                PlayState::Error
            }
            state => state,
        }
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Player {
    shared: Arc<Mutex<Shared>>,
    tx: Sender<Msg>,
}

impl Player {
    /// `wake` runs on a media thread whenever state(), take_command() or take_stream_title() may
    /// have changed.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let shared = Arc::new(Mutex::new(Shared {
            state: PlayState::Stopped,
            request: 0,
            commands: VecDeque::new(),
            stream_title: None,
            busy_since: Some(Instant::now()),
        }));
        let (tx, rx) = channel();
        let (ready_tx, ready_rx) = channel();
        let worker = (shared.clone(), tx.clone(), Arc::new(wake));
        // Created on the worker: this thread stays free for winit to make it an STA.
        std::thread::spawn(move || {
            let (shared, tx, wake) = worker;
            match create_player(&shared, &tx, wake.clone()) {
                Ok(player) => {
                    let _ = ready_tx.send(Ok(()));
                    Worker::new(player, shared, tx, wake).run(rx);
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                }
            }
        });
        // A hung audio service must not keep the window from opening. The player may still come
        // later; until then play() waits in the queue and ends as Error.
        if let Ok(Err(error)) = ready_rx.recv_timeout(Duration::from_secs(2)) {
            return Err(error);
        }
        Ok(Self { shared, tx })
    }

    /// Never blocks; failures surface as PlayState::Error.
    pub fn play(&self, station: &Station) {
        let request = self.request(PlayState::Opening);
        self.send(Msg::Play(request, station.clone()));
    }
    /// Resuming reopens the stream so a live station continues live, not from an old buffer.
    pub fn toggle(&self) {
        self.send(Msg::Toggle);
    }
    pub fn stop(&self) {
        let request = self.request(PlayState::Stopped);
        self.send(Msg::Stop(request));
    }
    /// 0.0..=1.0
    pub fn set_volume(&self, volume: f32) {
        self.send(Msg::Volume(volume));
    }
    pub fn set_muted(&self, muted: bool) {
        self.send(Msg::Muted(muted));
    }
    /// Title shown in the system media overlay.
    pub fn set_title(&self, title: Option<&str>) {
        self.send(Msg::Title(title.map(str::to_owned)));
    }
    pub fn state(&self) -> PlayState {
        lock(&self.shared).visible_state()
    }
    pub fn take_command(&self) -> Option<MediaCommand> {
        lock(&self.shared).commands.pop_front()
    }
    /// What the station says it plays, as sent: an empty text, an advertisement or a song.
    pub fn take_stream_title(&self) -> Option<String> {
        lock(&self.shared).stream_title.take()
    }

    fn request(&self, state: PlayState) -> u64 {
        let mut shared = lock(&self.shared);
        shared.request += 1;
        shared.state = state;
        // It belongs to the station before.
        shared.stream_title = None;
        shared.request
    }

    fn send(&self, msg: Msg) {
        // Fails only when the worker is gone, and then there is nothing left to control.
        let _ = self.tx.send(msg);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.send(Msg::Quit);
    }
}

fn create_player(
    shared: &Arc<Mutex<Shared>>,
    tx: &Sender<Msg>,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Result<MediaPlayer> {
    let player = MediaPlayer::new()?;
    player.SetAudioCategory(MediaPlayerAudioCategory::Media)?;

    let events = tx.clone();
    player.MediaFailed(&TypedEventHandler::new(move |_, _| {
        let _ = events.send(Msg::Failed);
        Ok(())
    }))?;
    let events = tx.clone();
    player.MediaEnded(&TypedEventHandler::new(move |_, _| {
        let _ = events.send(Msg::Ended);
        Ok(())
    }))?;
    let events = tx.clone();
    player
        .PlaybackSession()?
        .PlaybackStateChanged(&TypedEventHandler::new(move |_, _| {
            let _ = events.send(Msg::Check);
            Ok(())
        }))?;

    let manager = player.CommandManager()?;
    // Nothing to show before the first play().
    manager.SetIsEnabled(false)?;
    for behavior in [
        manager.PlayBehavior()?,
        manager.PauseBehavior()?,
        manager.NextBehavior()?,
        manager.PreviousBehavior()?,
    ] {
        behavior.SetEnablingRule(MediaCommandEnablingRule::Always)?;
    }
    // Handled here, otherwise the player would resume the old buffer behind our back.
    let events = tx.clone();
    manager.PlayReceived(&TypedEventHandler::new(
        move |_, args: Ref<'_, PlayArgs>| {
            args.ok()?.SetHandled(true)?;
            let _ = events.send(Msg::Resume);
            Ok(())
        },
    ))?;
    let events = tx.clone();
    manager.PauseReceived(&TypedEventHandler::new(
        move |_, args: Ref<'_, PauseArgs>| {
            args.ok()?.SetHandled(true)?;
            let _ = events.send(Msg::Pause);
            Ok(())
        },
    ))?;
    let push = {
        let shared = shared.clone();
        Arc::new(move |command| {
            lock(&shared).commands.push_back(command);
            wake();
        })
    };
    let next = push.clone();
    manager.NextReceived(&TypedEventHandler::new(
        move |_, args: Ref<'_, NextArgs>| {
            args.ok()?.SetHandled(true)?;
            next(MediaCommand::Next);
            Ok(())
        },
    ))?;
    manager.PreviousReceived(&TypedEventHandler::new(
        move |_, args: Ref<'_, PreviousArgs>| {
            args.ok()?.SetHandled(true)?;
            push(MediaCommand::Previous);
            Ok(())
        },
    ))?;
    Ok(player)
}

/// What the timer does when it fires.
#[derive(Clone, Copy, PartialEq)]
enum Timer {
    /// Opening or buffering took too long.
    GiveUp,
    /// The pause before a reconnect or a quick station change is over.
    Open,
}

/// A running change of the level between silence (0.0) and the user's volume (1.0).
#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    start: Instant,
    length: Duration,
    /// Release the stream once silent; otherwise it is only paused.
    unload: bool,
}

impl Fade {
    fn level(&self, now: Instant) -> f32 {
        let done = now.saturating_duration_since(self.start).as_secs_f32();
        let part = (done / self.length.as_secs_f32().max(0.001)).min(1.0);
        self.from + (self.to - self.from) * part
    }
}

struct Worker {
    player: MediaPlayer,
    shared: Arc<Mutex<Shared>>,
    tx: Sender<Msg>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// The last play() or stop() processed.
    request: u64,
    state: PlayState,
    station: Option<Station>,
    title: Option<String>,
    /// Stays attached to the player until the next one replaces it.
    source: Option<Source>,
    /// The previous source: paused, and attached until the next one replaces it.
    old: Option<Source>,
    /// Counts open(), so a late connection is dropped.
    connection: u64,
    opened_at: Option<Instant>,
    /// When the current source began to play.
    playing_since: Option<Instant>,
    /// The station played at least once since the user asked for it, so a failure is a drop.
    has_played: bool,
    retries: usize,
    timer: Option<(Instant, Timer)>,
    /// The user's volume; the player gets it multiplied by the fade.
    volume: f32,
    level: f32,
    fade: Option<Fade>,
}

impl Worker {
    fn new(
        player: MediaPlayer,
        shared: Arc<Mutex<Shared>>,
        tx: Sender<Msg>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            player,
            shared,
            tx,
            wake,
            request: 0,
            state: PlayState::Stopped,
            station: None,
            title: None,
            source: None,
            old: None,
            connection: 0,
            opened_at: None,
            playing_since: None,
            has_played: false,
            retries: 0,
            timer: None,
            volume: 1.0,
            level: 0.0,
            fade: None,
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            lock(&self.shared).busy_since = None;
            let timer = self.timer.map(|(at, _)| at);
            let step = self.fade.map(|_| Instant::now() + FADE_STEP);
            let msg = match timer.into_iter().chain(step).min() {
                Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            lock(&self.shared).busy_since = Some(Instant::now());
            match msg {
                Ok(Msg::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(msg) => self.handle(msg),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.step_fade();
            if let Some((_, timer)) = self.timer.take_if(|(at, _)| *at <= Instant::now()) {
                match timer {
                    Timer::Open => self.open(),
                    Timer::GiveUp => self.fail(),
                }
            }
        }
        self.unload();
        let _ = self.player.Close();
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Play(request, station) => {
                self.request = request;
                self.station = Some(station);
                self.title = None;
                self.start();
            }
            Msg::Stop(request) => {
                self.request = request;
                self.station = None;
                self.timer = None;
                self.publish(PlayState::Stopped);
                self.fade_out(true);
            }
            Msg::Toggle => match self.state {
                PlayState::Paused | PlayState::Error => self.start(),
                _ => self.pause(),
            },
            Msg::Resume if matches!(self.state, PlayState::Paused | PlayState::Error) => {
                self.start();
            }
            Msg::Resume => {}
            Msg::Pause => self.pause(),
            Msg::Volume(volume) => {
                self.volume = volume.clamp(0.0, 1.0);
                self.set_level(self.level);
            }
            Msg::Muted(muted) => {
                let _ = self.player.SetIsMuted(muted);
            }
            Msg::Title(title) => {
                self.title = title;
                if let Some(source) = &self.source {
                    let _ = self.describe(&source.item);
                }
            }
            Msg::StreamTitle(connection, title) => {
                let mut shared = lock(&self.shared);
                if connection == self.connection && shared.request == self.request {
                    shared.stream_title = Some(title);
                    drop(shared);
                    (self.wake)();
                }
            }
            Msg::Connected(connection, live) => {
                // Dropping a late one ends its download.
                if connection == self.connection && !self.idle() {
                    self.attach(live);
                }
            }
            Msg::Check => self.check(),
            // These events do not say which source they belong to. Only an opened one can end or
            // break while playing; a source that cannot open reports that through its own state.
            Msg::Failed | Msg::Ended => {
                if self.source_state() == Some(MediaSourceState::Opened) {
                    self.fail();
                } else {
                    self.check();
                }
            }
            Msg::Quit => {}
            #[cfg(test)]
            Msg::Position(reply) => {
                let position = self.player.PlaybackSession().and_then(|s| s.Position());
                let _ = reply.send(position.map_or(Duration::ZERO, Into::into));
            }
            #[cfg(test)]
            Msg::Level(reply) => {
                let _ = reply.send(self.player.Volume().unwrap_or(-1.0));
            }
        }
    }

    fn set_level(&mut self, level: f32) {
        self.level = level;
        // Squared, because the ear hears a straight line as a late, sudden change.
        let _ = self.player.SetVolume(f64::from(self.volume * level * level));
    }

    fn step_fade(&mut self) {
        let Some(fade) = self.fade else { return };
        let level = fade.level(Instant::now());
        self.set_level(level);
        if level == fade.to {
            self.fade = None;
            if fade.unload {
                self.unload();
            } else if fade.to == 0.0 {
                let _ = self.player.Pause();
            }
        }
    }

    /// Ends in silence with the player paused, or the stream released. Returns when that is.
    fn fade_out(&mut self, unload: bool) -> Instant {
        // Nothing is heard before the stream plays, so there is nothing to wait for.
        let audible = self.playing_since.is_some() && self.volume > 0.0;
        let from = if audible { self.level } else { 0.0 };
        let (start, length) = (Instant::now(), FADE_OUT.mul_f32(from));
        self.fade = Some(Fade {
            from,
            to: 0.0,
            start,
            length,
            unload,
        });
        self.step_fade();
        start + length
    }

    /// Opens the station on behalf of the user, with all reconnects available again.
    fn start(&mut self) {
        if self.station.is_none() || self.superseded() {
            return;
        }
        self.has_played = false;
        self.retries = 0;
        self.publish(PlayState::Opening);
        // The previous station fades first.
        let silent = self.fade_out(false);
        let next = self.opened_at.map_or(silent, |at| silent.max(at + OPEN_GAP));
        if next > Instant::now() {
            self.timer = Some((next, Timer::Open));
        } else {
            self.open();
        }
    }

    /// True when a newer play() or stop() is already queued.
    fn superseded(&self) -> bool {
        lock(&self.shared).request != self.request
    }

    fn open(&mut self) {
        let _ = self.player.Pause();
        self.fade = None;
        self.set_level(0.0);
        self.old = self.source.take().or(self.old.take());
        self.connection += 1;
        self.playing_since = None;
        self.opened_at = Some(Instant::now());
        self.timer = Some((Instant::now() + OPEN_TIMEOUT, Timer::GiveUp));
        let url = self.station.as_ref().map_or("", |s| s.stream_url.as_str());
        if url.contains(".m3u8") {
            return self.attach(None);
        }
        let (url, connection, tx) = (url.to_owned(), self.connection, self.tx.clone());
        std::thread::spawn(move || {
            let titles = tx.clone();
            let on_title = Box::new(move |title| {
                let _ = titles.send(Msg::StreamTitle(connection, title));
            });
            let _ = tx.send(Msg::Connected(connection, live::open(&url, on_title).ok()));
        });
    }

    fn attach(&mut self, live: Option<(MediaSource, Download)>) {
        match self.load(live) {
            Ok(source) => self.source = Some(source),
            Err(_) => self.fail(),
        }
        close(self.old.take());
        // The source may have changed state before its handler was in place.
        self.check();
    }

    fn load(&self, live: Option<(MediaSource, Download)>) -> Result<Source> {
        let (source, download) = match live {
            Some((source, download)) => (source, Some(download)),
            None => {
                let url = self.station.as_ref().map_or("", |s| s.stream_url.as_str());
                let uri = Uri::CreateUri(&HSTRING::from(url))?;
                (MediaSource::CreateFromUri(&uri)?, None)
            }
        };
        // Measured: with Windows' own reader most streams run dry more often without this.
        self.player.SetRealTimePlayback(download.is_none())?;
        let events = self.tx.clone();
        source.StateChanged(&TypedEventHandler::new(move |_, _| {
            let _ = events.send(Msg::Check);
            Ok(())
        }))?;
        let item = MediaPlaybackItem::Create(&source)?;
        self.describe(&item)?;
        self.show_overlay(true)?;
        self.player.SetSource(&item)?;
        self.player.Play()?;
        Ok(Source {
            source,
            item,
            _download: download,
        })
    }

    /// Fills the system media overlay.
    fn describe(&self, item: &MediaPlaybackItem) -> Result<()> {
        let Some(station) = &self.station else {
            return Ok(());
        };
        let (title, artist) = match &self.title {
            Some(song) => (song, &station.name),
            None => (&station.name, &station.region),
        };
        let properties = item.GetDisplayProperties()?;
        properties.SetType(MediaPlaybackType::Music)?;
        let music = properties.MusicProperties()?;
        music.SetTitle(&HSTRING::from(title))?;
        music.SetArtist(&HSTRING::from(artist))?;
        item.ApplyDisplayProperties(&properties)
    }

    /// Without this the overlay keeps the last station, with a Play button that does nothing.
    fn show_overlay(&self, show: bool) -> Result<()> {
        self.player.CommandManager()?.SetIsEnabled(show)
    }

    fn unload(&mut self) {
        self.timer = None;
        self.fade = None;
        self.playing_since = None;
        let _ = self.player.SetSource(None::<&IMediaPlaybackSource>);
        let _ = self.show_overlay(false);
        self.connection += 1;
        close(self.source.take());
        close(self.old.take());
    }

    fn pause(&mut self) {
        if matches!(
            self.state,
            PlayState::Opening | PlayState::Buffering | PlayState::Playing
        ) {
            self.timer = None;
            self.publish(PlayState::Paused);
            self.fade_out(false);
        }
    }

    fn source_state(&self) -> Option<MediaSourceState> {
        self.source
            .as_ref()
            .and_then(|s| s.source.State().ok())
    }

    /// True when nothing is open that could play or fail; late events are ignored then.
    fn idle(&self) -> bool {
        matches!(
            self.state,
            PlayState::Paused | PlayState::Error | PlayState::Stopped
        ) || matches!(self.timer, Some((_, Timer::Open)))
    }

    /// Reads the real state instead of trusting the order of the events.
    fn check(&mut self) {
        if self.idle() {
            return;
        }
        match self.source_state() {
            Some(MediaSourceState::Failed) => return self.fail(),
            // Until then the session still describes the previous source.
            Some(MediaSourceState::Opened) => {}
            _ => return,
        }
        match self
            .player
            .PlaybackSession()
            .and_then(|s| s.PlaybackState())
        {
            Ok(MediaPlaybackState::Playing) => {
                self.has_played = true;
                if self.playing_since.is_none() {
                    let start = Instant::now();
                    self.playing_since = Some(start);
                    self.fade = Some(Fade {
                        from: 0.0,
                        to: 1.0,
                        start,
                        length: FADE_IN,
                        unload: false,
                    });
                }
                self.timer = None;
                self.publish(PlayState::Playing);
            }
            Ok(MediaPlaybackState::Buffering) => {
                self.timer
                    .get_or_insert((Instant::now() + OPEN_TIMEOUT, Timer::GiveUp));
                self.publish(PlayState::Buffering);
            }
            _ => {}
        }
    }

    fn fail(&mut self) {
        if self.idle() {
            return;
        }
        if self
            .playing_since
            .take()
            .is_some_and(|since| since.elapsed() > STABLE)
        {
            self.retries = 0;
        }
        match RETRY_DELAYS.get(self.retries) {
            Some(delay) if self.has_played => {
                self.retries += 1;
                self.timer = Some((Instant::now() + *delay, Timer::Open));
                self.publish(PlayState::Buffering);
            }
            _ => {
                self.unload();
                self.publish(PlayState::Error);
            }
        }
    }

    fn publish(&mut self, state: PlayState) {
        self.state = state;
        let mut shared = lock(&self.shared);
        let changed = shared.request == self.request && shared.state != state;
        if changed {
            shared.state = state;
        }
        drop(shared);
        if changed {
            (self.wake)();
        }
    }
}

struct Source {
    source: MediaSource,
    item: MediaPlaybackItem,
    _download: Option<Download>,
}

/// Drops the connection now instead of whenever the last reference goes.
fn close(source: Option<Source>) {
    if let Some(source) = source {
        let _ = source.source.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn station(url: &str) -> Station {
        Station {
            name: "Test".into(),
            stream_url: url.into(),
            region: "Serbia".into(),
        }
    }

    fn player() -> Player {
        let player = Player::new(|| {}).unwrap();
        player.set_muted(true);
        player.set_volume(0.0);
        player
    }

    fn wait(player: &Player, state: PlayState, seconds: u64) {
        let start = Instant::now();
        while player.state() != state {
            let now = player.state();
            assert!(
                start.elapsed().as_secs() < seconds,
                "{now:?} instead of {state:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("{state:?} after {:?}", start.elapsed());
    }

    fn position(player: &Player) -> Duration {
        let (tx, rx) = channel();
        player.send(Msg::Position(tx));
        rx.recv().unwrap()
    }

    fn assert_advances(player: &Player) {
        let start = Instant::now();
        let from = position(player);
        while position(player) < from + Duration::from_secs(1) {
            assert!(start.elapsed().as_secs() < 20, "stuck at {from:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    const MP3: &str = "https://live.coolradio.rs/cool128";
    const AAC: &str = "https://stream.radios.rs:9004/radios3.mp3";
    const HLS: &str = "https://vod-c57.interspace.com/channel_abr/47/playlist.m3u8";

    #[test]
    #[ignore = "network and audio device"]
    fn plays_every_format() {
        std::thread::scope(|scope| {
            for url in [MP3, AAC, HLS] {
                scope.spawn(move || {
                    let player = player();
                    player.play(&station(url));
                    wait(&player, PlayState::Playing, 35);
                    assert_advances(&player);
                    println!("{url} plays");
                });
            }
        });
    }

    /// Samples what the real player is told, every 50 ms.
    fn levels(player: &Player, time: Duration) -> Vec<f64> {
        let start = Instant::now();
        let mut levels = vec![];
        while start.elapsed() < time {
            let (tx, rx) = channel();
            player.send(Msg::Level(tx));
            levels.push(rx.recv().unwrap());
            std::thread::sleep(Duration::from_millis(50));
        }
        println!("{levels:.2?}");
        levels
    }

    #[test]
    #[ignore = "network and audio device"]
    fn fades_on_start_switch_pause_and_stop() {
        let second = Duration::from_millis(1300);
        let player = Player::new(|| {}).unwrap();
        player.set_muted(true);
        player.set_volume(0.5);
        let rises = || {
            wait(&player, PlayState::Playing, 35);
            let up = levels(&player, second);
            assert!(up[0] < 0.1 && up.is_sorted() && *up.last().unwrap() == 0.5);
        };
        let falls = || {
            let down = levels(&player, FADE_OUT + Duration::from_millis(150));
            assert!(down[0] > 0.3 && down.is_sorted_by(|a, b| a >= b));
            assert!(down.iter().any(|l| (0.05..0.3).contains(l)) && *down.last().unwrap() == 0.0);
        };
        player.play(&station(MP3));
        rises();
        player.toggle();
        falls();
        assert_eq!(player.state(), PlayState::Paused);
        player.toggle();
        rises();
        player.play(&station(AAC));
        falls();
        rises();
        player.stop();
        assert_eq!(player.state(), PlayState::Stopped);
        falls();
        // Played again while the last station still fades: it must start, not be released.
        player.play(&station(MP3));
        rises();
        player.stop();
        player.play(&station(MP3));
        rises();
        assert_advances(&player);
    }

    #[test]
    #[ignore = "network and audio device"]
    fn stop_toggle_and_switch() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        let player = Player::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
        player.set_muted(true);
        player.toggle();
        player.play(&station(MP3));
        assert_eq!(player.state(), PlayState::Opening);
        wait(&player, PlayState::Playing, 35);
        player.set_title(Some("Song"));
        player.toggle();
        wait(&player, PlayState::Paused, 2);
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(player.state(), PlayState::Paused);
        player.toggle();
        wait(&player, PlayState::Playing, 35);
        assert_advances(&player);

        // Each request returns at once and only the last station counts.
        let start = Instant::now();
        for url in [AAC, HLS, "http://127.0.0.1:1/", AAC, "not a url", MP3] {
            player.play(&station(url));
            assert_eq!(player.state(), PlayState::Opening);
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(start.elapsed() < Duration::from_secs(1));
        wait(&player, PlayState::Playing, 35);
        assert_advances(&player);

        player.play(&station(AAC));
        player.stop();
        assert_eq!(player.state(), PlayState::Stopped);
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(player.state(), PlayState::Stopped);
        player.toggle();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(player.state(), PlayState::Stopped);
        assert!(wakes.load(Ordering::Relaxed) > 3);
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn dead_urls_become_errors() {
        let player = player();
        for url in ["http://127.0.0.1:1/", "not a url", "https://example.com/"] {
            player.play(&station(url));
            wait(&player, PlayState::Error, 35);
        }
        player.play(&station(MP3));
        wait(&player, PlayState::Playing, 35);
    }

    /// A local server that sends a little audio and hangs up, then refuses to go on.
    #[test]
    #[ignore = "needs an audio device"]
    fn dropped_stream_reconnects_twice() {
        // Two seconds of silence each: 8 kHz 16 bit mono, which Windows reads itself, and MP3.
        let mut wav = b"RIFF\x24\x7d\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\x7d\0\0".to_vec();
        wav.extend([0u8; 32_000]);
        let mut frame = [0u8; 417];
        frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0]);
        reconnects("audio/wav", wav);
        reconnects("audio/mpeg", frame.repeat(77));
    }

    fn reconnects(kind: &'static str, body: Vec<u8>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/live", server.local_addr().unwrap());
        let connections = Arc::new(AtomicUsize::new(0));
        let counter = connections.clone();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let Ok(mut stream) = stream else { return };
                counter.fetch_add(1, Ordering::Relaxed);
                let _ = stream.read(&mut [0; 2048]);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        let player = player();
        player.play(&station(&url));
        wait(&player, PlayState::Playing, 10);
        wait(&player, PlayState::Error, 40);
        let total = connections.load(Ordering::Relaxed);
        println!("{kind}: {total} connections");
        assert!(total >= 3);
    }

    #[test]
    fn fades_reach_their_end_and_reverse_smoothly() {
        let start = Instant::now();
        let fade = |from, to| Fade {
            from,
            to,
            start,
            length: FADE_IN,
            unload: false,
        };
        let up = fade(0.0, 1.0);
        assert_eq!(up.level(start), 0.0);
        assert!((up.level(start + FADE_IN / 2) - 0.5).abs() < 0.01);
        assert_eq!(up.level(start + FADE_IN * 2), 1.0);
        // Stopped halfway: continues down from where it was.
        let down = fade(0.5, 0.0);
        assert_eq!(down.level(start), 0.5);
        assert_eq!(down.level(start + FADE_IN), 0.0);
        let none = Fade {
            length: Duration::ZERO,
            ..fade(0.0, 0.0)
        };
        assert_eq!(none.level(start), 0.0);
    }

    #[test]
    fn a_hung_worker_shows_as_error() {
        let ago = |seconds| Instant::now().checked_sub(Duration::from_secs(seconds));
        let seen = |state, busy_since| {
            let commands = VecDeque::new();
            let shared = Shared {
                state,
                request: 1,
                commands,
                stream_title: None,
                busy_since,
            };
            shared.visible_state()
        };
        assert_eq!(seen(PlayState::Opening, None), PlayState::Opening);
        assert_eq!(seen(PlayState::Opening, ago(5)), PlayState::Opening);
        assert_eq!(seen(PlayState::Opening, ago(11)), PlayState::Error);
        assert_eq!(seen(PlayState::Buffering, ago(11)), PlayState::Error);
        assert_eq!(seen(PlayState::Stopped, ago(11)), PlayState::Stopped);
    }

    /// winit calls OleInitialize on the UI thread and panics when that fails.
    #[test]
    #[ignore = "needs an audio device"]
    fn leaves_the_ui_thread_free_for_sta() {
        #[link(name = "ole32")]
        extern "system" {
            fn OleInitialize(reserved: *const std::ffi::c_void) -> i32;
        }
        let player = player();
        // SAFETY: documented signature, reserved must be null.
        assert_eq!(unsafe { OleInitialize(std::ptr::null()) }, 0);
        player.play(&station(MP3));
        wait(&player, PlayState::Playing, 35);
    }
}
