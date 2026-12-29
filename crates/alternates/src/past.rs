//! Undo for what is only in the window: a new rule, a glyph without its alternate, a column the form hides. The steps of the
//! font are the engine's. Each step here knows the newest one of the font at its time, or the one it made itself, so that both
//! are taken back in the order they happened, and what the window holds follows the font.

use std::collections::HashMap;

use glyphcraft_kit::engine::DocState;

use crate::change::{Draft, Key};
use crate::model::Member;

const MAX_STEPS: usize = 500;

/// What the window holds and the font doesn't, with the chosen rule.
#[derive(Clone, Debug, Default)]
pub struct Holds {
    pub drafts: Vec<Draft>,
    pub pending: HashMap<Key, Vec<String>>,
    pub stash: HashMap<Key, [Vec<Member>; 2]>,
    pub chosen: Option<Key>,
}

impl Holds {
    /// Whether both hold the same. Which rule is chosen doesn't count.
    fn same(&self, other: &Holds) -> bool {
        fn filled<T: PartialEq>(one: &HashMap<Key, T>, other: &HashMap<Key, T>, empty: fn(&T) -> bool) -> bool {
            let within =
                |a: &HashMap<Key, T>, b: &HashMap<Key, T>| a.iter().filter(|(_, held)| !empty(held)).all(|(key, held)| b.get(key) == Some(held));
            within(one, other) && within(other, one)
        }
        self.drafts == other.drafts
            && filled(&self.pending, &other.pending, Vec::is_empty)
            && filled(&self.stash, &other.stash, |[first, second]| first.is_empty() && second.is_empty())
    }
}

/// What a step did to the font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    /// Nothing. The number is that of the font's newest step then.
    Nothing(u64),
    /// It asked the font for a change that isn't carried out yet.
    Asked(u64),
    /// The step of the font with this number.
    Step(u64),
}

#[derive(Clone, Debug)]
struct Step {
    before: Holds,
    after: Holds,
    made: Made,
}

#[derive(Default)]
pub struct Past {
    back: Vec<Step>,
    forth: Vec<Step>,
}

/// The number of the font's newest step that is not taken back, 0 for none.
pub fn newest(doc: &DocState) -> u64 {
    doc.history.undo.iter().rev().find(|entry| entry.takes_back.is_none()).map_or(0, |entry| entry.step)
}

/// Whether the font has the step `step`; `None` when its history doesn't know it any more.
fn stands(doc: &DocState, step: u64) -> Option<bool> {
    let history = &doc.history;
    // The newest entry about it counts: a step can be taken back for one glyph, and done again.
    let about = history.undo.iter().rev().filter_map(|entry| entry.takes_back.as_ref()).find(|taken| taken.step == step);
    if history.redo.iter().any(|entry| entry.step == step) {
        return Some(false);
    }
    about.map(|taken| taken.redo).or_else(|| history.undo.iter().any(|entry| entry.step == step).then_some(true))
}

impl Past {
    /// Notes what one action did: what the window held before and after it. `asked` when it also asked the font for a change.
    pub fn note(&mut self, before: Holds, after: Holds, asked: bool, newest: u64) {
        if !asked && before.same(&after) {
            return;
        }
        self.forth.clear();
        self.back.push(Step { before, after, made: if asked { Made::Asked(newest) } else { Made::Nothing(newest) } });
        if self.back.len() > MAX_STEPS {
            self.back.remove(0);
        }
    }

    /// The change asked for last was carried out: `step` is the font's step it made, `None` when the font is as it was.
    pub fn came(&mut self, step: Option<u64>, holds: &Holds) {
        let Some(last) = self.back.last_mut() else { return };
        let Made::Asked(newest) = last.made else { return };
        last.after = holds.clone();
        last.made = step.map_or(Made::Nothing(newest), Made::Step);
        if step.is_none() && last.before.same(&last.after) {
            self.back.pop();
        }
    }

