//! Writes control sequences that contain values only known at run time.
//!
//! A full screen app can write a few of these for every cell of every frame, so this code is
//! written for speed where that makes a measurable difference. It replaces
//! `write!(f, csi!("{}m"), ..)`, which is slow for two separate reasons:
//!
//! - It passes each literal and each argument to the writer separately. Setting two RGB colors made
//!   17 writes, and `Stdout` takes a lock and looks for a newline in each of them.
//! - It calls each argument's `Display` implementation through a function pointer, with a
//!   `dyn Write` to write to, which generally prevents inlining. Formatting an integer also has to
//!   handle options that are never used here, such as width, fill and sign.
//!
//! This table shows the CPU cycles taken to write a command to `Stdout`. The rows after "This
//! module" each undo one choice and keep the others. The last column is for a whole frame of
//! Ratatui's `colors-rgb` example, which sets two RGB colors for each of about 9,000 cells:
//!
//! |                                         | `SetColors` (RGB) | `MoveTo` | App frame |
//! | --------------------------------------- | ----------------: | -------: | --------: |
//! | `write!` with `csi!`                    |               960 |      264 |     13.0M |
//! | This module                             |               156 |       72 |      5.0M |
//! | Writing each part without [`CsiBuffer`] |              1133 |      308 |     13.1M |
//! | Formatting numbers with `write!`        |               389 |      128 |      6.8M |
//! | No `#[inline]`                          |               295 |      102 |      6.0M |
//! | Using a `String` as the buffer          |               263 |      166 |      6.0M |
//! | Using the default `write_char`          |               157 |       72 |      5.8M |
//! | Checking that the buffer is UTF-8       |               165 |       89 |      5.3M |
//!
//! The choices depend on each other. For example, leaving out the buffer makes RGB colors slower
//! than `write!` did, because each digit then becomes its own write.
//!
//! Measure changes in an app as well as on their own. What the compiler inlines depends on the code
//! around it, so a choice can make no difference to a command on its own and still matter in an
//! app, as the default `write_char` does.
//!
//! These were measured on an M2 Max. Treat them as relative costs, and measure again before relying
//! on them.

use std::fmt::{self, Write};

/// Writes a control sequence made of `parts`, as in `write_csi!(f, row, ";", column, "H")`.
///
/// Use this instead of `write!(f, csi!("{};{}H"), row, column)`. It collects the parts in a buffer
/// on the stack and passes them to the writer all at once. See the [module docs](self) for why that
/// is faster.
macro_rules! write_csi {
    ($f:expr, $($part:expr),+ $(,)?) => {{
        let mut sequence = $crate::csi::CsiBuffer::new();
        $crate::csi::write_parts!(&mut sequence, $($part),+)?;
        $f.write_str(sequence.as_str())
    }};
}
pub(crate) use write_csi;

/// Writes `parts` in order, as in `write_parts!(f, "2;", r, ";", g, ";", b)`.
///
/// Use this for a fragment of a control sequence, such as a color. It doesn't add the introducer.
macro_rules! write_parts {
    ($f:expr, $($part:expr),+ $(,)?) => {{
        let f = $f;
        $( $crate::csi::CsiPart::write_to(&$part, f)?; )+
        std::fmt::Result::Ok(())
    }};
}
pub(crate) use write_parts;

/// A value that can be part of a control sequence.
///
/// This is used instead of `Display` because `write_to` is generic over the writer. The compiler
/// can see exactly what is being called, so it can inline the parts into the command.
///
/// It doesn't always choose to, so the implementations for small values are marked `#[inline]`.
pub trait CsiPart {
    fn write_to(&self, f: &mut impl Write) -> fmt::Result;
}

impl CsiPart for &str {
    #[inline]
    fn write_to(&self, f: &mut impl Write) -> fmt::Result {
        f.write_str(self)
    }
}

impl CsiPart for u8 {
    #[inline]
    fn write_to(&self, f: &mut impl Write) -> fmt::Result {
        u16::from(*self).write_to(f)
    }
}

impl CsiPart for u16 {
    /// Writes the digits from most to least significant, without leading zeros.
    ///
    /// This does the same as `write!(f, "{self}")`, which makes setting two RGB colors take 2.5
    /// times as long because it can't be inlined and handles formatting options.
    ///
    /// Looking up `u8` values in a table of 256 strings avoids the arithmetic, but was about 20%
    /// slower. The likely reason is that copying a string whose length isn't known until run time
    /// costs more than storing up to three bytes.
    ///
    /// This is `#[inline(always)]` because the compiler is close to its limit for inlining this.
    /// With only `#[inline]`, unrelated changes such as the size of [`CsiBuffer`] decided whether
    /// it was inlined, and setting two RGB colors took up to 70% longer when it wasn't.
    #[inline(always)]
    fn write_to(&self, f: &mut impl Write) -> fmt::Result {
        for power in [10_000, 1_000, 100, 10] {
            if *self >= power {
                f.write_char(char::from(b'0' + (self / power % 10) as u8))?;
            }
        }
        f.write_char(char::from(b'0' + (self % 10) as u8))
    }
}

