//! Taking something over from the other font: letters with what they are made of, and the kerning of a pair. The other
//! font is only read.
//!
//! A letter is taken as one saw it, so its parts that differ or are gone come along, and the letters built from those
//! follow. A letter the font lacks comes with its groups and its characters, as far as no other letter has them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, KernWrite, Layer, Shape, glyphs_side, side_group, ufo_side};

use super::found::{Dir, Found, Letter, Pair, parts};

/// Most letters a plan follows from part to part.
const MAX_PARTS: usize = 100_000;

/// What is taken: letters by their place in [`Found::letters`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub letters: Vec<usize>,
    /// The parts that come along.
    pub along: Vec<usize>,
    /// The letters of the font that change too, because they are built from one that is taken.
    pub follow: Vec<Arc<str>>,
    /// Locked letters, which stay as they are.
    pub locked: usize,
}

/// The place of each letter in the list, by its name there and by its name here.
pub struct Places<'f> {
    there: HashMap<&'f str, usize>,
    here: HashMap<&'f str, usize>,
}

impl<'f> Places<'f> {
    pub fn of(found: &'f Found) -> Places<'f> {
        let there = found.letters.iter().enumerate().filter_map(|(i, l)| Some((l.there.as_deref()?, i))).collect();
        let here = found.letters.iter().enumerate().filter(|(_, l)| l.here).map(|(i, l)| (&*l.name, i)).collect();
        Places { there, here }
    }
}

/// Whether the letter looks other than it did by its own drawing, so that what is built from it does too.
fn matters(letter: &Letter) -> bool {
    !letter.here || letter.what.drawn || letter.what.moved || letter.what.space
}

/// What comes along when the letters at `chosen` are taken.
pub fn plan(now: &Font, then: &Font, found: &Found, places: &Places<'_>, chosen: &[usize]) -> Plan {
    let mut out = Plan::default();
    let mut seen: HashSet<usize> = HashSet::new();
    let locked = |l: &Letter| l.here && now.glyph(&l.name).is_some_and(|g| g.info.locked);
    for i in chosen {
        let Some(letter) = found.letters.get(*i).filter(|l| l.there.is_some()) else { continue };
        if locked(letter) {
            out.locked += 1;
        } else if seen.insert(*i) {
            out.letters.push(*i);
        }
    }
    // Every part of them, also of those that are the same themselves.
    let mut names: Vec<&str> = out.letters.iter().filter_map(|i| found.letters.get(*i)?.there.as_deref()).collect();
    let mut looked: HashSet<&str> = names.iter().copied().collect();
    let mut at = 0;
    while let Some(name) = names.get(at).copied() {
        at += 1;
        let Some(glyph) = then.glyph(name).filter(|_| names.len() < MAX_PARTS) else { continue };
        for part in parts(glyph) {
            if !looked.insert(part) {
                continue;
            }
            names.push(part);
            let there = places.there.get(part).and_then(|i| Some((*i, found.letters.get(*i)?)));
            if let Some((i, letter)) = there.filter(|(_, l)| matters(l))
                && !locked(letter)
                && seen.insert(i)
            {
                out.along.push(i);
            }
        }
    }
    let taken: HashSet<&str> =
        out.letters.iter().chain(&out.along).filter_map(|i| found.letters.get(*i)).filter(|l| l.here && matters(l)).map(|l| &*l.name).collect();
    if !taken.is_empty() {
        out.follow = followers(now, &taken);
    }
    out
}

/// The letters built from one of `names`, at any depth, without those themselves.
fn followers(font: &Font, names: &HashSet<&str>) -> Vec<Arc<str>> {
    let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
    for glyph in font.glyphs.iter() {
        for part in parts(glyph) {
            users.entry(part).or_default().push(&glyph.name);
        }
    }
    let mut seen: HashSet<&str> = names.iter().copied().collect();
    let mut next: Vec<&str> = names.iter().copied().collect();
    while let Some(name) = next.pop() {
        for user in users.get(name).into_iter().flatten() {
            if seen.insert(user) {
                next.push(user);
            }
        }
    }
    font.glyphs.iter().filter(|g| seen.contains(g.name.as_str()) && !names.contains(g.name.as_str())).map(|g| g.name.as_str().into()).collect()
}

/// Takes the letters of `plan` over into `now`: at the drawing `only` of the font, or at all of them. `kin` says that
/// both are the same font at different times, so that everything else a letter holds comes back with it.
pub fn letters(now: &mut Font, then: &Font, found: &Found, plan: &Plan, only: Option<&str>, kin: bool) {
    let names: HashMap<&str, &str> = found.letters.iter().filter_map(|l| Some((l.there.as_deref()?, &*l.name))).collect();
    let all: Vec<(String, String)> = found.masters.clone();
    // Parts first: a letter that is added needs what it is made of.
    for i in plan.along.iter().chain(&plan.letters) {
        let Some(letter) = found.letters.get(*i) else { continue };
        let Some(old) = letter.there.as_deref().and_then(|n| then.glyph(n)).map(Arc::clone) else { continue };
        if letter.here {
            let Ok(mut glyph) = now.glyph_mut(&letter.name) else { continue };
            for (here, there) in all.iter().filter(|(here, _)| only.is_none_or(|o| o == here)) {
                put(&mut glyph, &old, here, there, &names);
            }
            if kin && only.is_none() {
                glyph.info.metrics_keys = old.info.metrics_keys.clone();
                glyph.layers.retain(Layer::is_master_layer);
                let rest = old.layers.iter().filter(|l| !l.is_master_layer());
                let rest: Vec<Layer> = rest.filter_map(|l| Some(Layer { master: here_of(&all, &l.master)?, ..renamed(l, &names) })).collect();
                glyph.layers.extend(rest);
            }
        } else {
            add(now, then, &old, &all, &names);
        }
    }
}

fn here_of(masters: &[(String, String)], there: &str) -> Option<String> {
    masters.iter().find(|(_, b)| b == there).map(|(a, _)| a.clone())
}

/// `layer` with its parts called as the font calls them.
fn renamed(layer: &Layer, names: &HashMap<&str, &str>) -> Layer {
    let mut out = layer.clone();
    for shape in &mut out.shapes {
        if let Shape::Component(c) = shape
            && let Some(name) = names.get(c.glyph.as_str())
        {
            c.glyph = (*name).to_string();
        }
    }
    out
}

/// Puts the drawing `there` of `old` in the place of the drawing `here` of `glyph`.
fn put(glyph: &mut Glyph, old: &Glyph, here: &str, there: &str, names: &HashMap<&str, &str>) {
    let Some(layer) = old.layer(there) else { return };
    let layer = Layer { id: here.to_string(), master: here.to_string(), ..renamed(layer, names) };
    match glyph.layer_mut(here) {
        Some(mine) => *mine = layer,
        None => glyph.layers.push(layer),
    }
}

/// Adds a letter the font lacks, after the letter it followed. A drawing the other font does not have gets the one it
/// starts from, so that the letter is there at every weight.
fn add(now: &mut Font, then: &Font, old: &Glyph, masters: &[(String, String)], names: &HashMap<&str, &str>) {
    if now.glyph(&old.name).is_some() {
        return;
    }
    let mut glyph = Glyph { layers: Vec::new(), ..old.clone() };
    let start = then.default_master().ok().map(|m| m.id.clone());
    for master in now.masters.iter() {
        let there = masters.iter().find(|(here, _)| *here == master.id).map(|(_, there)| there.clone()).or_else(|| start.clone());
        if let Some(there) = there {
            put(&mut glyph, old, &master.id, &there, names);
        }
    }
    let used: HashSet<u32> = now.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect();
    glyph.unicodes.retain(|c| !used.contains(c));
    let before = then.glyphs.position(&old.name).and_then(|i| {
        let earlier = then.glyphs.as_arcs().get(..i)?;
        earlier.iter().rev().find_map(|g| now.glyphs.position(names.get(g.name.as_str()).copied().unwrap_or(&g.name)))
    });
    match before {
        Some(i) => now.glyphs.insert(i + 1, glyph),
        None => now.glyphs.push(glyph),
    }
}

/// The raw spelling of the side `side` in `font`: a UFO writes its groups another way.
fn spelled(font: &Font, side: &str) -> String {
    let ufo = Dir::ALL
        .iter()
        .flat_map(|d| &d.table(font).0)
        .flat_map(|m| &m.firsts)
        .any(|f| f.first.starts_with("public.kern") || f.seconds.first().is_some_and(|(second, _)| second.starts_with("public.kern")));
    if ufo { ufo_side(side).into_owned() } else { side.to_string() }
}

/// The value the pair has at the drawing `master` of `font`. The sides are spelled as in [`Pair`].
pub fn value(font: &Font, pair: &Pair, master: &str) -> Option<f64> {
    let is = |raw: &str, side: &str| raw == side || (side_group(raw).is_some() && glyphs_side(raw) == side);
    let mut firsts = pair.dir.table(font).0.iter().filter(|m| m.master == master).flat_map(|m| &m.firsts);
    let first = firsts.find(|f| is(&f.first, &pair.first))?;
    first.seconds.iter().find(|(second, _)| is(second, &pair.second)).map(|(_, v)| *v)
}

/// The group of a letter a side names: which of its four, by the side's prefix.
pub fn group_of<'g>(glyph: &'g Glyph, side: &str) -> Option<&'g str> {
    let groups = &glyph.kern_groups;
    let slot = match side.get(..7)? {
        "@MMK_L_" => &groups.right,
        "@MMK_R_" => &groups.left,
        "@MMK_T_" => &groups.top,
        "@MMK_B_" => &groups.bottom,
        _ => return None,
    };
    slot.as_deref()
}

