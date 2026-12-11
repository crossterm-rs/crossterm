use crossterm_winapi::{ControlKeyState, EventFlags, KeyEventRecord, ScreenBuffer};
use winapi::um::{
    wincon::{
        CAPSLOCK_ON, LEFT_ALT_PRESSED, LEFT_CTRL_PRESSED, RIGHT_ALT_PRESSED, RIGHT_CTRL_PRESSED,
        SHIFT_PRESSED,
    },
    winuser::{
        GetForegroundWindow, GetKeyboardLayout, GetWindowThreadProcessId, ToUnicodeEx, VK_BACK,
        VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F24, VK_HOME, VK_INSERT,
        VK_LEFT, VK_MENU, VK_NEXT, VK_NUMPAD0, VK_NUMPAD9, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
        VK_TAB, VK_UP,
    },
};

use crate::event::internal::InternalEvent;
use crate::event::sys::parse::parse_event_with_raw_mode;
use crate::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

#[derive(Default)]
pub struct MouseButtonsPressed {
    pub(crate) left: bool,
    pub(crate) right: bool,
    pub(crate) middle: bool,
}

pub(crate) fn handle_mouse_event(
    mouse_event: crossterm_winapi::MouseEvent,
    buttons_pressed: &MouseButtonsPressed,
) -> Option<Event> {
    if let Ok(Some(event)) = parse_mouse_event_record(&mouse_event, buttons_pressed) {
        return Some(Event::Mouse(event));
    }

    None
}

enum WindowsKeyEvent {
    KeyEvent(KeyEvent),
    Surrogate(u16),
}

pub(crate) fn handle_key_event(
    key_event: KeyEventRecord,
    surrogate_buffer: &mut Option<u16>,
) -> Option<Event> {
    let windows_key_event = parse_key_event_record(&key_event)?;
    match windows_key_event {
        WindowsKeyEvent::KeyEvent(key_event) => {
            // Discard any buffered surrogate value if another valid key event comes before the
            // next surrogate value.
            *surrogate_buffer = None;
            Some(Event::Key(key_event))
        }
        WindowsKeyEvent::Surrogate(new_surrogate) => {
            let ch = handle_surrogate(surrogate_buffer, new_surrogate)?;
            let modifiers = KeyModifiers::from(&key_event.control_key_state);
            let key_event = KeyEvent::new(KeyCode::Char(ch), modifiers);
            Some(Event::Key(key_event))
        }
    }
}

/// Parse a character-bearing key release from the Win32 side of VT input.
///
/// Character presses are decoded by the shared VT parser, whose control-character and uppercase
/// rules differ from the keyboard-layout-based Win32 fallback. Reuse those rules for releases so
/// a Ctrl+Shift character has matching Press and Release events. Alt-code records intentionally
/// remain on the legacy path.
pub(crate) fn handle_vt_key_release(
    key_event: KeyEventRecord,
    surrogate_buffer: &mut Option<u16>,
    raw_mode: bool,
) -> Option<Event> {
    if key_event.key_down
        || key_event.u_char == 0
        || KeyModifiers::from(&key_event.control_key_state).contains(KeyModifiers::ALT)
    {
        return handle_key_event(key_event, surrogate_buffer);
    }

    let ch = match key_event.u_char {
        surrogate @ 0xD800..=0xDFFF => handle_surrogate(surrogate_buffer, surrogate)?,
        scalar => std::char::from_u32(scalar as u32)?,
    };
    *surrogate_buffer = None;

    let mut encoded = [0u8; 4];
    let bytes = ch.encode_utf8(&mut encoded).as_bytes();
    let parsed = parse_event_with_raw_mode(bytes, false, raw_mode).ok()??;
    match parsed {
        InternalEvent::Event(Event::Key(mut event)) => {
            event.kind = KeyEventKind::Release;
            Some(Event::Key(event))
        }
        _ => None,
    }
}

