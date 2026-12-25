//! `component.replaceInGlyphs`: one part exchanged for another in every glyph that uses it, as a component or as a
//! corner, cap, segment component or brush.
//!
//! Row: `spec/inventory/09-reusing-shapes.toml` (`component.replaceInGlyphs`).
//!
//! Only the name of the part changes, so whatever was set on one use stays: place, transform, alignment, attachment
//! anchor, lock. A glyph is taken whole or left whole: one layer that cannot take the new part leaves every layer of
//! the glyph as it was. Backup layers change with the others and refuse nothing: nobody draws from them.

use glyphcraft_components::ComponentIndex;
use glyphcraft_components::align;
use glyphcraft_components::propagate::base_layer;
use glyphcraft_model::attach::{fit_layer, used_glyph};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{Anchor, Component, Font, Glyph, Layer, Shape};
use serde_json::{Value, json};

use super::attach_segment::{BRUSH, SEGMENT};
use super::corner::set_entry;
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
        "{from: name, to: name, glyphs?: [names] (default every glyph that uses `from`)} points every component of `from`, and every corner, cap, segment component and brush that draws with it, at `to`, on every layer of each glyph, in one undo step. Place, transform, alignment, attachment anchor and lock stay: a part placed by hand keeps its place, an aligned one is placed again. A glyph is left as it is on every layer, and listed with the reason, when it is locked, does not use `from`, would contain itself, `to` is not a glyph of the part's kind or draws nothing for a master, an anchor the part stood by is missing on `to`, or `to` cannot be fitted where `from` was → {from, to, glyphs: [names], skipped: [{glyph, reason}]}",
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
        Some(names) => names.iter().filter_map(|name| font.glyph(name).map(|g| &**g)).collect(),
        None => font.glyphs.iter().map(|g| &**g).filter(|g| uses(g, from)).collect(),
    };
    if users.is_empty() {
        return Err(p.bad(format!("no glyph uses `{from}`")));
    }
    let data = s.glyph_data()?;
    let swap = Swap { p: &p, font: &font, data: &data, index: ComponentIndex::new(&font), from, to };
    let (mut changed, mut skipped) = (Vec::new(), Vec::new());
    for glyph in users {
        match swap.glyph(glyph) {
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

fn uses(glyph: &Glyph, part: &str) -> bool {
    glyph.layers.iter().any(|layer| {
        layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(c) if c.glyph == part))
            || layer.info.hints.iter().any(|hint| used_glyph(hint).is_some_and(|(_, name)| name == part))
    })
}

struct Swap<'a> {
    p: &'a Params<'a>,
    font: &'a Font,
    data: &'a GlyphData,
    index: ComponentIndex,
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
            let swapped = self.layer(&mut new);
            if swapped.components.is_empty() && swapped.hints.is_empty() {
                continue;
            }
            if !swapped.components.is_empty() && (glyph.name == self.to || self.index.users(&glyph.name).iter().any(|u| u == self.to)) {
                return Err(format!("a component of `{}` in `{}` would make the glyph contain itself", self.to, glyph.name));
            }
            for &(_, kind) in &swapped.hints {
                self.check_kind(kind, &glyph.name)?;
            }
            if !layer.is_backup_layer() {
                self.check_components(glyph, layer, &new, &swapped)?;
                self.check_hints(layer, &new, &swapped)?;
            }
            *layer = new;
        }
        Ok(out)
    }

    /// Points what `layer` draws with the old part at the new one.
    fn layer(&self, layer: &mut Layer) -> Swapped {
        let mut out = Swapped::default();
        for (i, shape) in layer.shapes.iter_mut().enumerate() {
            if let Shape::Component(c) = shape
                && c.glyph == self.from
            {
                c.glyph = self.to.to_string();
                out.components.push(i);
            }
        }
        // A layer without hints is not touched: its data stays shared.
        let count = layer.info.hints.len();
        for i in 0..count {
            let Some(kind) = layer.info.hints.get(i).and_then(used_glyph).filter(|(_, name)| *name == self.from).map(|(kind, _)| kind) else {
                continue;
            };
            if let Some(Plist::Dict(d)) = layer.info.hints.get_mut(i).map(|hint| &mut hint.value) {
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

    /// Refuses `new` when the new part draws nothing where the old one drew, cannot attach by the anchor chosen for the
    /// old one, or an aligned component would no longer stand on the anchor it stood on.
    fn check_components(&self, glyph: &Glyph, old: &Layer, new: &Layer, swapped: &Swapped) -> std::result::Result<(), String> {
        let at = self.layer_name(old);
        for &i in &swapped.components {
            let (Some(Shape::Component(was)), Some(Shape::Component(now))) = (old.shapes.get(i), new.shapes.get(i)) else { continue };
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
        if swapped.components.is_empty() {
            return Ok(());
        }
        // A layer that cannot be laid out as it is has nothing to lose.
        let Ok(before) = align::held_by(self.font, glyph, old) else { return Ok(()) };
        let after = align::held_by(self.font, glyph, new).map_err(|e| e.to_string())?;
        match before.iter().find(|held| !after.contains(held)) {
            None => Ok(()),
            Some((i, anchor)) if swapped.components.contains(i) => {
                Err(format!("`{}` has no anchor to stand on `{anchor}` with, as `{}` does ({at})", self.to, self.from))
            }
            Some((i, anchor)) => {
                let other = match new.shapes.get(*i) {
                    Some(Shape::Component(c)) => c.glyph.as_str(),
                    _ => "a component",
                };
                Err(format!("`{}` has no anchor `{anchor}` for `{other}` to stand on ({at})", self.to))
            }
        }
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
        let at = self.layer_name(old);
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

    /// What messages call the layer: its master.
    fn layer_name(&self, layer: &Layer) -> String {
        let master = self.font.masters.iter().find(|m| m.id == layer.master).map_or(layer.master.as_str(), |m| self.font.master_label(m));
        if layer.is_master_layer() { master.to_string() } else { format!("a layer of {master}") }
    }
}

/// The message of a refusal, without the command in front.
fn reason(e: EngineError) -> String {
    match e {
        EngineError::BadParams { message, .. } => message,
        other => other.to_string(),
    }
}
