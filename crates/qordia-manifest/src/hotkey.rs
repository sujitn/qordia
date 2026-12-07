//! Keys that run commands: modifiers and one key joined by `+`, such as `Ctrl+Space`.

use core::fmt;
use std::collections::BTreeSet;

use crate::error::Issue;

/// How to write a hotkey, for problems with one.
const FIX: &str = "use modifiers and one key joined by `+`, such as `Ctrl+Shift+K`";

/// Longest hotkey text accepted, in bytes: room for every modifier and the longest key.
const MAX_BYTES: usize = 64;

/// The function keys a hotkey can use.
const FUNCTION_KEYS: core::ops::RangeInclusive<u8> = 1..=24;

/// Keys with names, as a hotkey spells them. Letters, digits and `F1` to `F24` are keys too.
const NAMED: [&str; 15] = [
    "Space",
    "Enter",
    "Tab",
    "Escape",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "Up",
    "Down",
    "Left",
    "Right",
];

/// A key held with another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Modifier {
    /// Command on macOS, Ctrl elsewhere.
    CmdOrCtrl,
    /// Ctrl (Control).
    Ctrl,
    /// Alt (Option on macOS).
    Alt,
    /// Shift.
    Shift,
    /// The Windows key, or Command on macOS.
    Meta,
}

impl Modifier {
    const ALL: [Self; 5] = [
        Self::CmdOrCtrl,
        Self::Ctrl,
        Self::Alt,
        Self::Shift,
        Self::Meta,
    ];

    /// The modifier's name in a hotkey.
    const fn name(self) -> &'static str {
        match self {
            Self::CmdOrCtrl => "CmdOrCtrl",
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
            Self::Shift => "Shift",
            Self::Meta => "Meta",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        let aliases: [(&str, Self); 5] = [
            ("Control", Self::Ctrl),
            ("Option", Self::Alt),
            ("Super", Self::Meta),
            ("Cmd", Self::Meta),
            ("CommandOrControl", Self::CmdOrCtrl),
        ];
        let named = Self::ALL.into_iter().map(|m| (m.name(), m));
        named
            .chain(aliases)
            .find(|(name, _)| name.eq_ignore_ascii_case(raw))
            .map(|(_, modifier)| modifier)
    }
}

/// A hotkey, normalised: `ctrl+shift+k` and `Shift+Control+K` are both `Ctrl+Shift+K`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    modifiers: BTreeSet<Modifier>,
    key: String,
}

impl Hotkey {
    /// Parses the hotkey `raw`, found at `path`. It needs a modifier other than Shift, unless its
    /// key is `F1` to `F24`, so that it never takes a key people type.
    ///
    /// # Errors
    ///
    /// An [`Issue`] at `path` saying why `raw` is not a hotkey.
    pub fn parse(raw: &str, path: &str) -> Result<Self, Issue> {
        Self::read(raw).map_err(|problem| Issue::new(path, problem, FIX))
    }

    fn read(raw: &str) -> Result<Self, String> {
        if raw.len() > MAX_BYTES {
            return Err(format!("`{raw}` is longer than {MAX_BYTES} characters"));
        }
        let mut parts: Vec<&str> = raw.split('+').map(str::trim).collect();
        let last = parts.pop().unwrap_or_default();
        let key = key(last).ok_or_else(|| format!("`{last}` is not a key a hotkey can use"))?;
        let mut modifiers = BTreeSet::new();
        for part in parts {
            let modifier =
                Modifier::parse(part).ok_or_else(|| format!("`{part}` is not a modifier"))?;
            if !modifiers.insert(modifier) {
                return Err(format!("`{raw}` names {} twice", modifier.name()));
            }
        }
        let both = [Modifier::Ctrl, Modifier::Meta]
            .iter()
            .any(|m| modifiers.contains(m));
        if both && modifiers.contains(&Modifier::CmdOrCtrl) {
            return Err(format!(
                "`{raw}` has CmdOrCtrl, which is already Ctrl or Meta"
            ));
        }
        let typed = modifiers.iter().all(|&m| m == Modifier::Shift);
        if typed && !is_function_key(&key) {
            return Err(format!(
                "`{raw}` is a key people type: add Ctrl, Alt or Meta, such as `Ctrl+{key}`"
            ));
        }
        debug_assert!(modifiers.len() <= Modifier::ALL.len());
        Ok(Self { modifiers, key })
    }

    /// Whether the two are the same keys on macOS or elsewhere.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.key == other.key
            && [false, true]
                .into_iter()
                .any(|mac| self.on(mac) == other.on(mac))
    }

    /// The modifiers on macOS (`mac`) or elsewhere, with `CmdOrCtrl` as Meta or as Ctrl.
    fn on(&self, mac: bool) -> BTreeSet<Modifier> {
        let either = if mac { Modifier::Meta } else { Modifier::Ctrl };
        self.modifiers
            .iter()
            .map(|&m| if m == Modifier::CmdOrCtrl { either } else { m })
            .collect()
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for modifier in &self.modifiers {
            write!(f, "{}+", modifier.name())?;
        }
        f.write_str(&self.key)
    }
}

