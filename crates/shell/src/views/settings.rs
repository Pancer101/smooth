//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use smooth_core::color::{rgb, Color, Palette};
use smooth_core::config::*;
use smooth_core::date::minutes;
use smooth_core::i18n::{plural, tr};
use smooth_core::release::Version;
use smooth_core::shortcut::Clash;
use smooth_core::usage::seats;
use smooth_core::{rect, Rect};
use smooth_platform::keys;
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;

pub(super) fn ai_details() -> [(Detail, &'static str); 4] {
    [(Detail::Rings, tr("Only rings")), (Detail::Numbers, tr("Numbers")), (Detail::Icons, tr("Icons + numbers")), (Detail::Names, tr("Names too"))]
}

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Games => (g::GAME, tr("Games")),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, tr("AI limits")),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, tr("About")),
    }
}

// Keep page contrast independent of the wallpaper and the bar's opacity slider.
fn settings_palette(mut c: Palette) -> Palette {
    if !c.dark {
        c.text = rgb(0x141e30);
        c.dim = rgb(0x34425a);
        c.faint = rgb(0x48576e);
        c.track = rgb(0xd8e0eb);
        c.card = Color::WHITE.alpha(0.94);
        c.line = rgb(0xc6d1df);
        c.well = rgb(0xe1e8f2);
        c.raised = Color::WHITE;
        while c.accent.contrast(Color::WHITE) < 5.6 {
            c.accent = c.accent.mix(Color::BLACK, 0.04);
        }
        c.good = rgb(0x116c40);
        c.warn = rgb(0x8a4908);
        c.bad = rgb(0xac1d31);
    }
    c
}

