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
/// Build one with:
///
/// - [`KeyEvent::ctrl`], [`KeyEvent::alt`] or [`KeyEvent::shift`] for one modifier, such as
///   `KeyEvent::ctrl('c')` or `KeyEvent::shift(KeyCode::Tab)`
/// - `From<char>` or `From<KeyCode>` for no modifiers, such as `'q'.into()`
/// - [`KeyEvent::new`] for any modifiers, which is also `const`
/// - [`KeyEvent::with_kind`] and [`KeyEvent::with_state`] to change the kind and state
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
///
/// # Shift and letter case
///
/// A key event reflects what the terminal sent, not exactly which keys were pressed. Most
/// terminals send Shift+`c` as the character `C`, so crossterm reports [`KeyCode::Char`] with the
/// typed character, and adds [`KeyModifiers::SHIFT`] to any uppercase letter. With Caps Lock on,
/// `c` is also sent as `C`, so it's reported the same way as Shift+`c`.
///
/// Equality and ordering ignore this difference for ASCII letters, so `Char('c')` with SHIFT equals
/// `Char('C')`. To match a key whether or not Shift is held, compare both cases:
///
/// ```
/// use crossterm::event::KeyEvent;
///
/// # let key = KeyEvent::from('C');
/// if key == KeyEvent::from('c') || key == KeyEvent::from('C') {
///     // ...
/// }
/// ```
///
/// [`KeyEvent::ctrl`], [`KeyEvent::alt`], [`KeyEvent::shift`] and `KeyEvent::from(char)` build key
/// presses in this form, with an empty [`state`](Self::state). `==` compares every field except
/// [`base_layout_code`](Self::base_layout_code), so such a key doesn't equal a release or repeat
/// event. With the kitty keyboard protocol enabled, it also doesn't equal a key pressed while Caps
/// Lock or Num Lock is on. To check for a shortcut, match the code and modifiers:
///
/// ```
/// use crossterm::event::{KeyCode, KeyEvent, KeyEventState, KeyModifiers};
///
/// # let key = KeyEvent::ctrl('c').with_state(KeyEventState::NUM_LOCK);
/// if key.is_press() && key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
///     // ...
/// }
/// ```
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
    /// The key at the same physical position on a standard PC-101 keyboard, independent of the
    /// active keyboard layout.
    ///
    /// This is what makes layout-independent shortcuts possible: with a Cyrillic layout active,
    /// the physical `C` key reports `KeyCode::Char('с')` in [`code`](Self::code) and
    /// `Some(KeyCode::Char('c'))` here, so an application can match `Ctrl+C` regardless of the
    /// layout the user types in.
    ///
    /// Only set if:
    /// - Unix: [`KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS`] has been enabled with
    ///   [`PushKeyboardEnhancementFlags`].
    /// - Windows: never, since crossterm reads input there through the legacy console API, where
    ///   [`PushKeyboardEnhancementFlags`] is not supported.
    ///
    /// Equality, ordering and hashing ignore this field, so that comparisons such as
    /// `event == KeyEvent::ctrl('c')` keep working once the enhancement is enabled.
    #[cfg_attr(feature = "serde", serde(default))]
    pub base_layout_code: Option<KeyCode>,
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
            base_layout_code: None,
        }
    }

    /// Creates a key press event for Ctrl plus a character or [`KeyCode`].
    ///
    /// Use a lowercase letter for the usual shortcut, such as `KeyEvent::ctrl('c')` for Ctrl-C. An
    /// uppercase letter adds Shift, so `KeyEvent::ctrl('C')` is Ctrl+Shift+C, which many Unix
    /// terminals send as plain Ctrl+c. For other combinations of modifiers, use [`KeyEvent::new`].
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    ///
    /// let key = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    /// assert_eq!(key, KeyEvent::ctrl('c'));
    ///
    /// let key = KeyEvent::new(KeyCode::Left, KeyModifiers::CONTROL);
    /// assert_eq!(key, KeyEvent::ctrl(KeyCode::Left));
    /// ```
    pub fn ctrl(code: impl Into<KeyCode>) -> KeyEvent {
        KeyEvent::new(code.into(), KeyModifiers::CONTROL).with_shift_applied()
    }

    /// Creates a key press event for Alt plus a character or [`KeyCode`].
    ///
    /// An uppercase letter adds Shift, so `KeyEvent::alt('X')` is Alt+Shift+X. For other
    /// combinations of modifiers, use [`KeyEvent::new`].
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    ///
    /// let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT);
    /// assert_eq!(key, KeyEvent::alt(KeyCode::Enter));
    /// ```
    pub fn alt(code: impl Into<KeyCode>) -> KeyEvent {
        KeyEvent::new(code.into(), KeyModifiers::ALT).with_shift_applied()
    }

    /// Creates a key press event for Shift plus a letter or [`KeyCode`].
    ///
    /// Letters become uppercase and [`KeyCode::Tab`] becomes [`KeyCode::BackTab`], which is how
    /// crossterm usually reports those keys.
    ///
    /// Don't use this for a symbol such as `!`. Which key types a symbol depends on the keyboard
    /// layout. Many terminals send the symbol without Shift, but Windows reports
    /// [`KeyModifiers::SHIFT`] with it. To work with both, check that the code is
    /// `KeyCode::Char('!')` without comparing modifiers.
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    ///
    /// assert_eq!(KeyEvent::shift('d'), KeyEvent::from('D'));
    ///
    /// let shift_tab = KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT);
    /// assert_eq!(KeyEvent::shift(KeyCode::Tab), shift_tab);
    /// ```
    pub fn shift(code: impl Into<KeyCode>) -> KeyEvent {
        KeyEvent::new(code.into(), KeyModifiers::SHIFT).with_shift_applied()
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
            base_layout_code: None,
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
            base_layout_code: None,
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

    /// Returns this key event with its base layout key replaced.
    ///
    /// See [`base_layout_code`](Self::base_layout_code). It takes no part in equality, so the
    /// result still compares equal to the event it was built from.
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    ///
    /// let event = KeyEvent::new(KeyCode::Char('с'), KeyModifiers::CONTROL)
    ///     .with_base_layout_code(Some(KeyCode::Char('c')));
    /// assert_eq!(event.base_layout_code, Some(KeyCode::Char('c')));
    /// assert_eq!(event, KeyEvent::new(KeyCode::Char('с'), KeyModifiers::CONTROL));
    /// ```
    #[must_use]
    pub const fn with_base_layout_code(mut self, base_layout_code: Option<KeyCode>) -> KeyEvent {
        self.base_layout_code = base_layout_code;
        self
    }

    // Makes the code and `KeyModifiers::SHIFT` agree, in the form the parsers usually report, so
    // that a constructed key equals the event crossterm reads. See "Shift and letter case" on
    // `KeyEvent`.
    //
    // Unlike `normalize_case`, this covers non-ASCII letters and Shift+Tab, which the parsers
    // report as `BackTab`.
    fn with_shift_applied(mut self) -> KeyEvent {
        let shift = self.modifiers.contains(KeyModifiers::SHIFT);
        match self.code {
            KeyCode::Char(c) if c.is_uppercase() => self.modifiers.insert(KeyModifiers::SHIFT),
            KeyCode::Char(c) if shift => {
                // Use the uppercase letter only when it's a single character. Some letters
                // uppercase to several characters (`'ß'` to "SS", `'ﬄ'` to "FFL"), which
                // `KeyCode::Char` can't hold. Keep the letter with SHIFT, as a terminal reports
                // the key when it doesn't send the shifted character. Shift+ß types `?` on a
                // German keyboard, so no key press produces "SS".
                let mut uppercase = c.to_uppercase();
                if let (Some(c), None) = (uppercase.next(), uppercase.next()) {
                    self.code = KeyCode::Char(c);
                }
            }
            KeyCode::Tab if shift => self.code = KeyCode::BackTab,
            _ => {}
        }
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

impl From<char> for KeyEvent {
    /// Creates a key press event for a character.
    ///
    /// An uppercase letter adds [`KeyModifiers::SHIFT`].
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    ///
    /// let key = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
    /// assert_eq!(key, 'q'.into());
    /// ```
    fn from(c: char) -> Self {
        KeyEvent::from(KeyCode::Char(c)).with_shift_applied()
    }
}

impl From<KeyCode> for KeyEvent {
    fn from(code: KeyCode) -> Self {
        KeyEvent {
            code,
            modifiers: KeyModifiers::empty(),
            kind: KeyEventKind::Press,
            state: KeyEventState::empty(),
            base_layout_code: None,
        }
    }
}

impl PartialEq for KeyEvent {
    fn eq(&self, other: &KeyEvent) -> bool {
        // `base_layout_code` is metadata about the same key press, not part of its identity:
        // including it would break `event == KeyEvent::new(...)` comparisons as soon as
        // `REPORT_ALTERNATE_KEYS` is enabled.
        let KeyEvent {
            code: lhs_code,
            modifiers: lhs_modifiers,
            kind: lhs_kind,
            state: lhs_state,
            base_layout_code: _,
        } = self.normalize_case();
        let KeyEvent {
            code: rhs_code,
            modifiers: rhs_modifiers,
            kind: rhs_kind,
            state: rhs_state,
            base_layout_code: _,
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

// Compares the case-normalized events, so that ordering agrees with `PartialEq`, which leaves out
// `base_layout_code` too.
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
        // Excluded for the same reason as in `PartialEq`, and to keep `Hash` consistent with it.
        let KeyEvent {
            code,
            modifiers,
            kind,
            state,
            base_layout_code: _,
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
    fn base_layout_code_is_not_compared() {
        let key = KeyEvent::ctrl('\u{441}');
        let with_base_layout_code = key.with_base_layout_code(Some(KeyCode::Char('c')));
        assert_eq!(with_base_layout_code, key);
        assert_eq!(with_base_layout_code.cmp(&key), Ordering::Equal);

        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        let mut with_base_layout_code_hasher = DefaultHasher::new();
        with_base_layout_code.hash(&mut with_base_layout_code_hasher);
        assert_eq!(with_base_layout_code_hasher.finish(), hasher.finish());
    }

    #[test]
    fn equality_compares_lock_state() {
        let with_num_lock = KeyEvent::ctrl('c').with_state(KeyEventState::NUM_LOCK);
        assert_ne!(with_num_lock, KeyEvent::ctrl('c'));
    }

    // These compare the fields, because `KeyEvent` equality ignores ASCII case differences.

    #[test]
    fn ctrl_accepts_char_and_key_code() {
        let ctrl_c = KeyEvent::ctrl('c');
        assert_eq!(ctrl_c.code, KeyCode::Char('c'));
        assert_eq!(ctrl_c.modifiers, KeyModifiers::CONTROL);
        assert_eq!(ctrl_c.kind, KeyEventKind::Press);
        assert_eq!(ctrl_c.state, KeyEventState::NONE);

        let ctrl_left = KeyEvent::ctrl(KeyCode::Left);
        assert_eq!(ctrl_left.code, KeyCode::Left);
        assert_eq!(ctrl_left.modifiers, KeyModifiers::CONTROL);
    }

    #[test]
    fn ctrl_uppercase_adds_shift() {
        let key = KeyEvent::ctrl('C');
        assert_eq!(key.code, KeyCode::Char('C'));
        assert_eq!(key.modifiers, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    }

    #[test]
    fn alt_uppercase_adds_shift() {
        let key = KeyEvent::alt('X');
        assert_eq!(key.code, KeyCode::Char('X'));
        assert_eq!(key.modifiers, KeyModifiers::ALT | KeyModifiers::SHIFT);
    }

    #[rstest]
    #[case('d', 'D')]
    #[case('D', 'D')]
    #[case('ž', 'Ž')]
    #[case::uppercase_is_two_characters('ß', 'ß')]
    fn shift_uppercases_letters(#[case] c: char, #[case] expected: char) {
        let key = KeyEvent::shift(c);
        assert_eq!(key.code, KeyCode::Char(expected));
        assert_eq!(key.modifiers, KeyModifiers::SHIFT);
    }

    #[test]
    fn shift_tab_is_back_tab() {
        let key = KeyEvent::shift(KeyCode::Tab);
        assert_eq!(key.code, KeyCode::BackTab);
        assert_eq!(key.modifiers, KeyModifiers::SHIFT);
    }

    #[rstest]
    #[case('q', KeyModifiers::NONE)]
    #[case('!', KeyModifiers::NONE)]
    #[case('Q', KeyModifiers::SHIFT)]
    #[case('Ž', KeyModifiers::SHIFT)]
    fn from_char_adds_shift_to_uppercase(#[case] c: char, #[case] modifiers: KeyModifiers) {
        let key = KeyEvent::from(c);
        assert_eq!(key.code, KeyCode::Char(c));
        assert_eq!(key.modifiers, modifiers);
    }

    #[test]
    fn enum_variant_is() {
        assert!(KeyEventKind::Press.is_press());
        assert!(!KeyEventKind::Press.is_release());
    }
}
