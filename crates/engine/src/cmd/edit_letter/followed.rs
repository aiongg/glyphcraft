//! What steps changed in glyphs that only followed them, such as the letters that took a form of a mark when it was first drawn.
//!
//! Undo and Redo of a step put its own glyphs back. In one that followed they write single values: which glyph a component stands
//! for and where it is, the width of a layer, and the mark of a layer that was spaced, with the date of the change. Each comes from
//! the steps that stand ([`After::value`]), so the same steps give the same letter in whatever order Undo and Redo came to them,
//! and nothing that was drawn is ever lost. Alignment then places what it holds ([`Session::push_take_back`]); a letter it leaves
//! alone, such as one whose accent has no anchor to stand on, has just these values.

use glyphcraft_model::fc_keys::SPACED;
use glyphcraft_model::plist::Value;
use glyphcraft_model::{Component, Layer, ShapeId, Transform};

use super::*;

/// What a component stands for, by the name that glyph has in the end, and where it is.
#[derive(Clone, PartialEq)]
struct Part {
    /// `None` for a removed glyph whose name another one has.
    glyph: Option<String>,
    place: Transform,
}

#[derive(Clone)]
struct OfLayer {
    width: f64,
    spaced: Option<Value>,
    parts: HashMap<ShapeId, Part>,
}

/// The values of one glyph that follow steps, for its layers with components.
#[derive(Clone)]
struct Followed {
    layers: HashMap<String, OfLayer>,
    date: Option<String>,
}

fn components(layer: &Layer) -> impl Iterator<Item = &Component> {
    layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c) } else { None })
}

impl Followed {
    fn of(glyph: &Glyph, names: &Names) -> Self {
        let of_layer = |layer: &Layer| {
            let parts = components(layer).filter(|c| !c.id.is_none());
            let parts = parts.map(|c| (c.id, Part { glyph: names.now(&c.glyph).map(str::to_string), place: c.transform }));
            OfLayer { width: layer.width, spaced: layer.info.user_data.get(SPACED).cloned(), parts: parts.collect() }
        };
        let layers = glyph.layers.iter().filter(|layer| components(layer).next().is_some());
        Self { layers: layers.map(|layer| (layer.id.clone(), of_layer(layer))).collect(), date: glyph.info.last_change.clone() }
    }

    /// Goes on by a step that changed the glyph itself from `was` to `is`: what it set stays as it set it.
    fn set(&mut self, was: &Self, is: Self) {
        let had = std::mem::replace(self, is);
        for (id, now) in &mut self.layers {
            let (Some(was), Some(had)) = (was.layers.get(id), had.layers.get(id)) else { continue };
            if now.width == was.width {
                now.width = had.width;
            }
            if now.spaced == was.spaced {
                now.spaced.clone_from(&had.spaced);
            }
            for (id, part) in &mut now.parts {
                let (Some(was), Some(had)) = (was.parts.get(id), had.parts.get(id)) else { continue };
                if part.glyph == was.glyph {
                    part.glyph.clone_from(&had.glyph);
                }
                if part.place == was.place {
                    part.place = had.place;
                }
            }
        }
    }

    /// Goes on by a step that the glyph only followed: a value goes along where it is as it was before the step.
    fn follow(&mut self, was: &Self, is: &Self) {
        if self.date == was.date {
            self.date.clone_from(&is.date);
        }
        for (id, now) in &mut self.layers {
            let (Some(was), Some(is)) = (was.layers.get(id), is.layers.get(id)) else { continue };
            if now.width == was.width {
                now.width = is.width;
            }
            if now.spaced == was.spaced {
                now.spaced.clone_from(&is.spaced);
            }
            for (id, part) in &mut now.parts {
                let (Some(was), Some(is)) = (was.parts.get(id), is.parts.get(id)) else { continue };
                // The place is that of one mark and not of another.
                if part.glyph != was.glyph {
                    continue;
                }
                part.glyph.clone_from(&is.glyph);
                if part.place == was.place {
                    part.place = is.place;
                }
            }
        }
    }

