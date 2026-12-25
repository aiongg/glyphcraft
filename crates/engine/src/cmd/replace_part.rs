//! `component.replaceInGlyphs`: one part exchanged for another in every glyph that uses it, as a component or as a
//! corner, cap, segment component or brush.
//!
//! Row: `spec/inventory/09-reusing-shapes.toml` (`component.replaceInGlyphs`).
//!
//! Only the name of the part changes, so whatever was set on one use stays: place, transform, alignment, attachment
//! anchor, lock. A glyph is taken whole or left whole: one layer that cannot take the new part leaves every layer of
//! the glyph as it was. So is a glyph with which another one is built that would lose the anchor one of its parts stands on
//! ([`super::holds`]). Backup layers and backgrounds change with the others and are not checked, since nobody draws from
//! them, except that no glyph gets itself as a component, directly or through others, or as a corner, cap,
//! segment component or brush of its own.

use std::collections::HashSet;

use glyphcraft_components::ComponentIndex;
use glyphcraft_components::propagate::base_layer;
use glyphcraft_model::attach::{fit_layer, used_glyph};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{Anchor, Component, Font, Glyph, Hint, Layer, Shape};
use serde_json::{Value, json};

use super::attach_segment::{BRUSH, SEGMENT};
use super::corner::set_entry;
use super::holds::{Change, layer_name, lost_hold};
use super::{CommandSpec, cmd, has_doc};
use crate::params::Params;
use crate::{EngineError, Result, Session};

const ID: &str = "component.replaceInGlyphs";

/// The anchors of a corner, cap, segment component or brush glyph that say where it sits on a path.
const PART_ANCHORS: [&str; 7] = ["origin", "left", "right", "node1", "node2", "start", "end"];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "component.replaceInGlyphs",
        "Replace in Glyphs",
        [],
        None,
        "{from: name, to: name, glyphs?: [names] (default every glyph that uses `from`)} points every component of `from`, and every corner, cap, segment component and brush that draws with it, at `to`, on every layer of each glyph and in the backgrounds, in one undo step. Place, transform, alignment, attachment anchor and lock stay: a part placed by hand keeps its place, an aligned one is placed again. A glyph is left as it is on every layer, and listed with the reason, when it is locked, does not use `from`, would contain itself, `to` is not a glyph of the part's kind or draws nothing for a master, `to` lacks the layer the part is pinned to or an anchor it stood by, a part of the glyph or of one built with it would lose the anchor it stands on, or `to` cannot be fitted where `from` was; backup layers and backgrounds are not checked → {from, to, glyphs: [names], skipped: [{glyph, reason}]}",
        has_doc,
        replace
    )]
}

fn replace(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ID, v)?;
    let font = s.doc()?.font.clone();
    let (from, to) = (p.str("from")?, p.str("to")?);
    if font.glyph(to).is_none() {
        return Err(p.bad(format!("`to`: there is no glyph `{to}`")));
    }
    if from == to {
        return Err(p.bad("`from` and `to` are the same glyph"));
    }
    let users: Vec<&Glyph> = match p.opt_glyphs("glyphs", &font)? {
        Some(names) if names.is_empty() => return Err(p.bad("`glyphs` is empty")),
        Some(names) => names.iter().filter_map(|name| font.glyph(name).map(|g| &**g)).collect(),
        None => font.glyphs.iter().map(|g| &**g).filter(|g| uses(g, from)).collect(),
    };
    if users.is_empty() {
        return Err(p.bad(format!("no glyph uses `{from}`")));
    }
    let data = s.glyph_data()?;
    let swap = Swap { p: &p, font: &font, data: &data, index: ComponentIndex::new(&font), within: within(&font, to), from, to };
    let mut next = Font::clone(&font);
    let (mut changed, mut skipped) = (Vec::new(), Vec::new());
    for glyph in users {
        crate::work::check()?;
        match swap.glyph(glyph).and_then(|new| swap.put(&mut next, &new).map(|()| new)) {
            Ok(new) => changed.push(new),
            Err(reason) => skipped.push(json!({"glyph": glyph.name, "reason": reason})),
        }
    }
    let names: Vec<String> = changed.iter().map(|g| g.name.clone()).collect();
    s.edit("Replace in Glyphs", |f| {
        for new in changed {
            let mut glyph = f.glyph_mut(&new.name)?;
            *glyph = new;
        }
        Ok(())
    })?;
    Ok(json!({"from": from, "to": to, "glyphs": names, "skipped": skipped}))
}

/// Whether a layer of `glyph`, or its background, draws with `part`.
fn uses(glyph: &Glyph, part: &str) -> bool {
    let draws = |shapes: &[Shape], hints: &[Hint]| {
        shapes.iter().any(|shape| matches!(shape, Shape::Component(c) if c.glyph == part))
            || hints.iter().any(|hint| used_glyph(hint).is_some_and(|(_, name)| name == part))
    };
    glyph
        .layers
        .iter()
        .any(|layer| draws(&layer.shapes, &layer.info.hints) || layer.info.background.as_ref().is_some_and(|b| draws(&b.shapes, &b.hints)))
}

