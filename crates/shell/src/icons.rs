//! Where pictures come from. A key is an app id, a path, or one of these prefixes.
use smooth_platform::image::Pixels;
use smooth_platform::{apps, image, vault, wins};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};

/// Pixels of an app icon; depends on how fine the screens are.
pub static SIZE: AtomicI32 = AtomicI32::new(64);

/// Are they seen on a light ground? Some apps have another picture for it.
pub static LIGHT: AtomicBool = AtomicBool::new(false);

/// Do full squares get round corners?
pub static ROUND: AtomicBool = AtomicBool::new(false);

/// Pictures that came with notifications.
pub const FACE: &str = "face:";

/// Pictures to look at closely: only a few of them are kept.
pub const BIG: &str = "big:";

/// Pictures of games: their boxes, wide ones for small cards, a large one to stand behind a page, the same as mere
/// light, and names as the games write them. `HERO` and `GLOW` can also be made of a colour.
pub const COVER: &str = "cover:";
pub const WIDE: &str = "wide:";
pub const HERO: &str = "hero:";
pub const GLOW: &str = "glow:";
pub const LOGO: &str = "logo:";
/// Whether it is one of those, of which there is no need once the games are closed.
pub fn of_game(key: &str) -> bool {
    [COVER, WIDE, HERO, GLOW, LOGO].iter().any(|p| key.starts_with(p))
}

/// From 0 to 1 without an edge at either end.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Darken and fade every pixel: `f` tells for a place, from 0 to 1 both ways, how much of the light and of the picture stays.
fn mask(p: &mut Pixels, f: impl Fn(f32, f32) -> (f32, f32)) {
    let (w, h) = (p.w as f32, p.h as f32);
    for (i, px) in p.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (light, stays) = f((i as u32 % p.w) as f32 / w, (i as u32 / p.w) as f32 / h);
        for c in &mut px[..3] {
            *c = (*c as f32 * light * stays) as u8;
        }
        px[3] = (px[3] as f32 * stays) as u8;
    }
}
/// A picture, or a slope of the colour with that name.
fn scene(of: &str, max: u32) -> Option<Pixels> {
    let Some(c) = Some(of).filter(|o| o.starts_with('#')).and_then(smooth_core::color::Color::parse) else { return image::load(of, max).ok() };
    let (w, h) = (384u32, 124u32);
    let at = |i: u32| {
        let k = 0.25 + 0.6 * smooth((i % w) as f32 / w as f32 * 0.8 + (1.0 - (i / w) as f32 / h as f32) * 0.3);
        [c.b * k, c.g * k, c.r * k, 1.0].map(|v| (v * 255.0) as u8)
    };
    Some(Pixels { w, h, bgra: (0..w * h).flat_map(at).collect() })
}
/// To stand behind a page: dark where there is text on it, and gone towards the bottom.
fn hero(of: &str) -> Option<Pixels> {
    let mut p = scene(of, 1920)?;
    mask(&mut p, |x, y| {
        let left = 0.82 * smooth(1.0 - x / 0.66);
        let top = 0.5 * smooth(1.0 - y / 0.3);
        ((1.0 - left) * (1.0 - top), 1.0 - smooth((y - 0.8) / 0.2))
    });
    Some(p)
}
/// Its colours as faint light in a dark room, without an end.
fn glow(of: &str) -> Option<Pixels> {
    let mut p = scene(of, 480)?.shrink(480, 184);
    p.blur(16);
    mask(&mut p, |x, y| (0.5, 0.5 * smooth(1.0 - (x - 0.5).hypot(y - 0.5) / 0.44)));
    Some(p)
}

/// Slow; runs on a worker thread. `window` is one of the app's, if it has any.
pub fn load(key: &str, window: Option<isize>) -> Option<Pixels> {
    // Windows cannot look into the pictures that were copied.
    let ours = |p, max| vault::ours(p).then(|| image::decode(&vault::read(p).ok()?, max).ok()).flatten();
    if let Some(p) = key.strip_prefix("preview:") {
        return ours(p, 256).or_else(|| apps::preview(p, 256));
    }
    if let Some(p) = key.strip_prefix(BIG) {
        let big = crate::jobs::BIG;
        return ours(p, big).or_else(|| image::load(p, big).ok()).or_else(|| apps::preview(p, 256));
    }
    if let Some(p) = key.strip_prefix("wall:") {
        return image::load(p, 280).ok();
    }
    if let Some(p) = key.strip_prefix(FACE) {
        return image::load(p, 128).ok();
    }
    if let Some(p) = key.strip_prefix(COVER) {
        return image::load(p, 600).ok();
    }
    if let Some(p) = key.strip_prefix(WIDE) {
        return image::load(p, 960).ok();
    }
    if let Some(p) = key.strip_prefix(LOGO) {
        return image::load(p, 480).ok();
    }
    if let Some(p) = key.strip_prefix(HERO) {
        return hero(p);
    }
    if let Some(p) = key.strip_prefix(GLOW) {
        return glow(p);
    }
    if key.starts_with("tray:") || key.is_empty() {
        return None;
    }
    let round = |p| if ROUND.load(Relaxed) { image::round_off(p) } else { p };
    let ext = std::path::Path::new(key).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // An icon chosen by the user.
    if key.contains(":\\") && ["png", "jpg", "jpeg", "ico", "webp", "bmp"].contains(&ext.as_str()) {
        return image::load(key, SIZE.load(Relaxed).max(96) as u32).ok().map(round).or_else(|| apps::icon(key, SIZE.load(Relaxed), LIGHT.load(Relaxed)));
    }
    // Without an icon in the program Windows would only give a blank one.
    let own = window.filter(|_| matches!(ext.as_str(), "exe" | "lnk") && !apps::has_icon(key)).and_then(wins::icon);
    let app = || apps::icon(key, SIZE.load(Relaxed), LIGHT.load(Relaxed));
    own.or_else(app).or_else(|| apps::sender_icon(key)).or_else(|| window.and_then(wins::icon)).map(round)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backgrounds_end_softly() {
        let alpha = |p: &Pixels, x: u32, y: u32| p.bgra[((y * p.w + x) * 4 + 3) as usize];
        let p = load("hero:#4060ff", None).unwrap();
        assert_eq!((alpha(&p, 9, 9), alpha(&p, 9, p.h / 2)), (255, 255));
        assert!(alpha(&p, 200, p.h - 1) < 4);
        // Light from the picture, dark under the words.
        let light = |x: u32| p.bgra[((p.h / 2 * p.w + x) * 4) as usize];
        assert!(light(20) * 3 < light(p.w - 20));
        let p = load("glow:#4060ff", None).unwrap();
        let edge = (0..p.w).flat_map(|x| [(x, 0), (x, p.h - 1)]).chain((0..p.h).flat_map(|y| [(0, y), (p.w - 1, y)]));
        assert!(alpha(&p, p.w / 2, p.h / 2) > 100 && edge.into_iter().all(|(x, y)| alpha(&p, x, y) == 0));
        assert!(of_game("logo:x") && !of_game("big:x") && load(r"hero:C:\none.jpg", None).is_none());
    }
}
