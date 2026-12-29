//! Glyph menu: adding and removing glyphs, code points, locking.

pub use glyphcraft_engine_base::cmd::glyph::*;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::AnchorCache;
use glyphcraft_components::align::{Before, align_layer_after};
use glyphcraft_components::propagate::{EffectiveAnchor, effective_anchors_of_layers};
use glyphcraft_features::auto::{AutoContext, refresh_after_removal};
use glyphcraft_features::glyph_refs::undefined_glyphs;
use glyphcraft_features::left_out::take_out;
use glyphcraft_hinting::{RemapMode, RemapReport, Renumbered, remap_layer};
use glyphcraft_model::attach::{self, used_glyph};
use glyphcraft_model::corner::{self, CornerHint, CornerTarget};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Anchor, Features, Font, GlyphReference, Hint, Layer, LayerSide, MAX_OUTLINE_ELEMENTS, MetricsKeys, Shape};
use serde_json::{Value, json};

use super::decompose::{CallBudget, outline_strokes};
use super::*;
use crate::params::{Params, TargetKind, kind};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.newGlyph",
            "New Glyph…",
            ["Glyph"],
            Some("Cmd+Alt+Shift+N"),
            "{name?: string, unicodes?: [hex | number], width?: number} add an empty glyph with a layer for every master, at the place the default sort order gives it among the glyphs already there (the others keep their order). name: at most 255 bytes, no control characters; defaults to newGlyph (newGlyph.001, .002… when taken). unicodes: default the code point the glyph data gives the name. width: 0 to 65535, for every master; by default each master's layer takes the Default Layer Width parameter's entry for the glyph's script, else its entry without a script, else 600 (1000 for a CJK glyph, 200 for a `_corner.` glyph) → {name, index, unicodes}",
            has_doc,
            new_glyph
        ),
        cmd!(
            "glyph.removeGlyph",
            "Remove Glyph",
            ["Glyph"],
            Some("Cmd+Delete"),
            "{glyphs: [names], components?: \"remove\" | \"decompose\", metricsKeys?: \"dissolve\" | \"keep\", featureCode?: \"remove\" | \"keep\" (default keep), confirm?: bool (default true)} removes glyphs from the font. A locked glyph stays and is listed in `skipped`. When glyphs that stay use a removed glyph as a component, or as a corner, cap, segment component or brush, `components` must say what happens to those uses: remove deletes them, decompose turns them into outlines first (corners, caps, segment components and brushes are fitted into their paths; one that cannot be fitted refuses the removal) and keeps the anchors those components passed on; a layer whose other components could not stay without moving or changing its anchors is decomposed whole. Hints on the changed layers keep their nodes. When metrics keys of glyphs that stay point at a removed glyph, `metricsKeys` must say whether those keys are dissolved or kept. Without a needed answer the command refuses and names it. featureCode: remove takes the rules that need a removed glyph out of the prefixes, classes and features written by hand, with the lookups and entries left empty and what calls them, and the glyph out of their classes; keep leaves the code, which then does not compile. Kerning pairs that name a removed glyph stay; its entries in the ignore list of the audit go with it. confirm: false changes nothing and reports what the answers would cover → {removed: [names], skipped: [{glyph, reason}], rulesRemoved?: [{place, rule}] (with featureCode remove), usedAsComponent: [{glyph, layer, component}], usedAsAttachment: [{glyph, layer, kind: \"corner\" | \"cap\" | \"segment\" | \"brush\", name}], metricsKeys: [{glyph, layer?, key, value}], usedInCode?: [{name, place}] (with confirm: false: where prefixes, classes and features written by hand name a removed glyph), needs: [\"components\" | \"metricsKeys\"]}",
            has_doc,
            remove_glyph
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "glyph.setUnicodes",
            "Set Unicode Values",
            [],
            None,
            "{glyphs: [names], unicodes: [hex | number]} replace the code points of each glyph (hex text such as \"0041\" or \"U+0041\", or a number); an empty list unencodes it. A code point that another glyph has is refused, with that glyph's name → {glyphs: [names]}",
            has_doc,
            set_unicodes
        ),
        cmd!(
            "glyph.toggleLocked",
            "Locked",
            [],
            None,
            "{glyphs: [names] | glyph: name, locked?: bool (default: lock, unless every glyph is locked already)} locks or unlocks whole glyphs; a locked glyph refuses every change to its drawing → {glyphs, locked}",
            has_doc,
            toggle_locked
        )
        .targets(&[TargetKind::Glyphs])
        .context(&["canvas"]),
    ]
}

