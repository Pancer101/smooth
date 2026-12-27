//! Which games are installed, whatever shop they are from.
use crate::apps::{self, App, LISTS};
use crate::util::{reg_keys, reg_text};
use smooth_core::games::{self, plain, Art, Game, Shop};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

/// Where 32-bit programs, as most launchers are, keep their settings, and where the others do.
const ROOTS: [&str; 2] = [r"SOFTWARE\WOW6432Node", "SOFTWARE"];

fn file(p: &str) -> bool {
    !p.is_empty() && Path::new(p).is_file()
}
fn folder(p: &str) -> bool {
    !p.is_empty() && Path::new(p).is_dir()
}
fn tidy(p: String) -> String {
    p.trim().trim_matches('"').replace('/', "\\").trim_end_matches('\\').to_string()
}
fn files(dir: PathBuf) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path())
}

/// An entry in the list of installed programs.
struct Listed {
    key: String,
    name: String,
    place: String,
    icon: String,
    maker: String,
}
fn listed() -> Vec<Listed> {
    let mut out = vec![];
    for (root, list) in LISTS {
        for key in reg_keys(root, list) {
            let at = format!("{list}\\{key}");
            let text = |v| reg_text(root, &at, v).unwrap_or_default();
            let maker = text("Publisher");
            if !["Steam App ", "Uplay Install ", "Riot Game "].iter().any(|p| key.starts_with(p)) && !maker.contains("Blizzard") {
                continue;
            }
            // `game.exe,0` means the first icon in it.
            let icon = text("DisplayIcon");
            let icon = tidy(icon.rsplit_once(',').filter(|i| i.1.trim().parse::<i32>().is_ok()).map_or(icon.clone(), |i| i.0.into()));
            out.push(Listed { name: text("DisplayName"), place: tidy(text("InstallLocation")), icon: if file(&icon) { icon } else { String::new() }, maker, key });
        }
    }
    out
}

/// The largest program in a folder that is not an installer or the like.
fn program(place: &str) -> Option<String> {
    fn look(dir: &Path, deep: u8, best: &mut Option<((bool, u64), PathBuf)>) {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = f.file_type() else { continue };
            if kind.is_dir() {
                if deep > 0 {
                    look(&f.path(), deep - 1, best);
                }
            } else if let Some(l) = f.metadata().ok().and_then(|m| games::likely(&f.file_name().to_string_lossy(), m.len())) {
                if best.as_ref().is_none_or(|b| l > b.0) {
                    *best = Some((l, f.path()));
                }
            }
        }
    }
    let mut best = None;
    look(Path::new(place), 2, &mut best);
    best.map(|b| b.1.to_string_lossy().into_owned())
}
/// A game that is started by its program.
fn direct(name: String, place: String, icon: String, shop: Shop) -> Option<Game> {
    let exe = program(&place)?;
    Some(Game { id: exe.clone(), name, icon: if icon.is_empty() { exe.clone() } else { icon }, open: exe, place, shop, ..Default::default() })
}

