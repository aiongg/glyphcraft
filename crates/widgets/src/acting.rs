//! Which glyphs a row, a menu or a dialog acts on, and which others use them.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use glyphcraft_kit::engine::model::attach::used_glyph;
use glyphcraft_kit::engine::model::{Font, Glyph, Shape};
use glyphcraft_kit::message::some_of;
use glyphcraft_kit::{Cx, Value, plain, scrub};

/// The most warnings that are shown.
const SAID: usize = 3;

/// The font, the state of it and the number of what is selected.
type About = (u64, u64, u64);

thread_local! {
    /// What [`chosen`] gave last for the Glyphs view.
    static CHOSEN: RefCell<Option<(About, Rc<Vec<String>>)>> = const { RefCell::new(None) };
}

/// What the glyphs selected in the Glyphs view depend on: the same as long as nothing changes, for whoever keeps something
/// worked out from them.
pub fn about(cx: &Cx<'_>) -> Option<About> {
    cx.doc().map(|doc| (doc.id, doc.revision, cx.stand.picked.version()))
}

/// The [`targets`], for a part that looks at them in every frame: all 65,000 glyphs of a large font can be selected. In the
/// Glyphs view the list is worked out once for as long as [`about`] is the same.
pub fn chosen(cx: &Cx<'_>) -> Rc<Vec<String>> {
    let (Some(about), None) = (about(cx), cx.tab()) else { return Rc::new(targets(cx)) };
    CHOSEN.with_borrow_mut(|kept| match kept {
        Some((of, names)) if *of == about => Rc::clone(names),
        _ => Rc::clone(&kept.insert((about, Rc::new(targets(cx)))).1),
    })
}

/// Whether there are [`targets`], without a list of them.
pub fn any(cx: &Cx<'_>) -> bool {
    let Some(font) = cx.font() else { return false };
    let there = |name: &str| font.glyph(name).is_some();
    match cx.tab() {
        None => cx.stand.picked.iter().any(|name| there(name)),
        Some(tab) => tab.open_letter().is_some_and(there) || !cx.selected_letters().is_empty(),
    }
}

/// The glyphs a row or menu acts on: the selected ones, in the Glyphs view or in the text, else the open letter of the tab.
pub fn targets(cx: &Cx<'_>) -> Vec<String> {
    let Some(font) = cx.font() else { return Vec::new() };
    match cx.tab() {
        None => cx.stand.picked.iter().filter(|name| font.glyph(name).is_some()).cloned().collect(),
        Some(_) if !cx.selected_letters().is_empty() => cx.selected_letters().into_iter().collect(),
        Some(tab) => tab.open_letter().filter(|name| font.glyph(name).is_some()).map(str::to_owned).into_iter().collect(),
    }
}

