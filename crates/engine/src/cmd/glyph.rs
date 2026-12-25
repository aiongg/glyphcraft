//! Glyph menu: adding and removing glyphs, code points, locking.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_features::left_out::take_out;
use glyphcraft_hinting::{RemapMode, RemapReport, Renumbered, remap_layer};
use glyphcraft_model::attach::{self, used_glyph};
use glyphcraft_model::corner::{self, CornerHint, CornerTarget};
use glyphcraft_model::{Font, Hint, Layer, LayerSide, MAX_OUTLINE_ELEMENTS, MetricsKeys, Shape};
use serde_json::{Value, json};

use super::shared::renumber_hints;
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
            "{glyphs: [names], components?: \"remove\" | \"decompose\", metricsKeys?: \"dissolve\" | \"keep\", featureCode?: \"remove\" | \"keep\" (default keep), confirm?: bool (default true)} removes glyphs from the font. When glyphs that stay use a removed glyph as a component, or as a corner, cap, segment component or brush, `components` must say what happens to those uses: remove deletes them, decompose turns them into outlines first (corners, caps, segment components and brushes are fitted into their paths; one that cannot be fitted refuses the removal). Hints on the changed layers keep their nodes. When metrics keys of glyphs that stay point at a removed glyph, `metricsKeys` must say whether those keys are dissolved or kept. Without a needed answer the command refuses and names it. featureCode: remove takes the rules that need a removed glyph out of the prefixes, classes and features written by hand, with the lookups and entries left empty and what calls them, and the glyph out of their classes; keep leaves the code, which then does not compile. Kerning pairs that name a removed glyph stay. confirm: false changes nothing and reports what the answers would cover → {removed: [names], rulesRemoved?: [{place, rule}] (with featureCode remove), usedAsComponent: [{glyph, layer, component}], usedAsAttachment: [{glyph, layer, kind: \"corner\" | \"cap\" | \"segment\" | \"brush\", name}], metricsKeys: [{glyph, layer?, key, value}], usedInCode?: [{name, place}] (with confirm: false: where prefixes, classes and features written by hand name a removed glyph), needs: [\"components\" | \"metricsKeys\"]}",
            has_doc,
            remove_glyph
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "glyph.setUnicodes",
            "Set Unicode Values",
            [],
            None,
            "{glyphs: [names], unicodes: [hex | number]} replace the code points of each glyph (hex text such as \"0041\" or \"U+0041\", or a number); an empty list unencodes it → {glyphs: [names]}",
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
        Some(codes) => codes,
        None => glyphcraft_model::data_props(&name, &[], &data, false).data_unicode.into_iter().collect(),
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

/// A component, in a glyph that stays, pointing at a glyph being removed.
struct ComponentUse {
    glyph: String,
    layer: String,
    component: String,
}

/// A corner, cap, segment component or brush, in a glyph that stays, of a glyph being removed.
struct AttachmentUse {
    glyph: String,
    layer: String,
    /// `corner`, `cap`, `segment` or `brush`.
    kind: &'static str,
    name: String,
}

/// What points at glyphs being removed, in the glyphs that stay.
#[derive(Default)]
struct References {
    components: Vec<ComponentUse>,
    attachments: Vec<AttachmentUse>,
    keys: Vec<KeyUse>,
}

/// A metrics key, in a glyph that stays, pointing at a glyph being removed.
struct KeyUse {
    glyph: String,
    /// `None` for the glyph's own keys, else the layer's.
    layer: Option<String>,
    key: &'static str,
    value: String,
}

/// The glyph a metrics key takes its value from: `=H`, `=|H`, `H`, `=O-4` and `=a-cy+10` name
/// `H`, `O` and `a-cy`. A name may contain `-`, so the longest leading run of name characters
/// that is a glyph of `font` wins.
fn key_glyph<'v>(value: &'v str, font: &Font) -> Option<&'v str> {
    let v = value.trim();
    let v = v.strip_prefix('=').unwrap_or(v).trim_start();
    let v = v.strip_prefix('|').unwrap_or(v).trim_start();
    let end = v.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))).unwrap_or(v.len());
    let mut candidate = v.get(..end)?;
    loop {
        if candidate.is_empty() {
            return None;
        }
        if font.glyph(candidate).is_some() {
            return Some(candidate);
        }
        let cut = candidate.rfind('-')?;
        candidate = candidate.get(..cut)?;
    }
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

