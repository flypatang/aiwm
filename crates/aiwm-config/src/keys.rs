//! Parsing of key combinations such as `"Super+Shift+Return"` into the
//! modifier mask and xkbcommon keysym used by river-xkb-bindings-v1.
//!
//! The keysym table is small and pure Rust on purpose: it covers the keys
//! people bind in a window manager without linking libxkbcommon.

/// Modifier bits, matching `river_seat_v1.modifiers`.
pub mod modifiers {
    pub const SHIFT: u32 = 1;
    pub const CTRL: u32 = 4;
    pub const MOD1: u32 = 8;
    pub const MOD3: u32 = 32;
    pub const MOD4: u32 = 64;
    pub const MOD5: u32 = 128;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub modifiers: u32,
    pub keysym: u32,
}

const MODIFIER_NAMES: &[(&str, u32, &str)] = &[
    // (accepted name, bit, canonical name)
    ("super", modifiers::MOD4, "Super"),
    ("mod4", modifiers::MOD4, "Super"),
    ("logo", modifiers::MOD4, "Super"),
    ("win", modifiers::MOD4, "Super"),
    ("shift", modifiers::SHIFT, "Shift"),
    ("ctrl", modifiers::CTRL, "Ctrl"),
    ("control", modifiers::CTRL, "Ctrl"),
    ("alt", modifiers::MOD1, "Alt"),
    ("mod1", modifiers::MOD1, "Alt"),
    ("mod3", modifiers::MOD3, "Mod3"),
    ("altgr", modifiers::MOD5, "Mod5"),
    ("mod5", modifiers::MOD5, "Mod5"),
];

/// Canonical modifier order for display.
const MODIFIER_ORDER: &[(u32, &str)] = &[
    (modifiers::MOD4, "Super"),
    (modifiers::CTRL, "Ctrl"),
    (modifiers::MOD1, "Alt"),
    (modifiers::MOD3, "Mod3"),
    (modifiers::MOD5, "Mod5"),
    (modifiers::SHIFT, "Shift"),
];

const NAMED_KEYS: &[(&str, u32)] = &[
    // The first name for each keysym is canonical.
    ("Return", 0xff0d),
    ("Enter", 0xff0d),
    ("Tab", 0xff09),
    ("Escape", 0xff1b),
    ("Esc", 0xff1b),
    ("BackSpace", 0xff08),
    ("Delete", 0xffff),
    ("Del", 0xffff),
    ("Insert", 0xff63),
    ("Home", 0xff50),
    ("End", 0xff57),
    ("Page_Up", 0xff55),
    ("PageUp", 0xff55),
    ("Page_Down", 0xff56),
    ("PageDown", 0xff56),
    ("Left", 0xff51),
    ("Up", 0xff52),
    ("Right", 0xff53),
    ("Down", 0xff54),
    ("Print", 0xff61),
    ("space", 0x20),
    ("minus", 0x2d),
    ("equal", 0x3d),
    ("comma", 0x2c),
    ("period", 0x2e),
    ("slash", 0x2f),
    ("backslash", 0x5c),
    ("semicolon", 0x3b),
    ("apostrophe", 0x27),
    ("grave", 0x60),
    ("bracketleft", 0x5b),
    ("bracketright", 0x5d),
    ("XF86AudioLowerVolume", 0x1008ff11),
    ("XF86AudioMute", 0x1008ff12),
    ("XF86AudioRaiseVolume", 0x1008ff13),
    ("XF86AudioPlay", 0x1008ff14),
    ("XF86AudioStop", 0x1008ff15),
    ("XF86AudioPrev", 0x1008ff16),
    ("XF86AudioNext", 0x1008ff17),
    ("XF86AudioMicMute", 0x1008ffb2),
    ("XF86MonBrightnessUp", 0x1008ff02),
    ("XF86MonBrightnessDown", 0x1008ff03),
];

