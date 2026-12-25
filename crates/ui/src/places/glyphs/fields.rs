//! What the fields of the right pane show for one letter or for many, and the commands behind them. A change goes to all
//! of the letters in one undo step.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph};
use glyphcraft_spacing::{Field, Scope, derives_metrics_with, effective_key, glyph_metric};
use serde_json::{Value, json};

use super::pane::KindOf;
use super::{GlyphsWords, fill, strings};
use crate::app::notices::counted;
use crate::app::targets::no_drawing;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::space::links::{self, Edge, Entered, Links};
use crate::places::edit::space::sides::sum;
use crate::places::kit::number;
use crate::places::properties::p28_groups::{self, Pick};
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::shared::store::{Drawn, View};
use crate::places::shared::weights::Weight;

/// What stands in a field whose letters differ.
pub const DIFFER: &str = "–";
/// Longest chain of sides that follow each other that is read.
const CHAIN: usize = 64;

/// The value all of `values` have; `None` where two differ, or without any.
pub fn same<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

/// What letters have in common; `None` where they differ. A text is empty where none is set.
#[derive(Default)]
pub struct Common {
    pub kind: Option<KindOf>,
    pub script: Option<String>,
    pub export: Option<bool>,
    /// Every tag of one of them, with how many have it.
    pub tags: Vec<(String, usize)>,
}

impl Common {
    pub fn of(names: &[Arc<str>], cx: &mut PlaceCx<'_>) -> Common {
        let font = Arc::clone(&cx.view.doc.font);
        let glyphs: Vec<&Arc<Glyph>> = names.iter().filter_map(|n| font.glyph(n)).collect();
        let props = cx.old_window().session.effective_props().ok();
        let props = || glyphs.iter().map(|g| props.as_ref().and_then(|p| p.get(g)));
        let text = |v: &Option<String>| v.clone().unwrap_or_default();
        let mut tags: BTreeMap<&str, usize> = BTreeMap::new();
        for tag in glyphs.iter().flat_map(|g| g.info.tags.iter()) {
            *tags.entry(tag.as_str()).or_default() += 1;
        }
        Common {
            kind: same(props().map(|p| p.map_or(KindOf::Other, |p| KindOf::read(p.category.value.as_deref(), p.case.value.as_deref())))),
            script: same(props().map(|p| p.map(|p| text(&p.script.value)).unwrap_or_default())),
            export: same(glyphs.iter().map(|g| g.export)),
            tags: tags.into_iter().map(|(tag, count)| (tag.to_string(), count)).collect(),
        }
    }
}

/// The left side, the width and the right side the letters share at the held weight, in whole units, as its master has
/// them. A letter with nothing in it has a width alone.
pub fn room_of(names: &[Arc<str>], cx: &PlaceCx<'_>) -> [Option<f64>; 3] {
    shared(names.iter().map(|n| cx.view.own(n)))
}

fn shared(drawn: impl Iterator<Item = Rc<Drawn>> + Clone) -> [Option<f64>; 3] {
    let left = same(drawn.clone().map(|d| d.bounds.is_some().then(|| d.left().round()))).flatten();
    let right = same(drawn.clone().map(|d| d.bounds.is_some().then(|| d.right().round()))).flatten();
    [left, same(drawn.map(|d| d.width.round())), right]
}

/// What to say at the numbers of [`room_of`] where the letters show in another form than their master has, and that one
/// has another number; empty where there is nothing to say.
pub fn notes_of(names: &[Arc<str>], view: &View, words: &GlyphsWords) -> [String; 3] {
    let Some(weight) = view.weight().filter(|_| names.iter().any(|name| view.switches(name))) else { return Default::default() };
    let own = shared(names.iter().map(|n| view.own(n)));
    let shown = shared(names.iter().map(|n| view.get(n)));
    let say = |(own, shown): (Option<f64>, Option<f64>)| match (own, shown) {
        (Some(own), Some(shown)) if own != shown => {
            let said = fill(words.other_form.as_str(), "value", &number(shown));
            fill(&said, "weight", &weight.name)
        }
        _ => String::new(),
    };
    let ([left, width, right], [l, w, r]) = (own, shown);
    [(left, l), (width, w), (right, r)].map(say)
}

pub fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

/// The step that sets `field` of `names` at `master`. Letters that hold the shape of one of them beside outlines of their
/// own keep their drawing.
fn set_step(field: Field, names: &[String], master: &str, value: Value) -> Value {
    let mut params = json!({ "glyphs": names, "layer": master, "value": value });
    if matches!(field, Field::Left | Field::Right)
        && let Some(params) = params.as_object_mut()
    {
        params.insert("keepComposites".into(), true.into());
    }
    step(command_of(field), params)
}

pub fn batch(label: &str, steps: &[Value]) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