/// Tracks the exact record sequence emitted by conhost for an Alt+numpad character. With VT input
/// enabled, conhost can emit the character once as a VT press and once more as a VK_PACKET-free
/// character record after the packet release. Suppress only that finite, ordered duplicate; any
/// mismatch or unrelated record clears the state immediately.
pub(crate) fn suppress_alt_numpad_duplicate(
    pending_character: &mut Option<u16>,
    virtual_key_code: u16,
    key_down: bool,
    unicode_character: u16,
    alt_pressed: bool,
) -> bool {
    const VK_PACKET: u16 = 0xE7;

    if !key_down && alt_pressed && unicode_character != 0 && virtual_key_code == VK_PACKET {
        *pending_character = Some(unicode_character);
        return false;
    }

    if key_down
        && unicode_character != 0
        && virtual_key_code == 0
        && pending_character.is_some_and(|pending| pending == unicode_character)
    {
        *pending_character = None;
        return true;
    }

    // A matching duplicate must be adjacent to the packet release. Any other record, including
    // Alt release, invalidates the candidate and must be delivered normally.
    if pending_character.is_some() {
        *pending_character = None;
    }
    false
}

fn handle_surrogate(surrogate_buffer: &mut Option<u16>, new_surrogate: u16) -> Option<char> {
    match *surrogate_buffer {
        Some(buffered_surrogate) => {
            *surrogate_buffer = None;
            std::char::decode_utf16([buffered_surrogate, new_surrogate])
                .next()
                .unwrap()
                .ok()
        }
        None => {
            *surrogate_buffer = Some(new_surrogate);
            None
        }
    }
}

impl From<&ControlKeyState> for KeyModifiers {
    fn from(state: &ControlKeyState) -> Self {
        let shift = state.has_state(SHIFT_PRESSED);
        let alt = state.has_state(LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED);
        let control = state.has_state(LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED);

        let mut modifier = KeyModifiers::empty();

        if shift {
            modifier |= KeyModifiers::SHIFT;
        }
        if control {
            modifier |= KeyModifiers::CONTROL;
        }
        if alt {
            modifier |= KeyModifiers::ALT;
        }

        modifier
    }
}

enum CharCase {
    LowerCase,
    UpperCase,
}

fn try_ensure_char_case(ch: char, desired_case: CharCase) -> char {
    match desired_case {
        CharCase::LowerCase if ch.is_uppercase() => {
            let mut iter = ch.to_lowercase();
            // Unwrap is safe; iterator yields one or more chars.
            let ch_lower = iter.next().unwrap();
            if iter.next().is_none() { ch_lower } else { ch }
        }
        CharCase::UpperCase if ch.is_lowercase() => {
            let mut iter = ch.to_uppercase();
            // Unwrap is safe; iterator yields one or more chars.
            let ch_upper = iter.next().unwrap();
            if iter.next().is_none() { ch_upper } else { ch }
        }
        _ => ch,
    }
}

// Attempts to return the character for a key event accounting for the user's keyboard layout.
// The returned character (if any) is capitalized (if applicable) based on shift and capslock state.
// Returns None if the key doesn't map to a character or if it is a dead key.
// We use the *currently* active keyboard layout (if it can be determined). This layout may not
// correspond to the keyboard layout that was active when the user typed their input, since console
// applications get their input asynchronously from the terminal. By the time a console application
// can process a key input, the user may have changed the active layout. In this case, the character
// returned might not correspond to what the user expects, but there is no way for a console
// application to know what the keyboard layout actually was for a key event, so this is our best
// effort. If a console application processes input in a timely fashion, then it is unlikely that a
// user has time to change their keyboard layout before a key event is processed.
fn get_char_for_key(key_event: &KeyEventRecord) -> Option<char> {
    let virtual_key_code = key_event.virtual_key_code as u32;
    let virtual_scan_code = key_event.virtual_scan_code as u32;
    let key_state = [0u8; 256];
    let mut utf16_buf = [0u16; 16];
    let dont_change_kernel_keyboard_state = 0x4;

    // Best-effort attempt at determining the currently active keyboard layout.
    // At the time of writing, this works for a console application running in Windows Terminal, but
    // doesn't work under a Conhost terminal. For Conhost, the window handle returned by
    // GetForegroundWindow() does not appear to actually be the foreground window which has the
    // keyboard layout associated with it (or perhaps it is, but also has special protection that
    // doesn't allow us to query it).
    // When this determination fails, the returned keyboard layout handle will be null, which is an
    // acceptable input for ToUnicodeEx, as that argument is optional. In this case ToUnicodeEx
    // appears to use the keyboard layout associated with the current thread, which will be the
    // layout that was inherited when the console application started (or possibly when the current
    // thread was spawned). This is then unfortunately not updated when the user changes their
    // keyboard layout in the terminal, but it's what we get.
    let active_keyboard_layout = unsafe {
        let foreground_window = GetForegroundWindow();
        let foreground_thread = GetWindowThreadProcessId(foreground_window, std::ptr::null_mut());
        GetKeyboardLayout(foreground_thread)
    };

    let ret = unsafe {
        ToUnicodeEx(
            virtual_key_code,
            virtual_scan_code,
            key_state.as_ptr(),
            utf16_buf.as_mut_ptr(),
            utf16_buf.len() as i32,
            dont_change_kernel_keyboard_state,
            active_keyboard_layout,
        )
    };

    // -1 indicates a dead key.
    // 0 indicates no character for this key.
    if ret < 1 {
        return None;
    }

    let mut ch_iter = std::char::decode_utf16(utf16_buf.into_iter().take(ret as usize));
    let mut ch = ch_iter.next()?.ok()?;
    if ch_iter.next().is_some() {
        // Key doesn't map to a single char.
        return None;
    }

    let is_shift_pressed = key_event.control_key_state.has_state(SHIFT_PRESSED);
    let is_capslock_on = key_event.control_key_state.has_state(CAPSLOCK_ON);
    let desired_case = if is_shift_pressed ^ is_capslock_on {
        CharCase::UpperCase
    } else {
        CharCase::LowerCase
    };
    ch = try_ensure_char_case(ch, desired_case);
    Some(ch)
}

