//! Application state. Views and shortcuts both produce `Action`s; only `apply` changes state.
use crate::audio::{self, MediaCommand, PlayState, Player};
use crate::keys::{self, Dir, Filter, Focus};
use crate::l10n::L10n;
use crate::now_playing::TitleSources;
use crate::prefs::{self, Prefs};
use crate::stations::{self, Station, REGIONS};
use crate::theme::{Design, Theme};
use crate::update::{self, Update};
use eframe::egui::{self, Event, FocusDirection, Id, Key, ViewportCommand};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Stations,
    Regions,
    Favorites,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    Help,
    Sleep,
    Privacy,
    Terms,
    Update,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateState {
    Idle,
    Checking,
    /// Percent.
    Downloading(u8),
    /// The verified installer.
    Ready(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    PlayPause,
    Stop,
    /// Stream URL. The station that already plays opens the player instead.
    Play(String),
    Step(isize),
    VolumeBy(f32),
    SetVolume(f32),
    Mute,
    /// None: the selected station while a list is on screen, else the current one.
    Favorite(Option<String>),
    Move(Dir),
    PlaySelected,
    /// From the search field to the first result.
    ToResults,
    FocusSearch,
    Query(String),
    Back,
    Go(Tab),
    Region(Option<String>),
    OpenPlayer,
    /// Opens the overlay, or closes it when it is the open one.
    Show(Overlay),
    Sleep(Option<u64>),
    SleepClose(bool),
    SetDesign(Design),
    NextDesign,
    LightDark,
    ThemeMode(&'static str),
    Language(&'static str),
    RegionEnabled(&'static str, bool),
    PowerSaving(bool),
    AutoOpen(bool),
    StopX(bool),
    Refresh,
    CheckUpdate,
    InstallUpdate,
    SkipUpdate,
    Fullscreen,
}

enum Msg {
    Stations {
        list: Vec<Station>,
        complete: bool,
        manual: bool,
    },
    Title {
        url: String,
        title: Option<String>,
    },
    TitleSources(TitleSources),
    SaveFailed,
    UpdateChecked {
        result: Result<Option<Update>, ()>,
        manual: bool,
    },
    UpdateProgress(u8),
    UpdateDownloaded(Option<PathBuf>),
}

pub fn search_id() -> Id {
    Id::new("search")
}
pub fn card_id(url: &str) -> Id {
    Id::new(("card", url))
}
pub fn region_id(region: &str) -> Id {
    Id::new(("region", region))
}

const TOAST: Duration = Duration::from_secs(4);
const TITLE_POLL: Duration = Duration::from_secs(20);
/// Used only while something on screen moves. egui subtracts one 60 Hz frame from the delay, so
/// this gives about 30 frames a second.
const FRAME: Duration = Duration::from_millis(50);
pub const MIN_SIZE: [f32; 2] = [720.0, 480.0];

pub struct App {
    ctx: egui::Context,
    player: Option<Player>,
    pub prefs: Prefs,
    pub l10n: L10n,
    pub theme: Theme,
    pub stations: Vec<Station>,
    pub current: Option<Station>,
    /// Song title and the egui time it arrived, which restarts the ticker.
    pub title: Option<(String, f64)>,
    title_sources: TitleSources,
    /// Dropping the sender ends the polling thread.
    title_poll: Option<(String, Sender<()>)>,
    pub tab: Tab,
    /// Last station list on screen; next and previous walk through it.
    list_tab: Tab,
    pub player_open: bool,
    pub region: Option<String>,
    pub query: String,
    pub selected: Option<String>,
    pub scroll_to_selected: bool,
    pub overlay: Option<Overlay>,
    pub sleep: Option<Instant>,
    pub sleep_close: bool,
    pub muted: bool,
    pub toast: Option<(String, Instant)>,
    pub loading: bool,
    pub update: Option<Update>,
    pub update_state: UpdateState,
    /// When the last fade-out is over.
    quiet_at: Instant,
    pub state: PlayState,
    /// The current station produced sound, so an error is an interruption.
    was_playing: bool,
    typing: bool,
    /// Columns of the grid as last drawn.
    pub cols: Cell<usize>,
    /// Set by views that drew something that moves.
    pub moving: Cell<bool>,
    window: (f32, f32, bool),
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    save_tx: Option<Sender<Prefs>>,
    writer: Option<thread::JoinHandle<()>>,
    #[cfg(debug_assertions)]
    pub shot: Option<crate::shot::Shot>,
}

impl App {
    pub fn new(ctx: &egui::Context, player: Option<Player>) -> Self {
        let prefs = Prefs::load();
        let (tx, rx) = mpsc::channel();
        let (save_tx, save_rx) = mpsc::channel::<Prefs>();
        let (failed, wake) = (tx.clone(), ctx.clone());
        let writer = thread::spawn(move || {
            while let Ok(mut prefs) = save_rx.recv() {
                // A dragged slider sends many versions; only the last one matters.
                thread::sleep(Duration::from_millis(150));
                while let Ok(newer) = save_rx.try_recv() {
                    prefs = newer;
                }
                if prefs.save().is_err() {
                    let _ = failed.send(Msg::SaveFailed);
                    wake.request_repaint();
                }
            }
        });
        let stations = stations::load();
        let current = prefs
            .last_station
            .as_ref()
            .and_then(|url| stations.iter().find(|s| &s.stream_url == url).cloned());
        if let Some(player) = &player {
            player.set_volume(prefs.volume);
        }
        let mut app = Self {
            ctx: ctx.clone(),
            player,
            l10n: L10n::new(&prefs.language),
            theme: Theme::new(Design::from_key(&prefs.design), true),
            stations,
            selected: current.as_ref().map(|s| s.stream_url.clone()),
            current,
            title: None,
            title_sources: TitleSources::load(),
            title_poll: None,
            tab: Tab::Stations,
            list_tab: Tab::Stations,
            player_open: false,
            region: None,
            query: String::new(),
            scroll_to_selected: true,
            overlay: None,
            sleep: None,
            sleep_close: false,
            muted: false,
            toast: None,
            loading: false,
            update: None,
            update_state: UpdateState::Idle,
            quiet_at: Instant::now(),
            state: PlayState::Stopped,
            was_playing: false,
            typing: false,
            cols: Cell::new(1),
            moving: Cell::new(false),
            window: window_size(),
            tx,
            rx,
            save_tx: Some(save_tx),
            writer: Some(writer),
            #[cfg(debug_assertions)]
            shot: None,
            prefs,
        };
        app.apply_mode();
        if app.player.is_none() {
            app.say("msgAudioUnavailable");
        }
        app
    }

    /// Play was requested, so the button offers pause.
    pub fn is_active(&self) -> bool {
        matches!(
            self.state,
            PlayState::Playing | PlayState::Opening | PlayState::Buffering
        )
    }
    pub fn is_favorite(&self, url: &str) -> bool {
        self.prefs.favorites.contains(url)
    }
    pub fn region_enabled(&self, region: &str) -> bool {
        !self.prefs.disabled_regions.contains(region)
    }

    /// egui time for animations, or None when nothing may move.
    pub fn clock(&self) -> Option<f64> {
        let (time, hidden) = self
            .ctx
            .input(|i| (i.time, i.viewport().minimized == Some(true)));
        (!self.prefs.power_saving && !hidden).then_some(time)
    }

    /// Stations of the list on screen (or last on screen).
    pub fn visible(&self) -> Vec<&Station> {
        self.filtered(&Filter {
            region: self.region.as_deref(),
            favorites_only: self.list_tab == Tab::Favorites,
            query: &self.query,
        })
    }

    fn filtered(&self, filter: &Filter) -> Vec<&Station> {
        keys::visible(
            &self.stations,
            &self.prefs.favorites,
            &self.prefs.disabled_regions,
            filter,
            |region| self.l10n.region(region).to_owned(),
        )
    }

    fn say(&mut self, key: &str) {
        self.toast = Some((self.l10n.t(key).to_owned(), Instant::now() + TOAST));
    }

    fn save(&mut self) {
        if let Some(tx) = &self.save_tx {
            let _ = tx.send(self.prefs.clone());
        }
    }

    fn apply_theme(&mut self) {
        let dark = match self.prefs.theme_mode.as_str() {
            "light" => false,
            "dark" => true,
            _ => self.ctx.system_theme() != Some(egui::Theme::Light),
        };
        self.theme = Theme::new(Design::from_key(&self.prefs.design), dark);
        self.theme.apply(&self.ctx, !self.prefs.power_saving);
    }

    /// Also hands the mode to the window, so the title bar matches.
    fn apply_mode(&mut self) {
        let theme = match self.prefs.theme_mode.as_str() {
            "light" => egui::SystemTheme::Light,
            "dark" => egui::SystemTheme::Dark,
            _ => egui::SystemTheme::SystemDefault,
        };
        self.ctx.send_viewport_cmd(ViewportCommand::SetTheme(theme));
        self.apply_theme();
    }

    pub fn refresh(&mut self, manual: bool) {
        if std::mem::replace(&mut self.loading, true) {
            return;
        }
        let (tx, ctx, existing) = (self.tx.clone(), self.ctx.clone(), self.stations.clone());
        thread::spawn(move || {
            let (list, complete) = stations::refresh(existing);
            let _ = tx.send(Msg::Stations {
                list,
                complete,
                manual,
            });
            ctx.request_repaint();
        });
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            if let Some(sources) = TitleSources::download() {
                let _ = tx.send(Msg::TitleSources(sources));
                ctx.request_repaint();
            }
        });
    }

    fn set_title(&mut self, title: Option<String>) {
        if title.as_ref() == self.title.as_ref().map(|(t, _)| t) {
            return;
        }
        if let Some(player) = &self.player {
            player.set_title(title.as_deref());
        }
        self.title = title.map(|t| (t, self.ctx.input(|i| i.time)));
    }

    /// The silent check at startup reports only an update the user has not put off.
    pub fn check_update(&mut self, manual: bool) {
        if self.update_state != UpdateState::Idle {
            return;
        }
        self.update_state = UpdateState::Checking;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            let result = update::check();
            let _ = tx.send(Msg::UpdateChecked { result, manual });
            ctx.request_repaint();
        });
    }

    fn update_checked(&mut self, result: Result<Option<Update>, ()>, manual: bool) {
        self.update_state = UpdateState::Idle;
        match result {
            Ok(Some(update)) => {
                let skipped = self.prefs.skipped_update.as_ref() == Some(&update.version);
                self.update = Some(update);
                // Never on top of something the user is reading.
                if manual || (!skipped && self.overlay.is_none()) {
                    self.overlay = Some(Overlay::Update);
                }
            }
            Ok(None) if manual => self.say("msgUpdateUpToDate"),
            Err(()) if manual => self.say("msgUpdateFailed"),
            _ => {}
        }
    }

    fn download_update(&mut self) {
        let Some(update) = self.update.clone() else {
            return;
        };
        self.update_state = UpdateState::Downloading(0);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            let setup = update::download(&update, |percent| {
                let _ = tx.send(Msg::UpdateProgress(percent));
                ctx.request_repaint();
            });
            let _ = tx.send(Msg::UpdateDownloaded(setup));
            ctx.request_repaint();
        });
    }

    fn update_downloaded(&mut self, setup: Option<PathBuf>) {
        match setup {
            Some(setup) => {
                self.update_state = UpdateState::Ready(setup);
                // The installer closes the app, so it starts only while the user waits for it.
                if self.overlay == Some(Overlay::Update) {
                    self.apply(Action::InstallUpdate);
                } else {
                    self.say("msgUpdateInstalled");
                }
            }
            None => {
                self.update_state = UpdateState::Idle;
                self.say("msgUpdateDownloadFailed");
            }
        }
    }

    fn play(&mut self, station: Station) {
        self.title = None;
        // A title of the previous station may already be on its way.
        self.title_poll = None;
        self.was_playing = false;
        self.selected = Some(station.stream_url.clone());
        self.prefs.last_station = self.selected.clone();
        self.save();
        match &self.player {
            Some(player) => {
                player.play(&station);
                self.state = player.state();
            }
            None => self.say("msgAudioUnavailable"),
        }
        self.current = Some(station);
    }

    fn stop(&mut self) {
        if self.is_active() {
            self.quiet_at = Instant::now() + audio::FADE_OUT + Duration::from_millis(50);
        }
        if let Some(player) = &self.player {
            player.stop();
        }
        self.title = None;
        self.title_poll = None;
    }

    fn move_selection(&mut self, dir: Dir) {
        // egui read the same arrow key and would move the focus once more.
        self.ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
        if self.tab == Tab::Regions {
            // Regions are plain buttons: focus one, then egui moves between them.
            let mut regions = REGIONS.iter().filter(|r| self.region_enabled(r));
            let region = if dir == Dir::End {
                regions.next_back()
            } else {
                regions.next()
            };
            if let Some(region) = region {
                self.ctx.memory_mut(|m| m.request_focus(region_id(region)));
            }
            return;
        }
        let list = self.visible();
        let at = list
            .iter()
            .position(|s| Some(&s.stream_url) == self.selected.as_ref());
        if let Some(i) = keys::move_selection(at, list.len(), self.cols.get(), dir) {
            let url = list[i].stream_url.clone();
            self.ctx.memory_mut(|m| m.request_focus(card_id(&url)));
            self.selected = Some(url);
            self.scroll_to_selected = true;
        }
    }

    pub fn apply(&mut self, action: Action) {
        match action {
            Action::PlayPause => match (self.state, self.current.clone()) {
                (_, None) => self.apply(Action::PlaySelected),
                (PlayState::Stopped | PlayState::Error, Some(station)) => self.play(station),
                _ => {
                    if let Some(player) = &self.player {
                        player.toggle();
                    }
                }
            },
            Action::Stop => self.stop(),
            Action::Play(url) => {
                let Some(station) = self.stations.iter().find(|s| s.stream_url == url) else {
                    return;
                };
                let current = self.current.as_ref().is_some_and(|s| s.stream_url == url);
                if current && self.is_active() {
                    self.player_open = true;
                } else {
                    let station = station.clone();
                    self.play(station);
                    self.player_open = self.prefs.auto_open_player;
                }
            }
            Action::Step(by) => {
                let url = self.current.as_ref().map(|s| &s.stream_url);
                let position =
                    |list: &[&Station]| list.iter().position(|s| Some(&s.stream_url) == url);
                let mut list = self.visible();
                let mut at = position(&list);
                if at.is_none() {
                    let all = Filter {
                        region: None,
                        favorites_only: false,
                        query: "",
                    };
                    list = self.filtered(&all);
                    at = position(&list);
                }
                if let Some(i) = keys::step(at, by, list.len()) {
                    let station = list[i].clone();
                    self.play(station);
                    self.scroll_to_selected = true;
                }
            }
            Action::VolumeBy(by) => {
                self.apply(Action::SetVolume(self.prefs.volume + by));
            }
            Action::SetVolume(volume) => {
                // Whole percents, so the number on the slider is exactly what plays.
                self.prefs.volume = (volume.clamp(0.0, 1.0) * 100.0).round() / 100.0;
                self.muted = false;
                if let Some(player) = &self.player {
                    player.set_volume(self.prefs.volume);
                    player.set_muted(false);
                }
                self.save();
            }
            Action::Mute => {
                self.muted = !self.muted;
                if let Some(player) = &self.player {
                    player.set_muted(self.muted);
                }
            }
            Action::Favorite(url) => {
                let by_key = url.is_none();
                let in_list = !self.player_open && self.tab == self.list_tab;
                let by_shortcut = if in_list {
                    // Never a station the user does not see selected.
                    self.selected
                        .clone()
                        .filter(|url| self.visible().iter().any(|s| &s.stream_url == url))
                } else {
                    self.current.as_ref().map(|s| s.stream_url.clone())
                };
                if let Some(url) = url.or(by_shortcut) {
                    if !self.prefs.favorites.remove(&url) {
                        self.prefs.favorites.insert(url);
                    }
                    self.scroll_to_selected |= by_key;
                    self.save();
                }
            }
            Action::Move(dir) => self.move_selection(dir),
            Action::PlaySelected => {
                let list = self.visible();
                let selected = list
                    .iter()
                    .find(|s| Some(&s.stream_url) == self.selected.as_ref());
                if let Some(station) = selected.or(list.first()) {
                    let url = station.stream_url.clone();
                    self.apply(Action::Play(url));
                }
            }
            Action::ToResults => {
                self.ctx.memory_mut(|m| m.surrender_focus(search_id()));
                self.selected = None;
                self.apply(Action::Move(Dir::Home));
            }
            Action::FocusSearch => {
                self.overlay = None;
                self.player_open = false;
                self.tab = self.list_tab;
                self.ctx.memory_mut(|m| m.request_focus(search_id()));
            }
            Action::Query(query) => self.query = query,
            Action::Back => {
                let on_list = self.tab == self.list_tab;
                if self.overlay.is_some() {
                    self.overlay = None;
                } else if self.player_open {
                    self.player_open = false;
                    self.scroll_to_selected = true;
                } else if self.typing || (on_list && !self.query.is_empty()) {
                    self.query.clear();
                    self.scroll_to_selected = true;
                    self.ctx.memory_mut(|m| m.surrender_focus(search_id()));
                } else if !on_list {
                    self.tab = self.list_tab;
                    self.scroll_to_selected = true;
                } else if self.region.is_some() {
                    self.region = None;
                } else if self.ctx.input(|i| i.viewport().fullscreen == Some(true)) {
                    self.ctx
                        .send_viewport_cmd(ViewportCommand::Fullscreen(false));
                }
            }
            Action::Go(tab) => {
                self.overlay = None;
                self.player_open = false;
                self.tab = tab;
                if matches!(tab, Tab::Stations | Tab::Favorites) {
                    self.list_tab = tab;
                    self.scroll_to_selected = true;
                }
            }
            Action::Region(region) => {
                self.region = region;
                self.apply(Action::Go(Tab::Stations));
            }
            Action::OpenPlayer => self.player_open = self.current.is_some(),
            Action::Show(overlay) => {
                self.overlay = (self.overlay != Some(overlay)).then_some(overlay);
            }
            Action::Sleep(minutes) => {
                self.sleep = minutes.map(|m| Instant::now() + Duration::from_secs(m * 60));
                self.overlay = None;
            }
            Action::SleepClose(on) => self.sleep_close = on,
            Action::SetDesign(design) => {
                self.prefs.design = design.key().into();
                self.apply_theme();
                self.save();
            }
            Action::NextDesign => self.apply(Action::SetDesign(self.theme.design.next())),
            Action::LightDark => {
                self.apply(Action::ThemeMode(if self.theme.dark {
                    "light"
                } else {
                    "dark"
                }));
            }
            Action::ThemeMode(mode) => {
                self.prefs.theme_mode = mode.into();
                self.apply_mode();
                self.save();
            }
            Action::Language(code) => {
                self.prefs.language = code.into();
                self.l10n = L10n::new(code);
                self.save();
            }
            Action::RegionEnabled(region, true) => {
                self.prefs.disabled_regions.remove(region);
                self.save();
            }
            Action::RegionEnabled(region, false) => {
                if REGIONS
                    .iter()
                    .all(|r| *r == region || !self.region_enabled(r))
                {
                    self.say("msgKeepOneRegion");
                    return;
                }
                self.prefs.disabled_regions.insert(region.into());
                if self.region.as_deref() == Some(region) {
                    self.region = None;
                }
                self.save();
            }
            Action::PowerSaving(on) => {
                self.prefs.power_saving = on;
                self.apply_theme();
                self.save();
            }
            Action::AutoOpen(on) => {
                self.prefs.auto_open_player = on;
                self.save();
            }
            Action::StopX(on) => {
                self.prefs.stop_x = on;
                self.save();
            }
            Action::Refresh => self.refresh(true),
            Action::CheckUpdate => match self.update_state {
                UpdateState::Checking => {}
                UpdateState::Idle => self.check_update(true),
                _ => self.overlay = Some(Overlay::Update),
            },
            Action::InstallUpdate => {
                let failed = match &self.update_state {
                    UpdateState::Ready(setup) if setup.exists() => !update::install(setup),
                    UpdateState::Checking | UpdateState::Downloading(_) => false,
                    // Also when the file was cleaned up in the meantime.
                    _ => {
                        self.download_update();
                        false
                    }
                };
                if failed {
                    self.say("msgUpdateInstallFailed");
                }
            }
            Action::SkipUpdate => {
                self.prefs.skipped_update = self.update.as_ref().map(|u| u.version.clone());
                self.overlay = None;
                self.save();
            }
            Action::Fullscreen => {
                let on = self.ctx.input(|i| i.viewport().fullscreen == Some(true));
                self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!on));
            }
        }
    }

    /// Everything that arrived since the last frame from threads, the player and the clock.
    fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Stations {
                    list,
                    complete,
                    manual,
                } => {
                    self.loading = false;
                    self.stations = list;
                    if manual && complete {
                        let count = self.stations.len().to_string();
                        let text = self.l10n.with("msgStationsUpdated", "count", &count);
                        self.toast = Some((text, Instant::now() + TOAST));
                    } else if manual {
                        self.say("msgStationsUpdateFailed");
                    }
                }
                Msg::Title { url, title } => {
                    if self.title_poll.as_ref().is_some_and(|(u, _)| *u == url) {
                        self.set_title(title);
                    }
                }
                Msg::TitleSources(sources) => {
                    self.title_sources = sources;
                    // The station that is playing may have a new address.
                    self.title_poll = None;
                }
                Msg::SaveFailed => self.say("msgStorageError"),
                Msg::UpdateChecked { result, manual } => self.update_checked(result, manual),
                Msg::UpdateProgress(percent) => {
                    self.update_state = UpdateState::Downloading(percent);
                }
                Msg::UpdateDownloaded(setup) => self.update_downloaded(setup),
            }
        }
        if let Some(player) = &self.player {
            let commands: Vec<_> = std::iter::from_fn(|| player.take_command()).collect();
            let state = player.state();
            let stream_title = player.take_stream_title();
            if state == PlayState::Error && self.state != PlayState::Error {
                self.say(if self.was_playing {
                    "msgPlaybackInterrupted"
                } else {
                    "msgPlayError"
                });
            }
            self.was_playing |= state == PlayState::Playing;
            self.state = state;
            // Stations with an address of their own get their title from there.
            let playing = self.current.as_ref().map(|s| s.stream_url.as_str());
            if let (Some(raw), Some(url)) = (stream_title, playing) {
                if !self.title_sources.is_polled(url) {
                    self.set_title(self.title_sources.song_in_stream(url, &raw));
                }
            }
            for command in commands {
                self.apply(Action::Step(match command {
                    MediaCommand::Next => 1,
                    MediaCommand::Previous => -1,
                }));
            }
        }
        if self.sleep.is_some_and(|at| at <= Instant::now()) {
            self.sleep = None;
            self.stop();
            if self.sleep_close {
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, until)| *until <= Instant::now())
        {
            self.toast = None;
        }
        self.sync_title_poll();
    }

    /// One polling thread for the station that plays, none otherwise.
    fn sync_title_poll(&mut self) {
        let wanted = self
            .current
            .as_ref()
            .filter(|_| self.player.is_some() && self.is_active())
            .filter(|s| self.title_sources.is_polled(&s.stream_url))
            .map(|s| s.stream_url.clone());
        if self.title_poll.as_ref().map(|(url, _)| url) == wanted.as_ref() {
            return;
        }
        self.title_poll = wanted.map(|url| {
            let (stop, stopped) = mpsc::channel();
            let (tx, ctx, station) = (self.tx.clone(), self.ctx.clone(), url.clone());
            let sources = self.title_sources.clone();
            thread::spawn(move || loop {
                // A failed request keeps the last title.
                if let Ok(title) = sources.fetch(&station) {
                    let _ = tx.send(Msg::Title {
                        url: station.clone(),
                        title,
                    });
                    ctx.request_repaint();
                }
                if stopped.recv_timeout(TITLE_POLL) != Err(RecvTimeoutError::Timeout) {
                    break;
                }
            });
            (url, stop)
        });
    }

    fn keyboard(&mut self) {
        let focused = self.ctx.memory(|m| m.focused());
        let card = self.selected.as_deref().map(card_id);
        let on_card = focused.is_some() && focused == card;
        let at = Focus {
            // egui drops the focus on Escape before this runs, hence last frame's value.
            typing: self.typing,
            widget: focused.is_some_and(|id| id != search_id()) && !on_card,
            list: self.overlay.is_none() && !self.player_open && self.tab != Tab::Settings,
        };
        let mut actions = vec![];
        self.ctx.input_mut(|input| {
            input.events.retain(|event| match event {
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } => {
                    let action = keys::action(*key, *modifiers, *repeat, at);
                    // egui would turn Space and Enter on a card into a second click.
                    let card_key = on_card && matches!(key, Key::Space | Key::Enter);
                    let pass_on = action.is_none() && !card_key;
                    actions.extend(action);
                    pass_on
                }
                // The only text field is the search; "/" must not land in it.
                Event::Text(_) => at.typing,
                _ => true,
            });
        });
        for action in actions {
            self.apply(action);
        }
    }

    pub fn frame(&mut self, ctx: &egui::Context) {
        if self.prefs.theme_mode == "system" {
            let dark = ctx.system_theme() != Some(egui::Theme::Light);
            if dark != self.theme.dark {
                self.apply_theme();
            }
        }
        self.poll();
        self.keyboard();
        self.moving.set(false);
        let actions = self.draw(ctx);
        self.scroll_to_selected = false;
        self.typing = ctx.memory(|m| m.has_focus(search_id()));
        if !actions.is_empty() {
            ctx.request_repaint();
        }
        for action in actions {
            self.apply(action);
        }
        if self.moving.get() {
            ctx.request_repaint_after(FRAME);
        }
        // A blocked audio worker turns into an error without waking us.
        if self.sleep.is_some() || self.is_active() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if let Some((_, until)) = &self.toast {
            ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
        }
        ctx.input(|i| {
            let view = i.viewport();
            if view.minimized == Some(true) || view.fullscreen == Some(true) {
                return;
            }
            self.window.2 = view.maximized == Some(true);
            if let (false, Some(rect)) = (self.window.2, view.inner_rect) {
                (self.window.0, self.window.1) = (rect.width(), rect.height());
            }
        });
    }
}

