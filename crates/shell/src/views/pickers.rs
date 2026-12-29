//! Choosing a game by its pictures: cards on a wall, one game in front of its own picture, or a ring of covers.
//! The cards are sprites, so they glide, grow and turn without being painted again.
use super::games::{add_button, icons, logo, picture, shown};
use crate::icons::{COVER, GLOW, HERO, WIDE};
use crate::layout::MARGIN;
use crate::state::*;
use crate::ui::*;
use crate::views::bar::PILL_H;
use smooth_compose::Painter;
use smooth_core::color::{rgb, Color, Palette};
use smooth_core::config::GamesLook as Look;
use smooth_core::games::{keep, ring, Game};
use smooth_core::i18n::{plural, tr};
use smooth_core::{rect, Rect};

const PAD: f32 = 28.0;
const HEAD: f32 = 42.0;
const GAP: f32 = 16.0;
/// Between the cards of the wall, and around them.
const JOINT: f32 = 14.0;
const EDGE: f32 = 24.0;
/// How far the light around the chosen card reaches.
const HALO: f32 = 44.0;
/// The pill under the ring.
const FOOT: (f32, f32) = (640.0, 92.0);
/// How the covers of the ring stand, from the middle outwards: how far away, how large, how far turned, how dark.
const RING: [(f32, f32, f32, f32); 5] = [(0.0, 1.0, 0.0, 0.0), (232.0, 0.84, 38.0, 0.30), (392.0, 0.72, 48.0, 0.46), (516.0, 0.62, 54.0, 0.60), (610.0, 0.54, 58.0, 0.72)];

/// What fits on the screen: cards side by side and on top of each other, how large they are, and the panel around them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub cols: usize,
    pub rows: usize,
    card: (f32, f32),
    pub size: (f32, f32),
}

pub fn plan(st: &State, ctx: Ctx) -> Plan {
    let cfg = &st.cfg.games;
    let f = cfg.cards.factor();
    let (wide, high) = (ctx.w - 2.0 * MARGIN, (ctx.h - 2.0 * MARGIN - PILL_H - 24.0).max(200.0));
    // As if nothing were searched for, so that the panel stays as it is while typing.
    let n = st.games.iter().filter(|g| !cfg.hidden.contains(&g.id)).count();
    match cfg.look {
        Look::Wall | Look::Icons => {
            let w = wide.min(1220.0);
            let room = w - 2.0 * EDGE;
            let cols = (((room + JOINT) / (224.0 * f + JOINT)).round() as usize).max(2);
            let cw = (room - JOINT * (cols - 1) as f32) / cols as f32;
            let ch = (cw * 0.58).round();
            let around = EDGE + HEAD + 18.0 + EDGE;
            let fit = ((high.min(740.0) - around + JOINT) / (ch + JOINT)) as usize;
            // The last place is for adding one.
            let rows = (n + 1).div_ceil(cols).max(2).min(fit.max(1));
            Plan { cols, rows, card: (cw, ch), size: (w, around + rows as f32 * (ch + JOINT) - JOINT) }
        }
        Look::Spotlight => {
            let (cw, ch) = ((130.0 * f).round(), (195.0 * f).round());
            let cols = (((wide.min(1210.0) - 2.0 * PAD + GAP) / (cw + GAP)) as usize).max(3);
            let above = if cfg.backdrop { 424.0 } else { 286.0 };
            Plan { cols, rows: 1, card: (cw, ch), size: (2.0 * PAD + cols as f32 * (cw + GAP) - GAP, (above + ch + PAD).min(high)) }
        }
        Look::Carousel => {
            let around = HEAD + 34.0 + 26.0 + FOOT.1 + 10.0;
            let f = f.min((high - around) / 420.0).max(0.3);
            let half = |i: usize| (RING[i].0 + 140.0 * RING[i].1) * f;
            let side = (1..RING.len()).rev().find(|i| 2.0 * half(*i) < wide).unwrap_or(0);
            Plan { cols: side, rows: 1, card: (280.0 * f, 420.0 * f), size: (wide.min(half(4) * 2.0 + 360.0), around + 420.0 * f) }
        }
    }
}