fn parse_key_event_record(key_event: &KeyEventRecord) -> Option<WindowsKeyEvent> {
    let modifiers = KeyModifiers::from(&key_event.control_key_state);
    let virtual_key_code = key_event.virtual_key_code as i32;

    // An Alt key release that carries a u_char value completes an Alt code. The console also
    // delivers pasted characters that the keyboard layout cannot type this way. The character is
    // reported as a key press, because this record is the only one that carries it.
    // .NET does the same:
    // https://github.com/dotnet/runtime/blob/9efd510a2afa5a125e4d14c60d27a4ed585331a7/src/libraries/System.Console/src/System/ConsolePal.Windows.cs#L216-L221
    let is_alt_code = virtual_key_code == VK_MENU && !key_event.key_down && key_event.u_char != 0;
    if is_alt_code {
        let utf16 = key_event.u_char;
        match utf16 {
            surrogate @ 0xD800..=0xDFFF => {
                return Some(WindowsKeyEvent::Surrogate(surrogate));
            }
            unicode_scalar_value => {
                // Unwrap is safe: We tested for surrogate values above and those are the only
                // u16 values that are invalid when directly interpreted as unicode scalar
                // values.
                let ch = std::char::from_u32(unicode_scalar_value as u32).unwrap();
                let key_event = KeyEvent::new(KeyCode::Char(ch), modifiers);
                return Some(WindowsKeyEvent::KeyEvent(key_event));
            }
        }
    }

    // Don't generate events for numpad key presses when they're producing Alt codes.
    let is_numpad_numeric_key = (VK_NUMPAD0..=VK_NUMPAD9).contains(&virtual_key_code);
    let is_only_alt_modifier = modifiers.contains(KeyModifiers::ALT)
        && !modifiers.contains(KeyModifiers::SHIFT | KeyModifiers::CONTROL);
    if is_only_alt_modifier && is_numpad_numeric_key {
        return None;
    }

    let parse_result = match virtual_key_code {
        VK_SHIFT | VK_CONTROL | VK_MENU => None,
        VK_BACK => Some(KeyCode::Backspace),
        VK_ESCAPE => Some(KeyCode::Esc),
        // ConPTY passes on terminal replies and unrecognized escape sequences one character at a
        // time, without a virtual key.
        0 if key_event.u_char == 0x1b => Some(KeyCode::Esc),
        VK_RETURN => Some(KeyCode::Enter),
        VK_F1..=VK_F24 => Some(KeyCode::F((key_event.virtual_key_code - 111) as u8)),
        VK_LEFT => Some(KeyCode::Left),
        VK_UP => Some(KeyCode::Up),
        VK_RIGHT => Some(KeyCode::Right),
        VK_DOWN => Some(KeyCode::Down),
        VK_PRIOR => Some(KeyCode::PageUp),
        VK_NEXT => Some(KeyCode::PageDown),
        VK_HOME => Some(KeyCode::Home),
        VK_END => Some(KeyCode::End),
        VK_DELETE => Some(KeyCode::Delete),
        VK_INSERT => Some(KeyCode::Insert),
        VK_TAB if modifiers.contains(KeyModifiers::SHIFT) => Some(KeyCode::BackTab),
        VK_TAB => Some(KeyCode::Tab),
        _ => {
            let utf16 = key_event.u_char;
            match utf16 {
                0x00..=0x1f => {
                    // Some key combinations generate either no u_char value or generate control
                    // codes. To deliver back a KeyCode::Char(...) event we want to know which
                    // character the key normally maps to on the user's keyboard layout.
                    // The keys that intentionally generate control codes (ESC, ENTER, TAB, etc.)
                    // are handled by their virtual key codes above.
                    // Ctrl+letter is reported by its letter, so shortcuts work on any layout.
                    get_ctrl_letter(key_event)
                        .or_else(|| get_char_for_key(key_event))
                        .or_else(|| {
                            ctrl_space_fallback(key_event.virtual_key_code, utf16, modifiers)
                        })
                        .map(KeyCode::Char)
                }
                surrogate @ 0xD800..=0xDFFF => {
                    // The emoji panel and Windows Terminal paste send a press and a release for
                    // each UTF-16 code unit. Ignore the releases, otherwise each surrogate pairs
                    // with its own release and the character is lost.
                    if !key_event.key_down {
                        return None;
                    }
                    return Some(WindowsKeyEvent::Surrogate(surrogate));
                }
                unicode_scalar_value => {
                    // Unwrap is safe: We tested for surrogate values above and those are the only
                    // u16 values that are invalid when directly interpreted as unicode scalar
                    // values.
                    let ch = std::char::from_u32(unicode_scalar_value as u32).unwrap();
                    Some(KeyCode::Char(ch))
                }
            }
        }
    };

    if let Some(key_code) = parse_result {
        let kind = if key_event.key_down {
            KeyEventKind::Press
        } else {
            KeyEventKind::Release
        };
        let key_event = KeyEvent::new_with_kind(key_code, modifiers, kind);
        return Some(WindowsKeyEvent::KeyEvent(key_event));
    }

    None
}

