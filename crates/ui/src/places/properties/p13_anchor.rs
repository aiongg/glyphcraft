//! An anchor, or several (card P13, [`Thing::Anchor`](super::Thing::Anchor)): the name, the place as numbers or formulas,
//! the marks that attach there, and the context of one whose name begins with `*`.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::components::default_anchors::font_anchor_names;
use glyphcraft_engine::components::marks::{attaching_marks, listed_marks};
use glyphcraft_engine::components::own_names::OwnNames;
use glyphcraft_model::{Layer, LayerSide};
use glyphcraft_tools::{Item, Selection};
use serde_json::json;

use super::Of;
use super::hand::{Hand, batch, step};
use crate::app::GlyphCraftApp;
use crate::app::models::palette::{AnchorContextModel, InfoBoxModel};
use crate::panels::anchor_context;
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::kit::Icon;
use crate::places::kit::panel::{HeadIcon, Kind, Number, Section, Strip, StripPick, Text, Turn, follow, linked, pair, row, switch, what};
use crate::places::shared::doc::Doc;

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of an anchor.
    pub struct AnchorWords {
        anchor: "glyphcraftAnchorForm.anchor" = "Anchor";
        anchors: "glyphcraftAnchorForm.anchors" = "Anchors";
        delete: "glyphcraftAnchorForm.delete" = "Delete Anchor";
        name: "glyphcraftAnchorForm.name" = "Name";
        anchor_name: "glyphcraftAnchorForm.anchorName" = "Anchor name";
        position: "glyphcraftAnchorForm.position" = "Position";
        x: "glyphcraftAnchorForm.x" = "Horizontal position";
        y: "glyphcraftAnchorForm.y" = "Vertical position";
        no_number: "glyphcraftAnchorForm.noNumber" = "Not a number";
        preview: "glyphcraftAnchorForm.preview" = "Mark preview";
        all_marks: "glyphcraftAnchorForm.allMarks" = "Show all marks";
        context: "glyphcraftAnchorForm.context" = "Context";
        before: "glyphcraftAnchorForm.before" = "Before";
        after: "glyphcraftAnchorForm.after" = "After";
        glyphs: "glyphcraftAnchorForm.glyphs" = "Glyphs";
        /// The steps in the history.
        rename: "glyphcraftAnchorForm.rename" = "Rename Anchor";
        moved: "glyphcraftAnchorForm.moved" = "Move Anchor";
    }
}

/// Names many letters use, after those the letter should have by its kind.
const USUAL: [&str; 7] = ["top", "bottom", "center", "ogonek", "topright", "_top", "_bottom"];
/// Most marks the strip shows before one asks for all.
const MARKS: usize = 24;

/// What was read of the font for one anchor.
struct Known {
    doc: Rc<Doc>,
    glyph: String,
    layer: String,
    anchor: String,
    /// The names it can take.
    names: Vec<String>,
    /// The marks that attach to it.
    marks: Vec<Arc<str>>,
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    /// The anchor that is getting another name, and the name: it is selected again once the font has it.
    renamed: Option<(String, String)>,
    known: Option<Known>,
    every_mark: bool,
    /// The place that is being changed was a formula when that began: the number ends it.
    ends: bool,
}

