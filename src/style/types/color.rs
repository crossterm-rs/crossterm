use std::{
    convert::{AsRef, TryFrom},
    str::FromStr,
};

#[cfg(feature = "serde")]
use std::fmt;

/// Represents a color.
///
/// # Platform-specific Notes
///
/// The following list of 16 base colors are available for almost all terminals (Windows 7 and 8
/// included).
///
/// | Light      | Dark          |
/// | :--------- | :------------ |
/// | `DarkGrey` | `Black`       |
/// | `Red`      | `DarkRed`     |
/// | `Green`    | `DarkGreen`   |
/// | `Yellow`   | `DarkYellow`  |
/// | `Blue`     | `DarkBlue`    |
/// | `Magenta`  | `DarkMagenta` |
/// | `Cyan`     | `DarkCyan`    |
/// | `White`    | `Grey`        |
///
/// Most UNIX terminals and Windows 10 consoles support additional colors.
/// See [`Color::Rgb`] or [`Color::AnsiValue`] for more info.
#[derive(Default, Copy, Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Hash)]
pub enum Color {
    /// Resets the terminal color.
    #[default]
    Reset,

    /// Black color.
    Black,

    /// Dark grey color.
    DarkGrey,

    /// Light red color.
    Red,

    /// Dark red color.
    DarkRed,

    /// Light green color.
    Green,

    /// Dark green color.
    DarkGreen,

    /// Light yellow color.
    Yellow,

    /// Dark yellow color.
    DarkYellow,

    /// Light blue color.
    Blue,

    /// Dark blue color.
    DarkBlue,

    /// Light magenta color.
    Magenta,

    /// Dark magenta color.
    DarkMagenta,

    /// Light cyan color.
    Cyan,

    /// Dark cyan color.
    DarkCyan,

    /// White color.
    White,

    /// Grey color.
    Grey,

    /// An RGB color. See [RGB color model](https://en.wikipedia.org/wiki/RGB_color_model) for more info.
    ///
    /// Most UNIX terminals and Windows 10 supported only.
    /// See [Platform-specific notes](enum.Color.html#platform-specific-notes) for more info.
    Rgb { r: u8, g: u8, b: u8 },

    /// An ANSI color. See [256 colors - cheat sheet](https://jonasjacek.github.io/colors/) for more info.
    ///
    /// Most UNIX terminals and Windows 10 supported only.
    /// See [Platform-specific notes](enum.Color.html#platform-specific-notes) for more info.
    AnsiValue(u8),
}

impl Color {
    /// Parses an ANSI color sequence.
    ///
    /// # Examples
    ///
    /// ```
    /// use crossterm::style::Color;
    ///
    /// assert_eq!(Color::parse_ansi("5;0"), Some(Color::Black));
    /// assert_eq!(Color::parse_ansi("5;26"), Some(Color::AnsiValue(26)));
    /// assert_eq!(
    ///     Color::parse_ansi("2;50;60;70"),
    ///     Some(Color::Rgb {
    ///         r: 50,
    ///         g: 60,
    ///         b: 70
    ///     })
    /// );
    /// assert_eq!(Color::parse_ansi("5:26"), Some(Color::AnsiValue(26)));
    /// assert_eq!(Color::parse_ansi("invalid color"), None);
    /// ```
    ///
    /// Currently, 3/4 bit color values aren't supported so return `None`.
    ///
    /// See also: [`Colored::parse_ansi`](crate::style::Colored::parse_ansi).
    pub fn parse_ansi(ansi: &str) -> Option<Self> {
        let (values, colon) = split_ansi(ansi);
        Self::parse_ansi_parts(&values, colon)
    }

