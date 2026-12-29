//! A one-shot export of the current user's Windows 11 Start menu.
use super::{installed, item, prop, steam, App, STEAM};
use smooth_core::start::StartPins;
use smooth_core::start_import::{layout, Entry, GridItem};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, GUID, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::IShellItem2;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};

fn start_window() -> Option<HWND> {
    let mut previous = None;
    loop {
        let window = unsafe { FindWindowExW(None, previous, w!("Windows.UI.Core.CoreWindow"), None) }.ok()?;
        previous = Some(window);
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        if crate::util::process_path(pid).is_some_and(|path| crate::util::file_stem(&path).eq_ignore_ascii_case("StartMenuExperienceHost")) {
            return Some(window);
        }
    }
}

/// Windows exposes the pinned grid even when Start is off screen. Read its labels
/// in one batch without opening Start, invoking a tile, or taking keyboard focus.
fn pinned_grid() -> Option<Vec<GridItem>> {
    let window = start_window()?;
    unsafe {
        let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        ui.SetConnectionTimeout(1500).ok()?;
        ui.SetTransactionTimeout(2500).ok()?;
        let start = ui.ElementFromHandle(window).ok()?;
        let by_id = ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("PinnedList")).ok()?;
        let list = start.FindFirst(TreeScope_Descendants, &by_id).ok()?;
        let tile = ui.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from("GridViewItem")).ok()?;
        let cache = ui.CreateCacheRequest().ok()?;
        cache.AddProperty(UIA_AutomationIdPropertyId).ok()?;
        cache.AddProperty(UIA_NamePropertyId).ok()?;
        let tiles = list.FindAllBuildCache(TreeScope_Children, &tile, &cache).ok()?;
        (0..tiles.Length().ok()?)
            .map(|i| {
                let tile = tiles.GetElement(i).ok()?;
                Some(GridItem { automation_id: tile.CachedAutomationId().ok()?.to_string(), label: tile.CachedName().ok()?.to_string() })
            })
            .collect()
    }
}

pub(super) fn export() -> Option<String> {
    let shell = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let path = std::env::temp_dir().join(format!("smooth-start-{:?}.json", GUID::new().ok()?));
    // Keep the path out of the command text. Only this process reads the temporary export.
    let mut child = Command::new(shell)
        .creation_flags(CREATE_NO_WINDOW.0)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference='Stop'; Export-StartLayout -Path $env:SMOOTH_LAYOUT"])
        .env("SMOOTH_LAYOUT", &path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let end = Instant::now() + Duration::from_secs(20);
    let json = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success().then(|| std::fs::read_to_string(&path).ok()).flatten(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let _ = std::fs::remove_file(path);
    json
}

fn game_id(shortcut: &str) -> Option<&str> {
    let url = shortcut.lines().find_map(|s| s.strip_prefix("URL="))?.trim();
    let id = url.strip_prefix(STEAM)?;
    (!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit())).then_some(url)
}

fn resolve(entry: Entry<'_>, apps: &[App]) -> Option<String> {
    let known = |id: &str| apps.iter().find(|a| a.id.eq_ignore_ascii_case(id)).map(|a| a.id.clone());
    match entry {
        Entry::App(id) => known(id).or_else(|| {
            // Some system apps can be opened through AppsFolder but are absent from its list.
            if id.is_empty() || id.contains(['\\', '/', ':']) {
                return None;
            }
            item(id).ok().map(|_| id.to_owned())
        }),
        Entry::Link(raw) => {
            let mut buf = vec![0; 32_768];
            let len = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(raw), Some(&mut buf)) } as usize;
            if len < 2 || len > buf.len() {
                return None;
            }
            let path = String::from_utf16(&buf[..len - 1]).ok()?;
            if path.get(1..3) != Some(r":\") {
                return None;
            }
            let ext = Path::new(&path).extension()?;
            if ext.eq_ignore_ascii_case("url") {
                // Match Steam's InternetShortcut to the same icon and id as the game library.
                let shortcut = std::fs::read_to_string(&path).ok()?;
                let url = game_id(&shortcut)?;
                return Some(known(url).unwrap_or(path));
            }
            if !ext.eq_ignore_ascii_case("lnk") || !Path::new(&path).is_file() {
                return None;
            }
            // Keep the link itself when it starts a specific profile, document or game.
            if let Some(link) = item(&path).ok().and_then(|i| i.cast::<IShellItem2>().ok()) {
                let program = prop(&link, &PKEY_Link_TargetParsingPath);
                if prop(&link, &PKEY_Link_Arguments).is_empty() && program.to_ascii_lowercase().ends_with(".exe") && Path::new(&program).is_absolute() {
                    if let Some(id) = known(&prop(&link, &PKEY_AppUserModel_ID)) {
                        return Some(id);
                    }
                    if let Some(app) = apps.iter().find(|a| a.target.eq_ignore_ascii_case(&program)) {
                        return Some(app.id.clone());
                    }
                }
            }
            Some(path)
        }
    }
}

/// Called on a COM worker only after clicking Import in settings.
pub fn read(apps: &[App], unnamed: &str) -> Option<StartPins> {
    let json = export()?;
    let fallback;
    let apps = if apps.is_empty() {
        fallback = installed().into_iter().chain(steam()).collect::<Vec<_>>();
        &fallback
    } else {
        apps
    };
    let grid = pinned_grid().unwrap_or_default();
    layout(&json, &grid, unnamed, |entry| resolve(entry, apps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires Windows 11 with folders pinned in Start"]
    fn windows_folders() {
        use smooth_core::start::Pin;
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        let grid = pinned_grid().expect("Windows Start is not available");
        let expected = grid.iter().filter(|t| t.automation_id.is_empty()).count();
        eprintln!("Windows grid: {} tiles, {expected} folders", grid.len());
        assert!(expected > 0);
        let json = export().unwrap();
        let apps: Vec<_> = installed().into_iter().chain(steam()).collect();
        let flat = layout(&json, &[], "Folder", |entry| resolve(entry, &apps)).unwrap();
        let result = layout(&json, &grid, "Folder", |entry| resolve(entry, &apps)).unwrap();
        let mut order = vec![];
        let mut folders = 0;
        for (index, pin) in result.0.iter().enumerate() {
            match pin {
                Pin::App(id) => order.push(Pin::App(id.clone())),
                Pin::Folder(f) => {
                    folders += 1;
                    assert!(grid[index].label.starts_with(&f.name));
                    order.extend(f.apps.iter().cloned().map(Pin::App));
                }
            }
        }
        eprintln!("Imported {} pins in {} tiles including {folders} folders", order.len(), result.0.len());
        assert_eq!(folders, expected);
        assert_eq!(result.0.len(), grid.len());
        assert!(order == flat.0, "import changed the shortcut order");
        unsafe { CoUninitialize() };
    }

    #[test]
    fn recognises_steam_game_links_only() {
        assert_eq!(game_id("[InternetShortcut]\r\nURL=steam://rungameid/42\r\nIconIndex=0"), Some("steam://rungameid/42"));
        for url in ["URL=steam://rungameid/", "URL=steam://rungameid/42/extra", "URL=steam://uninstall/42", "URL=https://example.com"] {
            assert_eq!(game_id(url), None);
        }
    }
}