/// Returns the ASCII letter for a Ctrl+letter key on any keyboard layout, or `None` for other keys.
///
/// Only Shift selects the uppercase letter. Caps Lock is ignored, as it is on Unix.
fn get_ctrl_letter(key_event: &KeyEventRecord) -> Option<char> {
    let modifiers = KeyModifiers::from(&key_event.control_key_state);
    // Windows reports AltGr as Ctrl+Alt, and AltGr types layout characters.
    if !modifiers.contains(KeyModifiers::CONTROL) || modifiers.contains(KeyModifiers::ALT) {
        return None;
    }

    let index = match (key_event.u_char, key_event.virtual_key_code) {
        // Ctrl+A to Ctrl+Z produce the control codes 0x01 to 0x1a.
        (control_code @ 0x01..=0x1a, _) => control_code - 0x01,
        // Some layouts, such as Armenian, produce no character for Ctrl+Shift+letter. The virtual
        // key codes 0x41 to 0x5a are the A to Z keys.
        (0x00, letter_key @ 0x41..=0x5a) => letter_key - 0x41,
        _ => return None,
    };
    let letter = char::from(b'a' + index as u8);
    if modifiers.contains(KeyModifiers::SHIFT) {
        Some(letter.to_ascii_uppercase())
    } else {
        Some(letter)
    }
}

/// The virtual key that ConPTY reports for NUL (Ctrl+Space) on some keyboard layouts.
///
/// ConPTY looks up the key for NUL with `VkKeyScanW(0)`, so the result depends on the layout. 0x40
/// is an unassigned virtual key, so `ToUnicodeEx` cannot translate it.
const VK_NUL_CONPTY: u16 = 0x40;

/// Maps a NUL key record from ConPTY to `' '`, as the Unix parser does for a NUL byte.
fn ctrl_space_fallback(
    virtual_key_code: u16,
    u_char: u16,
    modifiers: KeyModifiers,
) -> Option<char> {
    (virtual_key_code == VK_NUL_CONPTY && u_char == 0 && modifiers.contains(KeyModifiers::CONTROL))
        .then_some(' ')
}

// The 'y' position of a mouse event or resize event is not relative to the window but absolute to
// screen buffer. This means that when the mouse cursor is at the top left it will be x: 0, y: 2295
// (e.g. y = number of cells conting from the absolute buffer height) instead of relative x: 0, y: 0
// to the window.
pub fn parse_relative_y(y: i16) -> std::io::Result<i16> {
    let window_size = ScreenBuffer::current()?.info()?.terminal_window();
    Ok(y - window_size.top)
}

