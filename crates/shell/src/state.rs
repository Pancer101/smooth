//! Everything the interface can show, and everything it can ask for.
use smooth_compose::Bitmap;
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Agents, AppsOn, Config, GamesLook, Island};
use smooth_core::date::{minutes, Date};
use smooth_core::edit::TextBox;
use smooth_core::feeds::{Town, Weather};
use smooth_core::games::Game;
use smooth_core::ics::Event;
use smooth_core::release::{Release, Version};
use smooth_core::shortcut::{Chord, Clash};
use smooth_core::start::{Folder, StartPins, Tile};
use smooth_core::stash::{Sort, Stash};
use smooth_core::store::{OwnEvent, ScreenTime, Todo};
use smooth_core::tasks::Task;
use smooth_core::usage::Plan;
use smooth_motion::{Animated, Motion};
use smooth_platform as os;
use smooth_platform::image::Pixels;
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
    StartFolder(u32),
    Games,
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
    /// The windows of one app.
    Windows(String),
    Folder(String, smooth_core::folders::View),
    /// One of them, taken from there by the pointer.
    Carried(isize),
    Menu(Menu),
    Tip(String),
    NotifIsland(u64),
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
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    AiDetail,
    App(String),
    StartApp(String),
    StartFolder(u32),
    Game(String),
    /// Asks first: many uninstallers do not.
    Uninstall(String),
    File(String),
    Bar,
    Power,
    /// The languages to choose from.
    Language,
    Stash(u64),
    /// A program that may have nothing but its icon in the notification area.
    Tray(Option<u32>, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Look,
    Bar,
    Games,
    Home,
    Search,
    Alerts,
    Keys,
    Ai,
    Feeds,
    Privacy,
    About,
}
impl Page {
    pub const ALL: [Page; 12] = [Page::General, Page::Look, Page::Bar, Page::Games, Page::Home, Page::Search, Page::Alerts, Page::Keys, Page::Ai, Page::Feeds, Page::Privacy, Page::About];