/// The name of the undo step of `names`; `words` are the English ones.
pub fn label_of(names: &[Arc<str>], doc: &Doc, words: &GlyphsWords) -> String {
    let who = match names {
        [one] => doc.show(one),
        many => counted(&Tongue::default(), &words.letters, many.len()),
    };
    craft::i18n::fmt_plain(words.space_of.as_str(), &[("letter", &who)])
}

fn command_of(field: Field) -> &'static str {
    match field {
        Field::Left => "spacing.setLeftSidebearing",
        Field::Right => "spacing.setRightSidebearing",
        _ => "spacing.setWidth",
    }
}

fn metric(font: &Font, name: &str, master: &str, field: Field) -> Option<f64> {
    let glyph = font.glyph(name)?;
    glyph_metric(font, glyph, links::layer(glyph, master)?, field).ok().flatten()
}

/// The letters whose `field` can be set at every one of `masters`: one made of parts that are aligned by themselves takes
/// its room from them. When that is all of them they stay, and the command says why it is refused.
fn settable(font: &Font, data: Option<&GlyphData>, names: &[Arc<str>], weight: &Weight) -> Vec<Arc<str>> {
    let has_own = |name: &Arc<str>| {
        // At a drawn weight that is its master, which the letter may lack; between, the drawings the letter has there.
        let drawn = links::sources(font, weight, name);
        let Some(glyph) = font.glyph(name) else { return false };
        let own = |id: &String| links::layer(glyph, id).is_some_and(|l| !derives_metrics_with(font, data, glyph, l));
        !drawn.is_empty() && drawn.iter().all(own)
    };
    let own: Vec<Arc<str>> = names.iter().filter(|n| has_own(n)).cloned().collect();
    if own.is_empty() { names.to_vec() } else { own }
}

/// Whether the side follows one of `set` without a difference, so it has the same number once that one is set.
fn goes_along(all: &Links, name: &Arc<str>, side: Side, set: &HashSet<Edge>) -> bool {
    let root = all.root(name, side);
    if root.0 == *name || !set.contains(&root) {
        return false;
    }
    let mut at: Edge = (Arc::clone(name), side);
    for _ in 0..CHAIN {
        if at == root {
            return true;
        }
        match all.of(&at.0, at.1) {
            Some(link) if !link.scaled && link.extra.abs() < 1e-6 => at = link.to.clone(),
            _ => return false,
        }
    }
    false
}

/// The steps that bring the sides and widths that follow `movers` in line at `masters`.
fn followers(font: &Font, all: &Links, movers: &[Arc<str>], side: Side, masters: &[&str], steps: &mut Vec<Value>) {
    let set: HashSet<&Arc<str>> = movers.iter().collect();
    let mut seen: HashSet<Edge> = HashSet::new();
    let mut behind: Vec<Edge> = Vec::new();
    for (name, side) in movers.iter().flat_map(|n| all.following(n, side)) {
        if set.contains(&name) || !seen.insert((Arc::clone(&name), side)) {
            continue;
        }
        behind.push((name, side));
    }
    links::update(font, all, &behind, masters, steps);
    links::widths(font, all, movers, &behind, masters, steps);
}

/// The font as it is when a side or a width changes: each value of a drag states the whole change from it.
pub struct Start {
    view: View,
    links: Links,
    drawn: HashMap<Arc<str>, Rc<Drawn>>,
}

impl Start {
    pub fn of(names: &[Arc<str>], cx: &PlaceCx<'_>) -> Start {
        let drawn = names.iter().map(|name| (Arc::clone(name), cx.view.get(name))).collect();
        Start {
            view: cx.view.clone(),
            links: Links::read_at(&cx.view.doc.font, cx.view.doc.data.as_deref(), cx.view.weight().and_then(Weight::nearest)),
            drawn,
        }
    }

    /// Gives `field` of `names` the number `value` at the held weight, as [`set_room`] does.
    pub fn put(&self, names: &[Arc<str>], field: Field, value: f64, label: &str) -> CommandRef {
        let steps = self.view.weight().map(|weight| number_steps(self, weight, names, field, value));
        batch(label, &steps.unwrap_or_default())
    }
}

