//! Everything the interface can show, and everything it can ask for.
use blj_shell_compose::Bitmap;
use blj_shell_core::agents::{Agent, Phase};
use blj_shell_core::color::{Color, Palette};
use blj_shell_core::config::{Agents, AppsOn, Config, Island};
use blj_shell_core::date::Date;
use blj_shell_core::edit::TextBox;
use blj_shell_core::feeds::{Town, Weather};
use blj_shell_core::ics::Event;
use blj_shell_core::release::{Release, Version};
use blj_shell_core::stash::{Sort, Stash};
use blj_shell_core::store::{OwnEvent, ScreenTime, Todo};
use blj_shell_core::tasks::Task;
use blj_shell_core::usage::Plan;
use blj_shell_platform as os;
use blj_shell_platform::image::Pixels;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Something that can be shown in a piece of glass.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Island(Island),
    Home,
    Start,
    Code,
    /// What was copied, to choose from.
    Clips,
    /// The screenshot that was just taken.
    Shot,
    /// A new version, and what is new in it.
    Update,
    Switcher,
    Quick(Quick),
    Widget(Island),
    Weather,
    Calendar,
    /// The windows of one app.
    Windows(String),
    /// One of them, taken from there by the pointer.
    Carried(isize),
    Menu(Menu),
    Tip(String),
    Settings(Page),
    Welcome(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Main,
    Tray,
    Wifi,
    Bluetooth,
    Sound,
    Power,
    Share,
    Project,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemTool {
    TaskManager,
    ControlPanel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareAct {
    PickFiles,
    RemoveFile(usize),
    ClearFiles,
    RefreshTargets,
    SendWindowsNearby,
    SendBluetooth(String),
    SendGoogleQuickShare,
    SendPhoneLink,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    App(String),
    StartApp(String),
    /// Asks first: many uninstallers do not.
    Uninstall(String),
    File(String),
    Bar,
    Power,
    Stash(u64),
    /// A program that may have nothing but its icon in the notification area.
    Tray(Option<u32>, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Look,
    Bar,
    Widgets,
    Multitasking,
    Home,
    Search,
    Alerts,
    Keys,
    Feeds,
    Privacy,
    About,
}
impl Page {
    pub const ALL: [Page; 12] = [
        Page::General,
        Page::Look,
        Page::Bar,
        Page::Widgets,
        Page::Multitasking,
        Page::Home,
        Page::Search,
        Page::Alerts,
        Page::Keys,
        Page::Feeds,
        Page::Privacy,
        Page::About,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Stash,
    Todo,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Search,
    Todo,
    Agenda,
    Timer,
    WifiPassword,
    Town,
    Github,
    Calendar,
    /// A file or address with limits.
    Limits,
    Name,
    BrandName,
    Font,
    Filter,
    /// The search in what was copied.
    Clips,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slide {
    Volume,
    Brightness(isize),
    App(String),
    Seek,
    Tint,
    IconSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

/// A change to the settings.
pub type Change = Rc<dyn Fn(&mut Config)>;

/// What happens when something is clicked.
#[derive(Clone)]
pub enum Act {
    None,
    Open(What),
    Toggle(What),
    Close,
    App(String),
    Windows(String),
    Launch(String),
    Admin(String),
    NewWindow(String),
    Pin(String),
    Unpin(String),
    StartPin(String, bool),
    StartFolder(Option<usize>),
    Uninstall(String),
    HideApp(String),
    ChooseIcon(String),
    ChooseFont,
    ResetIcon(String),
    CloseApp(String),
    EndTask(String),
    EndProcess(u32),
    Window(isize),
    CloseWindow(isize),
    Media(os::media::Cmd),
    MediaDrawer,
    SpotifyUri(String),
    Timer(i64),
    Focus,
    TimerPause,
    TimerStop,
    Tab(Tab),
    /// Copy it and put it where the user was writing.
    Paste(u64),
    StashCopy(u64),
    StashPin(u64),
    StashDelete(u64),
    StashClear,
    Sort(Sort),
    /// Draw on a picture.
    Edit(String),
    TodoDone(usize),
    TodoDelete(usize),
    NoteOpen(u32),
    /// Show a thread of T3 Code.
    Agent(String),
    NoteDismiss(u32),
    NotesClear,
    CopyCode,
    Day(Date),
    Month,
    CalDate(Date),
    CalMonth(i32),
    ToggleCalTasks,
    MinimizeSettings,
    EventDelete(usize),
    Field(Field),
    Submit(Field),
    Slide(Slide),
    Result(usize),
    Session(Session),
    Wifi(bool),
    Bluetooth(bool),
    Connect(String, bool),
    Disconnect,
    Output(String),
    Mixer,
    Mute,
    MuteApp(String, bool),
    Mode(os::power::Mode),
    Plan(u128),
    Tray(usize),
    TrayMenu(usize),
    Wallpaper(String),
    ScreenDay(i64),
    Url(String),
    Reveal(String),
    Copy(String),
    Town(Town),
    DetectTown,
    Set(Change),
    Toolbox(Rc<dyn Fn(&mut crate::toolbox::ToolboxState)>),
    Autostart(bool),
    ClaudeSetup,
    /// Ask for a new version now.
    LookForUpdate,
    Update,
    ColorPicker,
    OpenSystemTool(SystemTool),
    Share(ShareAct),
    Project(os::power::ProjectMode),
    Quit,
    RestartExplorer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum IconRef {
    Glyph(char),
    App(String),
    File(String),
}

#[derive(Clone)]
pub struct Hit {
    pub title: String,
    pub sub: String,
    pub icon: IconRef,
    pub act: Act,
    pub kind: &'static str,
    /// Further things to do: glyph, name, action.
    pub more: Vec<(char, &'static str, Act)>,
    pub score: i32,
}

#[derive(Clone, Debug)]
pub struct Timer {
    pub total: i64,
    pub ends: Instant,
    pub paused: Option<Duration>,
    pub focus: bool,
}
impl Timer {
    pub fn left(&self) -> Duration {
        self.paused.unwrap_or_else(|| self.ends.saturating_duration_since(Instant::now()))
    }
}

/// Something the pill says for a few seconds.
#[derive(Clone, Debug)]
pub struct Toast {
    pub note: os::notify::Note,
    pub until: Instant,
    /// Where a click leads.
    pub to: To,
}
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// Whoever sent it.
    Sender,
    /// A thread of T3 Code.
    Thread(String),
    Update,
}

/// What is known about new versions.
#[derive(Clone, Debug, Default)]
pub struct Update {
    /// The newest one, which may be the one that is running.
    pub release: Option<Release>,
    pub stage: Stage,
    /// When GitHub answered last, in local time.
    pub looked: Option<i64>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Rest,
    Looking,
    Fetching(f32),
    /// In place; this copy is about to end.
    Ready,
    Failed(String),
}
impl Update {
    /// A version newer than this one.
    pub fn newer(&self) -> Option<&Release> {
        self.release.as_ref().filter(|r| r.version > Version::own())
    }
    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Fetching(_) | Stage::Ready)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub digits: String,
    pub from: String,
    pub copied: bool,
    pub until: Instant,
}

/// A screenshot the pill has on offer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub id: u64,
    pub until: Instant,
    /// Its picture is still on the way there.
    pub away: bool,
}

/// What the pill is showing while closed; the first that applies.
#[derive(Clone, Debug, PartialEq)]
pub struct Osd {
    pub icon: char,
    pub label: String,
    pub value: Option<f32>,
    pub until: Instant,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    /// Agents that wait or work, when there is nothing else to tell.
    Agents,
    Volume,
    Osd,
    Toast,
    Shot,
    Code,
    Timer,
    Media,
    Next(usize),
    Idle,
}

/// Animated state for the One UI 9 live audio waveform seek bar (stack-only math, zero heap allocations per frame).
#[derive(Clone, Debug)]
pub struct WaveState {
    palette_from: [Color; 3],
    palette_to: [Color; 3],
    palette_t: f32,
    track_key: String,
    envelope: f32,
    silence_secs: f32,
    bands: [f32; 3],
    peak_env: f32,
    phases: [f32; 3],
}

impl Default for WaveState {
    fn default() -> Self {
        let palette = os::media::cover_palette(None);
        Self {
            palette_from: palette,
            palette_to: palette,
            palette_t: 1.0,
            track_key: String::new(),
            envelope: 0.0,
            silence_secs: 0.0,
            bands: [0.0; 3],
            peak_env: 0.35,
            phases: [0.0; 3],
        }
    }
}

impl WaveState {
    const RISE_SECS: f32 = 0.300;
    const SINK_SECS: f32 = 0.400;
    const SILENCE_HOLD_SECS: f32 = 0.400;
    const PALETTE_FADE_SECS: f32 = 0.500;
    const SILENCE_FLOOR: f32 = 0.01;

    /// Start a 500 ms crossfade toward `next` if the target palette changed.
    pub fn reset_palette(&mut self, next: [Color; 3]) {
        if self.palette_to != next {
            self.palette_from = self.colors();
            self.palette_to = next;
            self.palette_t = 0.0;
        }
    }

    /// Current interpolated 3-color waveform palette.
    pub fn colors(&self) -> [Color; 3] {
        let t = self.palette_t.clamp(0.0, 1.0);
        if t <= 0.0 {
            return self.palette_from;
        }
        if t >= 1.0 {
            return self.palette_to;
        }
        let s = t * t * (3.0 - 2.0 * t);
        std::array::from_fn(|i| self.palette_from[i].mix(self.palette_to[i], s))
    }

    pub fn envelope(&self) -> f32 {
        self.envelope
    }

    pub fn bands(&self) -> [f32; 3] {
        self.bands
    }

    pub fn phases(&self) -> [f32; 3] {
        self.phases
    }

    /// Returns `false` once settled flat when paused/silent or `reduced_motion` is true and the palette crossfade finished.
    pub fn is_animating(&self, playing: bool, reduced_motion: bool) -> bool {
        if self.palette_t < 1.0 {
            return true;
        }
        if reduced_motion {
            return false;
        }
        if self.envelope > 0.001 {
            return true;
        }
        playing && self.silence_secs < Self::SILENCE_HOLD_SECS
    }

    /// Clear the prolonged-silence hold when live audio energy resumes so `is_animating` wakes cleanly.
    pub fn wake_on_audio(&mut self, levels: &[f32; os::audio::BANDS]) -> bool {
        if levels.iter().any(|&x| x > Self::SILENCE_FLOOR) {
            self.silence_secs = 0.0;
            true
        } else {
            false
        }
    }

    /// Advance the waveform animation by `dt_secs` with stack-only math.
    pub fn step(
        &mut self,
        playing: bool,
        levels: &[f32; os::audio::BANDS],
        target_palette: [Color; 3],
        track_key: &str,
        reduced_motion: bool,
        dt_secs: f32,
    ) {
        let dt = dt_secs.max(0.0);
        let dt_anim = dt.min(0.25);

        if self.track_key != track_key {
            if !self.track_key.is_empty() {
                self.envelope = 0.0;
                self.bands = [0.0; 3];
                self.silence_secs = 0.0;
                self.peak_env = 0.0;
            } else {
                self.silence_secs = 0.0;
                self.peak_env = 0.35;
            }
            self.track_key.clear();
            self.track_key.push_str(track_key);
        }
        self.reset_palette(target_palette);
        if self.palette_t < 1.0 {
            self.palette_t = (self.palette_t + dt / Self::PALETTE_FADE_SECS).min(1.0);
        }

        if reduced_motion {
            self.envelope = 0.0;
            self.silence_secs = 0.0;
            self.bands = [0.0; 3];
            return;
        }

        let peak = levels.iter().copied().fold(0.0f32, f32::max);
        let active = if playing {
            if peak > Self::SILENCE_FLOOR {
                self.silence_secs = 0.0;
                true
            } else {
                self.silence_secs += dt;
                self.silence_secs < Self::SILENCE_HOLD_SECS
            }
        } else {
            self.silence_secs = 0.0;
            false
        };

        if active {
            self.envelope = (self.envelope + dt / Self::RISE_SECS).min(1.0);
        } else {
            self.envelope = (self.envelope - dt / Self::SINK_SECS).max(0.0);
        }

        let target5 = if active {
            let scaled = os::audio::scale_dynamic(*levels, &mut self.peak_env, dt_anim);
            let bass = scaled[0].max(scaled[1] * 0.75).clamp(0.0, 1.0);
            let mids = scaled[2].max((scaled[1] + scaled[3]) * 0.5).clamp(0.0, 1.0);
            let treble = scaled[4].max(scaled[3] * 0.75).clamp(0.0, 1.0);
            [bass, mids, treble, 0.0, 0.0]
        } else {
            [0.0; os::audio::BANDS]
        };

        let mut prev5 = [self.bands[0], self.bands[1], self.bands[2], 0.0, 0.0];
        os::audio::smooth_bands(&mut prev5, &target5, dt_anim);
        self.bands = if self.envelope <= 0.0 { [0.0; 3] } else { [prev5[0], prev5[1], prev5[2]] };

        if self.envelope > 0.0 {
            const SPEEDS: [f32; 3] = [1.15, -0.82, 1.55];
            for i in 0..3 {
                let speed = SPEEDS[i] * (0.65 + 0.55 * self.bands[i]);
                self.phases[i] = (self.phases[i] + dt_anim * speed).rem_euclid(std::f32::consts::TAU);
            }
        }
    }
}

pub struct State {
    pub cfg: Config,
    pub look: os::util::SystemLook,
    pub pal: Palette,
    /// Taken from the wallpaper.
    pub accent: Color,
    /// Local time in seconds.
    pub now: i64,
    pub user: String,
    pub user_avatar: Option<String>,

    pub apps: Vec<os::apps::App>,
    pub wins: Vec<os::wins::Win>,
    /// Window → app id.
    pub owner: HashMap<isize, String>,
    pub names: HashMap<String, String>,
    pub active: isize,
    pub attention: HashSet<isize>,
    pub tasks: Vec<Task>,
    pub permanent_count: usize,
    pub open_priority_count: usize,
    pub divider_x: RefCell<HashMap<isize, f32>>,
    pub order: Vec<String>,
    pub taskbar_pins: Vec<String>,
    pub open_folder: Option<usize>,
    /// The same pins as Windows keeps them.
    pub shortcuts: Vec<blj_shell_core::tasks::Shortcut>,
    pub icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    pub wanted: RefCell<HashSet<String>>,

    pub track: Option<os::media::Track>,
    pub media_expanded: bool,
    pub recent_tracks: Vec<(String, String, String)>,
    pub players: Vec<os::media::Player>,
    pub cover: Option<(Arc<Pixels>, Rc<Bitmap>, Option<Color>)>,
    pub levels: [f32; os::audio::BANDS],
    pub wave: WaveState,
    pub sound: os::audio::Sound,
    pub mixer: bool,
    pub net: os::net::Net,
    pub phone: Option<os::phone::PhoneCompanion>,
    pub shared_files: Vec<std::path::PathBuf>,
    pub share_targets: os::share::ShareTargets,
    pub share_status: Option<(String, Instant)>,
    pub share_drag_hover: Option<isize>,
    pub battery: Option<os::power::Battery>,
    pub screens: Vec<os::power::Screen>,
    pub mode: Option<os::power::Mode>,
    pub plans: Vec<os::power::Plan>,
    pub in_use: os::privacy::InUse,

    pub stats: os::stats::Stats,
    pub cpu: VecDeque<f32>,
    pub traffic: VecDeque<(f32, f32)>,
    pub top: Vec<os::stats::Process>,

    pub notes: Vec<os::notify::Note>,
    pub notes_denied: bool,
    pub toast: Option<Toast>,
    /// The threads of T3 Code, once they are known.
    pub agents: Option<Vec<Agent>>,
    pub code: Option<Code>,
    pub shot: Option<Shot>,
    pub volume_until: Option<Instant>,
    pub osd: Option<Osd>,
    pub project_mode: os::power::ProjectMode,
    pub tray: Vec<os::tray::Icon>,

    pub weather: Option<Weather>,
    pub towns: Vec<Town>,
    pub events: Vec<Event>,
    pub own: Vec<OwnEvent>,
    pub todos: Vec<Todo>,
    pub stash: Stash,
    pub screen: ScreenTime,
    pub accounts: Vec<Plan>,
    pub found: crate::jobs::Found,
    pub github: Vec<(Date, u8, u32)>,
    pub update: Update,
    pub wallpaper: Option<Rc<Bitmap>>,
    pub wallpapers: Vec<String>,
    pub recent: Vec<(String, String)>,
    pub timer: Option<Timer>,

    // The interface itself.
    pub tab: Tab,
    pub day: Date,
    pub month: bool,
    pub drafts: BTreeMap<Field, TextBox>,
    pub field: Option<Field>,
    pub results: Vec<Hit>,
    /// What the list of copied things shows, and which part of them.
    pub clips: Vec<u64>,
    pub sort: Sort,
    /// Which of them, in search, in that list and in the switcher.
    pub selected: usize,
    pub screen_day: i64,
    pub wifi_ask: Option<String>,
    pub switch: Vec<isize>,
    pub monitor: isize,
    /// The main one of the screens with a bar.
    pub main: isize,
    pub claude_ready: bool,
    pub weather_auto_tried: bool,
    pub cal_date: Date,
    pub cal_month: Date,
    pub cal_tasks_open: bool,
    pub toolbox: crate::toolbox::ToolboxState,
    pub autostart: bool,
}

impl State {
    pub fn new(cfg: Config, look: os::util::SystemLook) -> State {
        let accent = blj_shell_core::color::rgb(0x7aa2f7);
        let now = os::util::local_now();
        State {
            pal: Palette::new(true, accent, cfg.look.tint),
            cfg,
            look,
            accent,
            now,
            user: String::new(),
            user_avatar: None,
            apps: vec![],
            wins: vec![],
            owner: Default::default(),
            names: Default::default(),
            active: 0,
            attention: Default::default(),
            agents: None,
            tasks: vec![],
            permanent_count: 0,
            open_priority_count: 0,
            divider_x: Default::default(),
            order: vec![],
            taskbar_pins: vec![],
            open_folder: None,
            shortcuts: vec![],
            icons: Default::default(),
            wanted: Default::default(),
            track: None,
            media_expanded: false,
            recent_tracks: vec![],
            players: vec![],
            cover: None,
            levels: Default::default(),
            wave: WaveState::default(),
            sound: Default::default(),
            mixer: false,
            net: Default::default(),
            phone: None,
            shared_files: vec![],
            share_targets: Default::default(),
            share_status: None,
            share_drag_hover: None,
            battery: None,
            screens: vec![],
            mode: None,
            plans: vec![],
            in_use: Default::default(),
            stats: Default::default(),
            cpu: Default::default(),
            traffic: Default::default(),
            top: vec![],
            notes: vec![],
            notes_denied: false,
            toast: None,
            code: None,
            shot: None,
            volume_until: None,
            osd: None,
            project_mode: os::power::ProjectMode::Internal,
            tray: vec![],
            weather: None,
            towns: vec![],
            events: vec![],
            own: vec![],
            todos: vec![],
            stash: Default::default(),
            screen: Default::default(),
            accounts: vec![],
            found: Default::default(),
            github: vec![],
            update: Update::default(),
            wallpaper: None,
            wallpapers: vec![],
            recent: vec![],
            timer: None,
            tab: Tab::Stash,
            day: Date::of(now),
            month: false,
            drafts: Default::default(),
            field: None,
            results: vec![],
            clips: vec![],
            sort: Sort::All,
            selected: 0,
            screen_day: 0,
            wifi_ask: None,
            switch: vec![],
            monitor: 0,
            main: 0,
            claude_ready: false,
            weather_auto_tried: false,
            cal_date: Date::of(now),
            cal_month: Date::new(Date::of(now).y, Date::of(now).m, 1),
            cal_tasks_open: true,
            toolbox: crate::toolbox::ToolboxState::load(),
            autostart: false,
        }
    }
    pub fn set_track(&mut self, track: Option<os::media::Track>) {
        if let Some(t) = &track {
            let title = t.title.trim();
            if !title.is_empty() {
                let is_same_as_latest = self
                    .recent_tracks
                    .first()
                    .is_some_and(|(rt, ra, _)| rt == title && ra == &t.artist);
                if !is_same_as_latest {
                    self.recent_tracks
                        .retain(|(rt, ra, _)| !(rt == title && ra == &t.artist));
                    self.recent_tracks
                        .insert(0, (title.to_string(), t.artist.clone(), t.app.clone()));
                    self.recent_tracks.truncate(8);
                }
            }
        }
        self.track = track;
    }
    pub fn today(&self) -> Date {
        Date::of(self.now)
    }
    pub fn h24(&self) -> bool {
        use blj_shell_core::config::Clock;
        match self.cfg.general.clock {
            Clock::Auto => self.look.h24,
            Clock::H24 => true,
            Clock::H12 => false,
        }
    }
    pub fn clock(&self, minutes: i64) -> String {
        blj_shell_core::date::clock(minutes, self.h24())
    }
    pub fn draft(&self, f: Field) -> &str {
        self.drafts.get(&f).map_or("", |t| t.text.as_str())
    }
    /// Which of the listed clips to begin with: the one copied last. Those kept for good stand above
    /// it. In a search the best is always the first.
    pub fn newest(&self) -> usize {
        let kept = |id: &u64| self.stash.get(*id).is_some_and(|i| i.pinned);
        self.clips.iter().position(|id| !kept(id)).filter(|_| self.draft(Field::Clips).trim().is_empty()).unwrap_or(0)
    }
    /// The picture for an app or file, or nothing yet; a missing one is asked for.
    pub fn icon(&self, key: &str) -> Option<Rc<Bitmap>> {
        let icons = self.icons.borrow();
        match icons.get(key) {
            Some(i) => i.clone(),
            None => {
                self.wanted.borrow_mut().insert(key.to_string());
                None
            }
        }
    }
    /// The app behind a notification. Some programs send theirs under a name of their own.
    pub fn sender(&self, n: &os::notify::Note) -> String {
        let (id, name) = (&n.aumid, &n.app);
        let under = |a: &str| id.strip_prefix(a).is_some_and(|r| r.starts_with('.'));
        let app = self.apps.iter().find(|a| a.id == *id).or_else(|| self.apps.iter().filter(|a| under(&a.id)).max_by_key(|a| a.id.len()));
        app.or_else(|| self.apps.iter().find(|a| !name.is_empty() && a.name == *name)).map_or(id, |a| &a.id).clone()
    }
    pub fn app_name(&self, id: &str) -> String {
        if let Some(a) = self.app(id) {
            return a.name.clone();
        }
        self.names.get(id).cloned().unwrap_or_else(|| os::util::file_stem(id))
    }
    pub fn app(&self, id: &str) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.id == id)
    }
    pub fn pins(&self) -> &[String] {
        self.cfg.bar.pins.as_deref().unwrap_or(&self.taskbar_pins)
    }
    /// Whether the bar of a screen leaves out what is on the others.
    fn own_only(&self, monitor: isize) -> bool {
        let b = &self.cfg.bar;
        b.all_screens && (b.apps_on == AppsOn::Own || b.apps_on == AppsOn::MainAndOwn && monitor != self.main)
    }
    /// The app buttons of one screen.
    pub fn tasks_on(&self, monitor: isize) -> Vec<Task> {
        if !self.own_only(monitor) {
            return self.tasks.clone();
        }
        blj_shell_core::tasks::only(&self.tasks, monitor == self.main, |h| self.wins.iter().any(|w| w.hwnd == h && w.monitor == monitor))
    }
    /// The 3-section app buttons of one screen, filtered according to `own_only(monitor)`
    /// while preserving `permanent_count` and `open_priority_count` accurate to the filtered `tasks`.
    pub fn task_sections_on(&self, monitor: isize) -> blj_shell_core::tasks::Sections {
        let len = self.tasks.len();
        let perm_end = self.permanent_count.min(len);
        let open_end = (perm_end + self.open_priority_count).min(len);
        if !self.own_only(monitor) {
            return blj_shell_core::tasks::Sections {
                tasks: self.tasks.clone(),
                permanent_count: perm_end,
                open_priority_count: open_end - perm_end,
            };
        }
        let pins = monitor == self.main;
        let here = |h: isize| self.wins.iter().any(|w| w.hwnd == h && w.monitor == monitor);
        let sec1 = blj_shell_core::tasks::only(&self.tasks[..perm_end], pins, here);
        let sec2_all = blj_shell_core::tasks::only(&self.tasks[perm_end..open_end], pins, here);
        let sec3_pins = blj_shell_core::tasks::only(&self.tasks[open_end..], pins, here);

        let mut sec2_open = Vec::with_capacity(sec2_all.len());
        let mut sec2_closed_pins = Vec::new();
        for t in sec2_all {
            if !t.windows.is_empty() {
                sec2_open.push(t);
            } else {
                sec2_closed_pins.push(t);
            }
        }

        let permanent_count = sec1.len();
        let open_priority_count = sec2_open.len();
        let mut tasks = sec1;
        tasks.extend(sec2_open);
        tasks.extend(sec2_closed_pins);
        tasks.extend(sec3_pins);
        blj_shell_core::tasks::Sections {
            tasks,
            permanent_count,
            open_priority_count,
        }
    }
    /// The windows an app button of that screen stands for, front to back. If they are all elsewhere, those.
    pub fn windows_on(&self, id: &str, monitor: isize) -> Vec<&os::wins::Win> {
        let all: Vec<_> = self.wins.iter().filter(|w| self.owner.get(&w.hwnd).is_some_and(|o| o == id)).collect();
        let own: Vec<_> = all.iter().copied().filter(|w| w.monitor == monitor).collect();
        if own.is_empty() || !self.own_only(monitor) {
            all
        } else {
            own
        }
    }
    pub fn pill(&self) -> Pill {
        let now = Instant::now();
        let toast = self.toast.as_ref().map(|t| t.until).filter(|t| *t > now);
        let shot = self.shot.map(|s| s.until).filter(|t| *t > now);
        if self.volume_until.is_some_and(|t| t > now) {
            Pill::Volume
        } else if self.osd.as_ref().is_some_and(|o| o.until > now) {
            Pill::Osd
        } else if shot.is_some() && shot > toast {
            // Of these two whichever came last.
            Pill::Shot
        } else if toast.is_some() {
            Pill::Toast
        } else if self.code.as_ref().is_some_and(|c| c.until > now) {
            Pill::Code
        } else if self.timer.is_some() {
            Pill::Timer
        } else if self.track.as_ref().is_some_and(|t| t.playing) {
            Pill::Media
        } else if let Some(i) = self.next_event() {
            Pill::Next(i)
        } else if !self.busy_agents().is_empty() {
            Pill::Agents
        } else if self.track.is_some() {
            Pill::Media
        } else {
            Pill::Idle
        }
    }
    /// T3 Code, if it is installed.
    pub fn t3(&self) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.name.starts_with("T3 Code"))
    }
    /// The agents that wait for the user, or else those at work, if that is of interest.
    pub fn busy_agents(&self) -> Vec<&Agent> {
        let all = || self.agents.iter().flatten();
        let waiting: Vec<_> = all().filter(|a| a.phase.waits()).collect();
        if waiting.is_empty() && self.cfg.alerts.agents == Agents::All {
            all().filter(|a| a.phase == Phase::Working).collect()
        } else {
            waiting
        }
    }
    /// Does a program want the user?
    pub fn alert(&self, t: &Task) -> bool {
        t.windows.iter().any(|w| self.attention.contains(w)) || !t.windows.is_empty() && self.t3().is_some_and(|a| a.id == t.id) && self.agents.iter().flatten().any(|a| a.phase.waits())
    }
    /// An event starting within the hour.
    fn next_event(&self) -> Option<usize> {
        self.events.iter().position(|e| !e.all_day && e.start >= self.now - 300 && e.start <= self.now + 3600)
    }
    /// Events of one day, own ones included, in order: start, end, title, place, index of an own event.
    pub fn agenda(&self, day: Date) -> Vec<(i64, i64, String, String, Option<usize>)> {
        let (a, b) = (day.at(0), day.add(1).at(0));
        let mut v: Vec<_> = self
            .events
            .iter()
            .filter(|e| e.start < b && e.end.max(e.start + 1) > a)
            .map(|e| (if e.all_day { a } else { e.start }, if e.all_day { b } else { e.end }, e.title.clone(), e.place.clone(), None))
            .collect();
        v.extend(self.own.iter().enumerate().filter(|(_, e)| e.start >= a && e.start < b).map(|(i, e)| (e.start, e.start, e.title.clone(), String::new(), Some(i))));
        v.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));
        v
    }
    pub fn unread(&self) -> usize {
        self.notes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_second_screen_shows_what_is_on_it() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None });
        st.main = 1;
        for (hwnd, id, monitor) in [(10, "a", 1), (11, "a", 2), (12, "b", 1)] {
            st.wins.push(os::wins::Win { hwnd, title: "x".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: false, monitor });
            st.owner.insert(hwnd, id.into());
        }
        let task = |id: &str, windows: &[isize], pinned| Task { id: id.into(), windows: windows.to_vec(), pinned };
        st.tasks = vec![task("pin", &[], true), task("a", &[10, 11], false), task("b", &[12], false)];
        let shown = |st: &State, m| st.tasks_on(m).iter().map(|t| format!("{}{}", t.id, t.windows.len())).collect::<Vec<_>>().join(" ");
        let windows = |st: &State, id, m| st.windows_on(id, m).iter().map(|w| w.hwnd).collect::<Vec<_>>();
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "pin0 a2 b1".into()));
        st.cfg.bar.apps_on = AppsOn::MainAndOwn;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "a1".into()));
        assert_eq!((windows(&st, "a", 1), windows(&st, "a", 2)), (vec![10, 11], vec![11]));
        assert_eq!(windows(&st, "b", 2), [12], "better the one elsewhere than a second one");
        st.cfg.bar.apps_on = AppsOn::Own;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a1 b1".into(), "a1".into()));
        // With a single bar nothing may go missing.
        st.cfg.bar.all_screens = false;
        assert_eq!(shown(&st, 1), "pin0 a2 b1");
    }
    #[test]
    fn a_holiday_lasts_all_day() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None });
        let d = Date::new(2026, 12, 24);
        st.events = vec![Event { title: "Holiday".into(), place: String::new(), start: d.at(0), end: d.add(2).at(0), all_day: true }];
        for day in [d, d.add(1)] {
            let v = st.agenda(day);
            assert_eq!((v.len(), v[0].0, v[0].1), (1, day.at(0), day.add(1).at(0)));
        }
        assert!(st.agenda(d.add(2)).is_empty());
    }

    #[test]
    fn wave_state_play_rise_and_pause_sink_and_idle_stop() {
        let mut w = WaveState::default();
        let pal = w.colors();
        let loud = [0.6, 0.5, 0.4, 0.3, 0.2];
        assert_eq!(w.envelope(), 0.0);
        assert!(!w.is_animating(false, false));

        // 300 ms play rise -> 1.0
        for _ in 0..15 {
            w.step(true, &loud, pal, "track-a", false, 0.020);
        }
        assert!((w.envelope() - 1.0).abs() < 1e-4, "expected 1.0 after 300ms, got {}", w.envelope());
        assert!(w.bands().iter().any(|&b| b > 0.1));
        assert!(w.is_animating(true, false));

        // 400 ms pause sink -> 0.0 and stops animating once settled flat
        for _ in 0..20 {
            w.step(false, &[0.0; os::audio::BANDS], pal, "track-a", false, 0.020);
        }
        assert_eq!(w.envelope(), 0.0);
        assert!(!w.is_animating(false, false));
    }

    #[test]
    fn wave_state_prolonged_silence_sinks_to_flat_and_wakes_on_audio() {
        let mut w = WaveState::default();
        let pal = w.colors();
        w.step(true, &[0.7; os::audio::BANDS], pal, "track-a", false, 0.300);
        assert_eq!(w.envelope(), 1.0);

        // Brief silence (< 400 ms) keeps waveform alive.
        for _ in 0..10 {
            w.step(true, &[0.0; os::audio::BANDS], pal, "track-a", false, 0.025);
        }
        assert_eq!(w.envelope(), 1.0);
        assert!(w.is_animating(true, false));

        // Cross 400 ms silence hold, then sink over 400 ms -> flat and stops animating.
        for _ in 0..30 {
            w.step(true, &[0.0; os::audio::BANDS], pal, "track-a", false, 0.025);
        }
        assert_eq!(w.envelope(), 0.0);
        assert!(!w.is_animating(true, false));

        // Silent frames keep it asleep; audible audio wakes it and allows envelope to rise again.
        assert!(!w.wake_on_audio(&[0.0; os::audio::BANDS]));
        assert!(!w.is_animating(true, false));
        let loud = [0.5, 0.3, 0.2, 0.1, 0.05];
        assert!(w.wake_on_audio(&loud));
        assert!(w.is_animating(true, false));
        w.step(true, &loud, pal, "track-a", false, 0.016);
        assert!(w.envelope() > 0.0);
    }

    #[test]
    fn wave_state_track_change_flattens_and_crossfades_palette() {
        let mut w = WaveState::default();
        let pal_a = w.colors();
        let loud = [0.7; os::audio::BANDS];
        w.step(true, &loud, pal_a, "track-a", false, 0.300);
        assert_eq!(w.envelope(), 1.0);
        assert!(w.bands().iter().any(|&b| b > 0.1));

        let pal_b = [
            blj_shell_core::color::rgb(0xef4444),
            blj_shell_core::color::rgb(0x22c55e),
            blj_shell_core::color::rgb(0xa855f7),
        ];
        // Switching tracks resets envelope/bands to 0 and initiates 500ms palette crossfade.
        w.step(true, &loud, pal_b, "track-b", false, 0.0);
        assert_eq!(w.envelope(), 0.0);
        assert_eq!(w.bands(), [0.0; 3]);
        assert!(w.is_animating(true, false));

        // Rises smoothly back to 1.0 over 300ms while palette finishes crossfading at 500ms.
        w.step(true, &loud, pal_b, "track-b", false, 0.150);
        assert!((w.envelope() - 0.5).abs() < 1e-4);
        assert_ne!(w.colors(), pal_b);
        w.step(true, &loud, pal_b, "track-b", false, 0.150);
        assert!((w.envelope() - 1.0).abs() < 1e-4);
        w.step(true, &loud, pal_b, "track-b", false, 0.200);
        assert_eq!(w.colors(), pal_b);
    }

    #[test]
    fn wave_state_palette_crossfade_takes_500ms() {
        let mut w = WaveState::default();
        let start = w.colors();
        let next = [
            blj_shell_core::color::rgb(0xef4444),
            blj_shell_core::color::rgb(0x22c55e),
            blj_shell_core::color::rgb(0xa855f7),
        ];
        w.step(false, &[0.0; os::audio::BANDS], next, "track-b", false, 0.250);
        assert!(w.is_animating(false, false), "palette crossfade still active at 250ms");
        let mid = w.colors();
        assert!((mid[0].r - start[0].mix(next[0], 0.5).r).abs() < 1e-4);

        w.step(false, &[0.0; os::audio::BANDS], next, "track-b", false, 0.250);
        assert_eq!(w.colors(), next);
        assert!(!w.is_animating(false, false), "stops animating once 500ms crossfade finishes");
    }

    #[test]
    fn wave_state_reduced_motion_keeps_envelope_zero_and_stops() {
        let mut w = WaveState::default();
        let pal = w.colors();
        w.step(true, &[0.8; os::audio::BANDS], pal, "track-c", true, 0.300);
        assert_eq!(w.envelope(), 0.0);
        assert_eq!(w.bands(), [0.0; 3]);
        assert!(!w.is_animating(true, true));

        // Toggling reduced motion on mid-animation snaps envelope/bands to 0 immediately.
        w.step(true, &[0.8; os::audio::BANDS], pal, "track-c", false, 0.300);
        assert_eq!(w.envelope(), 1.0);
        w.step(true, &[0.8; os::audio::BANDS], pal, "track-c", true, 0.016);
        assert_eq!(w.envelope(), 0.0);
        assert_eq!(w.bands(), [0.0; 3]);
        assert!(!w.is_animating(true, true));
    }

    #[test]
    fn wave_state_track_change_while_paused_resets_and_crossfades_palette() {
        let mut w = WaveState::default();
        let pal_a = w.colors();
        w.step(true, &[0.8; os::audio::BANDS], pal_a, "track-a", false, 0.300);
        assert_eq!(w.envelope(), 1.0);

        let pal_b = [
            blj_shell_core::color::rgb(0x38bdf8),
            blj_shell_core::color::rgb(0xf97316),
            blj_shell_core::color::rgb(0xfacc15),
        ];
        w.step(false, &[0.0; os::audio::BANDS], pal_b, "track-b", false, 0.0);
        assert_eq!(w.envelope(), 0.0);
        assert!(w.is_animating(false, false));

        w.step(false, &[0.0; os::audio::BANDS], pal_b, "track-b", false, 0.500);
        assert_eq!(w.colors(), pal_b);
        assert!(!w.is_animating(false, false));
    }

    #[test]
    fn task_sections_on_preserves_counts_per_monitor() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None });
        st.main = 1;
        for (hwnd, id, monitor) in [(10, "p1", 1), (11, "open_pin", 2), (12, "open1", 1), (13, "open2", 2)] {
            st.wins.push(os::wins::Win { hwnd, title: "x".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: false, monitor });
            st.owner.insert(hwnd, id.into());
        }
        let task = |id: &str, windows: &[isize], pinned| Task { id: id.into(), windows: windows.to_vec(), pinned };
        // Section 1: p1 (on mon 1), p2 (closed); Section 2a: open_pin (pinned, on mon 2), open1 (mon 1), open2 (mon 2); Section 3: closed_pin
        st.tasks = vec![
            task("p1", &[10], true),
            task("p2", &[], true),
            task("open_pin", &[11], true),
            task("open1", &[12], false),
            task("open2", &[13], false),
            task("closed_pin", &[], true),
        ];
        st.permanent_count = 2;
        st.open_priority_count = 3;

        // MainAndOwn: main gets all sections unchanged; monitor 2 gets only its own windows.
        st.cfg.bar.apps_on = AppsOn::MainAndOwn;
        let m1 = st.task_sections_on(1);
        assert_eq!((m1.permanent_count, m1.open_priority_count, m1.tasks.len()), (2, 3, 6));
        let m2 = st.task_sections_on(2);
        assert_eq!((m2.permanent_count, m2.open_priority_count), (0, 2));
        assert_eq!(m2.tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["open_pin", "open2"]);

        // Own: main keeps permanent pins + closed pins, and moves open_pin (no window on mon 1) to Section 3.
        st.cfg.bar.apps_on = AppsOn::Own;
        let m1_own = st.task_sections_on(1);
        assert_eq!((m1_own.permanent_count, m1_own.open_priority_count), (2, 1));
        assert_eq!(
            m1_own.tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["p1", "p2", "open1", "open_pin", "closed_pin"]
        );
        let m2_own = st.task_sections_on(2);
        assert_eq!((m2_own.permanent_count, m2_own.open_priority_count), (0, 2));
        assert_eq!(m2_own.tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["open_pin", "open2"]);
    }
}