/// What Steam shows in its library, which it keeps next to the program.
fn steam_art(cache: &Path, id: &str) -> Art {
    let (dirs, mut all): (Vec<_>, Vec<_>) = files(cache.join(id)).partition(|f| f.is_dir());
    all.extend(dirs.into_iter().flat_map(files));
    games::art(&all.iter().map(|f| f.to_string_lossy().replace('/', "\\")).collect::<Vec<_>>())
}
fn steam(list: &[Listed]) -> Vec<Game> {
    let cache = apps::steam_root().unwrap_or_default().join(r"appcache\librarycache");
    let tool = |n: &str| n.starts_with("Proton ") || n.starts_with("Steam Linux Runtime");
    let one = |a: App| {
        let n = a.id.rsplit('/').next().unwrap_or_default();
        // Sharper than what Steam keeps in its cache.
        let icon = list.iter().find(|l| l.key.strip_prefix("Steam App ") == Some(n)).map(|l| l.icon.clone()).unwrap_or_default();
        Game { open: a.id.clone(), art: steam_art(&cache, n), id: a.id, name: a.name, place: a.place, icon, shop: Shop::Steam, ..Default::default() }
    };
    apps::steam().into_iter().filter(|a| !tool(&a.name)).map(one).collect()
}
fn epic(data: &Path) -> Vec<Game> {
    let mut dirs = vec![data.join(r"Epic\EpicGamesLauncher\Data\Manifests")];
    dirs.extend(ROOTS.iter().filter_map(|r| reg_text(HKEY_LOCAL_MACHINE, &format!(r"{r}\Epic Games\EpicGamesLauncher"), "AppDataPath")).map(|p| Path::new(&tidy(p)).join("Manifests")));
    dirs.dedup();
    let items = dirs.into_iter().flat_map(files).filter(|f| f.extension().is_some_and(|e| e == "item"));
    let mut out: Vec<Game> = items.filter_map(|f| games::epic(&std::fs::read_to_string(f).ok()?)).filter(|g| folder(&g.place)).collect();
    for g in out.iter_mut().filter(|g| !file(&g.icon)) {
        g.icon = program(&g.place).unwrap_or_default();
    }
    out
}
fn ubisoft(list: &[Listed]) -> Vec<Game> {
    let mut out = vec![];
    for r in ROOTS {
        let at = format!(r"{r}\Ubisoft\Launcher\Installs");
        for id in reg_keys(HKEY_LOCAL_MACHINE, &at) {
            let place = tidy(reg_text(HKEY_LOCAL_MACHINE, &format!("{at}\\{id}"), "InstallDir").unwrap_or_default());
            if !folder(&place) {
                continue;
            }
            let known = list.iter().find(|l| l.key.strip_prefix("Uplay Install ") == Some(id.as_str()));
            let name = known.map(|l| l.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| place.rsplit('\\').next().unwrap_or_default().into());
            let icon = known.map(|l| l.icon.clone()).filter(|i| !i.is_empty()).or_else(|| program(&place)).unwrap_or_default();
            out.push(Game { id: format!("ubisoft:{id}"), name, open: format!("uplay://launch/{id}/0"), place, icon, shop: Shop::Ubisoft, ..Default::default() });
        }
    }
    out
}
fn gog() -> Vec<Game> {
    let mut out = vec![];
    for r in ROOTS {
        let at = format!(r"{r}\GOG.com\Games");
        for id in reg_keys(HKEY_LOCAL_MACHINE, &at) {
            let text = |v| reg_text(HKEY_LOCAL_MACHINE, &format!("{at}\\{id}"), v).unwrap_or_default();
            let (name, place, exe) = (text("gameName"), tidy(text("path")), tidy(text("exe")));
            // What depends on another game is an addition to it.
            if name.is_empty() || !text("dependsOn").is_empty() || !folder(&place) {
                continue;
            }
            let here = file(&exe);
            let icon = if here { exe.clone() } else { program(&place).unwrap_or_default() };
            let (open, args) = if here { (exe, text("launchParam")) } else { (format!("goggalaxy://openGameView/{id}"), String::new()) };
            out.push(Game { id: format!("gog:{id}"), name, open, args, place, icon, shop: Shop::Gog, ..Default::default() });
        }
    }
    out
}
fn riot(list: &[Listed], data: &Path) -> Vec<Game> {
    let installs = std::fs::read_to_string(data.join(r"Riot Games\RiotClientInstalls.json")).unwrap_or_default();
    let Some(client) = games::riot_clients(&installs).into_iter().find(|c| file(c)) else { return vec![] };
    let one = |l: &Listed| {
        let (product, line) = games::riot(&l.key)?;
        (!l.name.is_empty() && folder(&l.place)).then(|| Game {
            id: format!("riot:{product}.{line}"),
            name: l.name.clone(),
            open: client.clone(),
            args: format!("--launch-product={product} --launch-patchline={line}"),
            icon: if l.icon.is_empty() { program(&l.place).unwrap_or_default() } else { l.icon.clone() },
            place: l.place.clone(),
            shop: Shop::Riot,
            ..Default::default()
        })
    };
    list.iter().filter_map(one).collect()
}
fn ea() -> Vec<Game> {
    let own = ["ea core", "ea desktop", "ea app", "origin", "eadm", "ea link", "ea background service"];
    let mut out = vec![];
    for at in ROOTS.iter().flat_map(|r| [format!(r"{r}\EA Games"), format!(r"{r}\Electronic Arts")]) {
        for key in reg_keys(HKEY_LOCAL_MACHINE, &at).into_iter().filter(|k| !own.contains(&k.to_lowercase().as_str())) {
            let text = |v| reg_text(HKEY_LOCAL_MACHINE, &format!("{at}\\{key}"), v).filter(|t| !t.is_empty());
            let place = tidy(text("Install Dir").or_else(|| text("InstallDir")).unwrap_or_default());
            if folder(&place) {
                out.extend(direct(text("DisplayName").unwrap_or(key.clone()), place, String::new(), Shop::Ea));
            }
        }
    }
    out
}
fn battle_net(list: &[Listed]) -> Vec<Game> {
    let games = list.iter().filter(|l| l.maker.contains("Blizzard") && !l.name.is_empty() && !l.name.contains("Battle.net") && folder(&l.place));
    games.filter_map(|l| direct(l.name.clone(), l.place.clone(), l.icon.clone(), Shop::BattleNet)).collect()
}
/// Those of the Xbox app are packages, so Windows lists them; their folders tell which ones are games.
fn xbox(apps: &[App]) -> Vec<Game> {
    let mut out = vec![];
    // Asking a drive of the network, or one without a disk in it, may take long.
    for d in crate::stats::fixed() {
        for place in files(format!(r"{d}:\XboxGames").into()) {
            let config = [r"Content\MicrosoftGame.config", "MicrosoftGame.config"].iter().find_map(|c| std::fs::read_to_string(place.join(c)).ok()).unwrap_or_default();
            let Some(name) = games::xbox(&config) else { continue };
            if let Some(a) = apps.iter().find(|a| a.id.strip_prefix(name).is_some_and(|r| r.starts_with('_'))) {
                out.push(Game { id: a.id.clone(), name: a.name.clone(), open: a.id.clone(), place: place.to_string_lossy().into_owned(), shop: Shop::Xbox, ..Default::default() });
            }
        }
    }
    out
}
/// An app or a file the user has put there. One that is gone for now is only left out.
fn added(id: &str, apps: &[App]) -> Option<Game> {
    let a = apps.iter().find(|a| a.id == id);
    if a.is_none() && !(id.contains(":\\") && file(id)) {
        return None;
    }
    let name = a.map_or_else(|| crate::util::file_stem(id), |a| a.name.clone());
    let program = Some(id).filter(|i| i.to_lowercase().ends_with(".lnk")).and_then(apps::link_program).unwrap_or_default();
    Some(Game { id: id.into(), name, open: id.into(), program, ..Default::default() })
}

/// Every game there is. `own`: what the user added, as app ids and paths.
pub fn all(apps: &[App], own: &[String]) -> Vec<Game> {
    let list = listed();
    let data = PathBuf::from(std::env::var_os("ProgramData").unwrap_or(r"C:\ProgramData".into()));
    let mut out: Vec<Game> = own.iter().filter_map(|id| added(id, apps)).collect();
    let (mut ids, mut places) = (out.iter().map(|g| g.id.clone()).collect::<HashSet<_>>(), HashSet::new());
    for g in [steam(&list), epic(&data), riot(&list, &data), ubisoft(&list), gog(), ea(), battle_net(&list), xbox(apps)].into_iter().flatten() {
        // A game sold in two shops registers itself with both.
        if ids.insert(g.id.clone()) && (g.place.is_empty() || places.insert(plain(&g.place))) {
            out.push(g);
        }
    }
    out
}

pub fn launch(g: &Game) -> bool {
    if g.open.contains("://") {
        crate::util::open(&g.open)
    } else if !g.args.is_empty() {
        crate::util::run(&g.open, &g.args, false)
    } else {
        apps::launch(&g.open, false)
    }
}