/// The first of `codes` that a glyph outside `names` has, with that glyph's name.
fn code_taken<'a>(font: &'a Font, codes: &[u32], names: &[String]) -> Option<(u32, &'a str)> {
    let codes: HashSet<u32> = codes.iter().copied().collect();
    if codes.is_empty() {
        return None;
    }
    font.glyphs.iter().find_map(|g| {
        let code = g.unicodes.iter().copied().find(|c| codes.contains(c))?;
        (!names.contains(&g.name)).then_some((code, g.name.as_str()))
    })
}

fn new_glyph(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("glyph.newGlyph", p)?;
    let width = p.opt_f64("width")?;
    if let Some(width) = width
        && !(0.0..=65_535.0).contains(&width)
    {
        return Err(p.bad(format!("`width` must be between 0 and 65535, got {width}")));
    }
    let codes = super::common::code_points(&p, "unicodes")?;
    let name = match p.opt_str("name")? {
        Some(name) => name.to_string(),
        None => {
            let font = s.font()?;
            let mut name = "newGlyph".to_string();
            let mut n = 0u32;
            while font.glyph(&name).is_some() {
                n += 1;
                name = format!("newGlyph.{n:03}");
            }
            name
        }
    };
    let data = s.glyph_data()?;
    let codes = match codes {
        Some(codes) => {
            if let Some((code, owner)) = code_taken(s.font()?, &codes, &[]) {
                return Err(p.bad(format!("U+{code:04X} belongs to `{owner}` already")));
            }
            codes
        }
        // The code that comes from the name stays with a glyph that has it.
        None => {
            let font = s.font()?;
            let own = glyphcraft_model::data_props(&name, &[], &data, false).data_unicode;
            own.filter(|code| code_taken(font, &[*code], &[]).is_none()).into_iter().collect()
        }
    };
    let index = s.edit("New Glyph", |font| {
        let mut probe = glyphcraft_model::Glyph::new(name.as_str());
        probe.unicodes = codes.clone();
        let index = glyphcraft_model::insertion_index(font, &data, &probe);
        let layers = super::widths::new_glyph_layers(font, Some(&data), &name, &codes);
        font.add_glyph_at(index, &name, codes.clone(), width.unwrap_or(super::widths::BUILT_IN_LAYER_WIDTH))?;
        let mut g = font.glyph_mut(&name)?;
        if width.is_none() {
            g.layers = layers;
        }
        // `components.underscoreNameNotExported`
        g.export = !name.starts_with('_');
        Ok(index)
    })?;
    Ok(json!({ "name": name, "index": index, "unicodes": codes.iter().map(|c| format!("{c:04X}")).collect::<Vec<_>>() }))
}

fn clear_key(keys: &mut MetricsKeys, key: &str) {
    let slot = match key {
        "left" => &mut keys.left,
        "right" => &mut keys.right,
        "width" => &mut keys.width,
        "top" => &mut keys.top,
        "bottom" => &mut keys.bottom,
        "vertWidth" => &mut keys.vert_width,
        "vertOrigin" => &mut keys.vert_origin,
        _ => return,
    };
    *slot = None;
}

/// Whether `hint` is a corner, cap, segment component or brush of a `doomed` glyph.
fn attaches_doomed(hint: &Hint, doomed: &HashSet<&str>) -> bool {
    used_glyph(hint).is_some_and(|(_, name)| doomed.contains(name))
}

/// One side of a layer, as a layer of its own.
struct Side<'a> {
    glyph: &'a str,
    /// The side's shapes and hints, in the layer's master.
    layer: Layer,
    /// The whole layer as the edit found it.
    found: &'a Layer,
    /// The layer's id in messages, marked for a background.
    place: String,
}

impl<'a> Side<'a> {
    fn new(glyph: &'a str, layer: &'a Layer, side: LayerSide) -> Option<Self> {
        let mut place = layer.id.clone();
        let mut own = layer.clone();
        // On both sides each id would be there twice.
        if own.info.background.is_some() {
            own.info.background = None;
        }
        if side == LayerSide::Background {
            let b = layer.info.background.as_ref()?;
            own.shapes.clone_from(&b.shapes);
            own.info.hints.clone_from(&b.hints);
            place.push_str(" (background)");
        }
        Some(Self { glyph, found: layer, layer: own, place })
    }

    /// `layer` with the message name in place of its id, holding `hints`.
    fn named(&self, layer: &Layer, hints: &[Hint]) -> Layer {
        let mut out = layer.clone();
        out.id.clone_from(&self.place);
        out.info.hints = hints.to_vec();
        out
    }

