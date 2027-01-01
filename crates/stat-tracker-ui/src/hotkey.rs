//! Companion overlay show/hide shortcut.
//!
//! The overlay surface is `KeyboardInteractivity::None` (click-through), so it
//! cannot see keys. `hotkey_listen` listens on `/dev/input` the same way the
//! daemon listens for Tab, evdev, no X11 grab, works on niri / Wayland.
//!
//! niri does not implement the xdg-desktop-portal GlobalShortcuts backend, so
//! that portal is not used. Optional compositor bind: touch
//! `<data_dir>/companion_toggle` (see README).

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use evdev::KeyCode;
use iced::Subscription;

use crate::app::Message;

/// Default bind. Super is the Windows / Meta key.
pub const DEFAULT_BIND: &str = "Super+Shift+C";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayHotkey {
    pub enabled: bool,
    pub bind: String,
}

impl Default for OverlayHotkey {
    fn default() -> Self {
        Self {
            enabled: true,
            bind: DEFAULT_BIND.to_string(),
        }
    }
}

impl OverlayHotkey {
    pub fn normalized(enabled: bool, bind: &str) -> Self {
        let trimmed = bind.trim();
        Self {
            enabled,
            bind: if trimmed.is_empty() {
                DEFAULT_BIND.to_string()
            } else {
                trimmed.to_string()
            },
        }
    }

    /// One-line footer when the overlay is on screen.
    pub fn footer_hint(&self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let display = parse_bind(&self.bind)
            .map(|b| b.to_string())
            .unwrap_or_else(|_| DEFAULT_BIND.to_string());
        Some(format!("Hide or show with {display}"))
    }

    /// `Ok` with a display form, or `Err` when enabled and the bind is invalid.
    pub fn validate_for_save(&self) -> Result<Self, String> {
        let next = Self::normalized(self.enabled, &self.bind);
        if next.enabled {
            parse_bind(&next.bind)?;
        }
        Ok(next)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Keybind {
    pub super_key: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: KeyCode,
}

impl fmt::Display for Keybind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if self.super_key {
            parts.push("Super");
        }
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        parts.push(key_label(self.key));
        f.write_str(&parts.join("+"))
    }
}

/// Parse `Super+Shift+C`, `Meta+Shift+c`, `Ctrl+Alt+O`. Join with `+`.
pub fn parse_bind(raw: &str) -> Result<Keybind, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return parse_bind(DEFAULT_BIND);
    }
    let tokens: Vec<&str> = trimmed
        .split('+')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return Err(invalid_bind_copy());
    }
    let (key_tok, mod_toks) = tokens.split_last().expect("tokens non-empty");
    let Some(key) = key_from_name(key_tok) else {
        return Err(invalid_bind_copy());
    };
    if is_modifier_name(key_tok) {
        return Err(invalid_bind_copy());
    }
    let mut bind = Keybind {
        super_key: false,
        ctrl: false,
        alt: false,
        shift: false,
        key,
    };
    for tok in mod_toks {
        match norm_token(tok).as_str() {
            "SUPER" | "META" | "WIN" | "WINDOWS" | "MOD4" => {
                if bind.super_key {
                    return Err(invalid_bind_copy());
                }
                bind.super_key = true;
            }
            "CTRL" | "CONTROL" => {
                if bind.ctrl {
                    return Err(invalid_bind_copy());
                }
                bind.ctrl = true;
            }
            "ALT" | "MOD1" => {
                if bind.alt {
                    return Err(invalid_bind_copy());
                }
                bind.alt = true;
            }
            "SHIFT" => {
                if bind.shift {
                    return Err(invalid_bind_copy());
                }
                bind.shift = true;
            }
            _ => return Err(invalid_bind_copy()),
        }
    }
    if !bind.super_key && !bind.ctrl && !bind.alt && !bind.shift {
        return Err(invalid_bind_copy());
    }
    Ok(bind)
}

fn invalid_bind_copy() -> String {
    "Use a shortcut like Super+Shift+C. Super is the Windows key, join keys with +.".into()
}