/// Where the arrows lead.
pub fn go(st: &State, ctx: Ctx, dx: isize, dy: isize) -> usize {
    let n = shown(st).0.len();
    let (at, last) = (st.selected, n.saturating_sub(1));
    match st.cfg.games.look {
        _ if n == 0 => 0,
        // It has no end.
        Look::Carousel => (at as isize + dx + dy).rem_euclid(n as isize) as usize,
        Look::Spotlight => at.saturating_add_signed(dx + dy).min(last),
        _ => smooth_core::games::step(0, n, plan(st, ctx).cols, at, dx, dy),
    }
}
/// What has to be in view first, so that the chosen one is in view too.
pub fn follow(st: &State, ctx: Ctx) -> usize {
    let (n, p) = (shown(st).0.len(), plan(st, ctx));
    match st.cfg.games.look {
        Look::Spotlight => keep(st.games_from, st.selected, p.cols, n),
        Look::Wall => {
            let row = st.selected / p.cols;
            st.games_from.clamp((row + 1).saturating_sub(p.rows), row)
        }
        _ => 0,
    }
}
/// The same after the wheel was turned by so many rows.
pub fn roll(st: &State, ctx: Ctx, by: isize) -> usize {
    let p = plan(st, ctx);
    let places = shown(st).0.len() + !searching(st) as usize;
    st.games_from.saturating_add_signed(by).min(places.div_ceil(p.cols).saturating_sub(p.rows))
}
/// The chosen one, or the nearest in the rows that can be seen.
pub fn in_view(st: &State, ctx: Ctx) -> usize {
    let p = plan(st, ctx);
    let row = (st.selected / p.cols).clamp(st.games_from, st.games_from + p.rows - 1);
    (row * p.cols + st.selected % p.cols).min(shown(st).0.len().saturating_sub(1))
}
fn searching(st: &State) -> bool {
    !st.draft(Field::Games).trim().is_empty()
}

/// White on dark, whatever the rest looks like: this lies on a picture.
fn night(st: &State) -> Palette {
    if st.pal.dark {
        st.pal
    } else {
        Palette::new(true, st.accent, st.cfg.look.tint)
    }
}
/// The colour of a game: that of its cover, or of its icon.
fn tint(st: &State, x: &Game) -> Color {
    let key = picture(st, x, COVER).or_else(|| st.first(icons(st, x))).map(|p| p.0);
    key.and_then(|k| st.tint(&k)).unwrap_or(night(st).accent)
}
/// `wide`: for the wall, where its name is on it.
fn face(st: &State, x: &Game, wide: bool, play: bool) -> Card {
    let pic = picture(st, x, if wide { WIDE } else { COVER });
    let logo = if wide { logo(st, x, WIDE) } else { None };
    // Also while the picture that says it is on the way.
    let named = if wide { logo.is_some() } else { pic.is_some() };
    Card {
        icon: if pic.is_none() { st.first(icons(st, x)).and_then(|i| i.1) } else { None },
        name: if named { String::new() } else { x.name.clone() },
        tint: tint(st, x),
        open: !st.game_windows(x).is_empty(),
        star: st.cfg.games.favourites.contains(&x.id),
        pic: pic.and_then(|p| p.1),
        logo: logo.and_then(|l| l.1),
        play,
    }
}

