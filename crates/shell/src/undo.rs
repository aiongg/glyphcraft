//! 1.3.9 and 12.1.7: the step Undo and Redo come to here ([`Whose`]). The engine keeps the one history and says what comes next.

use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Cx, Front, Tool, Value, Whose, json};

use crate::app::{App, Split};
use crate::rows::{REDO, UNDO};
use crate::window::Help;

/// Font Info, and the dialogs opened from it.
fn of_font_info(part: &str) -> bool {
    part == "22.1" || part.starts_with("23.4.")
}

#[derive(Clone, Debug, PartialEq)]
enum Way {
    /// A step of whom it is asked for.
    Own,
    /// The font's newest step, or the one taken back last, for the whole font: nothing else goes with it.
    Font,
    /// It can't be taken back alone, and other steps came after it. Its name.
    Refused(String),
}

/// The step that comes next.
#[derive(Clone, Debug)]
struct Next {
    step: u64,
    way: Way,
    /// The step's name, where the menu says it: with no letter open, or where other glyphs change than the open letter.
    named: Option<String>,
}

/// What Undo and Redo come to in a window, and what that was about: the font, the count of changes, and whose steps.
#[derive(Default)]
pub struct Steps {
    about: Option<(u64, u64, Whose)>,
    back: Option<Next>,
    forth: Option<Next>,
    /// The font's newest step that is not taken back, 0 for none.
    newest: u64,
}

impl Steps {
    fn of(&self, row: &str) -> Option<&Next> {
        if row == UNDO { self.back.as_ref() } else { self.forth.as_ref() }
    }

    /// The name of what `row` takes back or does again, where the menu says it.
    pub fn named(&self, row: &str) -> Option<&str> {
        self.of(row).and_then(|next| next.named.as_deref())
    }

    /// The number of the font's step that `row` comes to.
    pub fn next(&self, row: &str) -> Option<u64> {
        self.of(row).map(|next| next.step)
    }
}

/// The number of the font's newest step that is not taken back, 0 for none.
pub(crate) fn newest(doc: &DocState) -> u64 {
    doc.history.undo.iter().rev().find(|entry| entry.takes_back.is_none()).map_or(0, |entry| entry.step)
}

impl App {
    /// Whose steps Undo and Redo come to. With the Text tool no letter is open: whatever was done last comes first.
    fn whose_steps(&self) -> Whose {
        match self.whose_work() {
            Whose::Letter(_) if self.window.stand.tool == Tool::Text => Whose::All,
            whose => whose,
        }
    }

    /// Whose work a change made now is: a letter's, also where one types beside it.
    fn whose_work(&self) -> Whose {
        let part = self.window.at_work.or(self.window.part_in_front);
        if part.is_some_and(of_font_info) {
            return Whose::FontInfo;
        }
        // A window beside the letter is about the whole font: what was changed in it last comes back first.
        if part.is_some_and(|part| self.window.window_of(part).is_some()) {
            return Whose::All;
        }
        self.read(|cx| cx.letter_with_steps().map(str::to_owned)).map_or(Whose::All, Whose::Letter)
    }

    /// Tells the engine the letter a change of the whole font, such as a kerning value, is made in.
    pub(crate) fn work_in_letter(&mut self) {
        let (letter, through) = self.works.at_work.clone().unwrap_or_else(|| self.at_work());
        self.session.work_in(letter.as_deref());
        if letter.is_some() && !through.is_empty() {
            self.session.work_through(&through);
        }
    }

    /// The letter a change made now is a step of, and those one came to it through.
    pub(crate) fn at_work(&self) -> crate::working::AtWork {
        let letter = match self.whose_work() {
            Whose::Letter(letter) => Some(letter),
            Whose::FontInfo | Whose::All => None,
        };
        // In a component opened in a letter, the letters come through have the step too.
        let through = self.read(|cx| {
            let Some(tab) = cx.tab() else { return Vec::new() };
            let Some((_, before)) = tab.inside().split_last() else { return Vec::new() };
            tab.outer_letter().into_iter().chain(before.iter().map(|inside| inside.glyph.as_str())).map(str::to_owned).collect()
        });
        (letter, through)
    }

    /// The number of the font's newest step that is not taken back, 0 for none: what is typed now comes after it.
    pub(crate) fn font_step(&self) -> u64 {
        let steps = &self.window.steps;
        if steps.about.as_ref().is_some_and(|about| Some(about.0) == self.window.font && about.1 == self.changes) {
            return steps.newest;
        }
        self.doc().map_or(0, newest)
    }

