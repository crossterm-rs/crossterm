use crossterm::Command;
use crossterm::style::{Color, PrintStyledContent, Stylize, force_color_output, style};

// Exercise ANSI formatting even when a Windows test runner has no console.
#[test]
fn styled_content_preserves_string_formatting() {
    temp_env::with_var("TERM", Some("xterm"), || {
        force_color_output(true);

        assert_eq!(
            format!("{:>20}", style("Hello, world!").red()),
            format!("\x1b[38;5;9m{:>20}\x1b[39m", "Hello, world!")
        );
        assert_eq!(
            format!("{:*^10.3}", style("héllo").red()),
            format!("\x1b[38;5;9m{:*^10.3}\x1b[39m", "héllo")
        );
        assert_eq!(format!("{:<8}", style("hello")), format!("{:<8}", "hello"));
    });
}

#[test]
fn styled_content_preserves_numeric_formatting() {
    temp_env::with_var("TERM", Some("xterm"), || {
        force_color_output(true);

        assert_eq!(
            format!("{:+08.2}", style(12.5).red()),
            format!("\x1b[38;5;9m{:+08.2}\x1b[39m", 12.5)
        );
        assert_eq!(
            format!("{:>10.1}", style(-12.5).bold()),
            format!("\x1b[1m{:>10.1}\x1b[0m", -12.5)
        );
    });
}

#[test]
fn styled_content_default_formatting_matches_command() {
    temp_env::with_var("TERM", Some("xterm"), || {
        force_color_output(true);

        let content = "hello".red().on_blue().bold();
        let mut output = String::new();
        PrintStyledContent(content).write_ansi(&mut output).unwrap();
        assert_eq!(format!("{content}"), output);
    });
}

const FG_BLUE: &str = "\x1b[38;5;12m";
const FG_RESET: &str = "\x1b[39m";
const BG_GREEN: &str = "\x1b[48;5;10m";
const BG_RESET: &str = "\x1b[49m";
const UL_RED: &str = "\x1b[58;5;9m";
const UL_RESET: &str = "\x1b[59m";
const UNDERLINED: &str = "\x1b[4m";
const RESET: &str = "\x1b[0m";

#[test]
fn styled_content_sets_and_resets_colors() {
    temp_env::with_var("TERM", Some("xterm"), || {
        force_color_output(true);

        let foreground = style("text").with(Color::Blue).to_string();
        assert_eq!(foreground, format!("{FG_BLUE}text{FG_RESET}"));

        let background = style("text").on(Color::Green).to_string();
        assert_eq!(background, format!("{BG_GREEN}text{BG_RESET}"));

        let underline = style("text").underline(Color::Red).to_string();
        assert_eq!(underline, format!("{UL_RED}text{UL_RESET}"));

        let all = style("text")
            .with(Color::Blue)
            .on(Color::Green)
            .underline(Color::Red)
            .to_string();
        assert_eq!(
            all,
            format!("{BG_GREEN}{FG_BLUE}{UL_RED}text{BG_RESET}{FG_RESET}{UL_RESET}")
        );
    });
}

#[test]
fn styled_content_with_attributes_resets_everything() {
    temp_env::with_var("TERM", Some("xterm"), || {
        force_color_output(true);

        let output = style("text").underline(Color::Red).underlined().to_string();
        assert_eq!(output, format!("{UL_RED}{UNDERLINED}text{RESET}"));
    });
}