/// `name` and every glyph it is built of, directly or through others: those that cannot have it as a component.
fn within(font: &Font, name: &str) -> HashSet<String> {
    let mut found = HashSet::from([name.to_string()]);
    let mut open = vec![name.to_string()];
    while let Some(name) = open.pop() {
        for shape in font.glyph(&name).into_iter().flat_map(|g| &g.layers).flat_map(|l| &l.shapes) {
            if let Shape::Component(c) = shape
                && found.insert(c.glyph.clone())
            {
                open.push(c.glyph.clone());
            }
        }
    }
    found
}

struct Swap<'a> {
    p: &'a Params<'a>,
    font: &'a Font,
    data: &'a GlyphData,
    index: ComponentIndex,
    /// The glyphs `to` is built of, itself among them.
    within: HashSet<String>,
    from: &'a str,
    to: &'a str,
}

/// What of one layer points at the new part.
#[derive(Default)]
struct Swapped {
    /// Shape indices of the components.
    components: Vec<usize>,
    /// Indices of the corner, cap, segment and brush hints, with their kind.
    hints: Vec<(usize, &'static str)>,
}

impl Swapped {
    fn is_empty(&self) -> bool {
        self.components.is_empty() && self.hints.is_empty()
    }
}

impl Swap<'_> {
    /// `glyph` with the new part in place of the old one on every layer, or why it stays as it is.
    fn glyph(&self, glyph: &Glyph) -> std::result::Result<Glyph, String> {
        crate::check_unlocked(glyph).map_err(reason)?;
        if !uses(glyph, self.from) {
            return Err(format!("`{}` does not use `{}`", glyph.name, self.from));
        }
        let mut out = glyph.clone();
        for layer in out.layers.iter_mut() {
            let mut new = layer.clone();
            // A layer without hints is not touched: its data stays shared.
            let hints: &mut [Hint] = if layer.info.hints.is_empty() { &mut [] } else { &mut new.info.hints };
            let swapped = self.point(&mut new.shapes, hints);
            let mut behind = Swapped::default();
            if layer.info.background.is_some()
                && let Some(b) = new.info.background.as_mut()
            {
                behind = self.point(&mut b.shapes, &mut b.hints);
            }
            if swapped.is_empty() && behind.is_empty() {
                continue;
            }
            let components = !(swapped.components.is_empty() && behind.components.is_empty());
            if glyph.name == self.to || (components && self.within.contains(&glyph.name)) {
                return Err(format!("`{}` in `{}` would make the glyph contain itself", self.to, glyph.name));
            }
            if !layer.is_backup_layer() {
                for &(_, kind) in &swapped.hints {
                    self.check_kind(kind, &glyph.name)?;
                }
                self.check_components(layer, &new, &swapped)?;
                self.check_hints(layer, &new, &swapped)?;
            }
            *layer = new;
        }
        Ok(out)
    }

    /// Points what a layer, or its background, draws with the old part at the new one.
    fn point(&self, shapes: &mut [Shape], hints: &mut [Hint]) -> Swapped {
        let mut out = Swapped::default();
        for (i, shape) in shapes.iter_mut().enumerate() {
            if let Shape::Component(c) = shape
                && c.glyph == self.from
            {
                c.glyph = self.to.to_string();
                out.components.push(i);
            }
        }
        for (i, hint) in hints.iter_mut().enumerate() {
            let Some((kind, _)) = used_glyph(hint).filter(|(_, name)| *name == self.from) else { continue };
            if let Plist::Dict(d) = &mut hint.value {
                set_entry(d, "name", Some(Plist::String(Str::new(self.to))));
                out.hints.push((i, kind));
            }
        }
        out
    }

    fn check_kind(&self, kind: &str, host: &str) -> std::result::Result<(), String> {
        let (p, font, to) = (self.p, self.font, self.to);
        match kind {
            "corner" => super::corner::check_corner_glyph(p, font, to, host),
            "cap" => super::attach_cap::check_cap_glyph(p, font, to, host),
            "segment" => super::attach_segment::check_glyph(p, font, SEGMENT, to, host),
            _ => super::attach_segment::check_glyph(p, font, BRUSH, to, host),
        }
        .map_err(reason)
    }