    /// Asks the engine again what comes next, when the font changed or something else is in front. A drag doesn't count.
    pub(crate) fn note_steps(&mut self) {
        self.follow_changes();
        let Some(font) = self.window.font else { return };
        let about = (font, self.changes, self.whose_steps());
        if self.window.steps.about.as_ref() == Some(&about) {
            return;
        }
        let question = about.2.with(json!({ "document": font, "limit": 1 }));
        let answer = timed("edit.history", || self.session.query("edit.history", &question)).unwrap_or_else(|e| {
            log::error!("what Undo comes to: {e}");
            Value::Null
        });
        let all = about.2 == Whose::All;
        let own = |step: &Value| {
            let shown = all || step.get("in").is_some();
            let named = step.get("label").and_then(Value::as_str).filter(|_| shown).map(str::to_owned);
            Some(Next { step: step.get("step")?.as_u64()?, way: Way::Own, named })
        };
        let mut back = answer.get("next").and_then(|next| {
            let mut back = own(next)?;
            // Only with the changes of other letters.
            if answer.get("blocked").is_some_and(Value::is_object) {
                let label = next.get("label").and_then(Value::as_str).unwrap_or_default();
                let newest = next.get("newest").and_then(Value::as_bool) == Some(true);
                back.way = if newest { Way::Font } else { Way::Refused(label.to_owned()) };
            }
            Some(back)
        });
        let Some(doc) = self.doc() else { return };
        // Taken back for the whole font it stays with the others that Redo brings back; taken back alone it would end them.
        if let Some(back) = back.as_mut().filter(|_| !doc.history.redo.is_empty())
            && doc.history.undo.last().is_some_and(|last| last.step == back.step && about.2.alone(last))
        {
            back.way = Way::Font;
        }
        let font_redo = about.2.font_redo(doc).first().map(|entry| {
            let label = entry.label.strip_prefix("Undo ").unwrap_or(&entry.label);
            Next { step: entry.step, way: Way::Font, named: all.then(|| label.to_owned()) }
        });
        let forth = font_redo.or_else(|| answer.get("redo").and_then(|redo| own(redo.get(0)?)));
        let newest = answer.get("newest").map_or_else(|| newest(doc), |step| step.as_u64().unwrap_or(0));
        self.window.steps = Steps { about: Some(about), back, forth, newest };
    }

