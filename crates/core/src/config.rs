//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::color::Color;
use crate::feeds::Town;
use crate::shortcut::Chord;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

macro_rules! choice {
    ($(#[$m:meta])* $n:ident { $($v:ident),+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $n { #[default] $($v),+ }
        impl $n { pub const ALL: &'static [$n] = &[$($n::$v),+]; }
    };
}

choice!(Edge { Bottom, Top });
choice!(
    /// Which open apps the bar of a screen shows, when there is one on every screen. `MainAndOwn`: all of them on the
    /// main one, elsewhere those with a window there. `Own`: on each those with a window there; pins stay on the main one.
    AppsOn { Everywhere, MainAndOwn, Own }
);
choice!(
    /// When the bar leaves by itself.
    Hide { Never, Covered, Always }
);
choice!(
    /// Which limit of an account stands for all of them.
    Number { Fullest, Session, Week }
);
choice!(
    /// What the numbers and rings of the AI limits stand for.
    Count { Left, Used }
);
choice!(
    /// How much of the AI limits the bar shows: only rings, one inside the other, or also words.
    Detail { Rings, Numbers, Icons, Names }
);
choice!(
    /// Which news of the agents in T3 Code the pill tells: none, only when one cannot go on alone, or also when one is done.
    Agents { Off, Needed, All }
);
choice!(
    /// Where an AI account is shown.
    Seat { Bar, Panel, Hidden }
);
choice!(
    /// What the disk island tells: the space that is left, or how busy the drive is.
    DiskShows { Free, Activity }
);
choice!(
    /// What the games are chosen from: cards on a wall, one in front of its own picture, a ring of covers, or plain icons.
    GamesLook { Wall, Spotlight, Carousel, Icons }
);
choice!(Glass { Live, Wallpaper, Solid });
choice!(Theme { Dark, Light, Auto });
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(CloseMotion { System, Electronic, Wave });
choice!(WindowMotion { System, Scale, Sweep, Peel, Fade });

impl WindowMotion {
    pub fn curved(self) -> bool {
        matches!(self, Self::Sweep | Self::Peel)
    }
}

choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
choice!(
    /// Size of the top notification island. `Auto` follows the app's general size.
    IslandSize { Auto, Small, Normal, Large }
);
choice!(
    /// Which screen shows the top notification island.
    IslandScreen { Main, Cursor, All }
);
choice!(
    /// Animation feel of the top notification island.
    IslandSpeed { Smooth, Fast, UltraSmooth }
);

impl IslandSize {
    pub fn factor(self) -> f32 {
        match self {
            IslandSize::Auto | IslandSize::Normal => 1.0,
            IslandSize::Small => 0.86,
            IslandSize::Large => 1.18,
        }
    }
}

choice!(Size { Normal, Small, Large, Larger });
choice!(Engine { Google, DuckDuckGo, Bing, Brave });

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Size::Small => 0.88,
            Size::Normal => 1.0,
            Size::Large => 1.14,
            Size::Larger => 1.3,
        }
    }
}