/// The steps that give `field` of every letter the number `value` at the held weight. A number takes a side off what it
/// followed; at the other weights it keeps the room it has.
fn number_steps(from: &Start, weight: &Weight, names: &[Arc<str>], field: Field, value: f64) -> Vec<Value> {
    let (font, all) = (&from.view.doc.font, &from.links);
    let sources: Vec<&str> = weight.sources().collect();
    let mut movers = settable(font, from.view.doc.data.as_deref(), names, weight);
    let side = if field == Field::Left { Side::Left } else { Side::Right };
    if field != Field::Width {
        let set: HashSet<Edge> = movers.iter().map(|n| (Arc::clone(n), side)).collect();
        movers.retain(|n| !goes_along(all, n, side, &set));
    }
    let set = |name: &str, master: &str, value: f64| set_step(field, &[name.to_string()], master, json!((value * 100.0).round() / 100.0));
    let mut steps = Vec::new();
    if field != Field::Width {
        movers.iter().for_each(|name| links::free_width(font, all, &links::sources(font, weight, name), name, &mut steps));
    }
    for name in &movers {
        let Some(glyph) = font.glyph(name) else { continue };
        let there = links::sources(font, weight, name);
        let own = |id: &str| there.iter().any(|one| one == id);
        let keys: Vec<Scope> =
            glyph.layers.iter().filter(|l| own(&l.id)).filter_map(|l| effective_key(glyph, l, field).map(|(scope, _)| scope)).collect();
        if keys.is_empty() {
            continue;
        }
        // Keys of these drawings alone are no link of the other weights.
        if keys.iter().all(|scope| *scope == Scope::Local) {
            let there: Vec<&str> = there.iter().map(String::as_str).collect();
            links::free_in(font, all, name, field, &there, &mut steps);
            continue;
        }
        for master in links::writable(font, all, name).into_iter().filter(|id| !own(id)) {
            if let Some(now) = metric(font, name, master, field) {
                steps.push(set(name, master, now));
            }
        }
    }
    if let (true, [master]) = (weight.drawn.is_some(), sources.as_slice()) {
        steps.push(set_step(field, &strings(&movers), master, json!(value)));
    } else {
        // A weight between drawings moves each drawing it is made of by as much.
        for name in &movers {
            let drawn = from.drawn.get(name).cloned().unwrap_or_else(|| from.view.get(name));
            let delta = value
                - match field {
                    Field::Left => drawn.left(),
                    Field::Right => drawn.right(),
                    _ => drawn.width,
                };
            for master in &links::sources(font, weight, name) {
                if let Some(now) = metric(font, name, master, field) {
                    let to = now + delta;
                    steps.push(set(name, master, if field == Field::Width { to.max(0.0) } else { to }));
                }
            }
        }
    }
    let mut on: Vec<String> = movers.iter().flat_map(|name| links::reached(font, all, weight, name)).collect();
    on.sort();
    on.dedup();
    let on: Vec<&str> = on.iter().map(String::as_str).collect();
    followers(font, all, &movers, side, &on, &mut steps);
    steps
}

/// Sets a side of the letters, or their width with [`Field::Width`], to what was typed: a number or a sum at the held
/// weight, `= n` or `= n * 1.2` to follow a letter, or any other key the engine reads, kept at every weight. A
/// key with two signs, `== n`, is kept at the held weight alone.
pub fn set_room(names: &[Arc<str>], field: Field, text: &str, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
    let doc = Rc::clone(&cx.view.doc);
    let font = &doc.font;
    let Some(weight) = cx.view.weight().cloned() else { return };
    let label = label_of(names, &doc, &GlyphsWords::english());
    let from = Start::of(names, cx);
    let all = &from.links;
    let side = if field == Field::Left { Side::Left } else { Side::Right };
    let letter = |n: &str| -> Option<Arc<str>> {
        let one = n.chars().next().filter(|_| n.chars().count() == 1).and_then(|c| doc.letter(c)).cloned();
        one.or_else(|| font.glyph(n).map(|g| g.name.as_str().into()))
    };
    let read = if field == Field::Width { links::read_width(text, letter) } else { links::read(text, side, letter) };
    if let Some(Entered::Value(value)) = read {
        let steps = number_steps(&from, &weight, names, field, value);
        if !steps.is_empty() {
            cx.edit(batch(&label, &steps));
        }
        return;
    }
    if let Some((to, key)) = read.as_ref().and_then(|link| link.link(side)) {
        let mut free = settable(font, doc.data.as_deref(), names, &weight);
        // Neither a side nor a width can follow itself, nor one that follows it.
        free.retain(|name| !all.loops(name, (field != Field::Width).then_some(side), to));
        if !free.is_empty() {
            cx.edit(if field == Field::Width {
                links::hold_width(font, all, &weight, &free, &key, &label)
            } else {
                let sides: Vec<Edge> = free.into_iter().map(|name| (name, side)).collect();
                links::hold(font, all, &weight, &sides, &key, &label)
            });
            cx.say(fill(words.follows.as_str(), "letter", &doc.show(&to.0)));
            return;
        }
    }
    // A sum with letters that no key holds counts now.
    let counts = text.contains(char::is_alphabetic) && !read.as_ref().is_some_and(Entered::is_bare);
    if let Some(value) = counts.then(|| sum(font, &weight, field, text, letter)).flatten() {
        let steps = number_steps(&from, &weight, names, field, value);
        if !steps.is_empty() {
            cx.edit(batch(&label, &steps));
        }
        cx.say(fill(words.kept.as_str(), "value", &number(value)));
        return;
    }
    if !text.trim().starts_with('=') || read.as_ref().is_some_and(Entered::is_bare) {
        cx.say(words.bad_number.as_str());
        return;
    }
    // The engine reads any other key, and keeps a difference as it is typed.
    let sum: String = text.split_whitespace().collect();
    let here = links::of_one_weight(&sum).then_some(&weight);
    let masters: Vec<&str> = if here.is_some() { Vec::new() } else { font.masters.iter().map(|m| m.id.as_str()).collect() };
    let mut steps = Vec::new();
    for master in &masters {
        let there: Vec<Arc<str>> = names.iter().filter(|n| font.glyph(n).is_some_and(|g| g.layer(master).is_some())).cloned().collect();
        if !there.is_empty() {
            steps.push(set_step(field, &strings(&there), master, json!(sum)));
        }
    }
    // Then the intermediate layers, each the drawing of one letter, or the drawings of the held weight.
    for name in names {
        for id in links::held_by(font, all, here, name, field, &sum).into_iter().filter(|id| !masters.contains(id)) {
            steps.push(set_step(field, &[name.to_string()], id, json!(sum)));
        }
    }
    let mut on: Vec<String> = names.iter().flat_map(|name| links::brought(font, all, here, name)).collect();
    on.sort_unstable();
    on.dedup();
    let on: Vec<&str> = on.iter().map(String::as_str).collect();
    followers(font, all, names, side, &on, &mut steps);
    if !steps.is_empty() {
        cx.edit(batch(&label, &steps));
    }
}

