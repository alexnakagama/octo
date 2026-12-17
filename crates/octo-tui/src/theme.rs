//! The colors of the UI chrome. Agent output is never themed.

use ratatui::style::Color;

use crate::app::PulseKind;
use crate::highlight::Token;

/// Foregrounds for the code tokens of a diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxColors {
    pub keyword: Color,
    pub string: Color,
    pub comment: Color,
    pub number: Color,
    pub kind: Color,
    pub function: Color,
}

/// One color per role. `text` and `base` are `Reset` in the default theme, so
/// it follows the terminal's own colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    /// Background of the sidebar and overlays.
    pub base: Color,
    pub text: Color,
    /// Secondary text.
    pub muted: Color,
    /// A workspace in the bar that isn't current.
    pub tab: Color,
    /// Sidebar edge and split dividers.
    pub border: Color,
    pub accent: Color,
    /// Text on an `accent` or state-colored background.
    pub on_accent: Color,
    pub status_bg: Color,
    /// The workspace bar and unfocused pane headers.
    pub surface: Color,
    /// The focused sidebar entry and the selected overlay row.
    pub selection: Color,
    pub surface_focused: Color,
    pub starting: Color,
    pub working: Color,
    pub waiting: Color,
    pub idle: Color,
    /// Exited successfully, and added lines.
    pub ok: Color,
    /// Exited with an error, and removed lines.
    pub error: Color,
    pub warn: Color,
    /// `None` leaves code unhighlighted.
    pub syntax: Option<SyntaxColors>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            base: Color::Reset,
            text: Color::Reset,
            muted: Color::DarkGray,
            tab: Color::Gray,
            border: Color::DarkGray,
            accent: Color::Cyan,
            on_accent: Color::Black,
            status_bg: Color::Indexed(234),
            surface: Color::Indexed(235),
            selection: Color::Indexed(236),
            surface_focused: Color::Indexed(240),
            starting: Color::Blue,
            working: Color::Yellow,
            waiting: Color::Magenta,
            idle: Color::DarkGray,
            ok: Color::Green,
            error: Color::Red,
            warn: Color::Yellow,
            syntax: None,
        }
    }
}

/// Coral to violet, for themes whose colors can't be blended.
const LOGO_RAMP: [u8; 7] = [209, 210, 211, 212, 177, 141, 135];

/// How far a changed row and its changed words are tinted from `base`.
pub const ROW_TINT: f32 = 0.12;
pub const WORD_TINT: f32 = 0.25;

