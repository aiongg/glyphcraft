//! A glyph with a drawing of its own, the same in Edit and in Glyphs (card P2, [`Thing::Glyph`]). One with components has
//! the same form (card P3): [`OneGlyph`].
//!
//! | Module | Holds |
//! |---|---|
//! | [`spacing`] | the sides and the width, and what they follow |
//! | [`tall`] | the height and the vertical origin, in the same section |
//! | [`parts`] | components and anchors |
//! | [`facts`] | name, Unicode values, category, script, label, tags, export; Advanced; the note |
//! | [`kin`] | the glyphs built from it, and the similar ones |
//!
//! Their sections take the names of the glyphs they are for, so that the form of several glyphs shows the same ones. The
//! kerning groups are in [`p28_groups`](super::p28_groups).

pub(crate) mod facts;
pub(crate) mod kin;
pub(crate) mod parts;
pub(crate) mod spacing;
mod tall;
#[cfg(test)]
mod tests;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui};
use glyphcraft_engine::components::placed::{At, Opens, copy_at, opens};
use glyphcraft_model::attach::CAP_PREFIX;
use glyphcraft_model::smart::is_smart_glyph;
use glyphcraft_model::{Glyph, Layer};
use serde_json::{Value, json};

use super::alternate::Alternate;
use super::ligature::Ligature;
use super::p12_smart::SmartWords;
use super::p28_groups::{Groups, Went, picture};
use super::shapes::PREFIX as CORNER_PREFIX;
use super::{Of, Thing};
use crate::places::edit::Canvas;
use crate::places::edit::outline::is_between;
use crate::places::kit::Icon;
use crate::places::kit::panel::{HeadIcon, Kind, Section, row, what};
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::{PlaceCx, Seen, glyphs};
use crate::shell::masters;

