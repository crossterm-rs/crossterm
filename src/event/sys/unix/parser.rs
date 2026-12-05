//! Incremental input parser shared by the Unix event sources.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::event::{
    Event, KeyCode, KeyModifiers, internal::InternalEvent, sys::unix::parse::parse_event,
};

/// Starts a bracketed paste, which lasts until `ESC [ 201 ~`.
const BRACKETED_PASTE_START: &[u8] = b"\x1B[200~";

const INITIAL_BUFFER_CAPACITY: usize = 256;

/// The most capacity the buffer keeps between sequences. A bracketed paste grows it to the size
/// of the paste, and it would otherwise stay that large for the rest of the process.
const MAX_RETAINED_BUFFER_CAPACITY: usize = 64 * 1024;

// Following `Parser` structure exists for two reasons:
//
//  * mimic anes Parser interface
//  * move the advancing, parsing, ... stuff out of the `try_read` method
//
#[derive(Debug)]
pub(crate) struct Parser {
    buffer: Vec<u8>,
    internal_events: VecDeque<InternalEvent>,
    /// When the last input arrived.
    last_input: Instant,
}

impl Default for Parser {
    fn default() -> Self {
        Parser {
            // This buffer is used for -> 1 <- ANSI escape sequence. Are we
            // aware of any ANSI escape sequence that is bigger? Can we make
            // it smaller?
            //
            // Probably not worth spending more time on this as "there's a plan"
            // to use the anes crate parser.
            buffer: Vec::with_capacity(INITIAL_BUFFER_CAPACITY),
            // TTY_BUFFER_SIZE is 1_024 bytes. How many ANSI escape sequences can
            // fit? What is an average sequence length? Let's guess here
            // and say that the average ANSI escape sequence length is 8 bytes. Thus
            // the buffer size should be 1024/8=128 to avoid additional allocations
            // when processing large amounts of data.
            //
            // There's no need to make it bigger, because when you look at the `try_read`
            // method implementation, all events are consumed before the next TTY_BUFFER
            // is processed -> events pushed.
            internal_events: VecDeque::with_capacity(128),
            last_input: Instant::now(),
        }
    }
}

impl Parser {
    /// Parses `buffer`, which arrived at `now`. `more` says whether more input is already
    /// waiting to be read.
    pub(crate) fn advance(&mut self, buffer: &[u8], more: bool, now: Instant) {
        self.last_input = now;
        self.parse(buffer, more);
    }

    /// When the sequence being held, if any, is read as keys if no more input arrives.
    ///
    /// An incomplete UTF-8 character never expires, because it spells no key. Neither does a
    /// bracketed paste, which may pause for longer over a slow link, nor the start of one
    /// (`ESC [ 2 0`), which is too long to be keys typed with Alt.
    pub(crate) fn escape_deadline(&self, timeout: Option<Duration>) -> Option<Instant> {
        let pasting = self.buffer.starts_with(BRACKETED_PASTE_START)
            || (self.buffer.len() >= 4 && BRACKETED_PASTE_START.starts_with(&self.buffer));
        if self.buffer.first() != Some(&b'\x1B') || pasting {
            return None;
        }
        Some(self.last_input + timeout?)
    }

    /// Reads the sequence being held as keys if its deadline has passed by `now`.
    pub(crate) fn expire(&mut self, now: Instant, timeout: Option<Duration>) {
        if self
            .escape_deadline(timeout)
            .is_some_and(|deadline| deadline <= now)
        {
            self.flush();
        }
    }

    fn parse(&mut self, buffer: &[u8], more: bool) {
        for (idx, byte) in buffer.iter().enumerate() {
            let more = idx + 1 < buffer.len() || more;

            if *byte == b'\x1B' && self.escape_ends_held_sequence() {
                self.flush();
                self.clear_buffer();
            }
            self.buffer.push(*byte);

            match parse_event(&self.buffer, more) {
                Ok(Some(ie)) => {
                    self.internal_events.push_back(ie);
                    self.clear_buffer();
                }
                Ok(None) => {
                    // Event can't be parsed, because we don't have enough bytes for
                    // the current sequence. Keep the buffer and process next bytes.
                }
                Err(_) => {
                    // Event can't be parsed (not enough parameters, parameter is not a number,
                    // ...). Clear the buffer and continue with another
                    // sequence.
                    self.clear_buffer();
                }
            }
        }
    }

