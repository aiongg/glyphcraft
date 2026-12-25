//! The section Alternate: the letter a glyph is a form of, and the feature that shows it, in the line on the canvas
//! (`docs/ui-canvas.md` › Alternates). A form that shows without it, as one that was put into the line by itself, has the name of
//! the feature and no chip, which would change the other letters only. A letter that has forms keeps the section with their
//! features, so that the same place switches a form on again.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Ui};
use serde_json::{Value, json};

use super::ligature::{Kept, from};
use super::p02_glyph::Way;
use super::p28_groups::down_from;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::edit::alternate::{Form, READ};
use crate::places::edit::ligature::{LigatureWords, is_on, with};
use crate::places::kit::panel::{Feature, Section, feature_chips, row};
use crate::places::kit::{self, say};
use crate::places::proof::effects;
use crate::places::tokens::{Look, font, part};

craft::ui::words! {
    /// The words of the section Alternate.
    pub struct AlternateWords {
        alternate: "glyphcraftAlternate.alternate" = "Alternate";
    }
}

/// What a glyph is a form of, and the forms it has.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    is: Option<Form>,
    has: Vec<Form>,
}

impl Found {
    fn read(reply: &Value) -> Found {
        let has = reply.get("forms").and_then(Value::as_array).into_iter().flatten().filter_map(Form::read);
        Found { is: reply.get("alternate").and_then(Form::read), has: has.collect() }
    }
}

/// What the section keeps from pass to pass.
#[derive(Default)]
pub(super) struct Alternate {
    kept: Option<Kept<Arc<str>, Found>>,
}

impl Alternate {
    /// The section of a glyph. Nothing shows for one without another form.
    pub fn of_glyph(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &Arc<str>, canvas: Option<&mut Canvas>) -> Option<Way> {
        let found =
            Kept::ask(&mut self.kept, Arc::clone(name), cx, |name, cx| cx.query(READ, &json!({ "glyph": **name })).ok().as_ref().map(Found::read))?;
        let line = canvas.and_then(|canvas| canvas.held_row().map(|place| (canvas, place)));
        if found.is.is_none() && (line.is_none() || found.has.is_empty()) {
            return None;
        }
        let mut way = None;
        let title = Env::of(ui).words::<AlternateWords>();
        let words = Env::of(ui).words::<LigatureWords>();
        Section::new("glyph.alternate", title.alternate.as_str()).show(ui, cx, |ui, cx| {
            // The row stands there for the letter itself too, so that the chips keep their place when one is pressed.
            way = from(ui, cx, &words, std::slice::from_ref(found.is.as_ref().map_or(name, |form| &form.of)));
            let doc = std::rc::Rc::clone(&cx.view.doc);
            let now = line.as_ref().map(|(canvas, place)| canvas.features_of(*place).to_vec());
            let on = |form: &&Form| now.as_ref().is_some_and(|now| is_on(now, &form.feature));
            if let Some(form) = found.is.as_ref().filter(|form| !on(form)) {
                let rect = row(ui, words.feature.as_str());
                let side = kit::Way::of(rect);
                let feature = effects::title_in(&Tongue::of(ui), &doc, &form.feature);
                say(ui, side.pos(rect.left_center()), side.anchor(Align2::LEFT_CENTER), &feature, font(part::TEXT), Look::of(ui).ink);
            }
            let forms: Vec<&Form> = found.is.iter().filter(on).chain(&found.has).collect();
            let (Some((canvas, place)), Some(now)) = (line, &now) else { return };
            if forms.is_empty() {
                return;
            }
            let mut chips: Vec<Feature<'_>> = Vec::new();
            for form in &forms {
                let tag = form.feature.as_str();
                if !chips.iter().any(|chip| chip.tag == tag) {
                    chips.push(Feature { tag, own: effects::own_name(&doc, tag), on: is_on(now, tag), stale: false });
                }
            }
            let rect = row(ui, words.in_line.as_str());
            let pressed = down_from(ui, rect, |ui| feature_chips(ui, cx, &chips, &|_, _| {}));
            let Some(form) = pressed.switch.and_then(|tag| forms.iter().find(|form| form.feature == tag)) else { return };
            let features = if is_on(now, &form.feature) { with(now, &form.feature, false) } else { form.shown_in(now) };
            canvas.switch_features(place, features, cx);
        });
        way
    }
}