/// Painted once; what it does after that is up to the compositor.
pub fn card(p: &Painter, x: &Card, r: Rect) {
    let wide = r.w > r.h;
    let u = if wide { r.h / 129.0 } else { r.w / 130.0 };
    let dark = Color::BLACK;
    match &x.pic {
        // What matters in a wide picture is mostly on the right.
        Some(b) => p.image_part(b, r, if wide { 0.72 } else { 0.5 }, CARD, 1.0),
        None => p.fill_gradient(r, CARD, &[(0.0, x.tint.mix(dark, 0.42)), (1.0, x.tint.mix(dark, 0.80))], false),
    }
    if wide {
        p.fill_gradient(r, CARD, &[(0.0, dark.alpha(0.74)), (0.5, dark.alpha(0.34)), (0.85, dark.alpha(0.0))], true);
        let place = rect(r.x + 14.0 * u, r.bottom() - 66.0 * u, r.w * 0.56, 54.0 * u);
        match &x.logo {
            Some(b) => {
                let k = (place.w / b.w as f32).min(place.h / b.h as f32);
                let (w, h) = (b.w as f32 * k, b.h as f32 * k);
                p.image_fit(b, rect(place.x, place.bottom() - h, w, h), 1.0);
            }
            None if !x.name.is_empty() => p.text(&x.name, rect(place.x, r.bottom() - 36.0 * u, r.w - 28.0 * u, 24.0 * u), Ui::style(15.5 * u, 600, Color::WHITE, smooth_compose::Align::Left)),
            None => {}
        }
        let at = rect(place.x, r.y + 16.0 * u, 46.0 * u, 46.0 * u);
        match &x.icon {
            Some(b) => p.image_fit(b, at, 1.0),
            None if x.pic.is_none() && x.logo.is_none() && !x.name.is_empty() => p.icon(g::GAME, at, 30.0 * u, Color::WHITE.alpha(0.8)),
            None => {}
        }
    } else if x.pic.is_none() && !x.name.is_empty() {
        let s = 60.0 * u;
        let at = rect(r.cx() - s / 2.0, r.y + r.h * 0.26, s, s);
        match &x.icon {
            Some(b) => p.image_fit(b, at, 1.0),
            None => p.icon(g::GAME, at, 34.0 * u, Color::WHITE.alpha(0.8)),
        }
        let style = smooth_compose::TextStyle { size: 14.0 * u, weight: 600, align: smooth_compose::Align::Center, color: Color::WHITE, wrap: true };
        p.text(&x.name, rect(r.x + 10.0 * u, at.bottom() + 12.0 * u, r.w - 20.0 * u, r.bottom() - at.bottom() - 18.0 * u), style);
    }
    p.stroke(r, CARD, 1.0, Color::WHITE.alpha(0.13));
    let mut x0 = r.right() - 10.0 * u;
    if x.open {
        // Being played right now.
        p.circle(x0 - 6.0 * u, r.y + 16.0 * u, 8.0 * u, dark.alpha(0.5));
        p.circle(x0 - 6.0 * u, r.y + 16.0 * u, 4.5 * u, rgb(0x4ade80));
        x0 -= 20.0 * u;
    }
    if x.star {
        p.circle(x0 - 6.0 * u, r.y + 16.0 * u, 10.0 * u, dark.alpha(0.5));
        p.icon(g::STAR, rect(x0 - 16.0 * u, r.y + 6.0 * u, 20.0 * u, 20.0 * u), 10.5 * u, Color::WHITE);
    }
    if x.play {
        let (cx, cy, q) = (r.right() - 27.0 * u, r.bottom() - 27.0 * u, 16.0 * u);
        p.circle(cx, cy, q, Color::WHITE);
        p.icon(g::PLAY, rect(cx - q, cy - q, 2.0 * q, 2.0 * q), 13.0 * u, rgb(0x101014));
    }
}

