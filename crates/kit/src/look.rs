//! Colours, distances and sizes. The colours come from the theme craft draws its panels with, so light, dark and high
//! contrast follow by themselves. No part of the window has a colour or a distance of its own.

use craft::theme::{ColorToken as T, Rgba, Tokens, over};
use craft::ui::runtime::env::Env;
use egui::{Color32, Stroke, Ui};

/// The colours of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The title bar, the row of tabs and the feet.
    pub frame: Color32,
    /// Panels and the control bar.
    pub pane: Color32,
    /// The ground of a field.
    pub field: Color32,
    /// What letters stand on.
    pub paper: Color32,
    /// The letters.
    pub ink: Color32,
    pub text: Color32,
    /// Words of less weight: captions, numbers under letters.
    pub quiet: Color32,
    /// Lines between the parts of the window.
    pub line: Color32,
    /// The thin edge of a control.
    pub edge: Color32,
    pub hover: Color32,
    /// What you hold: the accent, what lies behind it and words on it.
    pub hold: Color32,
    pub soft: Color32,
    pub on_hold: Color32,
    /// The lines of the heights behind letters, and guides.
    pub level: Color32,
    pub bad: Color32,
    pub warn: Color32,
    pub good: Color32,
}

fn colour(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

impl Look {
    pub fn of(ui: &Ui) -> Look {
        Look::from_tokens(Env::of(ui).tokens.tokens())
    }

    fn from_tokens(tokens: &Tokens) -> Look {
        let pane = tokens.color(T::SurfacePanel).with_alpha(u8::MAX);
        let on_pane = |token: T| colour(over(tokens.color(token), pane));
        let [r, g, b, _] = pane.0;
        let dark = u16::from(r) + u16::from(g) + u16::from(b) < 384;
        let paper = if dark { Color32::from_rgb(0x1b, 0x1d, 0x20) } else { Color32::WHITE };
        let ink = if dark { Color32::from_rgb(0xe6, 0xe7, 0xe9) } else { Color32::from_rgb(0x14, 0x16, 0x1a) };
        Look {
            frame: on_pane(T::SurfaceChrome),
            pane: colour(pane),
            field: on_pane(T::SurfaceSunken),
            paper,
            ink,
            text: on_pane(T::TextNormal),
            quiet: on_pane(T::TextMuted),
            line: on_pane(T::LineDivider),
            edge: on_pane(T::LineControlEdge),
            hover: on_pane(T::StateHover),
            hold: on_pane(T::AccentIndicator),
            soft: on_pane(T::AccentSoft),
            on_hold: on_pane(T::TextOnAccentIndicator),
            level: if dark { Color32::from_rgb(0x3b, 0x40, 0x47) } else { Color32::from_rgb(0xd3, 0xd7, 0xdc) },
            bad: on_pane(T::StatusBadSolid),
            warn: on_pane(T::StatusWarnSolid),
            good: on_pane(T::StatusGoodSolid),
        }
    }

    /// A line between two parts of the window.
    pub fn rule(&self) -> Stroke {
        Stroke::new(1.0, self.line)
    }
}

/// The distances: every gap is one of these.
pub mod gap {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// The sizes of the window's fixed parts, in points.
pub mod size {
    /// The control bar: two rows of controls.
    pub const BAR: f32 = 60.0;
    /// The row of tabs, and the widest and narrowest tab.
    pub const TABS: f32 = 30.0;
    pub const TAB: f32 = 160.0;
    pub const TAB_MIN: f32 = 80.0;
    /// The path below the tabs.
    pub const PATH: f32 = 28.0;
    /// The foot of a tab and of the Glyphs view.
    pub const FOOT: f32 = 28.0;
    /// The panels at the left and at the right.
    pub const LEFT: f32 = 150.0;
    pub const RIGHT: f32 = 232.0;
    /// The words of the window, and small ones.
    pub const WORDS: f32 = 12.0;
    pub const SMALL: f32 = 11.0;
    /// Icons in rows and buttons.
    pub const ICON: f32 = 16.0;
    /// The label before a field in a panel.
    pub const LABEL: f32 = 84.0;
    /// A control.
    pub const CONTROL: f32 = 24.0;
    /// The corners of what is drawn here: a chosen row, a tab.
    pub const RADIUS: f32 = 4.0;
}