/// Width, height and maximized of the last session.
pub fn window_size() -> (f32, f32, bool) {
    prefs::data_dir()
        .ok()
        .and_then(|dir| std::fs::read(dir.join("window.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<(f32, f32, bool)>(&bytes).ok())
        .filter(|(w, h, _)| (MIN_SIZE[0]..1e4).contains(w) && (MIN_SIZE[1]..1e4).contains(h))
        .unwrap_or((1100.0, 720.0, false))
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.frame(ctx);
        #[cfg(debug_assertions)]
        if let Some(shot) = &mut self.shot {
            shot.tick(ctx);
        }
    }

    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        if let Some(shot) = &mut self.shot {
            shot.input(input);
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.stop();
        // Losing the window size is harmless, unlike losing the settings below.
        if let (Ok(dir), Ok(json)) = (prefs::data_dir(), serde_json::to_vec(&self.window)) {
            let _ = std::fs::write(dir.join("window.json"), json);
        }
        drop(self.save_tx.take());
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        // The process ends right after this, which would cut the sound off.
        thread::sleep(self.quiet_at.saturating_duration_since(Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Modifiers, RawInput};

    fn app() -> App {
        let dir = std::env::temp_dir().join(format!("balkan-radio-ui-{}", std::process::id()));
        std::env::set_var("BALKAN_RADIO_DATA", &dir);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let mut app = App::new(&ctx, None);
        app.prefs = Prefs::default();
        app.toast = None;
        // Settings of this test must not reach the disk another test reads.
        app.save_tx = None;
        press(&mut app, &[]);
        app
    }

    #[test]
    fn updates_ask_once_unless_checked_by_hand() {
        let mut app = app();
        let update = Update::for_test("9.0.0");
        app.update_checked(Ok(Some(update.clone())), false);
        assert_eq!(app.overlay, Some(Overlay::Update));
        app.apply(Action::SkipUpdate);
        assert_eq!(app.overlay, None);
        app.update_checked(Ok(Some(update.clone())), false);
        assert_eq!(app.overlay, None);
        app.update_checked(Ok(Some(Update::for_test("9.0.1"))), false);
        assert_eq!(app.overlay, Some(Overlay::Update));
        app.overlay = Some(Overlay::Help);
        app.update_checked(Ok(Some(Update::for_test("9.0.2"))), false);
        assert_eq!(app.overlay, Some(Overlay::Help));
        app.update_checked(Ok(Some(update)), true);
        assert_eq!(app.overlay, Some(Overlay::Update));
        // Silent at startup, answered when asked.
        app.update_checked(Err(()), false);
        assert!(app.toast.is_none());
        app.update_checked(Ok(None), true);
        assert!(app.toast.is_some());
        // The dialog was closed during the download: nothing may start by itself.
        app.overlay = None;
        app.update_downloaded(Some("gone.exe".into()));
        assert_eq!(app.update_state, UpdateState::Ready("gone.exe".into()));
        app.update_downloaded(None);
        assert_eq!(app.update_state, UpdateState::Idle);
    }

    /// One frame per key, plus the release, as a real keyboard sends them.
    fn press(app: &mut App, keys: &[(Modifiers, Key, &str)]) {
        let frame = |app: &mut App, events| {
            let input = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 720.0),
                )),
                events,
                ..Default::default()
            };
            let ctx = app.ctx.clone();
            let _ = ctx.run(input, |ctx| app.frame(ctx));
        };
        for &(modifiers, key, text) in keys {
            let event = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            };
            let mut events = vec![event(true)];
            if !text.is_empty() {
                events.push(Event::Text(text.into()));
            }
            frame(app, events);
            frame(app, vec![event(false)]);
        }
        frame(app, vec![]);
    }
    fn plain(key: Key) -> (Modifiers, Key, &'static str) {
        (Modifiers::NONE, key, "")
    }

    #[test]
    fn arrows_select_and_enter_plays_once() {
        let mut app = app();
        press(
            &mut app,
            &[
                plain(Key::ArrowDown),
                plain(Key::ArrowDown),
                plain(Key::ArrowRight),
            ],
        );
        let list: Vec<_> = app.visible().iter().map(|s| s.stream_url.clone()).collect();
        let selected = app.selected.clone().unwrap();
        assert_eq!(list[app.cols.get() + 1], selected);
        assert_eq!(app.ctx.memory(|m| m.focused()), Some(card_id(&selected)));
        app.prefs.auto_open_player = false;
        press(&mut app, &[plain(Key::Enter)]);
        assert_eq!(app.current.as_ref().map(|s| &s.stream_url), Some(&selected));
        // A second action on the same key would have opened the player.
        assert!(!app.player_open);
        press(&mut app, &[plain(Key::N)]);
        assert_eq!(
            app.current.as_ref().unwrap().stream_url,
            list[app.cols.get() + 2]
        );
    }

    #[test]
    fn second_f_in_favorites_leaves_the_others_alone() {
        let mut app = app();
        let urls: Vec<_> = app.stations[..3]
            .iter()
            .map(|s| s.stream_url.clone())
            .collect();
        app.prefs.favorites = urls.iter().cloned().collect();
        app.current = app.stations.first().cloned();
        app.selected = Some(urls[1].clone());
        app.apply(Action::Go(Tab::Favorites));
        press(&mut app, &[plain(Key::F), plain(Key::F)]);
        assert_eq!(app.prefs.favorites.len(), 2);
        assert!(app.is_favorite(&urls[0]));
    }

    #[test]
    fn a_late_title_does_not_stick_to_the_next_station() {
        let mut app = app();
        let (old, new) = (app.stations[0].clone(), app.stations[1].clone());
        app.current = Some(old.clone());
        app.title_poll = Some((old.stream_url.clone(), mpsc::channel().0));
        app.tx
            .send(Msg::Title {
                url: old.stream_url,
                title: Some("Old song".into()),
            })
            .unwrap();
        app.apply(Action::Play(new.stream_url));
        press(&mut app, &[]);
        assert!(app.title.is_none());
    }

    #[test]
    fn tab_focus_and_space_trigger_only_the_button() {
        let mut app = app();
        press(
            &mut app,
            &[plain(Key::Tab), plain(Key::Tab), plain(Key::Space)],
        );
        assert_eq!(app.tab, Tab::Regions);
        assert!(app.current.is_none());
    }

    #[test]
    fn volume_moves_one_percent_and_stays_within_0_and_100() {
        let mut app = app();
        let percent = |app: &App| app.prefs.volume * 100.0;
        for start in 0..=100u8 {
            app.apply(Action::SetVolume(f32::from(start) / 100.0));
            press(&mut app, &[plain(Key::Minus)]);
            assert_eq!(percent(&app).round(), f32::from(start.saturating_sub(1)));
        }
        app.apply(Action::SetVolume(0.99));
        press(&mut app, &[plain(Key::Plus), plain(Key::Plus)]);
        assert_eq!(app.prefs.volume, 1.0);
        // A drag lands between two percents; the number shown must be what plays.
        app.apply(Action::SetVolume(0.018518519));
        assert_eq!(app.prefs.volume, 0.02);
    }

    #[test]
    fn sleep_timer_stops_once_and_closes_only_when_asked() {
        for close in [false, true] {
            let mut app = app();
            app.title = Some(("Song".into(), 0.0));
            app.apply(Action::SleepClose(close));
            app.apply(Action::Sleep(Some(5)));
            let left = app.sleep.unwrap() - Instant::now();
            assert!(left > Duration::from_secs(299) && left <= Duration::from_secs(300));
            press(&mut app, &[]);
            assert!(app.sleep.is_some() && app.title.is_some());

            app.sleep = Some(Instant::now());
            let ctx = app.ctx.clone();
            let output = ctx.run(RawInput::default(), |ctx| app.frame(ctx));
            let closed = output
                .viewport_output
                .values()
                .any(|v| v.commands.contains(&ViewportCommand::Close));
            assert_eq!(closed, close);
            // stop() clears the title.
            assert!(app.sleep.is_none() && app.title.is_none());
        }
        let mut app = app();
        app.apply(Action::Sleep(Some(5)));
        app.apply(Action::Sleep(None));
        assert!(app.sleep.is_none());
    }

    #[test]
    fn slash_searches_without_typing_itself() {
        let mut app = app();
        let type_key = |key, text| (Modifiers::NONE, key, text);
        press(
            &mut app,
            &[
                type_key(Key::Slash, "/"),
                type_key(Key::S, "s"),
                type_key(Key::F, "f"),
            ],
        );
        assert_eq!(app.query, "sf");
        assert!(app.prefs.favorites.is_empty());
        press(&mut app, &[plain(Key::Escape)]);
        assert_eq!(app.query, "");
        press(&mut app, &[type_key(Key::M, "m")]);
        assert!(app.muted);
        press(
            &mut app,
            &[
                type_key(Key::Slash, "/"),
                type_key(Key::R, "r"),
                plain(Key::Enter),
            ],
        );
        assert_eq!(app.query, "r");
        assert_eq!(app.selected.as_ref(), Some(&app.visible()[0].stream_url));
        assert!(app.current.is_none());
    }

    #[test]
    fn overlays_regions_and_last_region() {
        let mut app = app();
        press(&mut app, &[plain(Key::F1)]);
        assert_eq!(app.overlay, Some(Overlay::Help));
        press(&mut app, &[plain(Key::Escape)]);
        assert_eq!(app.overlay, None);
        press(
            &mut app,
            &[
                (Modifiers::COMMAND, Key::Num2, ""),
                plain(Key::ArrowDown),
                plain(Key::Enter),
            ],
        );
        assert_eq!(
            (app.tab, app.region.as_deref()),
            (Tab::Stations, Some(REGIONS[0]))
        );
        for region in REGIONS {
            app.apply(Action::RegionEnabled(region, false));
        }
        assert!(app.region_enabled(REGIONS[7]) && app.toast.is_some());
        assert_eq!(app.region, None);
    }

    #[test]
    fn every_view_draws_in_every_design_and_goes_idle() {
        let mut app = app();
        app.current = app.stations.first().cloned();
        for _ in 0..4 {
            for _ in 0..2 {
                for tab in [Tab::Stations, Tab::Regions, Tab::Favorites, Tab::Settings] {
                    app.apply(Action::Go(tab));
                    press(&mut app, &[]);
                }
                app.apply(Action::OpenPlayer);
                press(&mut app, &[plain(Key::T)]);
                press(&mut app, &[plain(Key::Escape)]);
                // Nothing plays, so nothing may ask for frames.
                assert!(!app.moving.get());
                app.apply(Action::LightDark);
            }
            app.apply(Action::NextDesign);
        }
    }
}