/// How round what lies on a picture is.
fn corner(r: Rect) -> f32 {
    (r.h / 2.0).min(14.0)
}
/// A button or field on a picture needs something to lie on.
fn plate(ui: &Ui, r: Rect, over: bool) {
    if over {
        ui.p.fill(r, corner(r), Color::BLACK.alpha(0.42));
    }
}
/// The search and the buttons beside it, from the right. Returns what is left of the row.
fn tools(ui: &mut Ui, mut a: Rect, over: bool, search: f32) -> Rect {
    for (glyph, name, act) in [(g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Games))), (g::ADD, tr("Add a game"), Act::AddGame)] {
        let r = a.cut_right(HEAD).center(40.0, 40.0);
        plate(ui, r, over);
        let s = ui.icon_button(r, glyph, name, act);
        s.tip = Some(name.into());
        if over {
            // The highlight fills the plate, corners and all.
            s.glow = Some(corner(r));
        }
        a.cut_right(8.0);
    }
    let w = search.min(a.w);
    let r = a.cut_right(w).center(w, 40.0);
    plate(ui, r, over);
    ui.field(r, Field::Games, tr("Search your games"), Some(g::SEARCH), 14.0);
    a.cut_right(16.0);
    a
}
/// White, whatever is behind it: the one thing to press here.
fn play(ui: &mut Ui, r: Rect, x: &Game) {
    let label = if ui.st.game_windows(x).is_empty() { tr("Play now") } else { tr("Back to the game") };
    let was = ui.c;
    (ui.c.accent, ui.c.on_accent) = (rgb(0xffffff), rgb(0x101014));
    let (bg, fg) = if was.dark { (ui.c.accent, ui.c.on_accent) } else { (was.accent, was.on_accent) };
    ui.p.fill(r, r.h / 2.0, bg);
    let w = ui.p.measure(label, 14.0, 600) + 24.0;
    let mut row = r.center(w.min(r.w - 16.0), r.h);
    ui.p.icon(g::PLAY, row.cut_left(16.0), 14.0, fg);
    row.cut_left(8.0);
    ui.text(label, row, 14.0, 600, fg);
    ui.c = was;
    ui.spot(r, label, r.h / 2.0, Act::Play(x.id.clone())).detail = x.name.clone();
}
fn play_width(ui: &Ui, x: &Game) -> f32 {
    ui.p.measure(if ui.st.game_windows(x).is_empty() { tr("Play now") } else { tr("Back to the game") }, 14.0, 600) + 60.0
}
/// Where a game is from, if that is wanted, and what it does.
fn about(st: &State, x: &Game) -> String {
    let shop = Some(x.shop.name()).filter(|s| st.cfg.games.shops && !s.is_empty());
    let open = (!st.game_windows(x).is_empty()).then(|| tr("Running"));
    [shop, open].into_iter().flatten().collect::<Vec<_>>().join(", ")
}
fn cover(ui: &mut Ui, x: &Game, n: usize, r: Rect, draw: Card, pose: Pose) {
    let (on, cfg) = (n == ui.st.selected, &ui.st.cfg.games);
    let act = if on || cfg.one_click || cfg.look == Look::Wall { Act::Play(x.id.clone()) } else { Act::Game(n) };
    let key = format!("game:{}", x.id);
    let s = ui.spot(r, &x.name, CARD, act);
    s.glow = None;
    s.detail = x.shop.name().into();
    s.role = Role::Radio(on);
    s.alt = Act::Open(What::Menu(Menu::Game(x.id.clone())));
    s.pic = Some(key.clone());
    ui.out.sprites.push(Sprite { badge: None, key, r, draw: Drawn::Card(draw), magnify: false, pose: Some(pose) });
}
fn halo(ui: &mut Ui, r: Rect, col: Color, reach: f32) {
    ui.out.sprites.insert(0, Sprite { badge: None, key: "halo".into(), r: r.inset(-reach, -reach), draw: Drawn::Glow(col, reach), magnify: false, pose: None });
}
fn nothing(ui: &Ui, a: Rect) {
    match ui.st.draft(Field::Games) {
        q if q.trim().is_empty() => ui.empty(a, g::GAME, tr("No games found"), tr("Add one, or drop its shortcut here")),
        q => ui.empty(a, g::SEARCH, tr("Nothing found"), q),
    }
}
fn behind(ui: &mut Ui, kind: &str, x: &Game, r: Rect) {
    let (key, pic) = picture(ui.st, x, kind).unwrap_or_else(|| {
        let key = format!("{kind}{}", tint(ui.st, x).hex());
        let pic = ui.st.icon(&key);
        (key, pic)
    });
    ui.out.back = Some(Back { pic, key, r });
}

pub fn draw(ui: &mut Ui) {
    let (st, p) = (ui.st, plan(ui.st, ui.ctx));
    let (v, _) = shown(st);
    match st.cfg.games.look {
        Look::Spotlight => spotlight(ui, p, &v),
        Look::Carousel => carousel(ui, p, &v),
        _ => wall(ui, p, &v),
    }
}