fn norm_token(tok: &str) -> String {
    tok.trim().to_ascii_uppercase()
}

fn is_modifier_name(tok: &str) -> bool {
    matches!(
        norm_token(tok).as_str(),
        "SUPER"
            | "META"
            | "WIN"
            | "WINDOWS"
            | "MOD4"
            | "CTRL"
            | "CONTROL"
            | "ALT"
            | "MOD1"
            | "SHIFT"
    )
}

fn key_from_name(tok: &str) -> Option<KeyCode> {
    let u = norm_token(tok);
    if u.len() == 1 {
        let c = u.chars().next()?;
        return match c {
            'A'..='Z' => Some(letter_key(c)),
            '0'..='9' => Some(digit_key(c)),
            _ => None,
        };
    }
    if let Some(rest) = u.strip_prefix('F')
        && let Ok(n) = rest.parse::<u8>()
    {
        return f_key(n);
    }
    match u.as_str() {
        "TAB" => Some(KeyCode::KEY_TAB),
        "SPACE" | "SPC" => Some(KeyCode::KEY_SPACE),
        "ESC" | "ESCAPE" => Some(KeyCode::KEY_ESC),
        "ENTER" | "RETURN" => Some(KeyCode::KEY_ENTER),
        "BACKSPACE" => Some(KeyCode::KEY_BACKSPACE),
        _ => None,
    }
}

fn letter_key(c: char) -> KeyCode {
    match c {
        'A' => KeyCode::KEY_A,
        'B' => KeyCode::KEY_B,
        'C' => KeyCode::KEY_C,
        'D' => KeyCode::KEY_D,
        'E' => KeyCode::KEY_E,
        'F' => KeyCode::KEY_F,
        'G' => KeyCode::KEY_G,
        'H' => KeyCode::KEY_H,
        'I' => KeyCode::KEY_I,
        'J' => KeyCode::KEY_J,
        'K' => KeyCode::KEY_K,
        'L' => KeyCode::KEY_L,
        'M' => KeyCode::KEY_M,
        'N' => KeyCode::KEY_N,
        'O' => KeyCode::KEY_O,
        'P' => KeyCode::KEY_P,
        'Q' => KeyCode::KEY_Q,
        'R' => KeyCode::KEY_R,
        'S' => KeyCode::KEY_S,
        'T' => KeyCode::KEY_T,
        'U' => KeyCode::KEY_U,
        'V' => KeyCode::KEY_V,
        'W' => KeyCode::KEY_W,
        'X' => KeyCode::KEY_X,
        'Y' => KeyCode::KEY_Y,
        'Z' => KeyCode::KEY_Z,
        _ => KeyCode::KEY_C,
    }
}

fn digit_key(c: char) -> KeyCode {
    match c {
        '1' => KeyCode::KEY_1,
        '2' => KeyCode::KEY_2,
        '3' => KeyCode::KEY_3,
        '4' => KeyCode::KEY_4,
        '5' => KeyCode::KEY_5,
        '6' => KeyCode::KEY_6,
        '7' => KeyCode::KEY_7,
        '8' => KeyCode::KEY_8,
        '9' => KeyCode::KEY_9,
        _ => KeyCode::KEY_0,
    }
}

fn f_key(n: u8) -> Option<KeyCode> {
    Some(match n {
        1 => KeyCode::KEY_F1,
        2 => KeyCode::KEY_F2,
        3 => KeyCode::KEY_F3,
        4 => KeyCode::KEY_F4,
        5 => KeyCode::KEY_F5,
        6 => KeyCode::KEY_F6,
        7 => KeyCode::KEY_F7,
        8 => KeyCode::KEY_F8,
        9 => KeyCode::KEY_F9,
        10 => KeyCode::KEY_F10,
        11 => KeyCode::KEY_F11,
        12 => KeyCode::KEY_F12,
        _ => return None,
    })
}

