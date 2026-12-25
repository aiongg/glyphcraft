//! Several glyphs (card P24, [`Thing::Glyphs`]): the sections of one glyph with what all of them share, and a dash where they
//! differ. What is entered goes to all of them that the font has; those it lacks are added by a button.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;

use super::p02_glyph::facts::Facts;
use super::p02_glyph::spacing::Spacing;
use super::p02_glyph::{Begun, Way, show_groups};
use super::p25_missing::Adder;
use super::p28_groups::{Groups, Went};
use super::{Of, Thing};
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::glyphs::Glyphs;
use crate::places::glyphs::data::Wish;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Button, Kind, Section, buttons, what};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of the form of several glyphs.
    pub(crate) struct SeveralGlyphsWords {
        glyphs: count "glyphcraftSeveralGlyphs.glyphs" = "{n} glyph" | "{n} glyphs";
        /// `{has}` glyphs of the font and `{lacks}` that it lacks.
        mixed: template "glyphcraftSeveralGlyphs.mixed" = "{has} + {lacks} glyphs";
        add: "glyphcraftSeveralGlyphs.add" = "Add Glyphs";
        rename: "glyphcraftSeveralGlyphs.rename" = "Rename Glyphs…";
        /// The button that makes a set of the glyphs, which the dialog for its name is called after.
        new_set: "glyphcraftSeveralGlyphs.newSet" = "New Set…";
    }
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    begun: Begun,
    adder: Adder,
    spacing: Spacing,
    groups: Groups,
    facts: Facts,
    /// The button that renames them was pressed.
    pub(super) renames: bool,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let thing = of.thing;
        let Thing::Glyphs(names) = thing else { return };
        let doc = Rc::clone(&cx.view.doc);
        let (has, lacks): (Vec<Arc<str>>, Vec<Arc<str>>) = names.iter().cloned().partition(|name| doc.font.glyph(name).is_some());
        let (words, t) = (Env::of(ui).words::<SeveralGlyphsWords>(), Tongue::of(ui));
        let title = if has.is_empty() || lacks.is_empty() {
            counted(&t, &words.glyphs, names.len())
        } else {
            words.mixed.fill(&[("has", t.count(has.len()).as_str()), ("lacks", t.count(lacks.len()).as_str())])
        };
        what(ui, Kind::Icon(Icon::Grid), &title, "", Vec::new());
        if !lacks.is_empty() {
            self.adder.refresh(cx);
            let wishes: Vec<Rc<Wish>> = lacks.iter().filter_map(|name| self.adder.named(cx, name)).collect();
            let key = if has.is_empty() { "Enter" } else { "" };
            self.adder.button(ui, cx, (words.add.as_str(), key), &wishes, Some("made"));
        }
        if !has.is_empty() {
            let to = self.begun.begin(ui, &has);
            self.spacing.section(ui, cx, &has, &to);
            let went = self.groups.section(ui, cx, &has);
            self.facts.section(ui, cx, &has, &to, of.canvas.is_some());
            self.begun.end(ui);
            match went {
                Some(Went::Glyph(member)) => {
                    of.to = Some(Arc::clone(&member));
                    Way::To(member).go(of.canvas.as_deref_mut(), cx);
                }
                Some(Went::Groups) => {
                    if let Some(first) = has.first() {
                        show_groups(of, first, cx);
                    }
                }
                None => {}
            }
        }
        let pressed = Section::bare(ui, "glyphs.do", |ui| {
            buttons(ui, &[Button::new(words.rename.as_str()).off(has.is_empty()), Button::new(words.new_set.as_str())])
        });
        match pressed {
            Some(0) => self.renames = true,
            Some(_) => Glyphs::make_set_of(names, None, SeveralGlyphsWords::english().new_set.as_str(), cx),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

    use serde_json::{Value, json};

    use crate::places::testing::{go, key, reveal, sides, started, steps};
    use crate::testing::TestApp;

    /// The first control called exactly `name`, where it shows.
    fn shown(t: &mut TestApp, name: &str) -> Value {
        let find = |t: &mut TestApp| {
            let all = t.ok("ui.elements", json!({ "limit": 2000 }));
            all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name).cloned().unwrap_or_else(|| panic!("no `{name}`"))
        };
        let id = find(t)["id"].clone();
        reveal(t, &id);
        find(t)
    }

    fn click(t: &mut TestApp, name: &str) {
        let id = shown(t, name)["id"].clone();
        t.ok("ui.click", json!({ "element": id }));
        t.frames(4);
    }

    fn enter(t: &mut TestApp, field: &str, text: &str) {
        click(t, field);
        t.ok("ui.text", json!({ "text": text }));
        key(t, "Return", json!({}));
        t.frames(3);
    }

    fn glyphs() -> TestApp {
        let mut t = started();
        go(&mut t, json!({ "place": "glyphs", "glyph": "n" }));
        t
    }

    #[test]
    fn a_field_is_empty_where_the_glyphs_differ_and_sets_all_of_them_in_one_step() {
        let mut t = glyphs();
        key(&mut t, "n", json!({}));
        key(&mut t, "ArrowRight", json!({ "shift": true }));
        let before = steps(&t);
        assert_ne!(sides(&t, "n", 0).1, sides(&t, "o", 0).1);
        assert_eq!(shown(&mut t, "Advance width")["value"].as_str().unwrap_or_default(), "");
        enter(&mut t, "Advance width", "520");
        assert_eq!((sides(&t, "n", 0).1, sides(&t, "o", 0).1, steps(&t)), (520.0, 520.0, before + 1));
        enter(&mut t, "Add Tag", "round");
        let font = t.app.session.font().unwrap();
        assert!(["n", "o"].iter().all(|name| font.glyph(name).unwrap().info.tags.contains(&"round".to_string())));
        assert_eq!(steps(&t), before + 2);
    }

    #[test]
    fn rename_opens_the_dialog_that_shows_the_new_names() {
        let mut t = glyphs();
        key(&mut t, "n", json!({}));
        key(&mut t, "ArrowRight", json!({ "shift": true }));
        click(&mut t, "Rename Glyphs…");
        shown(&mut t, "Replace with");
    }

    #[test]
    fn those_the_font_lacks_are_counted_apart_and_added_by_a_button() {
        let mut t = glyphs();
        let set = json!({ "name": "Both", "glyphs": ["n", "eng"], "folder": "fontFilters" });
        t.ok("engine.execute", json!({ "command": "fontView.addListFilter", "params": set }));
        t.frames(3);
        click(&mut t, "Both");
        click(&mut t, "n");
        let lacks = shown(&mut t, "eng, not in the font")["id"].clone();
        t.ok("ui.click", json!({ "element": lacks, "mods": ["cmd"] }));
        t.frames(4);
        let title = |t: &TestApp, words: &str| t.frames.texts().iter().any(|run| run.text == words);
        assert!(title(&t, "1 + 1 glyphs"));
        let before = steps(&t);
        click(&mut t, "Add Glyphs");
        t.frames(3);
        assert!(t.app.session.font().unwrap().glyph("eng").is_some());
        assert_eq!(steps(&t), before + 1);
        // What was added is chosen, and one stays in the grid.
        assert_eq!((t.app.view.font_view.selected.join(" ").as_str(), t.app.places.as_ref().unwrap().first.place), ("eng", "glyphs"));
    }
}
