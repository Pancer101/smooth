//! Convert a single Windows Start layout into the same editable pins as a manual arrangement.
use crate::start::{Folder, Pin, StartPins};
use serde_json::Value;
use std::collections::HashSet;

pub enum Entry<'a> {
    App(&'a str),
    Link(&'a str),
}

/// One top-level item in the Windows Start accessibility tree, in display order.
#[derive(Debug, PartialEq)]
pub struct GridItem {
    pub automation_id: String,
    pub label: String,
}

#[derive(Clone, Copy)]
pub enum Mode {
    Add,
    Replace,
}

fn ids(pins: &StartPins) -> impl Iterator<Item = &String> {
    pins.0.iter().flat_map(|pin| match pin {
        Pin::App(id) => std::slice::from_ref(id),
        Pin::Folder(f) => f.apps.as_slice(),
    })
}

pub fn count(pins: &StartPins) -> usize {
    ids(pins).count()
}

/// Keep existing positions, even for an app that is in a different folder in Windows.
pub fn apply(mut current: StartPins, incoming: StartPins, mode: Mode) -> StartPins {
    if matches!(mode, Mode::Replace) {
        return incoming;
    }
    let mut known: HashSet<_> = ids(&current).map(|id| id.to_lowercase()).collect();
    let existing_len = current.0.len();
    let mut matched = HashSet::new();
    for pin in incoming.0 {
        match pin {
            Pin::App(id) if known.insert(id.to_lowercase()) => current.0.push(Pin::App(id)),
            Pin::App(_) => {}
            Pin::Folder(mut folder) => {
                folder.apps.retain(|id| known.insert(id.to_lowercase()));
                if folder.apps.is_empty() {
                    continue;
                }
                // Two Windows folders may share a title. Match each original folder at most once.
                if let Some(Pin::Folder(existing)) = current.0[..existing_len].iter_mut().find(|p| matches!(p, Pin::Folder(f) if f.name == folder.name && !matched.contains(&f.id))) {
                    matched.insert(existing.id);
                    existing.apps.extend(folder.apps);
                } else {
                    current.0.push(Pin::Folder(folder));
                }
            }
        }
    }
    current.repair();
    current
}

fn app_id(id: &str) -> &str {
    id.strip_prefix("W~").or_else(|| id.strip_prefix("P~")).or_else(|| id.strip_prefix("U~")).unwrap_or(id).trim()
}

fn entry(pin: &Value) -> Option<Entry<'_>> {
    let text = |key: &str| pin.get(key)?.as_str().map(str::trim).filter(|s| !s.is_empty() && !s.contains('\0'));
    if let Some(link) = text("desktopAppLink") {
        return Some(Entry::Link(link));
    }
    let id = text("packagedAppId").or_else(|| text("desktopAppId")).or_else(|| text("id"))?;
    Some(Entry::App(app_id(id)))
}

// Windows announces "Work, folder with 5 items" and uses words for a single item.
// Keep commas and digits in the title. Only the final description contains the count.
fn folder_label(label: &str) -> Option<(&str, usize)> {
    let (name, description) = label.rsplit_once([',', '，', '、', '،'])?;
    let description = description.trim();
    if !description.chars().any(char::is_alphabetic) {
        return None;
    }
    let mut numbers = description.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
    let size = numbers.next().map_or(Some(1), |s| s.parse().ok())?;
    (size > 0 && numbers.next().is_none()).then_some((name.trim(), size))
}

