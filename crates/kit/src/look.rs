//! Colors, distances and sizes. The colors are those of the app's own theme (`theme`), which craft draws its panels with
//! too. No part of the window has a color or a distance of its own.

use std::cell::Cell;

use craft::theme::{ColorToken as T, Rgba, Size, Tokens, over};
use craft::ui::runtime::env::Env;
use egui::{Color32, Stroke, Ui};

use crate::accent;

/// The colors of the drawing area that a person can choose (12.2.4), and the size of nodes. Only the page has them: a panel's
/// [`Look::drawn`] is that of the app's own theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    pub corner: Color32,
    pub smooth: Color32,
    pub outline: Color32,
    /// The lines of the heights in the open letter, and the bands of the zones.
    pub height: Color32,
    pub zone: Color32,
    pub background: Color32,
    pub layers: Color32,
    /// The inside of the open letter, the grid behind a character, and the guides of a letter and of the font.
    pub fill: Color32,
    pub grid: Color32,
    /// The center lines of the square behind a character; its edge and face box are paler.
    pub square: Color32,
    pub guide: Color32,
    pub font_guide: Color32,
    /// How large nodes, handles and anchors are; 1 is normal.
    pub nodes: f32,
}

/// What a page is drawn with, light and dark, instead of the colors of the theme.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub paper: Color32,
    pub closer: Color32,
    pub wider: Color32,
    pub drawn: Drawn,
}

/// The colors of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub drawn: Drawn,
    /// The title bar and the feet.
    pub frame: Color32,
    /// The row of tabs, of the window and of the panels: a step darker than the panels.
    pub shade: Color32,
    /// The tab in front in the row of the window, and the lines between the tabs and under the row.
    pub tab: Color32,
    pub tab_line: Color32,
    /// Panels and the control bar.
    pub pane: Color32,
    /// What letters stand on, and the inside of fields.
    pub paper: Color32,
    /// The letters.
    pub ink: Color32,
    pub text: Color32,
    /// Words of less weight: captions, numbers under letters.
    pub quiet: Color32,
    /// The strokes of icons on buttons.
    pub icon: Color32,
    /// Lines between the parts of the window.
    pub line: Color32,
    /// The line between two areas that stand side by side.
    pub split: Color32,
    /// The thin edge of a control.
    pub edge: Color32,
    /// What is under the pointer.
    pub hover: Color32,
    /// The quiet ground of what stands apart in a list or a row: a card, the track of segments.
    pub band: Color32,
    /// The accent, for what one acts with: the chosen tool, main buttons, check boxes, links, focus and the letters one
    /// selected. `hold` for words, icons and lines, `soft` for the ground behind them, `fill` for a ground under `on_hold`.
    /// The theme alone says it ([`Look::from_tokens`]).
    pub hold: Color32,
    pub soft: Color32,
    pub fill: Color32,
    pub on_hold: Color32,
    /// The ground of the chosen row, page or option. Its words are `text`: in the dark the accent is hard to read on it.
    pub chosen: Color32,
    /// What is chosen, measured or dragged in the drawing. No accent: it stays apart from the red of what is wrong there.
    pub hand: Color32,
    /// Guide lines on the paper.
    pub hair: Color32,
    /// The lines of the heights behind letters.
    pub level: Color32,
    /// Letters the font doesn't have.
    pub pale: Color32,
    /// Letters of the masters and instances nobody drew.
    pub between: Color32,
    /// The room of the side in hand, and of the other sides.
    pub side: Color32,
    pub side_rest: Color32,
    /// The gap of two letters that kerning made wider; one it made closer has the color of `side`.
    pub wider: Color32,
    /// The track of a slider and of an axis, and the dots on it.
    pub track: Color32,
    pub dot: Color32,
    pub bad: Color32,
    pub warn: Color32,
    pub good: Color32,
    /// The dot on what isn't saved.
    pub unsaved: Color32,
    /// The marks a letter can carry: yellow, red, green; then blue and purple.
    pub marks: [Color32; 3],
    pub tints: [Color32; 2],
    /// Marks what is never in the exported font, such as backgrounds and versions: its words and signs, and pale as its ground
    /// ([`Look::apart_ground`]).
    pub apart: Color32,
    /// The sign of a component.
    pub component: Color32,
    /// The dashed guides at the italic angle.
    pub slant: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The app's own theme, light.
