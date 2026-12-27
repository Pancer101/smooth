//! The pinned grid in Start. Folder ids survive a rename, a swap and changes to shortcuts.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StartPins(pub Vec<Pin>);

/// An app is still a string, so old lists of ids work as they are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Pin {
    App(String),
    Folder(Folder),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: u32,
    pub name: String,
    pub apps: Vec<String>,
}

/// A drag refers to an item, never to its position in a list that may change under the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tile {
    App(String),
    Folder(u32),
}

impl Pin {
    fn matches(&self, tile: &Tile) -> bool {
        match (self, tile) {
            (Pin::App(a), Tile::App(b)) => a == b,
            (Pin::Folder(f), Tile::Folder(id)) => f.id == *id,
            _ => false,
        }
    }
}

impl StartPins {
    pub fn from_bar(ids: &[String]) -> Self {
        Self(ids.iter().cloned().map(Pin::App).collect())
    }

    pub fn folder(&self, id: u32) -> Option<&Folder> {
        self.0.iter().find_map(|p| match p {
            Pin::Folder(f) if f.id == id => Some(f),
            _ => None,
        })
    }

    fn folder_mut(&mut self, id: u32) -> Option<&mut Folder> {
        self.0.iter_mut().find_map(|p| match p {
            Pin::Folder(f) if f.id == id => Some(f),
            _ => None,
        })
    }

    pub fn contains(&self, id: &str) -> bool {
        self.0.iter().any(|p| match p {
            Pin::App(a) => a == id,
            Pin::Folder(f) => f.apps.iter().any(|a| a == id),
        })
    }

    pub fn set_pin(&mut self, id: &str, on: bool) {
        if on {
            if !self.contains(id) {
                self.0.push(Pin::App(id.into()));
            }
        } else {
            self.0.retain_mut(|p| match p {
                Pin::App(a) => a != id,
                Pin::Folder(f) => {
                    f.apps.retain(|a| a != id);
                    true
                }
            });
        }
    }

    pub fn new_folder(&mut self, name: &str) -> u32 {
        let id = (1..).find(|&id| self.folder(id).is_none()).unwrap();
        self.0.insert(0, Pin::Folder(Folder { id, name: name.into(), apps: vec![] }));
        id
    }

    pub fn rename(&mut self, id: u32, name: &str) {
        if let Some(f) = self.folder_mut(id).filter(|_| !name.trim().is_empty()) {
            f.name = name.trim().into();
        }
    }

    pub fn ungroup(&mut self, id: u32) {
        let Some(i) = self.0.iter().position(|p| p.matches(&Tile::Folder(id))) else { return };
        if let Pin::Folder(f) = self.0.remove(i) {
            self.0.splice(i..i, f.apps.into_iter().map(Pin::App));
        }
    }

    pub fn move_out(&mut self, folder: u32, app: &str) -> bool {
        let Some(i) = self.0.iter().position(|p| p.matches(&Tile::Folder(folder))) else { return false };
        let Pin::Folder(f) = &mut self.0[i] else { return false };
        let Some(j) = f.apps.iter().position(|a| a == app) else { return false };
        let id = f.apps.remove(j);
        self.0.insert(i + 1, Pin::App(id));
        true
    }

    /// Apps dropped on folders go inside. All other pairs exchange places, including two folders.
    pub fn drop_on(&mut self, open: Option<u32>, from: &Tile, to: &Tile) -> bool {
        if from == to {
            return false;
        }
        if let Some(id) = open {
            let (Some(f), Tile::App(a), Tile::App(b)) = (self.folder_mut(id), from, to) else { return false };
            let index = |id| f.apps.iter().position(|p| p == id);
            let (Some(i), Some(j)) = (index(a), index(b)) else { return false };
            f.apps.swap(i, j);
        } else {
            let index = |tile| self.0.iter().position(|p| p.matches(tile));
            let (Some(i), Some(j)) = (index(from), index(to)) else { return false };
            if let (Tile::App(a), Pin::Folder(f)) = (from, &mut self.0[j]) {
                f.apps.push(a.clone());
                self.0.remove(i);
            } else {
                self.0.swap(i, j);
            }
        }
        true
    }

    pub fn mend(&mut self, mut resolve: impl FnMut(&str) -> String) {
        for p in &mut self.0 {
            match p {
                Pin::App(a) => *a = resolve(a),
                Pin::Folder(f) => {
                    for a in &mut f.apps {
                        *a = resolve(a);
                    }
                }
            }
        }
        self.repair();
    }

