//! 23.1.6 Guide Scope: rules that say which letters show the selected global guide. Without rules all of them do.

use egui::RichText;
use glyphcraft_kit::engine::model::{Guide, Master, ShapeId};
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, json, plain};
use glyphcraft_tools::GuideScope;
use glyphcraft_widgets::blocks::headline_quiet;
use glyphcraft_widgets::form;
use glyphcraft_widgets::rules::{Lines, Problem, Rules};

use crate::glyphs::filters::{Found, found_height};

#[derive(Default)]
pub struct Scope {
    /// The font, the master and its guides the dialog is about: those that were selected when it opened.
    of: Option<(u64, String, Vec<ShapeId>)>,
    rules: Rules,
    found: Found,
}

fn master<'a>(cx: &Cx<'a>) -> Option<&'a Master> {
    let id = cx.master()?;
    cx.font()?.masters.iter().find(|master| master.id == id)
}

/// The selected global guides of the open letter.
fn selected<'a>(cx: &Cx<'a>) -> Vec<&'a Guide> {
    let Some((tab, master)) = cx.tab().zip(master(cx)) else { return Vec::new() };
    let global = tab.selection.guides.iter().filter(|guide| guide.scope == GuideScope::Global);
    global.filter_map(|guide| master.guides.get(guide.index)).collect()
}

impl Scope {
    /// The places of the guides in their master. They can have moved in the list, or gone, since the dialog opened.
    fn places(&self, cx: &Cx<'_>) -> Vec<(usize, bool)> {
        let Some((font, id, guides)) = &self.of else { return Vec::new() };
        let found = cx.doc().filter(|doc| doc.id == *font).and_then(|doc| doc.font.masters.iter().find(|master| master.id == *id));
        let all = found.into_iter().flat_map(|master| master.guides.iter().enumerate());
        all.filter(|(_, guide)| guides.contains(&guide.id)).map(|(at, guide)| (at, guide.locked)).collect()
    }
}

impl Part for Scope {
    fn room(&self) -> Room {
        Room::Size([560.0, 300.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.of.is_none() {
            let guides = selected(cx);
            let Some((doc, master)) = cx.doc().zip(master(cx)).filter(|_| !guides.is_empty()) else {
                ui.label(RichText::new("Select a global guide first.").color(Look::of(ui).text));
                return;
            };
            self.of = Some((doc.id, master.id.clone(), guides.iter().map(|guide| guide.id).collect()));
            let kept = guides.first().and_then(|guide| guide.filter.as_deref()).unwrap_or_default();
            self.rules.begin(cx, Some(Lines::of_scope(kept)));
        }
        if self.places(cx).iter().any(|(_, locked)| *locked) {
            form::warn(ui, "The guide is locked");
        }
        self.rules.show(ui, found_height());
        self.found.show(ui, cx, &self.rules);
    }

    /// How many glyphs the rules find.
    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        headline_quiet(ui, &self.found.count);
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        let places = self.places(cx);
        button != "Done" || !places.is_empty() && places.iter().all(|(_, locked)| !locked) && *self.rules.problem() == Problem::None
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Done" {
            return true;
        }
        self.rules.check();
        let Some((_, master, _)) = self.of.as_ref().filter(|_| self.ready(button, cx)) else { return false };
        let Some(glyph) = cx.tab().and_then(|tab| tab.open_letter()) else { return false };
        let condition = match self.rules.lines().condition() {
            Ok(condition) => condition,
            Err(e) => {
                cx.say(e.to_string());
                return false;
            }
        };
        let of = |at: usize| json!({ "glyph": glyph, "layer": master, "guide": { "scope": "global", "index": at }, "filter": condition });
        let each: Vec<_> = self.places(cx).into_iter().map(|(at, _)| of(at)).collect();
        cx.work(move |session, _, _| {
            let done = session
                .one_step("Guide Scope", |session| each.iter().try_for_each(|params| session.execute("guide.setProperties", params).map(|_| ())));
            done.err().map(|e| plain(&e))
        });
        true
    }
}
