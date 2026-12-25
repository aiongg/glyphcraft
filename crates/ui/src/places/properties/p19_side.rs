//! A sidebearing (card P19, [`Thing::Side`]): its number, what it is linked to, the glyphs that move with it, those that look
//! the same there, and the line that measures at a height.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_model::Font;
use glyphcraft_spacing::glyph_metric;
use serde_json::json;

use super::{Of, Thing};
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::edit::space::alike::alike;
use crate::places::edit::space::links::{self, Edge, Links};
use crate::places::edit::space::sides::{self, Base, Kind, Taken};
use crate::places::edit::space::{asked, letter_of, reads_link, side_of};
use crate::places::glyphs::GlyphsWords;
use crate::places::glyphs::fields::notes_of;
use crate::places::kit::panel::{self, Choice, HeadIcon, IconButton, List, Number, Section, Strip, StripPick, Turn, follow, one, pair, switch, what};
use crate::places::kit::{Icon, number};
use crate::places::shared::line::Side;
use crate::places::shared::store::{View, WeightKey};
use crate::places::shared::turned;
use crate::places::shared::weights::Weight;

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of the form of a sidebearing.
    pub struct SideWords {
        left: "glyphcraftSide.left" = "Left sidebearing";
        right: "glyphcraftSide.right" = "Right sidebearing";
        link: "glyphcraftSide.link" = "Linked sidebearing";
        no_link: "glyphcraftSide.noLink" = "No Link";
        /// The button at a side that no longer has the value its link gives.
        set_to: template "glyphcraftSide.setTo" = "Set to {value}";
        linked: "glyphcraftSide.linked" = "Linked glyphs";
        in_grid: "glyphcraftSide.inGrid" = "Show in Grid";
        same_left: "glyphcraftSide.sameLeft" = "Same left side";
        same_right: "glyphcraftSide.sameRight" = "Same right side";
        link_all: "glyphcraftSide.linkAll" = "Link All";
        measure: "glyphcraftSide.measure" = "Measure";
        at_height: "glyphcraftSide.atHeight" = "Measure at height";
        height: "glyphcraftSide.height" = "Height";
        /// The undo steps.
        change: "glyphcraftSide.change" = "Change Sidebearing";
        link_step: "glyphcraftSide.linkStep" = "Link Sidebearing";
        unlink_step: "glyphcraftSide.unlinkStep" = "Unlink Sidebearing";
        /// Said when a change at a place between drawings goes to those.
        changed_in: template "glyphcraftSide.changedIn" = "Changed in {weights}";
        /// What the window says when a value is not taken, or taken as a number.
        unknown: "glyphcraftSide.unknown" = "Glyph not found";
        loops: "glyphcraftSide.loops" = "Glyphs already linked";
        locked: "glyphcraftSide.locked" = "Sidebearing locked";
        kept: template "glyphcraftSide.kept" = "Not linked, set to {value}";
        lacks: template "glyphcraftSide.lacks" = "{letter}: no layer in this master";
    }
}

/// What is read of the whole font.
struct Read {
    font: Arc<Font>,
    master: Option<String>,
    links: Rc<Links>,
    mono: bool,
}

/// The glyphs of the strips, and the side, the state of the font and the weight they are for.
struct Near {
    of: (Arc<str>, Side, u64, WeightKey),
    linked: Rc<Vec<Arc<str>>>,
    same: Rc<Vec<Arc<str>>>,
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    read: Option<Read>,
    near: Option<Near>,
    /// What a drag of the number began with.
    from: Option<(Base, f64)>,
    /// All linked glyphs show.
    all: bool,
}

/// The side as it is now.
struct Here<'a> {
    name: &'a Arc<str>,
    side: Side,
    view: View,
    weight: Weight,
    base: Base,
    mono: bool,
    kind: Kind,
    now: f64,
}