fn has(layer: &Layer, name: &str) -> bool {
    layer.anchors.iter().any(|anchor| anchor.name == name)
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        let words = Env::of(ui).words::<AnchorWords>();
        let words: &AnchorWords = &words;
        let names: Vec<String> = hand.selection.anchors.iter().cloned().collect();
        let Some(layer) = hand.layer() else { return };
        let locked = names.iter().filter_map(|name| layer.parts(hand.side).anchor(name)).any(|(_, anchor)| anchor.info.locked);
        let alone = if let [one] = names.as_slice() { Some(one.as_str()) } else { None };

        let (title, count) = if alone.is_some() { (&words.anchor, String::new()) } else { (&words.anchors, cx.app.tongue.count(names.len())) };
        let delete = HeadIcon::new("delete", Icon::Trash, words.delete.as_str()).key("Delete").off(locked || names.is_empty());
        if what(ui, Kind::Icon(Icon::Anchor), title.as_str(), &count, vec![delete]).is_some() {
            cx.run("anchor.remove", hand.own(&json!({ "anchors": names })));
        }
        if let Some(name) = alone {
            self.know(&hand, layer, name, cx);
        }
        Section::bare(ui, "anchor.name", |ui| self.name(ui, cx, &hand, alone, words));
        Section::new("anchor.position", words.position.as_str()).show(ui, cx, |ui, cx| self.place(ui, cx, &hand, alone, locked, words));
        let Some(name) = alone else { return };
        self.marks(ui, cx, words);
        context(ui, cx, name, words);
    }

    /// Selects the anchor again under the name it got, before anything asks what is selected: see
    /// [`Properties::tend`](super::Properties::tend).
    pub(super) fn tend(&mut self, canvas: &Canvas, cx: &mut PlaceCx<'_>) {
        if self.renamed.is_none() {
            return;
        }
        let Some(hand) = Hand::of(Some(canvas), cx) else { return };
        let there = |name: &str| hand.layer().is_some_and(|layer| layer.parts(hand.side).anchor(name).is_some());
        if let Some((_, name)) = self.renamed.take_if(|(_, name)| there(name)) {
            cx.old_window().tools.selection = Selection::from_items([Item::Anchor(name)]);
            return;
        }
        // Something else is selected by now.
        self.renamed.take_if(|(was, _)| !hand.selection.is_empty() && !hand.selection.anchors.contains(was));
    }

    /// Reads what the font says of the anchor. While something is dragged that stays as it was.
    fn know(&mut self, hand: &Hand, layer: &Layer, name: &str, cx: &mut PlaceCx<'_>) {
        let drags = cx.old_window().session.interaction().is_some();
        let same = |known: &Known| {
            known.glyph == hand.glyph && known.layer == hand.layer_id && known.anchor == name && (drags || Rc::ptr_eq(&known.doc, &hand.doc))
        };
        if self.known.as_ref().is_some_and(same) {
            return;
        }
        let Ok(data) = cx.old_window().session.glyph_data() else { return };
        let font = hand.font();
        let mut names = font_anchor_names(font, &data, &OwnNames::of(font, &data), &hand.glyph, &hand.layer_id, &[]);
        for usual in USUAL {
            if !names.iter().any(|name| name == usual) {
                names.push(usual.to_string());
            }
        }
        names.retain(|one| one == name || layer.parts(hand.side).anchor(one).is_none());
        let listed = listed_marks(&data, &hand.glyph);
        let marks = attaching_marks(font, &data, listed.as_deref(), name, &layer.master);
        self.known = Some(Known {
            doc: Rc::clone(&hand.doc),
            glyph: hand.glyph.clone(),
            layer: hand.layer_id.clone(),
            anchor: name.to_string(),
            names,
            marks: marks.into_iter().map(|mark| Arc::from(mark.glyph)).collect(),
        });
    }

    /// The name, a field with the usual names behind its chevron.
    fn name(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, now: Option<&str>, words: &AnchorWords) {
        let choices: Vec<&str> = self.known.iter().flat_map(|known| &known.names).map(String::as_str).collect();
        let room = row(ui, words.name.as_str());
        let field = Text::new(words.anchor_name.as_str(), now).off(now.is_none());
        let field = if now.is_some() { field.choices(&choices) } else { field };
        let Some((entered, now)) = field.show(ui, room).zip(now) else { return };
        let name = entered.trim().to_string();
        if name.is_empty() || name == now {
            return;
        }
        // What the anchor is called goes to every master the switch reaches, but not where the name is taken.
        let layers = hand.drawings(|layer| has(layer, now) && !has(layer, &name));
        cx.edit(hand.each(AnchorWords::english().rename.as_str(), &layers, "anchor.rename", &json!({ "anchor": now, "name": name })));
        // A name the drawing has already is refused: the selection stays.
        let taken = hand.layer().is_some_and(|layer| layer.parts(hand.side).anchor(&name).is_some());
        self.renamed = (!taken).then(|| (now.to_string(), name));
    }

    /// The marks that attach there: the one that is on stands at the anchor on the canvas.
    fn marks(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &AnchorWords) {
        let marks: Vec<Arc<str>> = self.known.as_ref().map(|known| known.marks.clone()).unwrap_or_default();
        let every = cx.old_window().session.view_switches().mark_cloud;
        let cloud = &cx.old_window().tools.cloud;
        let there = |name: &String| marks.iter().find(|mark| ***mark == **name).cloned();
        let shown = cloud.chosen.iter().chain(&cloud.beside).find_map(there).filter(|_| !every);
        let mut pick = None;
        Section::new("anchor.marks", words.preview.as_str()).empty(marks.is_empty()).show(ui, cx, |ui, cx| {
            let strip = Strip::new("marks", &marks).on(shown.as_deref()).wrap();
            let strip = if self.every_mark { strip } else { strip.most(MARKS) };
            pick = strip.show(ui, &cx.view, cx.ink);
            if let Some(on) = switch(ui, words.all_marks.as_str(), Some(every), false) {
                cx.run("view.showMarkCloud", json!({ "on": on }));
            }
        });
        match pick {
            Some(StripPick::More) => self.every_mark = true,
            Some(StripPick::Glyph(name)) => {
                let cloud = &mut cx.old_window().tools.cloud;
                cloud.chosen = (cloud.chosen.as_deref() != Some(&*name)).then(|| name.to_string());
                ui.ctx().request_repaint();
            }
            None => {}
        }
    }

    /// X and Y. A formula in one of them follows the glyph.
    fn place(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, alone: Option<&str>, locked: bool, words: &AnchorWords) {
        let info = InfoBoxModel::clone(&cx.old_window().models.palette.info_box);
        let Some(now) = info.selection.as_ref() else { return };
        let formulas = info.anchor.as_ref().filter(|b| Some(b.anchor.as_str()) == alone);
        let ([x, y], _) = pair(ui);
        let mut from: Vec<(egui::Rect, &str)> = Vec::new();
        let fields = [(x, "X", &words.x, "x", now.x, formulas.map(|b| b.x.as_str())), (y, "Y", &words.y, "y", now.y, formulas.map(|b| b.y.as_str()))];
        for (rect, letter, name, key, now_at, formula) in fields {
            let formula = formula.filter(|text| !text.is_empty());
            from.extend(formula.map(|text| (rect, text)));
            let (turn, text) = Number::new(name.as_str(), now_at).letter(letter).off(locked).show_text(ui, rect);
            if let Some(turn) = turn {
                if matches!(turn, Turn::Begin | Turn::Put(_)) {
                    self.ends = formula.is_some();
                }
                let ends = self.ends;
                follow(cx, AnchorWords::english().moved.as_str(), turn, |to| {
                    let to = now.place.with(json!({ key: to }));
                    match alone.filter(|_| ends) {
                        Some(anchor) => {
                            let clear = step("anchor.setExpressions", hand.own(&json!({ "anchor": anchor, key: "" })));
                            batch(AnchorWords::english().moved.as_str(), vec![clear, step("selection.setPosition", to)])
                        }
                        None => CommandRef::with_params("selection.setPosition", to),
                    }
                });
            }
            let Some(text) = text else { continue };
            match alone {
                // Formulas are the drawing's, not the background's.
                Some(anchor) if hand.side == LayerSide::Foreground => {
                    let formula = text.trim().trim_start_matches('=').trim();
                    cx.run("anchor.setExpressions", hand.own(&json!({ "anchor": anchor, key: formula })));
                }
                _ => cx.say(words.no_number.as_str()),
            }
        }
        if !from.is_empty() {
            linked(ui, &from);
        }
    }
}