    /// Fits the attachments of `doomed` glyphs into the paths, corners last, as the outline draws
    /// them, and removes their hints; the other hints stay on their nodes.
    fn fit(&mut self, font: &Font, doomed: &HashSet<&str>, report: &mut RemapReport) -> std::result::Result<(), String> {
        let picked = |layer: &Layer, corners: bool| -> Vec<usize> {
            let wanted = |h: &Hint| attaches_doomed(h, doomed) && corner::is_corner(h) == corners;
            layer.info.hints.iter().enumerate().filter(|(_, h)| wanted(h)).map(|(i, _)| i).collect()
        };
        let which = picked(&self.layer, false);
        if !which.is_empty() {
            let next = attach::decompose_attachments(font, &self.layer, &which).map_err(|e| e.to_string())?;
            self.replace_fitted(next, report);
        }
        let which = picked(&self.layer, true);
        if which.is_empty() {
            return Ok(());
        }
        let extra = |i: &usize| {
            let hint = self.layer.info.hints.get(*i).map(corner::corner_hint);
            matches!(hint, Some(Ok(Some(CornerHint { target: CornerTarget::Intersection { .. }, .. }))))
        };
        if which.iter().any(extra) {
            // The joined paths are new ones: every other hint is moved to them, as Decompose Corner does.
            let mut next = corner::decompose_joined_corners(font, &self.layer, &which).map_err(|e| e.to_string())?;
            let hints = std::mem::take(&mut next.info.hints);
            let (before, after) = (self.named(&self.layer, &hints), self.named(&next, &hints));
            next.info.hints = match remap_layer(&before, &after, self.glyph, RemapMode::OverlapRemoval, report) {
                Some(moved) => moved.info.hints.clone(),
                None => hints,
            };
            self.take(next);
        } else {
            let next = corner::decompose_corners(font, &self.layer, &which).map_err(|e| e.to_string())?;
            self.replace_fitted(next, report);
        }
        Ok(())
    }

    /// Takes `next`, the side with attachments fitted. Fitting moved the attachments that are left;
    /// the PostScript and TrueType hints still name the nodes from before it and are moved here.
    fn replace_fitted(&mut self, mut next: Layer, report: &mut RemapReport) {
        let attached = |h: &Hint| corner::is_corner(h) || attach::is_attachment(h);
        let others: Vec<Hint> = next.info.hints.iter().filter(|h| !attached(h)).cloned().collect();
        if !others.is_empty() {
            let (before, after) = (self.named(&self.layer, &others), self.named(&next, &others));
            if let Some(moved) = remap_layer(&before, &after, self.glyph, RemapMode::Edit, report) {
                let mut moved = moved.info.hints.clone().into_iter();
                let mut hints: Vec<Hint> = Vec::with_capacity(next.info.hints.len());
                for h in &next.info.hints {
                    hints.extend(if attached(h) { Some(h.clone()) } else { moved.next() });
                }
                hints.extend(moved);
                next.info.hints = hints;
            }
        }
        self.take(next);
    }

    /// Goes on from `next`. What was fitted gets ids, by which it is known after the next step.
    fn take(&mut self, mut next: Layer) {
        next.fill_ids(self.found);
        self.layer = next;
    }

    /// The side without the components and attachments of `doomed` glyphs: turned into outlines first
    /// with `decompose`, else dropped. `None` when the side uses no such glyph.
    fn without_doomed(
        mut self,
        font: &Font,
        doomed: &HashSet<&str>,
        decompose: bool,
        every: bool,
        budget: &mut usize,
        report: &mut RemapReport,
    ) -> Result<Option<Cut<'a>>> {
        let is_doomed = |s: &Shape| matches!(s, Shape::Component(c) if doomed.contains(c.glyph.as_str()));
        let attached = self.layer.info.hints.iter().any(|h| attaches_doomed(h, doomed));
        if !attached && !self.layer.shapes.iter().any(is_doomed) {
            return Ok(None);
        }
        let had = nodes(&self.layer.shapes);
        let (glyph, place) = (self.glyph, self.place.clone());
        let refuse = |message: String| refused(glyph, &place, &message);
        if attached && decompose {
            self.fit(font, doomed, report).map_err(refuse)?;
        } else if attached {
            self.layer.info.hints.retain(|h| !attaches_doomed(h, doomed));
        }
        let shapes = if decompose {
            super::decompose::decompose_with_pens(font, &self.layer, &self.layer.shapes, |g| every || doomed.contains(g)).map_err(refuse)?
        } else {
            self.layer.shapes.iter().filter(|shape| !is_doomed(shape)).cloned().collect()
        };
        let mut cut = Cut { side: self, shapes, counted: had };
        cut.count(budget)?;
        Ok(Some(cut))
    }
}

/// How many nodes the paths of `shapes` have.
fn nodes(shapes: &[Shape]) -> usize {
    shapes.iter().map(|s| if let Shape::Path(p) = s { p.nodes.len() } else { 0 }).sum()
}

fn refused(glyph: &str, place: &str, message: &str) -> crate::EngineError {
    crate::EngineError::BadParams {
        command: "glyph.removeGlyph".into(),
        message: format!("glyph `{glyph}` layer `{place}` cannot be decomposed: {message}"),
    }
}