type Preset = (&'static str, fn() -> Theme);

/// Every theme by the name used to pick it.
const PRESETS: [Preset; 6] = [
    ("default", Theme::default),
    ("octo", Theme::octo),
    ("catppuccin-mocha", Theme::catppuccin_mocha),
    ("catppuccin-latte", Theme::catppuccin_latte),
    ("tokyo-night", Theme::tokyo_night),
    ("gruvbox-dark", Theme::gruvbox_dark),
];

const fn rgb(hex: u32) -> Color {
    Color::from_u32(hex)
}

/// The color a fraction `t` of the way from `a` to `b`.
fn lerp(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> Color {
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Color::Rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

impl Theme {
    /// Every preset by name, in the order they are listed.
    pub fn presets() -> impl ExactSizeIterator<Item = (&'static str, Theme)> {
        PRESETS.iter().map(|(name, preset)| (*name, preset()))
    }

    /// The logo's color a fraction `t` (0 to 1) along its gradient.
    pub fn logo_color(&self, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        match (self.accent, self.waiting, self.error) {
            (Color::Rgb(ar, ag, ab), Color::Rgb(wr, wg, wb), Color::Rgb(er, eg, eb)) => {
                let (accent, waiting, error) = ((ar, ag, ab), (wr, wg, wb), (er, eg, eb));
                if t <= 0.5 {
                    lerp(accent, waiting, t * 2.0)
                } else {
                    lerp(waiting, error, t * 2.0 - 1.0)
                }
            }
            _ => {
                let step = (t * (LOGO_RAMP.len() - 1) as f32).round() as usize;
                Color::Indexed(LOGO_RAMP[step])
            }
        }
    }

    /// `base` blended a fraction `amount` of the way toward `color`, or
    /// `None` when either can't be blended.
    pub fn tint(&self, color: Color, amount: f32) -> Option<Color> {
        match (self.base, color) {
            (Color::Rgb(br, bg, bb), Color::Rgb(r, g, b)) => {
                Some(lerp((br, bg, bb), (r, g, b), amount))
            }
            _ => None,
        }
    }

    /// The foreground of a code token, or `None` if this theme has none.
    pub fn syntax(&self, t: Token) -> Option<Color> {
        let colors = self.syntax?;
        Some(match t {
            Token::Keyword => colors.keyword,
            Token::String => colors.string,
            Token::Comment => colors.comment,
            Token::Number => colors.number,
            Token::Type => colors.kind,
            Token::Function => colors.function,
        })
    }

    /// The color a state change glows in.
    pub fn pulse_color(&self, kind: PulseKind) -> Color {
        match kind {
            PulseKind::Waiting => self.waiting,
            PulseKind::Done => self.ok,
            PulseKind::Failed => self.error,
        }
    }

    /// The preset called `name`.
    pub fn parse(name: &str) -> Result<Theme, String> {
        match PRESETS.iter().find(|(n, _)| *n == name) {
            Some((_, preset)) => Ok(preset()),
            None => {
                let names: Vec<&str> = PRESETS.iter().map(|(n, _)| *n).collect();
                Err(format!(
                    "unknown theme `{name}`; valid themes: {}",
                    names.join(", ")
                ))
            }
        }
    }

    fn octo() -> Theme {
        Theme {
            base: rgb(0x0d1428),
            text: rgb(0xd6def5),
            muted: rgb(0x7682a8),
            tab: rgb(0xa3aed0),
            border: rgb(0x2a3660),
            accent: rgb(0xb79cff),
            on_accent: rgb(0x080d1c),
            status_bg: rgb(0x080d1c),
            surface: rgb(0x111a33),
            selection: rgb(0x22305a),
            surface_focused: rgb(0x2c3b6b),
            starting: rgb(0x6cb6ff),
            working: rgb(0x5fd4c4),
            waiting: rgb(0xff8f70),
            idle: rgb(0x5f6b91),
            ok: rgb(0x7fd99a),
            error: rgb(0xf2557a),
            warn: rgb(0xffc857),
            syntax: Some(SyntaxColors {
                keyword: rgb(0xb89dff),
                string: rgb(0x7fd99a),
                comment: rgb(0xa3acca),
                number: rgb(0xff8f70),
                kind: rgb(0xffc857),
                function: rgb(0x6cb6ff),
            }),
        }
    }

    fn catppuccin_mocha() -> Theme {
        Theme {
            base: rgb(0x1e1e2e),
            text: rgb(0xcdd6f4),
            muted: rgb(0x7f849c),
            tab: rgb(0xa6adc8),
            border: rgb(0x45475a),
            accent: rgb(0x89b4fa),
            on_accent: rgb(0x11111b),
            status_bg: rgb(0x11111b),
            surface: rgb(0x181825),
            selection: rgb(0x313244),
            surface_focused: rgb(0x45475a),
            starting: rgb(0x94e2d5),
            working: rgb(0xf9e2af),
            waiting: rgb(0xcba6f7),
            idle: rgb(0x6c7086),
            ok: rgb(0xa6e3a1),
            error: rgb(0xf38ba8),
            warn: rgb(0xfab387),
            syntax: Some(SyntaxColors {
                keyword: rgb(0xd0aff8),
                string: rgb(0xa6e3a1),
                comment: rgb(0xb8bccc),
                number: rgb(0xfab387),
                kind: rgb(0xf9e2af),
                function: rgb(0x98befb),
            }),
        }
    }

    fn catppuccin_latte() -> Theme {
        Theme {
            base: rgb(0xeff1f5),
            text: rgb(0x4c4f69),
            muted: rgb(0x7c7f93),
            tab: rgb(0x5c5f77),
            border: rgb(0xbcc0cc),
            accent: rgb(0x1e66f5),
            on_accent: rgb(0xeff1f5),
            status_bg: rgb(0xdce0e8),
            surface: rgb(0xe6e9ef),
            selection: rgb(0xccd0da),
            surface_focused: rgb(0xbcc0cc),
            starting: rgb(0x179299),
            working: rgb(0xdf8e1d),
            waiting: rgb(0x8839ef),
            idle: rgb(0x8c8fa1),
            ok: rgb(0x40a02b),
            error: rgb(0xd20f39),
            warn: rgb(0xfe640b),
            syntax: Some(SyntaxColors {
                keyword: rgb(0x692cb8),
                string: rgb(0x255d19),
                comment: rgb(0x4e5060),
                number: rgb(0x8c3706),
                kind: rgb(0x72480f),
                function: rgb(0x164ab3),
            }),
        }
    }

    fn tokyo_night() -> Theme {
        Theme {
            base: rgb(0x1a1b26),
            text: rgb(0xc0caf5),
            muted: rgb(0x737aa2),
            tab: rgb(0xa9b1d6),
            border: rgb(0x414868),
            accent: rgb(0x7aa2f7),
            on_accent: rgb(0x16161e),
            status_bg: rgb(0x101014),
            surface: rgb(0x16161e),
            selection: rgb(0x292e42),
            surface_focused: rgb(0x3b4261),
            starting: rgb(0x7dcfff),
            working: rgb(0xe0af68),
            waiting: rgb(0xbb9af7),
            idle: rgb(0x565f89),
            ok: rgb(0x9ece6a),
            error: rgb(0xf7768e),
            warn: rgb(0xff9e64),
            syntax: Some(SyntaxColors {
                keyword: rgb(0xc2a4f8),
                string: rgb(0x9ece6a),
                comment: rgb(0xacb1cc),
                number: rgb(0xff9e64),
                kind: rgb(0x2ac3de),
                function: rgb(0x91b2f8),
            }),
        }
    }

    fn gruvbox_dark() -> Theme {
        Theme {
            base: rgb(0x282828),
            text: rgb(0xebdbb2),
            muted: rgb(0x928374),
            tab: rgb(0xa89984),
            border: rgb(0x504945),
            accent: rgb(0x8ec07c),
            on_accent: rgb(0x1d2021),
            status_bg: rgb(0x1d2021),
            surface: rgb(0x32302f),
            selection: rgb(0x3c3836),
            surface_focused: rgb(0x504945),
            starting: rgb(0x83a598),
            working: rgb(0xfabd2f),
            waiting: rgb(0xd3869b),
            idle: rgb(0x7c6f64),
            ok: rgb(0xb8bb26),
            error: rgb(0xfb4934),
            warn: rgb(0xfe8019),
            syntax: Some(SyntaxColors {
                keyword: rgb(0xfda49a),
                string: rgb(0xbfc23c),
                comment: rgb(0xc4baab),
                number: rgb(0xe2aebc),
                kind: rgb(0xfabd2f),
                function: rgb(0xa9c1b8),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors(t: Theme) -> [Color; 18] {
        [
            t.base,
            t.text,
            t.muted,
            t.tab,
            t.border,
            t.accent,
            t.on_accent,
            t.status_bg,
            t.surface,
            t.selection,
            t.surface_focused,
            t.starting,
            t.working,
            t.waiting,
            t.idle,
            t.ok,
            t.error,
            t.warn,
        ]
    }

    #[test]
    fn every_preset_parses() {
        for (name, preset) in PRESETS {
            assert_eq!(Theme::parse(name), Ok(preset()), "{name}");
        }
    }

    #[test]
    fn presets_are_listed_in_order() {
        let listed: Vec<_> = Theme::presets().collect();
        assert_eq!(listed.len(), PRESETS.len());
        for ((name, theme), (expected, preset)) in listed.into_iter().zip(PRESETS) {
            assert_eq!((name, theme), (expected, preset()));
        }
    }

    #[test]
    fn logo_color_blends_rgb_themes() {
        let theme = Theme::catppuccin_mocha();
        assert_eq!(theme.logo_color(-1.0), theme.accent);
        assert_eq!(theme.logo_color(0.5), theme.waiting);
        assert_eq!(theme.logo_color(2.0), theme.error);
        assert_ne!(theme.logo_color(0.25), theme.accent);
        assert_ne!(theme.logo_color(0.25), theme.waiting);
    }

    #[test]
    fn logo_color_uses_a_ramp_for_named_colors() {
        let theme = Theme::default();
        assert_eq!(theme.logo_color(-1.0), Color::Indexed(209));
        assert_eq!(theme.logo_color(0.5), Color::Indexed(212));
        assert_eq!(theme.logo_color(2.0), Color::Indexed(135));
    }

    /// WCAG contrast ratio of two RGB colors.
    fn contrast(a: Color, b: Color) -> f32 {
        let luminance = |color| {
            let Color::Rgb(r, g, b) = color else {
                panic!("not RGB: {color:?}");
            };
            let linear = |c: u8| {
                let c = f32::from(c) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
        };
        let (a, b): (f32, f32) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_on_tints() {
        for (name, preset) in PRESETS.iter().filter(|(n, _)| *n != "default") {
            let theme = preset();
            let tokens = [
                Token::Keyword,
                Token::String,
                Token::Comment,
                Token::Number,
                Token::Type,
                Token::Function,
            ]
            .map(|t| theme.syntax(t).expect(name));
            for fg in tokens {
                let ratio = contrast(fg, theme.base);
                assert!(ratio >= 4.5, "{name}: {fg} is {ratio} on base");
            }
            for color in [theme.ok, theme.error] {
                for amount in [ROW_TINT, WORD_TINT] {
                    let tint = theme.tint(color, amount).expect(name);
                    for fg in std::iter::once(theme.text).chain(tokens) {
                        let ratio = contrast(fg, tint);
                        assert!(ratio >= 4.5, "{name}: {fg} is {ratio} at {amount}");
                    }
                }
            }
        }
    }

    #[test]
    fn default_theme_has_no_tints() {
        let theme = Theme::default();
        assert_eq!(theme.tint(theme.ok, ROW_TINT), None);
        assert_eq!(theme.tint(theme.error, WORD_TINT), None);
        assert_eq!(theme.syntax, None);
    }

    #[test]
    fn unknown_name_lists_the_valid_ones() {
        let err = Theme::parse("solarized").unwrap_err();
        assert!(err.contains("solarized"));
        for (name, _) in PRESETS {
            assert!(err.contains(name), "missing {name}");
        }
    }

    #[test]
    fn non_default_presets_set_every_color() {
        for (name, preset) in PRESETS.iter().filter(|(n, _)| *n != "default") {
            let theme = preset();
            assert!(!colors(theme).contains(&Color::Reset), "{name}");
            assert_ne!(theme.text, theme.base, "{name}");
        }
    }
}
