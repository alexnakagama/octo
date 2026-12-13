//! The icon drawn next to a pane's name to tell agent profiles apart.

use ratatui::style::Color;

use crate::theme::Theme;

/// Claude's orange, the only built-in color that doesn't follow the theme.
const CLAUDE: Color = Color::from_u32(0xD97757);

/// Whether icons are drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IconStyle {
    #[default]
    Unicode,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileIcon {
    pub glyph: String,
    /// `None` takes the color from the theme.
    pub color: Option<Color>,
}

/// The built-in icons and the user's changes to them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IconSet {
    pub style: IconStyle,
    /// Icons by profile name; each beats the built-in one.
    pub overrides: Vec<(String, ProfileIcon)>,
}

impl IconSet {
    /// The glyph and color of `profile`, or `None` when icons are off.
    pub fn for_profile(&self, profile: &str, theme: &Theme) -> Option<(String, Color)> {
        if self.style == IconStyle::Off {
            return None;
        }
        let (glyph, color) = match self.overrides.iter().find(|(name, _)| name == profile) {
            Some((_, icon)) => (icon.glyph.as_str(), icon.color),
            None => match profile {
                "claude" => ("✻", Some(CLAUDE)),
                "codex" => ("❂", None),
                "shell" => ("$", None),
                _ => ("›", None),
            },
        };
        let color = color.unwrap_or(if profile == "codex" {
            theme.text
        } else {
            theme.muted
        });
        Some((glyph.to_owned(), color))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(set: &IconSet, profile: &str, theme: &Theme) -> (String, Color) {
        set.for_profile(profile, theme).expect("icons are on")
    }

    fn overriding(profile: &str, glyph: &str, color: Option<Color>) -> IconSet {
        let glyph = glyph.to_owned();
        IconSet {
            overrides: vec![(profile.to_owned(), ProfileIcon { glyph, color })],
            ..IconSet::default()
        }
    }

    #[test]
    fn built_in_profiles_have_default_icons() {
        let theme = Theme::default();
        let set = IconSet::default();
        assert_eq!(icon(&set, "claude", &theme), ("✻".into(), CLAUDE));
        assert_eq!(icon(&set, "codex", &theme), ("❂".into(), theme.text));
        assert_eq!(icon(&set, "shell", &theme), ("$".into(), theme.muted));
    }

    #[test]
    fn an_override_beats_the_built_in_icon() {
        let theme = Theme::default();
        let set = overriding("claude", "C", Some(Color::Red));
        assert_eq!(icon(&set, "claude", &theme), ("C".into(), Color::Red));
        assert_eq!(icon(&set, "shell", &theme), ("$".into(), theme.muted));
    }

    #[test]
    fn off_draws_nothing() {
        let set = IconSet {
            style: IconStyle::Off,
            ..overriding("claude", "C", None)
        };
        assert_eq!(set.for_profile("claude", &Theme::default()), None);
    }

    #[test]
    fn an_unknown_profile_gets_a_muted_marker() {
        let theme = Theme::default();
        let set = IconSet::default();
        assert_eq!(icon(&set, "aider", &theme), ("›".into(), theme.muted));
    }

    #[test]
    fn a_missing_color_comes_from_the_theme() {
        let (_, theme) = Theme::presets()
            .find(|(name, _)| *name == "catppuccin-latte")
            .expect("a preset");
        let set = overriding("codex", "X", None);
        assert_eq!(icon(&set, "codex", &theme), ("X".into(), theme.text));
        let set = overriding("aider", "A", None);
        assert_eq!(icon(&set, "aider", &theme), ("A".into(), theme.muted));
    }
}