fn parse_mouse_event_record(
    event: &crossterm_winapi::MouseEvent,
    buttons_pressed: &MouseButtonsPressed,
) -> std::io::Result<Option<MouseEvent>> {
    let modifiers = KeyModifiers::from(&event.control_key_state);

    let xpos = event.mouse_position.x as u16;
    let ypos = parse_relative_y(event.mouse_position.y)? as u16;

    let button_state = event.button_state;

    let kind = match event.event_flags {
        EventFlags::PressOrRelease | EventFlags::DoubleClick => {
            if button_state.left_button() && !buttons_pressed.left {
                Some(MouseEventKind::Down(MouseButton::Left))
            } else if !button_state.left_button() && buttons_pressed.left {
                Some(MouseEventKind::Up(MouseButton::Left))
            } else if button_state.right_button() && !buttons_pressed.right {
                Some(MouseEventKind::Down(MouseButton::Right))
            } else if !button_state.right_button() && buttons_pressed.right {
                Some(MouseEventKind::Up(MouseButton::Right))
            } else if button_state.middle_button() && !buttons_pressed.middle {
                Some(MouseEventKind::Down(MouseButton::Middle))
            } else if !button_state.middle_button() && buttons_pressed.middle {
                Some(MouseEventKind::Up(MouseButton::Middle))
            } else {
                None
            }
        }
        EventFlags::MouseMoved => {
            let button = if button_state.right_button() {
                MouseButton::Right
            } else if button_state.middle_button() {
                MouseButton::Middle
            } else {
                MouseButton::Left
            };
            if button_state.release_button() {
                Some(MouseEventKind::Moved)
            } else {
                Some(MouseEventKind::Drag(button))
            }
        }
        EventFlags::MouseWheeled => {
            // Vertical scroll
            // from https://docs.microsoft.com/en-us/windows/console/mouse-event-record-str
            // if `button_state` is negative then the wheel was rotated backward, toward the user.
            if button_state.scroll_down() {
                Some(MouseEventKind::ScrollDown)
            } else if button_state.scroll_up() {
                Some(MouseEventKind::ScrollUp)
            } else {
                None
            }
        }
        EventFlags::MouseHwheeled => {
            if button_state.scroll_left() {
                Some(MouseEventKind::ScrollLeft)
            } else if button_state.scroll_right() {
                Some(MouseEventKind::ScrollRight)
            } else {
                None
            }
        }
        _ => None,
    };

    Ok(kind.map(|kind| MouseEvent {
        kind,
        column: xpos,
        row: ypos,
        modifiers,
    }))
}

#[cfg(test)]
mod tests {
    use crossterm_winapi::InputRecord;
    use rstest::rstest;
    use winapi::um::wincon::{INPUT_RECORD, KEY_EVENT};

    use super::*;

    #[test]
    fn pairs_pasted_surrogates_across_key_releases() {
        let mut buffer = None;
        for ch in ['𠀀', '😀', '🔵'] {
            let mut units = [0; 2];
            ch.encode_utf16(&mut units);
            let [high, low] = units;
            let records = [(high, true), (high, false), (low, true), (low, false)];
            let events = records
                .map(|(unit, down)| handle_key_event(key_record(0, unit, down), &mut buffer));
            let press = Event::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
            assert_eq!(events, [None, None, Some(press), None]);
        }
    }

    #[test]
    fn alt_code_character_is_a_key_press() {
        let event = handle_key_event(key_record(VK_MENU, '€' as u16, false), &mut None);
        let press = Event::Key(KeyEvent::new(KeyCode::Char('€'), KeyModifiers::NONE));
        assert_eq!(event, Some(press));
    }

    #[test]
    fn pairs_alt_code_surrogates_on_key_release() {
        let mut buffer = None;
        let events = [0xD83D, 0xDD35]
            .map(|unit| handle_key_event(key_record(VK_MENU, unit, false), &mut buffer));
        let press = Event::Key(KeyEvent::new(KeyCode::Char('🔵'), KeyModifiers::NONE));
        assert_eq!(events, [None, Some(press)]);
    }

