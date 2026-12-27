//! A one-shot export of the current user's Windows 11 Start menu.
use super::{dropped_pin, installed, item, steam, App, STEAM};
use smooth_core::start::StartPins;
use smooth_core::start_import::{layout, Entry};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::core::{GUID, HSTRING};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

fn export() -> Option<String> {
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
            if !ext.eq_ignore_ascii_case("lnk") {
                return None;
            }
            // Reuse drop handling so a shortcut with arguments retains the intended profile or game.
            let link = dropped_pin(path)?;
            if !link.program.is_empty() {
                if let Some(id) = known(&link.id) {
                    return Some(id);
                }
                if let Some(app) = apps.iter().find(|a| a.target.eq_ignore_ascii_case(&link.program)) {
                    return Some(app.id.clone());
                }
            }
            Some(link.file)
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
    layout(&json, unnamed, |entry| resolve(entry, apps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_steam_game_links_only() {
        assert_eq!(game_id("[InternetShortcut]\r\nURL=steam://rungameid/42\r\nIconIndex=0"), Some("steam://rungameid/42"));
        for url in ["URL=steam://rungameid/", "URL=steam://rungameid/42/extra", "URL=steam://uninstall/42", "URL=https://example.com"] {
            assert_eq!(game_id(url), None);
        }
    }
}
