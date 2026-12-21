use std::{error::Error, io};

use crossterm::{
    cursor::Show,
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    event::{KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};

pub(crate) fn kitty_terminal() -> bool {
    std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
        || std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("WEZTERM_PANE").is_some()
        || matches!(
            std::env::var("TERM_PROGRAM").as_deref(),
            Ok("ghostty" | "kitty" | "wezterm")
        )
}

pub(super) fn transparent_input() -> bool {
    match std::env::var("OSMOGREP_TRANSPARENT_INPUT").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        #[cfg(target_os = "macos")]
        _ => antimatter::full_bleed(),
        #[cfg(not(target_os = "macos"))]
        _ => false,
    }
}

#[cfg(target_os = "macos")]
mod antimatter {
    use objc2_core_foundation::{CFBoolean, CFPreferencesCopyAppValue, CFString};
    use std::{cell::Cell, path::Path, time::Instant};

    pub(super) fn full_bleed() -> bool {
        // Recheck on redraw after a theme change without reading preferences every frame.
        thread_local! {
            static LAST: Cell<Option<(Instant, bool)>> = const { Cell::new(None) };
        }
        if let Some((at, value)) = LAST.get() {
            if at.elapsed().as_secs() == 0 {
                return value;
            }
        }
        let hosted = std::env::var_os("ANTIMATTER_SESSION").is_some()
            || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some_and(|path| {
                Path::new(&path).ends_with("Antimatter.app/Contents/Resources/ghostty")
            });
        let value = hosted && backdrop_visible();
        LAST.set(Some((Instant::now(), value)));
        value
    }

    fn backdrop_visible() -> bool {
        let app = CFString::from_str("local.antimatter.app");
        let accessibility = CFString::from_str("com.apple.universalaccess");
        let flag = |domain: &CFString, key: &str, fallback| {
            CFPreferencesCopyAppValue(&CFString::from_str(key), domain)
                .and_then(|v| v.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool))
                .unwrap_or(fallback)
        };
        if !flag(&app, "AntimatterMatchTerminal", true)
            || !flag(&app, "AntimatterAurora", true)
            || flag(&accessibility, "reduceTransparency", false)
            || flag(&accessibility, "increaseContrast", false)
        {
            return false;
        }
        let theme = CFPreferencesCopyAppValue(&CFString::from_str("AntimatterTheme"), &app)
            .and_then(|v| v.downcast_ref::<CFString>().map(ToString::to_string));
        // Antimatter defaults to Aurora. A custom image replaces even a solid theme.
        uses_backdrop(
            theme.as_deref().unwrap_or("aurora"),
            flag(&app, "AntimatterUseImage", false),
        )
    }

    fn uses_backdrop(theme: &str, image: bool) -> bool {
        image
            || !matches!(
                theme,
                "pitch-matte-black" | "piano-black" | "light" | "04-paper-and-ink"
            )
    }

    #[test]
    fn paper_stays_on_neutral_themes_unless_an_image_is_active() {
        for theme in ["pitch-matte-black", "piano-black", "light"] {
            assert!(!uses_backdrop(theme, false));
            assert!(uses_backdrop(theme, true));
        }
        for theme in ["aurora", "03-bone", "05-midnight-iris"] {
            assert!(uses_backdrop(theme, false));
        }
    }
}

pub(super) fn tmux_graphics_enabled() -> bool {
    if std::env::var_os("TMUX").is_none() {
        return false;
    }
    if std::env::var("OSMOGREP_TMUX_GRAPHICS").as_deref() == Ok("1") {
        return true;
    }
    if !kitty_terminal() {
        return false;
    }
    let pane = std::env::var("TMUX_PANE").unwrap_or_default();
    allows_passthrough(&mut std::process::Command::new("tmux"), &pane)
}

fn allows_passthrough(tmux: &mut std::process::Command, pane: &str) -> bool {
    // Include inherited window options and respect overrides in this pane's window.
    tmux.args(["show-options", "-Awv", "-t", pane, "allow-passthrough"])
        .output()
        .is_ok_and(|out| {
            out.status.success()
                && matches!(String::from_utf8_lossy(&out.stdout).trim(), "on" | "all")
        })
}

pub(super) fn graphic_sequence(sequence: &str, tmux: bool) -> std::borrow::Cow<'_, str> {
    if tmux {
        format!("\x1bPtmux;{}\x1b\\", sequence.replace('\x1b', "\x1b\x1b")).into()
    } else {
        sequence.into()
    }
}

pub(super) fn pane_origin() -> Result<(u16, u16), String> {
    let pane = std::env::var("TMUX_PANE").map_err(|_| "Missing tmux pane identity")?;
    let output = std::process::Command::new("tmux")
        .args([
            "display-message",
            "-p",
            "-t",
            &pane,
            "#{pane_left},#{pane_top}",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (x, y) = text
        .trim()
        .split_once(',')
        .ok_or("Cannot locate graphics inside tmux")?;
    Ok((
        x.parse().map_err(|_| "Invalid pane column")?,
        y.parse().map_err(|_| "Invalid pane row")?,
    ))
}

pub(super) fn graphic_at(
    sequence: &str,
    tmux: bool,
    origin: (u16, u16),
    x: u16,
    y: u16,
) -> std::borrow::Cow<'_, str> {
    if !tmux {
        return sequence.into();
    }
    // tmux forwards APC graphics before flushing its virtual cursor. Position in the outer terminal.
    let positioned = format!(
        "\x1b7\x1b[{};{}H{sequence}\x1b8",
        origin.1.saturating_add(y).saturating_add(1),
        origin.0.saturating_add(x).saturating_add(1)
    );
    graphic_sequence(&positioned, true).into_owned().into()
}

pub struct TerminalSession {
    active: bool,
}

impl TerminalSession {
    fn restore_with<W: io::Write>(&mut self, mut writer: W) -> io::Result<()> {
        if !self.active {
            return Ok(());
        }

        let raw_result = disable_raw_mode();
        let screen_result = execute!(
            writer,
            DisableBracketedPaste,
            DisableMouseCapture,
            PopKeyboardEnhancementFlags,
            crossterm::style::Print("\x1b]112\x07\x1b[0 q"),
            LeaveAlternateScreen,
            Show
        );
        self.active = false;

        raw_result?;
        screen_result?;
        Ok(())
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = self.restore_with(io::stdout());
    }
}

pub(super) fn cursor_appearance(theme: crate::state::UiTheme) -> &'static str {
    match theme {
        crate::state::UiTheme::Light => "\x1b]12;#53331c\x07\x1b[5 q",
        crate::state::UiTheme::Dark => "\x1b]12;#f0d6be\x07\x1b[5 q",
    }
}