craft::ui::words! {
    /// The words of the sections of a glyph.
    pub(crate) struct GlyphFormWords {
        glyph: "glyphcraftGlyphForm.glyph" = "Glyph";
        name: "glyphcraftGlyphForm.name" = "Name";
        unicode: "glyphcraftGlyphForm.unicode" = "Unicode";
        /// Stands in the field of the Unicode values of a glyph without any.
        no_unicode: "glyphcraftGlyphForm.noUnicode" = "None";
        swap: "glyphcraftGlyphForm.swap" = "Swap Unicode Values";
        category: "glyphcraftGlyphForm.category" = "Category";
        uppercase: "glyphcraftGlyphForm.uppercase" = "Uppercase";
        lowercase: "glyphcraftGlyphForm.lowercase" = "Lowercase";
        letter: "glyphcraftGlyphForm.letter" = "Letter";
        figure: "glyphcraftGlyphForm.figure" = "Figure";
        punctuation: "glyphcraftGlyphForm.punctuation" = "Punctuation";
        symbol: "glyphcraftGlyphForm.symbol" = "Symbol";
        mark: "glyphcraftGlyphForm.mark" = "Mark";
        space: "glyphcraftGlyphForm.space" = "Space";
        other: "glyphcraftGlyphForm.other" = "Other";
        /// What the glyph data or the name of the glyph gives: the category, the direction, a name.
        default: "glyphcraftGlyphForm.default" = "Default";
        script: "glyphcraftGlyphForm.script" = "Script";
        latin: "glyphcraftGlyphForm.latin" = "Latin";
        cyrillic: "glyphcraftGlyphForm.cyrillic" = "Cyrillic";
        greek: "glyphcraftGlyphForm.greek" = "Greek";
        arabic: "glyphcraftGlyphForm.arabic" = "Arabic";
        hebrew: "glyphcraftGlyphForm.hebrew" = "Hebrew";
        devanagari: "glyphcraftGlyphForm.devanagari" = "Devanagari";
        han: "glyphcraftGlyphForm.han" = "Han";
        /// The script of what every script uses, such as figures.
        common: "glyphcraftGlyphForm.common" = "Common";
        /// The color label, and its colors.
        label: "glyphcraftGlyphForm.label" = "Label";
        no_label: "glyphcraftGlyphForm.noLabel" = "No Label";
        status: "glyphcraftGlyphForm.status" = "Status";
        no_status: "glyphcraftGlyphForm.noStatus" = "No Status";
        orange: "glyphcraftGlyphForm.orange" = "Orange";
        red: "glyphcraftGlyphForm.red" = "Red";
        green: "glyphcraftGlyphForm.green" = "Green";
        blue: "glyphcraftGlyphForm.blue" = "Blue";
        purple: "glyphcraftGlyphForm.purple" = "Purple";
        tags: "glyphcraftGlyphForm.tags" = "Tags";
        add_tag: "glyphcraftGlyphForm.addTag" = "Add Tag";
        remove_tag: "glyphcraftGlyphForm.removeTag" = "Remove Tag";
        export: "glyphcraftGlyphForm.export" = "Export";
        advanced: "glyphcraftGlyphForm.advanced" = "Advanced";
        export_name: "glyphcraftGlyphForm.exportName" = "Export name";
        sort_name: "glyphcraftGlyphForm.sortName" = "Sort name";
        direction: "glyphcraftGlyphForm.direction" = "Direction";
        to_right: "glyphcraftGlyphForm.toRight" = "Left to right";
        to_left: "glyphcraftGlyphForm.toLeft" = "Right to left";
        both_ways: "glyphcraftGlyphForm.bothWays" = "Both directions";
        down: "glyphcraftGlyphForm.down" = "Top to bottom";
        down_to_right: "glyphcraftGlyphForm.downToRight" = "Top to bottom, left to right";
        note: "glyphcraftGlyphForm.note" = "Note";
        add_note: "glyphcraftGlyphForm.addNote" = "Add Note";
        /// Parts and anchors. `add_anchor` and `delete_anchor` are also undo steps.
        components: "glyphcraftGlyphForm.components" = "Components";
        add_component: "glyphcraftGlyphForm.addComponent" = "Add Component";
        delete_component: "glyphcraftGlyphForm.deleteComponent" = "Delete Component";
        show_using: template "glyphcraftGlyphForm.showUsing" = "Show Glyphs Using {glyph}";
        edit_base: "glyphcraftGlyphForm.editBase" = "Edit Base Glyph";
        anchors: "glyphcraftGlyphForm.anchors" = "Anchors";
        usual_anchors: "glyphcraftGlyphForm.usualAnchors" = "Set Default Anchors";
        other_anchor: "glyphcraftGlyphForm.otherAnchor" = "Other…";
        add_anchor: "glyphcraftGlyphForm.addAnchor" = "Add Anchor";
        delete_anchor: "glyphcraftGlyphForm.deleteAnchor" = "Delete Anchor";
        spacing: "glyphcraftGlyphForm.spacing" = "Spacing";
        left: "glyphcraftGlyphForm.left" = "Left sidebearing";
        width: "glyphcraftGlyphForm.width" = "Advance width";
        right: "glyphcraftGlyphForm.right" = "Right sidebearing";
        /// The advance of a glyph in a line from top to bottom, and how far below the ascender it begins.
        height: "glyphcraftGlyphForm.height" = "Height";
        vertical_origin: "glyphcraftGlyphForm.verticalOrigin" = "Vertical origin";
        reset_vertical: "glyphcraftGlyphForm.resetVertical" = "Reset Height and Vertical Origin";
        /// The glyphs built from this one; `using` is what their list is called in Glyphs.
        used_in: "glyphcraftGlyphForm.usedIn" = "Used in";
        using: template "glyphcraftGlyphForm.using" = "Glyphs using {glyph}";
        in_grid: "glyphcraftGlyphForm.inGrid" = "Show in Grid";
        similar: "glyphcraftGlyphForm.similar" = "Similar glyphs";
        /// What the glyphs are similar in.
        similar_in: "glyphcraftGlyphForm.similarIn" = "Similar by";
        same_left: "glyphcraftGlyphForm.sameLeft" = "Same left side";
        same_right: "glyphcraftGlyphForm.sameRight" = "Same right side";
        same_width: "glyphcraftGlyphForm.sameWidth" = "Same width";
        same_components: "glyphcraftGlyphForm.sameComponents" = "Same components";
        alternates: "glyphcraftGlyphForm.alternates" = "Alternates";
    }
}

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// The size of the glyph in the head, in points per em.
const HEAD: f32 = 20.0;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    glyph: OneGlyph,
}

impl Form {
    /// The field of the name takes the keyboard.
    pub fn rename(&mut self) {
        self.glyph.facts.name_next();
    }

    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let thing = of.thing;
        if let Thing::Glyph(name) = thing {
            self.glyph.show(ui, name, of, cx);
        }
    }
}

/// Whom what is typed is for: the glyphs it was begun for, also when a press on another glyph ends it.
#[derive(Default)]
pub(crate) struct Begun {
    names: Vec<Arc<str>>,
    typing: bool,
}

impl Begun {
    /// Call it before the fields, with the glyphs that are shown. Gives those a text goes to that is entered now.
    pub fn begin(&mut self, ui: &Ui, names: &[Arc<str>]) -> Vec<Arc<str>> {
        let types = ui.ctx().text_edit_focused();
        if self.names.is_empty() || !(self.typing || types) {
            self.names = names.to_vec();
        }
        self.typing = types;
        self.names.clone()
    }