fn spotlight(ui: &mut Ui, p: Plan, v: &[&Game]) {
    let (st, whole) = (ui.st, ui.p.area());
    let chosen = v.get(st.selected).copied();
    let over = st.cfg.games.backdrop && chosen.is_some();
    let mut a = whole.inset(PAD, 0.0);
    a.cut_bottom(PAD);
    let row = a.cut_bottom(p.card.1);
    if over {
        ui.c = night(st);
    }
    let c = ui.c;
    a.cut_top(PAD - 6.0);
    let head = a.cut_top(HEAD);
    let left = tools(ui, head, over, 250.0);
    ui.text(tr("Games"), left, 22.0, 600, c.text);
    let Some(x) = chosen else { return nothing(ui, whole.inset(PAD, 80.0)) };
    if st.cfg.games.backdrop {
        behind(ui, HERO, x, rect(0.0, 0.0, whole.w, row.y + 26.0));
    }
    // From the row upwards: the button, and the name over it.
    a.cut_bottom(30.0);
    let mut line = a.cut_bottom(44.0);
    let w = play_width(ui, x);
    play(ui, line.cut_left(w), x);
    line.cut_left(18.0);
    let place = format!("{} / {}", st.selected + 1, v.len());
    let w = ui.p.measure(&place, 13.0, 600) + 24.0;
    let end = line.cut_right(w).center(w, 28.0);
    plate(ui, end, over);
    ui.center(&place, end, 13.0, 600, if over { c.text } else { c.dim });
    ui.text(&about(st, x), line, 14.0, 400, c.text);
    a.cut_bottom(20.0);
    let logo = logo(st, x, HERO).filter(|_| over).map(|l| l.1);
    match logo {
        Some(Some(b)) => {
            let k = (340.0 / b.w as f32).min((a.h - 10.0).min(130.0) / b.h as f32);
            let (w, h) = (b.w as f32 * k, b.h as f32 * k);
            ui.p.image_fit(&b, rect(a.x, a.bottom() - h, w, h), 1.0);
        }
        // On its way.
        Some(None) => {}
        None => ui.text(&x.name, a.cut_bottom(48.0), 36.0, 600, c.text),
    }

    let from = st.games_from.min(v.len().saturating_sub(p.cols));
    let mut lit = None;
    for (i, x) in v.iter().enumerate().skip(from).take(p.cols) {
        let on = i == st.selected;
        let r = rect(row.x + (i - from) as f32 * (p.card.0 + GAP), row.y - if on { 9.0 } else { 0.0 }, p.card.0, p.card.1);
        let pose = Pose { scale: if on { 1.07 } else { 1.0 }, turn: 0.0, shade: if on { 0.0 } else { 0.22 }, on, frame: st.pal.text };
        if on {
            lit = Some((*x, i, r, pose));
        } else {
            cover(ui, x, i, r, face(st, x, false, false), pose);
        }
    }
    if let Some((x, i, r, pose)) = lit {
        cover(ui, x, i, r, face(st, x, false, false), pose);
        halo(ui, r, tint(st, x), HALO);
    }
}

fn carousel(ui: &mut Ui, p: Plan, v: &[&Game]) {
    let (st, whole) = (ui.st, ui.p.area());
    ui.c = night(st);
    let c = ui.c;
    // Next to the covers there is only the desktop.
    ui.spot(whole, tr("Close"), 0.0, Act::Close).glow = None;
    let mut a = whole;
    let top = a.cut_top(HEAD);
    tools(ui, top.center(420.0f32.min(whole.w), HEAD), true, 320.0);
    let foot = a.cut_bottom(FOOT.1 + 10.0).center(FOOT.0.min(whole.w), FOOT.1);
    ui.p.fill(foot, 30.0, rgb(0x0d0d12).alpha(0.80));
    ui.p.stroke(foot, 30.0, 1.0, Color::WHITE.alpha(0.16));
    // Nothing happens between the buttons.
    ui.spot(foot, "", 0.0, Act::None).glow = None;
    let Some(x) = v.get(st.selected).copied() else {
        ui.out.back = Some(Back { key: format!("{GLOW}#000000"), pic: st.icon(&format!("{GLOW}#000000")), r: whole });
        return nothing(ui, foot);
    };
    if st.cfg.games.backdrop {
        behind(ui, GLOW, x, whole);
    } else {
        ui.out.back = Some(Back { key: format!("{GLOW}#000000"), pic: st.icon(&format!("{GLOW}#000000")), r: whole });
    }
    let mut q = foot.inset(18.0, 0.0);
    let n = v.len();
    if n > 1 {
        ui.icon_button(q.cut_left(48.0).center(48.0, 48.0), g::LEFT, tr("Previous"), Act::Game((st.selected + n - 1) % n));
        ui.icon_button(q.cut_right(48.0).center(48.0, 48.0), g::RIGHT, tr("Next"), Act::Game((st.selected + 1) % n));
    }
    q = q.inset(12.0, 0.0);
    let w = play_width(ui, x);
    play(ui, q.cut_right(w).center(w, 46.0), x);
    q.cut_right(16.0);
    let mid = q.center(q.w, 48.0);
    ui.text(&x.name, rect(mid.x, mid.y, mid.w, 27.0), 19.0, 600, c.text);
    let count = tr("{a} of {b}").replace("{a}", &(st.selected + 1).to_string()).replace("{b}", &n.to_string());
    let line = [about(st, x), count].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    ui.text(&line, rect(mid.x, mid.y + 28.0, mid.w, 19.0), 13.0, 400, c.dim);

    let f = p.card.0 / 280.0;
    let mid = rect(a.cx() - p.card.0 / 2.0, a.y + 34.0, p.card.0, p.card.1);
    for (i, o) in ring(n, st.selected, p.cols) {
        let (dx, scale, turn, shade) = RING[o.unsigned_abs().min(RING.len() - 1)];
        let side = o.signum() as f32;
        let pose = Pose { scale, turn: -turn * side, shade, on: o == 0, frame: Color::WHITE };
        cover(ui, v[i], i, mid.offset(dx * f * side, 0.0), face(st, v[i], false, false), pose);
        // To be clicked where it can be seen.
        let (w, h) = (p.card.0 * scale * turn.to_radians().cos(), p.card.1 * scale);
        ui.out.spots.last_mut().unwrap().r = mid.offset(dx * f * side, 0.0).center(w, h);
    }
    // Right on the desktop light looks stronger than on a panel.
    halo(ui, mid, tint(st, x).alpha(0.5), HALO / 2.0);
}