    /// Refuses `new` when the new part draws nothing where the old one drew, has not the layer the old one was drawn from,
    /// or cannot attach by the anchor chosen for the old one.
    fn check_components(&self, old: &Layer, new: &Layer, swapped: &Swapped) -> std::result::Result<(), String> {
        let at = layer_name(self.font, old);
        let pinned = |c: &Component| self.font.glyph(&c.glyph).and_then(|base| c.pinned_layer(base)).map(|l| l.info.name.clone().unwrap_or_default());
        for &i in &swapped.components {
            let (Some(Shape::Component(was)), Some(Shape::Component(now))) = (old.shapes.get(i), new.shapes.get(i)) else { continue };
            if let (Some(name), None) = (pinned(was), pinned(now)) {
                let of = if name.is_empty() { "a layer".to_string() } else { format!("the layer `{name}`") };
                return Err(format!("it is drawn from {of} of `{}`, which `{}` does not have ({at})", self.from, self.to));
            }
            if self.drawn(old, was) && !self.drawn(new, now) {
                return Err(format!("`{}` has no drawing for {at}", self.to));
            }
            if let Some(name) = now.info.anchor.as_deref()
                && self.anchor_refusal(old, was, name)?.is_none()
                && let Some(why) = self.anchor_refusal(new, now, name)?
            {
                return Err(format!("{why} ({at})"));
            }
        }
        Ok(())
    }

    /// Puts `new` into `next`, which holds the glyphs changed before it, unless a component of it or of a glyph built with
    /// it, directly or through others, would no longer stand on the anchor it stood on.
    fn put(&self, next: &mut Font, new: &Glyph) -> std::result::Result<(), String> {
        let set = |font: &mut Font, glyph: Glyph| -> std::result::Result<Glyph, String> {
            let mut slot = font.glyph_mut(&new.name).map_err(|e| e.to_string())?;
            Ok(std::mem::replace(&mut *slot, glyph))
        };
        let old = set(next, new.clone())?;
        let kept = self.all_held(next, &new.name);
        if kept.is_err() {
            set(next, old)?;
        }
        kept
    }

    fn all_held(&self, next: &Font, name: &str) -> std::result::Result<(), String> {
        let (from, to) = (self.from, self.to);
        if let Some(lost) = lost_hold(&Change::Part { to }, self.font, next, self.data, name)? {
            return Err(if lost.swapped && lost.is_free() {
                format!("`{to}` has no anchor to stand on `{}` with, as `{from}` does ({})", lost.anchor, lost.layer)
            } else {
                format!("with `{to}` for `{from}`, `{}` {}", lost.part, lost.told())
            });
        }
        for user in self.index.users(name) {
            if let Some(lost) = lost_hold(&Change::Part { to }, self.font, next, self.data, &user)? {
                return Err(format!("`{}` in `{user}`, which is built with it, {}", lost.part, lost.told()));
            }
        }
        Ok(())
    }

    fn drawn(&self, layer: &Layer, c: &Component) -> bool {
        self.font.glyph(&c.glyph).is_some_and(|base| base_layer(self.font, base, layer, c).is_some())
    }

    fn anchor_refusal(&self, layer: &Layer, c: &Component, name: &str) -> std::result::Result<Option<String>, String> {
        super::component::anchor_refusal(self.p, self.font, self.data, layer, c, name).map_err(reason)
    }

    /// Refuses `new` when the new part lacks an anchor the old one sat by, or a use that could be fitted no longer can.
    fn check_hints(&self, old: &Layer, new: &Layer, swapped: &Swapped) -> std::result::Result<(), String> {
        if swapped.hints.is_empty() {
            return Ok(());
        }
        let at = layer_name(self.font, old);
        let anchors = |name: &str| self.font.glyph(name).and_then(|g| g.layer(&old.master)).map(|l| l.anchors.as_slice());
        let was = anchors(self.from).unwrap_or_default();
        let Some(now) = anchors(self.to) else { return Err(format!("`{}` has no drawing for {at}", self.to)) };
        let has = |list: &[Anchor], name: &str| list.iter().any(|a| a.name == name);
        if let Some(name) = PART_ANCHORS.iter().find(|name| has(was, name) && !has(now, name)) {
            return Err(format!("`{}` has no anchor `{name}`, which `{}` sits by ({at})", self.to, self.from));
        }
        let failed = |layer: &Layer| fit_layer(self.font, layer).map(|fit| fit.map(|f| f.failed).unwrap_or_default());
        let Ok(before) = failed(old) else { return Ok(()) };
        let after = failed(new).map_err(|e| e.to_string())?;
        match after.iter().find(|f| swapped.hints.iter().any(|(i, _)| *i == f.hint) && !before.iter().any(|b| b.hint == f.hint)) {
            Some(f) => Err(format!("`{}` cannot be fitted where `{}` was: {} ({at})", self.to, self.from, f.message)),
            None => Ok(()),
        }
    }
}

/// The message of a refusal, without the command in front.
fn reason(e: EngineError) -> String {
    match e {
        EngineError::BadParams { message, .. } => message,
        other => other.to_string(),
    }
}