    /// What the window has to hold now that a step of the font was taken back or done again; `None` when it holds that already.
    pub fn follow(&mut self, doc: &DocState) -> Option<Holds> {
        let mut now = None;
        while let Some(step) = self.back.pop_if(|step| matches!(step.made, Made::Step(made) if stands(doc, made) == Some(false))) {
            now = Some(step.before.clone());
            self.forth.push(step);
        }
        if now.is_some() {
            return now;
        }
        while let Some(step) = self.forth.pop_if(|step| matches!(step.made, Made::Step(made) if stands(doc, made) == Some(true))) {
            now = Some(step.after.clone());
            self.back.push(step);
        }
        // The font was changed after its step was taken back: Redo doesn't come to it any more.
        if self.forth.last().is_some_and(|step| matches!(step.made, Made::Step(made) if stands(doc, made).is_none())) {
            self.forth.clear();
        }
        now
    }

    /// Whether Undo (`back`) or Redo comes to a step that is only in the window, `newest` being the font's newest step.
    pub fn comes_next(&self, back: bool, newest: u64) -> bool {
        let last = if back { self.back.last() } else { self.forth.last() };
        last.is_some_and(|step| matches!(step.made, Made::Nothing(then) if if back { then >= newest } else { then == newest }))
    }

    /// Takes that step back or does it again. Gives what the window holds then.
    pub fn go(&mut self, back: bool, newest: u64) -> Option<Holds> {
        if !self.comes_next(back, newest) {
            return None;
        }
        let (from, to) = if back { (&mut self.back, &mut self.forth) } else { (&mut self.forth, &mut self.back) };
        let step = from.pop()?;
        let holds = if back { step.before.clone() } else { step.after.clone() };
        to.push(step);
        Some(holds)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_kit::engine::Session;
    use glyphcraft_kit::json;

    use super::*;
    use crate::model::Rule;

    fn holding(rules: &[&str]) -> Holds {
        let draft = |(at, name): (usize, &&str)| Draft {
            at: at as u64,
            rule: Rule { name: Some((*name).to_owned()), ..Rule::default() },
            above: None,
            from: None,
        };
        Holds { drafts: rules.iter().enumerate().map(draft).collect(), ..Holds::default() }
    }

    /// Undo in the window takes back the steps of the window and of the font one by one, in the order they happened, and Redo
    /// brings them back: a new rule, then an alternate added for it, then another new rule.
    #[test]
    fn steps_of_the_window_and_of_the_font_are_taken_back_in_their_order() {
        let mut session = Session::new();
        session.execute("file.new", &json!({})).unwrap();
        session.execute("glyph.addGlyphs", &json!({"text": "first"})).unwrap();
        let start = newest(session.active().unwrap());
        let (none, one, other) = (holding(&[]), holding(&["one"]), holding(&["one", "other"]));
        let mut past = Past::default();

        past.note(none.clone(), one.clone(), false, start);
        past.note(one.clone(), one.clone(), true, start);
        session.execute("glyph.addGlyphs", &json!({"text": "second"})).unwrap();
        let added = newest(session.active().unwrap());
        past.came(Some(added), &one);
        past.note(one.clone(), other.clone(), false, added);

        assert!(past.go(true, added).unwrap().same(&one));
        assert!(!past.comes_next(true, added), "the step of the font comes first");
        session.execute("edit.undo", &json!({})).unwrap();
        assert!(past.follow(session.active().unwrap()).unwrap().same(&one));
        assert!(session.font().unwrap().glyph("first").is_some());
        assert!(past.go(true, start).unwrap().same(&none));
        assert!(!past.comes_next(true, start));

        assert!(past.go(false, start).unwrap().same(&one));
        assert!(!past.comes_next(false, start), "the step of the font comes first");
        session.execute("edit.redo", &json!({})).unwrap();
        assert!(past.follow(session.active().unwrap()).unwrap().same(&one));
        assert!(past.go(false, added).unwrap().same(&other));
    }
}
