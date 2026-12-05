use super::KeyModifiers;

/// Represents a mouse event.
///
/// Build one with [`MouseEvent::new`]. More fields may be added in minor releases, so struct
/// literals and exhaustive patterns are not available outside crossterm.
///
/// # Platform-specific Notes
///
/// ## Mouse Buttons
///
/// Some platforms/terminals do not report mouse button for the
/// `MouseEventKind::Up` and `MouseEventKind::Drag` events. `MouseButton::Left`
/// is returned if we don't know which button was used.
///
/// ## Key Modifiers
///
/// Some platforms/terminals does not report all key modifiers
/// combinations for all mouse event types. For example - macOS reports
/// `Ctrl` + left mouse button click as a right mouse button click.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, PartialOrd, Ord, PartialEq, Eq, Clone, Copy, Hash)]
#[non_exhaustive]
pub struct MouseEvent {
    /// The kind of mouse event that was caused.
    pub kind: MouseEventKind,
    /// The column that the event occurred on. Always a cell, even when the terminal reports
    /// pixels; see [`MouseEvent::pixel_offset`] for the position inside it.
    pub column: u16,
    /// The row that the event occurred on. Always a cell, like `column`.
    pub row: u16,
    /// The key modifiers active when the event occurred.
    pub modifiers: KeyModifiers,
    /// Where the pointer is inside its cell, in pixels from the cell's top-left corner `(x, y)`.
    ///
    /// Use it for precision a cell can't give: smooth dragging, hit-testing half-cell or
    /// block-element graphics, pointer velocity. `x` is less than the cell width and `y` less
    /// than the cell height. `None` unless the terminal reported the position in pixels, which
    /// it does after [`EnablePixelMouse`](super::EnablePixelMouse).
    #[cfg_attr(feature = "serde", serde(default))]
    pub pixel_offset: Option<(u16, u16)>,
}

impl MouseEvent {
    /// Creates a mouse event.
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    ///
    /// let event = MouseEvent::new(MouseEventKind::Down(MouseButton::Left), 3, 7, KeyModifiers::NONE);
    /// assert_eq!((event.column, event.row), (3, 7));
    /// ```
    pub const fn new(
        kind: MouseEventKind,
        column: u16,
        row: u16,
        modifiers: KeyModifiers,
    ) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers,
            pixel_offset: None,
        }
    }

    /// Returns the event with the pointer at pixel `(x, y)` inside its cell; see
    /// [`MouseEvent::pixel_offset`]. For building events, for example in tests.
    ///
    /// ```
    /// use crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};
    ///
    /// let event = MouseEvent::new(MouseEventKind::Moved, 3, 7, KeyModifiers::NONE)
    ///     .with_pixel_offset(4, 15);
    /// // With 10x20 pixel cells, the pointer is 40% across and 75% down cell (3, 7).
    /// let (x, y) = event.pixel_offset.unwrap();
    /// assert_eq!((x as f32 / 10.0, y as f32 / 20.0), (0.4, 0.75));
    /// ```
    #[must_use]
    pub const fn with_pixel_offset(mut self, x: u16, y: u16) -> MouseEvent {
        self.pixel_offset = Some((x, y));
        self
    }
}

/// A mouse event kind.
///
/// # Platform-specific Notes
///
/// ## Mouse Buttons
///
/// Some platforms/terminals do not report mouse button for the
/// `MouseEventKind::Up` and `MouseEventKind::Drag` events. `MouseButton::Left`
/// is returned if we don't know which button was used.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, PartialOrd, Ord, PartialEq, Eq, Clone, Copy, Hash)]
#[non_exhaustive]
pub enum MouseEventKind {
    /// Pressed mouse button. Contains the button that was pressed.
    Down(MouseButton),
    /// Released mouse button. Contains the button that was released.
    Up(MouseButton),
    /// Moved the mouse cursor while pressing the contained mouse button.
    Drag(MouseButton),
    /// Moved the mouse cursor while not pressing a mouse button.
    Moved,
    /// Scrolled mouse wheel downwards (towards the user).
    ScrollDown,
    /// Scrolled mouse wheel upwards (away from the user).
    ScrollUp,
    /// Scrolled mouse wheel left (mostly on a laptop touchpad).
    ScrollLeft,
    /// Scrolled mouse wheel right (mostly on a laptop touchpad).
    ScrollRight,
}

impl MouseEventKind {
    /// Returns the mouse button connected with the event.
    ///
    /// This will return `Some(MouseButton)` for `Down`, `Up`, and `Drag` events.
    /// For other events, like `Moved` or `Scroll...`, it returns `None`.
    pub fn button(&self) -> Option<MouseButton> {
        match self {
            MouseEventKind::Down(button)
            | MouseEventKind::Up(button)
            | MouseEventKind::Drag(button) => Some(*button),
            _ => None,
        }
    }
}

impl_is_variant! {
    MouseEventKind {
        Down(..) => is_down,
        Up(..) => is_up,
        Drag(..) => is_drag,
        Moved => is_moved,
        ScrollDown => is_scroll_down,
        ScrollUp => is_scroll_up,
        ScrollLeft => is_scroll_left,
        ScrollRight => is_scroll_right,
    }
}

/// Represents a mouse button.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, PartialOrd, Ord, PartialEq, Eq, Clone, Copy, Hash)]
#[non_exhaustive]
pub enum MouseButton {
    /// Left mouse button.
    Left,
    /// Right mouse button.
    Right,
    /// Middle mouse button.
    Middle,
}

impl_is_variant! {
    MouseButton {
        Left => is_left,
        Right => is_right,
        Middle => is_middle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_variant_is() {
        let mouse_kind = MouseEventKind::Down(MouseButton::Left);
        assert!(mouse_kind.is_down());
        assert!(!mouse_kind.is_up());

        assert!(MouseButton::Left.is_left());
        assert!(!MouseButton::Left.is_right());
    }

    #[test]
    fn event_button() {
        let event = MouseEventKind::Down(MouseButton::Left);
        assert_eq!(event.button(), Some(MouseButton::Left));

        let event = MouseEventKind::Up(MouseButton::Right);
        assert_eq!(event.button(), Some(MouseButton::Right));

        let event = MouseEventKind::Drag(MouseButton::Middle);
        assert_eq!(event.button(), Some(MouseButton::Middle));

        let event = MouseEventKind::Moved;
        assert_eq!(event.button(), None);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn pixel_offset_serde() {
        let event = MouseEvent::new(MouseEventKind::Moved, 1, 2, KeyModifiers::NONE);
        for event in [event, event.with_pixel_offset(3, 4)] {
            let json = serde_json::to_value(event).unwrap();
            assert_eq!(serde_json::from_value::<MouseEvent>(json).unwrap(), event);
        }

        // Events serialized before the field existed still load.
        let mut json = serde_json::to_value(event).unwrap();
        json.as_object_mut()
            .unwrap()
            .remove("pixel_offset")
            .unwrap();
        assert_eq!(serde_json::from_value::<MouseEvent>(json).unwrap(), event);
    }
}