    /// `glyph` with these values; `None` when it has them. A layer with a component that they say nothing of stays as it is.
    fn on(&self, glyph: &Glyph) -> Option<Glyph> {
        let mut out = glyph.clone();
        let mut all = true;
        for layer in out.layers.iter_mut().filter(|layer| components(layer).next().is_some()) {
            let now = self.layers.get(&layer.id);
            let told = now.filter(|now| components(layer).all(|c| now.parts.get(&c.id).is_some_and(|part| part.glyph.is_some())));
            let Some(now) = told else {
                all = false;
                continue;
            };
            for shape in &mut layer.shapes {
                let Shape::Component(c) = shape else { continue };
                let Some(Part { glyph: Some(stands_for), place }) = now.parts.get(&c.id) else { continue };
                c.glyph.clone_from(stands_for);
                c.transform = *place;
            }
            if layer.width != now.width {
                let before = std::mem::replace(&mut layer.width, now.width);
                glyphcraft_model::guide_follow::follow_width(layer, before);
            }
            if layer.info.user_data.get(SPACED) != now.spaced.as_ref() {
                let data = &mut layer.info.user_data.0;
                match &now.spaced {
                    Some(mark) => data.insert(SPACED, mark.clone()),
                    None => data.retain(|key, _| key != SPACED),
                }
            }
        }
        if !all && out == *glyph {
            return None;
        }
        if out.info.last_change != self.date {
            out.info.last_change.clone_from(&self.date);
        }
        (out != *glyph).then_some(out)
    }
}

/// A new entry of the history that takes a step back or does it again, and what there is after it.
pub(super) struct After<'a> {
    pub(super) reading: &'a Reading<'a>,
    /// The renames of the new entry.
    pub(super) renames: &'a [Renamed],
    /// The steps that come or go with it.
    pub(super) moved: HashSet<u64>,
}

/// A glyph on its way through the history.
struct Way {
    /// Where anything was renamed.
    names: Option<Trail>,
    /// `None` before the first event that changed it, and while it is removed.
    values: Option<Followed>,
    begun: bool,
}

/// The names of a glyph: each with the last event before which it had it, the one it has in the end first, at the number of events.
struct Trail(Vec<(usize, String)>);

impl Trail {
    /// The name before the event `at`.
    fn before(&self, at: usize) -> Option<&str> {
        let later = self.0.partition_point(|(last, _)| *last >= at);
        self.0.get(later.checked_sub(1)?).map(|(_, name)| name.as_str())
    }
}

