//! Groups from Shapes (card K7): groups of the glyphs whose sides have the same shape, for those that have none.

use std::rc::Rc;

use serde_json::{Value, json};

use super::super::groups::from_shapes;
use super::super::reading::measured;
use super::super::{Kern, fill};
use super::GroupWords;
use crate::places::PlaceCx;
use crate::places::properties::p28_groups::ALIKE;
use crate::places::shared::order::Kind;

/// The tag of the reply of the engine.
pub const TAG: &str = "kern.shapes";
/// Most letters groups are made of from their shapes.
const MEASURED: usize = 2_000;
/// How deep from the outermost point the shapes are compared, in parts of the x-height: past the serifs.
const DEPTH: f64 = 0.4;

/// Groups from Shapes was asked for. Asks the engine which sides look alike.
pub(super) fn ask(kern: &mut Kern, cx: &mut PlaceCx<'_>, words: &GroupWords) {
    kern.finish(cx);
    let doc = Rc::clone(&cx.view.doc);
    let free = |name: &str| doc.font.glyph(name).is_some_and(|g| g.kern_groups.left.is_none() || g.kern_groups.right.is_none());
    let entries = doc.order.entries.iter().filter(|e| e.base == e.name);
    let entries =
        entries.filter(|e| matches!(e.kind, Kind::Upper | Kind::Lower | Kind::Letter | Kind::Figure) && free(&e.name) && measured(&doc, &e.name));
    let glyphs: Vec<&str> = entries.map(|e| &*e.name).take(MEASURED).collect();
    if glyphs.is_empty() {
        // Accented letters can still join the group of theirs.
        make(&Value::Null, cx, words);
    } else {
        let params = json!({ "maxDifference": cx.view.em() * ALIKE, "depthShare": DEPTH, "glyphs": glyphs, "apply": false });
        cx.ask(TAG, "kerning.buildGroups", params);
    }
}

/// Makes the groups the engine proposed.
pub(super) fn make(proposal: &Value, cx: &mut PlaceCx<'_>, words: &GroupWords) {
    let shaped = from_shapes(&cx.view, proposal);
    match shaped.groups.command(words.shaped.as_str()) {
        Some(command) => {
            cx.edit(command);
            let text = fill(words.shaped_some.as_str(), "count", &shaped.made.to_string());
            cx.say(fill(&text, "glyphs", &shaped.letters.to_string()));
        }
        None => cx.say(words.shaped_none.as_str()),
    }
}

impl Kern {
    /// The engine replied to [`TAG`]. The next pass makes the groups.
    pub fn shaped(&mut self, reply: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        match reply {
            Ok(proposal) => self.group.shapes = Some(proposal.clone()),
            Err(why) => cx.say(why.as_str()),
        }
    }
}
