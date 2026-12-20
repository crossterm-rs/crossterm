use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

use bitflags::bitflags;

use super::{KeyCode, KeyModifiers};
#[cfg(doc)]
use super::{KeyboardEnhancementFlags, PushKeyboardEnhancementFlags};

/// Represents a keyboard event kind.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, PartialOrd, Ord, PartialEq, Eq, Clone, Copy, Hash)]
pub enum KeyEventKind {
    Press,
    Repeat,
    Release,
}

impl_is_variant! {
    KeyEventKind {
        Press => is_press,
        Repeat => is_repeat,
        Release => is_release,
    }
}

bitflags! {
    /// Represents extra state about the key event.
    ///
    /// **Note:** This state can only be read if
    /// [`KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES`] has been enabled with
    /// [`PushKeyboardEnhancementFlags`].
    #[derive(Debug, PartialOrd, Ord, PartialEq, Eq, Clone, Copy, Hash)]
    #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(transparent))]
    pub struct KeyEventState: u8 {
        /// The key event origins from the keypad.
        const KEYPAD = 0b0000_0001;
        /// Caps Lock was enabled for this key event.
        ///
        /// **Note:** this is set for the initial press of Caps Lock itself.
        const CAPS_LOCK = 0b0000_0010;
        /// Num Lock was enabled for this key event.
        ///
        /// **Note:** this is set for the initial press of Num Lock itself.
        const NUM_LOCK = 0b0000_0100;
        const NONE = 0b0000_0000;
    }
}

/// Represents a key event.
///
/// Build one with [`KeyEvent::new`] and the `with_*` methods. More fields may be added in minor
/// releases, so struct literals and exhaustive patterns are not available outside crossterm.
///
/// # Keys that terminals can't tell apart
///
/// On Unix, many terminals send the same bytes for different keys. crossterm then reports only one
/// of them:
///
/// | Keys pressed                     | Reported as            |
/// | -------------------------------- | ---------------------- |
/// | Ctrl+`0`, Ctrl+`1`, Ctrl+`9`     | `0`, `1`, `9`          |
/// | Ctrl+`2`, Ctrl+Space             | Ctrl+Space             |
/// | Ctrl+`3`, Ctrl+`[`, Esc          | [`KeyCode::Esc`]       |
/// | Ctrl+`4`, Ctrl+`\`               | Ctrl+`\`               |
/// | Ctrl+`5`, Ctrl+`]`               | Ctrl+`]`               |
/// | Ctrl+`6`, Ctrl+`^`               | Ctrl+`^`               |
/// | Ctrl+`7`, Ctrl+`/`, Ctrl+`_`     | Ctrl+`_`               |
/// | Ctrl+`8`, Backspace              | [`KeyCode::Backspace`] |
/// | Ctrl+`i`, Tab                    | [`KeyCode::Tab`]       |
/// | Ctrl+`m`, Enter                  | [`KeyCode::Enter`]     |
///
/// The exact keys depend on the terminal, and some terminals send nothing for some of them. To tell
/// them apart, enable [`KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES`] with
/// [`PushKeyboardEnhancementFlags`] in terminals that support it.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct KeyEvent {
    /// The key itself.
    pub code: KeyCode,
    /// Additional key modifiers.
    pub modifiers: KeyModifiers,
    /// Kind of event.
    ///
    /// Only set if:
    /// - Unix: [`KeyboardEnhancementFlags::REPORT_EVENT_TYPES`] has been enabled with
    ///   [`PushKeyboardEnhancementFlags`].
    /// - Windows: always
    pub kind: KeyEventKind,
    /// Keyboard state.
    ///
    /// Only set if [`KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES`] has been enabled with
    /// [`PushKeyboardEnhancementFlags`].
    pub state: KeyEventState,
}

