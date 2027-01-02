use crate::event::{Event, ReadOptions, internal::InternalEvent};

/// Interface for filtering an `InternalEvent`.
pub(crate) trait Filter: Send + Sync + 'static {
    /// Returns whether the given event fulfills the filter.
    fn eval(&self, event: &InternalEvent) -> bool;

    /// Returns whether to drop the given event, instead of keeping it for another filter.
    fn discards(&self, _event: &InternalEvent) -> bool {
        false
    }
}

#[cfg(unix)]
#[derive(Debug, Clone)]
pub(crate) struct CursorPositionFilter;

#[cfg(unix)]
impl Filter for CursorPositionFilter {
    fn eval(&self, event: &InternalEvent) -> bool {
        matches!(*event, InternalEvent::CursorPosition(_, _))
    }
}

#[cfg(unix)]
#[derive(Debug, Clone)]
pub(crate) struct KeyboardEnhancementFlagsFilter;

#[cfg(unix)]
impl Filter for KeyboardEnhancementFlagsFilter {
    fn eval(&self, event: &InternalEvent) -> bool {
        // This filter checks for either a KeyboardEnhancementFlags response or
        // a PrimaryDeviceAttributes response. If we receive the PrimaryDeviceAttributes
        // response but not KeyboardEnhancementFlags, the terminal does not support
        // progressive keyboard enhancement.
        matches!(
            *event,
            InternalEvent::KeyboardEnhancementFlags(_) | InternalEvent::PrimaryDeviceAttributes
        )
    }
}

#[cfg(unix)]
#[derive(Debug, Clone)]
pub(crate) struct PrimaryDeviceAttributesFilter;

#[cfg(unix)]
impl Filter for PrimaryDeviceAttributesFilter {
    fn eval(&self, event: &InternalEvent) -> bool {
        matches!(*event, InternalEvent::PrimaryDeviceAttributes)
    }
}

/// Matches the events to hand to the application.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct EventFilter(pub(crate) ReadOptions);

impl Filter for EventFilter {
    fn eval(&self, event: &InternalEvent) -> bool {
        #[cfg(unix)]
        if !matches!(event, InternalEvent::Event(_)) {
            return false;
        }

        !self.discards(event)
    }

    fn discards(&self, event: &InternalEvent) -> bool {
        !self.0.key_releases
            && matches!(event, InternalEvent::Event(Event::Key(key)) if key.is_release())
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::{
        super::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, ReadOptions},
        CursorPositionFilter, EventFilter, Filter, InternalEvent, KeyboardEnhancementFlagsFilter,
        PrimaryDeviceAttributesFilter,
    };

    #[derive(Debug, Clone)]
    pub(crate) struct InternalEventFilter;

    impl Filter for InternalEventFilter {
        fn eval(&self, _: &InternalEvent) -> bool {
            true
        }
    }

    #[test]
    fn test_cursor_position_filter_filters_cursor_position() {
        assert!(!CursorPositionFilter.eval(&InternalEvent::Event(Event::Resize(10, 10))));
        assert!(CursorPositionFilter.eval(&InternalEvent::CursorPosition(0, 0)));
    }

    #[test]
    fn test_keyboard_enhancement_status_filter_filters_keyboard_enhancement_status() {
        assert!(!KeyboardEnhancementFlagsFilter.eval(&InternalEvent::Event(Event::Resize(10, 10))));
        assert!(
            KeyboardEnhancementFlagsFilter.eval(&InternalEvent::KeyboardEnhancementFlags(
                crate::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            ))
        );
        assert!(KeyboardEnhancementFlagsFilter.eval(&InternalEvent::PrimaryDeviceAttributes));
    }

    #[test]
    fn test_primary_device_attributes_filter_filters_primary_device_attributes() {
        assert!(!PrimaryDeviceAttributesFilter.eval(&InternalEvent::Event(Event::Resize(10, 10))));
        assert!(PrimaryDeviceAttributesFilter.eval(&InternalEvent::PrimaryDeviceAttributes));
    }

    #[test]
    fn test_event_filter_filters_events() {
        assert!(EventFilter::default().eval(&InternalEvent::Event(Event::Resize(10, 10))));
        assert!(!EventFilter::default().eval(&InternalEvent::CursorPosition(0, 0)));
    }

    #[test]
    fn test_event_filter_discards_key_release_by_default() {
        let release = InternalEvent::Event(Event::Key(KeyEvent::new_with_kind(
            KeyCode::Enter,
            KeyModifiers::NONE,
            KeyEventKind::Release,
        )));

        assert!(!EventFilter::default().eval(&release));
        assert!(EventFilter::default().discards(&release));
    }

    #[test]
    fn test_event_filter_keeps_key_release_when_asked() {
        let release = InternalEvent::Event(Event::Key(KeyEvent::new_with_kind(
            KeyCode::Enter,
            KeyModifiers::NONE,
            KeyEventKind::Release,
        )));
        let filter = EventFilter(ReadOptions::with_key_releases());

        assert!(filter.eval(&release));
        assert!(!filter.discards(&release));
    }

    #[test]
    fn test_event_filter_filters_internal_events() {
        assert!(InternalEventFilter.eval(&InternalEvent::Event(Event::Resize(10, 10))));
        assert!(InternalEventFilter.eval(&InternalEvent::CursorPosition(0, 0)));
    }
}