/// A side with the shapes that take the place of its own.
struct Cut<'a> {
    side: Side<'a>,
    shapes: Vec<Shape>,
    /// The nodes the side had, and those taken from the budget.
    counted: usize,
}

impl Cut<'_> {
    /// Takes the nodes that came to the side from `budget`, the one budget of every layer the removal rewrites.
    fn count(&mut self, budget: &mut usize) -> Result<()> {
        let now = nodes(&self.shapes);
        let refuse = || refused(self.side.glyph, &self.side.place, &format!("decomposing would add more than {MAX_OUTLINE_ELEMENTS} nodes"));
        *budget = budget.checked_sub(now.saturating_sub(self.counted)).ok_or_else(refuse)?;
        self.counted = self.counted.max(now);
        Ok(())
    }

    /// The new shapes and hints of the side. The hints that are left keep their nodes.
    fn finish(mut self, budget: &mut usize, report: &mut RemapReport) -> Result<SideParts> {
        self.count(budget)?;
        let before = self.side.named(&self.side.layer, &self.side.layer.info.hints);
        let mut out = before.clone();
        out.shapes = self.shapes;
        if let Some(moved) = remap_layer(&before, &out, self.side.glyph, RemapMode::Edit, report) {
            out = moved;
        }
        Ok((out.shapes, out.info.hints.clone()))
    }
}

/// Puts the strokes in `cuts`, each with the side it is of, as outlines where they need it, on the same side of all the layers of a
/// glyph at once, so that these stay alike.
fn outline_cuts<'c, 'a: 'c>(cuts: impl IntoIterator<Item = (LayerSide, &'c mut Cut<'a>)>, warnings: &mut Vec<String>) -> Result<()> {
    let mut sets: BTreeMap<(&str, bool), Vec<(&str, &mut Vec<Shape>)>> = BTreeMap::new();
    for (side, cut) in cuts {
        sets.entry((cut.side.glyph, side == LayerSide::Background)).or_default().push((&cut.side.place, &mut cut.shapes));
    }
    let mut call = CallBudget::new();
    for ((glyph, _), mut layers) in sets {
        let mut notes = Vec::new();
        let done = outline_strokes(&mut layers, &mut call, &mut notes);
        for (outlined, (place, _)) in done.into_iter().zip(&layers) {
            outlined.map_err(|why| refused(glyph, place, &why))?;
        }
        warnings.extend(notes.into_iter().map(|note| format!("glyph `{glyph}`: {note}")));
    }
    Ok(())
}

