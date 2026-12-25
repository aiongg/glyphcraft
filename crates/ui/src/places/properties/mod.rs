//! Properties: the values of the one thing that is selected, the same in every place. Another kind of thing selected, another
//! form; with nothing selected the values of the master in use.
//!
//! A place says what is selected as a [`Thing`] and has [`Properties`] show it: Edit in its panel
//! (`edit::panels::properties`), the others in their right pane. There is one file for each card of the design, named after
//! it: `p04_corner.rs` is card P4, `l05_range.rs` is card L5 of Layers.
//!
//! # To fill a form
//!
//! 1. Write `Form::show` in its file. It draws into the scrolling body of the panel, over the whole width: first
//!    `kit::panel::what` with the kind and the name of the thing, then `Section::bare` for the fields without a head, then a
//!    `Section` for each head. The parts keep the margins, and every field comes from `kit::panel`.
//! 2. What must last from pass to pass is a field of `Form`: an open popover, a row that is selected. Each place has forms of
//!    its own, so nothing goes over from one place to the other.
//! 3. Read the font from `cx.view.doc.font`, the letter from `cx.glyph`, where one stands from `cx.view`, the nodes and shapes that are
//!    selected on the canvas from `cx.old_window().tools.selection`, and what else the thing is from [`Of::thing`]. A form
//!    of a line, a side or a pair changes the canvas through [`Of::canvas`], which only Edit has.
//! 4. Change the font by a command: `cx.run`, or `kit::panel::follow` for a number that is dragged.
//! 5. Set `READY` to `true`, and take what the place showed before out in the same change.
//!
//! What several forms show (spacing, handles, position) stands in the file of the first of them as a `pub(super)` function.
//! What follows the form of anything drawn ([`between`], [`color`]) comes by itself.
//! Another kind of thing is a variant of [`Thing`], a file, and a line in `forms!`.

pub mod arrange;
pub mod between;
pub mod color;
mod corners;
pub mod hand;
pub mod l05_range;
pub mod location;
mod nodes;
#[cfg(test)]
mod nodes_tests;
pub mod p01_master;
pub mod p02_glyph;
pub mod p03_composite;
pub mod p04_corner;
pub mod p05_smooth;
pub mod p06_nodes;
pub mod p07_handle;
pub mod p08_path;
pub mod p09_open_path;
pub mod p10_paths;
pub mod p11_component;
pub mod p12_smart;
pub mod p13_anchor;
pub mod p14_guide;
pub mod p15_picture;
pub mod p16_behind;
pub mod p17_color;
pub mod p18_line;
pub mod p19_side;
pub mod p20_pair;
pub mod p21_every_master;
pub mod p22_hint;
pub mod p24_glyphs;
pub mod p25_missing;
pub mod p26_missing_composite;
pub mod p27_mark;
pub mod p28_groups;
pub mod p29_style;
pub mod p30_axis;
pub mod p31_feature;
#[cfg(test)]
mod paths_tests;
mod shapes;
mod stroke;
#[cfg(test)]
mod things_tests;

use std::sync::Arc;

use egui::Ui;
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_model::{Glyph, Shape};

use super::PlaceCx;
use super::doors::Rows;
use super::edit::Canvas;
use super::edit::kern::Kern;
use super::edit::texts::TextId;
use super::kit::panel;
use super::shared::line::Side;
use crate::app::tongue::Tongue;