/// A warning of the engine as a sentence: a capital in front, and no marks around the names.
pub fn sentence(words: &str) -> String {
    let words = words.replace('`', "");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// The warnings in the answer of a command, the first few, for the foot of the window.
pub fn warned(answer: &Value) -> Option<String> {
    let said: Vec<&str> = answer.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let mut lines: Vec<String> = said.iter().take(SAID).map(|one| sentence(one)).collect();
    if said.len() > SAID {
        lines.push(format!("… and {} more", said.len() - SAID));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The masters an edit with `matchLayers` left as they were, those with the same reason together, for the first few reasons.
pub fn masters_left_out(font: &Font, answer: &Value) -> Option<String> {
    // A brush lists nodes under `skipped` and its masters beside them.
    let matched = answer.get("matched").and_then(Value::as_array)?;
    let lists = ["skipped", "skippedLayers"].into_iter().filter_map(|key| answer.get(key)?.as_array()).flatten();
    let mut left: Vec<(String, Vec<String>)> = Vec::new();
    for one in lists {
        let text = |key: &str| one.get(key).and_then(Value::as_str);
        let (Some(layer), Some(reason)) = (text("layer"), text("reason")) else { continue };
        // The reason names the master, but not where the edit was tried there and refused.
        let master = font.masters.iter().find(|master| master.id == layer).map_or(layer, |master| master.name.as_str());
        let named = reason.split_once(": ").filter(|_| text("why") != Some("refused"));
        let (name, why) = named.unwrap_or((master, reason));
        let why = why.replace('`', "");
        match left.iter_mut().find(|(other, _)| *other == why) {
            Some((_, names)) => names.push(name.to_owned()),
            None => left.push((why, vec![name.to_owned()])),
        }
    }
    let more = left.len().saturating_sub(SAID);
    let mut lines: Vec<String> = left.iter().take(SAID).map(|(why, names)| format!("Not in {}: {why}", some_of(names))).collect();
    if more > 0 {
        lines.push(format!("… and {more} more; done in {}", matched.len().saturating_add(1)));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Runs an edit of a drawing, on every master when `all`. The masters it left as they were are named at the foot of the window.
/// While the icon of a number field is dragged it is an edit of this master: ⌥ makes the steps finer then.
pub fn run_in_masters(cx: &Cx<'_>, all: bool, command: &'static str, mut params: Value) {
    if scrub::now().is_some() {
        cx.run(command, params);
        return;
    }
    if let (Some(params), true) = (params.as_object_mut(), all) {
        params.insert("matchLayers".to_owned(), Value::Bool(true));
    }
    cx.work(move |session, _, _| match session.execute(command, &params) {
        Ok(answer) => session.font().ok().and_then(|font| masters_left_out(font, &answer)),
        Err(e) => Some(plain(&e)),
    });
}

/// Where feature code still has an old name after a rename: in files the font includes, which the app doesn't change.
pub fn left_behind(answer: &Value) -> Option<String> {
    let word = |used: &Value, key: &str| used.get(key).and_then(Value::as_str).unwrap_or("").replace('`', "");
    let used: Vec<&Value> = answer.get("stillUsed").and_then(Value::as_array).into_iter().flatten().collect();
    let mut lines: Vec<String> =
        used.iter().take(SAID).map(|used| format!("{} still stands in {}", word(used, "name"), word(used, "place"))).collect();
    if used.len() > SAID {
        lines.push(format!("… and {} more", used.len() - SAID));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Removes glyphs with the parameters of `glyph.removeGlyph`. Where a person's own feature code still names one of them, the app
/// says so, and which glyphs stay because they are locked.
pub fn remove(cx: &Cx<'_>, params: Value) {
    cx.work(move |session, _, _| match session.execute("glyph.removeGlyph", &params) {
        Ok(answer) => {
            let locked: Vec<&str> =
                answer.get("skipped").and_then(Value::as_array).into_iter().flatten().filter_map(|one| one.get("glyph")?.as_str()).collect();
            let stays = (!locked.is_empty()).then(|| format!("Locked, not deleted: {}", some_of(&locked)));
            let said: Vec<String> = stays.into_iter().chain(warned(&answer)).collect();
            (!said.is_empty()).then(|| said.join("\n"))
        }
        Err(e) => Some(plain(&e)),
    });
}

/// The path of an entry of the sidebar as the query answers it, in the form of
/// [`glyphcraft_kit::state::Overview::entries`].
pub fn path(entry: &Value) -> String {
    let parts = entry.get("path").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    parts.collect::<Vec<_>>().join("/")
}

/// A glyph that is built with others.
pub struct User<'a> {
    pub glyph: &'a str,
    /// Those of the others it is built with, each once.
    pub of: Vec<&'a str>,
}

/// Every glyph that has one of `names` as a component, corner, cap, segment component or brush, in any layer or its
/// background.
pub fn users<'a>(font: &'a Font, names: &[String]) -> Vec<User<'a>> {
    let names: HashSet<&str> = names.iter().map(String::as_str).collect();
    let user = |glyph: &'a Glyph| {
        let mut of: Vec<&str> = Vec::new();
        for name in parts(glyph).filter(|name| names.contains(name)) {
            if !of.contains(&name) {
                of.push(name);
            }
        }
        (!of.is_empty()).then_some(User { glyph: &glyph.name, of })
    };
    font.glyphs.iter().filter_map(|glyph| user(glyph)).collect()
}

/// The [`users`] of `names` that are not among them: those that lose a part when `names` are deleted.
pub fn other_users<'a>(font: &'a Font, names: &[String]) -> Vec<User<'a>> {
    let own: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut found = users(font, names);
    found.retain(|user| !own.contains(user.glyph));
    found
}

/// The names of the glyphs `glyph` is built with, one for each use.
fn parts(glyph: &Glyph) -> impl Iterator<Item = &str> {
    glyph.layers.iter().flat_map(|layer| {
        let back = layer.info.background.as_ref();
        let shapes = layer.shapes.iter().chain(back.into_iter().flat_map(|back| back.shapes.iter()));
        let hints = layer.info.hints.iter().chain(back.into_iter().flat_map(|back| back.hints.iter()));
        let components = shapes.filter_map(|shape| match shape {
            Shape::Component(component) => Some(component.glyph.as_str()),
            _ => None,
        });
        components.chain(hints.filter_map(|hint| used_glyph(hint).map(|(_, name)| name)))
    })
}