/// What was done with the two fields.
#[derive(Default)]
struct Done {
    turn: Option<Turn<f64>>,
    text: Option<String>,
    agree: bool,
    link: Option<usize>,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Thing::Side { glyph, side } = of.thing else { return };
        let words = Env::of(ui).words::<SideWords>();
        let Some(here) = self.here(glyph, *side, of.canvas.as_deref(), cx) else { return };
        let (title, icon) = if *side == Side::Left { (words.left.as_str(), Icon::SideLeft) } else { (words.right.as_str(), Icon::SideRight) };
        what(ui, panel::Kind::Icon(icon), title, &cx.view.doc.show(glyph), vec![]);
        self.room(ui, &here, (title, icon), cx, &words);

        self.look_near(&here, cx);
        let Some((linked, same)) = self.near.as_ref().map(|near| (Rc::clone(&near.linked), Rc::clone(&near.same))) else { return };
        let mut picked = None;
        let grid = HeadIcon::new("grid", Icon::Grid, words.in_grid.as_str()).off(linked.is_empty());
        let section = Section::new("side.linked", words.linked.as_str()).count(linked.len()).empty(linked.is_empty()).icon(grid);
        let pressed = section.show(ui, cx, |ui, cx| {
            let strip = Strip::new("side linked", &linked);
            let strip = if self.all { strip.wrap() } else { strip };
            picked = strip.show(ui, &here.view, cx.ink);
        });
        if pressed.is_some() {
            let names: Vec<&str> = linked.iter().map(|name| &**name).collect();
            cx.go("glyphs", json!({ "show": { "title": SideWords::english().linked.as_str(), "names": names } }));
        }
        let title = if *side == Side::Left { words.same_left.as_str() } else { words.same_right.as_str() };
        let all = HeadIcon::new("link", Icon::Chain, words.link_all.as_str()).off(same.is_empty() || here.kind != Kind::Free);
        let pressed = Section::new("side.same", title).empty(same.is_empty()).icon(all).show(ui, cx, |ui, cx| {
            picked = Strip::new("side same", &same).wrap().show(ui, &here.view, cx.ink).or(picked.take());
        });
        if pressed.is_some() {
            let root = here.base.links.root(glyph, *side);
            let (sides, some) = sides::joining(&here.view, &here.base.links, here.mono, &root, &same, *side);
            if sides.is_empty() {
                cx.say(if some { words.loops.as_str() } else { words.locked.as_str() });
            } else {
                cx.edit(links::follow(&here.base.font, &here.base.links, &sides, &root, SideWords::english().link_step.as_str()));
            }
        }
        let Some(canvas) = of.canvas.as_deref_mut() else { return };
        match picked {
            Some(StripPick::Glyph(name)) => {
                if !canvas.go(&name, cx) {
                    canvas.pick(&name, cx);
                }
            }
            Some(StripPick::More) => self.all = true,
            None => {}
        }
        Section::new("side.measure", words.measure.as_str()).show(ui, cx, |ui, cx| {
            if let Some(on) = switch(ui, words.at_height.as_str(), Some(canvas.height.on), false) {
                canvas.height.on = on;
            }
            if canvas.height.on {
                let now = canvas.height.of(&here.view);
                let rect = one(ui);
                let turn = Number::new(words.height.as_str(), Some(now)).icon(Icon::UpDown).show(ui, rect);
                if let Some(to) = turn.and_then(|turn| turned::value(ui, cx.slot.with("side height"), now, turn)) {
                    canvas.height.set(to, &here.view);
                }
            }
        });
    }

    /// Reads the side in the weight of its line. While a change is open the links stay those it began with.
    fn here<'a>(&mut self, name: &'a Arc<str>, side: Side, canvas: Option<&Canvas>, cx: &PlaceCx<'_>) -> Option<Here<'a>> {
        let held = canvas.and_then(Canvas::held).filter(|(_, letter)| letter.name == *name);
        let view = held.map_or_else(|| cx.view.clone(), |(line, _)| line.view.clone());
        let drawn = held.filter(|_| !view.switches(name)).map_or_else(|| view.own(name), |(_, letter)| Rc::clone(&letter.drawn));
        let stands = held.is_none_or(|(_, letter)| letter.stands());
        let font = Arc::clone(&view.doc.font);
        let master = view.weight().and_then(Weight::nearest).map(str::to_string);
        let kept = self.read.take().filter(|read| cx.changing() || (Arc::ptr_eq(&read.font, &font) && read.master == master));
        let read = kept.unwrap_or_else(|| {
            let links = Rc::new(Links::read_at(&font, view.doc.data.as_deref(), master.as_deref()));
            Read { links, mono: sides::monospaced(&font), font: Arc::clone(&font), master }
        });
        let (links, mono) = (Rc::clone(&read.links), read.mono);
        self.read = Some(read);
        let weight = view.weight()?.clone();
        let kind = sides::kind(&font, view.doc.data.as_deref(), &weight, name, stands, mono);
        let base = Base { font, data: view.doc.data.clone(), links };
        Some(Here { name, side, weight, mono, kind, now: side_of(&drawn, side), base, view })
    }

    /// The number and the link.
    fn room(&mut self, ui: &mut Ui, here: &Here<'_>, (title, icon): (&str, Icon), cx: &mut PlaceCx<'_>, words: &SideWords) {
        let Here { side, base, kind, .. } = here;
        let name = here.name;
        let doc = Rc::clone(&cx.view.doc);
        let link = base.links.of(name, *side);
        // Where every glyph has one width, a link would change it.
        let off = || asked(&base.font, base.data.as_deref(), &here.weight, name, *side).filter(|_| !here.mono);
        let off = link.filter(|_| !cx.changing()).and_then(|_| off());
        // The first row is that of no link, then what it is linked to, then the glyphs that look the same there.
        let mut others: Vec<Edge> = link.map(|link| link.to.clone()).into_iter().collect();
        let mut choices = vec![Choice::new(0, words.no_link.as_str())];
        choices.extend(link.map(|link| Choice::new(1, reads_link(&doc, link, *side).trim_start_matches(['=', ' ']))));
        if *kind == Kind::Free {
            self.look_near(here, cx);
            for near in self.near.iter().flat_map(|near| near.same.iter()) {
                let to: Edge = (Arc::clone(near), *side);
                if !others.contains(&to) && !base.links.loops(name, Some(*side), &to) {
                    choices.push(Choice::new(others.len() + 1, doc.show(near)));
                    others.push(to);
                }
            }
        }
        let mut now = usize::from(link.is_some());
        if matches!(kind, Kind::Aligned(_)) {
            let part = links::base(&base.font, base.data.as_deref(), &here.weight, name, *side).unwrap_or_default();
            choices = vec![Choice::new(0, doc.show(&part))];
            now = 0;
        }
        let linked = link.is_some() || matches!(kind, Kind::Aligned(_));
        let [left, _, right] = notes_of(std::slice::from_ref(name), &here.view, &Env::of(ui).words::<GlyphsWords>());
        let note = if *side == Side::Left { left } else { right };

        let done = Section::bare(ui, "side.room", |ui| {
            let mut done = Done::default();
            let rect = match off {
                Some(to) => {
                    let ([first, second], slot) = pair(ui);
                    let name = words.set_to.fill(&[("value", &number(to.round()))]);
                    done.agree = IconButton::new(Icon::Refresh, &name).show(ui, slot).clicked();
                    first.union(second)
                }
                None => one(ui),
            };
            (done.turn, done.text) =
                Number::new(title, Some(here.now)).key("\u{2190} \u{2192}").icon(icon).note(&note).off(!kind.takes(*side)).show_text(ui, rect);
            let rect = one(ui);
            let sign = if linked { Icon::Chain } else { Icon::Unchain };
            done.link = List::new(words.link.as_str(), Some(&now), &choices).key("=").icon(sign).off(*kind != Kind::Free).show(ui, rect);
            done
        });

        if let Some(turn) = done.turn {
            self.move_to(turn, here, cx, words);
        } else if let Some(text) = done.text {
            enter(&text, here, cx, words);
        } else if done.agree {
            cx.edit(links::agree(&base.font, &base.links, &here.weight, name, *side, SideWords::english().change.as_str()));
        } else if let Some(to) = done.link {
            let me: Edge = (Arc::clone(name), *side);
            let command = match to.checked_sub(1).and_then(|at| others.get(at)) {
                Some(to) => links::follow(&base.font, &base.links, &[(me, 0.0)], to, SideWords::english().link_step.as_str()),
                None => {
                    let has = |name: &str, master: &str, side: Side| {
                        let glyph = base.font.glyph(name)?;
                        glyph_metric(&base.font, glyph, links::layer(glyph, master)?, links::field(side)).ok().flatten()
                    };
                    links::release(&base.font, &base.links, &here.weight, &[me], has, SideWords::english().unlink_step.as_str())
                }
            };
            cx.edit(command);
        }
    }

    /// Takes the side to a value. Every value of a drag is counted from where it began.
    fn move_to(&mut self, turn: Turn<f64>, here: &Here<'_>, cx: &mut PlaceCx<'_>, words: &SideWords) {
        if !matches!(turn, Turn::To(_) | Turn::Done(_)) || self.from.is_none() {
            self.from = Some((here.base.clone(), here.now));
        }
        let stop = sides::stopped(&here.base, &here.kind, &here.weight, here.name, &[here.side]);
        if let Some(stop) = stop {
            if matches!(turn, Turn::Begin | Turn::Put(_)) {
                say_stop(&stop, cx, words);
            }
            self.from = None;
            return;
        }
        if matches!(turn, Turn::Begin | Turn::Put(_)) {
            tell_between(here, cx, words);
        }
        let Some((base, from)) = &self.from else { return };
        follow(cx, SideWords::english().change.as_str(), turn, |to| {
            sides::shift(base, &here.kind, &here.weight, here.name, here.side, to - from, SideWords::english().change.as_str())
        });
        if !matches!(turn, Turn::Begin | Turn::To(_)) {
            self.from = None;
        }
    }

    /// Finds the glyphs of the strips, once for each state of the font. While a change is open they stay.
    fn look_near(&mut self, here: &Here<'_>, cx: &PlaceCx<'_>) {
        let of = (Arc::clone(here.name), here.side, here.view.doc.revision, here.view.key());
        let same_side = |near: &Near| near.of.0 == of.0 && near.of.1 == of.1;
        if self.near.as_ref().is_some_and(|near| near.of == of || (cx.changing() && same_side(near))) {
            return;
        }
        if !self.near.as_ref().is_some_and(same_side) {
            self.all = false;
        }
        let (font, links) = (&here.base.font, &here.base.links);
        let mut linked: Vec<Arc<str>> = Vec::new();
        let kin = links.kin(here.name, here.side).into_iter().map(|(name, _)| name);
        for name in kin.chain(links::built_on(font, links, here.name)) {
            if name != *here.name && !linked.contains(&name) {
                linked.push(name);
            }
        }
        let same = if here.kind == Kind::Free { alike(&here.view, links, here.name, here.side) } else { Vec::new() };
        self.near = Some(Near { of, linked: Rc::new(linked), same: Rc::new(same) });
    }
}