fn key_label(key: KeyCode) -> &'static str {
    match key {
        KeyCode::KEY_A => "A",
        KeyCode::KEY_B => "B",
        KeyCode::KEY_C => "C",
        KeyCode::KEY_D => "D",
        KeyCode::KEY_E => "E",
        KeyCode::KEY_F => "F",
        KeyCode::KEY_G => "G",
        KeyCode::KEY_H => "H",
        KeyCode::KEY_I => "I",
        KeyCode::KEY_J => "J",
        KeyCode::KEY_K => "K",
        KeyCode::KEY_L => "L",
        KeyCode::KEY_M => "M",
        KeyCode::KEY_N => "N",
        KeyCode::KEY_O => "O",
        KeyCode::KEY_P => "P",
        KeyCode::KEY_Q => "Q",
        KeyCode::KEY_R => "R",
        KeyCode::KEY_S => "S",
        KeyCode::KEY_T => "T",
        KeyCode::KEY_U => "U",
        KeyCode::KEY_V => "V",
        KeyCode::KEY_W => "W",
        KeyCode::KEY_X => "X",
        KeyCode::KEY_Y => "Y",
        KeyCode::KEY_Z => "Z",
        KeyCode::KEY_0 => "0",
        KeyCode::KEY_1 => "1",
        KeyCode::KEY_2 => "2",
        KeyCode::KEY_3 => "3",
        KeyCode::KEY_4 => "4",
        KeyCode::KEY_5 => "5",
        KeyCode::KEY_6 => "6",
        KeyCode::KEY_7 => "7",
        KeyCode::KEY_8 => "8",
        KeyCode::KEY_9 => "9",
        KeyCode::KEY_F1 => "F1",
        KeyCode::KEY_F2 => "F2",
        KeyCode::KEY_F3 => "F3",
        KeyCode::KEY_F4 => "F4",
        KeyCode::KEY_F5 => "F5",
        KeyCode::KEY_F6 => "F6",
        KeyCode::KEY_F7 => "F7",
        KeyCode::KEY_F8 => "F8",
        KeyCode::KEY_F9 => "F9",
        KeyCode::KEY_F10 => "F10",
        KeyCode::KEY_F11 => "F11",
        KeyCode::KEY_F12 => "F12",
        KeyCode::KEY_TAB => "Tab",
        KeyCode::KEY_SPACE => "Space",
        KeyCode::KEY_ESC => "Esc",
        KeyCode::KEY_ENTER => "Enter",
        KeyCode::KEY_BACKSPACE => "Backspace",
        _ => "Key",
    }
}

/// Super, Ctrl, Alt or Shift, on either side.
pub(crate) fn is_modifier(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::KEY_LEFTMETA
            | KeyCode::KEY_RIGHTMETA
            | KeyCode::KEY_LEFTCTRL
            | KeyCode::KEY_RIGHTCTRL
            | KeyCode::KEY_LEFTALT
            | KeyCode::KEY_RIGHTALT
            | KeyCode::KEY_LEFTSHIFT
            | KeyCode::KEY_RIGHTSHIFT
    )
}

#[derive(Debug, Clone)]
pub struct ComboState {
    bind: Keybind,
    super_down: bool,
    ctrl_down: bool,
    alt_down: bool,
    shift_down: bool,
    fired: bool,
}

impl ComboState {
    pub fn new(bind: Keybind) -> Self {
        Self {
            bind,
            super_down: false,
            ctrl_down: false,
            alt_down: false,
            shift_down: false,
            fired: false,
        }
    }

