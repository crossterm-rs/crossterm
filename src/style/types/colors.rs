use crate::style::{Color, Colored};

/// Represents, optionally, a foreground and/or a background color.
///
/// It can be applied using the `SetColors` command.
///
/// It can also be created from a [Colored](enum.Colored.html) value or a tuple of
/// `(Color, Color)` in the order `(foreground, background)`.
///
/// The [then](#method.then) method can be used to combine `Colors` values.
///
/// For example:
/// ```no_run
/// use crossterm::style::{Color, Colored, Colors};
///
/// // An example color, loaded from a config, file in ANSI format.
/// let config_color = "38;2;23;147;209";
///
/// // Default to green text on a black background.
/// let default_colors = Colors::new(Color::Green, Color::Black);
/// // Load a colored value from a config and override the default colors
/// let colors = match Colored::parse_ansi(config_color) {
///     Some(colored) => default_colors.then(&colored.into()),
///     None => default_colors,
/// };
/// ```
///
/// See [Color](enum.Color.html).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Colors {
    pub foreground: Option<Color>,
    pub background: Option<Color>,
}

impl Colors {
    /// Returns a new `Color` which, when applied, has the same effect as applying `self` and *then*
    /// `other`.
    pub fn then(&self, other: &Colors) -> Colors {
        Colors {
            foreground: other.foreground.or(self.foreground),
            background: other.background.or(self.background),
        }
    }
}

impl Colors {
    pub fn new(foreground: Color, background: Color) -> Colors {
        Colors {
            foreground: Some(foreground),
            background: Some(background),
        }
    }
}

impl From<Colored> for Colors {
    fn from(colored: Colored) -> Colors {
        match colored {
            Colored::ForegroundColor(color) => Colors {
                foreground: Some(color),
                background: None,
            },
            Colored::BackgroundColor(color) => Colors {
                foreground: None,
                background: Some(color),
            },
            // `Colors` carries no underline color, so this one cannot be kept.
            // Dropping it loses information, but putting it in `background`
            // would apply a color the caller never asked for.
            Colored::UnderlineColor(_) => Colors {
                foreground: None,
                background: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use Color::*;

    #[test]
    fn test_colors_from_colored() {
        assert_eq!(
            Colors::from(Colored::ForegroundColor(Blue)),
            Colors {
                foreground: Some(Blue),
                background: None,
            }
        );

        assert_eq!(
            Colors::from(Colored::BackgroundColor(Blue)),
            Colors {
                foreground: None,
                background: Some(Blue),
            }
        );

        // there is no field to keep an underline color in, but it must not
        // turn into a background color
        assert_eq!(
            Colors::from(Colored::UnderlineColor(Blue)),
            Colors {
                foreground: None,
                background: None,
            }
        );
    }

    #[test]
    fn test_colors_from_parsed_underline_color() {
        // SGR 58 sets an underline color, 59 resets it
        let underline = Colored::parse_ansi("58;5;1").unwrap();
        assert_eq!(underline, Colored::UnderlineColor(DarkRed));
        assert_eq!(
            Colors::from(underline),
            Colors {
                foreground: None,
                background: None,
            }
        );

        let reset = Colored::parse_ansi("59").unwrap();
        assert_eq!(reset, Colored::UnderlineColor(Reset));
        assert_eq!(
            Colors::from(reset),
            Colors {
                foreground: None,
                background: None,
            }
        );

        // the pattern from the `Colors` doc example: reading a color out of a
        // config must not repaint the background when that color is an
        // underline color
        let defaults = Colors::new(Green, Black);
        assert_eq!(defaults.then(&underline.into()), defaults);
    }

    #[rstest]
    #[case::empty_then_empty((None, None), (None, None), (None, None))]
    #[case::empty_then_fg((None, None), (Some(Black), None), (Some(Black), None))]
    #[case::empty_then_bg((None, None), (None, Some(Grey)), (None, Some(Grey)))]
    #[case::empty_then_both((None, None), (Some(White), Some(Grey)), (Some(White), Some(Grey)))]
    #[case::bg_then_both((None, Some(Blue)), (Some(White), Some(Grey)), (Some(White), Some(Grey)))]
    #[case::fg_then_both((Some(Blue), None), (Some(White), Some(Grey)), (Some(White), Some(Grey)))]
    #[case::both_then_both((Some(Blue), Some(Green)), (Some(White), Some(Grey)), (Some(White), Some(Grey)))]
    #[case::both_then_bg((Some(Blue), Some(Green)), (None, Some(Grey)), (Some(Blue), Some(Grey)))]
    #[case::both_then_fg((Some(Blue), Some(Green)), (Some(White), None), (Some(White), Some(Green)))]
    #[case::both_then_empty((Some(Blue), Some(Green)), (None, None), (Some(Blue), Some(Green)))]
    #[case::bg_then_empty((None, Some(Green)), (None, None), (None, Some(Green)))]
    #[case::fg_then_empty((Some(Blue), None), (None, None), (Some(Blue), None))]
    fn test_colors_then(
        #[case] initial: (Option<Color>, Option<Color>),
        #[case] next: (Option<Color>, Option<Color>),
        #[case] expected: (Option<Color>, Option<Color>),
    ) {
        let colors = |(foreground, background)| Colors {
            foreground,
            background,
        };
        assert_eq!(colors(initial).then(&colors(next)), colors(expected));
    }
}
