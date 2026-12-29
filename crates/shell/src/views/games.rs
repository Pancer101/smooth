//! Every game on this computer on one page, whatever shop it is from.
use super::pickers;
use crate::icons::{COVER, LOGO};
use crate::state::*;
use crate::ui::*;
use smooth_compose::Bitmap;
use smooth_core::config::GamesLook;
use smooth_core::games::{self, Game};
use smooth_core::i18n::{plural, tr};
use smooth_core::{rect, Rect};
use std::rc::Rc;

const PAD: f32 = 18.0;
const COLS: usize = 5;
const TILE: f32 = 122.0;
const HEAD: f32 = 32.0;
const FOOT: f32 = 32.0;

/// In plain icons, or one of the pictures in `pickers`?
fn plain(st: &State) -> bool {
    st.cfg.games.look == GamesLook::Icons
}
pub fn shown(st: &State) -> (Vec<&Game>, usize) {
    games::shown(&st.games, &st.cfg.games, st.draft(Field::Games))
}
pub fn chosen(st: &State) -> Option<&Game> {
    shown(st).0.get(st.selected).copied()
}
/// What an arrow key selects.
pub fn go(st: &State, ctx: Ctx, dx: isize, dy: isize) -> usize {
    if !plain(st) {
        return pickers::go(st, ctx, dx, dy);
    }
    let (v, first) = shown(st);
    games::step(first, v.len(), COLS, st.selected, dx, dy)
}