/// Up to five names, then how many more.
fn some_names(names: &[&str]) -> String {
    let shown: Vec<String> = names.iter().take(5).map(|n| format!("`{n}`")).collect();
    match names.len().saturating_sub(5) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

/// The new shapes and hints of one side of a layer.
type SideParts = (Vec<Shape>, Vec<Hint>);
/// A glyph, a layer id, and the layer's new foreground and background.
type Rewrite = (String, String, Option<SideParts>, Option<SideParts>);

/// A glyph, a layer id and the anchors to add to the layer.
type KeptAnchors = (String, String, Vec<Anchor>);
/// The anchors to add, the layers whose remaining components cannot stay, and warnings.
type Kept = (Vec<KeptAnchors>, Vec<(String, String)>, Vec<String>);

/// Writes the new sides of the rewritten layers and their added anchors.
fn apply_rewrites(font: &mut Font, rewrites: &[Rewrite], anchors: &[KeptAnchors]) -> Result<()> {
    let anchors: HashMap<(&str, &str), &Vec<Anchor>> = anchors.iter().map(|(g, l, passed)| ((g.as_str(), l.as_str()), passed)).collect();
    for (glyph, layer_id, fg, bg) in rewrites {
        let mut g = font.glyph_mut(glyph)?;
        let Some(layer) = g.layers.iter_mut().find(|l| l.id == *layer_id) else { continue };
        if let Some((shapes, hints)) = fg {
            layer.shapes.clone_from(shapes);
            if layer.info.hints != *hints {
                layer.info.hints.clone_from(hints);
            }
        }
        if let Some((shapes, hints)) = bg
            && let Some(b) = layer.info.background.as_mut()
        {
            b.shapes.clone_from(shapes);
            b.hints.clone_from(hints);
        }
        if let Some(passed) = anchors.get(&(glyph.as_str(), layer_id.as_str())) {
            layer.anchors.extend(passed.iter().cloned());
        }
    }
    Ok(())
}

/// Whether two lists of a layer's anchors name the same places.
fn same_anchors(a: &[EffectiveAnchor], b: &[EffectiveAnchor]) -> bool {
    let has = |list: &[EffectiveAnchor], x: &EffectiveAnchor| {
        list.iter().any(|y| y.name == x.name && (y.x - x.x).abs() < 0.001 && (y.y - x.y).abs() < 0.001)
    };
    a.len() == b.len() && a.iter().all(|x| has(b, x))
}

/// For each layer of `rewrites` that loses a component of a `doomed` glyph from its foreground: the
/// anchors Decompose Glyph would add there, and whether the components left on it can stay. They can
/// when, on a copy of the font without the glyphs, the layer has the anchors it had (a part that
/// becomes the first one passes on others) and automatic alignment moves nothing.
fn anchors_to_keep(font: &Font, data: &GlyphData, rewrites: &[Rewrite], names: &[String], doomed: &HashSet<&str>) -> Result<Kept> {
    let layers: Vec<(&str, &Layer)> = rewrites
        .iter()
        .filter_map(|(glyph, id, ..)| Some((glyph.as_str(), font.glyph(glyph)?.layers.iter().find(|l| l.id == *id)?)))
        .filter(|(_, l)| l.shapes.iter().any(|s| matches!(s, Shape::Component(c) if doomed.contains(c.glyph.as_str()))))
        .collect();
    let wanted: Vec<(&str, &str)> = layers.iter().map(|(glyph, l)| (*glyph, l.id.as_str())).collect();
    let before = effective_anchors_of_layers(font, Some(data), &wanted);
    let warnings = before.failed.iter().map(|(glyph, e)| format!("glyph `{glyph}`: no anchors were added: {e}")).collect();
    let anchors: Vec<KeptAnchors> = layers
        .iter()
        .zip(&before.anchors)
        .map(|(&(glyph, l), effective)| (glyph.to_string(), l.id.clone(), super::decompose::passed_anchors(effective.clone(), l)))
        .filter(|(.., passed)| !passed.is_empty())
        .collect();
    let mut trial = font.clone();
    apply_rewrites(&mut trial, rewrites, &anchors)?;
    for name in names {
        trial.remove_glyph(name)?;
    }
    let after = effective_anchors_of_layers(&trial, Some(data), &wanted);
    let has_parts = |glyph: &str, id: &str| {
        let layer = trial.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == id));
        layer.is_some_and(|l| l.shapes.iter().any(|s| matches!(s, Shape::Component(_))))
    };
    // The gaps between the letters of a row stay, as they do when alignment runs after the command.
    let (mut gaps, mut cache) = (Before::new(font), AnchorCache::new(data));
    let mut stands = |glyph: &str, id: &str| {
        let Some(g) = trial.glyph(glyph) else { return false };
        let Some(l) = g.layers.iter().find(|l| l.id == id) else { return false };
        matches!(align_layer_after(&mut gaps, &trial, g, l, &mut cache), Ok(None))
    };
    // By glyph: paths on one master and a component on another would leave the masters incompatible.
    let changed: HashSet<&str> = wanted
        .iter()
        .zip(before.anchors.iter().zip(&after.anchors))
        .filter(|((glyph, id), (was, is))| has_parts(glyph, id) && !(same_anchors(was, is) && stands(glyph, id)))
        .map(|((glyph, _), _)| *glyph)
        .collect();
    let moved = wanted
        .iter()
        .filter(|(glyph, id)| changed.contains(glyph) && has_parts(glyph, id))
        .map(|(glyph, id)| (glyph.to_string(), id.to_string()))
        .collect();
    Ok((anchors, moved, warnings))
}

/// The feature code of `font`, which no longer has the `doomed` glyphs, with the generated entries
/// that name one of them written anew; `None` when no generated entry does. Other generated entries
/// may use one that is no longer generated, so then all of them are written anew.
fn generated_without(font: &Font, data: &GlyphData, doomed: &HashSet<&str>) -> std::result::Result<Option<Features>, String> {
    let named: Vec<_> = undefined_glyphs(font, data)?.into_iter().filter(|u| u.automatic && doomed.contains(u.name.as_str())).collect();
    if named.is_empty() {
        return Ok(None);
    }
    let cx = AutoContext::from_font(font, data, None).map_err(|e| e.to_string())?;
    let new = refresh_after_removal(&font.features, &cx).map_err(|e| e.to_string())?.features;
    let gone = |kind: &str, name: &str| {
        let list = match kind {
            "prefix" => &new.prefixes,
            "class" => &new.classes,
            _ => &new.features,
        };
        !list.iter().any(|e| e.name == name)
    };
    if named.iter().any(|u| gone(u.kind, &u.entry)) {
        return Ok(Some(new));
    }
    let mut out: Features = (*font.features).clone();
    for (kind, list, fresh) in
        [("prefix", &mut out.prefixes, &new.prefixes), ("class", &mut out.classes, &new.classes), ("feature", &mut out.features, &new.features)]
    {
        let stale: HashSet<&str> = named.iter().filter(|u| u.kind == kind).map(|u| u.entry.as_str()).collect();
        list.retain_mut(|entry| {
            if !entry.automatic || !stale.contains(entry.name.as_str()) {
                return true;
            }
            let Some(written) = fresh.iter().find(|f| f.automatic && f.name == entry.name) else { return false };
            entry.code.clone_from(&written.code);
            true
        });
    }
    Ok(Some(out))
}

