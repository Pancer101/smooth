//! The games on this computer: what the shops wrote down about them, and in which order they are shown.
//! Where each shop keeps its games was found out by FluidWin (MIT, © 2026 Clooudy and contributors).
use crate::config::Games;
use crate::search::{fold, score};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shop {
    Steam,
    Epic,
    Riot,
    Ubisoft,
    Gog,
    Ea,
    BattleNet,
    Xbox,
    /// Put there by the user.
    #[default]
    Own,
}
impl Shop {
    pub fn name(self) -> &'static str {
        match self {
            Shop::Steam => "Steam",
            Shop::Epic => "Epic Games",
            Shop::Riot => "Riot Games",
            Shop::Ubisoft => "Ubisoft",
            Shop::Gog => "GOG",
            Shop::Ea => "EA",
            Shop::BattleNet => "Battle.net",
            Shop::Xbox => "Xbox",
            Shop::Own => "",
        }
    }
}

/// Pictures of a game that its shop keeps on this computer. Each may be missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Art {
    /// Upright, as on a box.
    pub cover: String,
    /// Wide, without the name.
    pub hero: String,
    /// The name as the game writes it, on nothing.
    pub logo: String,
}
/// The ones to use among the files Steam keeps for a game. Some are in folders named after what is in them.
pub fn art(files: &[String]) -> Art {
    let find = |names: &[&str]| {
        let named = |n: &&str| files.iter().find(|f| f.rsplit(['\\', '/']).next().is_some_and(|l| l.eq_ignore_ascii_case(n)));
        names.iter().find_map(named).cloned().unwrap_or_default()
    };
    Art { cover: find(&["library_600x900.jpg", "library_capsule.jpg"]), hero: find(&["library_hero.jpg"]), logo: find(&["logo.png"]) }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Game {
    /// What the settings know it by; stays the same over updates.
    pub id: String,
    pub name: String,
    /// An address, a program or an app id that starts it.
    pub open: String,
    pub args: String,
    /// The program behind a shortcut, to know its window by.
    pub program: String,
    /// Its folder, if it has one to itself.
    pub place: String,
    /// The file its picture comes from; empty for that of the id.
    pub icon: String,
    pub art: Art,
    pub shop: Shop,
}

/// A path the way they are compared.
pub fn plain(path: &str) -> String {
    path.trim().trim_matches('"').replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

impl Game {
    /// Is this program part of it? `exe` is a full path.
    pub fn owns(&self, exe: &str) -> bool {
        let (exe, place) = (plain(exe), plain(&self.place));
        if exe.is_empty() {
            return false;
        }
        // The client of Riot starts several games and is none itself.
        if self.args.is_empty() && exe == plain(&self.open) || exe == plain(&self.program) {
            return true;
        }
        // A wrong entry in the registry must not make everything on a disk a part of a game.
        let shared = place.len() <= 3 || matches!(place.get(3..), Some("windows" | "users" | "program files" | "program files (x86)" | "programdata"));
        !shared && exe.strip_prefix(&place).is_some_and(|r| r.starts_with('\\'))
    }
}

/// A manifest of the Epic Games Launcher.
pub fn epic(manifest: &str) -> Option<Game> {
    let v: serde_json::Value = serde_json::from_str(manifest.trim_start_matches('\u{feff}')).ok()?;
    let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let (name, app, main) = (text("DisplayName"), text("AppName"), text("MainGameAppName"));
    let kinds: Vec<String> = v["AppCategories"].as_array().into_iter().flatten().filter_map(|c| Some(c.as_str()?.to_lowercase())).collect();
    let is = |k: &str| kinds.iter().any(|c| c == k);
    // Not what is half there, an addition to another game, or the engine.
    if name.is_empty() || app.is_empty() || v["bIsIncompleteInstall"] == true || !main.is_empty() && !main.eq_ignore_ascii_case(&app) || (is("engines") || is("plugins")) && !is("games") {
        return None;
    }
    let (space, item) = (text("CatalogNamespace"), text("CatalogItemId"));
    let full = if space.is_empty() || item.is_empty() { app.clone() } else { format!("{space}%3A{item}%3A{app}") };
    let place = text("InstallLocation").replace('/', "\\").trim_end_matches('\\').to_string();
    let exe = text("LaunchExecutable").replace('/', "\\");
    Some(Game {
        id: format!("epic:{app}"),
        name,
        open: format!("com.epicgames.launcher://apps/{full}?action=launch&silent=true"),
        icon: if exe.is_empty() { String::new() } else { format!("{place}\\{exe}") },
        place,
        shop: Shop::Epic,
        ..Default::default()
    })
}

/// `Riot Game valorant.live`, as the list of installed programs calls it: product and patch line.
pub fn riot(key: &str) -> Option<(&str, &str)> {
    let (product, line) = key.strip_prefix("Riot Game ")?.split_once('.')?;
    (!product.is_empty() && !line.is_empty() && !product.eq_ignore_ascii_case("Riot_Client")).then_some((product, line))
}
/// Where the client of Riot is, best first.
pub fn riot_clients(installs: &str) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(installs.trim_start_matches('\u{feff}')).unwrap_or_default();
    ["rc_live", "rc_default"].iter().filter_map(|k| Some(v[*k].as_str()?.replace('/', "\\"))).collect()
}

/// The name of the package in a `MicrosoftGame.config`.
pub fn xbox(config: &str) -> Option<&str> {
    let tag = config.split("<Identity").nth(1)?.split('>').next()?;
    let (_, rest) = tag.split_once("Name=")?;
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    rest[1..].split(quote).next().filter(|n| !n.is_empty())
}

/// How likely a program in the folder of a game is the game: `None` for what only comes with it.
pub fn likely(file: &str, size: u64) -> Option<(bool, u64)> {
    const BESIDE: [&str; 9] = ["crash", "unins", "setup", "redist", "crs-", "easyanticheat", "battleye", "prereq", "cleanup"];
    let f = file.to_lowercase();
    (f.ends_with(".exe") && !BESIDE.iter().any(|b| f.contains(b))).then_some((!f.contains("launcher"), size))
}

/// What the page shows: the games in order, and how many favourites they begin with.
pub fn shown<'a>(all: &'a [Game], cfg: &Games, query: &str) -> (Vec<&'a Game>, usize) {
    let seen = all.iter().filter(|g| !cfg.hidden.contains(&g.id));
    if !query.trim().is_empty() {
        let mut v: Vec<_> = seen.filter_map(|g| Some((score(query, &g.name)?, g))).collect();
        v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.len().cmp(&b.1.name.len())));
        return (v.into_iter().map(|x| x.1).collect(), 0);
    }
    let mut v: Vec<_> = seen.collect();
    v.sort_by_cached_key(|g| {
        let played = if cfg.by_name { 0 } else { cfg.played.get(&g.id).copied().unwrap_or(0) };
        (!cfg.favourites.contains(&g.id), std::cmp::Reverse(played), g.name.chars().map(fold).collect::<String>())
    });
    let n = v.iter().take_while(|g| cfg.favourites.contains(&g.id)).count();
    (v, n)
}

