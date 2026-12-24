//! The one place for the values of the new window's look: colours, distances and sizes (`docs/ui-places.md`). Everything under `places/` takes them from here; a literal colour or a distance of its own anywhere else
//! is a mistake.
//!
//! [`Look::of`] gives the colours and corners of the theme the pass is drawn in. [`LIGHT`] and [`DARK`] are those of the
//! theme GlyphCraft (`theme.rs`), and the only fixed values; any other theme's are made from its tokens (`looks.rs`).

use std::cell::Cell;

use craft::theme::{TextSize, TextSizeSteps};
use egui::{Color32, FontFamily, FontId, Stroke, Ui};

/// The colours and corners of a theme in one appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    /// The top bar and the line with the keys.
    pub frame: Color32,
    /// Panes, the options row and the row of weights.
    pub pane: Color32,
    /// What letters stand on, and the inside of fields.
    pub paper: Color32,
    /// The letters.
    pub ink: Color32,
    /// Words.
    pub text: Color32,
    /// Words of less weight: captions, numbers under letters.
    pub quiet: Color32,
    /// The strokes of icons on buttons.
    pub icon: Color32,
    /// The lines between the parts of the window.
    pub line: Color32,
    /// The line between two places that stand side by side.
    pub split: Color32,
    /// The thin edge of a control.
    pub edge: Color32,
    /// A control under the pointer, and the track of segments.
    pub hover: Color32,
    /// The band behind the places that belong together (Draw, Space, Kern).
    pub band: Color32,
    /// What you hold: the accent.
    pub hold: Color32,
    /// Behind what you hold.
    pub soft: Color32,
    /// Words on [`Look::hold`].
    pub on_hold: Color32,
    /// Guide lines on the paper.
    pub hair: Color32,
    /// Letters the font does not have.
    pub pale: Color32,
    /// Letters of the weights nobody drew.
    pub between: Color32,
    /// The room of the side you hold, and of the other sides.
    pub side: Color32,
    pub side_rest: Color32,
    /// The gap of two letters that kerning made wider; one it made closer has the colour of [`Look::side`].
    pub wider: Color32,
    /// The track of a slider and of the axis, and the dots on it.
    pub track: Color32,
    pub dot: Color32,
    pub dot_drawn: Color32,
    /// Something is wrong, and something to look at.
    pub bad: Color32,
    pub warn: Color32,
    /// Something is as it should be: a stem as thick as its kin.
    pub good: Color32,
    /// The dot on what has not been saved.
    pub unsaved: Color32,
    /// The marks a letter can carry: in progress, to be looked at, done.
    pub marks: [Color32; 3],
    /// The shade around menus and sheets, and over the window behind a sheet.
    pub shade: Color32,
    pub veil: Color32,
    /// The corners of controls, of chips, of the track of segments, of menus and of sheets.
    pub radius: f32,
    pub radius_chip: f32,
    pub radius_track: f32,
    pub radius_menu: f32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The theme GlyphCraft, light.
pub const LIGHT: Look = Look {
    dark: false,
    frame: rgb(0xe9ebed),
    pane: rgb(0xf5f6f7),
    paper: rgb(0xffffff),
    ink: rgb(0x15171a),
    text: rgb(0x1d1f22),
    quiet: rgb(0x5a6067),
    icon: rgb(0x3b4046),
    line: rgb(0xdcdfe2),
    split: rgb(0xc9ced3),
    edge: rgb(0xd3d7db),
    hover: rgb(0xe4e7ea),
    band: rgb(0xf0f2f3),
    hold: rgb(0x1a5fd6),
    soft: rgb(0xdbe7fc),
    on_hold: rgb(0xffffff),
    hair: rgb(0xe9ebed),
    pale: rgb(0xc3c8ce),
    between: rgb(0x7d848b),
    side: rgb(0xbcd3f8),
    side_rest: rgb(0xeaedf0),
    wider: rgb(0xf6d88c),
    track: rgb(0xc5cad0),
    dot: rgb(0x9aa1a9),
    dot_drawn: rgb(0x3b4046),
    bad: rgb(0xc0271b),
    warn: rgb(0x9a5b00),
    good: rgb(0x0a7849),
    unsaved: rgb(0xe0a21b),
    marks: [rgb(0xe0a21b), rgb(0xd4483b), rgb(0x2f9e6b)],
    shade: Color32::from_black_alpha(48),
    veil: Color32::from_black_alpha(46),
    radius: size::RADIUS,
    radius_chip: size::RADIUS_CHIP,
    radius_track: size::RADIUS_TRACK,
    radius_menu: size::RADIUS_MENU,
};

/// The theme GlyphCraft, dark.
pub const DARK: Look = Look {
    dark: true,
    frame: rgb(0x26282b),
    pane: rgb(0x1f2123),
    paper: rgb(0x17191b),
    ink: rgb(0xe4e6e9),
    text: rgb(0xd6d9dc),
    quiet: rgb(0x9aa1a9),
    icon: rgb(0xb9bfc6),
    line: rgb(0x33373b),
    split: rgb(0x454a50),
    edge: rgb(0x43484e),
    hover: rgb(0x303438),
    band: rgb(0x2d3033),
    hold: rgb(0x6ea3ff),
    soft: rgb(0x223555),
    on_hold: rgb(0x0d1a30),
    hair: rgb(0x2a2d30),
    pale: rgb(0x4d5359),
    between: rgb(0x858c94),
    side: rgb(0x2c4a7c),
    side_rest: rgb(0x26292c),
    wider: rgb(0x6b5420),
    track: rgb(0x4a5057),
    dot: rgb(0x6d747c),
    dot_drawn: rgb(0xb9bfc6),
    bad: rgb(0xff8579),
    warn: rgb(0xe3a94f),
    good: rgb(0x5cc794),
    unsaved: rgb(0xe0a21b),
    marks: [rgb(0xe0a21b), rgb(0xe5685c), rgb(0x45b883)],
    shade: Color32::from_black_alpha(140),
    veil: Color32::from_black_alpha(110),
    radius: size::RADIUS,
    radius_chip: size::RADIUS_CHIP,
    radius_track: size::RADIUS_TRACK,
    radius_menu: size::RADIUS_MENU,
};

