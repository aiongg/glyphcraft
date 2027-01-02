//! The steps of the filter window (2.5.1): how they are written down, those kept under a name, and the last filter again (2.5.2).

use std::cell::RefCell;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::settings::Reserved;
use glyphcraft_kit::{Cx, RowState, Value, json, plain};

use super::kinds::{Kind, Values, What};
use super::{About, Outcome, change, letters, reason};

/// The most steps in one go, and the most kept under names.
pub const MOST: usize = 20;
const MOST_KEPT: usize = 100;

#[derive(Clone, PartialEq)]
pub struct Step {
    pub kind: Kind,
    pub values: Values,
}

/// Steps with the name they are kept under.
#[derive(Clone)]
pub struct Named {
    pub name: String,
    pub steps: Vec<Step>,
}

thread_local! {
    static LAST: RefCell<Vec<Step>> = const { RefCell::new(Vec::new()) };
    static KEPT: RefCell<Vec<Named>> = const { RefCell::new(Vec::new()) };
}

fn write(steps: &[Step]) -> Value {
    steps.iter().map(|step| json!({"filter": step.kind.id(), "values": step.values})).collect()
}

/// What is read may come from another version or be edited by hand: a value that doesn't fit is left out, and so are steps
/// nobody knows.
fn read(steps: &Value) -> Vec<Step> {
    let one = |step: &Value| {
        let kind = Kind::of_id(step.get("filter")?.as_str()?)?;
        let mut values = Values::new();
        for (field, key) in kind.fields().iter().flat_map(|field| field.keys().map(move |key| (field, key))) {
            let Some(value) = step.get("values").and_then(|values| values.get(key)) else { continue };
            let sound = match field.what {
                What::Number { least, most, .. } | What::Locked { least, most, .. } | What::Pair { least, most, .. } => {
                    value.as_f64().map(|value| json!(value.clamp(least, most)))
                }
                What::Stem => value.as_f64().filter(|value| *value > 0.0).map(|value| json!(value)),
                What::Check(_) | What::Switch(_) => value.as_bool().map(|value| json!(value)),
                What::Choice(words) => value.as_str().filter(|value| words.iter().any(|(word, ..)| word == value)).map(|value| json!(value)),
            };
            values.extend(sound.map(|value| (key, value)));
        }
        Some(Step { kind, values })
    };
    steps.as_array().into_iter().flatten().filter_map(one).take(MOST).collect()
}

/// Reads both from the settings, when the app starts.
pub fn from_settings(session: &Session) {
    let stored = |which| session.settings().reserved::<Value>(which).ok().flatten().unwrap_or_default();
    LAST.set(read(&stored(Reserved::LastSteps)));
    let all = stored(Reserved::FilterSteps);
    let named = |one: &Value| Some(Named { name: one.get("name")?.as_str()?.to_owned(), steps: read(one.get("steps")?) });
    KEPT.set(all.as_array().into_iter().flatten().filter_map(named).filter(|one| !one.steps.is_empty()).take(MOST_KEPT).collect());
}

pub fn kept() -> Vec<Named> {
    KEPT.with_borrow(Clone::clone)
}

/// Keeps `steps` under a name, in the place of those that have it; without steps the name goes.
pub fn keep(cx: &Cx<'_>, name: &str, steps: &[Step]) {
    let all = KEPT.with_borrow_mut(|kept| {
        let at = kept.iter().position(|one| one.name == name);
        match (at, steps.is_empty()) {
            (Some(at), true) => {
                kept.remove(at);
            }
            (Some(at), false) => {
                if let Some(one) = kept.get_mut(at) {
                    one.steps = steps.to_vec();
                }
            }
            (None, true) => {}
            (None, false) => {
                kept.push(Named { name: name.to_owned(), steps: steps.to_vec() });
                kept.truncate(MOST_KEPT);
            }
        }
        kept.iter().map(|one| json!({"name": one.name, "steps": write(&one.steps)})).collect::<Value>()
    });
    cx.work(move |session, _, _| session.settings_mut().set_reserved(Reserved::FilterSteps, &all).err().map(|e| e.to_string()));
}

/// These steps ran last.
pub fn ran(session: &mut Session, steps: &[Step]) {
    LAST.set(steps.to_vec());
    // Rerun goes on working until the app ends when the settings can't be written.
    let _ = session.settings_mut().set_reserved(Reserved::LastSteps, &write(steps));
}

/// The name of steps: that of the filter when it is one.
pub fn name(steps: &[Step]) -> &'static str {
    match steps {
        [] => "Filter",
        [one] => one.kind.name(),
        _ => "Several Steps",
    }
}

/// The name of what Rerun runs.
pub fn last() -> Option<&'static str> {
    LAST.with_borrow(|last| (!last.is_empty()).then(|| name(last)))
}

/// Rerun can be used when there is a last filter and a letter for it.
pub fn can_rerun(cx: &Cx<'_>) -> RowState {
    let hatches = LAST.with_borrow(|last| last.iter().any(|step| step.kind == Kind::Hatch));
    match () {
        () if last().is_none() => RowState::OFF,
        () if hatches => super::front(cx),
        () => super::state(cx),
    }
}

/// The last filter again, on the letters selected now, in the master one sees. No window opens.
pub fn rerun(cx: &Cx<'_>) {
    let steps = LAST.with_borrow(Clone::clone);
    let (Some(about), Some(font)) = (About::of(cx, letters(cx)), cx.font()) else { return };
    let traces = steps.first().is_some_and(|step| step.kind == Kind::Trace) && cx.background_open();
    let about = if traces { about.in_front(cx) } else { about };
    let change = change(&steps, &about, font, usize::MAX, false);
    let (before, about) = (cx.doc().map(|doc| std::sync::Arc::clone(&doc.font)), about);
    if about.selection != glyphcraft_tools::Selection::new() {
        // The nodes that were selected may be others afterwards.
        cx.change_tab(|tab| tab.selection = glyphcraft_tools::Selection::new());
    }
    if let Some(before) = before.clone().filter(|_| steps.iter().any(|step| step.kind == Kind::Trace)) {
        return super::trace::go(cx, std::sync::Arc::default(), steps, change, &about, before);
    }
    cx.work(move |session, _, _| match session.execute("command.batch", &change) {
        Ok(answer) => {
            let outcome = Outcome::read(&answer, &before?, session, (&about.letters, &about.letters), &about.layer).ok()?;
            let words = outcome.sentences().join(" ");
            (!words.is_empty()).then_some(words)
        }
        Err(e) => Some(reason(&plain(&e))),
    });
}