fn keysym_from_name(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // Letters bind as their lowercase keysym; digits and ASCII
        // punctuation map directly to Latin-1 keysyms.
        if c.is_ascii_alphanumeric() || c.is_ascii_punctuation() {
            return Some(c.to_ascii_lowercase() as u32);
        }
    }
    if let Some(n) = name.strip_prefix(['F', 'f']).and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0xffbe + n - 1);
        }
    }
    NAMED_KEYS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, k)| *k)
}

fn keysym_name(keysym: u32) -> String {
    match keysym {
        0x21..=0x7e => (keysym as u8 as char).to_ascii_uppercase().to_string(),
        0xffbe..=0xffd5 => format!("F{}", keysym - 0xffbe + 1),
        _ => NAMED_KEYS
            .iter()
            .find(|(_, k)| *k == keysym)
            .map_or_else(|| format!("0x{keysym:x}"), |(n, _)| n.to_string()),
    }
}

impl KeyCombo {
    /// Parses `"Super+Shift+Return"`. Modifiers and key names are case
    /// insensitive; the last `+`-separated part is the key.
    pub fn parse(keys: &str) -> Result<KeyCombo, String> {
        let keys = keys.trim();
        // Allow binding the plus key itself: "Super++".
        let (mods, key) = match keys.strip_suffix("++") {
            Some(rest) => (rest, "+"),
            None => keys.rsplit_once('+').unwrap_or(("", keys)),
        };
        let mut modifiers = 0;
        for m in mods.split('+').filter(|m| !m.is_empty()) {
            let bit = MODIFIER_NAMES
                .iter()
                .find(|(n, _, _)| n.eq_ignore_ascii_case(m.trim()))
                .map(|(_, b, _)| *b)
                .ok_or_else(|| format!("unknown modifier {m:?} in {keys:?}"))?;
            modifiers |= bit;
        }
        let keysym = keysym_from_name(key.trim())
            .ok_or_else(|| format!("unknown key {key:?} in {keys:?}"))?;
        Ok(KeyCombo { modifiers, keysym })
    }

    /// Canonical spelling, e.g. `"Super+Shift+Return"`.
    pub fn to_canonical(self) -> String {
        let mut parts: Vec<String> = MODIFIER_ORDER
            .iter()
            .filter(|(bit, _)| self.modifiers & bit != 0)
            .map(|(_, n)| n.to_string())
            .collect();
        parts.push(keysym_name(self.keysym));
        parts.join("+")
    }
}

/// Returns the canonical spelling of `keys`, or an error if it does not parse.
pub fn canonical(keys: &str) -> Result<String, String> {
    KeyCombo::parse(keys).map(KeyCombo::to_canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_combos() {
        let c = KeyCombo::parse("Super+Shift+Return").unwrap();
        assert_eq!(c, KeyCombo { modifiers: modifiers::MOD4 | modifiers::SHIFT, keysym: 0xff0d });
        assert_eq!(KeyCombo::parse("super+q").unwrap().keysym, 'q' as u32);
        assert_eq!(KeyCombo::parse("Super+Q").unwrap().keysym, 'q' as u32);
        assert_eq!(KeyCombo::parse("Super+1").unwrap().keysym, '1' as u32);
        assert_eq!(KeyCombo::parse("Ctrl+Alt+F2").unwrap().keysym, 0xffbf);
        assert_eq!(KeyCombo::parse("XF86AudioMute").unwrap().modifiers, 0);
        assert_eq!(KeyCombo::parse("Super++").unwrap().keysym, '+' as u32);
    }

    #[test]
    fn rejects_unknown() {
        assert!(KeyCombo::parse("Hyper+Q").is_err());
        assert!(KeyCombo::parse("Super+Banana").is_err());
        assert!(KeyCombo::parse("").is_err());
    }

    #[test]
    fn canonical_form() {
        assert_eq!(canonical("shift+super+enter").unwrap(), "Super+Shift+Return");
        assert_eq!(canonical("Super+space").unwrap(), "Super+space");
        assert_eq!(canonical("alt+f4").unwrap(), "Alt+F4");
    }
}