    /// A shortcut and a program can turn out to refer to the same app.
    pub fn repair(&mut self) {
        let mut apps = HashSet::new();
        let mut folders = HashSet::new();
        self.0.retain_mut(|p| match p {
            Pin::App(a) => apps.insert(a.clone()),
            Pin::Folder(f) => {
                if !folders.insert(f.id) {
                    f.id = (1..).find(|id| folders.insert(*id)).unwrap();
                }
                f.apps.retain(|a| apps.insert(a.clone()));
                true
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn app(s: &str) -> Tile {
        Tile::App(s.into())
    }

    fn pins() -> StartPins {
        StartPins::from_bar(&["a".into(), "b".into(), "c".into()])
    }

    #[test]
    fn swaps_only_the_requested_pair_and_ignores_stale_drops() {
        let mut p = pins();
        assert!(p.drop_on(None, &app("a"), &app("c")));
        assert!(!p.drop_on(None, &app("a"), &app("a")));
        assert!(!p.drop_on(None, &app("b"), &app("missing")));
        assert!(!p.drop_on(Some(11), &app("c"), &app("b")));
        assert_eq!(p, StartPins::from_bar(&["c".into(), "b".into(), "a".into()]));
    }

    #[test]
    fn folders_move_and_release_apps_in_order() {
        let mut p = pins();
        let id = p.new_folder("Tools");
        let f = Tile::Folder(id);
        assert!(p.drop_on(None, &f, &app("a")));
        assert!(p.drop_on(None, &app("a"), &f));
        assert!(p.drop_on(None, &app("c"), &f));
        assert!(!p.drop_on(None, &app("c"), &app("b")));
        assert!(p.drop_on(Some(id), &app("a"), &app("c")));
        assert_eq!(p.folder(id).unwrap().apps, ["c", "a"]);
        assert!(p.move_out(id, "a"));
        assert!(!p.move_out(id, "a"));
        p.ungroup(id);
        assert_eq!(p, StartPins::from_bar(&["c".into(), "a".into(), "b".into()]));
    }

    #[test]
    fn pins_are_unique_across_folders_and_can_be_removed_from_search() {
        let mut p = pins();
        let id = p.new_folder("Work");
        p.drop_on(None, &app("a"), &Tile::Folder(id));
        assert!(p.contains("a"));
        p.set_pin("a", true);
        p.mend(|s| if s == "b" { "a".into() } else { s.into() });
        assert_eq!(p.0.len(), 2);
        p.set_pin("a", false);
        assert!(!p.contains("a"));
        assert!(p.folder(id).unwrap().apps.is_empty());
        p.ungroup(id);
        assert_eq!(p.0, [Pin::App("c".into())]);
    }

    #[test]
    fn empty_folders_and_an_explicitly_empty_grid_survive_a_restart() {
        let mut cfg = Config::default();
        let mut p = StartPins::default();
        let id = p.new_folder("Games");
        cfg.bar.start_pins = Some(p);
        assert_eq!(Config::parse(&toml::to_string_pretty(&cfg).unwrap()), cfg);
        cfg.bar.start_pins.as_mut().unwrap().ungroup(id);
        assert_eq!(Config::parse(&toml::to_string_pretty(&cfg).unwrap()).bar.start_pins, Some(StartPins::default()));
    }

    #[test]
    fn old_lists_and_folders_round_trip_in_toml() {
        let mut cfg = Config::parse(
            r#"[bar]
start_pins = ["a", "b", "c"]"#,
        );
        assert_eq!(cfg.bar.start_pins, Some(pins()));
        let p = cfg.bar.start_pins.as_mut().unwrap();
        let id = p.new_folder("Work");
        p.rename(id, "  Работа  ");
        p.rename(id, " ");
        assert_eq!(p.folder(id).unwrap().name, "Работа");
        p.drop_on(None, &app("b"), &Tile::Folder(id));
        let other = p.new_folder("Работа");
        assert!(p.drop_on(None, &Tile::Folder(other), &Tile::Folder(id)));
        assert_eq!(Config::parse(&toml::to_string_pretty(&cfg).unwrap()), cfg);
        let p = cfg.bar.start_pins.as_mut().unwrap();
        p.drop_on(None, &Tile::Folder(id), &app("c"));
        p.drop_on(None, &Tile::Folder(other), &app("a"));
        assert_eq!(Config::parse(&toml::to_string_pretty(&cfg).unwrap()), cfg);
    }
}