    #[rstest]
    #[case(0x41, 0x01, LEFT_CTRL_PRESSED, 'a')]
    #[case(0x43, 0x03, LEFT_CTRL_PRESSED, 'c')]
    #[case(0x5a, 0x1a, LEFT_CTRL_PRESSED, 'z')]
    #[case(0x43, 0x03, RIGHT_CTRL_PRESSED, 'c')]
    #[case(0x43, 0x03, LEFT_CTRL_PRESSED | SHIFT_PRESSED, 'C')]
    #[case(0x43, 0x03, LEFT_CTRL_PRESSED | CAPSLOCK_ON, 'c')]
    #[case(0x43, 0x03, LEFT_CTRL_PRESSED | SHIFT_PRESSED | CAPSLOCK_ON, 'C')]
    #[case::synthesized_without_a_key(0, 0x03, LEFT_CTRL_PRESSED, 'c')]
    #[case::armenian_ctrl_shift(0x43, 0, LEFT_CTRL_PRESSED | SHIFT_PRESSED, 'C')]
    #[case::no_character_first_key(0x41, 0, LEFT_CTRL_PRESSED | CAPSLOCK_ON, 'a')]
    #[case::no_character_last_key(0x5a, 0, LEFT_CTRL_PRESSED | CAPSLOCK_ON, 'z')]
    #[case::cyrillic_character(0x43, 'с' as u16, LEFT_CTRL_PRESSED, 'с')]
    #[case::polish_alt_gr_character(0x41, 'ą' as u16, LEFT_CTRL_PRESSED | RIGHT_ALT_PRESSED, 'ą')]
    fn ctrl_key_reports_character(
        #[case] virtual_key_code: i32,
        #[case] unit: u16,
        #[case] control_key_state: u32,
        #[case] expected: char,
        #[values(true, false)] key_down: bool,
    ) {
        let record = key_record_with_state(virtual_key_code, unit, key_down, control_key_state);
        let modifiers = KeyModifiers::from(&record.control_key_state);
        let Some(Event::Key(event)) = handle_key_event(record, &mut None) else {
            panic!("expected a key event");
        };
        // `KeyEvent` equality ignores the letter's case when Shift is held, so compare the fields.
        assert_eq!(event.code, KeyCode::Char(expected));
        assert_eq!(event.modifiers, modifiers);
        assert_eq!(event.is_press(), key_down);
    }

    #[test]
    fn alt_gr_control_code_uses_the_layout() {
        // Virtual key 0 has no character in any layout, so the layout lookup finds nothing.
        let state = LEFT_CTRL_PRESSED | RIGHT_ALT_PRESSED;
        let event = handle_key_event(key_record_with_state(0, 0x03, true, state), &mut None);
        assert_eq!(event, None);
    }

    #[test]
    fn ctrl_space_without_char_maps_to_space() {
        let ctrl = KeyModifiers::CONTROL;
        assert_eq!(ctrl_space_fallback(0x40, 0, ctrl), Some(' '));
        assert_eq!(ctrl_space_fallback(0x40, 0, KeyModifiers::NONE), None);
        assert_eq!(ctrl_space_fallback(0x20, 0, ctrl), None);
        assert_eq!(ctrl_space_fallback(0x41, 0, ctrl), None);
        assert_eq!(ctrl_space_fallback(0x40, 1, ctrl), None);
    }