    /// Call it after the fields.
    pub fn end(&mut self, ui: &Ui) {
        self.typing |= ui.ctx().text_edit_focused();
    }
}

/// Something pressed in a form that leads elsewhere.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Way {
    /// The window goes to this glyph.
    To(Arc<str>),
    /// A member of a kerning group of the first glyph: it takes that one's place on the canvas, else the window goes to it.
    Member(Arc<str>, Arc<str>),
    /// It opens in Edit.
    Open(Arc<str>),
    /// The base glyph of the component `shape` of this layer of `host`: a letter as [`Way::Open`], any other inside `host`.
    Part { host: String, layer: String, shape: usize },
    /// These glyphs show in the grid, under this title.
    Grid(String, Vec<Arc<str>>),
}

impl Way {
    /// The glyphs that use `name`, as a component or attached to their outline.
    pub fn users(doc: &Doc, name: &Arc<str>) -> Way {
        Way::Grid(
            craft::i18n::fmt_plain(GlyphFormWords::english().using.as_str(), &[("glyph", &doc.show(name))]),
            glyphs::menu::users_of(&doc.font, &[&**name]),
        )
    }

    pub fn go(self, canvas: Option<&mut Canvas>, cx: &mut PlaceCx<'_>) {
        match (self, canvas) {
            (Way::To(name) | Way::Open(name), Some(canvas)) => canvas.open_letter(&name, cx),
            (Way::Member(shown, name), Some(canvas)) => canvas.stand_for(&shown, &name, cx),
            (Way::To(name) | Way::Member(_, name), None) => cx.hold(&name),
            (Way::Open(name), None) => cx.open_in_edit(Seen::letter(&name)),
            (Way::Part { host, layer, shape }, canvas) => {
                let (doc, at) = (Rc::clone(&cx.view.doc), At::Shape(shape));
                let Some(drawn) = doc.font.glyph(&host).and_then(|glyph| glyph.layers.iter().find(|own| own.id == layer)) else { return };
                let Some(copy) = copy_at(&doc.font, drawn, at) else { return };
                if doc.data.as_deref().is_some_and(|data| opens(&doc.font, data, drawn, at) != Opens::InLine) {
                    cx.run("component.editBaseGlyph", json!({ "in": host, "layer": layer, "side": "foreground", "component": shape }));
                } else {
                    Way::Open(copy.glyph.into()).go(canvas, cx);
                }
            }
            (Way::Grid(title, names), _) => {
                let names: Vec<&str> = names.iter().map(|name| &**name).collect();
                cx.go(glyphs::DEF.id, json!({ "show": { "title": title, "names": names } }));
            }
        }
    }
}

/// The layer of `glyph` that the form is about: the one that shows on the canvas, none between two weights there, else the
/// drawing nearest to the held weight.
fn layer_of<'f>(doc: &'f Doc, glyph: &'f Glyph, on_canvas: bool, cx: &mut PlaceCx<'_>) -> Option<&'f Layer> {
    if on_canvas {
        if is_between(cx) {
            return None;
        }
        return masters::shown_layer(&doc.font, cx.old_window().view.tab(), glyph);
    }
    let nearest = cx.view.weight().and_then(|weight| weight.nearest()).and_then(|master| glyph.layer(master));
    nearest.or_else(|| glyph.layers.first())
}

/// `command` of the step list of [`batch`].
fn step(command: &str, params: Value) -> Value {
    glyphs::fields::step(command, params)
}

fn batch(label: &str, steps: &[Value]) -> CommandRef {
    glyphs::fields::batch(label, steps)
}

/// Opens the large view of the left kerning group of `glyph`, in Edit.
pub(super) fn show_groups(of: &mut Of<'_>, glyph: &str, cx: &mut PlaceCx<'_>) {
    match of.kern.as_deref_mut() {
        Some(kern) => kern.show_groups(glyph, Side::Left, cx),
        None => cx.go("edit", json!({ "glyph": glyph, "groups": glyph })),
    }
}

/// The code points of a glyph as a field holds them.
pub(crate) fn hex(codes: &[u32]) -> String {
    codes.iter().map(|code| format!("{code:04X}")).collect::<Vec<String>>().join(" ")
}

/// Whether `code` only repeats a character another code stands for: a radical, a compatibility ideograph, a
/// presentation form.
fn is_variant(code: u32) -> bool {
    matches!(code, 0x2E80..=0x2FDF | 0xF900..=0xFAFF | 0xFB50..=0xFDFF | 0xFE30..=0xFE4F | 0xFE70..=0xFEFE | 0x2F800..=0x2FA1F)
}

/// The codes of a glyph as they are shown: the ordinary characters first. The font keeps its own order.
pub(crate) fn shown_codes(codes: &[u32]) -> Vec<u32> {
    let mut out = codes.to_vec();
    out.sort_by_key(|code| is_variant(*code));
    out
}