    /// The window with the keys, such as Contextual Alternates, when the next step there is one that only it holds.
    fn window_with_step(&self, row: &str) -> Option<&'static str> {
        let part = self.window.at_work.or(self.window.part_in_front)?;
        let held = self.window.window_of(part).and_then(|id| self.window.parts.held(id))?;
        self.read(|cx| held.has_step(row == UNDO, cx)).then_some(held.id)
    }

    pub(crate) fn is_step_of_window(&self, row: &str) -> bool {
        self.window_with_step(row).is_some()
    }

    /// Takes that step back or does it again. `false` when there is none.
    pub(crate) fn step_of_window(&mut self, row: &str) -> bool {
        let Some(id) = self.window_with_step(row) else { return false };
        self.draw(|Split { window, cx, .. }| {
            if let Some(part) = window.parts.made(id) {
                part.step(row == UNDO, &cx);
            }
        });
        self.ctx.request_repaint();
        true
    }

    /// Takes back or does again the step of the font that `row` comes to.
    pub(crate) fn font_step_by(&mut self, row: &str) {
        self.note_steps();
        let whose = self.window.steps.about.as_ref().map_or(Whose::All, |about| about.2.clone());
        let next = self.window.steps.of(row);
        // It changed only glyphs the letter is made of, and one of those was changed again.
        let of_others = next.is_some_and(|next| next.named.is_some());
        let params = match next.map(|next| &next.way) {
            Some(Way::Refused(label)) => {
                let words = match whose {
                    Whose::Letter(_) if of_others => format!("Other changes came after “{label}”. It is taken back in the Glyphs view."),
                    Whose::Letter(_) => format!("“{label}” changed this letter since. It is taken back in the Glyphs view."),
                    Whose::FontInfo | Whose::All => {
                        // The foot of the font's window, which can lie behind Font Info.
                        self.windows.to_front = Some(self.window.id);
                        format!("Other changes came after “{label}”. It is taken back in the Glyphs view.")
                    }
                };
                self.window.say.clone_from(&words);
                let then = |cx: &Cx<'_>| cx.desk(|_, stand| stand.front = Front::Glyphs);
                self.window.help = Some(Help { words, label: "Show Glyphs".to_owned(), then: Box::new(then) });
                return;
            }
            Some(Way::Font) => json!({}),
            Some(Way::Own) | None => whose.with(json!({})),
        };
        let command = if row == REDO { REDO } else { UNDO };
        if let Err(e) = self.execute(command, &params) {
            self.window.say = e;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_kit::Place;
    use glyphcraft_kit::state::Camera;

    use super::*;

    /// With the window Kerning Groups in front, Undo takes back what was done in it, not an older change of the letter that is
    /// open behind it.
    #[test]
    fn undo_in_a_window_takes_back_its_own_change_and_not_one_of_the_letter_behind_it() {
        const GROUPS: &str = "22.2.14";
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.session.execute("glyph.addGlyphs", &json!({ "text": "one two", "keepNames": true })).unwrap();
        app.settle();
        let tab = app.desk().add(vec!["one".to_owned()]).unwrap();
        app.desk().tab_mut(tab).unwrap().leave_text();
        app.window.stand.front = Front::Tab(tab);
        let group = |glyph: &str, name: Value| json!({ "glyphs": [glyph], "group": name });
        let of = |app: &App, glyph: &str| app.doc().unwrap().font.glyph(glyph).unwrap().kern_groups.left.clone();

        app.act("the letter", |app| drop(app.execute("kerning.setLeftGroup", &group("one", json!("first"))).unwrap()));
        app.window.open(GROUPS);
        app.window.part_in_front = Some(GROUPS);
        app.act("the window", |app| drop(app.execute("kerning.setLeftGroup", &group("two", json!("second"))).unwrap()));
        assert_eq!(of(&app, "two").as_deref(), Some("second"));

        app.act(UNDO, |app| app.run_row(UNDO));
        assert_eq!((of(&app, "one").as_deref(), of(&app, "two").as_deref()), (Some("first"), None));
        app.act(UNDO, |app| app.run_row(UNDO));
        assert_eq!(of(&app, "one"), None);
        app.act(REDO, |app| app.run_row(REDO));
        app.act(REDO, |app| app.run_row(REDO));
        assert_eq!((of(&app, "one").as_deref(), of(&app, "two").as_deref()), (Some("first"), Some("second")));
    }

    /// A letter that took the place of the open one goes again with Undo, with any tool, and the font isn't touched.
    #[test]
    fn undo_brings_back_the_letter_that_another_took_the_place_of_and_leaves_the_font() {
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.session.execute("glyph.addGlyphs", &json!({ "text": "one two", "keepNames": true })).unwrap();
        app.settle();
        let tab = app.desk().add(vec!["two".to_owned(), "one".to_owned()]).unwrap();
        app.window.stand.front = Front::Tab(tab);
        let place = Place { line: 0, letter: 1 };
        let near = Camera { x: 40.0, y: 7.0, scale: 3.0, room: [800.0, 600.0], covered: [0.0; 2], under: 0.0 };
        let now = app.desk().tab_mut(tab).unwrap();
        now.open_at(place);
        now.camera = Some(near);
        app.settle();
        let (font, before) = (app.doc().unwrap().font.clone(), app.doc().unwrap().history.undo.len());

        app.act("the panel", |app| app.desk().tab_mut(tab).unwrap().replace(place, "two".to_owned(), false));
        app.desk().tab_mut(tab).unwrap().camera = Some(Camera { scale: 1.0, ..near });
        let seen = |app: &mut App| {
            let tab = app.desk().tab(tab).unwrap();
            (tab.lines()[0].letters.concat(), tab.open_place(), tab.camera.unwrap().scale)
        };
        assert_eq!(seen(&mut app), ("twotwo".to_owned(), Some(place), 1.0));
        app.act(UNDO, |app| app.run_row(UNDO));
        assert_eq!(seen(&mut app), ("twoone".to_owned(), Some(place), 3.0));
        app.act(REDO, |app| app.run_row(REDO));
        assert_eq!(seen(&mut app), ("twotwo".to_owned(), Some(place), 1.0));
        app.act(UNDO, |app| app.run_row(UNDO));

        assert!(app.doc().unwrap().font.same_as(&font));
        assert_eq!(app.doc().unwrap().history.undo.len(), before);
        // Drawing in the letter that came back ends what Redo would do.
        app.act("the letter", |app| drop(app.execute("spacing.setWidth", &json!({ "glyphs": ["one"], "value": 321 })).unwrap()));
        app.act(REDO, |app| app.run_row(REDO));
        assert_eq!(seen(&mut app).0, "twoone");
    }

    /// With the Text tool no letter is open: what was done last comes back first, typing and changes of the font in the order
    /// they were done.
    #[test]
    fn undo_with_no_letter_open_takes_back_typing_and_changes_of_the_font_in_their_order() {
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.session.execute("glyph.addGlyphs", &json!({ "text": "one two", "keepNames": true })).unwrap();
        app.settle();
        let tab = app.desk().add(vec!["two".to_owned(), "one".to_owned()]).unwrap();
        app.desk().tab_mut(tab).unwrap().leave_text();
        app.window.stand.front = Front::Tab(tab);
        app.window.stand.tool = Tool::Text;
        let width = |app: &App| app.doc().unwrap().font.glyph("one").unwrap().layers[0].width;
        let before = width(&app);
        app.act("typed", |app| app.desk().tab_mut(tab).unwrap().replace(Place { line: 0, letter: 1 }, "two".to_owned(), false));
        app.act("the font", |app| drop(app.execute("spacing.setWidth", &json!({ "glyphs": ["one"], "value": 321 })).unwrap()));
        let seen = |app: &mut App| (app.desk().tab(tab).unwrap().lines()[0].letters.concat(), width(app));

        app.act(UNDO, |app| app.run_row(UNDO));
        assert_eq!(seen(&mut app), ("twotwo".to_owned(), before));
        app.act(UNDO, |app| app.run_row(UNDO));
        assert_eq!(seen(&mut app), ("twoone".to_owned(), before));
        app.act(REDO, |app| app.run_row(REDO));
        assert_eq!(seen(&mut app), ("twotwo".to_owned(), before));
        app.act(REDO, |app| app.run_row(REDO));
        assert_eq!(seen(&mut app), ("twotwo".to_owned(), 321.0));
    }
}