impl KeyEvent {
    /// Creates a key press event with the given code and modifiers.
    ///
    /// The kind is [`KeyEventKind::Press`] and the state is empty. Use [`with_kind`] and
    /// [`with_state`] to change them.
    ///
    /// [`with_kind`]: Self::with_kind
    /// [`with_state`]: Self::with_state
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
    ///
    /// let event = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    /// assert_eq!(event.kind, KeyEventKind::Press);
    /// ```
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press,
            state: KeyEventState::empty(),
        }
    }

    /// Creates a key event with the given code, modifiers and kind, and an empty state.
    pub const fn new_with_kind(
        code: KeyCode,
        modifiers: KeyModifiers,
        kind: KeyEventKind,
    ) -> KeyEvent {
        KeyEvent {
            code,
            modifiers,
            kind,
            state: KeyEventState::empty(),
        }
    }

    /// Creates a key event with every field given.
    pub const fn new_with_kind_and_state(
        code: KeyCode,
        modifiers: KeyModifiers,
        kind: KeyEventKind,
        state: KeyEventState,
    ) -> KeyEvent {
        KeyEvent {
            code,
            modifiers,
            kind,
            state,
        }
    }

    /// Returns this key event with its kind replaced.
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
    ///
    /// let event = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE).with_kind(KeyEventKind::Release);
    /// assert!(event.is_release());
    /// ```
    #[must_use]
    pub const fn with_kind(mut self, kind: KeyEventKind) -> KeyEvent {
        self.kind = kind;
        self
    }

    /// Returns this key event with its state replaced.
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{KeyCode, KeyEvent, KeyEventState, KeyModifiers};
    ///
    /// let event = KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE)
    ///     .with_state(KeyEventState::KEYPAD);
    /// assert!(event.state.contains(KeyEventState::KEYPAD));
    /// ```
    #[must_use]
    pub const fn with_state(mut self, state: KeyEventState) -> KeyEvent {
        self.state = state;
        self
    }

    // modifies the KeyEvent,
    // so that KeyModifiers::SHIFT is present iff
    // an uppercase char is present.
    fn normalize_case(mut self) -> KeyEvent {
        let c = match self.code {
            KeyCode::Char(c) => c,
            _ => return self,
        };

        if c.is_ascii_uppercase() {
            self.modifiers.insert(KeyModifiers::SHIFT);
        } else if self.modifiers.contains(KeyModifiers::SHIFT) {
            self.code = KeyCode::Char(c.to_ascii_uppercase())
        }
        self
    }

    /// Returns whether the key event is a press event.
    pub fn is_press(&self) -> bool {
        matches!(self.kind, KeyEventKind::Press)
    }

    /// Returns whether the key event is a release event.
    pub fn is_release(&self) -> bool {
        matches!(self.kind, KeyEventKind::Release)
    }

    /// Returns whether the key event is a repeat event.
    pub fn is_repeat(&self) -> bool {
        matches!(self.kind, KeyEventKind::Repeat)
    }
}

impl From<KeyCode> for KeyEvent {
    fn from(code: KeyCode) -> Self {
        KeyEvent {
            code,
            modifiers: KeyModifiers::empty(),
            kind: KeyEventKind::Press,
            state: KeyEventState::empty(),
        }
    }
}

impl PartialEq for KeyEvent {
    fn eq(&self, other: &KeyEvent) -> bool {
        let KeyEvent {
            code: lhs_code,
            modifiers: lhs_modifiers,
            kind: lhs_kind,
            state: lhs_state,
        } = self.normalize_case();
        let KeyEvent {
            code: rhs_code,
            modifiers: rhs_modifiers,
            kind: rhs_kind,
            state: rhs_state,
        } = other.normalize_case();
        (lhs_code == rhs_code)
            && (lhs_modifiers == rhs_modifiers)
            && (lhs_kind == rhs_kind)
            && (lhs_state == rhs_state)
    }
}

impl Eq for KeyEvent {}