fn wall(ui: &mut Ui, p: Plan, v: &[&Game]) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(EDGE, EDGE);
    let head = a.cut_top(HEAD);
    let mut left = tools(ui, head, false, 250.0);
    let w = ui.p.measure(tr("Games"), 22.0, 600) + 18.0;
    ui.text(tr("Games"), left.cut_left(w), 22.0, 600, c.text);
    a.cut_top(18.0);
    let line = match v.get(st.selected) {
        Some(x) => [x.name.clone(), about(st, x)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        None => plural(v.len() as u64, "game", "games"),
    };
    ui.text(&line, left.offset(0.0, 2.0), 13.5, 400, c.dim);
    let more = !searching(st);
    if v.is_empty() && !more {
        return nothing(ui, a);
    }
    let from = roll(st, ui.ctx, 0) * p.cols;
    let place = |i: usize| {
        let i = i - from;
        rect(a.x + (i % p.cols) as f32 * (p.card.0 + JOINT), a.y + (i / p.cols) as f32 * (p.card.1 + JOINT), p.card.0, p.card.1)
    };
    let seen = from..from + p.cols * p.rows;
    let mut lit = None;
    for (i, x) in v.iter().enumerate().filter(|(i, _)| seen.contains(i)) {
        let on = i == st.selected;
        let pose = Pose { scale: if on { 1.09 } else { 1.0 }, turn: 0.0, shade: 0.0, on, frame: st.pal.text };
        if on {
            lit = Some((*x, i, pose));
        } else {
            cover(ui, x, i, place(i), face(st, x, true, false), pose);
        }
    }
    if let Some((x, i, pose)) = lit {
        cover(ui, x, i, place(i), face(st, x, true, true), pose);
        halo(ui, place(i), tint(st, x), HALO);
    }
    // How far down this is.
    let rows = (v.len() + more as usize).div_ceil(p.cols);
    if rows > p.rows {
        let all = rect(a.right() + EDGE / 2.0 - 1.5, a.y, 3.0, a.h);
        let part = all.h / rows as f32;
        ui.p.fill(rect(all.x, all.y + part * (from / p.cols) as f32, all.w, part * p.rows as f32), 1.5, c.faint);
    }
    if more && seen.contains(&v.len()) {
        add_button(ui, place(v.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::config::{GamesLook, Size};
    fn state(n: usize) -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.games = (0..n).map(|i| Game { id: format!("g{i}"), name: format!("{i:03}"), ..Default::default() }).collect();
        st
    }
    fn screen(w: f32, h: f32) -> Ctx {
        Ctx { apps: 0, monitor: 0, w, h }
    }
    #[test]
    fn every_picker_fits_every_screen() {
        for (w, h) in [(1366.0, 768.0), (1920.0, 1080.0), (2560.0, 1440.0), (3440.0, 1440.0), (1080.0, 1920.0)] {
            for look in [GamesLook::Wall, GamesLook::Spotlight, GamesLook::Carousel] {
                for size in Size::ALL {
                    for n in [0, 1, 7, 19, 300] {
                        let mut st = state(n);
                        (st.cfg.games.look, st.cfg.games.cards) = (look, *size);
                        let p = plan(&st, screen(w, h));
                        assert!(p.size.0 <= w && p.size.1 <= h - 60.0 && p.rows > 0 && p.card.0 > 60.0, "{look:?} {size:?} with {n} on {w}x{h}: {p:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn the_keys_reach_every_game_and_keep_it_in_view() {
        let ctx = screen(1920.0, 1080.0);
        for look in [GamesLook::Wall, GamesLook::Spotlight, GamesLook::Carousel] {
            let mut st = state(43);
            st.cfg.games.look = look;
            let p = plan(&st, ctx);
            for i in 0..43 {
                assert_eq!(st.selected, i, "{look:?}");
                match look {
                    GamesLook::Wall => assert!((st.games_from..st.games_from + p.rows).contains(&(i / p.cols))),
                    GamesLook::Spotlight => assert!((st.games_from..st.games_from + p.cols).contains(&i)),
                    _ => {}
                }
                st.selected = go(&st, ctx, 1, 0);
                st.games_from = follow(&st, ctx);
            }
            // Around in the ring, otherwise it is the end.
            assert_eq!(st.selected, if look == GamesLook::Carousel { 0 } else { 42 });
            st.games.clear();
            assert_eq!(go(&st, ctx, 1, 0), 0);
        }
    }
    #[test]
    fn a_picture_that_is_gone_gives_way_to_the_next() {
        use smooth_core::games::Art;
        let mut st = state(1);
        let art = Art { cover: "c".into(), hero: "h".into(), logo: "l".into() };
        st.games[0] = Game { id: "steam://1".into(), open: "steam://1".into(), name: "Raft".into(), icon: "i".into(), art, ..Default::default() };
        let pic = |st: &State, key: &str, there: bool| {
            let b = there.then(|| smooth_compose::Bitmap::new(1, 1, vec![9, 9, 9, 255]));
            if !there {
                st.failed.borrow_mut().insert(key.into());
            }
            st.icons.borrow_mut().insert(key.into(), b);
        };
        let key = |st: &State, kind| picture(st, &st.games[0], kind).map(|p| p.0);
        assert_eq!((key(&st, COVER).as_deref(), key(&st, WIDE).as_deref()), (Some("cover:c"), Some("wide:h")));
        // No name while its cover is on the way, and nothing is taken for missing yet.
        assert!(face(&st, &st.games[0], false, false).name.is_empty());
        // Steam has emptied its folder: the icon and the name instead of a blank card.
        pic(&st, "cover:c", false);
        pic(&st, "wide:h", false);
        pic(&st, "logo:l", false);
        pic(&st, "i", true);
        for wide in [false, true] {
            let c = face(&st, &st.games[0], wide, false);
            assert!(c.pic.is_none() && c.icon.is_some() && c.name == "Raft", "{wide}");
        }
        // One the user chose goes first, without the logo of the shop.
        st.failed.borrow_mut().clear();
        st.cfg.games.pictures.insert("steam://1".into(), "own".into());
        assert_eq!((key(&st, COVER).as_deref(), key(&st, HERO).as_deref()), (Some("cover:own"), Some("hero:own")));
        assert!(logo(&st, &st.games[0], WIDE).is_none() && face(&st, &st.games[0], true, false).name == "Raft");
        // Unless the file has gone since.
        pic(&st, "wide:own", false);
        assert_eq!((key(&st, WIDE).as_deref(), logo(&st, &st.games[0], WIDE).is_some()), (Some("wide:h"), true));
        // The same with small ones.
        st.cfg.bar.icons.insert("steam://1".into(), "gone.png".into());
        pic(&st, "gone.png", false);
        assert_eq!(st.first(icons(&st, &st.games[0])).unwrap().0, "i");
    }
    #[test]
    fn the_wheel_ends_with_the_place_to_add_one() {
        let ctx = screen(1920.0, 1080.0);
        let mut st = state(50);
        let p = plan(&st, ctx);
        assert_eq!((p.cols, roll(&st, ctx, -3)), (5, 0));
        // What was chosen comes along, in its column.
        st.selected = 3;
        st.games_from = 4;
        assert_eq!(in_view(&st, ctx), 23);
        (st.selected, st.games_from) = (49, 0);
        assert_eq!(in_view(&st, ctx), (p.rows - 1) * 5 + 4);
        // Fifty games fill ten rows, and the eleventh is there for one more.
        assert_eq!(roll(&st, ctx, 99) + p.rows, 11);
        st.drafts.insert(Field::Games, smooth_core::edit::TextBox::new("0"));
        assert!(roll(&st, ctx, 99) + p.rows <= 10);
    }
}