    /// The logic for parse_ansi, takes the sequence terms (the numbers between
    /// the separators). It's a separate function so it can be used by both
    /// Color::parse_ansi and colored::parse_ansi.
    /// Tested in Colored tests.
    pub(crate) fn parse_ansi_parts(values: &[&str], colon: bool) -> Option<Self> {
        let parse = |s: &str| s.parse::<u8>().ok();
        let color = match values {
            // 8 bit colors: `5;<n>` or `5:<n>`
            [five, n] if parse(five) == Some(5) => {
                let n = parse(n)?;

                use Color::*;
                [
                    Black,       // 0
                    DarkRed,     // 1
                    DarkGreen,   // 2
                    DarkYellow,  // 3
                    DarkBlue,    // 4
                    DarkMagenta, // 5
                    DarkCyan,    // 6
                    Grey,        // 7
                    DarkGrey,    // 8
                    Red,         // 9
                    Green,       // 10
                    Yellow,      // 11
                    Blue,        // 12
                    Magenta,     // 13
                    Cyan,        // 14
                    White,       // 15
                ]
                .get(n as usize)
                .copied()
                .unwrap_or(Color::AnsiValue(n))
            }

            // 24 bit colors: `2;<r>;<g>;<b>` or `2:<r>:<g>:<b>`
            [two, r, g, b] if parse(two) == Some(2) => Color::Rgb {
                r: parse(r)?,
                g: parse(g)?,
                b: parse(b)?,
            },

            // ITU T.416 colon form with a colour space id, usually empty:
            // `2::<r>:<g>:<b>` or `2:<cs>:<r>:<g>:<b>`
            [two, cs, r, g, b]
                if colon && parse(two) == Some(2) && (cs.is_empty() || parse(cs).is_some()) =>
            {
                Color::Rgb {
                    r: parse(r)?,
                    g: parse(g)?,
                    b: parse(b)?,
                }
            }

            _ => return None,
        };
        Some(color)
    }
}

/// Split an ANSI colour sequence on `;`, or on `:` for the colon-separated
/// form. Mixed separators are left in the terms, so they fail to parse.
pub(crate) fn split_ansi(ansi: &str) -> (Vec<&str>, bool) {
    if ansi.contains(':') && !ansi.contains(';') {
        (ansi.split(':').collect(), true)
    } else {
        (ansi.split(';').collect(), false)
    }
}

impl TryFrom<&str> for Color {
    type Error = ();

    /// Try to create a `Color` from the string representation. This returns an error if the string
    /// does not match.
    fn try_from(src: &str) -> Result<Self, Self::Error> {
        let src = src.to_lowercase();

        match src.as_ref() {
            "reset" => Ok(Color::Reset),
            "black" => Ok(Color::Black),
            "dark_grey" => Ok(Color::DarkGrey),
            "red" => Ok(Color::Red),
            "dark_red" => Ok(Color::DarkRed),
            "green" => Ok(Color::Green),
            "dark_green" => Ok(Color::DarkGreen),
            "yellow" => Ok(Color::Yellow),
            "dark_yellow" => Ok(Color::DarkYellow),
            "blue" => Ok(Color::Blue),
            "dark_blue" => Ok(Color::DarkBlue),
            "magenta" => Ok(Color::Magenta),
            "dark_magenta" => Ok(Color::DarkMagenta),
            "cyan" => Ok(Color::Cyan),
            "dark_cyan" => Ok(Color::DarkCyan),
            "white" => Ok(Color::White),
            "grey" => Ok(Color::Grey),
            _ => Err(()),
        }
    }
}

impl FromStr for Color {
    type Err = ();

    /// Creates a `Color` from the string representation.
    ///
    /// # Notes
    ///
    /// * Returns `Color::White` in case of an unknown color.
    /// * Always returns `Ok`. Use [`Color::try_from`] to reject unrecognized names.
    fn from_str(src: &str) -> Result<Self, Self::Err> {
        Ok(Color::try_from(src).unwrap_or(Color::White))
    }
}

impl From<(u8, u8, u8)> for Color {
    /// Creates a 'Color' from the tuple representation.
    fn from(val: (u8, u8, u8)) -> Self {
        let (r, g, b) = val;
        Self::Rgb { r, g, b }
    }
}

#[cfg(feature = "serde")]
impl serde::ser::Serialize for Color {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::ser::Serializer,
    {
        let str = match *self {
            Color::Reset => "reset",
            Color::Black => "black",
            Color::DarkGrey => "dark_grey",
            Color::Red => "red",
            Color::DarkRed => "dark_red",
            Color::Green => "green",
            Color::DarkGreen => "dark_green",
            Color::Yellow => "yellow",
            Color::DarkYellow => "dark_yellow",
            Color::Blue => "blue",
            Color::DarkBlue => "dark_blue",
            Color::Magenta => "magenta",
            Color::DarkMagenta => "dark_magenta",
            Color::Cyan => "cyan",
            Color::DarkCyan => "dark_cyan",
            Color::White => "white",
            Color::Grey => "grey",
            _ => "",
        };