pub fn setup_terminal() -> Result<TerminalSession, Box<dyn Error>> {
    enable_raw_mode()?;

    let mut stdout = io::stdout();
    if let Err(err) = execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    ) {
        let _ = execute!(
            io::stdout(),
            PopKeyboardEnhancementFlags,
            DisableBracketedPaste,
            LeaveAlternateScreen,
            Show
        );
        let _ = disable_raw_mode();
        return Err(Box::new(err));
    }

    let mouse_capture = mouse_capture_enabled();
    if mouse_capture {
        if let Err(err) = execute!(stdout, EnableMouseCapture) {
            let _ = execute!(
                io::stdout(),
                DisableBracketedPaste,
                PopKeyboardEnhancementFlags,
                LeaveAlternateScreen,
                Show
            );
            let _ = disable_raw_mode();
            return Err(Box::new(err));
        }
    }

    Ok(TerminalSession { active: true })
}

pub fn teardown_terminal(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    terminal_session: &mut TerminalSession,
) -> Result<(), Box<dyn Error>> {
    terminal.show_cursor()?;
    terminal_session.restore_with(terminal.backend_mut())?;
    Ok(())
}

pub(super) fn mouse_capture_enabled() -> bool {
    std::env::var("OSMOGREP_MOUSE")
        .ok()
        .is_some_and(|raw| parse_mouse_capture_setting(&raw))
}

pub(super) fn artwork_mouse_enabled() -> bool {
    std::env::var("OSMOGREP_MOUSE")
        .map(|raw| parse_mouse_capture_setting(&raw))
        .unwrap_or(true)
}

fn parse_mouse_capture_setting(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on" | "all" | "buttons" | "button" | "wheel" | "scroll"
    )
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn passthrough_honors_inherited_settings_and_window_overrides() {
        let socket = format!("osmogrep-test-{}", uuid::Uuid::new_v4());
        let tmux = || {
            let mut cmd = std::process::Command::new("tmux");
            cmd.env_remove("TMUX")
                .env("SHELL", "/bin/sh")
                .args(["-L", &socket, "-f", "/dev/null"]);
            cmd
        };
        let Ok(session) = tmux()
            .args(["new-session", "-d", "-P", "-F", "#{pane_id}", "sleep 10"])
            .output()
        else {
            return;
        };
        assert!(session.status.success());
        let pane = String::from_utf8(session.stdout).unwrap();
        let set = |scope: &str, value: &str| {
            tmux()
                .args(["set-option", scope, "allow-passthrough", value])
                .output()
                .unwrap()
                .status
                .success()
        };
        let supported = set("-gw", "on");
        let inherited = super::allows_passthrough(&mut tmux(), pane.trim());
        let disabled = set("-w", "off") && !super::allows_passthrough(&mut tmux(), pane.trim());
        let _ = tmux().arg("kill-server").output();
        if supported {
            assert!(inherited && disabled);
        }
    }

    #[test]
    fn passthrough_graphics_position_in_their_outer_pane_and_restore_the_cursor() {
        let image = "\x1b_Ga=p,i=1;\x1b\\";
        assert_eq!(super::graphic_at(image, false, (40, 0), 3, 20), image);
        let wrapped = super::graphic_at(image, true, (40, 2), 3, 20);
        assert!(wrapped.contains("\x1b\x1b7\x1b\x1b[23;44H"));
        assert!(wrapped.contains("\x1b\x1b8"));
    }
    use super::parse_mouse_capture_setting;

    #[test]
    fn tmux_graphics_escape_each_inner_escape_and_leave_direct_terminals_unchanged() {
        let image = "\x1b_Ga=T;data\x1b\\";
        assert_eq!(super::graphic_sequence(image, false), image);
        assert_eq!(
            super::graphic_sequence(image, true),
            "\x1bPtmux;\x1b\x1b_Ga=T;data\x1b\x1b\\\x1b\\"
        );
    }

    #[test]
    fn both_themes_set_explicit_contrasting_cursor_colors() {
        assert!(super::cursor_appearance(crate::state::UiTheme::Light).contains("#53331c"));
        assert!(super::cursor_appearance(crate::state::UiTheme::Dark).contains("#f0d6be"));
        assert!(super::cursor_appearance(crate::state::UiTheme::Light).ends_with("\x1b[5 q"));
    }

    #[test]
    fn mouse_capture_setting_requires_explicit_enable() {
        assert!(!parse_mouse_capture_setting(""));
        assert!(!parse_mouse_capture_setting("off"));
        assert!(!parse_mouse_capture_setting("false"));
        assert!(parse_mouse_capture_setting("on"));
        assert!(parse_mouse_capture_setting("wheel"));
        assert!(parse_mouse_capture_setting("all"));
    }
}
