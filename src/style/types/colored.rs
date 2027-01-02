use parking_lot::Once;
use std::fmt::{self, Formatter};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::csi::{CsiPart, write_parts};
use crate::style::{Color, parse_next_u8};

/// Represents a foreground or background color.
///
/// This can be converted to a [Colors](struct.Colors.html) by calling `into()` and applied
/// using the [SetColors](struct.SetColors.html) command.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Hash)]
pub enum Colored {
    /// A foreground color.
    ForegroundColor(Color),
    /// A background color.
    BackgroundColor(Color),
    /// An underline color.
    /// Important: doesn't work on windows 10 or lower.
    UnderlineColor(Color),
}

static ANSI_COLOR_DISABLED: AtomicBool = AtomicBool::new(false);
static INITIALIZER: Once = Once::new();

impl Colored {
    /// Parse an ANSI foreground or background color.
    /// This is the string that would appear within an `ESC [ <str> m` escape sequence, as found in
    /// various configuration files.
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::style::{
    ///     Color,
    ///     Colored::{self, BackgroundColor, ForegroundColor},
    /// };
    ///
    /// assert_eq!(
    ///     Colored::parse_ansi("38;5;0"),
    ///     Some(ForegroundColor(Color::Black))
    /// );
    /// assert_eq!(
    ///     Colored::parse_ansi("38;5;26"),
    ///     Some(ForegroundColor(Color::AnsiValue(26)))
    /// );
    /// assert_eq!(
    ///     Colored::parse_ansi("48;2;50;60;70"),
    ///     Some(BackgroundColor(Color::Rgb {
    ///         r: 50,
    ///         g: 60,
    ///         b: 70
    ///     }))
    /// );
    /// assert_eq!(
    ///     Colored::parse_ansi("49"),
    ///     Some(BackgroundColor(Color::Reset))
    /// );
    /// assert_eq!(Colored::parse_ansi("invalid color"), None);
    /// ```
    ///
    /// Currently, 3/4 bit color values aren't supported so return `None`.
    ///
    /// See also: [`Color::parse_ansi`].
    pub fn parse_ansi(ansi: &str) -> Option<Self> {
        use Colored::{BackgroundColor, ForegroundColor, UnderlineColor};

        // Accept ITU-T T.416 colon-separated subparameters for SGR 58
        // (`58:5:<n>` and `58:2:[<id>]:<r>:<g>:<b>`).
        if let Some(rest) = ansi.strip_prefix("58:") {
            if let Some(rgb) = rest.strip_prefix("2:") {
                let mut values = rgb.split(':');
                // Color space ID is optional and normally empty (`58:2::r:g:b`).
                values.next()?;
                let r = parse_next_u8(&mut values)?;
                let g = parse_next_u8(&mut values)?;
                let b = parse_next_u8(&mut values)?;
                if values.next().is_some() {
                    return None;
                }
                return Some(UnderlineColor(Color::Rgb { r, g, b }));
            }
            return Color::parse_ansi_iter(&mut rest.split(':')).map(UnderlineColor);
        }

        let values = &mut ansi.split(';');

        let output = match parse_next_u8(values)? {
            38 => return Color::parse_ansi_iter(values).map(ForegroundColor),
            48 => return Color::parse_ansi_iter(values).map(BackgroundColor),
            58 => return Color::parse_ansi_iter(values).map(UnderlineColor),

            39 => ForegroundColor(Color::Reset),
            49 => BackgroundColor(Color::Reset),
            59 => UnderlineColor(Color::Reset),

            _ => return None,
        };

        if values.next().is_some() {
            return None;
        }

        Some(output)
    }

    /// Checks whether ansi color sequences are disabled by setting of NO_COLOR
    /// in environment as per <https://no-color.org/>
    pub fn ansi_color_disabled() -> bool {
        !std::env::var("NO_COLOR")
            .unwrap_or("".to_string())
            .is_empty()
    }

    pub fn ansi_color_disabled_memoized() -> bool {
        INITIALIZER.call_once(|| {
            ANSI_COLOR_DISABLED.store(Self::ansi_color_disabled(), Ordering::SeqCst);
        });

        ANSI_COLOR_DISABLED.load(Ordering::SeqCst)
    }

    pub fn set_ansi_color_disabled(val: bool) {
        // Force the one-time initializer to run.
        _ = Self::ansi_color_disabled_memoized();
        ANSI_COLOR_DISABLED.store(val, Ordering::SeqCst);
    }
}

impl fmt::Display for Colored {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if Self::ansi_color_disabled_memoized() {
            return Ok(());
        }
        self.write_to(f)
    }
}