    /// Whether an escape arriving now can't belong to the sequence being held, so it starts the
    /// next one and the held bytes were keys.
    fn escape_ends_held_sequence(&self) -> bool {
        match self.buffer.as_slice() {
            // `ESC ESC` is Esc.
            [] | [b'\x1B'] => false,
            // A bracketed paste holds anything until its end marker.
            held if held.starts_with(BRACKETED_PASTE_START) => false,
            // CSI, SS3, or Alt plus an incomplete UTF-8 character.
            [b'\x1B', b'[' | b'O' | 0x80.., ..] => true,
            [b'\x1B', ..] => false,
            // An incomplete UTF-8 character.
            _ => true,
        }
    }

    /// Reads the bytes being held as the keys they spell: `ESC` becomes Esc, or Alt plus the
    /// next key, and the bytes after that are parsed again on their own.
    fn flush(&mut self) {
        let held = std::mem::replace(
            &mut self.buffer,
            Vec::with_capacity(INITIAL_BUFFER_CAPACITY),
        );
        let rest = match held.as_slice() {
            [b'\x1B', next, rest @ ..] if next.is_ascii_graphic() => {
                if let Ok(Some(InternalEvent::Event(Event::Key(mut key)))) =
                    parse_event(&[*next], false)
                {
                    key.modifiers |= KeyModifiers::ALT;
                    self.internal_events
                        .push_back(InternalEvent::Event(Event::Key(key)));
                }
                rest
            }
            [b'\x1B', rest @ ..] => {
                self.internal_events
                    .push_back(InternalEvent::Event(Event::Key(KeyCode::Esc.into())));
                rest
            }
            // An incomplete UTF-8 character, which spells no key.
            _ => &[],
        };
        self.parse(rest, false);
    }

    fn clear_buffer(&mut self) {
        self.buffer.clear();
        if self.buffer.capacity() > MAX_RETAINED_BUFFER_CAPACITY {
            self.buffer.shrink_to(INITIAL_BUFFER_CAPACITY);
        }
    }
}

impl Iterator for Parser {
    type Item = InternalEvent;