/// What is selected. What stands in it is what the form needs and cannot read from the font, the held glyph and the
/// selection on the canvas.
#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    /// Nothing: the master in use, which `cx.view.weight` says.
    Master,
    /// A glyph with a drawing of its own.
    Glyph(Arc<str>),
    /// A glyph with components.
    Composite(Arc<str>),
    Corner,
    Smooth,
    /// Several nodes, or things of several kinds.
    Nodes,
    Handle,
    Path,
    OpenPath,
    Paths,
    Component,
    Smart,
    Anchor,
    Guide,
    /// The picture in the background of the glyph.
    Picture,
    /// A row of the background in Layers, by its key there: a glyph, a style or the last saved state.
    Behind(String),
    /// A color layer, by the id of its layer.
    Color(String),
    /// A range or intermediate drawing in Layers, by the id of its layer.
    Range(String),
    Line(TextId),
    Side {
        glyph: Arc<str>,
        side: Side,
    },
    /// The first and the second glyph, as they are read.
    Pair(Arc<str>, Arc<str>),
    /// A node while the changes go to all masters.
    EveryMaster,
    Hint,
    Glyphs(Vec<Arc<str>>),
    /// A glyph the font lacks: its name, or in Edit the character of the text.
    Missing(Arc<str>),
    /// One it lacks and can make of components.
    MissingComposite(Arc<str>),
    /// The mark that is selected, by its glyph, on the glyph that is held.
    Mark(Arc<str>),
    /// A style, by its place among the font's instances.
    Style(usize),
    /// An axis, by its place in the font.
    Axis(usize),
    /// A feature, by its place in the font.
    Feature(usize),
}

impl Thing {
    /// The glyph as a whole.
    pub fn of_glyph(glyph: &Glyph) -> Thing {
        let name = Arc::from(glyph.name.as_str());
        let composed = glyph
            .layers
            .iter()
            .filter(|layer| layer.is_master_layer())
            .any(|layer| layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(_))));
        if composed { Thing::Composite(name) } else { Thing::Glyph(name) }
    }

    /// Where the forms keep how far they are scrolled: a node that becomes smooth stays where it is.
    fn body(&self) -> &'static str {
        match self {
            Thing::Corner | Thing::Smooth | Thing::EveryMaster => "node",
            Thing::Glyph(_) | Thing::Composite(_) => "glyph",
            Thing::Path | Thing::OpenPath => "path",
            _ => self.file(),
        }
    }
}

/// What a form is handed beside the [`PlaceCx`].
pub struct Of<'a> {
    pub thing: &'a Thing,
    /// The canvas, in Edit.
    pub canvas: Option<&'a mut Canvas>,
    /// The Kerning tool, in Edit.
    pub kern: Option<&'a mut Kern>,
    /// The glyph that was pressed in the form of several glyphs or of a missing one. The window may hold it already, so
    /// the place chooses it itself.
    pub to: Option<Arc<str>>,
}

impl<'a> Of<'a> {
    /// `thing` in a place without the canvas of Edit.
    pub fn new(thing: &'a Thing) -> Of<'a> {
        Of { thing, canvas: None, kern: None, to: None }
    }
}

/// What stands after the form of a thing in the drawing: how a node travels between masters, and the colors.
fn after(ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
    let whole = matches!(of.thing, Thing::Glyph(_) | Thing::Composite(_) | Thing::Color(_));
    let nodes = matches!(of.thing, Thing::Corner | Thing::Smooth | Thing::EveryMaster | Thing::Handle | Thing::Nodes);
    let drawn = whole || nodes || matches!(of.thing, Thing::Path | Thing::OpenPath | Thing::Paths);
    if let Some(canvas) = of.canvas.as_deref_mut().filter(|_| drawn) {
        between::show(ui, cx);
        color::show(ui, canvas, cx);
    }
}

/// Names the file of each thing.
macro_rules! forms {
    ($($file:ident: $thing:ident,)*) => {
        /// The forms of one place, with what they keep from pass to pass.
        #[derive(Default)]
        pub struct Properties {
            $($file: $file::Form,)*
            /// The rows of the parts that are selected in the form of nodes or paths.
            doors: Option<Rows>,
        }

        impl Properties {
            fn form(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
                let thing = of.thing;
                match thing {
                    $(Thing::$thing { .. } => self.$file.show(ui, of, cx),)*
                }
                self.doors = shapes::rows(of, cx);
                after(ui, of, cx);
            }
        }

        impl Thing {
            /// Whether its form shows.
            pub fn ready(&self) -> bool {
                match self {
                    $(Thing::$thing { .. } => $file::READY,)*
                }
            }

            fn file(&self) -> &'static str {
                match self {
                    $(Thing::$thing { .. } => stringify!($file),)*
                }
            }
        }
    };
}