    /// Feed one evdev key event (`value`: 0 release, 1 press, 2 repeat).
    /// Returns true on the first matching press (not repeat).
    pub fn push(&mut self, code: KeyCode, value: i32) -> bool {
        let down = value != 0;
        match code {
            KeyCode::KEY_LEFTMETA | KeyCode::KEY_RIGHTMETA => {
                self.super_down = down;
                if !down {
                    self.fired = false;
                }
                false
            }
            KeyCode::KEY_LEFTCTRL | KeyCode::KEY_RIGHTCTRL => {
                self.ctrl_down = down;
                if !down {
                    self.fired = false;
                }
                false
            }
            KeyCode::KEY_LEFTALT | KeyCode::KEY_RIGHTALT => {
                self.alt_down = down;
                if !down {
                    self.fired = false;
                }
                false
            }
            KeyCode::KEY_LEFTSHIFT | KeyCode::KEY_RIGHTSHIFT => {
                self.shift_down = down;
                if !down {
                    self.fired = false;
                }
                false
            }
            other if other == self.bind.key => {
                if value == 0 {
                    self.fired = false;
                    return false;
                }
                if value == 1 && !self.fired && self.mods_match() {
                    self.fired = true;
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn mods_match(&self) -> bool {
        self.super_down == self.bind.super_key
            && self.ctrl_down == self.bind.ctrl
            && self.alt_down == self.bind.alt
            && self.shift_down == self.bind.shift
    }
}

pub fn toggle_path(data_dir: &Path) -> PathBuf {
    data_dir.join("companion_toggle")
}

/// What the last look at a trigger file found: `None` before the first
/// look, then its mtime, or `None` inside when there was no file.
#[derive(Debug, Clone, Default)]
pub struct TriggerSeen(Option<Option<SystemTime>>);

impl TriggerSeen {
    /// True when `path` was created or touched since the last look. The
    /// first look never fires, so a file left from an earlier run does not.
    pub fn fired(&mut self, path: &Path) -> bool {
        let now = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        self.0.replace(now).is_some_and(|before| now > before)
    }
}

/// True when `<data_dir>/companion_toggle` was touched since the last look.
pub fn consume_toggle(data_dir: &Path, last: &mut TriggerSeen) -> bool {
    last.fired(&toggle_path(data_dir))
}

/// Which companion shortcut the evdev thread should fire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    Toggle,
    NextPage,
    PrevPage,
    SafePage,
}

impl HotkeyAction {
    /// The message one press of this action's bind sends.
    pub fn message(self) -> Message {
        match self {
            HotkeyAction::Toggle => Message::ToggleOverlay,
            HotkeyAction::NextPage => Message::CompanionPage(crate::companion_keys::PageCmd::Next),
            HotkeyAction::PrevPage => Message::CompanionPage(crate::companion_keys::PageCmd::Prev),
            HotkeyAction::SafePage => Message::CompanionPage(crate::companion_keys::PageCmd::Safe),
        }
    }
}

/// One listener for every bind. None without a bind.
pub fn subscription(binds: Vec<(Keybind, HotkeyAction)>) -> Option<Subscription<Message>> {
    (!binds.is_empty())
        .then(|| Subscription::run_with(binds, |b| crate::hotkey_listen::listen_stream(b)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    #[test]
    fn default_bind_parses_and_displays() {
        let b = parse_bind(DEFAULT_BIND).unwrap();
        assert!(b.super_key && b.shift && !b.ctrl && !b.alt);
        assert_eq!(b.key, KeyCode::KEY_C);
        assert_eq!(b.to_string(), "Super+Shift+C");
    }

    #[test]
    fn aliases_and_spacing() {
        let a = parse_bind(" meta + shift + c ").unwrap();
        let b = parse_bind("Win+Shift+C").unwrap();
        assert_eq!(a, b);
        assert_eq!(parse_bind("Ctrl+Alt+O").unwrap().to_string(), "Ctrl+Alt+O");
        assert_eq!(parse_bind("Super+F12").unwrap().key, KeyCode::KEY_F12);
    }

    #[test]
    fn rejects_garbage_and_bare_key() {
        assert!(parse_bind("C").is_err());
        assert!(parse_bind("Super").is_err());
        assert!(parse_bind("Super+Shift").is_err());
        assert!(parse_bind("Super+Shift+Nope").is_err());
        assert!(parse_bind("Super+Super+C").is_err());
        assert!(parse_bind("not a bind").is_err());
    }

    #[test]
    fn empty_bind_is_default() {
        assert_eq!(
            parse_bind("").unwrap().to_string(),
            parse_bind(DEFAULT_BIND).unwrap().to_string()
        );
    }

    #[test]
    fn combo_fires_once_on_exact_mods() {
        let bind = parse_bind(DEFAULT_BIND).unwrap();
        let mut s = ComboState::new(bind);
        assert!(!s.push(KeyCode::KEY_LEFTMETA, 1));
        assert!(!s.push(KeyCode::KEY_LEFTSHIFT, 1));
        assert!(s.push(KeyCode::KEY_C, 1));
        assert!(!s.push(KeyCode::KEY_C, 2), "repeat must not re-fire");
        assert!(!s.push(KeyCode::KEY_C, 1), "held key must not re-fire");
        assert!(!s.push(KeyCode::KEY_C, 0));
        assert!(s.push(KeyCode::KEY_C, 1), "release then press fires again");
    }

    #[test]
    fn combo_ignores_wrong_or_extra_mods() {
        let bind = parse_bind(DEFAULT_BIND).unwrap();
        let mut s = ComboState::new(bind);
        assert!(!s.push(KeyCode::KEY_C, 1));
        assert!(!s.push(KeyCode::KEY_LEFTMETA, 1));
        assert!(!s.push(KeyCode::KEY_C, 1), "Super+C is not enough");
        s.push(KeyCode::KEY_C, 0);
        s.push(KeyCode::KEY_LEFTSHIFT, 1);
        s.push(KeyCode::KEY_LEFTCTRL, 1);
        assert!(
            !s.push(KeyCode::KEY_C, 1),
            "extra Ctrl must not match Super+Shift+C"
        );
    }

    #[test]
    fn footer_hint_follows_enabled() {
        let on = OverlayHotkey::default();
        assert_eq!(
            on.footer_hint().as_deref(),
            Some("Hide or show with Super+Shift+C")
        );
        let off = OverlayHotkey {
            enabled: false,
            bind: DEFAULT_BIND.into(),
        };
        assert_eq!(off.footer_hint(), None);
    }

    #[test]
    fn each_action_sends_its_own_message() {
        use crate::companion_keys::PageCmd;
        assert!(matches!(
            HotkeyAction::Toggle.message(),
            Message::ToggleOverlay
        ));
        assert!(matches!(
            HotkeyAction::NextPage.message(),
            Message::CompanionPage(PageCmd::Next)
        ));
        assert!(matches!(
            HotkeyAction::PrevPage.message(),
            Message::CompanionPage(PageCmd::Prev)
        ));
        assert!(matches!(
            HotkeyAction::SafePage.message(),
            Message::CompanionPage(PageCmd::Safe)
        ));
    }

    #[test]
    fn validate_save_rejects_bad_enabled_bind() {
        let bad = OverlayHotkey {
            enabled: true,
            bind: "nope".into(),
        };
        assert!(bad.validate_for_save().is_err());
        let disabled = OverlayHotkey {
            enabled: false,
            bind: "nope".into(),
        };
        assert!(disabled.validate_for_save().is_ok());
        let empty = OverlayHotkey {
            enabled: true,
            bind: "  ".into(),
        };
        assert_eq!(empty.validate_for_save().unwrap().bind, DEFAULT_BIND);
    }

    #[test]
    fn toggle_file_fires_on_the_first_and_every_later_touch() {
        let dir = tempfile::tempdir().unwrap();
        let path = toggle_path(dir.path());
        let touch = |at: u64| {
            let file = fs::File::create(&path).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at))
                .unwrap();
        };
        let mut last = TriggerSeen::default();
        assert!(!consume_toggle(dir.path(), &mut last));
        touch(100);
        assert!(
            consume_toggle(dir.path(), &mut last),
            "the touch that creates the file counts"
        );
        assert!(!consume_toggle(dir.path(), &mut last));
        touch(101);
        assert!(consume_toggle(dir.path(), &mut last));
        assert!(!consume_toggle(dir.path(), &mut last));

        fs::remove_file(&path).unwrap();
        assert!(!consume_toggle(dir.path(), &mut last));
        touch(102);
        assert!(consume_toggle(dir.path(), &mut last));

        let mut restarted = TriggerSeen::default();
        assert!(
            !consume_toggle(dir.path(), &mut restarted),
            "a file left from an earlier run must not fire"
        );
    }
}