impl After<'_> {
    /// `restored`, the font with `step` taken back or done again in `glyphs`, or in all it changed when there are none, with what
    /// followed in other glyphs as the steps give it that stand then. Only the glyphs are looked at that the moved steps changed.
    ///
    /// A glyph that would need one that is gone stays as it is, and one in which a step was taken back that the history has dropped.
    pub(super) fn settled(&self, mut restored: Font, (step, redo): (u64, bool), glyphs: &[String]) -> Result<Font> {
        let wanted = self.wanted(&restored, glyphs);
        if wanted.is_empty() {
            return Ok(restored);
        }
        let mut now = self.reading.ledger();
        let end = self.reading.events.len();
        if glyphs.is_empty() {
            now.take(step, None, redo, end);
        }
        glyphs.iter().for_each(|glyph| now.take(step, Some(glyph), redo, end));
        let mut kept: Vec<Arc<Glyph>> = Vec::new();
        for (name, values) in self.values(&now, wanted) {
            let Some(had) = restored.glyphs.get(&name).cloned() else { continue };
            if let Some(glyph) = values.on(&had) {
                *restored.glyph_mut(&name)? = glyph;
                kept.push(had);
            }
        }
        for had in kept {
            if broken_components(&restored, &had.name) {
                *restored.glyph_mut(&had.name)? = Glyph::clone(&had);
            }
        }
        Ok(restored)
    }

    /// The glyphs with components that the moved steps changed, and those put back, by their names in the end.
    fn wanted(&self, restored: &Font, glyphs: &[String]) -> HashSet<String> {
        let mut out: HashSet<String> = glyphs.iter().cloned().collect();
        for (at, event) in self.reading.events.iter().enumerate() {
            if !event.is_step() || !self.moved.contains(&event.entry.step) {
                continue;
            }
            let names = Names::of(self.reading.renames_to_end(at + 1, self.renames));
            let changed = event.after.0.glyphs.changed_since(&event.before.0.glyphs);
            out.extend(changed.filter_map(|(glyph, _)| names.now(&glyph.name)).map(str::to_string));
        }
        out.retain(|name| restored.glyph(name).is_some_and(|glyph| glyph.layers.iter().any(|layer| components(layer).next().is_some())));
        out
    }

    /// The names of the glyph called `name` in the end.
    fn trail(&self, name: &str) -> Trail {
        let mut called = Called::new(name);
        called.go(self.renames.iter().map(|r| (&r.to, &r.from)));
        let mut names = vec![(self.reading.events.len(), called.now().to_string())];
        for (at, event) in self.reading.events.iter().enumerate().rev().filter(|(_, event)| !event.entry.renames.is_empty()) {
            called.go(event.renames().iter().map(|r| (&r.to, &r.from)));
            if names.last().is_none_or(|(_, name)| name != called.now()) {
                names.push((at, called.now().to_string()));
            }
        }
        Trail(names)
    }

    /// The values of the `wanted` glyphs after the steps that stand in `now`, in their order. Before the first step they are those
    /// the glyph had then; a step that changed the glyph itself sets what it changed; one that the glyph followed changes what is as
    /// it was before that step.
    fn values(&self, now: &Ledger, wanted: HashSet<String>) -> Vec<(String, Followed)> {
        let events = &self.reading.events;
        let renamed = !self.renames.is_empty() || events.iter().any(|event| !event.entry.renames.is_empty());
        let way = |name: String| {
            let names = renamed.then(|| self.trail(&name));
            (name, Way { names, values: None, begun: false })
        };
        let mut ways: Vec<(String, Way)> = wanted.into_iter().map(way).collect();
        let mut names = Names::of(self.reading.renames_to_end(0, self.renames));
        for (at, event) in events.iter().enumerate() {
            let later = (!event.entry.renames.is_empty()).then(|| Names::of(self.reading.renames_to_end(at + 1, self.renames)));
            let (before, after) = (&names, later.as_ref().unwrap_or(&names));
            let dropped = event.takes().is_some_and(|step| !now.steps.contains_key(&step));
            let standing = (event.is_step() && now.stands(event.entry.step)).then(|| now.standing_in(event.entry));
            let entire = standing.as_ref().is_some_and(|standing| standing.values().all(|stands| *stands));
            ways.retain_mut(|(name, way)| {
                let called = |at: usize| way.names.as_ref().map_or(Some(name.as_str()), |names| names.before(at));
                let (Some(then), Some(next)) = (called(at), called(at + 1)) else { return false };
                let (was, is) = (event.before.0.glyphs.get(then), event.after.0.glyphs.get(next));
                if was.zip(is).map_or(was.is_none() && is.is_none(), |(was, is)| Arc::ptr_eq(was, is)) {
                    return true;
                }
                if dropped {
                    return false;
                }
                if !std::mem::replace(&mut way.begun, true) {
                    way.values = was.map(|was| Followed::of(was, before));
                }
                let Some(standing) = &standing else { return true };
                let own = standing.get(next).or_else(|| standing.get(then)).copied();
                if !own.unwrap_or_else(|| entire || follows(standing, event.after.0, next)) {
                    return true;
                }
                let is = is.map(|is| Followed::of(is, after));
                match (&mut way.values, was, is) {
                    (Some(values), Some(was), Some(is)) => {
                        let was = Followed::of(was, before);
                        if own.is_some() { values.set(&was, is) } else { values.follow(&was, &is) }
                    }
                    (values, _, is) => *values = is,
                }
                true
            });
            names = later.unwrap_or(names);
        }
        ways.into_iter().filter_map(|(name, way)| Some((name, way.values?))).collect()
    }
}

/// Whether `glyph`, which only followed a step that stands in some of its glyphs, goes along with them: with those it is made of in
/// `font`, the font after the step, and where it has none of them with any.
fn follows(standing: &HashMap<&str, bool>, font: &Font, glyph: &str) -> bool {
    let parts = with_parts(font, &[glyph.to_string()]);
    parts.iter().filter_map(|part| standing.get(part.as_str())).all(|stands| *stands)
}