forms! {
    p01_master: Master,
    p02_glyph: Glyph,
    p03_composite: Composite,
    p04_corner: Corner,
    p05_smooth: Smooth,
    p06_nodes: Nodes,
    p07_handle: Handle,
    p08_path: Path,
    p09_open_path: OpenPath,
    p10_paths: Paths,
    p11_component: Component,
    p12_smart: Smart,
    p13_anchor: Anchor,
    p14_guide: Guide,
    p15_picture: Picture,
    p16_behind: Behind,
    p17_color: Color,
    l05_range: Range,
    p18_line: Line,
    p19_side: Side,
    p20_pair: Pair,
    p21_every_master: EveryMaster,
    p22_hint: Hint,
    p24_glyphs: Glyphs,
    p25_missing: Missing,
    p26_missing_composite: MissingComposite,
    p27_mark: Mark,
    p29_style: Style,
    p30_axis: Axis,
    p31_feature: Feature,
}

impl Properties {
    /// The font changed: what a form keeps by a number goes along.
    pub fn carry(&mut self, change: &FontChange) {
        self.p01_master.carry(change);
    }

    /// The button that renames several glyphs was pressed: the place opens its dialog.
    pub fn wants_rename(&mut self) -> bool {
        std::mem::take(&mut self.p24_glyphs.renames)
    }

    /// The field of the name of `glyph` takes the keyboard when its form shows next.
    pub fn rename(&mut self, glyph: &Glyph) {
        match Thing::of_glyph(glyph) {
            Thing::Composite(_) => self.p03_composite.rename(),
            _ => self.p02_glyph.rename(),
        }
    }

    /// Call it in every pass before asking what is selected on `canvas`. A node that a command gave another number is selected
    /// again.
    pub fn tend(&mut self, ui: &Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>) {
        self.p05_smooth.tend(ui, cx);
        self.p07_handle.tend(ui, cx);
        self.p21_every_master.tend(ui, cx);
        self.p13_anchor.tend(canvas, cx);
        self.p04_corner.tend(ui, cx);
    }

    /// The rows of `thing` behind the three dots of the panel.
    pub fn menu(&self, thing: &Thing, ui: &Ui) -> Vec<panel::MenuRow> {
        match thing {
            Thing::Component => self.p11_component.menu.rows(ui),
            Thing::Smart => self.p12_smart.menu.rows(ui),
            _ => self.doors.as_ref().map(|doors| doors.show(&Tongue::of(ui)).into()).unwrap_or_default(),
        }
    }

    /// One of the rows of [`Properties::menu`] was picked.
    pub fn picked(id: &str, of: &Of<'_>, cx: &mut PlaceCx<'_>) {
        match of.thing {
            Thing::Component | Thing::Smart => p11_component::picked(id, of, cx),
            _ => shapes::picked(id, of, cx),
        }
    }

    /// Shows the form of `of.thing` over the room of `ui`, scrolling. `false`, and nothing shown, while the form is not
    /// [`ready`](Thing::ready).
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) -> bool {
        let ready = of.thing.ready();
        if ready {
            panel::body(ui, of.thing.body(), |ui| self.form(ui, of, cx));
        }
        ready
    }

    /// [`Properties::show`] in the right pane of a place, which scrolls by itself.
    pub fn show_in_pane(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) -> bool {
        let ready = of.thing.ready();
        if ready {
            panel::flow(ui, of.thing.body(), |ui| self.form(ui, of, cx));
        }
        ready
    }
}