    pub fn settings_groups(self) -> &'static [SettingsGroup] {
        use SettingsGroup::*;
        match self {
            Self::Look => &[Windows],
            Self::Bar => &[Screens, AutoHide, Disk, Batteries, BarAi],
            Self::Games => &[GameCards],
            Self::Alerts => &[NotificationIsland],
            Self::Ai => &[AiIsland],
            Self::Privacy => &[Clipboard],
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Stash,
    Todo,
    Notes,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiTab {
    #[default]
    Limits,
    Agents,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Search,
    FolderName,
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
    Font,
    Filter,
    /// The search in what was copied.
    Clips,
    /// The search in the games.
    Games,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slide {
    Volume,
    Brightness(isize),
    App(String),
    Seek(u64),
    Tint,
    Shadow,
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

/// Which programs of Claude tell its limits. Claude Code has to be connected; the app is read as well then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Claude {
    Off,
    App,
    Code,
}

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
    /// Start a game.
    Play(String),
    /// Bring this one of the games to the front, or start it if it is there.
    Game(usize),
    /// Choose a program to list with the games.
    AddGame,
    /// Choose a picture for a game, or go back to that of its shop.
    ChoosePicture(String),
    ResetPicture(String),
    /// Look for the games and all their pictures again.
    FindGames,
    /// Wait for the keys of a shortcut, or no longer.
    Learn(bool),
    /// The shortcut for the games.
    Shortcut(Option<Chord>),
    Admin(String),
    NewWindow(String),
    Pin(String),
    Unpin(String),
    StartPin(String, bool),
    ImportStart,
    ApplyStart(smooth_core::start_import::Mode),
    CancelStartImport,
    UndoStartImport,
    StartTile(Tile),
    EditFolder(u32),
    Ungroup(u32),
    MoveOut(u32, String),
    Uninstall(String),
    HideApp(String),
    ChooseIcon(String),
    ResetIcon(String),
    CloseApp(String),
    EndTask(String),
    EndProcess(u32),
    Window(isize),
    ShowDesktop,
    CloseWindow(isize),
    Media(os::media::Cmd),
    Timer(i64),
    Focus,
    TimerPause,
    TimerStop,
    Tab(Tab),
    AiTab(AiTab),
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
    NoteOpen(u64),
    /// Show a thread of T3 Code.
    Agent(String),
    CodexThread(String),
    /// Focus the window running a standalone coding agent.
    FocusAgent {
        pid: u32,
        tool: String,
    },
    /// Focus or launch the T3 Code desktop window.
    OpenT3,
    /// Snap T3 Code into a compact always-on-top sidecar window, or restore it.
    ToggleMiniT3,
    /// Switch the Agents panel between compact active-only view and all services.
    ToggleAgentsCompact,
    NoteDismiss(u64),
    IslandDismiss(u64),
    NotesClear,
    TestNotification,
    CopyCode,
    Day(Date),
    Month,
    EventDelete(usize),
    Field(Field),
    Submit(Field),
    Slide(Slide),
    Result(usize),
    Session(Session),
    Wifi(bool),
    RefreshWifi,
    RefreshBatteries,
    DeviceSettings(smooth_core::bluetooth::DeviceKind, u128),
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
    Set(Change),
    ToggleSettingsGroup(SettingsGroup),
    Autostart(bool),
    Claude(Claude),
    /// Ask for a new version now.
    LookForUpdate,
    Update,
    ColorPicker,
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

#[derive(Clone, Debug)]
pub struct NotifIsland {
    pub toast: Toast,
    pub phase: smooth_core::island::Phase,
    pub until: Instant,
    pub hold: Duration,
    /// `None` shows on every screen (`IslandScreen::All`).
    pub monitor: Option<isize>,
    pub seq: u64,
}

impl NotifIsland {
    pub fn shows_on(&self, monitor: isize) -> bool {
        self.monitor.is_none_or(|m| m == monitor)
    }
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
pub enum Pill {
    /// Agents that wait or work, when there is nothing else to tell.
    Agents,
    Volume,
    Toast,
    Shot,
    Code,
    Timer,
    Media,
    /// When it starts, and its title.
    Next(i64, String),
    Idle,
}

#[derive(Default)]
pub enum StartImport {
    #[default]
    Idle,
    Reading(Instant),
    Ready(StartPins),
    Failed,
}

/// Stable identities for independent disclosures, regardless of language or row order.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SettingsGroup {
    Windows,
    Screens,
    AutoHide,
    Disk,
    Batteries,
    GameCards,
    NotificationIsland,
    BarAi,
    AiIsland,
    Clipboard,
}

impl SettingsGroup {
    pub fn available(self, cfg: &Config) -> bool {
        use smooth_core::config::{Hide, WindowMotion};
        match self {
            Self::Windows => matches!(cfg.look.windows, WindowMotion::Scale | WindowMotion::Sweep | WindowMotion::Peel),
            Self::Screens => cfg.bar.all_screens,
            Self::AutoHide => cfg.bar.hide == Hide::Never,
            Self::Disk => cfg.bar.order.contains(&Island::Disk),
            Self::Batteries => cfg.bar.order.contains(&Island::Batteries),
            Self::GameCards => cfg.games.look != GamesLook::Icons,
            Self::NotificationIsland => cfg.alerts.island,
            Self::BarAi | Self::AiIsland => cfg.bar.order.contains(&Island::Ai),
            Self::Clipboard => cfg.feeds.clipboard,
        }
    }
}

/// Sample every section at the same instant for both measurement and all painted strips.
pub struct SettingsGroups {
    slides: HashMap<SettingsGroup, Animated>,
    // The game card heading itself disappears in Icons mode. Keep the outgoing layout while folding.
    game_heading: Option<(GamesLook, Animated)>,
    frame: Instant,
}

impl SettingsGroups {
    fn new(frame: Instant) -> Self {
        Self { slides: HashMap::new(), game_heading: None, frame }
    }

    pub fn open(&self, group: SettingsGroup) -> bool {
        self.slides.get(&group).is_some_and(|s| s.target() == 1.0)
    }

    pub fn progress(&self, group: SettingsGroup) -> f32 {
        self.slides.get(&group).map_or(0.0, |s| s.value(self.frame).clamp(0.0, 1.0))
    }

    pub fn toggle(&mut self, group: SettingsGroup, now: Instant, motion: Motion) {
        self.set_open(group, !self.open(group), now, motion);
    }

    fn set_open(&mut self, group: SettingsGroup, open: bool, now: Instant, motion: Motion) {
        let slide = self.slides.entry(group).or_insert_with(|| Animated::new(0.0));
        slide.go(now, if open { 1.0 } else { 0.0 }, motion.feedback());
        self.frame = now;
    }

    /// Only reveal newly available controls on the page where the user made the change.
    /// Other edits leave manually folded sections alone.
    pub fn changed(&mut self, page: Page, was: &Config, cfg: &Config, now: Instant, motion: Motion) {
        for &group in page.settings_groups() {
            let enabled = group.available(cfg);
            if enabled == group.available(was) {
                continue;
            }
            if self.open(group) != enabled {
                self.set_open(group, enabled, now, motion);
            }
            if group == SettingsGroup::GameCards {
                let target = if enabled { 1.0 } else { 0.0 };
                let (look, slide) = self.game_heading.get_or_insert_with(|| (was.games.look, Animated::new(1.0 - target)));
                *look = if enabled { cfg.games.look } else { was.games.look };
                slide.go(now, target, motion.feedback());
            }
        }
    }

    pub fn game_cards(&self, current: GamesLook) -> (GamesLook, f32) {
        match self.game_heading {
            Some((old, slide)) => (if current == GamesLook::Icons { old } else { current }, slide.value(self.frame).clamp(0.0, 1.0)),
            None => (current, if current == GamesLook::Icons { 0.0 } else { 1.0 }),
        }
    }

    /// Return whether another frame is needed. A disabled parent folds up too.
    pub fn advance(&mut self, now: Instant, cfg: &Config, motion: Motion) -> bool {
        self.frame = now;
        if self.game_heading.is_some_and(|(_, slide)| motion.reduced || slide.settled(now)) {
            self.game_heading = None;
        }
        let mut moving = self.game_heading.is_some();
        self.slides.retain(|group, slide| {
            if slide.target() != 0.0 && !group.available(cfg) {
                slide.go(now, 0.0, motion.feedback());
            }
            if motion.reduced {
                slide.set(slide.target());
            }
            let active = !slide.settled(now);
            moving |= active;
            active || slide.target() != 0.0
        });
        moving
    }
}

pub struct State {
    pub cfg: Config,
    /// Open sections in Settings, independent of the saved settings.
    pub settings_groups: SettingsGroups,
    pub look: os::util::SystemLook,
    pub pal: Palette,
    /// Taken from the wallpaper.
    pub accent: Color,
    /// Local time in seconds.
    pub now: i64,
    pub user: String,

    pub apps: Vec<os::apps::App>,
    pub games: Vec<Game>,
    /// The first game in view, or the first row of them.
    pub games_from: usize,
    /// The colours of games, by the key of the picture they are from.
    pub tints: RefCell<HashMap<String, Color>>,
    /// The next keys pressed are to be the shortcut for the games.
    pub learning: bool,
    /// The one that was pressed, if somebody else uses it.
    pub clash: Option<(Chord, Clash)>,
    pub wins: Vec<os::wins::Win>,
    /// Window → app id.
    pub owner: HashMap<isize, String>,
    pub names: HashMap<String, String>,
    pub active: isize,
    pub attention: HashSet<isize>,
    pub tasks: Vec<Task>,
    pub order: Vec<String>,
    pub pin_gap: Option<(isize, usize)>,
    pub folder_request: u64,
    pub folder: crate::folders::Contents,
    pub taskbar_pins: Vec<String>,
    /// The same pins as Windows keeps them.
    pub shortcuts: Vec<smooth_core::tasks::Shortcut>,
    pub icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    pub wanted: RefCell<HashSet<String>>,
    /// Pictures that were looked for in vain.
    pub failed: RefCell<HashSet<String>>,

    pub track: Option<os::media::Track>,
    pub seeking: Option<(u64, f64)>,
    /// Only the music pill under the pointer shows transport controls.
    pub music_keys: Option<isize>,
    pub players: Vec<os::media::Player>,
    pub cover: Option<(Arc<Pixels>, Rc<Bitmap>, Option<Color>)>,
    pub levels: [f32; os::audio::BANDS],
    pub sound: os::audio::Sound,
    pub mixer: bool,
    pub net: os::net::Net,
    pub batteries: Vec<smooth_core::batteries::Battery>,
    pub refreshing_batteries: bool,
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
    local_seq: u64,
    pub notes_denied: bool,
    pub toast: Option<Toast>,
    pub notif_islands: Vec<NotifIsland>,
    pub notif_seq: u64,
    /// The threads of T3 Code, once they are known.
    pub agents: Option<Vec<Agent>>,
    pub code: Option<Code>,
    pub shot: Option<Shot>,
    pub volume_until: Option<Instant>,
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
    pub ai_tab: AiTab,
    pub day: Date,
    pub month: bool,
    pub drafts: BTreeMap<Field, TextBox>,
    pub field: Option<Field>,
    pub results: Vec<Hit>,
    pub start_folder: Option<u32>,
    pub start_import: StartImport,
    /// One undo until the next edit. The inner None means Start followed the bar.
    pub start_undo: Option<Option<StartPins>>,
    pub pin_drag: Option<smooth_core::start::Drag>,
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
    pub autostart: bool,
    /// Show only active/recent services in a slimmer Agents panel.
    pub agents_compact: bool,
    /// Whether T3 Code is currently snapped into compact always-on-top mode.
    pub t3_mini: bool,
}

impl State {
    pub fn new(cfg: Config, look: os::util::SystemLook) -> State {
        let accent = smooth_core::color::rgb(0x7aa2f7);
        let now = os::util::local_now();
        State {
            pal: Palette::new(true, accent, cfg.look.tint),
            cfg,
            settings_groups: SettingsGroups::new(Instant::now()),
            look,
            accent,
            now,
            user: String::new(),
            apps: vec![],
            games: vec![],
            games_from: 0,
            tints: Default::default(),
            learning: false,
            clash: None,
            wins: vec![],
            owner: Default::default(),
            names: Default::default(),
            active: 0,
            attention: Default::default(),
            agents: None,
            tasks: vec![],
            order: vec![],
            pin_gap: None,
            folder_request: 0,
            folder: Default::default(),
            taskbar_pins: vec![],
            shortcuts: vec![],
            icons: Default::default(),
            wanted: Default::default(),
            failed: Default::default(),
            track: None,
            seeking: None,
            music_keys: None,
            players: vec![],
            cover: None,
            levels: Default::default(),
            sound: Default::default(),
            mixer: false,
            net: Default::default(),
            batteries: vec![],
            refreshing_batteries: false,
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
            local_seq: u32::MAX.into(),
            notes_denied: false,
            toast: None,
            notif_islands: vec![],
            notif_seq: 0,
            code: None,
            shot: None,
            volume_until: None,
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
            ai_tab: AiTab::default(),
            day: Date::of(now),
            month: false,
            drafts: Default::default(),
            field: None,
            results: vec![],
            start_folder: None,
            start_import: StartImport::Idle,
            start_undo: None,
            pin_drag: None,
            clips: vec![],
            sort: Sort::All,
            selected: 0,
            screen_day: 0,
            wifi_ask: None,
            switch: vec![],
            monitor: 0,
            main: 0,
            claude_ready: false,
            autostart: false,
            agents_compact: false,
            t3_mini: false,
        }
    }
    pub fn today(&self) -> Date {
        Date::of(self.now)
    }
    pub fn h24(&self) -> bool {
        use smooth_core::config::Clock;
        match self.cfg.general.clock {
            Clock::Auto => self.look.h24,
            Clock::H24 => true,
            Clock::H12 => false,
        }
    }
    pub fn clock(&self, minutes: i64) -> String {
        smooth_core::date::clock(minutes, self.h24())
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
    /// A Windows refresh knows nothing about Telegram's custom popups.
    pub fn windows_notes(&mut self, notes: Vec<os::notify::Note>) {
        self.notes.retain(os::notify::Note::local);
        if self.notes.is_empty() {
            self.notes = notes;
        } else {
            self.notes.extend(notes);
            self.notes.sort_by_key(|n| std::cmp::Reverse(n.at));
        }
    }
    pub fn telegram_note(&mut self, exe: String, text: Option<(String, String)>, at: i64) -> os::notify::Note {
        let aumid = self.apps.iter().find(|a| a.target.eq_ignore_ascii_case(&exe)).map_or(exe, |a| a.id.clone());
        let (title, body) = text.unwrap_or_else(|| ("Telegram".into(), smooth_core::i18n::tr("New message").into()));
        self.local_seq += 1;
        let note = os::notify::Note { id: self.local_seq, app: "Telegram".into(), aumid, title, body, at, face: None, link: None, asks: false };
        self.notes.insert(0, note.clone());
        // Unlike Windows, Telegram cannot tell us when to retire old previews.
        let mut count = 0;
        self.notes.retain(|n| {
            count += usize::from(n.local());
            !n.local() || count <= 32
        });
        note
    }
    /// An island can outlive its entry in the notification list.
    pub fn notification(&self, id: u64) -> Option<&os::notify::Note> {
        self.notes.iter().chain(self.toast.iter().map(|t| &t.note)).chain(self.notif_islands.iter().map(|i| &i.toast.note)).find(|n| n.id == id)
    }
    /// Pills and islands can show copies of notifications already on the list.
    pub fn ai_notes(&self) -> impl Iterator<Item = (&'static str, &os::notify::Note)> {
        self.notes.iter().filter_map(|n| Some((smooth_core::toast::ai_sender(&n.aumid, &n.app)?, n)))
    }
    /// One dot per finished chat with an unread response, independent of Windows notifications.
    pub fn unread_completions(&self) -> usize {
        self.agents.iter().flatten().filter(|a| a.unread_completion()).count()
    }
    /// The app behind a notification. Some programs send theirs under a name of their own.
    pub fn sender(&self, n: &os::notify::Note) -> String {
        let (id, name) = (&n.aumid, &n.app);
        let under = |a: &str| id.strip_prefix(a).is_some_and(|r| r.starts_with('.'));
        let app = self.apps.iter().find(|a| a.id.eq_ignore_ascii_case(id)).or_else(|| self.apps.iter().filter(|a| under(&a.id)).max_by_key(|a| a.id.len()));
        app.or_else(|| self.apps.iter().find(|a| !name.is_empty() && a.name.eq_ignore_ascii_case(name))).map_or(id, |a| &a.id).clone()
    }
    pub fn notification_window(&self, note: &os::notify::Note, sender: &str) -> Option<(isize, u32)> {
        self.sender_window(sender, &note.aumid, &note.title)
    }
    pub fn codex_window(&self) -> Option<(isize, u32)> {
        let id = smooth_core::toast::CODEX_APP;
        self.sender_window(id, id, "")
    }
    fn sender_window(&self, sender: &str, aumid: &str, title: &str) -> Option<(isize, u32)> {
        if sender.is_empty() {
            return None;
        }
        let matches = |w: &&os::wins::Win| {
            self.owner.get(&w.hwnd).is_some_and(|id| id.eq_ignore_ascii_case(sender))
                || !w.aumid.is_empty() && (w.aumid.eq_ignore_ascii_case(aumid) || w.aumid.eq_ignore_ascii_case(sender))
                || w.exe.eq_ignore_ascii_case(sender)
        };
        let wins: Vec<_> = self.wins.iter().filter(matches).collect();
        let title = title.trim().to_lowercase();
        if !title.is_empty() {
            let mut titled = wins.iter().filter(|w| w.title.to_lowercase().contains(&title));
            if let Some(w) = titled.next().filter(|_| titled.next().is_none()) {
                return Some((w.hwnd, w.pid));
            }
        }
        let h = smooth_core::tasks::to_show(&wins.iter().map(|w| w.hwnd).collect::<Vec<_>>(), self.active)?;
        wins.iter().find(|w| w.hwnd == h).map(|w| (h, w.pid))
    }
    pub fn app_name(&self, id: &str) -> String {
        if smooth_core::folders::folder(id) {
            return smooth_core::folders::title(id).into();
        }
        if let Some(a) = self.app(id) {
            return a.name.clone();
        }
        self.names.get(id).cloned().unwrap_or_else(|| os::util::file_stem(id))
    }
    pub fn app(&self, id: &str) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.id == id)
    }
    pub fn game(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }
    /// The first of these pictures that can be shown, and its key. The picture is missing while it is on the way.
    pub fn first(&self, keys: impl IntoIterator<Item = String>) -> Option<(String, Option<Rc<Bitmap>>)> {
        keys.into_iter().find_map(|k| {
            let b = self.icon(&k);
            (b.is_some() || !self.failed.borrow().contains(&k)).then_some((k, b))
        })
    }
    /// The colour of a picture, once it is there.
    pub fn tint(&self, key: &str) -> Option<Color> {
        if let Some(c) = self.tints.borrow().get(key) {
            return Some(*c);
        }
        let c = self.icon(key)?.colour().unwrap_or(smooth_core::color::rgb(0x8a8f9c));
        self.tints.borrow_mut().insert(key.into(), c);
        Some(c)
    }
    /// The windows of a game. Many are started by something else, so the folder counts.
    pub fn game_windows(&self, g: &Game) -> Vec<&os::wins::Win> {
        self.wins.iter().filter(|w| self.owner.get(&w.hwnd) == Some(&g.id) || g.owns(&w.exe)).collect()
    }
    pub fn pins(&self) -> &[String] {
        self.cfg.bar.pins.as_deref().unwrap_or(&self.taskbar_pins)
    }
    pub fn start_pins(&self) -> StartPins {
        self.cfg.bar.start_pins.clone().unwrap_or_else(|| StartPins::from_bar(self.pins()))
    }
    pub fn start_folder(&self) -> Option<&Folder> {
        self.cfg.bar.start_pins.as_ref()?.folder(self.start_folder?)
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
        smooth_core::tasks::only(&self.tasks, monitor == self.main, |h| self.wins.iter().any(|w| w.hwnd == h && w.monitor == monitor))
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
        let toast = (!self.cfg.alerts.island).then(|| self.toast.as_ref().map(|t| t.until).filter(|t| *t > now)).flatten();
        let shot = self.shot.map(|s| s.until).filter(|t| *t > now);
        if self.volume_until.is_some_and(|t| t > now) {
            Pill::Volume
        } else if shot.is_some() && shot > toast {
            // Of these two whichever came last.
            Pill::Shot
        } else if toast.is_some() {
            Pill::Toast
        } else if self.code.as_ref().is_some_and(|c| c.until > now) {
            Pill::Code
        } else if self.timer.is_some() {
            Pill::Timer
        } else if self.track.as_ref().is_some_and(|t| t.playing || self.music_keys.is_some()) {
            Pill::Media
        } else if let Some((start, title)) = self.next_event() {
            Pill::Next(start, title.into())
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
        if self.cfg.alerts.agents == Agents::Off {
            return vec![];
        }
        let all = || self.agents.iter().flatten().filter(|a| a.is_t3());
        let waiting: Vec<_> = all().filter(|a| a.phase.waits()).collect();
        if waiting.is_empty() && self.cfg.alerts.agents == Agents::All {
            all().filter(|a| a.phase == Phase::Working).collect()
        } else {
            waiting
        }
    }
    /// Does a program want the user?
    pub fn alert(&self, t: &Task) -> bool {
        t.windows.iter().any(|w| self.attention.contains(w))
            || !t.windows.is_empty() && self.cfg.alerts.agents != Agents::Off && self.t3().is_some_and(|a| a.id == t.id) && self.agents.iter().flatten().any(|a| a.is_t3() && a.phase.waits())
    }
    /// The first event starting within the hour, own ones included.
    fn next_event(&self) -> Option<(i64, &str)> {
        let events = self.events.iter().filter(|e| !e.all_day).map(|e| (e.start, e.title.as_str()));
        // Without a time they are kept at midnight.
        let own = self.own.iter().filter(|e| minutes(e.start) != 0).map(|e| (e.start, e.title.as_str()));
        events.chain(own).filter(|e| (self.now - 300..=self.now + 3600).contains(&e.0)).min_by_key(|e| e.0)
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
    fn settings_groups_follow_activation_on_the_current_page_only() {
        use SettingsGroup::*;
        let start = Instant::now();
        let mut groups = SettingsGroups::new(start);
        let mut off = Config::default();
        off.bar.order.retain(|i| *i != Island::Ai);
        let mut on = off.clone();
        on.bar.order.push(Island::Ai);
        let motion = Motion::default();
        groups.changed(Page::Ai, &off, &on, start, motion);
        assert!(groups.open(AiIsland));
        assert!(!groups.open(BarAi));

        // A quick off/on reverses from the current position, even before the first slide settles.
        let halfway = start + Duration::from_millis(55);
        groups.changed(Page::Ai, &on, &off, halfway, motion);
        assert!(groups.advance(halfway, &off, motion));
        assert!(!groups.open(AiIsland));
        let reverse = halfway + Duration::from_millis(45);
        assert!(groups.advance(reverse, &off, motion));
        let position = groups.progress(AiIsland);
        assert!(position > 0.0 && position < 1.0);
        groups.changed(Page::Ai, &off, &on, reverse, motion);
        assert_eq!(groups.progress(AiIsland), position);
        let end = start + Duration::from_secs(1);
        assert!(!groups.advance(end, &on, motion));
        assert_eq!(groups.progress(AiIsland), 1.0);

        let still = Motion { reduced: true, ..motion };
        groups.toggle(AiIsland, end, still);
        let mut edited = on.clone();
        edited.bar.standalone_agents ^= true;
        groups.changed(Page::Ai, &on, &edited, end, still);
        assert!(!groups.open(AiIsland));
        groups.changed(Page::Bar, &off, &on, end, still);
        assert_eq!(groups.progress(BarAi), 1.0);
        assert!(!groups.advance(end, &off, still));
        assert_eq!(groups.progress(BarAi), 0.0);
    }

    #[test]
    fn settings_groups_reverse_in_place_and_stop_when_motion_is_off() {
        let frame = Instant::now();
        let mut options = SettingsGroups::new(frame);
        let mut cfg = Config::default();
        cfg.bar.order.extend([Island::Batteries, Island::Disk]);
        let motion = Motion::default();
        options.toggle(SettingsGroup::Batteries, frame, motion);
        let midway = frame + Duration::from_millis(55);
        assert!(options.advance(midway, &cfg, motion));
        let position = options.progress(SettingsGroup::Batteries);
        assert!(position > 0.0 && position < 1.0);
        options.toggle(SettingsGroup::Batteries, midway, motion);
        assert_eq!(options.progress(SettingsGroup::Batteries), position);
        assert!(!options.open(SettingsGroup::Batteries));
        options.toggle(SettingsGroup::Disk, midway, motion);
        assert!(options.advance(midway + Duration::from_millis(80), &cfg, motion));
        assert!(options.progress(SettingsGroup::Batteries) < position);
        assert!(options.progress(SettingsGroup::Disk) > position);
        let still = Motion { reduced: true, ..motion };
        assert!(!options.advance(midway + Duration::from_millis(90), &cfg, still));
        assert_eq!(options.progress(SettingsGroup::Disk), 1.0);
        assert_eq!(options.progress(SettingsGroup::Batteries), 0.0);
        options.toggle(SettingsGroup::Disk, midway + Duration::from_millis(100), still);
        assert_eq!(options.progress(SettingsGroup::Disk), 0.0);
    }

    #[test]
    fn telegram_previews_survive_windows_refreshes_and_have_distinct_ids() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let exe = r"C:\Apps\Telegram.exe";
        let popup = st.telegram_note(exe.into(), Some(("Анна".into(), "До встречи".into())), 42);
        assert!(popup.local());
        assert_eq!(st.sender(&popup), exe);
        let native = os::notify::Note { id: u32::MAX.into(), at: 44, ..popup.clone() };
        assert!(!native.local());
        st.windows_notes(vec![native.clone()]);
        assert_eq!(st.notes, [native.clone(), popup.clone()]);
        let second = st.telegram_note(exe.into(), None, 45);
        assert_ne!(popup.id, second.id);
        assert_eq!(second.title, "Telegram");
        assert!(!second.body.is_empty());
        assert_eq!(st.notification(popup.id).unwrap().body, "До встречи");
        st.notes.retain(|n| n.id != popup.id);
        st.windows_notes(vec![]);
        assert_eq!(st.notes, [second]);
        st.windows_notes(vec![native.clone()]);
        for at in 46..86 {
            st.telegram_note(exe.into(), None, at);
        }
        assert_eq!(st.notes.len(), 33);
        assert_eq!(st.notes.last(), Some(&native));
        assert_eq!(st.notes[31].at, 54);
    }

    #[test]
    fn island_click_only_opens_the_requested_notification() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let until = Instant::now();
        let toast = |id| Toast {
            note: os::notify::Note {
                id,
                app: "Codex".into(),
                aumid: smooth_core::toast::CODEX_APP.into(),
                title: format!("Task {id}"),
                body: String::new(),
                at: 1,
                link: None,
                face: None,
                asks: false,
            },
            until,
            to: To::Sender,
        };
        st.toast = Some(toast(1));
        for seq in [3, 2] {
            st.notif_islands.push(NotifIsland { toast: toast(seq), phase: smooth_core::island::Phase::Expanded, until, hold: Duration::from_secs(4), monitor: None, seq });
        }
        assert_eq!(st.notification(2).unwrap().title, "Task 2");
        assert_eq!(st.notification(1).unwrap().title, "Task 1");
        assert!(st.notification(4).is_none());
    }

    #[test]
    fn notification_prefers_the_matching_sender_and_window() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let id = smooth_core::toast::CODEX_APP;
        let mut n = os::notify::Note { id: 1, app: "Codex".into(), aumid: id.into(), title: "Build".into(), body: String::new(), at: 1, link: None, face: None, asks: false };
        for (hwnd, app, title) in [(10, "Other", "Build"), (11, id, "Codex"), (12, id, "Build - Codex")] {
            st.wins.push(os::wins::Win { hwnd, title: title.into(), aumid: app.into(), exe: String::new(), pid: hwnd as u32 + 50, minimized: true, monitor: 1 });
        }
        st.active = 11;
        assert_eq!(st.notification_window(&n, &st.sender(&n)), Some((12, 62)));
        n.title.clear();
        assert_eq!(st.notification_window(&n, id), Some((11, 61)));
        st.wins.clear();
        assert_eq!(st.notification_window(&n, id), None);
    }

    #[test]
    fn a_second_screen_shows_what_is_on_it() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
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
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        st.events = vec![Event { title: "Holiday".into(), place: String::new(), start: d.at(0), end: d.add(2).at(0), all_day: true }];
        for day in [d, d.add(1)] {
            let v = st.agenda(day);
            assert_eq!((v.len(), v[0].0, v[0].1), (1, day.at(0), day.add(1).at(0)));
        }
        assert!(st.agenda(d.add(2)).is_empty());
    }
    #[test]
    fn the_pill_shows_events_of_your_own() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        let own = |title: &str, start| OwnEvent { title: title.into(), start };
        st.now = d.at(14 * 60 + 30);
        st.own = vec![own("Later", d.at(16 * 60)), own("Dentist", d.at(15 * 60))];
        assert_eq!(st.pill(), Pill::Next(d.at(15 * 60), "Dentist".into()));
        st.events = vec![Event { title: "Call".into(), place: String::new(), start: d.at(14 * 60 + 45), end: d.at(15 * 60), all_day: false }];
        assert_eq!(st.pill(), Pill::Next(d.at(14 * 60 + 45), "Call".into()));
        // One without a time is kept at midnight, and does not start then.
        st.now = d.at(23 * 60 + 30);
        st.own = vec![own("Birthday", d.add(1).at(0))];
        assert_eq!(st.next_event(), None);
    }
    #[test]
    fn pill_stays_quiet_for_agents_when_alerts_are_off() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.agents = Some(vec![Agent {
            id: "t1".into(),
            title: "Waiting".into(),
            project: "smooth".into(),
            detail: String::new(),
            run: "1".into(),
            phase: Phase::Approval,
            service: smooth_core::agents::Service::Claude,
            provider: "Claude".into(),
            unread: None,
            source: smooth_core::agents::Source::T3Code,
            updated_at: 0,
        }]);
        assert!(st.busy_agents().is_empty());
        st.cfg.alerts.agents = Agents::Needed;
        assert_eq!(st.busy_agents().len(), 1);
    }
}