/// The code that stands for a glyph where there is room for one.
pub(crate) fn shown_code(codes: &[u32]) -> Option<u32> {
    codes.iter().copied().find(|code| !is_variant(*code)).or_else(|| codes.first().copied())
}

/// The properties of a smart glyph, and of a shape that may get some: + adds one, the gear opens their settings.
fn smart(ui: &mut Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph) {
    let shape = [CORNER_PREFIX, CAP_PREFIX].iter().any(|prefix| glyph.name.starts_with(prefix));
    let doc = Rc::clone(&cx.view.doc);
    let known = doc.data.as_deref().is_some_and(|data| is_smart_glyph(glyph, data));
    let count = glyph.info.parts.len();
    if !(shape || known || count > 0) {
        return;
    }
    let words = Env::of(ui).words::<SmartWords>();
    let mut section = Section::new("glyph.smart", words.properties.as_str()).empty(count == 0);
    if count > 0 {
        section = section.count(count).icon(HeadIcon::new("edit", Icon::Gear, words.edit.as_str()));
    }
    let section = section.icon(HeadIcon::new("add", Icon::Plus, words.add.as_str()));
    let pressed = section.show(ui, cx, |ui, _| {
        for property in &glyph.info.parts {
            row(ui, &property.name);
        }
    });
    let command = match pressed {
        Some("add") => "smartGlyph.addProperty",
        Some("edit") => "smartGlyph.showSettings",
        _ => return,
    };
    cx.run(command, json!({ "glyph": glyph.name }));
}

/// The form of one glyph, with components or without.
#[derive(Default)]
pub(super) struct OneGlyph {
    of: Option<Arc<str>>,
    begun: Begun,
    spacing: spacing::Spacing,
    groups: Groups,
    parts: parts::Parts,
    pub(super) facts: facts::Facts,
    kin: kin::Kin,
    ligature: Ligature,
    alternate: Alternate,
}

impl OneGlyph {
    pub(super) fn show(&mut self, ui: &mut Ui, name: &Arc<str>, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let Some(glyph) = doc.font.glyph(name) else { return };
        if self.of.as_ref() != Some(name) {
            self.of = Some(Arc::clone(name));
            self.parts = parts::Parts::default();
        }
        let on_canvas = of.canvas.is_some();
        let layer = layer_of(&doc, glyph, on_canvas, cx);
        let names = [Arc::clone(name)];
        let to = self.begun.begin(ui, &names);

        let (view, ink) = (cx.view.clone(), cx.ink);
        let code = match shown_codes(&glyph.unicodes).as_slice() {
            [] => String::new(),
            [one] => format!("U+{one:04X}"),
            [first, more @ ..] => format!("U+{first:04X} +{}", more.len()),
        };
        let paint = |ui: &Ui, rect: Rect| picture(ui, &view, ink, name, (rect, HEAD));
        what(ui, Kind::Paint(&paint), name, &code, Vec::new());

        let mut way = self.ligature.of_glyph(ui, cx, name, of.canvas.as_deref_mut());
        way = self.alternate.of_glyph(ui, cx, name, of.canvas.as_deref_mut()).or(way);
        self.spacing.section(ui, cx, &names, &to);
        match self.groups.section(ui, cx, &names) {
            Some(Went::Glyph(member)) => way = Some(Way::Member(Arc::clone(name), member)),
            Some(Went::Groups) => show_groups(of, name, cx),
            None => {}
        }
        if let Some(layer) = layer {
            way = self.parts.components(ui, cx, glyph, layer, on_canvas).or(way);
            self.parts.anchors(ui, cx, glyph, layer, on_canvas);
        }
        self.facts.section(ui, cx, &names, &to, on_canvas);
        way = self.kin.used(ui, cx, name).or(way);
        smart(ui, cx, glyph);
        way = self.kin.similar(ui, cx, name).or(way);
        self.facts.advanced(ui, cx, &names, &to);
        self.facts.note(ui, cx, &names, &to);

        self.begun.end(ui);
        if let Some(way) = way {
            way.go(of.canvas.as_deref_mut(), cx);
        }
    }
}

#[cfg(test)]
mod shown_tests {
    use super::{shown_code, shown_codes};

    #[test]
    fn the_ordinary_character_is_shown_first() {
        assert_eq!(shown_codes(&[0x2FD3, 0x9F8D]), [0x9F8D, 0x2FD3]);
        assert_eq!(shown_code(&[0xF9C4]), Some(0xF9C4), "one that has no other");
        assert_eq!(shown_code(&[0xF900, 0x8C48, 0x20]), Some(0x8C48));
    }
}