/// The components, attachments and metrics keys of the glyphs that stay that point at `doomed`
/// glyphs. A layer, its background included, lists each component's glyph once and each attached
/// glyph once per kind.
fn references(font: &Font, doomed: &HashSet<&str>) -> References {
    let References { components: mut uses, mut attachments, mut keys } = References::default();
    let points_at_doomed = |v: &Option<String>| v.as_deref().and_then(|v| key_glyph(v, font)).is_some_and(|t| doomed.contains(t));
    for g in font.glyphs.iter().filter(|g| !doomed.contains(g.name.as_str())) {
        for (key, v) in g.info.metrics_keys.all() {
            if points_at_doomed(v) {
                keys.push(KeyUse { glyph: g.name.clone(), layer: None, key, value: v.clone().unwrap_or_default() });
            }
        }
        for l in &g.layers {
            for (key, v) in l.info.metrics_keys.all() {
                if points_at_doomed(v) {
                    keys.push(KeyUse { glyph: g.name.clone(), layer: Some(l.id.clone()), key, value: v.clone().unwrap_or_default() });
                }
            }
            let background = l.info.background.as_ref().map(|b| b.shapes.as_slice()).unwrap_or_default();
            let mut seen: HashSet<&str> = HashSet::new();
            for shape in l.shapes.iter().chain(background) {
                if let Shape::Component(c) = shape
                    && doomed.contains(c.glyph.as_str())
                    && seen.insert(c.glyph.as_str())
                {
                    uses.push(ComponentUse { glyph: g.name.clone(), layer: l.id.clone(), component: c.glyph.clone() });
                }
            }
            let background = l.info.background.as_ref().map(|b| b.hints.as_slice()).unwrap_or_default();
            let mut seen: HashSet<(&str, &str)> = HashSet::new();
            for (kind, name) in l.info.hints.iter().chain(background).filter_map(used_glyph) {
                if doomed.contains(name) && seen.insert((kind, name)) {
                    attachments.push(AttachmentUse { glyph: g.name.clone(), layer: l.id.clone(), kind, name: name.to_string() });
                }
            }
        }
    }
    References { components: uses, attachments, keys }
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
    /// The layer's id in messages, marked for a background.
    place: String,
}

impl<'a> Side<'a> {
    fn new(glyph: &'a str, layer: &Layer, side: LayerSide) -> Option<Self> {
        let mut place = layer.id.clone();
        let mut own = layer.clone();
        if side == LayerSide::Background {
            let b = layer.info.background.as_ref()?;
            own.shapes.clone_from(&b.shapes);
            own.info.hints.clone_from(&b.hints);
            place.push_str(" (background)");
        }
        Some(Self { glyph, layer: own, place })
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
            self.layer = next;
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
        self.layer = next;
    }

