//! 23.1.6 Guide Scope: rules that say which letters show the selected global guide, and under them all of these letters with
//! the guide through each. Without rules it is every letter.

use egui::RichText;
use glyphcraft_kit::engine::model::{Guide, Master, ShapeId};
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, gap, json, plain, t};
use glyphcraft_tools::GuideScope;
use glyphcraft_widgets::blocks::guided_letters::GuidedLetters;
use glyphcraft_widgets::blocks::{Drawn, grouped, headline_quiet};
use glyphcraft_widgets::form;
use glyphcraft_widgets::rules::{Lines, Problem, Rules};

use crate::glyphs::filters::Found;

/// The button that keeps the rules.
const SET: &str = "Set Scope";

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

impl Default for Scope {
    fn default() -> Self {
        Scope { of: None, rules: Rules::matching().fitted(), found: Found::default() }
    }
}

/// The selected global guides of the open letter.
fn selected<'a>(cx: &Cx<'a>) -> Vec<&'a Guide> {
    let Some((tab, master)) = cx.tab().zip(master(cx)) else { return Vec::new() };
    let global = tab.selection.guides.iter().filter(|guide| guide.scope == GuideScope::Global);
    global.filter_map(|guide| master.guides.get(guide.index)).collect()
}

impl Scope {
    /// The guides and their places in their master. They can have moved in the list, or gone, since the dialog opened.
    fn guides<'a>(&self, cx: &Cx<'a>) -> Vec<(usize, &'a Guide)> {
        let Some((font, id, guides)) = &self.of else { return Vec::new() };
        let found = cx.doc().filter(|doc| doc.id == *font).and_then(|doc| doc.font.masters.iter().find(|master| master.id == *id));
        let all = found.into_iter().flat_map(|master| master.guides.iter().enumerate());
        all.filter(|(_, guide)| guides.contains(&guide.id)).collect()
    }
}

impl Part for Scope {
    fn room(&self) -> Room {
        Room::Size([400.0, 480.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.of.is_none() {
            let guides = selected(cx);
            let Some((doc, master)) = cx.doc().zip(master(cx)).filter(|_| !guides.is_empty()) else {
                ui.label(RichText::new(t("Select a global guide first.")).color(Look::of(ui).text));
                return;
            };
            self.of = Some((doc.id, master.id.clone(), guides.iter().map(|guide| guide.id).collect()));
            let kept = guides.first().and_then(|guide| guide.filter.as_deref()).unwrap_or_default();
            self.rules.begin(cx, Some(Lines::of_scope(kept)));
        }
        let guides: Vec<&Guide> = self.guides(cx).into_iter().map(|(_, guide)| guide).collect();
        if guides.iter().any(|guide| guide.locked) {
            form::warn(ui, "The guide is locked");
        }
        // In a scope: the window measures the dialog with the spacing its place has afterwards.
        ui.scope(|ui| {
            self.rules.show(ui, gap::s() + GuidedLetters::least() + GuidedLetters::count_high());
            let wrong = self.found.find(ui, cx, &self.rules);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(gap::s());
            let height = form::room_for_above(ui, GuidedLetters::count_high(), GuidedLetters::height()).max(GuidedLetters::least());
            let signs = if wrong.is_some() { &[][..] } else { &self.found.signs };
            GuidedLetters::new(signs, &guides).show(ui, height, Drawn::of(cx));
            ui.add_space(gap::xs());
            match (wrong, self.found.number) {
                (Some(problem), _) => form::refusal(ui, &problem),
                (None, Some(number)) => {
                    let many = usize::try_from(number).unwrap_or(usize::MAX);
                    headline_quiet(ui, glyphcraft_kit::count!(many, "{n} glyph", "{n} glyphs", n = grouped(number)));
                }
                (None, None) => headline_quiet(ui, ""),
            }
        });
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        let guides = self.guides(cx);
        button != SET || !guides.is_empty() && guides.iter().all(|(_, guide)| !guide.locked) && *self.rules.problem() == Problem::None
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != SET {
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
        let each: Vec<_> = self.guides(cx).into_iter().map(|(at, _)| of(at)).collect();
        cx.work(move |session, _, _| {
            let done = session
                .one_step("Guide Scope", |session| each.iter().try_for_each(|params| session.execute("guide.setProperties", params).map(|_| ())));
            done.err().map(|e| plain(&e))
        });
        true
    }
}