impl PartialOrd for KeyEvent {
    fn partial_cmp(&self, other: &KeyEvent) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// Compares the case-normalized events, so that ordering agrees with `PartialEq`.
impl Ord for KeyEvent {
    fn cmp(&self, other: &KeyEvent) -> Ordering {
        let lhs = self.normalize_case();
        let rhs = other.normalize_case();
        let lhs = (lhs.code, lhs.modifiers, lhs.kind, lhs.state);
        let rhs = (rhs.code, rhs.modifiers, rhs.kind, rhs.state);
        lhs.cmp(&rhs)
    }
}

impl Hash for KeyEvent {
    fn hash<H: Hasher>(&self, hash_state: &mut H) {
        let KeyEvent {
            code,
            modifiers,
            kind,
            state,
        } = self.normalize_case();
        code.hash(hash_state);
        modifiers.hash(hash_state);
        kind.hash(hash_state);
        state.hash(hash_state);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    use rstest::rstest;

    use super::*;

    const UPPER_D: KeyEvent = KeyEvent::new(KeyCode::Char('D'), KeyModifiers::NONE);
    const LOWER_D: KeyEvent = KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE);
    const SHIFT_UPPER_D: KeyEvent = KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT);
    const SHIFT_LOWER_D: KeyEvent = KeyEvent::new(KeyCode::Char('d'), KeyModifiers::SHIFT);
    const CTRL_A: KeyEvent = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
    const B: KeyEvent = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE);
    const ENTER: KeyEvent = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    const SHIFT_ENTER: KeyEvent = KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT);
    const ENTER_RELEASE: KeyEvent = ENTER.with_kind(KeyEventKind::Release);
    const KEYPAD_ENTER: KeyEvent = ENTER.with_state(KeyEventState::KEYPAD);

    #[test]
    fn test_equality() {
        assert_eq!(SHIFT_LOWER_D, SHIFT_UPPER_D);
        assert_eq!(UPPER_D, SHIFT_UPPER_D);
    }

    #[test]
    fn test_hash() {
        let lowercase_d_with_shift_hash = {
            let mut hasher = DefaultHasher::new();
            SHIFT_LOWER_D.hash(&mut hasher);
            hasher.finish()
        };
        let uppercase_d_with_shift_hash = {
            let mut hasher = DefaultHasher::new();
            SHIFT_UPPER_D.hash(&mut hasher);
            hasher.finish()
        };
        let uppercase_d_hash = {
            let mut hasher = DefaultHasher::new();
            UPPER_D.hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(lowercase_d_with_shift_hash, uppercase_d_with_shift_hash);
        assert_eq!(uppercase_d_hash, uppercase_d_with_shift_hash);
    }

    #[rstest]
    #[case(UPPER_D, SHIFT_UPPER_D)]
    #[case(UPPER_D, SHIFT_LOWER_D)]
    #[case(SHIFT_UPPER_D, SHIFT_LOWER_D)]
    fn equal_key_events_order_as_equal(#[case] lhs: KeyEvent, #[case] rhs: KeyEvent) {
        assert_eq!(lhs, rhs);
        assert_eq!(lhs.cmp(&rhs), Ordering::Equal);
        assert_eq!(lhs.partial_cmp(&rhs), Some(Ordering::Equal));
    }

    #[rstest]
    #[case::case_without_shift(UPPER_D, LOWER_D)]
    #[case::code_before_modifiers(CTRL_A, B)]
    #[case::modifiers_before_kind(ENTER_RELEASE, SHIFT_ENTER)]
    #[case::kind_before_state(KEYPAD_ENTER, ENTER_RELEASE)]
    #[case::state_last(ENTER, KEYPAD_ENTER)]
    fn different_key_events_order_by_field(#[case] lesser: KeyEvent, #[case] greater: KeyEvent) {
        assert_ne!(lesser, greater);
        assert_eq!(lesser.cmp(&greater), Ordering::Less);
        assert_eq!(greater.cmp(&lesser), Ordering::Greater);
    }

    #[test]
    fn enum_variant_is() {
        assert!(KeyEventKind::Press.is_press());
        assert!(!KeyEventKind::Press.is_release());
    }
}