/// Doesn't check `NO_COLOR`, so commands have to check it before they write a color.
///
/// They need to anyway, to avoid writing a sequence with no parameters. Checking again here adds
/// about 35% to the cost of setting two RGB colors.
impl CsiPart for Colored {
    fn write_to(&self, f: &mut impl fmt::Write) -> fmt::Result {
        let color;

        match *self {
            Colored::ForegroundColor(new_color) => {
                if new_color == Color::Reset {
                    return f.write_str("39");
                } else {
                    f.write_str("38;")?;
                    color = new_color;
                }
            }
            Colored::BackgroundColor(new_color) => {
                if new_color == Color::Reset {
                    return f.write_str("49");
                } else {
                    f.write_str("48;")?;
                    color = new_color;
                }
            }
            Colored::UnderlineColor(new_color) => {
                // Use ITU-T T.416 colon-separated subparameters for SGR 58 so terminals like
                // Windows Terminal don't misinterpret `;5;` / `;2;` / `;0` as SGR blink/faint/reset.
                return match new_color {
                    Color::Reset => f.write_str("59"),
                    Color::Black => f.write_str("58:5:0"),
                    Color::DarkGrey => f.write_str("58:5:8"),
                    Color::Red => f.write_str("58:5:9"),
                    Color::DarkRed => f.write_str("58:5:1"),
                    Color::Green => f.write_str("58:5:10"),
                    Color::DarkGreen => f.write_str("58:5:2"),
                    Color::Yellow => f.write_str("58:5:11"),
                    Color::DarkYellow => f.write_str("58:5:3"),
                    Color::Blue => f.write_str("58:5:12"),
                    Color::DarkBlue => f.write_str("58:5:4"),
                    Color::Magenta => f.write_str("58:5:13"),
                    Color::DarkMagenta => f.write_str("58:5:5"),
                    Color::Cyan => f.write_str("58:5:14"),
                    Color::DarkCyan => f.write_str("58:5:6"),
                    Color::White => f.write_str("58:5:15"),
                    Color::Grey => f.write_str("58:5:7"),
                    Color::Rgb { r, g, b } => write_parts!(f, "58:2::", r, ":", g, ":", b),
                    Color::AnsiValue(val) => write_parts!(f, "58:5:", val),
                };
            }
        }

        match color {
            Color::Black => f.write_str("5;0"),
            Color::DarkGrey => f.write_str("5;8"),
            Color::Red => f.write_str("5;9"),
            Color::DarkRed => f.write_str("5;1"),
            Color::Green => f.write_str("5;10"),
            Color::DarkGreen => f.write_str("5;2"),
            Color::Yellow => f.write_str("5;11"),
            Color::DarkYellow => f.write_str("5;3"),
            Color::Blue => f.write_str("5;12"),
            Color::DarkBlue => f.write_str("5;4"),
            Color::Magenta => f.write_str("5;13"),
            Color::DarkMagenta => f.write_str("5;5"),
            Color::Cyan => f.write_str("5;14"),
            Color::DarkCyan => f.write_str("5;6"),
            Color::White => f.write_str("5;15"),
            Color::Grey => f.write_str("5;7"),
            Color::Rgb { r, g, b } => write_parts!(f, "2;", r, ";", g, ";", b),
            Color::AnsiValue(val) => write_parts!(f, "5;", val),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serial_test::serial;

    use super::*;
    use Color::*;
    use Colored::*;

    // Tests that format colors share the process-wide `ANSI_COLOR_DISABLED` flag, so run them one at
    // a time.

    #[rstest]
    #[case(ForegroundColor(Reset), "39")]
    #[case(BackgroundColor(Reset), "49")]
    #[case(UnderlineColor(Reset), "59")]
    #[case(ForegroundColor(Black), "38;5;0")]
    #[case(ForegroundColor(DarkRed), "38;5;1")]
    #[case(ForegroundColor(DarkGreen), "38;5;2")]
    #[case(ForegroundColor(DarkYellow), "38;5;3")]
    #[case(ForegroundColor(DarkBlue), "38;5;4")]
    #[case(ForegroundColor(DarkMagenta), "38;5;5")]
    #[case(ForegroundColor(DarkCyan), "38;5;6")]
    #[case(ForegroundColor(Grey), "38;5;7")]
    #[case(ForegroundColor(DarkGrey), "38;5;8")]
    #[case(ForegroundColor(Red), "38;5;9")]
    #[case(ForegroundColor(Green), "38;5;10")]
    #[case(ForegroundColor(Yellow), "38;5;11")]
    #[case(ForegroundColor(Blue), "38;5;12")]
    #[case(ForegroundColor(Magenta), "38;5;13")]
    #[case(ForegroundColor(Cyan), "38;5;14")]
    #[case(ForegroundColor(White), "38;5;15")]
    #[case(ForegroundColor(AnsiValue(16)), "38;5;16")]
    #[case(ForegroundColor(AnsiValue(255)), "38;5;255")]
    #[case(ForegroundColor(Rgb { r: 0, g: 12, b: 255 }), "38;2;0;12;255")]
    #[case(BackgroundColor(Red), "48;5;9")]
    #[case(BackgroundColor(AnsiValue(255)), "48;5;255")]
    #[case(BackgroundColor(Rgb { r: 1, g: 2, b: 3 }), "48;2;1;2;3")]
    #[case(UnderlineColor(Red), "58:5:9")]
    #[case(UnderlineColor(AnsiValue(255)), "58:5:255")]
    #[case(UnderlineColor(Rgb { r: 1, g: 2, b: 3 }), "58:2::1:2:3")]
    #[serial(ansi_color)]
    fn formats_and_parses_ansi(#[case] colored: Colored, #[case] ansi: &str) {
        Colored::set_ansi_color_disabled(false);
        assert_eq!(colored.to_string(), ansi);
        assert_eq!(Colored::parse_ansi(ansi), Some(colored));
    }

    #[rstest]
    #[case(UnderlineColor(Red), "58;5;9")]
    #[case(UnderlineColor(AnsiValue(255)), "58;5;255")]
    #[case(UnderlineColor(Rgb { r: 1, g: 2, b: 3 }), "58;2;1;2;3")]
    fn parses_legacy_semicolon_underline_color(#[case] colored: Colored, #[case] ansi: &str) {
        assert_eq!(Colored::parse_ansi(ansi), Some(colored));
    }

    #[rstest]
    #[case(ForegroundColor(Red))]
    #[case(BackgroundColor(Rgb { r: 1, g: 2, b: 3 }))]
    #[case(ForegroundColor(Reset))]
    #[serial(ansi_color)]
    fn formats_nothing_when_color_is_disabled(#[case] colored: Colored) {
        Colored::set_ansi_color_disabled(true);
        let formatted = colored.to_string();
        Colored::set_ansi_color_disabled(false);
        assert_eq!(formatted, "");
    }

    #[rstest]
    #[case::empty("")]
    #[case::one_separator(";")]
    #[case::two_separators(";;")]
    #[case::reset_all("0")]
    #[case::bold("1")]
    #[case::font("12")]
    #[case::bright_bg("100")]
    #[case::code_out_of_range("100048949345")]
    #[case::fg_reset_trailing_separator("39;")]
    #[case::bg_reset_trailing_separator("49;")]
    #[case::fg_reset_extra_value("39;2")]
    #[case::bg_reset_extra_value("49;2")]
    #[case::fg_missing_color_type("38")]
    #[case::fg_empty_color_type("38;")]
    #[case::fg_unknown_color_type("38;0")]
    #[case::fg_indexed_missing_value("38;5")]
    #[case::fg_named_trailing_separator("38;5;0;")]
    #[case::fg_named_extra_value("38;5;0;2")]
    #[case::fg_indexed_trailing_separator("38;5;80;")]
    #[case::fg_indexed_extra_value("38;5;80;2")]
    #[case::fg_indexed_out_of_range("38;5;257")]
    #[case::fg_rgb_missing_values("38;2")]
    #[case::fg_rgb_empty_red("38;2;")]
    #[case::fg_rgb_missing_green("38;2;0")]
    #[case::fg_rgb_missing_blue("38;2;0;2")]
    #[case::fg_rgb_blue_out_of_range("38;2;0;2;257")]
    #[case::fg_rgb_trailing_separator("38;2;0;2;25;")]
    #[case::fg_rgb_extra_value("38;2;0;2;25;3")]
    #[case::bg_missing_color_type("48")]
    #[case::bg_empty_color_type("48;")]
    #[case::bg_unknown_color_type("48;0")]
    #[case::bg_indexed_missing_value("48;5")]
    #[case::bg_named_trailing_separator("48;5;0;")]
    #[case::bg_named_extra_value("48;5;0;2")]
    #[case::bg_indexed_trailing_separator("48;5;80;")]
    #[case::bg_indexed_extra_value("48;5;80;2")]
    #[case::bg_indexed_out_of_range("48;5;257")]
    #[case::bg_rgb_missing_values("48;2")]
    #[case::bg_rgb_empty_red("48;2;")]
    #[case::bg_rgb_missing_green("48;2;0")]
    #[case::bg_rgb_missing_blue("48;2;0;2")]
    #[case::bg_rgb_blue_out_of_range("48;2;0;2;257")]
    #[case::bg_rgb_trailing_separator("48;2;0;2;25;")]
    #[case::bg_rgb_extra_value("48;2;0;2;25;3")]
    #[case::ul_colon_missing_color_type("58:")]
    #[case::ul_colon_unknown_color_type("58:0")]
    #[case::ul_colon_indexed_missing_value("58:5")]
    #[case::ul_colon_indexed_extra_value("58:5:9:2")]
    #[case::ul_colon_rgb_missing_colorspace("58:2:1:2:3")]
    #[case::ul_colon_rgb_missing_blue("58:2::1:2")]
    #[case::ul_colon_rgb_extra_value("58:2::1:2:3:4")]
    #[case::ul_colon_rgb_out_of_range("58:2::1:2:257")]
    fn test_parse_invalid_ansi_color(#[case] ansi: &str) {
        assert_eq!(Colored::parse_ansi(ansi), None);
    }

    #[rstest]
    #[case(Some("1"), true)]
    #[case(Some("XXX"), true)]
    #[case(Some(""), false)]
    #[case(None, false)]
    fn test_no_color(#[case] value: Option<&str>, #[case] disabled: bool) {
        temp_env::with_var("NO_COLOR", value, || {
            assert_eq!(Colored::ansi_color_disabled(), disabled);
        });
    }
}