/// Holds one control sequence so that it can be written all at once.
///
/// This is an array on the stack rather than a `String` because allocating adds about 100 cycles to
/// every command. The size of the array makes little difference: 64 bytes is less than 5% slower.
///
/// Writing a sequence that is longer than the array panics.
///
/// The methods need `#[inline]` because commands are generic, so they are compiled in the crate
/// that uses them. That crate can't inline these methods otherwise, as they aren't generic.
pub struct CsiBuffer {
    bytes: [u8; Self::CAPACITY],
    len: usize,
}

impl CsiBuffer {
    /// The longest sequence sets two RGB colors.
    const CAPACITY: usize = "\x1B[38;2;255;255;255;48;2;255;255;255m".len();

    /// Creates a buffer that starts with the control sequence introducer.
    #[inline]
    pub fn new() -> Self {
        let mut bytes = [0; Self::CAPACITY];
        bytes[..2].copy_from_slice(b"\x1B[");
        Self { bytes, len: 2 }
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        let bytes = &self.bytes[..self.len];
        debug_assert!(std::str::from_utf8(bytes).is_ok());
        // SAFETY: `bytes` and `len` are private, and only change by appending a whole `&str` or a
        // `char` that was checked to be ASCII, so the contents are always valid UTF-8.
        //
        // Checking again has to read the whole sequence, which adds about 25% to the cost of moving
        // the cursor and 6% to setting two RGB colors.
        unsafe { std::str::from_utf8_unchecked(bytes) }
    }
}

impl Write for CsiBuffer {
    #[inline]
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes[self.len..][..text.len()].copy_from_slice(text.as_bytes());
        self.len += text.len();
        Ok(())
    }

    /// Stores an ASCII character as a single byte.
    ///
    /// This is only here for speed, as it is called for every digit. The default implementation
    /// encodes `c` as UTF-8 and then copies it as a string of unknown length, which made a frame of
    /// an app that sets many RGB colors take about 15% longer.
    #[inline]
    fn write_char(&mut self, c: char) -> fmt::Result {
        // `as_str` relies on this for soundness, so it has to be checked in release builds too.
        assert!(c.is_ascii(), "control sequences are ASCII");
        self.bytes[self.len] = c as u8;
        self.len += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::Command;
    use crate::cursor::MoveTo;
    use crate::style::{Attribute, SetAttribute};

    #[rstest]
    #[case(0, "0")]
    #[case(9, "9")]
    #[case(10, "10")]
    #[case(999, "999")]
    #[case(1_000, "1000")]
    #[case(10_203, "10203")]
    #[case(65_535, "65535")]
    fn formats_u16(#[case] value: u16, #[case] expected: &str) {
        let mut digits = String::new();
        value.write_to(&mut digits).unwrap();
        assert_eq!(digits, expected);
    }

    #[test]
    #[should_panic(expected = "control sequences are ASCII")]
    fn rejects_non_ascii_char() {
        let _ = CsiBuffer::new().write_char('é');
    }

    #[test]
    fn fits_two_longest_colors() {
        use crate::style::{Color, Colored};

        let white = Color::Rgb {
            r: 255,
            g: 255,
            b: 255,
        };
        let mut writes = Writes::default();
        let write = |f: &mut Writes| -> fmt::Result {
            write_csi!(
                f,
                Colored::ForegroundColor(white),
                ";",
                Colored::BackgroundColor(white),
                "m"
            )
        };
        write(&mut writes).unwrap();
        assert_eq!(writes.0, ["\x1B[38;2;255;255;255;48;2;255;255;255m"]);
    }

    #[rstest]
    #[case::two_numbers(MoveTo(9, 99), "\x1B[100;10H")]
    #[case::attribute(SetAttribute(Attribute::Bold), "\x1B[1m")]
    #[case::sub_parameter(SetAttribute(Attribute::Undercurled), "\x1B[4:3m")]
    fn commands_make_a_single_write(#[case] command: impl Command, #[case] expected: &str) {
        let mut writes = Writes::default();
        command.write_ansi(&mut writes).unwrap();
        assert_eq!(writes.0, [expected]);
    }

    /// Records each write separately.
    #[derive(Default)]
    struct Writes(Vec<String>);

    impl fmt::Write for Writes {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.0.push(text.to_string());
            Ok(())
        }
    }
}