pub fn add(id: &str) -> Act {
    let id = id.to_string();
    Act::Set(Rc::new(move |c| {
        c.games.hidden.retain(|x| *x != id);
        c.games.added.push(id.clone());
    }))
}
/// Take out what the user added.
pub fn remove(id: &str) -> Act {
    let id = id.to_string();
    Act::Set(Rc::new(move |c| {
        c.games.added.retain(|x| *x != id);
        c.games.favourites.retain(|x| *x != id);
        c.games.played.remove(&id);
        c.games.pictures.remove(&id);
    }))
}
pub fn hide(id: &str) -> Act {
    let id = id.to_string();
    Act::Set(Rc::new(move |c| c.games.hidden.push(id.clone())))
}
/// The keys of the small picture of a game, best first. What the user chose may have been moved since.
pub fn icons(st: &State, x: &Game) -> Vec<String> {
    let own = st.cfg.bar.icons.get(&x.id).cloned();
    let shop = Some(x.icon.clone()).filter(|i| !i.is_empty());
    // An address says nothing about a picture, but Windows knows apps, files and what Steam has.
    let app = (x.id == x.open).then(|| x.id.clone());
    [own, shop, app].into_iter().flatten().collect()
}
/// The large picture of a game: `COVER`, or a wide one.
pub fn picture(st: &State, x: &Game, kind: &str) -> Option<(String, Option<Rc<Bitmap>>)> {
    let shop = if kind == COVER { &x.art.cover } else { &x.art.hero };
    st.first([own_picture(st, x), Some(shop)].into_iter().flatten().filter(|p| !p.is_empty()).map(|p| format!("{kind}{p}")))
}
fn own_picture<'a>(st: &'a State, x: &Game) -> Option<&'a String> {
    st.cfg.games.pictures.get(&x.id)
}
/// The name as the game writes it. It does not go with a picture the user chose, which may have one.
pub fn logo(st: &State, x: &Game, kind: &str) -> Option<(String, Option<Rc<Bitmap>>)> {
    let own = own_picture(st, x).is_some_and(|p| !st.failed.borrow().contains(&format!("{kind}{p}")));
    st.first((!own && !x.art.logo.is_empty()).then(|| format!("{LOGO}{}", x.art.logo)))
}
/// Files that can be started like a game.
pub fn fits(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| ["exe", "lnk", "url"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}
/// What stands for a game on the bar: only something that can be started from there.
pub fn app(st: &State, g: &Game) -> Option<String> {
    let known = st.apps.iter().find(|a| a.id == g.id).or_else(|| st.apps.iter().find(|a| a.name == g.name));
    known.map(|a| a.id.clone()).or_else(|| (g.open == g.id && (g.id.contains(":\\") || g.id.starts_with("steam:"))).then(|| g.id.clone()))
}

/// Height of the list: a heading and its rows, once or twice.
fn tall(n: usize, first: usize) -> f32 {
    let part = |n: usize| if n > 0 { HEAD + n.div_ceil(COLS) as f32 * TILE } else { 0.0 };
    part(first) + part(n - first)
}

/// The place of a game that is not there yet.
pub fn add_button(ui: &mut Ui, r: Rect) {
    let c = ui.c;
    ui.p.fill(r, CARD, c.well);
    ui.p.stroke(r, CARD, 1.0, c.line);
    ui.p.icon(g::ADD, rect(r.x, r.cy() - 24.0, r.w, 24.0), 20.0, c.dim);
    ui.center(tr("Add a game"), rect(r.x + 8.0, r.cy() + 6.0, r.w - 16.0, 20.0), 13.0, 600, c.dim);
    ui.spot(r, tr("Add a game"), CARD, Act::AddGame);
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    if !plain(st) {
        return pickers::plan(st, ctx).size;
    }
    // The size without a search, so that the panel stays as it is while typing.
    let (v, first) = games::shown(&st.games, &st.cfg.games, "");
    let list = tall(v.len(), first).clamp(HEAD + 2.0 * TILE, 2.0 * HEAD + 3.5 * TILE);
    (680.0f32.min(ctx.w - 24.0), (PAD + 48.0 + 10.0 + list + 8.0 + FOOT + PAD).min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    if !plain(ui.st) {
        return pickers::draw(ui);
    }
    let (st, c) = (ui.st, ui.c);
    let cfg = &st.cfg.games;
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut top = a.cut_top(48.0);
    let sorts = [(tr("Recent").to_string(), !cfg.by_name, Act::Set(Rc::new(|c| c.games.by_name = false))), (tr("By name").to_string(), cfg.by_name, Act::Set(Rc::new(|c| c.games.by_name = true)))];
    let w = sorts.iter().map(|s| ui.p.measure(&s.0, 12.5, 600) + 26.0).fold(0.0, f32::max) * 2.0;
    ui.segments(top.cut_right(w).center(w, 40.0), &sorts);
    top.cut_right(10.0);
    ui.field(top, Field::Games, tr("Search your games"), Some(g::SEARCH), 15.0);
    a.cut_top(10.0);

    let mut foot = a.cut_bottom(FOOT);
    a.cut_bottom(8.0);
    let (v, first) = shown(st);
    let w = ui.p.measure(tr("Add a game"), 13.0, 600) + 44.0;
    ui.button(foot.cut_left(w), Some(g::ADD), tr("Add a game"), Kind::Normal, Act::AddGame);
    foot.cut_left(8.0);
    // Only those that are still there.
    let hidden = st.games.iter().filter(|g| cfg.hidden.contains(&g.id)).count();
    if hidden > 0 {
        let label = format!("{} ({hidden})", tr("Show hidden"));
        let w = ui.p.measure(&label, 13.0, 600) + 24.0;
        ui.button(foot.cut_left(w), None, &label, Kind::Quiet, Act::Set(Rc::new(|c| c.games.hidden.clear())));
    }
    ui.right(&plural((st.games.len() - hidden) as u64, "game", "games"), foot.inset(4.0, 0.0), 12.0, 400, c.faint);

    if v.is_empty() {
        let q = st.draft(Field::Games);
        return if q.trim().is_empty() { ui.empty(a, g::GAME, tr("No games found"), tr("Add one below, or drop its shortcut here")) } else { ui.empty(a, g::SEARCH, tr("Nothing found"), q) };
    }
    ui.out.body = Some((a, tall(v.len(), first)));
}

pub fn body(ui: &mut Ui) {
    let st = ui.st;
    let mut a = ui.p.area();
    let (v, first) = shown(st);
    let rest = if !st.draft(Field::Games).trim().is_empty() { tr("Found") } else { tr("All games") };
    for (title, from, part) in [(tr("Favourites"), 0, &v[..first]), (rest, first, &v[first..])] {
        if part.is_empty() {
            continue;
        }
        ui.text(title, a.cut_top(HEAD).inset(6.0, 0.0), 13.0, 600, ui.c.dim);
        for (n, row) in part.chunks(COLS).enumerate() {
            for (k, (x, r)) in row.iter().zip(a.cut_top(TILE).columns(COLS, 0.0)).enumerate() {
                tile(ui, r, x, from + n * COLS + k);
            }
        }
    }
}

fn tile(ui: &mut Ui, r: Rect, x: &Game, n: usize) {
    let (st, c) = (ui.st, ui.c);
    let q = r.inset(4.0, 3.0);
    let (on, open) = (n == st.selected, !st.game_windows(x).is_empty());
    if on {
        ui.out.ring = Some((q, 16.0));
    }
    let long = ui.p.measure(&x.name, 12.5, 600) > q.w - 12.0;
    let under = if open { tr("Running") } else { x.shop.name() };
    let s = ui.spot(q, &x.name, 16.0, Act::Play(x.id.clone()));
    s.detail = under.into();
    s.role = Role::Radio(on);
    s.tip = long.then(|| x.name.clone());
    s.alt = Act::Open(What::Menu(Menu::Game(x.id.clone())));
    let pic = rect(q.cx() - 26.0, q.y + 12.0, 52.0, 52.0);
    if ui.p.sees(pic) {
        match st.first(icons(st, x)).and_then(|i| i.1) {
            Some(b) => ui.p.image_fit(&b, pic, 1.0),
            None => letter(ui.p, &c, &x.name, pic),
        }
    }
    ui.center(&x.name, rect(q.x + 6.0, pic.bottom() + 8.0, q.w - 12.0, 18.0), 12.5, 600, c.text);
    ui.center(under, rect(q.x + 6.0, pic.bottom() + 25.0, q.w - 12.0, 16.0), 11.0, 400, if open { c.accent } else { c.faint });
}