/// Puts the letters into the group `text` on a side, or out of theirs with no text or a dash. Their pairs go the way they do
/// from the panel Kerning.
pub fn set_group(names: &[Arc<str>], side: Side, text: &str, cx: &mut PlaceCx<'_>) {
    let group = Some(text.trim()).filter(|t| !t.is_empty() && *t != "-" && *t != DIFFER);
    p28_groups::put(cx, names, side, &group.map_or(Pick::Out, |group| Pick::Into(group.to_string())));
}

pub fn set_kind(names: &[Arc<str>], kind: KindOf, cx: &mut PlaceCx<'_>) {
    let (category, case) = kind.kept();
    let names = strings(names);
    let steps = [
        step("glyph.setCategory", json!({ "glyphs": names, "category": category })),
        step("glyph.setCase", json!({ "glyphs": names, "case": case })),
    ];
    cx.edit(batch(GlyphsWords::english().kind.as_str(), &steps));
}

pub fn set_script(names: &[Arc<str>], text: &str, cx: &mut PlaceCx<'_>) {
    cx.run("glyph.setScript", json!({ "glyphs": strings(names), "script": text.trim().to_lowercase() }));
}

/// Gives every letter the tags in `text`, with commas between them, beside those it has.
pub fn add_tags(names: &[Arc<str>], text: &str, cx: &mut PlaceCx<'_>) {
    let tags: Vec<&str> = text.split(',').map(str::trim).filter(|t| !t.is_empty()).collect();
    if !tags.is_empty() {
        cx.run("glyph.addTag", json!({ "glyphs": strings(names), "tags": tags }));
    }
}

/// Sets a cell of the table that is kept as it is typed, by the engine's name of its column.
pub fn set_cell(names: &[Arc<str>], column: &str, text: &str, cx: &mut PlaceCx<'_>) {
    // What a glyph is made of belongs to a drawing.
    if column == "components"
        && let Some(weight) = cx.view.weight().filter(|w| w.drawn.is_none())
    {
        let why = cx.app.tongue.message(&no_drawing(&weight.name)).into_owned();
        return cx.say(why);
    }
    let master = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string);
    cx.run("fontView.setCell", json!({ "glyphs": strings(names), "column": column, "text": text, "master": master }));
}

#[cfg(test)]
mod tests {
    use super::same;

    #[test]
    fn letters_share_a_value_only_when_all_have_it() {
        assert_eq!((same([50, 50].into_iter()), same([50, 40].into_iter()), same(std::iter::empty::<i32>())), (Some(50), None, None));
    }

    /// At a master a letter without a drawing there is left out, and the others are set.
    #[test]
    fn a_letter_without_the_master_is_left_out() {
        let mut s = crate::places::testing::font();
        s.edit("o has no Bold", |font| {
            font.glyph_mut("o")?.layers.retain(|l| l.id != "m02");
            Ok(())
        })
        .unwrap();
        let bold = crate::places::shared::weights::Weight { drawn: Some("m02".into()), blend: vec![("m02".into(), 1.0)], ..Default::default() };
        let names: Vec<std::sync::Arc<str>> = vec!["n".into(), "o".into()];
        assert_eq!(super::settable(s.font().unwrap(), None, &names, &bold), ["n".into()]);
    }
}