/// One sentence for each name of `named` that hand-written code still uses after a removal.
fn still_named(named: &[GlyphReference]) -> Vec<String> {
    let mut names: Vec<&str> = Vec::new();
    let mut places: HashMap<&str, Vec<&str>> = HashMap::new();
    for u in named {
        let at = places.entry(u.name.as_str()).or_default();
        if at.is_empty() {
            names.push(&u.name);
        }
        at.push(&u.place);
    }
    let line = |name: &str| {
        let at = places.get(name).map(Vec::as_slice).unwrap_or_default();
        let shown = at.iter().take(3).copied().collect::<Vec<_>>().join(", ");
        let more = match at.len().saturating_sub(3) {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        format!("`{name}` is gone, but the feature code still names it: {shown}{more}")
    };
    names.into_iter().map(line).collect()
}

fn remove_glyph(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("glyph.removeGlyph", p)?;
    let font = s.font()?;
    let names = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let (kept, names): (Vec<String>, Vec<String>) = names.into_iter().partition(|name| font.glyph(name).is_some_and(|glyph| glyph.info.locked));
    let skipped: Vec<Value> = kept.iter().map(|name| json!({"glyph": name, "reason": "the glyph is locked"})).collect();
    let decompose = match p.opt_str("components")? {
        None => None,
        Some("remove") => Some(false),
        Some("decompose") => Some(true),
        Some(other) => return Err(p.bad(format!("`components` must be \"remove\" or \"decompose\", got \"{other}\""))),
    };
    let dissolve = match p.opt_str("metricsKeys")? {
        None => None,
        Some("dissolve") => Some(true),
        Some("keep") => Some(false),
        Some(other) => return Err(p.bad(format!("`metricsKeys` must be \"dissolve\" or \"keep\", got \"{other}\""))),
    };
    let clean_code = match p.opt_str("featureCode")? {
        None | Some("keep") => false,
        Some("remove") => true,
        Some(other) => return Err(p.bad(format!("`featureCode` must be \"remove\" or \"keep\", got \"{other}\""))),
    };
    let confirm = p.bool_or("confirm", true)?;
    let doomed: HashSet<&str> = names.iter().map(String::as_str).collect();
    let References { components: uses, attachments, keys } = references(font, &doomed);
    let mut needs = Vec::new();
    if !(uses.is_empty() && attachments.is_empty()) && decompose.is_none() {
        needs.push("components");
    }
    if !keys.is_empty() && dissolve.is_none() {
        needs.push("metricsKeys");
    }
    let uses_json: Vec<Value> = uses.iter().map(|u| json!({"glyph": u.glyph, "layer": u.layer, "component": u.component})).collect();
    let attachments_json: Vec<Value> =
        attachments.iter().map(|u| json!({"glyph": u.glyph, "layer": u.layer, "kind": u.kind, "name": u.name})).collect();
    let keys_json: Vec<Value> = keys
        .iter()
        .map(|k| match &k.layer {
            Some(layer) => json!({"glyph": k.glyph, "layer": layer, "key": k.key, "value": k.value}),
            None => json!({"glyph": k.glyph, "key": k.key, "value": k.value}),
        })
        .collect();
    if !confirm {
        let mut named = rename_code::named_by_hand(font, &doomed);
        // Also the generated classes that go with the glyphs.
        let mut without = font.clone();
        for name in &names {
            without.remove_glyph(name)?;
        }
        if let Ok(Some(new)) = generated_without(&without, &*s.glyph_data()?, &doomed) {
            named.extend(rename_code::lost_classes_by_hand(&without, &new));
        }
        return Ok(
            json!({"removed": [], "skipped": skipped, "usedAsComponent": uses_json, "usedAsAttachment": attachments_json, "metricsKeys": keys_json, "usedInCode": rename_code::references(&named), "needs": needs}),
        );
    }
    if names.is_empty() {
        return Ok(json!({"removed": [], "skipped": skipped, "usedAsComponent": [], "usedAsAttachment": [], "metricsKeys": [], "needs": []}));
    }
    if !needs.is_empty() {
        let mut why = Vec::new();
        if needs.contains(&"components") {
            for (what, mut users) in [
                ("a component", uses.iter().map(|u| u.glyph.as_str()).collect::<Vec<_>>()),
                ("a corner, cap, segment component or brush", attachments.iter().map(|u| u.glyph.as_str()).collect()),
            ] {
                users.dedup();
                if !users.is_empty() {
                    why.push(format!(
                        "{} use a removed glyph as {what}: give `components`: \"remove\" to delete those uses, or \"decompose\" to turn them into outlines first",
                        some_names(&users)
                    ));
                }
            }
        }
        if needs.contains(&"metricsKeys") {
            let mut users: Vec<&str> = keys.iter().map(|k| k.glyph.as_str()).collect();
            users.dedup();
            why.push(format!(
                "metrics keys of {} point at a removed glyph: give `metricsKeys`: \"dissolve\" to clear those keys, or \"keep\" to leave them as they are",
                some_names(&users)
            ));
        }
        return Err(p.bad(why.join("; ")));
    }

    let mut rewrites: Vec<Rewrite> = Vec::new();
    // What the hints of each of them lost, by side.
    let mut reports: Vec<[RemapReport; 2]> = Vec::new();
    let mut done = Renumbered::default();
    let mut budget = MAX_OUTLINE_ELEMENTS;
    let mut notes = Vec::new();
    if let Some(decompose) = decompose {
        let mut cuts = Vec::new();
        let mut seen: HashSet<(&str, &str)> = HashSet::new();
        let layers =
            uses.iter().map(|u| (u.glyph.as_str(), u.layer.as_str())).chain(attachments.iter().map(|u| (u.glyph.as_str(), u.layer.as_str())));
        for (glyph, id) in layers {
            if !seen.insert((glyph, id)) {
                continue;
            }
            let Some(layer) = font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == id)) else { continue };
            let mut cut = |side: LayerSide, report: &mut RemapReport| -> Result<Option<Cut>> {
                let Some(own) = Side::new(glyph, layer, side) else { return Ok(None) };
                let cut = own.without_doomed(font, &doomed, decompose, false, &mut budget, report)?;
                if cut.is_some() {
                    done.insert(glyph, id, side);
                }
                Ok(cut)
            };
            let (mut front, mut back) = (RemapReport::default(), RemapReport::default());
            let (fg, bg) = (cut(LayerSide::Foreground, &mut front)?, cut(LayerSide::Background, &mut back)?);
            cuts.push((glyph, id, fg, bg, [front, back]));
        }
        let sides = cuts.iter_mut().flat_map(|(_, _, fg, bg, _)| {
            fg.as_mut().map(|cut| (LayerSide::Foreground, cut)).into_iter().chain(bg.as_mut().map(|cut| (LayerSide::Background, cut)))
        });
        outline_cuts(sides, &mut notes)?;
        for (glyph, id, fg, bg, [mut front, mut back]) in cuts {
            let fg = fg.map(|cut| cut.finish(&mut budget, &mut front)).transpose()?;
            let bg = bg.map(|cut| cut.finish(&mut budget, &mut back)).transpose()?;
            reports.push([front, back]);
            rewrites.push((glyph.to_string(), id.to_string(), fg, bg));
        }
    }
    let data = s.glyph_data()?;
    let (anchors, moved, mut warnings) =
        if decompose == Some(true) { anchors_to_keep(font, &data, &rewrites, &names, &doomed)? } else { Default::default() };
    warnings.extend(notes);
    let at: HashMap<(String, String), usize> = rewrites.iter().enumerate().map(|(i, r)| ((r.0.clone(), r.1.clone()), i)).collect();
    let mut whole: Vec<(usize, Option<Cut>, RemapReport)> = Vec::new();
    for place in &moved {
        let (glyph, id) = place;
        let Some(layer) = font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == *id)) else { continue };
        let Some(own) = Side::new(glyph, layer, LayerSide::Foreground) else { continue };
        let mut report = RemapReport::default();
        let cut = own.without_doomed(font, &doomed, true, true, &mut budget, &mut report)?;
        whole.extend(at.get(place).map(|&i| (i, cut, report)));
    }
    outline_cuts(whole.iter_mut().filter_map(|(_, cut, _)| Some((LayerSide::Foreground, cut.as_mut()?))), &mut warnings)?;
    for (i, cut, mut report) in whole {
        let parts = cut.map(|cut| cut.finish(&mut budget, &mut report)).transpose()?;
        if let Some((rewrite, [front, _])) = rewrites.get_mut(i).zip(reports.get_mut(i)) {
            rewrite.2 = parts;
            *front = report;
        }
    }
    let code = if clean_code {
        Some(take_out(font, Some(&data), &doomed).map_err(|e| p.bad(format!("the feature code cannot be read: {e}")))?)
    } else {
        None
    };
    let (new_features, rules) = code.map(|code| (Some(code.features), code.rules)).unwrap_or_default();
    // What the hand-written code, as it will be, still names of the glyphs.
    let mut named = match &new_features {
        Some(features) => {
            let mut cut = font.clone();
            cut.features = Arc::new(features.clone());
            rename_code::named_by_hand(&cut, &doomed)
        }
        None => rename_code::named_by_hand(font, &doomed),
    };
    let dissolving: Vec<&KeyUse> = if dissolve == Some(true) { keys.iter().collect() } else { Vec::new() };
    s.edit_told("Remove Glyph", |font, told| {
        apply_rewrites(font, &rewrites, &anchors)?;
        for k in &dissolving {
            let mut g = font.glyph_mut(&k.glyph)?;
            match &k.layer {
                None => clear_key(&mut g.info.metrics_keys, k.key),
                Some(id) => {
                    if let Some(layer) = g.layers.iter_mut().find(|l| l.id == *id) {
                        clear_key(&mut layer.info.metrics_keys, k.key);
                    }
                }
            }
        }
        for name in &names {
            font.remove_glyph(name)?;
        }
        super::axis_refs::drop_ignored_of_glyphs(font, |name| doomed.contains(name));
        if let Some(features) = new_features
            && *font.features != features
        {
            font.features = Arc::new(features);
        }
        match generated_without(font, &data, &doomed) {
            Ok(Some(features)) => {
                named.extend(rename_code::lost_classes_by_hand(font, &features));
                font.features = Arc::new(features);
            }
            Ok(None) => {}
            Err(why) => warnings.push(format!("the generated feature code still names removed glyphs: {why}")),
        }
        told.done = done;
        for ((glyph, layer, ..), [front, back]) in rewrites.iter().zip(reports) {
            told.upkeep.add(glyph, layer, front);
            told.upkeep.add(glyph, layer, back);
        }
        Ok(())
    })?;
    let mut out = json!({"removed": names, "skipped": skipped, "usedAsComponent": uses_json, "usedAsAttachment": attachments_json, "metricsKeys": keys_json, "needs": []});
    warnings.extend(still_named(&named));
    if !warnings.is_empty()
        && let Some(out) = out.as_object_mut()
    {
        out.insert("warnings".into(), json!(warnings));
    }
    if clean_code && let Some(out) = out.as_object_mut() {
        let rules: Vec<Value> = rules.iter().map(|r| json!({"place": r.place, "rule": r.rule})).collect();
        out.insert("rulesRemoved".into(), json!(rules));
    }
    Ok(out)
}