/// What stands before and after the glyph in the context `text`; `None` for one that says more than that.
fn halves(text: &str) -> Option<(&str, &str)> {
    let text = text.trim();
    if text.is_empty() {
        return Some(("", ""));
    }
    let (before, after) = text.split_once('*')?;
    let more = after.contains('*') || text.contains([';', '\n', '\r', '&']);
    (!more).then(|| (before.trim(), after.trim()))
}

/// The context `before * after`; empty without either.
fn joined(before: &str, after: &str) -> String {
    let (before, after) = (before.trim(), after.trim());
    if before.is_empty() && after.is_empty() { String::new() } else { format!("{before} * {after}").trim().to_string() }
}

/// The context in which the anchor counts. Only one whose name begins with `*` can have one.
fn context(ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &str, words: &AnchorWords) {
    let model = AnchorContextModel::clone(&cx.old_window().models.palette.anchor_context);
    let targets = model.targets.as_ref().filter(|_| model.anchor.as_deref() == Some(name));
    let context = if targets.is_some() { model.context.as_str() } else { "" };
    Section::new("anchor.context", words.context.as_str()).shut().show(ui, cx, |ui, cx| {
        let Some((before, after)) = halves(context) else {
            // Feature code of several lines or with a lookup flag has a field of that size.
            let GlyphCraftApp { models, sent, .. } = cx.old_window();
            anchor_context::body(ui, anchor_context::Props { model: &models.palette.anchor_context, sent });
            return;
        };
        let mut set = None;
        for (label, now, first) in [(&words.before, before, true), (&words.after, after, false)] {
            let room = row(ui, label.as_str());
            let field = Text::new(label.as_str(), Some(now)).placeholder(words.glyphs.as_str()).off(targets.is_none());
            if let Some(text) = field.show(ui, room) {
                set = Some(if first { joined(&text, after) } else { joined(before, &text) });
            }
        }
        if let (Some(text), Some(targets)) = (set, targets) {
            cx.run("anchor.setContext", targets.with(json!({ "anchor": name, "context": text })));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{halves, joined};

    #[test]
    fn a_context_is_what_stands_before_and_after_the_glyph() {
        for (text, parts) in [
            ("", Some(("", ""))),
            ("reh-ar *", Some(("reh-ar", ""))),
            ("* @Tall space", Some(("", "@Tall space"))),
            ("a b * c", Some(("a b", "c"))),
            ("* &", None),
            ("lookupflag RightToLeft; * a", None),
            ("a *\n* b", None),
            ("a b", None),
        ] {
            assert_eq!(halves(text), parts, "{text}");
            if let Some((before, after)) = parts {
                assert_eq!(joined(before, after), text);
            }
        }
    }
}