/// Where an arrow key leads in a grid that starts a new row after the first `first`.
pub fn step(first: usize, n: usize, cols: usize, at: usize, dx: isize, dy: isize) -> usize {
    let last = n.saturating_sub(1);
    let at = at.min(last);
    if dy == 0 {
        return at.saturating_add_signed(dx).min(last);
    }
    // Row and column, with the rows of both parts counted through.
    let above = first.div_ceil(cols);
    let (row, col) = if at < first { (at / cols, at % cols) } else { (above + (at - first) / cols, (at - first) % cols) };
    let rows = above + (n - first.min(n)).div_ceil(cols);
    let to = row.saturating_add_signed(dy);
    if to >= rows || to == row {
        return at;
    }
    if to < above {
        (to * cols + col).min(first - 1)
    } else {
        (first + (to - above) * cols + col).min(last)
    }
}

/// Which cards stand in a ring around number `at`, and how far from it: the furthest first, so that each lies over
/// the one before. No more than `side` on either side, and none twice.
pub fn ring(n: usize, at: usize, side: usize) -> Vec<(usize, isize)> {
    if n == 0 {
        return vec![];
    }
    let (left, right) = (((n - 1) / 2).min(side) as isize, (n / 2).min(side) as isize);
    let mut v: Vec<isize> = (-left..=right).collect();
    v.sort_by_key(|o| std::cmp::Reverse(o.abs()));
    v.into_iter().map(|o| ((at.min(n - 1) as isize + o).rem_euclid(n as isize) as usize, o)).collect()
}
/// Where a window of `fit` out of `n` begins so that `at` shows, with a neighbour on either side if there is one.
pub fn keep(from: usize, at: usize, fit: usize, n: usize) -> usize {
    let last = n.saturating_sub(fit);
    let peek = (fit > 2) as usize;
    let most = at.saturating_sub(peek);
    let least = (at + peek + 1).saturating_sub(fit);
    from.clamp(least.min(most), most).min(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_ring_closes_and_shows_nothing_twice() {
        assert_eq!(ring(0, 0, 4), []);
        assert_eq!(ring(1, 5, 4), [(0, 0)]);
        assert_eq!(ring(2, 0, 4), [(1, 1), (0, 0)]);
        assert_eq!(ring(20, 0, 2), [(18, -2), (2, 2), (19, -1), (1, 1), (0, 0)]);
        for n in 1..14 {
            let mut v: Vec<_> = ring(n, n / 2, 4).iter().map(|r| r.0).collect();
            assert_eq!((v.last(), v.len()), (Some(&(n / 2)), n.min(9)));
            v.sort();
            v.dedup();
            assert_eq!(v.len(), n.min(9));
        }
    }
    #[test]
    fn the_chosen_one_stays_in_view() {
        // Seven of twenty: nothing moves until the edge is near.
        assert_eq!((keep(0, 0, 7, 20), keep(0, 5, 7, 20), keep(0, 6, 7, 20), keep(4, 5, 7, 20), keep(4, 4, 7, 20)), (0, 0, 1, 4, 3));
        assert_eq!((keep(0, 19, 7, 20), keep(13, 19, 7, 20), keep(9, 2, 7, 3), keep(3, 0, 7, 0)), (13, 13, 0, 0));
        for fit in 1..9 {
            for (from, at) in (0..20).flat_map(|f| (0..20).map(move |a| (f, a))) {
                let k = keep(from, at, fit, 20);
                assert!((k..k + fit).contains(&at) && k + fit <= 20, "{at} from {from}, {fit} fit: {k}");
            }
        }
    }
    #[test]
    fn finds_the_pictures_of_steam() {
        let files = [r"C:\S\10\header.jpg", r"C:\S\10\ab12\library_capsule.jpg", r"C:\S\10\library_hero_blur.jpg", r"C:\S\10\cd34\library_hero.jpg", r"C:\S\10\Logo.png"].map(String::from);
        let a = art(&files);
        assert_eq!((a.cover.as_str(), a.hero.as_str(), a.logo.as_str()), (r"C:\S\10\ab12\library_capsule.jpg", r"C:\S\10\cd34\library_hero.jpg", r"C:\S\10\Logo.png"));
        assert_eq!(art(&[]), Art::default());
    }
    fn game(id: &str, name: &str) -> Game {
        Game { id: id.into(), name: name.into(), ..Default::default() }
    }
    #[test]
    fn reads_what_epic_wrote() {
        let g = epic(r#"{"DisplayName":"Hollow","AppName":"abc","MainGameAppName":"abc","CatalogNamespace":"ns","CatalogItemId":"it","InstallLocation":"D:\\Epic/Hollow\\","LaunchExecutable":"Bin/Hollow.exe","AppCategories":["public","games"]}"#).unwrap();
        assert_eq!((g.id.as_str(), g.place.as_str(), g.icon.as_str()), ("epic:abc", r"D:\Epic\Hollow", r"D:\Epic\Hollow\Bin\Hollow.exe"));
        assert_eq!(g.open, "com.epicgames.launcher://apps/ns%3Ait%3Aabc?action=launch&silent=true");
        for no in [
            "{}",
            "x",
            r#"{"DisplayName":"Half","AppName":"a","bIsIncompleteInstall":true}"#,
            r#"{"DisplayName":"Extra","AppName":"a","MainGameAppName":"b"}"#,
            r#"{"DisplayName":"Engine","AppName":"a","AppCategories":["engines"]}"#,
        ] {
            assert_eq!(epic(no), None, "{no}");
        }
    }
    #[test]
    fn reads_riot_and_xbox() {
        assert_eq!(riot("Riot Game league_of_legends.live"), Some(("league_of_legends", "live")));
        assert_eq!((riot("Riot Game Riot_Client."), riot("Steam App 10")), (None, None));
        assert_eq!(riot_clients(r#"{"rc_live":"C:/Riot Games/Riot Client/RiotClientServices.exe"}"#), [r"C:\Riot Games\Riot Client\RiotClientServices.exe"]);
        assert_eq!(xbox("<Game>\n <Identity Name=\"Mojang.Dungeons\" Publisher=\"CN=x\" />"), Some("Mojang.Dungeons"));
        assert_eq!((xbox("<Game/>"), xbox("<Identity Name=")), (None, None));
    }
    #[test]
    fn a_game_owns_its_folder_and_nothing_else() {
        let mut g = Game { place: r"D:\Riot Games\League of Legends\".into(), open: r"C:\Riot\Client.exe".into(), args: "--launch-product=x".into(), ..Default::default() };
        assert!(g.owns(r"d:\riot games\league of legends\Game\League.exe"));
        assert!(!g.owns(r"D:\Riot Games\League of Legends PBE\League.exe") && !g.owns(r"C:\Riot\Client.exe") && !g.owns(""));
        for place in ["", r"C:\", r"C:\Program Files", "C:/Windows/"] {
            g.place = place.into();
            assert!(!g.owns(r"C:\Program Files\x.exe") && !g.owns(r"C:\Windows\explorer.exe"), "{place}");
        }
        g.args.clear();
        assert!(g.owns(r"C:\Riot\client.exe"));
        let g = Game { open: r"C:\Users\a\Desktop\Raft.lnk".into(), program: r"D:\Raft\Raft.exe".into(), ..Default::default() };
        assert!(g.owns(r"d:\raft\raft.exe") && !g.owns(r"D:\Raft\Other.exe"));
    }
    #[test]
    fn the_program_of_a_game() {
        assert_eq!(likely("UnityCrashHandler64.exe", 9), None);
        assert!(likely("Game.exe", 5) > likely("GameLauncher.exe", 50) && likely("readme.txt", 5).is_none());
    }
    #[test]
    fn favourites_then_what_was_played_last() {
        let all = [game("a", "Zelda"), game("b", "Órbita"), game("c", "Astro"), game("d", "Nioh"), game("h", "Hidden")];
        let mut cfg = Games { favourites: vec!["d".into()], hidden: vec!["h".into()], ..Default::default() };
        cfg.played.insert("a".into(), 5);
        let ids = |cfg: &Games, q: &str| {
            let (v, n) = shown(&all, cfg, q);
            (v.iter().map(|g| g.id.as_str()).collect::<String>(), n)
        };
        assert_eq!(ids(&cfg, ""), ("dacb".into(), 1));
        cfg.by_name = true;
        assert_eq!(ids(&cfg, " "), ("dcba".into(), 1));
        assert_eq!((ids(&cfg, "orb"), ids(&cfg, "hidden")), (("b".into(), 0), (String::new(), 0)));
    }
    #[test]
    fn arrows_in_two_grids() {
        // Two favourites, then five in rows of three: 01 / 234 / 56
        let go = |at, dx, dy| step(2, 7, 3, at, dx, dy);
        assert_eq!((go(0, 0, 1), go(1, 0, 1), go(4, 0, -1), go(4, 0, 1)), (2, 3, 1, 6));
        assert_eq!((go(0, 0, -1), go(6, 0, 1), go(0, -1, 0), go(1, 1, 0), go(6, 1, 0)), (0, 6, 0, 2, 6));
        assert_eq!((step(0, 0, 3, 4, 0, 1), step(0, 4, 3, 1, 0, 1), step(4, 4, 3, 2, 0, 1)), (0, 3, 3));
    }
}