impl Engine {
    pub fn url(self, q: &str) -> String {
        let base = match self {
            Engine::Google => "https://www.google.com/search?q=",
            Engine::DuckDuckGo => "https://duckduckgo.com/?q=",
            Engine::Bing => "https://www.bing.com/search?q=",
            Engine::Brave => "https://search.brave.com/search?q=",
        };
        format!("{base}{}", crate::search::encode(q))
    }
    pub fn name(self) -> &'static str {
        match self {
            Engine::Google => "Google",
            Engine::DuckDuckGo => "DuckDuckGo",
            Engine::Bing => "Bing",
            Engine::Brave => "Brave",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Island {
    Status,
    Pill,
    Apps,
    Memory,
    Cpu,
    Disk,
    Network,
    Batteries,
    #[serde(alias = "agents")]
    Ai,
    Github,
    ScreenTime,
    Wallpaper,
    Tray,
    ShowDesktop,
}

impl Island {
    pub const ALL: &'static [Island] = &[
        Island::Status,
        Island::Pill,
        Island::Apps,
        Island::Memory,
        Island::Cpu,
        Island::Disk,
        Island::Network,
        Island::Batteries,
        Island::Ai,
        Island::Github,
        Island::ScreenTime,
        Island::Wallpaper,
        Island::Tray,
        Island::ShowDesktop,
    ];
    /// The pill and the apps are the bar itself; the rest can be switched off.
    pub fn fixed(self) -> bool {
        matches!(self, Island::Pill | Island::Apps | Island::Status)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub bar: Bar,
    pub home: Home,
    pub weather: WeatherCfg,
    pub search: SearchCfg,
    pub alerts: Alerts,
    pub games: Games,
    pub feeds: Feeds,
    pub ai: Ai,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// `auto`, or the code of one of the languages in `i18n`.
    pub language: String,
    pub name: String,
    pub size: Size,
    pub replace_taskbar: bool,
    pub win_key: bool,
    pub alt_tab: bool,
    pub media_keys: bool,
    /// Win+V opens our list of copied things.
    pub clips_key: bool,
    pub clock: Clock,
    pub week_starts_monday: bool,
    pub welcomed: bool,
    /// Ask GitHub for new versions.
    pub updates: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub glass: Glass,
    /// 0.3 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    /// Opacity of the shadow around Smooth's glass surfaces, from 0 to 1.
    pub shadow: f32,
    /// `#rrggbb`; empty follows the wallpaper.
    pub accent: String,
    pub font: String,
    pub style: MotionStyle,
    pub speed: MotionSpeed,
    pub windows: WindowMotion,
    pub close: CloseMotion,
    /// Opt in to dock transitions even if Windows temporarily suspends UI motion.
    pub independent_windows: bool,
    pub dock_ripple: bool,
    pub marquee: bool,
    pub album_colour: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub edge: Edge,
    pub order: Vec<Island>,
    pub all_screens: bool,
    /// Only with a bar on every screen.
    pub apps_on: AppsOn,
    /// Open panels beside the bar without moving its islands.
    pub floating_panels: bool,
    pub hide: Hide,
    /// Only while the bar never hides.
    pub reserve_space: bool,
    /// App icon size in device-independent pixels.
    pub icon_size: f32,
    pub magnify: bool,
    pub folder_grid: bool,
    pub middle_click_closes: bool,
    pub labels: bool,
    pub disk: DiskShows,
    /// Show percentages beside the device icons on the bar.
    pub battery_percentages: bool,
    /// Also watch standalone Claude, Codex, Gemini and Copilot sessions outside T3 Code.
    pub standalone_agents: bool,
    /// App ids. `None` until the first change: then the taskbar's own pins are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub icons: BTreeMap<String, String>,
    /// Start follows the bar until its first edit.
    pub start_pins: Option<crate::start::StartPins>,
    /// Persistent notification icon identities, in the order they were pinned.
    pub tray_pins: Vec<String>,
}

impl Bar {
    pub fn toggle_tray_pin(&mut self, key: &str) {
        if self.tray_pins.iter().any(|k| k == key) {
            self.tray_pins.retain(|k| k != key);
        } else {
            self.tray_pins.push(key.to_owned());
            if !self.order.contains(&Island::Tray) {
                let at = self.order.iter().position(|i| *i == Island::Status).unwrap_or(0);
                self.order.insert(at, Island::Tray);
            }
        }
    }
}

impl Bar {
    pub const ICON_SIZE_MIN: f32 = 16.0;
    pub const ICON_SIZE_MAX: f32 = 32.0;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    pub media: bool,
    pub timer: bool,
    pub stash: bool,
    pub todo: bool,
    pub notifications: bool,
    pub calendar: bool,
    pub focus_minutes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub town: Option<Town>,
    pub units: Units,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchCfg {
    pub engine: Engine,
    pub files: bool,
    pub recent: bool,
    /// Every app below the pins in Start; without it the search still finds them.
    pub all_apps: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub do_not_disturb: bool,
    pub in_pill: bool,
    /// Hide Windows banners while Smooth handles notifications.
    pub only_ours: bool,
    /// Read Telegram Desktop's own painted notification windows locally.
    pub telegram: bool,
    /// Show notifications in an animated island at the top of the screen.
    pub island: bool,
    pub island_size: IslandSize,
    pub island_screen: IslandScreen,
    pub island_speed: IslandSpeed,
    pub codes: bool,
    pub seconds: u32,
    pub agents: Agents,
    /// Screenshots wait in the pill for a moment, to be dragged somewhere.
    pub shots: bool,
    pub muted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub step_aside: bool,
    pub exes: Vec<String>,
    /// The page of games has a button on the bar.
    pub button: bool,
    /// The shortcut that opens it, such as `Ctrl+Alt+G`; none if empty.
    pub key: String,
    /// Listed by name, not by when they were played.
    pub by_name: bool,
    pub look: GamesLook,
    /// How large its cards are.
    pub cards: Size,
    /// Fill the panel with the picture of the chosen game.
    pub backdrop: bool,
    /// The first click on a card already starts the game.
    pub one_click: bool,
    /// Name the shop of a game.
    pub shops: bool,
    /// Ids of games, as in the three below.
    pub favourites: Vec<String>,
    pub hidden: Vec<String>,
    /// The picture the user chose for a game, by its id.
    pub pictures: BTreeMap<String, String>,
    /// App ids and paths of what no shop knows.
    pub added: Vec<String>,
    /// When each was started from here last.
    pub played: BTreeMap<String, i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub github: String,
    pub calendars: Vec<String>,
    pub clipboard: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    /// Read what T3 Code knows.
    pub t3: bool,
    /// Read what the Claude app and Claude Code tell.
    pub claude: bool,
    pub codex: bool,
    /// Files and https addresses with numbers of one's own.
    pub sources: Vec<String>,
    pub number: Number,
    pub count: Count,
    pub detail: Detail,
    pub warn: bool,
    /// By account. For the others see `usage::seats`.
    pub accounts: BTreeMap<String, Seat>,
}

impl Default for General {
    fn default() -> Self {
        Self {
            language: crate::i18n::AUTO.into(),
            name: String::new(),
            size: Size::Normal,
            replace_taskbar: true,
            win_key: true,
            alt_tab: true,
            media_keys: true,
            clips_key: true,
            clock: Clock::Auto,
            week_starts_monday: true,
            welcomed: false,
            updates: true,
        }
    }
}
impl Look {
    pub fn animate_close(&self, reduced: bool) -> bool {
        self.close != CloseMotion::System && (!reduced || self.independent_windows)
    }

    pub fn animate_windows(&self, reduced: bool) -> bool {
        self.windows != WindowMotion::System && (!reduced || self.independent_windows)
    }
}

impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass: Glass::Live,
            tint: 0.62,
            shadow: 0.45,
            accent: String::new(),
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            windows: WindowMotion::System,
            close: CloseMotion::System,
            independent_windows: false,
            dock_ripple: true,
            marquee: true,
            album_colour: true,
        }
    }
}
impl Default for Bar {
    fn default() -> Self {
        use Island::*;
        Self {
            edge: Edge::Bottom,
            order: vec![Disk, Memory, Cpu, Status, Pill, Apps, Ai],
            all_screens: true,
            apps_on: AppsOn::Everywhere,
            floating_panels: false,
            hide: Hide::Never,
            reserve_space: true,
            icon_size: 26.0,
            magnify: true,
            folder_grid: false,
            middle_click_closes: false,
            labels: true,
            disk: DiskShows::Free,
            battery_percentages: false,
            standalone_agents: true,
            pins: None,
            hidden_apps: vec![],
            icons: BTreeMap::new(),
            start_pins: None,
            tray_pins: vec![],
        }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self { media: true, timer: true, stash: true, todo: true, notifications: true, calendar: true, focus_minutes: 25 }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius }
    }
}
impl Default for SearchCfg {
    fn default() -> Self {
        Self { engine: Engine::Google, files: true, recent: true, all_apps: true }
    }
}
impl Default for Alerts {
    fn default() -> Self {
        Self {
            do_not_disturb: false,
            in_pill: true,
            only_ours: true,
            telegram: false,
            island: false,
            island_size: IslandSize::Auto,
            island_screen: IslandScreen::Main,
            island_speed: IslandSpeed::Smooth,
            codes: true,
            seconds: 6,
            agents: Agents::Off,
            shots: true,
            muted: vec![],
        }
    }
}
impl Games {
    pub fn chord(&self) -> Option<Chord> {
        Chord::parse(&self.key)
    }
}
impl Default for Games {
    fn default() -> Self {
        Self {
            step_aside: true,
            exes: vec![],
            button: true,
            key: String::new(),
            by_name: false,
            look: GamesLook::Wall,
            cards: Size::Normal,
            backdrop: true,
            one_click: false,
            shops: true,
            favourites: vec![],
            hidden: vec![],
            pictures: BTreeMap::new(),
            added: vec![],
            played: BTreeMap::new(),
        }
    }
}
impl Default for Feeds {
    fn default() -> Self {
        Self { github: String::new(), calendars: vec![], clipboard: true }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self { t3: true, claude: true, codex: true, sources: vec![], number: Number::Fullest, count: Count::Left, detail: Detail::Rings, warn: true, accounts: BTreeMap::new() }
    }
}
impl Ai {
    /// What to show for a limit of which this share, 0–1, is used.
    pub fn shown(&self, used: f32) -> f32 {
        match self.count {
            Count::Left => 1.0 - used,
            Count::Used => used,
        }
    }
}
impl Config {
    /// One bad value must not throw away the whole file, so each section is read on its own.
    pub fn parse(text: &str) -> Config {
        let Ok(t) = text.parse::<toml::Table>() else { return Config::default() };
        fn section<T: for<'a> Deserialize<'a> + Default + Serialize>(t: &toml::Table, k: &str) -> T {
            let Some(v) = t.get(k) else { return T::default() };
            if let Ok(x) = v.clone().try_into() {
                return x;
            }
            // Drop the keys that do not parse, keep the rest.
            let mut good = toml::Table::new();
            for (key, val) in v.as_table().into_iter().flatten() {
                let mut one = toml::Table::new();
                one.insert(key.clone(), val.clone());
                if toml::Value::Table(one).try_into::<T>().is_ok() {
                    good.insert(key.clone(), val.clone());
                }
            }
            toml::Value::Table(good).try_into().unwrap_or_default()
        }
        let mut c = Config {
            general: section(&t, "general"),
            look: section(&t, "look"),
            bar: section(&t, "bar"),
            home: section(&t, "home"),
            weather: section(&t, "weather"),
            search: section(&t, "search"),
            alerts: section(&t, "alerts"),
            games: section(&t, "games"),
            feeds: section(&t, "feeds"),
            ai: section(&t, "ai"),
        };
        c.repair();
        c
    }
    /// Reading for Home or login codes alone does not replace Windows banners.
    pub fn hides_banners(&self) -> bool {
        self.alerts.only_ours && (self.alerts.in_pill || self.alerts.island)
    }
    /// Does anything need the notifications of other programs? If not, nobody reads them.
    pub fn reads_notifications(&self) -> bool {
        self.home.notifications || self.alerts.in_pill || self.alerts.island || self.alerts.codes || self.bar.order.contains(&Island::Ai)
    }
    pub fn reads_telegram(&self) -> bool {
        self.alerts.telegram && (self.home.notifications || self.alerts.in_pill || self.alerts.island)
    }
    /// Does anything show or announce agents? If not, nothing watches them.
    pub fn reads_agents(&self) -> bool {
        self.alerts.agents != Agents::Off || self.bar.order.contains(&Island::Ai)
    }
    pub fn repair(&mut self) {
        // A language this version does not have, from a newer one or a typo, follows the system.
        if crate::i18n::find(&self.general.language).is_none() {
            self.general.language = crate::i18n::AUTO.into();
        }
        let mut seen = std::collections::HashSet::new();
        self.bar.order.retain(|i| seen.insert(*i));
        if let Some(pins) = &mut self.bar.start_pins {
            pins.repair();
        }
        for (must, at) in [(Island::Pill, self.bar.order.len() / 2), (Island::Status, 0), (Island::Apps, usize::MAX)] {
            if !self.bar.order.contains(&must) {
                self.bar.order.insert(at.min(self.bar.order.len()), must);
            }
        }
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0.3, 0.95) } else { 0.62 };
        self.look.shadow = if self.look.shadow.is_finite() { self.look.shadow.clamp(0.0, 1.0) } else { Look::default().shadow };
        self.bar.icon_size = if self.bar.icon_size.is_finite() { self.bar.icon_size.clamp(Bar::ICON_SIZE_MIN, Bar::ICON_SIZE_MAX).round() } else { 26.0 };
        if !matches!(self.look.accent.as_str(), "" | "windows") && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        self.games.key = self.games.chord().map(|c| c.to_string()).unwrap_or_default();
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
    }
    pub fn load(path: &Path) -> Config {
        let Some(t) = crate::store::read(path) else { return Config::default() };
        if t.parse::<toml::Table>().is_err() {
            // A slip made by hand would otherwise be lost for good with the next change.
            let _ = std::fs::copy(path, path.with_extension("broken.toml"));
        }
        Config::parse(&t)
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::store::write_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_appearance_keeps_defaults_and_clamps_shadow() {
        let older = Config::parse("[look]\ntint = 0.8");
        assert!(older.look.dock_ripple);
        assert!(!Config::parse("[look]\ndock_ripple = false").look.dock_ripple);
        assert_eq!((older.look.shadow, older.look.windows), (Look::default().shadow, WindowMotion::System));
        let c = Config::parse("[look]\nshadow = -1.0\nwindows = 'sweep'");
        assert_eq!((c.look.shadow, c.look.windows), (0.0, WindowMotion::Sweep));
        let paper = Config::parse("[look]\nwindows = 'peel'");
        assert_eq!(older.look.close, CloseMotion::System);
        for effect in CloseMotion::ALL {
            let mut cfg = Config::default();
            cfg.look.close = *effect;
            let loaded = Config::parse(&toml::to_string_pretty(&cfg).unwrap());
            assert_eq!(loaded.look.close, *effect);
            assert_eq!(loaded.look.animate_close(false), *effect != CloseMotion::System);
            assert!(!loaded.look.animate_close(true));
        }
        assert_eq!(paper.look.windows, WindowMotion::Peel);
        assert_eq!(Config::parse(&toml::to_string_pretty(&paper).unwrap()).look.windows, WindowMotion::Peel);
        assert_eq!(Config::parse("[look]\nshadow = 2.0").look.shadow, 1.0);
        assert_eq!(Config::parse("[look]\nshadow = nan").look.shadow, Look::default().shadow);
    }
    #[test]
    fn independent_transitions_are_opt_in_and_never_override_system_mode() {
        let mut c = Config::parse("[look]\nwindows = 'sweep'");
        assert!(!c.look.animate_windows(true));
        assert!(c.look.animate_windows(false));
        c.look.independent_windows = true;
        assert!(c.look.animate_windows(true));
        c.look.windows = WindowMotion::System;
        assert!(!c.look.animate_windows(true));
        assert!(!c.look.animate_windows(false));
        assert!(Config::parse("[look]\nwindows = 'scale'\nindependent_windows = true").look.animate_windows(true));
    }

    #[test]
    fn middle_click_keeps_the_old_default_and_remembers_the_choice() {
        let mut c = Config::parse("[bar]\nmagnify = false");
        assert!(!c.bar.middle_click_closes);
        c.bar.middle_click_closes = true;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(saved.bar.middle_click_closes);
        assert!(!saved.bar.magnify);
    }

    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.bar.icons.insert("app".into(), "C:\\x.png".into());
        c.weather.town = Some(Town { name: "Łódź".into(), region: "PL".into(), lat: 51.7, lon: 19.4 });
        c.bar.pins = Some(vec!["a".into()]);
        assert!(!Config::parse("[bar]\nall_screens = false").bar.floating_panels);
        c.bar.floating_panels = true;
        assert!(!c.bar.order.contains(&Island::Batteries));
        c.bar.order.push(Island::Batteries);
        assert!(!c.bar.battery_percentages);
        c.bar.battery_percentages = true;
        assert!(!c.bar.order.contains(&Island::ShowDesktop));
        c.bar.order.push(Island::ShowDesktop);
        // What was written before there was a choice.
        let old = Config::parse("[games]\nby_name = true\nlook = \"hologram\"").games;
        assert_eq!((old.look, old.backdrop), (GamesLook::Wall, true));
        // One that is no shortcut is none, and one written by hand gets its usual form.
        for (key, now) in [("true", ""), ("\"G\"", ""), ("\"win + g\"", "Win+G"), ("\"Ctrl+Alt+F5\"", "Ctrl+Alt+F5")] {
            assert_eq!(Config::parse(&format!("[games]\nkey = {key}")).games.key, now);
        }
        c.games.look = GamesLook::Carousel;
        c.games.pictures.insert("riot:a.live".into(), r"D:\a.png".into());
        c.games.added = vec![r"D:\x y.exe".into()];
        c.games.played.insert("steam://rungameid/10".into(), 1_798_000_000);
        c.bar.standalone_agents = false;
        assert!(c.reads_agents());
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }

    #[test]
    fn legacy_agents_island_moves_into_ai_without_losing_other_islands() {
        for order in [r#""ai", "agents""#, r#""agents""#, r#""ai""#] {
            let mut cfg = Config::parse(&format!(
                r#"[bar]
order = ["tray", "status", "pill", "apps", {order}, "network"]
standalone_agents = false"#
            ));
            assert_eq!(cfg.bar.order, [Island::Tray, Island::Status, Island::Pill, Island::Apps, Island::Ai, Island::Network]);
            assert!(!cfg.bar.standalone_agents);
            cfg.home.notifications = false;
            cfg.alerts.in_pill = false;
            cfg.alerts.island = false;
            cfg.alerts.codes = false;
            cfg.alerts.agents = Agents::Off;
            assert!(cfg.reads_notifications() && cfg.reads_agents());
            cfg.bar.order.retain(|i| *i != Island::Ai);
            assert!(!cfg.reads_notifications() && !cfg.reads_agents());
        }
    }

    #[test]
    fn tray_pins_keep_their_order_and_their_place_on_the_bar() {
        let mut c = Config::parse("[bar]\norder = [\"status\", \"pill\", \"apps\"]");
        assert!(c.bar.tray_pins.is_empty() && !c.bar.order.contains(&Island::Tray));
        c.bar.toggle_tray_pin("app:chat:1");
        c.bar.toggle_tray_pin("guid:2222");
        assert_eq!(c.bar.tray_pins, ["app:chat:1", "guid:2222"]);
        assert!(c.bar.order.windows(2).any(|pair| pair == [Island::Tray, Island::Status]));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.tray_pins, ["guid:2222"]);
        c.bar.order.rotate_left(1);
        c.bar.toggle_tray_pin("guid:2222");
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.order.last(), Some(&Island::Tray));
        assert_eq!(c.bar.order.iter().filter(|i| **i == Island::Tray).count(), 1);
    }
    #[test]
    fn languages_round_trip() {
        for lang in ["auto", "en", "pl", "ru"] {
            let c = Config::parse(&format!("[general]\nlanguage = \"{lang}\"\n"));
            assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
            assert_eq!(c.general.language, lang);
        }
        assert_eq!(Config::parse("[general]\nlanguage = \"unknown\"\n").general.language, "auto");
    }
    #[test]
    fn one_bad_value_costs_one_value() {
        let c = Config::parse("[look]\ntint = \"lots\"\nglass = \"solid\"\n[general]\nname = \"Ola\"\nsize = \"gigantic\"\n[bar]\norder = [\"cpu\", \"cpu\"]\n");
        assert_eq!((c.look.glass, c.look.tint, c.general.name.as_str(), c.general.size), (Glass::Solid, 0.62, "Ola", Size::Normal));
        for must in [Island::Pill, Island::Apps, Island::Status] {
            assert_eq!(c.bar.order.iter().filter(|i| **i == must).count(), 1);
        }
        assert_eq!(Config::parse("not toml ["), Config::default());
    }
    #[test]
    fn limits_count_down_unless_told_otherwise() {
        let ai = |s: &str| Config::parse(s).ai;
        assert_eq!((ai("").shown(0.25), ai("[ai]\ncount = \"used\"\n").shown(0.25)), (0.75, 0.25));
    }
    #[test]
    fn a_broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("smooth-{}.toml", std::process::id()));
        std::fs::write(&p, "[look\ntint = 0.5").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        let copy = p.with_extension("broken.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "[look\ntint = 0.5");
        let _ = (std::fs::remove_file(p), std::fs::remove_file(copy));
    }
    #[test]
    fn values_are_clamped() {
        let c = Config::parse("[look]\ntint = 9.0\naccent = \"red\"\n[alerts]\nseconds = 0\n");
        assert_eq!((c.look.tint, c.look.accent.as_str(), c.alerts.seconds), (0.95, "", 2));
        assert_eq!(Config::parse("[look]\naccent = \"windows\"\n").look.accent, "windows");
    }
    #[test]
    fn windows_banners_need_a_replacement() {
        let mut c = Config::parse("[alerts]\nin_pill = true");
        assert!(c.hides_banners());
        c.alerts.in_pill = false;
        assert!(c.reads_notifications() && !c.hides_banners());
        c.alerts.island = true;
        assert!(c.hides_banners());
        c.alerts.only_ours = false;
        assert!(!Config::parse(&toml::to_string(&c).unwrap()).hides_banners());
    }
    #[test]
    fn notification_island_config_round_trip() {
        let mut c = Config::default();
        assert!(!c.alerts.island);
        assert_eq!(c.alerts.island_size, IslandSize::Auto);
        assert_eq!(c.alerts.island_screen, IslandScreen::Main);
        assert_eq!(c.alerts.island_speed, IslandSpeed::Smooth);
        c.alerts.island = true;
        c.alerts.island_size = IslandSize::Large;
        c.alerts.island_screen = IslandScreen::Cursor;
        c.alerts.island_speed = IslandSpeed::UltraSmooth;
        c.home.notifications = false;
        c.alerts.in_pill = false;
        c.alerts.codes = false;
        assert!(c.reads_notifications());
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }
}