pub const LIGHT: Look = Look {
    drawn: Drawn {
        corner: rgb(0x1a5fd6),
        smooth: rgb(0x1a5fd6),
        outline: rgb(0x15171a),
        height: rgb(0xd5e2f7),
        zone: rgb(0xeff4fc),
        background: Color32::from_rgba_premultiplied(0x38, 0x34, 0x43, 0x99),
        layers: rgb(0x9aa1a9),
        nodes: 1.0,
        fill: Color32::from_rgba_premultiplied(3, 3, 3, 31),
        grid: rgb(0xd5e2f7),
        square: rgb(0x2a6fc4),
        guide: rgb(0x1a5fd6),
        font_guide: rgb(0xc0271b),
    },
    frame: rgb(0xe9ebed),
    shade: rgb(0xdddfe3),
    tab: rgb(0xf5f6f7),
    tab_line: rgb(0xc9ced3),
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
    hold: rgb(0x6e2541),
    soft: rgb(0xf0e0e6),
    fill: rgb(0x6e2541),
    on_hold: rgb(0xffffff),
    chosen: rgb(0xdfe2e6),
    hand: rgb(0x1a5fd6),
    hair: rgb(0xe9ebed),
    level: rgb(0xcfd3d7),
    pale: rgb(0xa3aab1),
    between: rgb(0x7d848b),
    side: rgb(0xbcd3f8),
    side_rest: rgb(0xeaedf0),
    wider: rgb(0xf6d88c),
    track: rgb(0xc5cad0),
    dot: rgb(0x9aa1a9),
    bad: rgb(0xc0271b),
    warn: rgb(0x9a5b00),
    good: rgb(0x0a7849),
    unsaved: rgb(0xe0a21b),
    marks: [rgb(0xe0a21b), rgb(0xd4483b), rgb(0x2f9e6b)],
    tints: [rgb(0x4a86e8), rgb(0x9a62c9)],
    apart: rgb(0x5d5670),
    component: rgb(0x0a7849),
    slant: rgb(0x8f7fd0),
};

/// The app's own theme, dark.
pub const DARK: Look = Look {
    drawn: Drawn {
        corner: rgb(0x6ea3ff),
        smooth: rgb(0x6ea3ff),
        outline: rgb(0xe4e6e9),
        height: rgb(0x273244),
        zone: rgb(0x1d232b),
        background: Color32::from_rgba_premultiplied(0x6f, 0x68, 0x83, 0x99),
        layers: rgb(0x6d747c),
        nodes: 1.0,
        fill: Color32::from_rgba_premultiplied(27, 28, 28, 31),
        grid: rgb(0x273244),
        square: rgb(0x5b93ee),
        guide: rgb(0x6ea3ff),
        font_guide: rgb(0xff7266),
    },
    frame: rgb(0x26282b),
    shade: rgb(0x141618),
    tab: rgb(0x2f3236),
    tab_line: rgb(0x33373b),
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
    hold: rgb(0xe08ba6),
    soft: rgb(0x4a2634),
    fill: rgb(0x94405f),
    on_hold: rgb(0xffffff),
    chosen: rgb(0x383c41),
    hand: rgb(0x6ea3ff),
    hair: rgb(0x2a2d30),
    level: rgb(0x41464b),
    pale: rgb(0x687078),
    between: rgb(0x858c94),
    side: rgb(0x2c4a7c),
    side_rest: rgb(0x26292c),
    wider: rgb(0x6b5420),
    track: rgb(0x4a5057),
    dot: rgb(0x6d747c),
    bad: rgb(0xff7266),
    warn: rgb(0xe3a94f),
    good: rgb(0x5cc794),
    unsaved: rgb(0xe0a21b),
    marks: [rgb(0xe0a21b), rgb(0xe5685c), rgb(0x45b883)],
    tints: [rgb(0x4a86e8), rgb(0x9a62c9)],
    apart: rgb(0xb9aedb),
    component: rgb(0x5cc794),
    slant: rgb(0x9d8ee0),
};

/// [`LIGHT`] for people who asked for more contrast: words nearly black, lines and edges that stand out.
pub const LIGHT_HIGH: Look = Look {
    shade: rgb(0xc9ced3),
    tab: rgb(0xffffff),
    tab_line: rgb(0x6d747c),
    text: rgb(0x000000),
    quiet: rgb(0x2f3337),
    icon: rgb(0x15171a),
    line: rgb(0x8a9097),
    split: rgb(0x6d747c),
    edge: rgb(0x5a6067),
    chosen: rgb(0xcfd3d8),
    hand: rgb(0x0b47a8),
    pale: rgb(0x6d747c),
    between: rgb(0x4a5057),
    dot: rgb(0x5a6067),
    bad: rgb(0x9c1c12),
    warn: rgb(0x6b3f00),
    good: rgb(0x06522f),
    ..LIGHT
};