/// The letters of `font` a side stands for: those of its group, or itself.
pub fn members(font: &Font, side: &str) -> Vec<Arc<str>> {
    match side_group(side) {
        Some(group) => font.glyphs.iter().filter(|g| group_of(g, side) == Some(group)).map(|g| g.name.as_str().into()).collect(),
        None => font.glyph(side).map(|g| g.name.as_str().into()).into_iter().collect(),
    }
}

/// The letters that get the group of a side back with the pair: the ones that had it, when none has it now.
pub fn regrouped(now: &Font, then: &Font, side: &str) -> Vec<Arc<str>> {
    if side_group(side).is_none() || !members(now, side).is_empty() {
        return Vec::new();
    }
    members(then, side).into_iter().filter(|n| now.glyph(n).is_some_and(|g| !g.info.locked && group_of(g, side).is_none())).collect()
}

/// Gives the pairs the values they have there, at the drawing `only` or wherever they differ.
pub fn pairs(now: &mut Font, then: &Font, pairs: &[&Pair], only: Option<&str>) {
    let mut writes: Vec<(Dir, String, String, String, Option<f64>)> = Vec::new();
    for pair in pairs {
        let (first, second) = (spelled(now, &pair.first), spelled(now, &pair.second));
        for v in pair.values.iter().filter(|v| only.is_none_or(|o| o == v.master)) {
            writes.push((pair.dir, v.master.clone(), first.clone(), second.clone(), v.then));
        }
        for side in [&pair.first, &pair.second] {
            let Some(group) = side_group(side).map(str::to_string) else { continue };
            for name in regrouped(now, then, side) {
                let Ok(mut glyph) = now.glyph_mut(&name) else { continue };
                let groups = &mut glyph.kern_groups;
                let slot = match side.get(..7) {
                    Some("@MMK_L_") => &mut groups.right,
                    Some("@MMK_R_") => &mut groups.left,
                    Some("@MMK_T_") => &mut groups.top,
                    _ => &mut groups.bottom,
                };
                *slot = Some(group.clone());
            }
        }
    }
    let kerning = Arc::make_mut(&mut now.kerning);
    for dir in Dir::ALL {
        let table = match dir {
            Dir::Ltr => &mut kerning.ltr,
            Dir::Rtl => &mut kerning.rtl,
            Dir::Vertical => &mut kerning.vertical,
        };
        let here = writes.iter().filter(|w| w.0 == dir);
        table.apply(here.map(|(_, master, first, second, value)| KernWrite { master, first, second, value: *value }));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_model::{Component, KernGroups};

    use super::super::found::compare;
    use super::*;

    fn font() -> Font {
        let mut font = Font::clone(crate::places::testing::font().font().unwrap());
        let ids: Vec<String> = font.masters.iter().map(|m| m.id.clone()).collect();
        font.add_glyph("nn", vec![], 900.0).unwrap();
        font.glyph_mut("nn").unwrap().layers =
            ids.iter().map(|id| Layer { shapes: vec![Shape::Component(Component::new("n", 40.0, 0.0))], ..Layer::new(id.as_str(), 900.0) }).collect();
        font
    }

    fn found(now: &Font, then: &Font) -> Found {
        compare(now, then, &|_, _| true).unwrap()
    }

    fn at(found: &Found, name: &str) -> usize {
        found.letters.iter().position(|l| &*l.name == name).unwrap()
    }

    #[test]
    fn a_letter_that_is_gone_comes_back_with_its_parts_at_every_weight() {
        let then = font();
        let mut now = then.clone();
        for name in ["nn", "n"] {
            now.glyphs.remove(name);
        }
        let off = found(&now, &then);
        let plan = plan(&now, &then, &off, &Places::of(&off), &[at(&off, "nn")]);
        assert_eq!((plan.along.clone(), plan.follow.len()), (vec![at(&off, "n")], 0));
        letters(&mut now, &then, &off, &plan, None, true);
        now.check().unwrap();
        assert!(found(&now, &then).is_empty());
        let names = |f: &Font| -> Vec<String> { f.glyphs.iter().map(|g| g.name.clone()).collect() };
        assert_eq!(names(&now), names(&then), "where they stood");
    }

    #[test]
    fn a_letter_goes_back_at_one_weight_or_all_and_says_what_follows() {
        let then = font();
        let mut now = then.clone();
        for layer in &mut now.glyph_mut("n").unwrap().layers {
            layer.width += 10.0;
        }
        let light = now.masters[0].id.clone();
        let off = found(&now, &then);
        let plan = plan(&now, &then, &off, &Places::of(&off), &[at(&off, "n")]);
        assert_eq!(plan.follow, [Arc::from("nn")]);
        let mut one = now.clone();
        letters(&mut one, &then, &off, &plan, Some(&light), true);
        assert_eq!(found(&one, &then).letters[0].masters, [now.masters[1].id.clone()], "Bold stays as it is");
        letters(&mut now, &then, &off, &plan, None, true);
        assert!(found(&now, &then).is_empty());
    }

    #[test]
    fn a_pair_goes_back_in_the_spelling_of_the_font_and_brings_its_group() {
        let mut then = font();
        let light = then.masters[0].id.clone();
        let mut now = then.clone();
        then.glyph_mut("n").unwrap().kern_groups = KernGroups { right: Some("n".into()), ..KernGroups::default() };
        Arc::make_mut(&mut then.kerning).ltr.set(&light, "@MMK_L_n", "o", -20.0);
        Arc::make_mut(&mut now.kerning).ltr.set(&light, "public.kern1.o", "o", 5.0);
        Arc::make_mut(&mut then.kerning).ltr.set(&light, "@MMK_L_o", "o", 5.0);
        let off = found(&now, &then);
        assert_eq!(off.pairs.len(), 1);
        pairs(&mut now, &then, &[&off.pairs[0]], None);
        assert_eq!(now.kerning.ltr.get(&light, "public.kern1.n", "o"), Some(-20.0));
        assert_eq!(now.glyph("n").unwrap().kern_groups.right.as_deref(), Some("n"));
        assert_eq!(value(&now, &off.pairs[0], &light), Some(-20.0));
    }
}