        if str.is_empty() {
            match *self {
                Color::AnsiValue(value) => serializer.serialize_str(&format!("ansi_({value})")),
                Color::Rgb { r, g, b } => serializer.serialize_str(&format!("rgb_({r},{g},{b})")),
                _ => Err(serde::ser::Error::custom("Could not serialize enum type")),
            }
        } else {
            serializer.serialize_str(str)
        }
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::de::Deserialize<'de> for Color {
    fn deserialize<D>(deserializer: D) -> Result<Color, D::Error>
    where
        D: serde::de::Deserializer<'de>,
    {
        struct ColorVisitor;
        impl serde::de::Visitor<'_> for ColorVisitor {
            type Value = Color;
            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str(
                    "`reset`, `black`, `blue`, `dark_blue`, `cyan`, `dark_cyan`, `green`, `dark_green`, `grey`, `dark_grey`, `magenta`, `dark_magenta`, `red`, `dark_red`, `white`, `yellow`, `dark_yellow`, `ansi_(value)`, or `rgb_(r,g,b)` or `#rgbhex`",
                )
            }
            fn visit_str<E>(self, value: &str) -> Result<Color, E>
            where
                E: serde::de::Error,
            {
                Color::try_from(value)
                    .ok()
                    .or_else(|| parse_color_value(value))
                    .ok_or_else(|| E::invalid_value(serde::de::Unexpected::Str(value), &self))
            }
        }

        deserializer.deserialize_str(ColorVisitor)
    }
}