    #[test]
    fn conpty_nul_key_record_parses_as_ctrl_space() {
        let record = key_record_with_state(0x40, 0, true, LEFT_CTRL_PRESSED);
        let press = Event::Key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL));
        assert_eq!(handle_key_event(record, &mut None), Some(press));
    }

    #[test]
    fn escape_sequence_without_virtual_keys_keeps_its_escape() {
        let codes = "\x1b[13;2u".encode_utf16().map(|unit| {
            match handle_key_event(key_record(0, unit, true), &mut None) {
                Some(Event::Key(event)) => event.code,
                event => panic!("expected a key event, got {event:?}"),
            }
        });
        let expected = [KeyCode::Esc]
            .into_iter()
            .chain("[13;2u".chars().map(KeyCode::Char));
        assert!(codes.eq(expected));
    }

    #[test]
    fn alt_numpad_duplicate_requires_adjacent_matching_records() {
        let mut pending = None;
        assert!(!suppress_alt_numpad_duplicate(
            &mut pending,
            0xE7,
            false,
            0x00E9,
            true
        ));
        assert!(suppress_alt_numpad_duplicate(
            &mut pending,
            0,
            true,
            0x00E9,
            false
        ));
        assert_eq!(pending, None);
    }

    #[test]
    fn alt_numpad_duplicate_clears_on_mismatch() {
        let mut pending = None;
        assert!(!suppress_alt_numpad_duplicate(
            &mut pending,
            0xE7,
            false,
            0x00E9,
            true
        ));
        assert!(!suppress_alt_numpad_duplicate(
            &mut pending,
            0,
            true,
            b'x' as u16,
            true
        ));
        assert_eq!(pending, None);
        assert!(!suppress_alt_numpad_duplicate(
            &mut pending,
            0,
            true,
            0x00E9,
            true
        ));
    }

    #[test]
    fn standalone_vt_character_is_never_suppressed() {
        let mut pending = None;
        assert!(!suppress_alt_numpad_duplicate(
            &mut pending,
            0,
            true,
            b'a' as u16,
            true
        ));
    }

    #[test]
    fn alt_numpad_trace_matches_conhost_records() {
        let mut pending = None;
        // ESC down and the first VT character have no ALT state in conhost's trace.
        assert!(!suppress_alt_numpad_duplicate(
            &mut pending,
            0x1B,
            true,
            0x1B,
            false
        ));
        assert!(!suppress_alt_numpad_duplicate(
            &mut pending,
            0,
            true,
            0x00E9,
            false
        ));
        // The VK_PACKET release carries ALT and arms the exact-character candidate.
        assert!(!suppress_alt_numpad_duplicate(
            &mut pending,
            0xE7,
            false,
            0x00E9,
            true
        ));
        // The duplicate character has no ALT state and is the only suppressed record.
        assert!(suppress_alt_numpad_duplicate(
            &mut pending,
            0,
            true,
            0x00E9,
            false
        ));
        // Alt release is a normal record after the candidate has been consumed.
        assert!(!suppress_alt_numpad_duplicate(
            &mut pending,
            0x12,
            false,
            0,
            false
        ));
    }

    #[test]
    fn vt_release_inputs_follow_shared_parser_semantics() {
        let cases = [
            (
                b"\x01".as_slice(),
                true,
                KeyCode::Char('a'),
                KeyModifiers::CONTROL,
            ),
            (
                b"A".as_slice(),
                true,
                KeyCode::Char('A'),
                KeyModifiers::SHIFT,
            ),
            (
                b"\r".as_slice(),
                true,
                KeyCode::Enter,
                KeyModifiers::empty(),
            ),
            (b"\t".as_slice(), true, KeyCode::Tab, KeyModifiers::empty()),
            (
                b"\n".as_slice(),
                false,
                KeyCode::Enter,
                KeyModifiers::empty(),
            ),
            (
                b"\n".as_slice(),
                true,
                KeyCode::Char('j'),
                KeyModifiers::CONTROL,
            ),
            (
                b"\x1B".as_slice(),
                true,
                KeyCode::Esc,
                KeyModifiers::empty(),
            ),
        ];

        for (bytes, raw_mode, code, modifiers) in cases {
            assert_eq!(
                parse_event_with_raw_mode(bytes, false, raw_mode).unwrap(),
                Some(InternalEvent::Event(Event::Key(KeyEvent::new(
                    code, modifiers
                ))))
            );
        }
    }

    fn key_record(virtual_key_code: i32, unit: u16, key_down: bool) -> KeyEventRecord {
        key_record_with_state(virtual_key_code, unit, key_down, 0)
    }

    fn key_record_with_state(
        virtual_key_code: i32,
        unit: u16,
        key_down: bool,
        control_key_state: u32,
    ) -> KeyEventRecord {
        // `ControlKeyState` has no public constructor, so convert an `INPUT_RECORD` instead.
        // SAFETY: `INPUT_RECORD` contains only integers and unions of integer records.
        let mut record: INPUT_RECORD = unsafe { std::mem::zeroed() };
        record.EventType = KEY_EVENT;
        // SAFETY: `EventType` selects the `KeyEvent` member of the union.
        unsafe { record.Event.KeyEvent_mut() }.dwControlKeyState = control_key_state;
        let InputRecord::KeyEvent(key) = InputRecord::from(record) else {
            panic!("expected a key input record");
        };
        KeyEventRecord {
            virtual_key_code: virtual_key_code as u16,
            u_char: unit,
            key_down,
            repeat_count: 1,
            ..key
        }
    }
}
