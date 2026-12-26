//! The one place for the values of the new window's look: colours, distances and sizes (`docs/ui-places.md`). Everything under `places/` takes them from here; a literal colour or a distance of its own anywhere else
//! is a mistake.
//!
//! [`Look::of`] gives the colours and corners of the theme the pass is drawn in. [`LIGHT`] and [`DARK`] are those of the
//! theme GlyphCraft (`theme.rs`), and the only fixed values; any other theme's are made from its tokens (`looks.rs`).

use std::cell::Cell;

use craft::theme::sizes::{self, Preset};
use craft::theme::{Size, TextSize, TextSizeSteps};
use egui::{Color32, ColorImage, FontFamily, FontId, Stroke, Ui};
use glyphcraft_model::ColorLabel;

use crate::app::models::cell_marks::label_rgb;

/// The tint that leaves a picture its own colors.
pub const AS_IT_IS: Color32 = Color32::WHITE;

/// A color that is the font's own data, as the one of a status: it is the same under every theme.
pub fn of_the_font([r, g, b, a]: [f64; 4]) -> Color32 {
    // A float cast to u8 stops at the ends of its range.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = |v: f64| (v * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(byte(r), byte(g), byte(b), byte(a))
}

/// As [`of_the_font`], for the color of a label.
pub fn of_a_label(label: ColorLabel) -> Color32 {
    let [r, g, b] = label_rgb(label);
    Color32::from_rgb(r, g, b)
}

/// A picture that was drawn, for a texture: its pixels as red, green, blue and alpha, the colors multiplied by alpha.
pub fn drawn_picture(size: [usize; 2], pixels: &[u8]) -> ColorImage {
    ColorImage::from_rgba_premultiplied(size, pixels)
}