    /// The side's shapes and hints without the components and attachments of `doomed` glyphs: turned
    /// into outlines first with `decompose`, else dropped. The other hints keep their nodes. `None`
    /// when the side uses no such glyph.
    fn without_doomed(
        mut self,
        font: &Font,
        doomed: &HashSet<&str>,
        decompose: bool,
        budget: &mut usize,
        report: &mut RemapReport,
    ) -> Result<Option<SideParts>> {
        let is_doomed = |s: &Shape| matches!(s, Shape::Component(c) if doomed.contains(c.glyph.as_str()));
        let attached = self.layer.info.hints.iter().any(|h| attaches_doomed(h, doomed));
        if !attached && !self.layer.shapes.iter().any(is_doomed) {
            return Ok(None);
        }
        let nodes = |shapes: &[Shape]| shapes.iter().map(|s| if let Shape::Path(p) = s { p.nodes.len() } else { 0 }).sum::<usize>();
        let had = nodes(&self.layer.shapes);
        let (glyph, place) = (self.glyph, self.place.clone());
        let refuse = |message: String| crate::EngineError::BadParams {
            command: "glyph.removeGlyph".into(),
            message: format!("glyph `{glyph}` layer `{place}` cannot be decomposed: {message}"),
        };
        if attached && decompose {
            self.fit(font, doomed, report).map_err(refuse)?;
        } else if attached {
            self.layer.info.hints.retain(|h| !attaches_doomed(h, doomed));
        }
        let (shapes, map) = if decompose {
            super::decompose::decompose_where(font, &self.layer, &self.layer.shapes, |g| doomed.contains(g)).map_err(refuse)?
        } else {
            let mut kept = Vec::with_capacity(self.layer.shapes.len());
            let mut map = Vec::with_capacity(self.layer.shapes.len());
            for shape in &self.layer.shapes {
                if is_doomed(shape) {
                    map.push(None);
                } else {
                    map.push(Some(kept.len()));
                    kept.push(shape.clone());
                }
            }
            (kept, map)
        };
        // One budget for every layer the removal rewrites.
        let added = nodes(&shapes).saturating_sub(had);
        *budget = budget.checked_sub(added).ok_or_else(|| refuse(format!("decomposing would add more than {MAX_OUTLINE_ELEMENTS} nodes")))?;
        let before = self.named(&self.layer, &self.layer.info.hints);
        let mut out = before.clone();
        out.shapes = shapes;
        // A reference past the old shapes pointed at nothing before and is left as it is.
        let moved = |i: usize| map.get(i).map_or(Some(i), |m| *m);
        renumber_hints(&before, &mut out, LayerSide::Foreground, glyph, &moved, report);
        Ok(Some((out.shapes, out.info.hints.clone())))
    }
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

/// For each layer of `rewrites` that loses a component of a `doomed` glyph from its foreground: the
/// anchors Decompose Glyph would add there. Also says where they could not be worked out.
fn anchors_to_keep(font: &Font, data: &GlyphData, rewrites: &[Rewrite], doomed: &HashSet<&str>) -> (Vec<KeptAnchors>, Vec<String>) {
    let layers: Vec<(&str, &Layer)> = rewrites
        .iter()
        .filter_map(|(glyph, id, ..)| Some((glyph.as_str(), font.glyph(glyph)?.layers.iter().find(|l| l.id == *id)?)))
        .filter(|(_, l)| l.shapes.iter().any(|s| matches!(s, Shape::Component(c) if doomed.contains(c.glyph.as_str()))))
        .collect();
    let wanted: Vec<(&str, &str)> = layers.iter().map(|(glyph, l)| (*glyph, l.id.as_str())).collect();
    let found = effective_anchors_of_layers(font, Some(data), &wanted);
    let warnings = found.failed.iter().map(|(glyph, e)| format!("glyph `{glyph}`: no anchors were added: {e}")).collect();
    let anchors = layers
        .into_iter()
        .zip(found.anchors)
        .map(|((glyph, l), effective)| (glyph.to_string(), l.id.clone(), super::decompose::passed_anchors(effective, l)))
        .filter(|(.., passed)| !passed.is_empty())
        .collect();
    (anchors, warnings)
}

/// The feature code of `font`, which no longer has the `doomed` glyphs, with the generated entries
/// written anew; `None` when no generated entry names one of them, or they cannot be generated.
fn generated_without(font: &Font, data: &GlyphData, doomed: &HashSet<&str>) -> Option<Features> {
    let named = undefined_glyphs(font, data).ok()?;
    if !named.iter().any(|u| u.automatic && doomed.contains(u.name.as_str())) {
        return None;
    }
    let cx = AutoContext::from_font(font, data, None).ok()?;
    Some(refresh(&font.features, &cx).ok()?.features)
}

fn remove_glyph(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("glyph.removeGlyph", p)?;
    let font = s.font()?;
    let names = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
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
        return Ok(
            json!({"removed": [], "usedAsComponent": uses_json, "usedAsAttachment": attachments_json, "metricsKeys": keys_json, "usedInCode": rename_code::references(&rename_code::named_by_hand(font, &doomed)), "needs": needs}),
        );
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
    let mut done = Renumbered::default();
    if let Some(decompose) = decompose {
        let mut budget = MAX_OUTLINE_ELEMENTS;
        let mut seen: HashSet<(&str, &str)> = HashSet::new();
        let layers =
            uses.iter().map(|u| (u.glyph.as_str(), u.layer.as_str())).chain(attachments.iter().map(|u| (u.glyph.as_str(), u.layer.as_str())));
        for (glyph, id) in layers {
            if !seen.insert((glyph, id)) {
                continue;
            }
            let Some(layer) = font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == id)) else { continue };
            let mut rewrite = |side: LayerSide| -> Result<Option<SideParts>> {
                let Some(own) = Side::new(glyph, layer, side) else { return Ok(None) };
                let parts = own.without_doomed(font, &doomed, decompose, &mut budget, &mut done.report)?;
                if parts.is_some() {
                    done.insert(glyph, id, side);
                }
                Ok(parts)
            };
            let (fg, bg) = (rewrite(LayerSide::Foreground)?, rewrite(LayerSide::Background)?);
            rewrites.push((glyph.to_string(), id.to_string(), fg, bg));
        }
    }
    let data = s.glyph_data()?;
    // Read on the unchanged font: what a component passed on is gone once the glyph is.
    let (anchors, warnings) = if decompose == Some(true) { anchors_to_keep(font, &data, &rewrites, &doomed) } else { Default::default() };
    let code = if clean_code {
        Some(take_out(font, Some(&data), &doomed).map_err(|e| p.bad(format!("the feature code cannot be read: {e}")))?)
    } else {
        None
    };
    let (new_features, rules) = code.map(|code| (Some(code.features), code.rules)).unwrap_or_default();
    let dissolving: Vec<&KeyUse> = if dissolve == Some(true) { keys.iter().collect() } else { Vec::new() };
    s.edit("Remove Glyph", |font| {
        for (glyph, layer_id, fg, bg) in rewrites {
            let mut g = font.glyph_mut(&glyph)?;
            let Some(layer) = g.layers.iter_mut().find(|l| l.id == layer_id) else { continue };
            if let Some((shapes, hints)) = fg {
                layer.shapes = shapes;
                if layer.info.hints != hints {
                    layer.info.hints = hints;
                }
            }
            if let Some((shapes, hints)) = bg
                && let Some(b) = layer.info.background.as_mut()
            {
                b.shapes = shapes;
                b.hints = hints;
            }
        }
        for (glyph, layer_id, passed) in anchors {
            let mut g = font.glyph_mut(&glyph)?;
            let Some(layer) = g.layers.iter_mut().find(|l| l.id == layer_id) else { continue };
            layer.anchors.extend(passed);
            // A component that stays is where it belongs; forced alignment would move it to the new anchors.
            for shape in &mut layer.shapes {
                if let Shape::Component(c) = shape
                    && c.info.alignment == Alignment::Forced
                {
                    c.info.alignment = Alignment::Default;
                }
            }
        }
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
        if let Some(features) = new_features
            && *font.features != features
        {
            font.features = Arc::new(features);
        }
        if let Some(features) = generated_without(font, &data, &doomed)
            && *font.features != features
        {
            font.features = Arc::new(features);
        }
        Ok(())
    })?;
    s.hints_renumbered(done);
    let mut out =
        json!({"removed": names, "usedAsComponent": uses_json, "usedAsAttachment": attachments_json, "metricsKeys": keys_json, "needs": []});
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
    s.edit(if locked { "Lock Glyph" } else { "Unlock Glyph" }, |font| {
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