impl Look {
    /// The look `ui` is drawn in.
    pub fn of(ui: &Ui) -> &'static Look {
        super::looks::of(ui)
    }

    /// A line between two parts of the window.
    pub fn rule(&self) -> Stroke {
        Stroke::new(1.0, self.line)
    }

    /// The edge of a control: the accent once it is under the pointer or holds the keyboard.
    pub fn control_edge(&self, active: bool) -> Stroke {
        if active { Stroke::new(1.5, self.hold) } else { Stroke::new(1.0, self.edge) }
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

/// The sizes of the window's parts and controls, in points.
pub mod size {
    /// The top bar, the options row, the line with the keys.
    pub const TOP: f32 = 44.0;
    pub const OPTIONS: f32 = 44.0;
    pub const KEYS: f32 = 28.0;
    /// The bar and the options row of a place that stands beside the first one.
    pub const GUEST: f32 = 36.0;
    /// The panes as they first open, and how far they can be dragged.
    pub const LEFT: f32 = 232.0;
    pub const RIGHT: f32 = 256.0;
    pub const PANE: std::ops::RangeInclusive<f32> = 168.0..=480.0;
    /// The least room a place keeps in its middle.
    pub const MIDDLE_MIN: f32 = 240.0;
    /// Buttons, fields and segments.
    pub const CONTROL: f32 = 28.0;
    pub const ICON_BUTTON: f32 = 32.0;
    pub const ICON: f32 = 20.0;
    pub const ICON_SMALL: f32 = 16.0;
    /// The corners the theme GlyphCraft has; draw with [`Look::radius`](super::Look::radius) and its kin.
    pub const RADIUS: f32 = 6.0;
    pub const RADIUS_CHIP: f32 = 5.0;
    pub const RADIUS_TRACK: f32 = 7.0;
    pub const RADIUS_MENU: f32 = 9.0;
    /// The row of weights: the letter's size and the row's heights.
    pub const WEIGHT_LETTER: f32 = 56.0;
    pub const WEIGHTS: f32 = 116.0;
    /// Words.
    pub const TEXT: f32 = 13.0;
    pub const SMALL: f32 = 12.0;
    pub const CAPTION: f32 = 11.0;
    pub const TITLE: f32 = 15.0;
    /// Numbers written on the paper beside a letter.
    pub const ON_PAPER: f32 = 14.0;
    /// How deep a ruler is, and its numbers.
    pub const RULER: f32 = 15.0;
    pub const RULER_NUMBER: f32 = 9.0;
    /// The window widths below which the top bar gives up air.
    pub const NARROW: f32 = 1320.0;
    pub const NARROWEST: f32 = 1080.0;
}

thread_local! {
    /// What the text size of the settings multiplies every size of words by, on the window's thread.
    static WORDS: Cell<f32> = const { Cell::new(1.0) };
}

/// Draws words in `size` from now on. The app calls it before each pass.
pub fn set_text_size(size: TextSize) {
    WORDS.set(TextSizeSteps::default().factor(size));
}

/// A size of words in the text size of the settings, on whole points as craft's are.
fn worded(size: f32) -> f32 {
    let factor = WORDS.get();
    if factor == 1.0 { size } else { (size * factor).round() }
}

/// The regular face at `size`, in the text size of the settings.
pub fn font(size: f32) -> FontId {
    FontId::new(worded(size), FontFamily::Proportional)
}

/// The semibold face at `size`, in the text size of the settings.
pub fn bold(size: f32) -> FontId {
    FontId::new(worded(size), super::kit::text::semibold())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contrast of two colours, as WCAG counts it.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let l = |c: Color32| {
            let [r, g, b, _] = egui::Rgba::from(c).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (l(a), l(b));
        if a > b { a / b } else { b / a }
    }

    #[test]
    fn words_can_be_read_on_every_surface_in_both_sets() {
        for look in [&LIGHT, &DARK] {
            for on in [look.frame, look.pane, look.paper] {
                assert!(contrast(look.text, on) > 7.0, "{:?} on {on:?}", look.text);
                assert!(contrast(look.quiet, on) > 4.5, "{:?} on {on:?}", look.quiet);
                assert!(contrast(look.hold, on) > 4.5, "{:?} on {on:?}", look.hold);
                assert!(contrast(look.warn, on) > 4.5, "{:?} on {on:?}", look.warn);
                assert!(contrast(look.good, on) > 4.5, "{:?} on {on:?}", look.good);
            }
            assert!(contrast(look.on_hold, look.hold) > 4.5);
            assert!(contrast(look.hold, look.soft) > 4.0);
        }
    }

    #[test]
    fn the_text_size_reaches_the_words() {
        set_text_size(TextSize::Large);
        assert_eq!((font(12.0).size, bold(12.0).size), (16.0, 16.0));
        set_text_size(TextSize::Small);
        assert_eq!(font(size::TEXT).size, size::TEXT);
    }
}