/// Export-StartLayout lists folder contents inline. Split the raw slots *before*
/// resolving shortcuts: even a missing link or duplicate occupies a Windows slot.
/// A partial or stale accessibility tree must never move apps into the wrong folder.
fn grouped(mut rows: &[Value], grid: &[GridItem]) -> Option<Vec<Value>> {
    if grid.is_empty() || rows.iter().any(|r| r.get("items").is_some()) {
        return None;
    }
    let mut result = Vec::with_capacity(grid.len());
    for tile in grid {
        if tile.automation_id.is_empty() {
            let (name, size) = folder_label(&tile.label)?;
            let (items, tail) = rows.split_at_checked(size)?;
            result.push(serde_json::json!({ "name": name, "items": items }));
            rows = tail;
        } else {
            let (row, tail) = rows.split_first()?;
            let id = tile.automation_id.strip_prefix("tile-")?;
            if let Some(Entry::App(expected)) = entry(row) {
                if !expected.eq_ignore_ascii_case(app_id(id)) {
                    return None;
                }
            }
            result.push(row.clone());
            rows = tail;
        }
    }
    rows.is_empty().then_some(result)
}

/// Empty or unrecognised layouts must leave the current pins alone.
pub fn layout(json: &str, grid: &[GridItem], unnamed: &str, mut resolve: impl FnMut(Entry<'_>) -> Option<String>) -> Option<StartPins> {
    let root: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()?;
    let rows = root.get("pinnedList")?.as_array()?;
    let groups = grouped(rows, grid);
    let mut pins = StartPins::default();
    let mut seen = HashSet::new();
    let mut app = |pin: &Value| resolve(entry(pin)?).filter(|id| !id.is_empty() && seen.insert(id.to_lowercase()));
    let mut next = 1;
    for pin in groups.as_deref().unwrap_or(rows) {
        if let Some(items) = pin.get("items").and_then(Value::as_array) {
            let apps: Vec<_> = items.iter().filter_map(&mut app).collect();
            if !apps.is_empty() {
                let name = pin.get("name").and_then(Value::as_str).unwrap_or_default().trim();
                let name = if name.is_empty() { pins.folder_name(unnamed) } else { name.to_owned() };
                pins.0.push(Pin::Folder(Folder { id: next, name, apps }));
                next += 1;
            }
        } else if let Some(id) = app(pin) {
            pins.0.push(Pin::App(id));
        }
    }
    (!pins.0.is_empty()).then_some(pins)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(entry: Entry<'_>) -> Option<String> {
        match entry {
            Entry::App(id) => Some(id.to_owned()),
            Entry::Link(r"%APPDATA%\Editor.lnk") => Some("Editor".into()),
            Entry::Link(_) => None,
        }
    }

    fn tile(id: &str, label: &str) -> GridItem {
        GridItem { automation_id: id.into(), label: label.into() }
    }

    #[test]
    fn folder_boundaries_use_raw_slots_including_missing_links_and_duplicates() {
        let json = r#"{"pinnedList":[{"desktopAppId":"Z"},{"desktopAppLink":""},{"desktopAppId":"Z"},{"desktopAppId":"A"},
            {"packagedAppId":"One!App"},{"desktopAppId":"B"},{"desktopAppId":"D"},{"desktopAppId":"C"}]}"#;
        let grid = [tile("", "Работа, 2026, папка с элементами: 4"), tile("tile-P~One!App", "One"), tile("", "Игры, папка с одним элементом"), tile("", "Tools, folder with 2 items")];
        let pins = layout(json, &grid, "Folder", resolve).unwrap();
        assert_eq!(pins.0.len(), 4);
        assert_eq!(pins.folder(1).unwrap().name, "Работа, 2026");
        assert_eq!(pins.folder(1).unwrap().apps, ["Z", "A"]);
        assert_eq!(pins.0[1], Pin::App("One!App".into()));
        assert_eq!(pins.folder(2).unwrap().name, "Игры");
        assert_eq!(pins.folder(2).unwrap().apps, ["B"]);
        assert_eq!(pins.folder(3).unwrap().apps, ["D", "C"]);
        assert_eq!(count(&pins), 6);
    }

    #[test]
    fn incomplete_or_stale_grid_falls_back_to_the_export() {
        let json = r#"{"pinnedList":[{"desktopAppId":"X"},{"desktopAppId":"Y"},{"desktopAppId":"Z"}]}"#;
        for grid in [
            vec![tile("", "Tools, folder with 2 items")],
            vec![tile("", "Tools, folder with 4 items")],
            vec![tile("", "Tools, folder with 2 items"), tile("tile-W~Other", "Other")],
            vec![tile("", "This is not a folder label"), tile("", "Tools, folder with 2 items")],
        ] {
            assert_eq!(layout(json, &grid, "Folder", resolve).unwrap(), StartPins::from_bar(&["X".into(), "Y".into(), "Z".into()]));
        }
    }

    #[test]
    fn equally_named_folders_stay_separate_in_both_modes() {
        let json = r#"{"pinnedList":[{"desktopAppId":"X"},{"desktopAppId":"Y"}]}"#;
        let grid = [tile("", "Work, folder with one item"), tile("", "Work, folder with one item")];
        let pins = layout(json, &grid, "Folder", resolve).unwrap();
        let added = apply(StartPins::default(), pins.clone(), Mode::Add);
        assert_eq!(added, pins);
        assert_eq!(pins.folder(1).unwrap().apps, ["X"]);
        assert_eq!(pins.folder(2).unwrap().apps, ["Y"]);
    }

    #[test]
    fn add_respects_existing_folders_and_replace_uses_windows_order() {
        let current = layout(r#"{"pinnedList":[{"name":"Tools","items":[{"id":"A"}]},{"id":"B"}]}"#, &[], "Folder", resolve).unwrap();
        let incoming = layout(r#"{"pinnedList":[{"name":"Games","items":[{"id":"B"},{"id":"C"}]},{"id":"a"},{"name":"Tools","items":[{"id":"D"}]}]}"#, &[], "Folder", resolve).unwrap();
        assert_eq!(apply(current.clone(), incoming.clone(), Mode::Replace), incoming);
        let added = apply(current, incoming.clone(), Mode::Add);
        assert_eq!(added.folder(1).unwrap().apps, ["A", "D"]);
        assert_eq!(added.0[1], Pin::App("B".into()));
        assert_eq!(added.folder(2).unwrap().apps, ["C"]);
        assert_eq!(count(&added), 4);
        assert_eq!(apply(added.clone(), incoming, Mode::Add), added);
    }

    #[test]
    fn keeps_export_order_and_deduplicates_after_resolving_links() {
        let json = r#"{"pinnedList":[
            {"desktopAppLink":"%APPDATA%\\Editor.lnk"}, {"packagedAppId":"One!App"},
            {"desktopAppLink":"missing.lnk"}, {"desktopAppId":"editor"}, {"secondaryTile":{}},
            {"desktopAppId":"Microsoft.Windows.Explorer"}
        ]}"#;
        let pins = layout(&format!("\u{feff}{json}"), &[], "Folder", resolve).unwrap();
        assert_eq!(pins, StartPins::from_bar(&["Editor".into(), "One!App".into(), "Microsoft.Windows.Explorer".into()]));
    }

    #[test]
    fn keeps_named_and_unnamed_groups_when_supplied() {
        let json = r#"{"pinnedList":[
            {"name":" Работа ", "items":[{"id":"W~Editor"},{"id":"P~One!App"}]},
            {"items":[{"desktopAppId":"EDITOR"}]}, {"id":"Browser"},
            {"items":[{"desktopAppId":"Tools"}]}
        ]}"#;
        let pins = layout(json, &[], "Папка", resolve).unwrap();
        assert_eq!(pins.folder(1).unwrap().name, "Работа");
        assert_eq!(pins.folder(1).unwrap().apps, ["Editor", "One!App"]);
        assert_eq!(pins.0[1], Pin::App("Browser".into()));
        assert_eq!(pins.folder(2).unwrap().name, "Папка");
        assert_eq!(pins.0.len(), 3);
    }

    #[test]
    fn no_replacement_if_nothing_can_be_imported() {
        for json in ["", "{}", r#"{"pinnedList":[]}"#, r#"{"pinnedList":[null,{"items":[]},{"id":" "},{"desktopAppLink":"gone.lnk"}]}"#] {
            assert_eq!(layout(json, &[], "Folder", resolve), None);
        }
    }
}