/// [`DARK`] for people who asked for more contrast.
pub const DARK_HIGH: Look = Look {
    shade: rgb(0x000000),
    tab: rgb(0x3c4147),
    tab_line: rgb(0x9aa1a9),
    text: rgb(0xffffff),
    // The least that craft leaves as it is: it makes darker words lighter, and `Look::from_tokens` wouldn't know the theme.
    quiet: rgb(0xe1e4e7),
    icon: rgb(0xffffff),
    line: rgb(0x858c94),
    split: rgb(0x9aa1a9),
    edge: rgb(0x9aa1a9),
    hold: rgb(0xf0b3c6),
    fill: rgb(0x843753),
    chosen: rgb(0x454a50),
    hand: rgb(0x9cc0ff),
    pale: rgb(0x9aa1a9),
    between: rgb(0xc5cad0),
    dot: rgb(0xb9bfc6),
    bad: rgb(0xff9489),
    ..DARK
};

fn color(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// `top` as it is seen on `ground`.
pub(crate) fn on_ground(top: Rgba, ground: Color32) -> Color32 {
    color(over(top, Rgba([ground.r(), ground.g(), ground.b(), u8::MAX])))
}

impl Look {
    pub fn of(ui: &Ui) -> Look {
        let mut look = Look::from_tokens(Env::of(ui).tokens.tokens());
        if let Some([light, dark]) = ui.data(|data| data.get_temp::<[Color32; 2]>(apart_id())) {
            let chosen = if look.is_dark() { dark } else { light };
            look.apart = readable(chosen, look.is_dark());
        }
        let Some([light, dark]) = ui.data(|data| data.get_temp::<[Page; 2]>(page_id())) else { return look };
        let page = if look.is_dark() { dark } else { light };
        Look { paper: page.paper, side: page.closer, wider: page.wider, drawn: page.drawn, ..look }
    }

    pub(crate) fn is_dark(&self) -> bool {
        let [r, g, b, _] = self.pane.to_array();
        u16::from(r) + u16::from(g) + u16::from(b) < 384
    }

    /// The colors of the own theme, or for any other theme those craft has a token for.
    pub(crate) fn from_tokens(tokens: &Tokens) -> Look {
        let pane = tokens.color(T::SurfacePanel).with_alpha(u8::MAX);
        let on_pane = |token: T| color(over(tokens.color(token), pane));
        let (hold, soft) = (on_pane(T::AccentText), on_pane(T::AccentSoft));
        let (fill, on_hold) = (on_pane(T::AccentFill), on_pane(T::TextOnAccentFill));
        for own in [LIGHT, DARK, LIGHT_HIGH, DARK_HIGH] {
            if (color(pane), on_pane(T::TextNormal), on_pane(T::TextMuted)) == (own.pane, own.text, own.quiet) {
                return Look { hold, soft, fill, on_hold, ..own };
            }
        }
        let [r, g, b, _] = pane.0;
        let dark = u16::from(r) + u16::from(g) + u16::from(b) < 384;
        // Some themes fill what is chosen with their accent; the window writes on it in the color of its words.
        let soft = readable_ground(soft, &[hold, on_pane(T::TextNormal)], color(pane), hold);
        Look {
            frame: on_pane(T::SurfaceChrome),
            shade: on_pane(T::SurfaceBackground),
            tab: color(pane),
            tab_line: on_pane(T::LineDivider),
            pane: color(pane),
            // The ground of fields, menus and buttons. The canvas has the colors of its page.
            paper: on_pane(T::SurfaceRaised),
            text: on_pane(T::TextNormal),
            quiet: on_pane(T::TextMuted),
            icon: on_pane(T::TextNormal),
            line: on_pane(T::LineDivider),
            split: on_pane(T::LineBorder),
            edge: on_pane(T::LineControlEdge),
            hover: on_pane(T::StateHover),
            band: on_pane(T::StateHover),
            hold,
            soft,
            fill,
            on_hold,
            chosen: readable_ground(on_pane(T::StateSelected), &[on_pane(T::TextNormal)], color(pane), on_pane(T::TextNormal)),
            bad: on_pane(T::StatusBadSolid),
            warn: on_pane(T::StatusWarnSolid),
            good: on_pane(T::StatusGoodSolid),
            ..if dark { DARK } else { LIGHT }
        }
    }

    /// The ground of what is never in the exported font.
    pub fn apart_ground(&self) -> Color32 {
        // The same hue at one brightness: a dark color laid on thinly would only look gray.
        let [r, g, b, _] = self.apart.to_array();
        let bright = 206.0 / f32::from(r.max(g).max(b).max(1));
        let channel = |value: u8| (f32::from(value) * bright) as u8;
        Color32::from_rgb(channel(r), channel(g), channel(b)).gamma_multiply(0.15)
    }

    /// The ground of the line in hand, neutral on any paper: a little of the letters' own color.
    pub fn ground(&self) -> Color32 {
        self.ink.gamma_multiply(0.045)
    }

    /// A line between two parts of the window.
    pub fn rule(&self) -> Stroke {
        Stroke::new(1.0, self.line)
    }
}

/// `ground` where every one of `words` can be read on it, else `pane` with a little of `tint`.
fn readable_ground(ground: Color32, words: &[Color32], pane: Color32, tint: Color32) -> Color32 {
    if words.iter().all(|words| accent::contrast(*words, ground) >= 3.0) { ground } else { accent::mix(pane, tint, 0.14) }
}

fn apart_id() -> egui::Id {
    egui::Id::unique("color of what is not in the font")
}

/// The color a person chose for what is not in the font, light and dark, for the whole window.
pub fn set_apart(ctx: &egui::Context, chosen: [Color32; 2]) {
    ctx.data_mut(|data| data.insert_temp(apart_id(), chosen));
}

/// The hue of `chosen`, without its opacity, as dark as words on a light ground need it, or as light as those on a dark one.
fn readable(chosen: Color32, dark: bool) -> Color32 {
    let [r, g, b, _] = chosen.to_srgba_unmultiplied();
    let luma = 0.3 * f32::from(r) + 0.6 * f32::from(g) + 0.1 * f32::from(b);
    let channel = |value: u8| {
        let value = f32::from(value);
        if !dark && luma > 100.0 {
            (value * 100.0 / luma) as u8
        } else if dark && luma < 175.0 {
            (value + (255.0 - value) * (175.0 - luma) / (255.0 - luma)) as u8
        } else {
            value as u8
        }
    };
    Color32::from_rgb(channel(r), channel(g), channel(b))
}

fn page_id() -> egui::Id {
    egui::Id::unique("colors of the page")
}

/// Draws a page with the colors a person chose for it, light and dark.
pub fn on_page(ui: &mut Ui, page: [Page; 2], show: impl FnOnce(&mut Ui)) {
    ui.data_mut(|data| data.insert_temp(page_id(), page));
    show(ui);
    ui.data_mut(|data| data.remove::<[Page; 2]>(page_id()));
}

/// Draws a part of the window that stands on a page, such as its foot, without the colors of the page.
pub(crate) fn off_page(ui: &mut Ui, show: impl FnOnce(&mut Ui)) {
    let page = ui.data(|data| data.get_temp::<[Page; 2]>(page_id()));
    ui.data_mut(|data| data.remove::<[Page; 2]>(page_id()));
    show(ui);
    if let Some(page) = page {
        ui.data_mut(|data| data.insert_temp(page_id(), page));
    }
}

thread_local! {
    /// How dense the window is, and how dense what is being drawn: a drawing area is always Compact.
    static WINDOW: Cell<Size> = const { Cell::new(Size::Compact) };
    static HERE: Cell<Size> = const { Cell::new(Size::Compact) };
}

/// Everything is drawn as dense as `density` from now on. The app says it before it draws.
pub fn set_density(density: Size) {
    WINDOW.set(density);
    HERE.set(density);
}

/// How dense the window is.
pub(crate) fn window_density() -> Size {
    WINDOW.get()
}

/// How dense what is being drawn is.
pub(crate) fn density() -> Size {
    HERE.get()
}

/// Draws a part as dense as `density`.
pub fn as_dense<R>(density: Size, show: impl FnOnce() -> R) -> R {
    let before = HERE.replace(density);
    let shown = show();
    HERE.set(before);
    shown
}

/// `compact` or `comfortable`, as what is being drawn is.
fn dense(compact: f32, comfortable: f32) -> f32 {
    if HERE.get() == Size::Comfortable { comfortable } else { compact }
}

/// The distances: every gap is one of these. They follow the density.
pub mod gap {
    use super::dense;

    pub fn xs() -> f32 {
        dense(4.0, 6.0)
    }
    pub fn s() -> f32 {
        dense(8.0, 10.0)
    }
    pub fn m() -> f32 {
        dense(12.0, 14.0)
    }
    pub fn l() -> f32 {
        dense(16.0, 20.0)
    }
    pub fn xl() -> f32 {
        dense(24.0, 28.0)
    }
}

/// The sizes of the window's fixed parts, in points. The functions follow the density.
pub mod size {
    use craft::theme::Size;

    use super::dense;

    /// The height of a row or a bar with controls or words in it that is `compact` high in Compact.
    pub fn row(compact: f32) -> f32 {
        compact + control() - 24.0
    }

    /// How high a window or a panel opens whose rows need `compact` in Compact.
    pub fn opening(compact: f32) -> f32 {
        dense(compact, (compact * 1.2).round())
    }

    /// The control bar.
    pub fn bar() -> f32 {
        dense(60.0, 76.0)
    }
    /// The row of tabs, and the widest and narrowest tab.
    pub fn tabs() -> f32 {
        dense(30.0, 34.0)
    }
    pub const TAB: f32 = 160.0;
    pub const TAB_MIN: f32 = 80.0;
    /// The foot of a tab and of the Glyphs view. It belongs to the window, also where a drawing area makes room for it.
    pub fn foot() -> f32 {
        if super::window_density() == Size::Comfortable { 34.0 } else { 28.0 }
    }
    /// The panels at the left and at the right.
    pub fn left() -> f32 {
        dense(200.0, 212.0)
    }
    pub fn right() -> f32 {
        dense(232.0, 248.0)
    }
    /// The words of the window, and small ones.
    pub const WORDS: f32 = 12.0;
    pub const SMALL: f32 = 11.0;
    /// Icons in rows and buttons.
    pub const ICON: f32 = 16.0;
    /// The label before a field in a panel.
    pub const LABEL: f32 = 84.0;
    /// A control.
    pub fn control() -> f32 {
        dense(24.0, 30.0)
    }
    /// The corners of a control, of what is drawn here (a chosen row, a tab), and of menus.
    pub const RADIUS: f32 = 6.0;
    pub const RADIUS_MENU: f32 = 8.0;
    /// A list to pick from in a dialog: its height, its width with something beside it, and the width of that.
    pub const LISTED: f32 = 340.0;
    pub const PICKED: f32 = 372.0;
    pub const BESIDE: f32 = 268.0;
    /// A row of such a list that shows a word of a font in place of a name.
    pub fn tall() -> f32 {
        dense(36.0, 42.0)
    }
    /// A row with a large word of a font, and the letters in it.
    pub fn sample() -> f32 {
        dense(44.0, 50.0)
    }
    pub const SAMPLE_LETTER: f32 = 30.0;
    /// The list of dates with much beside it.
    pub const DATES: f32 = 186.0;
    /// The name above what stands beside a list.
    pub const TITLE: f32 = 14.0;
    /// Letters side by side: small ones to read through, and large ones, each in a cell of its own.
    pub const LETTER: f32 = 17.0;
    pub const LETTER_LARGE: f32 = 26.0;
    pub const LETTER_CELL: f32 = 36.0;
    /// A letter something is asked about, and the box around a part it is built from.
    pub const LETTER_ASKED: f32 = 34.0;
    pub const PART_BOX: f32 = 42.0;
    /// A row of a list of glyphs, with the code and what becomes of the glyph at its end.
    pub fn glyph_row() -> f32 {
        dense(32.0, 38.0)
    }
    /// A row of letters laid over each other and then one by one: its height, the em of the laid ones, the room they have,
    /// and the em of the others.
    pub const OVERLAY_ROW: f32 = 74.0;
    pub const OVERLAID: f32 = 58.0;
    pub const OVERLAID_ROOM: f32 = 96.0;
    pub const OVERLAID_LETTER: f32 = 40.0;
    /// The least width and the height of a cell with a letter as it was over the same one as it is now.
    pub const THEN_NOW: f32 = 104.0;
    pub const CODE: f32 = 44.0;
    pub const STATE: f32 = 150.0;
    /// The most height of the filter window: six steps and the longest fields.
    pub const FILTER_TALL: f32 = 640.0;
    /// A cell to click, with a letter over its name: its height and its least width.
    pub const CELL: f32 = 70.0;
    pub const CELL_LEAST: f32 = 64.0;
    /// Letters of the font in a row of a list, and the room for two of them.
    pub const LETTER_ROW: f32 = 21.0;
    pub const PAIR: f32 = 56.0;
    /// A number before and after in such a row.
    pub const NUMBERS: f32 = 92.0;
    /// The paper with a line of text in the font, and the letters on it.
    pub const STAGE: f32 = 100.0;
    pub const LETTER_STAGE: f32 = 60.0;
    /// A field for a number in a dialog.
    pub const FIELD: f32 = 70.0;
}
