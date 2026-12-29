//! The link of the panel Used In: what was done to the component of one letter is done to the same component of the other
//! glyphs, with the engine's `component.sameChange`, in the same step of Undo. The shell calls [`follow`] after every
//! frame, so every tool, field and key that changes the component reaches them all.

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Component, Layer, Shape};
use glyphcraft_kit::state::{Desk, Link, Stand, Tab};
use glyphcraft_kit::{Value, json, plain};

/// Takes what was done since the last call to the other glyphs. The link goes when another letter is opened, another master
/// is worked in or another component is selected. Gives what the window says, if anything.
pub fn follow(session: &mut Session, desk: &Desk, stand: &mut Stand) -> Option<String> {
    stand.used_in.held = session.interaction().is_some();
    let link = stand.used_in.link.as_ref()?;
    let Some(at) = desk.front(stand.front).and_then(|tab| still(session, tab, link)) else {
        stand.used_in.link = None;
        return None;
    };
    if stand.used_in.held {
        return None;
    }
    let link = stand.used_in.link.as_mut()?;
    let seen = link.seen;
    // Every step made from now on has a higher number, and one that Redo brings back has a lower one.
    link.seen = session.next_step();
    if seen == 0 {
        return None;
    }
    let (params, count) = change(session, stand, at, seen)?;
    let reply = session.execute("component.sameChange", &params);
    let said = match reply {
        Ok(reply) if reply["glyphs"].as_array().is_some_and(|changed| !changed.is_empty()) => {
            let folded = session.fold_newest_undo_steps(count).and_then(|()| session.newest_undo_step_is_whole());
            folded.err().map(|e| plain(&e))
        }
        Ok(_) => None,
        Err(e) => Some(plain(&e)),
    };
    if let Some(link) = stand.used_in.link.as_mut() {
        link.seen = session.next_step();
    }
    said
}

/// The place of the linked component among the shapes, while the link holds.
fn still(session: &Session, tab: &Tab, link: &Link) -> Option<usize> {
    if tab.open_letter() != Some(link.letter.as_str()) {
        return None;
    }
    let font = &session.doc().ok()?.font;
    let place = tab.open_place()?;
    let line = tab.lines().get(place.line)?;
    let known = |id: &&String| font.master(id).is_ok();
    let own = line.own.get(&place.letter).filter(known).or(line.master.as_ref().filter(known));
    if own.map(String::as_str).or_else(|| font.masters.first().map(|m| m.id.as_str())) != Some(link.master.as_str()) {
        return None;
    }
    let layer = font.glyph(&link.letter)?.layer(&link.master)?;
    let at = place_of(layer, link)?;
    let other = |&shape: &usize| shape != at && matches!(layer.shapes.get(shape), Some(Shape::Component(_)));
    (!tab.selection.shapes.iter().any(other)).then_some(at)
}

fn place_of(layer: &Layer, link: &Link) -> Option<usize> {
    let is = |shape: &Shape| matches!(shape, Shape::Component(own) if own.id == link.component && own.glyph == link.base);
    layer.shapes.iter().position(is)
}

fn component<'l>(layer: &'l Layer, link: &Link) -> Option<&'l Component> {
    match layer.shapes.get(place_of(layer, link)?) {
        Some(Shape::Component(own)) => Some(own),
        _ => None,
    }
}

/// The parameters of `component.sameChange` for the steps made after `seen`, and how many those are: `None` when they left
/// the component as it was.
fn change(session: &Session, stand: &Stand, at: usize, seen: u64) -> Option<(Value, usize)> {
    let link = stand.used_in.link.as_ref()?;
    let doc = session.doc().ok()?;
    let steps: Vec<_> = doc.history.undo.iter().rev().take_while(|step| step.step > seen).collect();
    // Undo of one letter is a step of its own that takes back what was done, to all it was done to.
    if steps.iter().any(|step| step.takes_back.is_some()) {
        return None;
    }
    let own = |font: &glyphcraft_kit::engine::model::Font| component(font.glyph(&link.letter)?.layer(&link.master)?, link).cloned();
    let (was, is) = (own(&steps.last()?.font)?, own(&doc.font)?);
    // Only what the other glyphs can be given counts: not a lock, or the accent set free.
    let same_shape = was.transform == is.transform && was.info.smart_values == is.info.smart_values && was.location() == is.location();
    if same_shape && was.stated_scale_strokes() == is.stated_scale_strokes() {
        return None;
    }
    let font = &doc.font;
    let locked = |name: &str, at: usize| {
        font.glyph(name).is_none_or(|glyph| {
            glyph.info.locked
                || glyph.layer(&link.master).is_none_or(|layer| matches!(layer.shapes.get(at), Some(Shape::Component(own)) if own.info.locked))
        })
    };
    let members: Vec<Value> = (link.members.iter())
        .filter(|(name, at)| !stand.used_in.out.contains(name) && !locked(name, *at))
        .map(|(name, at)| json!({ "glyph": name, "component": at }))
        .collect();
    let params = json!({
        "glyph": link.letter,
        "component": at,
        "master": link.master,
        "undoSteps": steps.len(),
        "members": members,
        "allMasters": stand.used_in.all_masters,
    });
    Some((params, steps.len()))
}