fn set_unicodes(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("glyph.setUnicodes", p)?;
    let names: Vec<String> = p.strings("glyphs")?.into_iter().map(str::to_string).collect();
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let codes = super::common::code_points(&p, "unicodes")?.ok_or_else(|| p.bad("`unicodes` is required"))?;
    let font = s.font()?;
    // A font that was opened with one code on two glyphs can still be put in order step by step:
    // a code that every named glyph has already is not given anew.
    let had = |code: &u32| names.iter().all(|n| font.glyph(n).is_some_and(|g| g.unicodes.contains(code)));
    let new: Vec<u32> = codes.iter().copied().filter(|c| !had(c)).collect();
    if let Some((code, owner)) = code_taken(font, &new, &names) {
        return Err(p.bad(format!("U+{code:04X} belongs to `{owner}` already; take it from there first")));
    }
    let several = names.iter().any(|n| Some(n) != names.first());
    if let Some(code) = new.first().filter(|_| several) {
        return Err(p.bad(format!("U+{code:04X} can belong to one glyph only, and `glyphs` names several")));
    }
    s.edit("Set Unicode Values", |font| {
        for name in &names {
            font.glyph_mut(name)?.unicodes = codes.clone();
        }
        Ok(())
    })?;
    Ok(json!({ "glyphs": names }))
}

fn toggle_locked(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.toggleLocked", v)?;
    let font = s.font()?;
    let names = match p.opt_glyphs("glyphs", font)? {
        Some(names) => names,
        None => {
            let name = p.str("glyph")?;
            if font.glyph(name).is_none() {
                return Err(p.bad(format!("there is no glyph `{name}`")));
            }
            vec![name.to_string()]
        }
    };
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let locked = match p.get("locked") {
        None => !names.iter().all(|n| font.glyph(n).is_some_and(|g| g.info.locked)),
        Some(Value::Bool(b)) => *b,
        Some(other) => return Err(p.bad(format!("`locked` must be true or false, got {}", kind(other)))),
    };
    s.edit_with(if locked { "Lock Glyph" } else { "Unlock Glyph" }, crate::locks::Lock::MayOpen, |font, _| {
        for name in &names {
            let mut g = font.glyph_mut(name)?;
            if g.info.locked != locked {
                g.info.locked = locked;
            }
        }
        Ok(())
    })?;
    Ok(json!({ "glyphs": names, "locked": locked }))
}