/// Parses the `ansi_(value)`, `rgb_(r,g,b)` and `#rrggbb` forms.
#[cfg(feature = "serde")]
fn parse_color_value(value: &str) -> Option<Color> {
    // No color contains a `+`, but the integer parsers below accept a leading one.
    if value.contains('+') {
        return None;
    }

    if let Some(hex) = value.strip_prefix('#') {
        if hex.len() != 6 {
            return None;
        }
        let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        Some(Color::Rgb { r, g, b })
    } else if let Some(rest) = value.strip_prefix("ansi_(") {
        let index = rest.strip_suffix(')')?;
        index.parse().ok().map(Color::AnsiValue)
    } else if let Some(rest) = value.strip_prefix("rgb_(") {
        let mut components = rest.strip_suffix(')')?.split(',');
        let r = components.next()?.parse().ok()?;
        let g = components.next()?.parse().ok()?;
        let b = components.next()?.parse().ok()?;
        if components.next().is_some() {
            return None;
        }
        Some(Color::Rgb { r, g, b })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use Color::*;

    #[rstest]
    #[case("reset", Reset)]
    #[case("grey", Grey)]
    #[case("dark_grey", DarkGrey)]
    #[case("red", Red)]
    #[case("dark_red", DarkRed)]
    #[case("green", Green)]
    #[case("dark_green", DarkGreen)]
    #[case("yellow", Yellow)]
    #[case("dark_yellow", DarkYellow)]
    #[case("blue", Blue)]
    #[case("dark_blue", DarkBlue)]
    #[case("magenta", Magenta)]
    #[case("dark_magenta", DarkMagenta)]
    #[case("cyan", Cyan)]
    #[case("dark_cyan", DarkCyan)]
    #[case("white", White)]
    #[case("black", Black)]
    fn test_known_color_conversion(#[case] name: &str, #[case] expected: Color) {
        assert_eq!(name.parse(), Ok(expected));
    }

    #[test]
    fn test_unknown_color_conversion_yields_white() {
        assert_eq!("foo".parse(), Ok(White));
    }

    #[test]
    fn test_know_rgb_color_conversion() {
        assert_eq!(Color::from((0, 0, 0)), Rgb { r: 0, g: 0, b: 0 });
        assert_eq!(
            Color::from((255, 255, 255)),
            Rgb {
                r: 255,
                g: 255,
                b: 255
            }
        );
    }
}

#[cfg(test)]
#[cfg(feature = "serde")]
mod serde_tests {
    use rstest::rstest;

    use super::*;
    use Color::*;

    #[rstest]
    #[case("Reset", Reset)]
    #[case("reset", Reset)]
    #[case("Red", Red)]
    #[case("red", Red)]
    #[case("dark_red", DarkRed)]
    #[case("grey", Grey)]
    #[case("dark_grey", DarkGrey)]
    #[case("green", Green)]
    #[case("dark_green", DarkGreen)]
    #[case("yellow", Yellow)]
    #[case("dark_yellow", DarkYellow)]
    #[case("blue", Blue)]
    #[case("dark_blue", DarkBlue)]
    #[case("magenta", Magenta)]
    #[case("dark_magenta", DarkMagenta)]
    #[case("cyan", Cyan)]
    #[case("dark_cyan", DarkCyan)]
    #[case("white", White)]
    #[case("black", Black)]
    fn test_deserial_known_color_conversion(#[case] name: &str, #[case] expected: Color) {
        let json = format!("\"{name}\"");
        assert_eq!(serde_json::from_str::<Color>(&json).unwrap(), expected);
    }

    #[test]
    fn test_deserial_unknown_color_conversion() {
        assert!(serde_json::from_str::<Color>("\"unknown\"").is_err());
    }

    #[test]
    fn test_deserial_ansi_value() {
        assert_eq!(
            serde_json::from_str::<Color>("\"ansi_(255)\"").unwrap(),
            AnsiValue(255)
        );
    }

    #[test]
    fn test_deserial_invalid_ansi_value() {
        assert!(serde_json::from_str::<Color>("\"ansi_(256)\"").is_err());
        assert!(serde_json::from_str::<Color>("\"ansi_(-1)\"").is_err());
        assert!(serde_json::from_str::<Color>("\"ansi_(+5)\"").is_err());
        assert!(serde_json::from_str::<Color>("\"ansi_(5\"").is_err());
        assert!(serde_json::from_str::<Color>("\"ansi_(5))\"").is_err());
        assert!(serde_json::from_str::<Color>("\"5)ansi_(\"").is_err());
    }

    #[test]
    fn test_deserial_rgb() {
        assert_eq!(
            serde_json::from_str::<Color>("\"rgb_(255,255,255)\"").unwrap(),
            Color::from((255, 255, 255))
        );
        assert_eq!(
            serde_json::from_str::<Color>("\"rgb_(1,2,3)\"").unwrap(),
            Color::from((1, 2, 3))
        );
    }

    #[test]
    fn test_deserial_invalid_rgb() {
        assert!(serde_json::from_str::<Color>("\"rgb_(255,255,255,255)\"").is_err());
        assert!(serde_json::from_str::<Color>("\"rgb_(256,255,255)\"").is_err());
        assert!(serde_json::from_str::<Color>("\"rgb_(255,255)\"").is_err());
        assert!(serde_json::from_str::<Color>("\"rgb_(+1,+2,+3)\"").is_err());
        assert!(serde_json::from_str::<Color>("\"rgb_(1,2,3\"").is_err());
        assert!(serde_json::from_str::<Color>("\"rgb_(1,2,3))\"").is_err());
        assert!(serde_json::from_str::<Color>("\"1,2,3)rgb_(\"").is_err());
    }

    #[test]
    fn test_deserial_rgb_hex() {
        assert_eq!(
            serde_json::from_str::<Color>("\"#ffffff\"").unwrap(),
            Color::from((255, 255, 255))
        );
        assert_eq!(
            serde_json::from_str::<Color>("\"#FFFFFF\"").unwrap(),
            Color::from((255, 255, 255))
        );
        assert_eq!(
            serde_json::from_str::<Color>("\"#010203\"").unwrap(),
            Color::from((1, 2, 3))
        );
    }

    #[test]
    fn test_deserial_invalid_rgb_hex() {
        assert!(serde_json::from_str::<Color>("\"#FFFFFFFF\"").is_err());
        assert!(serde_json::from_str::<Color>("\"#FFF\"").is_err());
        assert!(serde_json::from_str::<Color>("\"#FFGFFF\"").is_err());
        assert!(serde_json::from_str::<Color>("\"#+f+f+f\"").is_err());
        assert!(serde_json::from_str::<Color>("\"#+fffff\"").is_err());
        // Ferris is 4 bytes so this will be considered the correct length.
        assert!(serde_json::from_str::<Color>("\"#ff🦀\"").is_err());
    }
}