/// Says why no change gives the number.
fn say_stop(stop: &sides::Stop, cx: &mut PlaceCx<'_>, words: &SideWords) {
    match stop {
        sides::Stop::Locked => cx.say(words.locked.as_str()),
        sides::Stop::Lacks(name) => cx.say(words.lacks.fill(&[("letter", &cx.view.doc.show(name))])),
    }
}

/// At a place between drawings, says which of them a change goes to.
fn tell_between(here: &Here<'_>, cx: &mut PlaceCx<'_>, words: &SideWords) {
    let names = links::named(&here.base.font, &here.weight, here.name).join(", ");
    if !names.is_empty() {
        cx.say(words.changed_in.fill(&[("weights", &names)]));
    }
}

/// Takes what was typed that is no number: a sum, or a glyph to link to such as `= n + 10`.
fn enter(text: &str, here: &Here<'_>, cx: &mut PlaceCx<'_>, words: &SideWords) {
    let Here { side, weight, base, kind, now, .. } = here;
    let name = here.name;
    let doc = Rc::clone(&cx.view.doc);
    let (delta, kept) = match sides::take(base, weight, name, Some(*side), text, *kind == Kind::Free, |typed| letter_of(&doc, typed)) {
        Taken::Number { value, named } => (value - now, named.then_some(value)),
        Taken::More(more) => (more - links::offset(&base.font, &base.links, weight, name, *side).unwrap_or(*now), None),
        Taken::Link(key) => {
            if links::of_one_weight(&key) {
                tell_between(here, cx, words);
            }
            cx.edit(links::hold(&base.font, &base.links, weight, &[(Arc::clone(name), *side)], &key, SideWords::english().link_step.as_str()));
            return;
        }
        Taken::Loops => return cx.say(words.loops.as_str()),
        Taken::Cannot => return cx.say(words.locked.as_str()),
        Taken::Unknown => return cx.say(words.unknown.as_str()),
    };
    // A number takes the place of a multiple, also one that is the same.
    if delta.abs() > 1e-6 || base.links.of(name, *side).is_some_and(|link| link.scaled) {
        if let Some(stop) = sides::stopped(base, kind, weight, name, &[*side]) {
            return say_stop(&stop, cx, words);
        }
        tell_between(here, cx, words);
        cx.edit(sides::shift(base, kind, weight, name, *side, delta, SideWords::english().change.as_str()));
    }
    if let Some(value) = kept {
        cx.say(words.kept.fill(&[("value", &number(value))]));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use serde_json::json;

    use crate::places::testing::{element, enter, found, go, masters, numbers, press, reveal, sides, started, steps, type_into};
    use crate::testing::TestApp;

    fn at(glyph: &str) -> TestApp {
        let mut t = started();
        go(&mut t, json!({"place": "edit", "tool": "space", "glyph": glyph}));
        t.frames(4);
        t
    }

    /// The h is linked to the n: a number in its field moves both in one step, and No Link lets the h alone go.
    #[test]
    fn a_number_moves_what_is_linked_and_no_link_lets_it_go() {
        let mut t = at("h");
        let before = steps(&t);
        enter(&mut t, "Left sidebearing", "70");
        assert_eq!((sides(&t, "h", 0).0, sides(&t, "n", 0).0, steps(&t)), (70.0, 70.0, before + 1));
        press(&mut t, "Linked sidebearing");
        press(&mut t, "No Link");
        enter(&mut t, "Left sidebearing", "80");
        assert_eq!((sides(&t, "h", 0).0, sides(&t, "n", 0).0), (80.0, 70.0));
        enter(&mut t, "Left sidebearing", "= n + 5");
        assert_eq!(sides(&t, "h", 0).0, 75.0);
    }

    /// Once the n has changed by itself, the button beside the number of the h sets it.
    #[test]
    fn a_side_out_of_step_is_set_beside_its_number() {
        let mut t = at("h");
        assert!(found(&mut t, "Set to").is_none());
        let light = masters(&t.app.session)[0].clone();
        t.ok("engine.execute", json!({"command": "spacing.setLeftSidebearing", "params": {"glyphs": ["n"], "layer": light, "value": 60}}));
        t.frames(3);
        press(&mut t, "Set to 60");
        assert_eq!(sides(&t, "h", 0).0, 60.0);
    }

    #[test]
    fn link_all_links_the_glyphs_with_the_same_side_in_one_step() {
        let mut t = at("o");
        let before = steps(&t);
        press(&mut t, "Link All");
        assert_eq!((sides(&t, "n", 0).0, steps(&t)), (sides(&t, "o", 0).0, before + 1));
        enter(&mut t, "Left sidebearing", "44");
        assert_eq!((sides(&t, "o", 0).0, sides(&t, "n", 0).0), (44.0, 44.0));
    }

    #[test]
    fn the_height_of_the_line_is_that_of_the_tool() {
        let mut t = at("n");
        let switch = json!(element(&mut t, "Measure at height"));
        reveal(&mut t, &switch);
        press(&mut t, "Measure at height");
        // The options bar has one too, over that of Properties.
        let field = numbers(&mut t, "Height").pop().unwrap();
        reveal(&mut t, &json!(field));
        type_into(&mut t, &field, "120");
        assert!(found(&mut t, "At 120, left of n").is_some());
    }
}