    fn next(&mut self) -> Option<Self::Item> {
        self.internal_events.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::Parser;
    use crate::event::{
        Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
        internal::InternalEvent,
    };

    fn key(code: KeyCode, modifiers: KeyModifiers) -> InternalEvent {
        InternalEvent::Event(Event::Key(KeyEvent::new(code, modifiers)))
    }

    #[test]
    fn an_escape_inside_an_incomplete_sequence_starts_the_next_one() {
        let (alt, none) = (KeyModifiers::ALT, KeyModifiers::NONE);
        let cases: &[(&[u8], &[InternalEvent])] = &[
            // Alt+[, then an arrow key.
            (
                b"\x1B[\x1B[A",
                &[key(KeyCode::Char('['), alt), key(KeyCode::Up, none)],
            ),
            (
                b"\x1B[1;\x1B[B",
                &[
                    key(KeyCode::Char('['), alt),
                    key(KeyCode::Char('1'), none),
                    key(KeyCode::Char(';'), none),
                    key(KeyCode::Down, none),
                ],
            ),
            (
                b"\x1BO\x1B[C",
                &[
                    key(KeyCode::Char('O'), alt | KeyModifiers::SHIFT),
                    key(KeyCode::Right, none),
                ],
            ),
            // A broken UTF-8 character.
            (b"\xC3\x1B[D", &[key(KeyCode::Left, none)]),
            // Alt plus a broken UTF-8 character.
            (
                b"\x1B\xC3\x1B[A",
                &[key(KeyCode::Esc, none), key(KeyCode::Up, none)],
            ),
            // Alt+[, then Esc.
            (
                b"\x1B[\x1B",
                &[key(KeyCode::Char('['), alt), key(KeyCode::Esc, none)],
            ),
        ];
        for (input, expected) in cases {
            let mut parser = Parser::default();
            parser.advance(input, false, Instant::now());
            assert_eq!(parser.collect::<Vec<_>>(), *expected, "{input:?}");
        }
    }

    enum Step {
        /// Input arrives, with nothing more pending.
        Read(&'static [u8]),
        /// This many milliseconds pass without input.
        Wait(u64),
    }

    /// Runs `steps` against a parser with the given escape timeout, on a simulated clock.
    fn run(timeout: Option<Duration>, steps: &[Step]) -> Vec<InternalEvent> {
        let mut parser = Parser::default();
        let mut now = Instant::now();
        for step in steps {
            match step {
                Step::Read(bytes) => parser.advance(bytes, false, now),
                Step::Wait(ms) => {
                    now += Duration::from_millis(*ms);
                    parser.expire(now, timeout);
                }
            }
        }
        parser.collect()
    }

    #[test]
    fn a_stalled_sequence_is_read_as_keys_after_the_escape_timeout() {
        use Step::*;
        let (alt, none, shift) = (KeyModifiers::ALT, KeyModifiers::NONE, KeyModifiers::SHIFT);
        let alt_bracket = key(KeyCode::Char('['), alt);
        let alt_o = key(KeyCode::Char('O'), alt | shift);
        #[rustfmt::skip]
        let cases: Vec<(&str, Vec<Step>, Vec<InternalEvent>)> = vec![
            ("a lone escape doesn't wait", vec![Read(b"\x1B")], vec![key(KeyCode::Esc, none)]),
            ("completed in time", vec![Read(b"\x1B["), Wait(49), Read(b"A")], vec![key(KeyCode::Up, none)]),
            ("completed too late", vec![Read(b"\x1B["), Wait(50), Read(b"A")], vec![alt_bracket.clone(), key(KeyCode::Char('A'), shift)]),
            ("each byte restarts the timeout", vec![Read(b"\x1B["), Wait(40), Read(b"1"), Wait(40), Read(b"~")], vec![key(KeyCode::Home, none)]),
            ("bytes after Alt+[ are parsed again", vec![Read(b"\x1B[1"), Wait(50)], vec![alt_bracket.clone(), key(KeyCode::Char('1'), none)]),
            ("SS3", vec![Read(b"\x1BO"), Wait(50)], vec![alt_o.clone()]),
            ("a sequence after an escape keeps its own timeout", vec![Read(b"\x1B[\x1BO"), Wait(50)], vec![alt_bracket.clone(), alt_o]),
            ("Alt with incomplete UTF-8", vec![Read(b"\x1B\xC3"), Wait(50), Read(b"\xA9")], vec![key(KeyCode::Esc, none), key(KeyCode::Char('é'), none)]),
            ("incomplete UTF-8 waits", vec![Read(b"\xC3"), Wait(1000), Read(b"\xA9")], vec![key(KeyCode::Char('é'), none)]),
            ("too short to be a paste", vec![Read(b"\x1B[2"), Wait(50)], vec![alt_bracket, key(KeyCode::Char('2'), none)]),
            #[cfg(feature = "bracketed-paste")]
            ("a paste pauses", vec![Read(b"\x1B[200~ab"), Wait(1000), Read(b"cd\x1B[201~")], vec![paste("abcd")]),
            #[cfg(feature = "bracketed-paste")]
            ("a paste's start pauses", vec![Read(b"\x1B[20"), Wait(1000), Read(b"0~ab\x1B[201~")], vec![paste("ab")]),
            #[cfg(feature = "bracketed-paste")]
            ("a paste's end pauses", vec![Read(b"\x1B[200~ab\x1B[2"), Wait(1000), Read(b"01~")], vec![paste("ab")]),
        ];
        for (name, steps, expected) in cases {
            assert_eq!(
                run(Some(Duration::from_millis(50)), &steps),
                expected,
                "{name}"
            );
        }
        assert_eq!(
            run(None, &[Read(b"\x1B["), Wait(3_600_000)]),
            vec![],
            "no timeout"
        );
    }

    #[cfg(feature = "bracketed-paste")]
    fn paste(text: &str) -> InternalEvent {
        InternalEvent::Event(Event::Paste(text.into()))
    }

    /// Input in the shapes a terminal sends it, each with the event it decodes to.
    fn corpus() -> Vec<(&'static [u8], Option<InternalEvent>)> {
        let key = |code, modifiers| {
            Some(InternalEvent::Event(Event::Key(KeyEvent::new(
                code, modifiers,
            ))))
        };
        let mut corpus = vec![
            (&b"a"[..], key(KeyCode::Char('a'), KeyModifiers::NONE)),
            ("é".as_bytes(), key(KeyCode::Char('é'), KeyModifiers::NONE)),
            (
                "😀".as_bytes(),
                key(KeyCode::Char('😀'), KeyModifiers::NONE),
            ),
            (b"\r", key(KeyCode::Enter, KeyModifiers::NONE)),
            (b"\x1Bb", key(KeyCode::Char('b'), KeyModifiers::ALT)),
            (b"\x1B[A", key(KeyCode::Up, KeyModifiers::NONE)),
            (b"\x1BOP", key(KeyCode::F(1), KeyModifiers::NONE)),
            (b"\x1B[1;5C", key(KeyCode::Right, KeyModifiers::CONTROL)),
            (b"\x1B[3~", key(KeyCode::Delete, KeyModifiers::NONE)),
            (
                b"\x1B[97;5u",
                key(KeyCode::Char('a'), KeyModifiers::CONTROL),
            ),
            (
                b"\x1B[<0;10;20M",
                Some(InternalEvent::Event(Event::Mouse(MouseEvent::new(
                    MouseEventKind::Down(MouseButton::Left),
                    9,
                    19,
                    KeyModifiers::NONE,
                )))),
            ),
            (b"\x1B[I", Some(InternalEvent::Event(Event::FocusGained))),
            (b"\x1B[12;40R", Some(InternalEvent::CursorPosition(39, 11))),
            // Malformed: dropped, without swallowing what follows.
            (b"\x1B[1;x", None),
        ];
        #[cfg(feature = "bracketed-paste")]
        corpus.push((
            b"\x1B[200~pa\x1B[Aste\x1B[201~",
            Some(InternalEvent::Event(Event::Paste("pa\x1B[Aste".into()))),
        ));
        corpus.push((b"z", key(KeyCode::Char('z'), KeyModifiers::NONE)));
        corpus
    }

    /// Parses `input` as separate reads, cut at `cuts`, with nothing more pending after each.
    fn read_in_pieces(input: &[u8], cuts: &[usize]) -> Vec<InternalEvent> {
        let mut parser = Parser::default();
        let mut start = 0;
        for &end in cuts.iter().chain([&input.len()]) {
            parser.advance(&input[start..end], false, Instant::now());
            start = end;
        }
        parser.collect()
    }

    #[test]
    fn events_do_not_depend_on_how_input_is_split_into_reads() {
        let corpus = corpus();
        let input: Vec<u8> = corpus
            .iter()
            .flat_map(|(bytes, _)| *bytes)
            .copied()
            .collect();
        let expected: Vec<_> = corpus
            .iter()
            .filter_map(|(_, event)| event.clone())
            .collect();

        // A read that ends right after the ESC that starts a sequence is a lone Esc key: the
        // bytes can't tell the two apart.
        let mut ambiguous = vec![];
        let mut start = 0;
        for (bytes, _) in &corpus {
            if bytes.len() > 1 && bytes[0] == b'\x1B' {
                ambiguous.push(start + 1);
            }
            start += bytes.len();
        }

        assert_eq!(read_in_pieces(&input, &[]), expected);
        for first in (1..input.len()).filter(|cut| !ambiguous.contains(cut)) {
            for second in (first..input.len()).filter(|cut| !ambiguous.contains(cut)) {
                assert_eq!(
                    read_in_pieces(&input, &[first, second]),
                    expected,
                    "reads cut at {first} and {second}"
                );
            }
        }
    }

    #[test]
    #[cfg(feature = "bracketed-paste")]
    fn a_large_paste_does_not_stay_allocated() {
        let mut parser = Parser::default();
        parser.advance(b"\x1B[200~", true, Instant::now());
        for _ in 0..1024 {
            parser.advance(&[b'x'; 1024], true, Instant::now());
        }
        parser.advance(b"\x1B[201~", false, Instant::now());

        assert!(matches!(
            parser.next(),
            Some(InternalEvent::Event(Event::Paste(text))) if text.len() == 1024 * 1024
        ));
        assert!(parser.buffer.capacity() <= super::MAX_RETAINED_BUFFER_CAPACITY);
    }
}