pub fn draw(ui: &mut Ui, p: Page) {
    ui.c = settings_palette(ui.c);
    let c = ui.c;
    let mut a = ui.p.area();
    if !c.dark {
        ui.p.fill(a, 28., rgb(0xf1f5fb).alpha(0.91));
    }
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    if !c.dark {
        ui.p.fill(nav.inset(-5., -5.), 20., rgb(0xe3ebf7).alpha(0.8));
    }
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(smooth_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(6.0);
    for x in Page::ALL {
        let r = nav.cut_top(((ui.p.area().h - 84.) / Page::ALL.len() as f32).clamp(24., 40.)).inset(0.0, 1.5);
        let on = x == p;
        let (gl, name) = page(x);
        if on {
            if !c.dark {
                ui.p.fill(r, 12., Color::WHITE);
            }
            ui.out.ring = Some((r, 12.0));
        }
        ui.spot(r, name, 12.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
        let mut q = r.inset(11.0, 0.0);
        ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
        q.cut_left(11.0);
        ui.text(name, q, 13.0, if on { 600 } else { 400 }, c.text);
        if x == Page::About && ui.st.update.newer().is_some() {
            ui.p.circle(r.right() - 14.0, r.cy(), 3.5, c.accent);
        }
    }
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(page(p).1, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    // Measure the page by laying it out without painting.
    let h = {
        let mut l = List { ui, a: rect(0.0, 0.0, a.w, 1e5), dry: true, nested: None };
        rows(&mut l, p);
        1e5 - l.a.h
    };
    ui.out.body = Some((a, h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    ui.c = settings_palette(ui.c);
    let a = ui.p.area();
    rows(&mut List { ui, a, dry: false, nested: None }, p);
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
    /// Vertical offset of the controls inside a revealing card. Dividers stay in place.
    nested: Option<f32>,
}

type Pick<'x> = (&'x str, bool, Change);

impl List<'_, '_, '_> {
    fn section(&mut self, s: &str) {
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    fn background(&self, r: Rect) {
        let c = self.ui.c;
        self.ui.p.fill(r, ROW_RADIUS, c.card);
        if !c.dark {
            self.ui.p.stroke(r.inset(0.5, 0.5), ROW_RADIUS - 0.5, 1., c.line.alpha(0.78));
        }
    }

    /// The heading reveals the options. Only the switch on its right disables the island.
    fn island_options(&mut self, island: Island, switch: Act, options: impl Fn(&mut List)) {
        let state = &self.ui.st.island_options;
        let progress = state.progress(island);
        let enabled = self.ui.st.cfg.bar.order.contains(&island);
        let title = island_name(island);
        let mut head = self.a.cut_top(50.0).inset(0.0, 3.0);
        let start = self.a;
        let mut height = 0.0;
        if progress > 0.0 {
            let mut measure = List { ui: self.ui, a: start, dry: true, nested: Some(0.0) };
            options(&mut measure);
            height = measure.a.y - start.y;
        }
        let visible = self.a.cut_top((height * progress).round());
        if self.dry {
            return;
        }
        self.background(rect(head.x, head.y, head.w, head.h + visible.h));
        let c = self.ui.c;
        let toggle = if enabled { head.cut_right(42.0 + 2.0 * ROW_PAD) } else { head };
        let mut label = head.inset(ROW_PAD, 0.0);
        if enabled {
            let arrow = label.cut_right(16.0);
            let (sin, cos) = (-std::f32::consts::PI * progress).sin_cos();
            let points = [(-5., -1.8), (-4.2, -2.6), (0., 1.6), (4.2, -2.6), (5., -1.8), (0., 3.2)].map(|(x, y)| (arrow.cx() + x * cos - y * sin, arrow.cy() + x * sin + y * cos));
            self.ui.p.contours(&[&points], c.dim);
            label.cut_right(10.0);
            self.ui.p.fill(rect(toggle.x, toggle.cy() - 10.0, 1.0, 20.0), 0.0, c.line);
            let button = self.ui.spot(head, title, ROW_RADIUS, Act::ToggleIslandOptions(island));
            button.detail = if state.open(island) { tr("Collapse") } else { tr("Expand") }.into();
            button.tip = Some(button.detail.clone());
        } else {
            label.cut_right(56.0);
        }
        self.ui.text(title, label, 13.5, 400, c.text);
        self.ui.toggle(toggle, ROW_PAD, ROW_RADIUS, enabled, title, switch);
        // Make room for a switch before fading it in, so its lower edge never gets cut off.
        let opacity = 1.0 - (1.0 - progress) / 0.4;
        if opacity > 0.0 {
            let from = self.ui.out.spots.len();
            let offset = ((visible.h - height) * 0.5).round();
            self.ui.p.clip_faded(rect(start.x, start.y - 1., start.w, visible.h - 2.), opacity);
            options(&mut List { ui: self.ui, a: start, dry: false, nested: Some(offset) });
            self.ui.p.unclip();
            // Partially revealed controls must not intercept clicks on neighbouring rows.
            if !enabled || !state.open(island) || visible.h < height {
                self.ui.out.spots.truncate(from);
            }
        }
    }

    /// Inline controls use the padded content area. A switch uses the entire row.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| r.inset(ROW_PAD, 0.0))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        let indent = if self.nested.is_some() { 22.0 } else { 0.0 };
        let width = (self.a.w - indent - 2. * ROW_PAD - ctl - 14.).max(1.);
        let sub_h = if sub.is_empty() { 0. } else { self.ui.p.shared().measure(sub, 12.5, 400, Some(width)).1.ceil().max(18.) };
        let r = self.a.cut_top(if sub.is_empty() { 50.0 } else { 44.0 + sub_h }).inset(0.0, 3.0);
        if self.dry {
            return None;
        }
        let c = self.ui.c;
        let r = if let Some(offset) = self.nested {
            self.ui.p.fill(rect(r.x + ROW_PAD, r.y - 3.5, r.w - 2.0 * ROW_PAD, 1.0), 0.0, c.line);
            r.offset(0.0, offset)
        } else {
            self.background(r);
            r
        };
        let mut q = r.inset(ROW_PAD, 0.0);
        q.cut_left(indent);
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, width, q.h), 13.5, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, width, 20.0), 13.5, 400, c.text);
            self.ui.para(sub, rect(q.x, q.y + 29., width, sub_h), 12.5, if c.dark { c.dim } else { c.faint });
        }
        Some(r)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600)).fold(0.0, f32::max) + 26.0;
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * 0.62);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let from = self.ui.out.spots.len();
        self.ui.segments(r, items);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    /// A choice among many, which opens as a menu under the pointer.
    fn select(&mut self, title: &str, sub: &str, label: &str, widest: f32, menu: Menu) {
        let w = (widest + 52.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        self.ui.p.icon(g::DOWN, rect(r.right() - 30.0, r.y, 20.0, r.h), 12.0, self.ui.c.dim);
        self.ui.button(r.inset(0.0, 0.0), None, label, Kind::Normal, Act::Open(What::Menu(menu))).detail = title.into();
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        self.buttons(title, sub, vec![(label, act)]);
    }
    fn buttons(&mut self, title: &str, sub: &str, all: Vec<(&str, Act)>) {
        let wide: Vec<f32> = all.iter().map(|b| self.ui.p.measure(b.0, 13.0, 600) + 32.0).collect();
        let w = wide.iter().sum::<f32>() + 8.0 * (all.len() - 1) as f32;
        let Some(q) = self.row(title, sub, w) else { return };
        let mut r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        for ((label, act), w) in all.into_iter().zip(wide) {
            self.ui.button(r.cut_left(w), None, label, Kind::Normal, act).detail = [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
            r.cut_left(8.0);
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    fn note(&mut self, s: &str) {
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Batteries => tr("Device batteries"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
    }
}

fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            l.section(tr("Basics"));
            let all = smooth_core::i18n::locales();
            let label = smooth_core::i18n::find(&cfg.general.language).map_or(tr("Auto"), |l| l.name());
            let widest = all.iter().map(|l| l.name()).chain([tr("Auto")]).map(|n| l.ui.p.measure(n, 13.0, 600)).fold(0.0, f32::max);
            l.select(tr("Language"), "", label, widest, Menu::Language);
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section("Windows");
            l.switch(tr("Start with Windows"), "", st.autostart, Act::Autostart(!st.autostart));
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
        }
        Page::Look => {
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(
                tr("Background"),
                tr("Live blurs what is behind; wallpaper costs less"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            if let Some(q) = l.row(tr("Tint"), tr("How strongly the glass is coloured"), 230.0) {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                l.ui.slider(r, (cfg.look.tint - 0.3) / 0.65, None, tr("Tint"), Slide::Tint);
            }
            if let Some(q) = l.row(tr("Shadow"), tr("Shadow around the bar and panels"), 252.0) {
                let r = rect(q.right() - 244.0, q.cy() - 15.0, 192.0, 30.0);
                l.ui.slider(r, cfg.look.shadow, None, tr("Shadow"), Slide::Shadow);
                l.ui.center(&format!("{:.0}%", cfg.look.shadow * 100.0), rect(q.right() - 46.0, r.y, 46.0, r.h), 12.5, 600, l.ui.c.dim);
            }
            accent(l);
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
            l.section(tr("Motion"));
            l.pick(
                tr("Window transitions"),
                tr("Minimise and restore"),
                picks!(cfg.look.windows, look.windows; tr("System") => WindowMotion::System, tr("Scale") => WindowMotion::Scale, tr("Sweep") => WindowMotion::Sweep, tr("Peel") => WindowMotion::Peel, tr("Fade") => WindowMotion::Fade),
            );
            l.pick(
                tr("Closing windows"),
                "",
                picks!(cfg.look.close, look.close; tr("System") => CloseMotion::System, tr("Electronic") => CloseMotion::Electronic, tr("Light wave") => CloseMotion::Wave),
            );
            l.toggle(tr("Dock ripple"), tr("Bounce nearby icons when a window lands"), cfg.look.dock_ripple, |c| c.look.dock_ripple ^= true);
            l.toggle(tr("Independent animations"), tr("Keep window and unpin effects when Windows pauses animations"), cfg.look.independent_windows, |c| c.look.independent_windows ^= true);
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !st.look.animations {
                l.note(if cfg.look.independent_windows {
                    tr("Window and unpin effects can play independently. Other animations follow Windows.")
                } else {
                    tr("Animation effects are switched off in Windows, so everything appears at once here too.")
                });
            }
        }
        Page::Bar => {
            l.section(tr("Pinned folders"));
            l.pick(tr("Folder display"), tr("Small folders fan out. Larger folders open in a window."), picks!(cfg.bar.folder_grid,bar.folder_grid;tr("Automatic") => false,tr("Window") => true));
            l.note(tr("Drag apps, files or folders between the icons on the bar to pin them."));
            l.section(tr("Position"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            l.pick(
                tr("Hide by itself"),
                tr("Touch the screen edge to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            match cfg.bar.hide {
                Hide::Never => l.toggle(tr("Keep space for the bar"), tr("Maximised windows end above it"), cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            l.section(tr("Islands"));
            l.note(tr("Drag islands along the bar to arrange them."));
            l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray)));
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed() && *i != Island::Tray) {
                let on = cfg.bar.order.contains(&i);
                let switch = Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != i) } else { c.bar.order.push(i) }));
                match i {
                    Island::Batteries => l.island_options(i, switch, |l| {
                        l.toggle(tr("Show battery percentages"), "", cfg.bar.battery_percentages, |c| c.bar.battery_percentages ^= true);
                    }),
                    Island::Disk => l.island_options(i, switch, |l| {
                        l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
                    }),
                    _ => l.switch(island_name(i), "", on, switch),
                }
            }
            l.section(tr("Apps"));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            if let Some(q) = l.row(tr("App icon size"), "", 250.0) {
                let size = cfg.bar.icon_size;
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                l.ui.slider(slider, (size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = l.ui.c.text;
                l.ui.right(&format!("{} px", size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            }
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Games => {
            let look = cfg.games.look;
            l.section(tr("Game panel"));
            looks(l);
            if look != GamesLook::Icons {
                l.pick(
                    tr("Size of the cards"),
                    "",
                    picks!(cfg.games.cards, games.cards; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger),
                );
            }
            if matches!(look, GamesLook::Spotlight | GamesLook::Carousel) {
                l.toggle(tr("Picture behind the cards"), tr("From the game that is chosen"), cfg.games.backdrop, |c| c.games.backdrop ^= true);
                l.toggle(tr("Start with one click"), tr("Otherwise the first click only brings a game to the front"), cfg.games.one_click, |c| c.games.one_click ^= true);
            }
            l.pick(tr("Order"), tr("Favourites always come first"), picks!(cfg.games.by_name, games.by_name; tr("Recent") => false, tr("By name") => true));
            if look != GamesLook::Icons {
                l.toggle(tr("Name the shop"), "", cfg.games.shops, |c| c.games.shops ^= true);
            }
            l.button(tr("See how it looks"), "", tr("Open"), Act::Open(What::Games));
            l.section(tr("How to open it"));
            l.toggle(tr("Games on the bar"), tr("A button beside Start opens all your games"), cfg.games.button, |c| c.games.button ^= true);
            shortcut(l);
            l.section(tr("Your games"));
            l.button(tr("Something is missing"), tr("Any program or shortcut can be a game"), tr("Add a game"), Act::AddGame);
            l.button(tr("A picture is wrong or missing"), tr("Right-click the game to choose another one"), tr("Look again"), Act::FindGames);
            for x in st.games.iter().filter(|x| cfg.games.hidden.contains(&x.id)) {
                let id = x.id.clone();
                l.button(&x.name, tr("Hidden from Games"), tr("Show again"), Act::Set(Rc::new(move |c| c.games.hidden.retain(|h| *h != id))));
            }
            l.section(tr("While you play"));
            l.toggle(tr("Step aside for games"), tr("Hides the bar in full-screen games. Win and Alt+Tab follow your shortcut settings"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
        }
        Page::Home => {
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
        }
        Page::Search => {
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Find files"), tr("Uses the index Windows already keeps"), cfg.search.files, |c| c.search.files ^= true);
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            let title = tr("Pins from Windows Start");
            match &st.start_import {
                StartImport::Reading(_) => l.button(title, tr("Reading pins…"), tr("Cancel"), Act::CancelStartImport),
                StartImport::Ready(pins) => {
                    use smooth_core::start_import::{count, Mode};
                    let folders = pins.0.iter().filter(|p| matches!(p, smooth_core::start::Pin::Folder(_))).count();
                    let found = format!("{}  ·  {}", plural(count(pins) as u64, "shortcut", "shortcuts"), plural(folders as u64, "folder", "folders"));
                    l.buttons(
                        &found,
                        tr("Add missing apps or replace all Smooth pins."),
                        vec![(tr("Cancel"), Act::CancelStartImport), (tr("Add"), Act::ApplyStart(Mode::Add)), (tr("Replace"), Act::ApplyStart(Mode::Replace))],
                    );
                }
                StartImport::Idle | StartImport::Failed => {
                    let sub = if matches!(st.start_import, StartImport::Failed) { tr("No pins could be imported. Your layout is unchanged.") } else { tr("Keeps folder names and shortcut order.") };
                    let mut buttons = vec![];
                    if st.start_undo.is_some() {
                        buttons.push((tr("Undo import"), Act::UndoStartImport));
                    }
                    buttons.push((tr("Import"), Act::ImportStart));
                    l.buttons(title, sub, buttons);
                }
            }
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Alerts => {
            l.section(tr("Notifications"));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show in the pill"), "", cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.section(tr("Notification island"));
            l.toggle(tr("Notification island"), tr("Animated island at the top of the screen"), cfg.alerts.island, |c| c.alerts.island ^= true);
            if cfg.alerts.island {
                l.pick(
                    tr("Island size"),
                    "",
                    picks!(cfg.alerts.island_size, alerts.island_size; tr("Auto") => IslandSize::Auto, tr("Small") => IslandSize::Small, tr("Normal") => IslandSize::Normal, tr("Large") => IslandSize::Large),
                );
                l.pick(
                    tr("Show island on"),
                    "",
                    picks!(cfg.alerts.island_screen, alerts.island_screen; tr("Main screen") => IslandScreen::Main, tr("Active screen") => IslandScreen::Cursor, tr("Every screen") => IslandScreen::All),
                );
                l.pick(
                    tr("Animation speed"),
                    "",
                    picks!(cfg.alerts.island_speed, alerts.island_speed; tr("Fast") => IslandSpeed::Fast, tr("Smooth") => IslandSpeed::Smooth, tr("Ultra smooth") => IslandSpeed::UltraSmooth),
                );
                l.button(tr("Test notification"), "", tr("Send"), Act::TestNotification);
            }
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.found.t3.is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if st.notes_denied {
                l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), Act::Url("ms-settings:privacy-notifications".into()));
            }
            l.button(tr("Windows shows its own banners too"), tr("You can switch them off there"), tr("Open settings"), Act::Url("ms-settings:notifications".into()));
        }
        Page::Keys => {
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+N, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(
                "Win+V",
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.section(tr("Your games"));
            shortcut(l);
            l.section(tr("All shortcuts"));
            let games = cfg.games.chord().map(|c| c.label(keys::sign).replace('+', " + "));
            let games = games.as_deref().map(|k| (k, tr("Games")));
            let all = [
                ("Win", tr("Start and search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + N", tr("Notifications")),
                ("Win + B", tr("Apps in the background")),
                ("Win + V", tr("What you copied")),
                ("Win + Ctrl + V", tr("Sound")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ];
            for (k, t) in all.into_iter().chain(games) {
                if let Some(q) = l.row(t, "", 190.0) {
                    let w = l.ui.p.measure(k, 12.5, 600) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    l.ui.p.fill(r, 8.0, l.ui.c.track);
                    l.ui.center(k, r, 12.5, 600, l.ui.c.dim);
                }
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            l.section(tr("Where the numbers come from"));
            match st.found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits"));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0);
                }
            }
            let (now, sub) = match (cfg.ai.claude, st.claude_ready, st.found.claude) {
                (true, true, _) => (Claude::Code, tr("Connected: limits update while you use it")),
                (true, _, true) => (Claude::App, tr("Claude Code also tells when limits start over")),
                (false, _, true) => (Claude::Off, tr("Nothing is read")),
                _ => (Claude::Off, tr("Reads your limits from Claude Code, never your account")),
            };
            let mut ways = vec![(tr("Off"), Claude::Off), (tr("App"), Claude::App), ("Claude Code", Claude::Code)];
            ways.retain(|w| w.1 != Claude::App || st.found.claude);
            l.choose("Claude", sub, &ways.into_iter().map(|(n, c)| (n.to_string(), now == c, Act::Claude(c))).collect::<Vec<_>>());
            l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| c.ai.codex ^= true);
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { smooth_platform::util::file_stem(s) };
                let sub = match st.found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits"),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
            if !st.accounts.is_empty() {
                l.section(tr("Accounts"));
                for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
                    let used = p.main(cfg.ai.number, utc(st)).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let to = |s: Seat| -> Change {
                        let id = p.id.clone();
                        Rc::new(move |c: &mut Config| {
                            c.ai.accounts.insert(id.clone(), s);
                        })
                    };
                    l.pick(&p.name, &sub, &[(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
                }
            }
            l.section(tr("On the bar"));
            let choices = ai_details();
            let label = choices.iter().find(|(d, _)| *d == cfg.ai.detail).unwrap().1;
            let widest = choices.iter().map(|(_, s)| l.ui.p.measure(s, 13.0, 600)).fold(0.0, f32::max);
            l.select(tr("How much to show"), tr("A click always shows everything"), label, widest, Menu::AiDetail);
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            let on = cfg.bar.order.contains(&Island::Ai);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != Island::Ai) } else { c.bar.order.push(Island::Ai) })));
            l.section(tr("Agents"));
            l.toggle(tr("Outside T3 Code"), tr("Also watch standalone Claude, Codex, Gemini and Copilot sessions"), cfg.bar.standalone_agents, |c| c.bar.standalone_agents ^= true);
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Feeds => {
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(
                    &short_url(u),
                    tr("Refreshes every half hour"),
                    tr("Remove"),
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    })),
                );
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.note(tr("Login codes are forgotten when Smooth closes, unless you pin one. Notifications are only read while the home panel, the pill or login codes need them."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            l.section(tr("What goes online"));
            l.note(tr("GitHub is asked for new versions, unless you switch that off. The rest only if you switch it on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::About => {
            l.section(smooth_core::APP);
            let u = &st.update;
            let title = format!("{} {}", tr("Version"), Version::own());
            let last = || u.looked.map_or(String::new(), |t| tr("looked at {}").replace("{}", &st.clock(minutes(t))));
            match (&u.stage, u.newer()) {
                (Stage::Fetching(_) | Stage::Ready, _) => drop(l.row(&title, tr("Fetching the new version"), 0.0)),
                (_, Some(r)) => l.button(&title, &tr("Smooth {} is here").replace("{}", &r.version.to_string()), tr("See what is new"), Act::Open(What::Update)),
                (Stage::Looking, _) => drop(l.row(&title, tr("Looking for a new version…"), 0.0)),
                (Stage::Failed(e), _) => l.button(&title, e, tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), Act::LookForUpdate),
            }
            l.toggle(tr("Look for new versions"), tr("Asks GitHub a few times a day; nothing is installed by itself"), cfg.general.updates, |c| c.general.updates ^= true);
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
        }
    }
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

/// What to know before using a shortcut that somebody else has.
pub fn warning(who: &Clash) -> String {
    match who {
        Clash::Never => tr("Windows keeps this one to itself").into(),
        Clash::Windows("") => tr("Windows uses this one itself").into(),
        Clash::Windows(what) => tr("Windows uses this one for: {}").replace("{}", tr(what)),
        Clash::Programs => tr("Many programs use this one themselves").into(),
        Clash::Writes(text) => tr("On your keyboard this writes {}").replace("{}", text),
        Clash::Taken => tr("Windows or another program uses this one already").into(),
    }
}
/// The keys that open the games: choosing them, and who else wants them.
fn shortcut(l: &mut List) {
    let st = l.ui.st;
    let title = tr("Shortcut for your games");
    if st.learning {
        return l.button(tr("Press the keys…"), tr("Any key together with Win, Ctrl or Alt"), tr("Cancel"), Act::Learn(false));
    }
    if let Some((c, who)) = &st.clash {
        // Two buttons at most, so that there is room to read why.
        let go = if *who == Clash::Never { (tr("Choose"), Act::Learn(true)) } else { (tr("Use it anyway"), Act::Shortcut(Some(*c))) };
        return l.buttons(&c.label(keys::sign), &warning(who), vec![go, (tr("Cancel"), Act::Learn(false))]);
    }
    match st.cfg.games.chord() {
        Some(c) => {
            let known = c.clash().map(|w| warning(&w)).unwrap_or(tr("Opens and closes them from anywhere").into());
            l.buttons(title, &known, vec![(&c.label(keys::sign), Act::Learn(true)), (tr("Remove"), Act::Shortcut(None))]);
        }
        None => l.button(title, tr("Any key together with Win, Ctrl or Alt"), tr("Choose"), Act::Learn(true)),
    }
}

/// Small drawings of what the games can be chosen from.
fn looks(l: &mut List) {
    let row = l.a.cut_top(132.0).inset(0.0, 3.0);
    if l.dry {
        return;
    }
    let (c, cur) = (l.ui.c, l.ui.st.cfg.games.look);
    let all = [(GamesLook::Wall, tr("Wall")), (GamesLook::Spotlight, tr("Spotlight")), (GamesLook::Carousel, tr("Carousel")), (GamesLook::Icons, tr("Icons"))];
    for ((look, name), r) in all.into_iter().zip(row.columns(4, 10.0)) {
        let on = look == cur;
        l.ui.p.fill(r, ROW_RADIUS, c.card);
        if on {
            l.ui.p.stroke(r, ROW_RADIUS, 2.0, c.accent);
        }
        let mut a = r.inset(14.0, 0.0);
        l.ui.center(name, a.cut_bottom(36.0), 13.0, if on { 600 } else { 400 }, c.text);
        a.cut_top(14.0);
        let p = &*l.ui.p;
        let (soft, strong) = (c.text.alpha(0.20), if on { c.accent } else { c.text.alpha(0.55) });
        match look {
            GamesLook::Wall => {
                for (i, line) in [0.0, 1.0, 2.0].into_iter().enumerate() {
                    let h = (a.h - 10.0) / 3.0;
                    for (k, q) in rect(a.x, a.y + line * (h + 5.0), a.w, h).columns(3, 5.0).into_iter().enumerate() {
                        let chosen = (i, k) == (1, 1);
                        p.fill(if chosen { q.inset(-2.0, -2.0) } else { q }, 4.0, if chosen { strong } else { soft });
                    }
                }
            }
            GamesLook::Spotlight => {
                p.fill(rect(a.x, a.y, a.w, a.h * 0.56), 6.0, soft);
                p.fill(rect(a.x + 8.0, a.y + a.h * 0.28, a.w * 0.34, 7.0), 3.5, strong);
                for (i, q) in rect(a.x, a.bottom() - a.h * 0.36, a.w, a.h * 0.36).columns(5, 5.0).into_iter().enumerate() {
                    p.fill(q, 3.0, if i == 0 { strong } else { soft });
                }
            }
            GamesLook::Carousel => {
                for (dx, w, h) in [(0.40, 0.13, 0.52), (0.24, 0.17, 0.70)] {
                    for side in [-1.0, 1.0] {
                        let q = rect(a.cx() + dx * a.w * side - w * a.w / 2.0, a.cy() - h * a.h / 2.0, w * a.w, h * a.h);
                        p.fill(q, 4.0, soft);
                    }
                }
                p.fill(a.center(a.w * 0.26, a.h * 0.94), 5.0, strong);
            }
            GamesLook::Icons => {
                for (i, line) in [0.0, 1.0].into_iter().enumerate() {
                    for (k, q) in rect(a.x, a.y + line * a.h * 0.52, a.w, a.h * 0.48).columns(4, 4.0).into_iter().enumerate() {
                        let s = q.w.min(q.h) * 0.8;
                        p.fill(q.center(s, s), s * 0.3, if (i, k) == (0, 0) { strong } else { soft });
                    }
                }
            }
        }
        l.ui.spot(r, name, ROW_RADIUS, Act::Set(Rc::new(move |c| c.games.look = look))).role = Role::Radio(on);
    }
}

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
    let mut x = q.right();
    for hex in choices.iter().rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 31.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "W",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
        let col = own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Windows"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

#[test]
fn island_options_have_separate_controls_and_measure_as_drawn() {
    use windows::Win32::System::WinRT::*;
    let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
    let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
    let gfx = smooth_compose::Gfx::new().unwrap();
    let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
    let mut st = State::new(Default::default(), look);
    let layout = |st: &State| {
        let mut spots = vec![];
        gfx.offscreen(612, 2200, 1.0, |p| {
            let a = p.area();
            let mut ui = Ui::new(p, st, Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 });
            let mut l = List { ui: &mut ui, a, dry: true, nested: None };
            rows(&mut l, Page::Bar);
            assert!(l.ui.out.spots.is_empty());
            let end = l.a.y;
            l.a = a;
            l.dry = false;
            rows(&mut l, Page::Bar);
            assert_eq!(l.a.y, end);
            spots = ui.out.spots;
        })
        .unwrap();
        spots
    };
    st.cfg.bar.order.push(Island::Batteries);
    let percentages = tr("Show battery percentages");
    let closed = layout(&st);
    assert!(!closed.iter().any(|s| s.label == percentages));
    let start = std::time::Instant::now();
    let motion = smooth_motion::Motion::default();
    st.island_options.toggle(Island::Batteries, start, motion);
    let below = |spots: &[Spot]| spots.iter().find(|s| s.label == island_name(Island::Ai)).unwrap().r.y;
    let advance = |st: &mut State, ms| st.island_options.advance(start + std::time::Duration::from_millis(ms), &st.cfg.bar.order, motion);
    assert!(advance(&mut st, 85));
    let opening = layout(&st);
    assert!(!opening.iter().any(|s| s.label == percentages));
    assert!(!advance(&mut st, 500));
    let open = layout(&st);
    assert!(below(&closed) < below(&opening) && below(&opening) < below(&open));
    let heading = open.iter().find(|s| matches!(s.act, Act::ToggleIslandOptions(Island::Batteries))).unwrap();
    let switch = open.iter().find(|s| s.label == heading.label && matches!(s.role, Role::Toggle(true))).unwrap();
    let child = open.iter().find(|s| s.label == percentages).unwrap();
    assert!(heading.r.right() <= switch.r.x && switch.r.bottom() <= child.r.y);
    assert!(matches!(child.role, Role::Toggle(false)));
    let Act::Set(change) = &child.act else { panic!() };
    change(&mut st.cfg);
    assert!(st.cfg.bar.battery_percentages && st.cfg.bar.order.contains(&Island::Batteries));
    let Act::Set(disable) = &switch.act else { panic!() };
    disable(&mut st.cfg);
    assert!(advance(&mut st, 500));
    assert!(advance(&mut st, 525));
    let closing = layout(&st);
    assert!(!closing.iter().any(|s| s.label == percentages || matches!(s.act, Act::ToggleIslandOptions(Island::Batteries))));
    assert!(below(&closed) < below(&closing) && below(&closing) < below(&open));
    assert!(!advance(&mut st, 1000));
    assert_eq!(below(&layout(&st)), below(&closed));
    assert!(st.cfg.bar.battery_percentages);
}

#[test]
fn settings_legible_on_light_surfaces() {
    for hue in [0xffffff, 0x00ff00, 0xfeca32, 0x2244ff] {
        let c = settings_palette(Palette::new(false, rgb(hue), 0.3));
        for background in [c.well, c.track, c.raised, rgb(0xe3ebf7)] {
            for ink in [c.text, c.dim, c.faint] {
                assert_eq!(ink.a, 1.);
                assert!(ink.contrast(background) >= 4.5);
            }
        }
        assert!(c.on_accent.contrast(c.accent) >= 4.5);
    }
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}
