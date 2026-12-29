//! A shortcut the user chose: how it is written down, and who else might want it.
use std::fmt;

/// Keys held together with one that is not a modifier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chord {
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The number Windows has for the key.
    pub key: u8,
}

const NAMED: [(u8, &str); 17] = [
    (0x08, "Backspace"),
    (0x09, "Tab"),
    (0x0D, "Enter"),
    (0x13, "Pause"),
    (0x1B, "Esc"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x2C, "Print"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
];

impl Chord {
    fn mods(&self) -> u8 {
        self.win as u8 | (self.ctrl as u8) << 1 | (self.alt as u8) << 2 | (self.shift as u8) << 3
    }
    /// All of it in one number, which is 0 for none.
    pub fn pack(c: Option<Chord>) -> u32 {
        c.map_or(0, |c| (c.mods() as u32) << 8 | c.key as u32)
    }
    pub fn unpack(n: u32) -> Option<Chord> {
        let m = (n >> 8) as u8;
        (n != 0).then_some(Chord { win: m & 1 > 0, ctrl: m & 2 > 0, alt: m & 4 > 0, shift: m & 8 > 0, key: n as u8 })
    }
    /// `Win+Shift+G`. What a key without a name is called depends on the keyboard, so its number is written down.
    pub fn parse(text: &str) -> Option<Chord> {
        let mut c = Chord::default();
        let mut parts = text.split('+').map(str::trim).peekable();
        while let Some(p) = parts.next() {
            let is = |n: &str| p.eq_ignore_ascii_case(n);
            if parts.peek().is_some() {
                let m = [("Win", &mut c.win), ("Ctrl", &mut c.ctrl), ("Alt", &mut c.alt), ("Shift", &mut c.shift)].into_iter().find(|m| is(m.0))?;
                *m.1 = true;
                continue;
            }
            let number = |from: &str| p.get(..from.len()).filter(|s| s.eq_ignore_ascii_case(from)).and_then(|_| p[from.len()..].parse::<u8>().ok());
            c.key = match (NAMED.iter().find(|n| is(n.1)), p.as_bytes()) {
                (Some(n), _) => n.0,
                (_, [b]) if b.is_ascii_alphanumeric() => b.to_ascii_uppercase(),
                _ => match (number("F"), number("Num"), number("Key")) {
                    (Some(n @ 1..=24), ..) => 0x6F + n,
                    (_, Some(n @ 0..=9), _) => 0x60 + n,
                    (.., Some(n)) => n,
                    _ => return None,
                },
            };
        }
        c.works().then_some(c)
    }
    /// With the word for its key; `other` knows those that depend on the keyboard.
    pub fn label(&self, other: impl Fn(u8) -> Option<String>) -> String {
        let key = match self.key {
            k if NAMED.iter().any(|n| n.0 == k) => NAMED.iter().find(|n| n.0 == k).unwrap().1.into(),
            k @ (b'0'..=b'9' | b'A'..=b'Z') => (k as char).to_string(),
            k @ 0x60..=0x69 => format!("Num{}", k - 0x60),
            k @ 0x70..=0x87 => format!("F{}", k - 0x6F),
            k => other(k).unwrap_or(format!("Key{k}")),
        };
        let held = [(self.win, "Win"), (self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift")];
        held.iter().filter(|h| h.0).map(|h| h.1).chain([key.as_str()]).collect::<Vec<_>>().join("+")
    }
    /// Without Win, Ctrl or Alt it would be a key taken away from typing.
    pub fn works(&self) -> bool {
        let modifier = matches!(self.key, 0 | 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
        !modifier && (self.win || self.ctrl || self.alt)
    }

    /// Who wants these keys as well, as far as that is known without asking Windows.
    pub fn clash(&self) -> Option<Clash> {
        const WIN: u8 = 1;
        const CTRL: u8 = 2;
        const ALT: u8 = 4;
        const SHIFT: u8 = 8;
        let k = self.key;
        let used = |what| Some(Clash::Windows(what));
        match (self.mods(), k) {
            // Windows takes these before anybody else sees them, or the window switcher and Start of ours do.
            (WIN, b'L') => Some(Clash::Never),
            (m, 0x2E) if m == CTRL | ALT => Some(Clash::Never),
            (m, 0x09) if m & !SHIFT == ALT => Some(Clash::Never),
            (CTRL, 0x1B) => Some(Clash::Never),

            (WIN, b'A') => used("Quick settings"),
            (WIN, b'B') => used("Tray icons"),
            (WIN, b'D') => used("Show desktop"),
            (WIN, b'E') => used("Files"),
            (WIN, b'G') => used("Game Bar"),
            (WIN, b'I') => used("Windows settings"),
            (WIN, b'K') => used("Cast"),
            (WIN, b'N') => used("Notifications"),
            (WIN, b'P') => used("Display"),
            (WIN, b'Q' | b'S') => used("Search"),
            (WIN, b'T' | b'1'..=b'9') => used("Taskbar"),
            (WIN, b'U') => used("Accessibility"),
            (WIN, b'V') => used("Clipboard"),
            (WIN, 0x13) => used("About this PC"),
            (WIN, 0x20) => used("Language"),
            (WIN, 0x2C) => used("Screenshot"),
            (m, b'S') if m == WIN | SHIFT => used("Screenshot"),
            (m, b'V') if m == WIN | CTRL => used("Sound"),
            (m, b'C' | b'N' | 0x0D) if m == WIN | CTRL => used("Accessibility"),
            (m, b'G' | b'R' | b'T' | b'M' | b'W' | 0x2C) if m == WIN | ALT => used("Game Bar"),
            (m, 0x1B) if m == CTRL | SHIFT => used("Task Manager"),
            (m, 0x09) if m & (WIN | CTRL | ALT) == CTRL | ALT => used("Switch windows"),
            (ALT, 0x73) => used("Close"),
            (m, 0x1B) if m & !SHIFT == ALT => used("Switch windows"),
            (ALT, 0x20) => used(""),
            // The rest of what Windows has there: letters, arrows, signs.
            (WIN, b'C' | b'F' | b'H' | b'J' | b'M' | b'O' | b'R' | b'W' | b'X' | b'Y' | b'Z' | b'0') => used(""),
            (WIN, 0x09 | 0x1B | 0x21..=0x28 | 0x70 | 0xBB..=0xBF | 0xDC | 0xDE) => used(""),
            (m, b'M' | b'C' | b'V' | b'T' | b'R' | 0x20..=0x28) if m == WIN | SHIFT => used(""),
            (m, b'D' | b'F' | b'O' | b'Q' | b'S' | 0x20 | 0x25..=0x28 | 0x73 | b'0'..=b'9') if m == WIN | CTRL => used(""),
            (m, b'B' | b'D' | b'K' | 0x25..=0x28 | b'0'..=b'9') if m == WIN | ALT => used(""),
            (m, b'0'..=b'9') if m == WIN | SHIFT => used("Taskbar"),
            (m, b'B') if m == WIN | CTRL | SHIFT => used(""),

            // Copy, save, the menus: each program has its own.
            (m, _) if m & !SHIFT == CTRL || m & !SHIFT == ALT => Some(Clash::Programs),
            _ => None,
        }
    }
}
/// The way it is written down.
impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.label(|_| None))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clash {
    /// Nobody can have it.
    Never,
    /// Windows does something with it, by this name if it has one.
    Windows(&'static str),
    /// Programs do.
    Programs,
    /// On this keyboard it writes something.
    Writes(String),
    /// Somebody has told Windows to be called with it.
    Taken,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(t: &str) -> Chord {
        Chord::parse(t).unwrap_or_else(|| panic!("{t}"))
    }
    #[test]
    fn written_and_read_again() {
        for t in ["Win+G", "Ctrl+Alt+F12", "Win+Ctrl+Alt+Shift+Num5", "Alt+PageUp", "Win+Key192", "Ctrl+F24", "Win+0"] {
            assert_eq!(at(t).to_string(), t);
            assert_eq!(Chord::unpack(Chord::pack(Some(at(t)))), Some(at(t)));
        }
        assert_eq!(at(" shift + win+g ").to_string(), "Win+Shift+G");
        assert_eq!((Chord::unpack(0), Chord::pack(None)), (None, 0));
        assert_eq!(at("Win+Key192").label(|k| (k == 192).then(|| "Ö".into())), "Win+Ö");
        // Every key comes back as itself.
        for key in 1..=255 {
            let c = Chord { win: true, key, ..Default::default() };
            assert_eq!(Chord::parse(&c.to_string()), c.works().then_some(c), "{key}");
        }
    }
    #[test]
    fn not_everything_is_a_shortcut() {
        for t in ["", "G", "Shift+G", "Win", "Win+", "+", "Win+Ctrl", "Win+F25", "Win+Num10", "Win+Key0", "Win+Key91", "Win+ö", "Meta+G", "true", "Win+Key300"] {
            assert_eq!(Chord::parse(t), None, "{t}");
        }
    }
    #[test]
    fn says_who_else_wants_it() {
        for t in ["Win+L", "Ctrl+Alt+Delete", "Alt+Tab", "Alt+Shift+Tab", "Ctrl+Esc"] {
            assert_eq!(at(t).clash(), Some(Clash::Never), "{t}");
        }
        for (t, what) in [
            ("Win+G", "Game Bar"),
            ("Win+Alt+R", "Game Bar"),
            ("Win+3", "Taskbar"),
            ("Win+Shift+S", "Screenshot"),
            ("Ctrl+Shift+Esc", "Task Manager"),
            ("Alt+F4", "Close"),
            ("Win+X", ""),
            ("Win+Left", ""),
        ] {
            assert_eq!(at(t).clash(), Some(Clash::Windows(what)), "{t}");
        }
        for t in ["Ctrl+C", "Ctrl+Shift+T", "Alt+F"] {
            assert_eq!(at(t).clash(), Some(Clash::Programs), "{t}");
        }
        for t in ["Ctrl+Alt+G", "Win+Shift+G", "Win+Ctrl+G", "Win+F9"] {
            assert_eq!(at(t).clash(), None, "{t}");
        }
    }
}