/// Every key a hotkey can end with, as a hotkey spells it: a name such as `Space`, `A` to `Z`,
/// `0` to `9`, and `F1` to `F24`.
pub fn hotkey_keys() -> impl Iterator<Item = String> {
    let named = NAMED.iter().map(|&name| name.to_owned());
    let characters = (b'A'..=b'Z').chain(b'0'..=b'9');
    let characters = characters.map(|byte| char::from(byte).to_string());
    named
        .chain(characters)
        .chain(FUNCTION_KEYS.map(|n| format!("F{n}")))
}

/// The key named `raw`, spelled as a hotkey spells it.
fn key(raw: &str) -> Option<String> {
    hotkey_keys().find(|key| key.eq_ignore_ascii_case(raw))
}

/// Whether `key`, as a hotkey spells it, is `F1` to `F24`.
fn is_function_key(key: &str) -> bool {
    let number = key.strip_prefix('F').and_then(|n| n.parse::<u8>().ok());
    number.is_some_and(|n| FUNCTION_KEYS.contains(&n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn normal(raw: &str) -> String {
        Hotkey::read(raw).map_or_else(|e| e, |h| h.to_string())
    }

    #[test]
    fn hotkeys_are_normalised() {
        assert_eq!(normal("Ctrl+Space"), "Ctrl+Space");
        assert_eq!(normal("shift + control + k"), "Ctrl+Shift+K");
        assert_eq!(normal("CommandOrControl+Shift+1"), "CmdOrCtrl+Shift+1");
        assert_eq!(normal("Option+Super+pageup"), "Alt+Meta+PageUp");
        assert_eq!(normal("f12"), "F12");
        assert_eq!(normal("Cmd+F24"), "Meta+F24");
    }

    #[test]
    fn bad_hotkeys_say_why() {
        assert_eq!(
            normal("K"),
            "`K` is a key people type: add Ctrl, Alt or Meta, such as `Ctrl+K`"
        );
        assert_eq!(
            normal("Shift+K"),
            "`Shift+K` is a key people type: add Ctrl, Alt or Meta, such as `Ctrl+K`"
        );
        assert_eq!(normal("Shift+F3"), "Shift+F3");
        assert_eq!(normal("Ctrl+Ctrl+K"), "`Ctrl+Ctrl+K` names Ctrl twice");
        assert_eq!(normal("Hyper+K"), "`Hyper` is not a modifier");
        assert_eq!(normal("Ctrl+"), "`` is not a key a hotkey can use");
        assert_eq!(normal("Ctrl+Plus"), "`Plus` is not a key a hotkey can use");
        assert_eq!(
            normal("CmdOrCtrl+Ctrl+K"),
            "`CmdOrCtrl+Ctrl+K` has CmdOrCtrl, which is already Ctrl or Meta"
        );
        for bad in ["F0", "F25", "F01", "Ctrl+é", ""] {
            assert!(Hotkey::read(bad).is_err(), "{bad}");
        }
        assert!(Hotkey::read(&format!("Ctrl+{}", "a".repeat(MAX_BYTES))).is_err());
        let issue = Hotkey::parse("K", "hotkeys").unwrap_err();
        assert_eq!((issue.path.as_str(), issue.fix.as_str()), ("hotkeys", FIX));
    }

    #[test]
    fn cmd_or_ctrl_overlaps_both() {
        let parse = |raw| Hotkey::read(raw).unwrap();
        assert!(parse("CmdOrCtrl+K").overlaps(&parse("Ctrl+K")));
        assert!(parse("CmdOrCtrl+K").overlaps(&parse("Meta+K")));
        assert!(!parse("Ctrl+K").overlaps(&parse("Meta+K")));
        assert!(!parse("Ctrl+K").overlaps(&parse("Ctrl+J")));
        assert!(!parse("Ctrl+K").overlaps(&parse("Ctrl+Shift+K")));
    }

    proptest! {
        #[test]
        fn normalising_is_stable(mods in proptest::sample::subsequence(Modifier::ALL.to_vec(), 1..=3), key in "[a-z0-9]|Space|F[1-9]") {
            let raw: Vec<&str> = mods.iter().map(|m| m.name()).chain([key.as_str()]).collect();
            if let Ok(hotkey) = Hotkey::read(&raw.join("+")) {
                let again = Hotkey::read(&hotkey.to_string()).unwrap();
                prop_assert_eq!(&again, &hotkey);
                prop_assert!(again.overlaps(&hotkey));
            }
        }
    }
}