/// The colours and corners of a theme in one appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    /// The top bar and the row at the bottom.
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
    /// The quiet ground of what stands apart in a list or a row: a cell in hand, a card.
    pub band: Color32,
    /// What you hold: the accent.
    pub hold: Color32,
    /// Behind what you hold.
    pub soft: Color32,
    /// Words on [`Look::hold`].
    pub on_hold: Color32,
    /// Guide lines on the paper.
    pub hair: Color32,
    /// The lines of the heights behind letters: baseline, x-height, cap height, ascender, descender. Only `metric_line` of
    /// the canvas's tokens reads it: the person can choose another color.
    pub level: Color32,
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
    /// The two color labels after those of [`Look::marks`]: blue and purple.
    pub tints: [Color32; 2],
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
    band: rgb(0xeceef0),
    hold: rgb(0x1a5fd6),
    soft: rgb(0xdbe7fc),
    on_hold: rgb(0xffffff),
    hair: rgb(0xe9ebed),
    level: rgb(0xcfd3d7),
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
    tints: [rgb(0x4a86e8), rgb(0x9a62c9)],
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
    level: rgb(0x41464b),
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
    tints: [rgb(0x4a86e8), rgb(0x9a62c9)],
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

    /// The look of the window `painter` draws in, for a drawing that is handed no `Ui`.
    pub fn of_painter(painter: &egui::Painter) -> &'static Look {
        super::looks::of_painter(painter)
    }

    /// The dots of the five color labels.
    pub fn labels(&self) -> [Color32; 5] {
        let ([orange, red, green], [blue, purple]) = (self.marks, self.tints);
        [orange, red, green, blue, purple]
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

/// The sizes of the window's parts and controls, in points. The functions give what follows the interface size of the
/// settings ([`Sizes`]).
pub mod size {
    use super::SIZES;

    /// The row of the menus, as high as craft's title bar.
    pub fn menus() -> f32 {
        SIZES.get().menus
    }

    /// The row of the places.
    pub fn top() -> f32 {
        SIZES.get().top
    }

    /// The options row.
    pub fn options() -> f32 {
        SIZES.get().options
    }

    /// The row at the bottom.
    pub fn foot() -> f32 {
        SIZES.get().foot
    }

    /// The bar and the options row of a place that stands beside the first one.
    pub fn guest() -> f32 {
        SIZES.get().guest
    }

    /// Buttons, fields and segments.
    pub fn control() -> f32 {
        SIZES.get().control
    }

    /// The width of a button that is only an icon; it is [`control`] high.
    pub fn icon_button() -> f32 {
        SIZES.get().icon_button
    }

    /// The side of an icon.
    pub fn icon() -> f32 {
        SIZES.get().icon
    }

    /// The height of a row of a list that is `compact` high in the interface size Compact.
    pub fn row(compact: f32) -> f32 {
        compact + SIZES.get().row
    }

    /// The height of a line of words that is `compact` high in the interface size Compact.
    pub fn line(compact: f32) -> f32 {
        compact + SIZES.get().line
    }

    /// The panes as they first open, and how far they can be dragged.
    pub const LEFT: f32 = 232.0;
    pub const RIGHT: f32 = 256.0;
    pub const PANE: std::ops::RangeInclusive<f32> = 168.0..=480.0;
    /// The least room a place keeps in its middle.
    pub const MIDDLE_MIN: f32 = 240.0;
    /// The corners the theme GlyphCraft has; draw with [`Look::radius`](super::Look::radius) and its kin.
    pub const RADIUS: f32 = 6.0;
    pub const RADIUS_CHIP: f32 = 5.0;
    pub const RADIUS_TRACK: f32 = 7.0;
    pub const RADIUS_MENU: f32 = 8.0;
    /// The strip of the axes: the letter's size and the strip's height.
    pub const WEIGHT_LETTER: f32 = 56.0;
    pub const WEIGHTS: f32 = 124.0;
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

/// The sizes of the parts every panel is made of (`kit::panel`), in points. The functions follow the interface size of the
/// settings, as those of [`size`] do.
pub mod part {
    use super::SIZES;

    /// What a control has grown by since Compact.
    fn grown() -> f32 {
        SIZES.get().control - super::Sizes::COMPACT.control
    }

    /// The column of icons whose panels open over the canvas.
    pub const ICONS: f32 = 36.0;
    /// The width of a panel as it opens, and the least one.
    pub const WIDTH: f32 = 256.0;
    pub const LEAST: f32 = 232.0;
    /// The margin at both sides of a panel, and that of a dialog.
    pub const SIDE: f32 = 12.0;
    pub const DIALOG_SIDE: f32 = 16.0;
    /// The distances: between a sign and its value, between rows, between fields, and under a section.
    pub const XS: f32 = 4.0;
    pub const S: f32 = 6.0;
    pub const M: f32 = 8.0;
    pub const L: f32 = 12.0;

    /// The row of the tabs, the head of a section, and the head of what is selected.
    pub fn tabs() -> f32 {
        SIZES.get().tabs()
    }
    pub fn head() -> f32 {
        32.0 + grown()
    }
    pub fn what() -> f32 {
        44.0 + grown()
    }

    /// A field, a list, a button with words, segments and a switch.
    pub fn field() -> f32 {
        26.0 + grown()
    }
    /// The room craft's field keeps before its text.
    pub fn field_room() -> f32 {
        SIZES.get().field_room
    }
    /// A field of `lines` lines.
    pub fn long(lines: usize) -> f32 {
        field() + lines.saturating_sub(1) as f32 * super::size::line(LINE)
    }
    /// A row of a list, a row of the tree of layers, and the row of the words over a list.
    pub fn row() -> f32 {
        28.0 + grown()
    }
    pub fn layer() -> f32 {
        30.0 + grown()
    }
    /// The row of a font file, with a sample of it.
    pub fn file() -> f32 {
        46.0 + grown()
    }
    pub fn over_list() -> f32 {
        26.0 + grown()
    }
    /// The bottom row of a panel, and that of a dialog.
    pub fn foot() -> f32 {
        36.0 + grown()
    }
    pub fn dialog_foot() -> f32 {
        50.0 + grown()
    }
    /// A chip, a check, and a button that is only an icon: in a bar or the dock; in a head, at the end of fields and in the bottom row; and in a
    /// row of a list.
    pub fn chip() -> f32 {
        22.0 + grown()
    }
    pub fn check() -> f32 {
        22.0 + grown()
    }
    pub fn icon() -> f32 {
        28.0 + grown()
    }
    pub fn slot() -> f32 {
        24.0 + grown()
    }
    pub fn row_icon() -> f32 {
        22.0 + grown()
    }
    /// The strip of glyphs: its height, the least width of one, and the size its glyphs are drawn at.
    pub fn strip() -> f32 {
        32.0 + grown()
    }
    pub const STRIP_LEAST: f32 = 26.0;
    pub const STRIP_GLYPH: f32 = 20.0;
    /// The glyphs a row of a list has in place of words.
    pub const ROW_GLYPH: f32 = 14.0;

    /// A line of words in a field of several lines.
    const LINE: f32 = 18.0;
    /// How far the slot and the icons of a head stand out over the margin.
    pub const OUT: f32 = 6.0;
    /// The square with the picture of what is selected.
    pub const PICTURE: f32 = 28.0;
    /// The widest the words before the fields of a form get: in a panel and in a dialog. And their distance to the fields.
    pub const WORDS: f32 = 118.0;
    pub const DIALOG_WORDS: f32 = 180.0;
    pub const AFTER_WORDS: f32 = 10.0;
    /// The least of its body a dialog shows over its buttons, however small its window.
    pub const DIALOG_LEAST: f32 = 64.0;
    /// The room in a field before its text, that of its chevron, of its arrows, and the side of a sign and of a chevron.
    pub const INSET: f32 = 8.0;
    pub const CHEVRON_ROOM: f32 = 18.0;
    pub const ARROWS: f32 = 14.0;
    pub const SIGN: f32 = 14.0;
    pub const CHEVRON: f32 = 10.0;
    pub const ARROW: f32 = 8.0;
    /// The field beside a slider; the slider's track, thumb and the dots on it.
    pub const SLIDER_FIELD: f32 = 64.0;
    pub const TRACK: f32 = 2.0;
    pub const THUMB: f32 = 6.0;
    pub const THUMB_EDGE: f32 = 2.0;
    pub const DOT: f32 = 3.0;
    /// A switch and its knob, and the box of a check.
    pub const SWITCH: [f32; 2] = [28.0, 16.0];
    pub const KNOB: f32 = 6.0;
    pub const BOX: f32 = 14.0;
    pub const BOX_CORNER: f32 = 3.0;
    /// The reference point, and a dot of it: at rest and chosen.
    pub const REFERENCE: f32 = 58.0;
    pub const REFERENCE_DOTS: [f32; 2] = [2.0, 4.0];
    /// A color label: the room to press, the dot and the ring around the chosen one.
    pub const LABEL: f32 = 22.0;
    pub const LABEL_DOT: f32 = 6.0;
    /// A swatch of a color.
    pub const SWATCH: f32 = 20.0;
    pub const SWATCH_CORNER: f32 = 4.0;
    /// A row of the tree of layers: the eye, the chevron, a step inwards, the picture and the sign of export.
    pub const EYE: f32 = 28.0;
    pub const FOLD: f32 = 18.0;
    pub const STEP: f32 = 14.0;
    pub const THUMBNAIL: [f32; 2] = [26.0, 24.0];
    /// A popover, and the list with search in one.
    pub const POPOVER: f32 = 216.0;
    pub const FIND_HEIGHT: f32 = 296.0;
    /// The room to drop something in, and what stands in an empty list.
    pub const DROP: f32 = 64.0;
    /// Words: text, the title of what is selected, and the head of a list.
    pub const TEXT: f32 = 12.0;
    pub const TITLE: f32 = 13.0;
    pub const OVER_LIST: f32 = 11.0;
    /// What is off shows this much of its colour.
    pub const OFF: f32 = 0.38;
    /// The same of a layer that is hidden, and of a row that is dragged away.
    pub const HIDDEN: f32 = 0.45;
    pub const DRAGGED: f32 = 0.4;
}

/// The sizes that follow the interface size of the settings. In Compact they are this window's own; in Comfortable each
/// has grown by as much as the size craft gives the same part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// Craft's `size.bar.title`, the height the other apps of the family show their menu bar in.
    pub menus: f32,
    pub top: f32,
    pub options: f32,
    pub foot: f32,
    pub guest: f32,
    pub control: f32,
    pub icon_button: f32,
    /// Craft's `size.icon.md`, which the other apps of the family show their icons at.
    pub icon: f32,
    /// What a row of a list, a line of words and the words themselves have grown by.
    pub row: f32,
    pub line: f32,
    pub words: f32,
    /// The room craft's field keeps before its text.
    pub field_room: f32,
}

impl Sizes {
    /// The sizes in Compact.
    const COMPACT: Sizes = Sizes {
        menus: 32.0,
        top: 42.0,
        options: 40.0,
        foot: 26.0,
        guest: 36.0,
        control: 28.0,
        icon_button: 32.0,
        icon: 16.0,
        row: 0.0,
        line: 0.0,
        words: 0.0,
        field_room: 6.0,
    };

    /// The row of the tabs over a panel.
    pub fn tabs(&self) -> f32 {
        32.0 + self.control - Sizes::COMPACT.control
    }

    /// The sizes in the interface size `interface`.
    pub fn of(interface: Size) -> Sizes {
        let (now, compact) = (&sizes::builtin(interface).base, &sizes::builtin(Size::Compact).base);
        let grown = |part: fn(&Preset) -> f32| part(now) - part(compact);
        let own = Sizes::COMPACT;
        let control = grown(|p| p.size.control.md);
        Sizes {
            menus: now.size.bar.title,
            top: own.top + grown(|p| p.size.bar.title),
            options: own.options + grown(|p| p.size.bar.options),
            foot: own.foot + grown(|p| p.size.bar.status),
            guest: own.guest + grown(|p| p.size.bar.options_narrow),
            control: own.control + control,
            icon_button: own.icon_button + control,
            icon: now.size.icon.md,
            row: grown(|p| p.size.row.item),
            line: grown(|p| p.size.row.text),
            words: grown(|p| p.typography.body.size),
            field_room: now.space.pad.control,
        }
    }
}

thread_local! {
    /// The sizes of the window, on its thread.
    static SIZES: Cell<Sizes> = const { Cell::new(Sizes::COMPACT) };
    /// What the text size of the settings multiplies every size of words by, on the window's thread.
    static WORDS: Cell<f32> = const { Cell::new(1.0) };
}

/// Draws in the interface size `interface` and the text size `text` from now on. The app calls it before each pass.
pub fn set_sizes(interface: Size, text: TextSize) {
    SIZES.set(Sizes::of(interface));
    WORDS.set(TextSizeSteps::default().factor(text));
}

/// A size of words in the interface size and the text size of the settings, on whole points as craft's are.
fn worded(size: f32) -> f32 {
    let (size, factor) = (size + SIZES.get().words, WORDS.get());
    if factor == 1.0 { size } else { (size * factor).round() }
}

/// The regular face at `size`, in the sizes of the settings.
pub fn font(size: f32) -> FontId {
    FontId::new(worded(size), FontFamily::Proportional)
}

/// The semibold face at `size`, in the sizes of the settings.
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
        set_sizes(Size::Compact, TextSize::Large);
        assert_eq!((font(12.0).size, bold(12.0).size), (16.0, 16.0));
        set_sizes(Size::Compact, TextSize::Small);
        assert_eq!(font(size::TEXT).size, size::TEXT);
    }

    #[test]
    fn the_interface_size_reaches_icons_controls_and_words_and_nothing_is_smaller_than_crafts() {
        assert_eq!(Sizes::of(Size::Compact), Sizes::COMPACT);
        for interface in [Size::Compact, Size::Comfortable] {
            set_sizes(interface, TextSize::Small);
            let craft = &sizes::builtin(interface).base;
            assert_eq!(size::icon(), craft.size.icon.md);
            assert!(size::control() >= craft.size.control.md && size::icon_button() >= craft.size.control.md, "{interface:?}");
            assert!(size::top() >= craft.size.bar.title && size::options() >= craft.size.bar.options, "{interface:?}");
            assert!(size::foot() >= craft.size.bar.status && size::guest() >= craft.size.bar.options_narrow, "{interface:?}");
            assert!(size::row(32.0) >= craft.size.row.item && font(size::TEXT).size >= craft.typography.body.size, "{interface:?}");
        }
        let grown = (size::icon(), size::control(), size::row(32.0), font(size::TEXT).size);
        assert!(grown.0 > 16.0 && grown.1 > 28.0 && grown.2 > 32.0 && grown.3 > size::TEXT, "{grown:?}");
        set_sizes(Size::Compact, TextSize::Small);
    }
}
