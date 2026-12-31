//! Component commands (M6.5): Create Composite, Add Component, the component Info box values
//! (transform, base glyph, attachment anchor), moves, automatic alignment on and off, locks,
//! the list of glyphs that use a glyph, and the List View Components cell.
//!
//! Covers `glyph.createComposite*`, `glyph.addComponent*`,
//! `component.*`, `glyph.listComposites`, `components.swapBaseKeepsPlacement`,
//! `components.lockedCannotMove`, `components.autoAlignedCannotMove`,
//! `components.arrowKeyIncrements`, `component.setTransform`,
//! `component.setBaseGlyph` and `glyph.setComponents`.
//!
//! Components are addressed by shape index on one layer (`component: index`,
//! `components: [indices]`), as path commands address paths. The engine re-aligns the
//! composites an edit touches after every command ([`glyphcraft_components::metrics::realign`]),
//! so these commands only write what the user chose; aligned positions follow. An aligned
//! component refuses a move or a position edit with a message, except the vertical part when it
//! is aligned horizontally only; a locked component refuses every move and transform edit. The
//! Info box edits (transform, base glyph, anchor) also take a list, as one undo step: members that
//! cannot take the edit are left alone and named in the reply.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::align::{self, AlignMode};
use glyphcraft_components::propagate::{base_layer, effective_anchors_with};
use glyphcraft_components::{AttachmentIndex, ComponentIndex, MAX_ANCHOR_NAME_LEN, MAX_LAYER_COMPONENTS};
use glyphcraft_components::{build, compose, first_places};
use glyphcraft_geom::round_to_grid;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::shown_metrics::glyph_script;
use glyphcraft_model::stroke_scale::{has_outlines, has_strokes};
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, LayerSide, MAX_COORDINATE, Review, Shape, Transform, insert_by_sort_key};
use glyphcraft_spacing::kerning::{Direction, KernIndex};
use serde_json::{Value, json};

use super::common::{grid, in_range};
use super::decompose::decompose_with_pens;
use super::glyph_set::{auto_compose, fresh_glyph};
use super::metrics_io::realigned;
use super::new_parts::add_missing_parts;
use super::node::{Plan, with_matched};
use super::*;
use crate::base_groups::{blank, join};
use crate::params::{MAX_TARGETS, Params, TargetKind as K, Targets, codepoint, kind, on_side};

/// Largest scale the Info box accepts, in percent.
const MAX_SCALE_PERCENT: f64 = 10_000.0;
/// Largest slant, in degrees either way: at 90° the slant is infinite.
const MAX_SLANT: f64 = 89.0;
/// Largest rotation, in degrees either way.
const MAX_ROTATION: f64 = 360.0;
/// Below this a matrix entry or scale counts as zero.
const TINY: f64 = 1e-12;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.createComposite",
            "Create Composite",
            ["Glyph"],
            Some("Cmd+Ctrl+C"),
            "{glyphs: [names] | glyph: name, layer?: id (default the first master's layer), allMasters?: bool = false} replaces every path and component on the layer with the components the glyph database names for the glyph, in its order (allMasters: on every master layer). Anchors and metrics keys stay, and so do the kerning groups; a glyph that had nothing drawn and no group joins those of its parts, but not on a side where an accent reaches past its letter. When the first master changes, every bitmap strike that has all the parts gives the glyph a bitmap referring to theirs, unless it has lit pixels of its own (listed in `warnings`, as is a scaled or turned component). A letter without parts takes the drawn letter of the same shape in another script (o for the Cyrillic and the Greek o). What the font lacks for an accented letter, such as the accent or the dotless i, is added empty, as glyph.addGlyphs adds it. A Han character is built of the components of Taiwan's list, in every master, each where such fonts have it, fitted and with 30 % of the scale on its strokes: the drawing made for that side (uni6728.left) if there is one, else the normal one; a component not drawn yet is added empty. Only an empty character, or one still To Review that holds components alone, is built; the others, and drawn components selected along with them, are listed in `kept`. A glyph without known parts, or with another one the font lacks, stays as it is and is listed in `notComposed`; when none can be built, the command is refused and nothing changes. A locked `glyph` is refused, one in `glyphs` skipped → {glyphs: [{glyph, components: [names]}], notComposed: [{glyph, reason}], skipped: [{glyph, reason}], kept: [names], parts: [names added], warnings?: [string]}",
            has_doc,
            create_composite
        )
        .targets(&[K::Glyphs]),
        cmd!(
            "glyph.createCompositeAllMasters",
            "Create Composite (all masters)",
            ["Glyph"],
            Some("Cmd+Ctrl+Alt+C"),
            "{glyphs: [names] | glyph: name} glyph.createComposite on every master layer → {glyphs: [{glyph, components: [names]}], notComposed: [{glyph, reason}], skipped: [{glyph, reason}], parts: [names added], warnings?: [string]}",
            has_doc,
            create_composite_all_masters
        )
        .targets(&[K::Glyphs]),
        cmd!(
            "glyph.addComponent",
            "Add Component",
            ["Glyph"],
            Some("Cmd+Shift+C"),
            "{glyph: name, layer?: id (default the first master's layer), component: name | unicode (a code point as a number or \"U+00C1\"), allMasters?: bool = false, side?: \"foreground\" | \"background\", components?: [names], at?: [x, y], after?: name} In a background (`side`, or a layer that is one) the glyphs stand with their zero point at `at`, each further one beside the one before by width and kerning (`after`: the glyph before the first); nothing aligns them, and one that would contain itself goes in as paths → {glyph, base, layers, shape, shapes: [indices], end: x behind the last, placed: [[shapes, end]] for each glyph}. Elsewhere it appends a component of that glyph, aligned when the layer allows it, and at offset zero otherwise. A mark whose underscore anchor has its counterpart on the layer or on a component before it goes on that anchor. One that alignment leaves in its place, such as a period, joins the row with a forced alignment where alignment gives the layer its width; elsewhere it begins where the layer ends and widens it, unless something is drawn or placed by hand there; allMasters adds it on every master layer. A component that would make a glyph contain itself is refused → {glyph, base, layers: [ids], shape: index on the addressed layer}",
            has_doc,
            add_component
        )
        .targets(&[K::Layer])
        .context(&["canvas"]),
        cmd!(
            "glyph.addComponentAllMasters",
            "Add Component (all masters)",
            ["Glyph"],
            Some("Cmd+Alt+Shift+C"),
            "{glyph: name, component: name | unicode} glyph.addComponent on every master layer → {glyph, base, layers: [ids], shape: index}",
            has_doc,
            add_component_all_masters
        )
        .targets(&[K::Layer]),
        cmd!(
            "component.setTransform",
            "Set Component Transform",
            [],
            None,
            "{glyph: name, layer?: id, component?: index (default the layer's only component) | components?: [index], x?: number, y?: number, scaleX?: percent, scaleY?: percent, slant?: degrees (rightward, within ±89), rotation?: degrees (counterclockwise, within ±360), scaleStrokes?: percent (0 to 100), matchLayers?: bool, side?: \"foreground\" | \"background\"} sets the values the component Info box shows; scales are not 0 and within ±10,000 %. `scaleStrokes` is how much of the scale the strokes of the glyph take: at 0, as at the start, they keep their thickness, at 100 they are scaled with the component. An aligned component is placed again after a scale, slant or rotation edit, and `x` and `y` in the reply are where it then stands. Position edits are refused on an aligned component (only y when it is aligned horizontally) and every edit on a locked one; with `components` such members are left alone and listed in `skipped`, and the edit is refused when none can take it. `matchLayers: true` makes the same edit, in the same undo step, on every other master, intermediate and alternate layer of the glyph with the same shapes and node types: the same scales, slant, rotation and share for strokes, and a position moved by the same distance; a master or intermediate layer that differs, or whose components cannot take the edit, is left alone and listed in `skipped` → {glyph, layer, component, x, y, scaleX, scaleY, slant, rotation, scaleStrokes, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]} | {glyph, layer, components: [index], matched?, skipped: [{component, base, reason} | {glyph, layer, reason}]}",
            has_doc,
            set_transform
        )
        .targets(&[K::Layer]),
        cmd!(
            "component.setBaseGlyph",
            "Change Component Glyph",
            [],
            None,
            "{glyph: name, layer?: id, component?: index (default the layer's only component) | components?: [index], base: name, side?: \"foreground\" | \"background\"} points the component, or every component of the list, at another glyph; the slots in the shape order, transforms, alignment settings and attachment anchors stay. A base that would make a glyph contain itself is refused → {glyph, layer, component: index | components: [index], base}",
            has_doc,
            set_base_glyph
        )
        .targets(&[K::Layer])
        .context(&["canvas.component"]),
        cmd!(
            "component.move",
            "Move Component",
            [],
            None,
            "{glyph: name, layer?: id, components?: [index] (default every component of the layer), dx?: number = 0, dy?: number = 0, side?: \"foreground\" | \"background\"} moves the components, rounded to the grid; the arrow keys send 1, 10 with Shift and 100 with Cmd. A locked or aligned component refuses the move; one aligned horizontally only takes dy → {glyph, layer, moved: [index]}",
            has_doc,
            move_components
        )
        .targets(&[K::Layer]),
        cmd!(
            "component.setAnchor",
            "Choose Attachment Anchor",
            [],
            None,
            "{glyph: name, layer?: id, component: index | components: [index], anchor: name (\"\" clears it)} chooses which anchor of the glyph before it the component attaches to: the name of one of its own underscore anchors without the underscore (\"top\" for \"_top\"), or that name with a suffix (\"top_viet\", \"top_2\"). With `components` the members that cannot attach by the name are left alone and listed in `skipped`, and the edit is refused when none can → {glyph, layer, component, anchor: name | null} | {glyph, layer, components: [index], anchor, skipped: [{component, base, reason}]}",
            has_doc,
            set_anchor
        )
        .targets(&[K::Layer])
        .context(&["canvas.component"]),
        cmd!(
            "component.enableAutomaticAlignment",
            "Enable Automatic Alignment",
            [],
            None,
            "{glyph: name, layer?: id, components?: [index] (default every component of the layer)} aligns the components again and places them: decided by the layer on a layer of aligned components only, forced on a layer that has paths or another component placed by hand, and for one that the layer's rule leaves in its place, such as a period or a hyphen. Once no component is placed by hand any more, the letters one had kept from being aligned are laid out too; a letter after one still placed by hand keeps its place. A locked component whose alignment is off is refused (unlock it first), and so is a font whose Disable Automatic Alignment setting is on → {glyph, layer, components: [index]}",
            has_doc,
            enable_alignment
        )
        .targets(&[K::Layer])
        .context(&["canvas.component"]),
        cmd!(
            "component.disableAutomaticAlignment",
            "Disable Automatic Alignment",
            [],
            None,
            "{glyph: name, layer?: id, components?: [index] (default every component of the layer)} stops aligning the components; they keep their position and can be moved by hand → {glyph, layer, components: [index]}",
            has_doc,
            disable_alignment
        )
        .targets(&[K::Layer])
        .context(&["canvas.component"]),
        cmd!(
            "component.lock",
            "Lock Component",
            [],
            None,
            "{glyph: name, layer?: id, components?: [index] (default every component of the layer), side?: \"foreground\" | \"background\"} locks the components so nothing moves them; an aligned component is refused (disable its alignment first), and one that is not aligned although its alignment is on, such as a period or a letter beside a component placed by hand, has it turned off. The flag is the one path.lockPath sets → {glyph, layer, components: [index]}",
            has_doc,
            lock
        )
        .targets(&[K::Layer])
        .context(&["canvas.component"]),
        cmd!(
            "component.unlock",
            "Unlock Component",
            [],
            None,
            "{glyph: name, layer?: id, components?: [index] (default every component of the layer), side?: \"foreground\" | \"background\"} unlocks the components → {glyph, layer, components: [index]}",
            has_doc,
            unlock
        )
        .targets(&[K::Layer])
        .context(&["canvas.component"]),
        cmd!(
            query "glyph.listComposites",
            "List Glyphs Using Glyph as Component",
            [],
            None,
            "{glyph: name, recursive?: bool = false, attachments?: bool = false} the glyphs with a component of the glyph, in font order; attachments: true adds the glyphs that use it as a corner, cap, segment component or brush; recursive adds the glyphs that use those (with attachments, in either way), in dependency order → {glyph, composites: [names]}",
            has_doc,
            list_composites
        ),
        cmd!(
            "glyph.setComponents",
            "Edit Components List",
            [],
            None,
            "{glyph: name, layer?: id (default the first master's layer), components: [names] | \"a, b\"} makes the layer's components match the list: a name the list has more often than the layer appends a component as glyph.addComponent does; a name the layer has more often loses its last components. Paths stay → {glyph, layer, components: [names]}",
            has_doc,
            set_components
        )
        .targets(&[K::Layer]),
    ]
}

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

/// The addressed layer: `glyph` and `layer?` (the first master's layer by default).
fn layer_target(p: &Params) -> Result<Targets> {
    Ok(Targets::new(p.command(), p.str("glyph")?, p.opt_str("layer")?.map(str::to_string)))
}

/// [`layer_target`] of a command that works in a background as well: `side?` names it.
fn side_target(p: &Params) -> Result<Targets> {
    let mut t = layer_target(p)?;
    if let Some(side) = p.opt_str("side")? {
        t.side = LayerSide::parse(side).ok_or_else(|| p.bad(format!("`side` must be \"foreground\" or \"background\", got \"{side}\"")))?;
    }
    Ok(t)
}

/// Refuses a command about alignment in a background.
fn aligns_in_front(p: &Params) -> Result<()> {
    if side_target(p)?.side == LayerSide::Background {
        return Err(p.bad("components in a background are not aligned"));
    }
    Ok(())
}

/// One shape index from `key`.
fn opt_index(p: &Params, key: &str) -> Result<Option<usize>> {
    match p.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| p.bad(format!("`{key}` must be a whole number from 0, found {v}"))),
    }
}

/// A list of shape indices from `key`, repeats dropped, at most [`MAX_TARGETS`].
fn opt_indices(p: &Params, key: &str) -> Result<Option<Vec<usize>>> {
    let Some(items) = p.opt_array(key)? else { return Ok(None) };
    if items.len() > MAX_TARGETS {
        return Err(p.bad(format!("`{key}` holds {} entries; at most {MAX_TARGETS} are allowed", items.len())));
    }
    let mut seen = HashSet::with_capacity(items.len());
    let mut out: Vec<usize> = Vec::with_capacity(items.len());
    for v in items {
        let i =
            v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| p.bad(format!("`{key}` must hold whole numbers from 0, found {v}")))?;
        if seen.insert(i) {
            out.push(i);
        }
    }
    Ok(Some(out))
}

/// The components named by `components?` on `layer`, or every component of it. An index that is
/// not a component is an error.
fn component_indices(p: &Params, layer: &Layer) -> Result<Vec<usize>> {
    match opt_indices(p, "components")? {
        Some(list) => {
            if list.is_empty() {
                return Err(p.bad("`components` is empty"));
            }
            for &i in &list {
                check_component(p, "components", layer, i)?;
            }
            Ok(list)
        }
        None => {
            let all: Vec<usize> = layer.shapes.iter().enumerate().filter(|(_, s)| matches!(s, Shape::Component(_))).map(|(i, _)| i).collect();
            if all.is_empty() {
                return Err(p.bad(format!("layer `{}` has no components", layer.id)));
            }
            Ok(all)
        }
    }
}

/// The component named by `component?`, or the layer's only component.
fn one_component(p: &Params, layer: &Layer) -> Result<usize> {
    if let Some(i) = opt_index(p, "component")? {
        check_component(p, "component", layer, i)?;
        return Ok(i);
    }
    let mut it = layer.shapes.iter().enumerate().filter(|(_, s)| matches!(s, Shape::Component(_)));
    match (it.next(), it.next()) {
        (Some((i, _)), None) => Ok(i),
        (None, _) => Err(p.bad(format!("layer `{}` has no components", layer.id))),
        _ => Err(p.bad("the layer has several components: give `component`")),
    }
}

/// The components of a command that takes `component` or `components`, and whether the list was given. A single
/// component refuses an edit it cannot take; a list leaves such members alone ([`skipped_json`]).
fn component_or_list(p: &Params, layer: &Layer) -> Result<(Vec<usize>, bool)> {
    if p.get("components").is_none() {
        return Ok((vec![one_component(p, layer)?], false));
    }
    if p.get("component").is_some() {
        return Err(p.bad("give `component` or `components`, not both"));
    }
    Ok((component_indices(p, layer)?, true))
}

/// The members of a list that could not take the edit: (shape index, reason).
type Skipped = Vec<(usize, String)>;

fn skipped_json(layer: &Layer, skipped: &Skipped) -> Value {
    let one = |(i, reason): &(usize, String)| json!({"component": i, "base": component_at(layer, *i).map(|c| c.glyph.as_str()), "reason": reason});
    Value::Array(skipped.iter().map(one).collect())
}

/// The refusal of a list none of whose members can take the edit.
fn none_taken(p: &Params, skipped: &Skipped) -> crate::EngineError {
    let reason = skipped.first().map_or_else(String::new, |(i, reason)| format!("component {i} {reason}"));
    let more = skipped.len().saturating_sub(1);
    p.bad(if more > 0 { format!("no component can take the edit: {reason} (and {more} more)") } else { reason })
}

fn check_component(p: &Params, key: &str, layer: &Layer, i: usize) -> Result<()> {
    match layer.shapes.get(i) {
        Some(Shape::Component(_)) => Ok(()),
        Some(_) => Err(p.bad(format!("`{key}`: shape {i} is not a component"))),
        None => Err(p.bad(format!(
            "`{key}`: {i} does not resolve: the layer has {} {shapes}",
            layer.shapes.len(),
            shapes = glyphcraft_model::noun(layer.shapes.len(), "shape", "shapes")
        ))),
    }
}

fn component_at(layer: &Layer, i: usize) -> Option<&Component> {
    match layer.shapes.get(i) {
        Some(Shape::Component(c)) => Some(c),
        _ => None,
    }
}

fn component_at_mut(layer: &mut Layer, i: usize) -> Option<&mut Component> {
    match layer.shapes.get_mut(i) {
        Some(Shape::Component(c)) => Some(c),
        _ => None,
    }
}

/// The glyph `key` names: a glyph name first, else a code point some glyph carries.
fn base_glyph(p: &Params, font: &Font, key: &str) -> Result<String> {
    let v = p.get(key).ok_or_else(|| p.bad(format!("`{key}` is required")))?;
    if let Value::String(s) = v
        && font.glyph(s).is_some()
    {
        return Ok(s.clone());
    }
    if let Some(cp) = codepoint(v)
        && let Some(g) = font.glyphs.iter().find(|g| g.unicodes.contains(&cp))
    {
        return Ok(g.name.clone());
    }
    match v {
        Value::String(s) => Err(p.bad(format!("`{key}`: there is no glyph `{s}`"))),
        Value::Number(n) => Err(p.bad(format!("`{key}`: no glyph has the code point {n}"))),
        other => Err(p.bad(format!("`{key}` must be a glyph name or a code point, got {}", kind(other)))),
    }
}

/// Refuses a component of `base` in `glyph` when `base` is `glyph` or contains it.
fn check_no_cycle(p: &Params, index: &ComponentIndex, glyph: &str, base: &str) -> Result<()> {
    if base == glyph || index.users(glyph).iter().any(|u| u == base) {
        return Err(cycle(p, glyph, base));
    }
    Ok(())
}

fn cycle(p: &Params, glyph: &str, base: &str) -> crate::EngineError {
    p.bad(format!("a component of `{base}` in `{glyph}` would make the glyph contain itself"))
}

fn components_error(p: &Params, e: glyphcraft_components::ComponentsError) -> crate::EngineError {
    p.bad(e.to_string())
}

// ── Create Composite ────────────────────────────────────────────────────────────────────────────

fn create_composite(s: &mut Session, v: &Value) -> Result<Value> {
    run_create_composite(s, v, "glyph.createComposite", None)
}

fn create_composite_all_masters(s: &mut Session, v: &Value) -> Result<Value> {
    run_create_composite(s, v, "glyph.createCompositeAllMasters", Some(true))
}

fn run_create_composite(s: &mut Session, v: &Value, id: &'static str, all: Option<bool>) -> Result<Value> {
    let p = Params::new(id, v)?;
    let font = s.doc()?.font.clone();
    let (mut names, single) = match p.opt_glyphs("glyphs", &font)? {
        Some(names) => (names, false),
        None => {
            let name = p.str("glyph")?;
            if font.glyph(name).is_none() {
                return Err(p.bad(format!("there is no glyph `{name}`")));
            }
            (vec![name.to_string()], true)
        }
    };
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let skipped = if single { Vec::new() } else { super::common::skip_locked(&font, &mut names) };
    let all_masters = match all {
        Some(a) => a,
        None => p.bool_or("allMasters", false)?,
    };
    let layer_id = match p.opt_str("layer")? {
        Some(l) if !all_masters => l.to_string(),
        _ => font.default_master()?.id.clone(),
    };
    let data = s.glyph_data()?;
    // Every glyph is built before anything changes, so a refusal leaves the font alone.
    let (mut built, mut left_out) = (Vec::with_capacity(names.len()), Vec::new());
    // The font with the parts as the letters need them: those it lacked, and those that got anchors.
    let mut ready = Font::clone(&font);
    // Characters and syllables are built apart: of the components the font has, in every master.
    let builder = build::Builder::new(&font, build::sources(&data));
    let (characters, names): (Vec<String>, Vec<String>) = names.into_iter().partition(|name| font.glyph(name).is_some_and(|g| builder.knows(g)));
    let mut added = add_missing_parts(&mut ready, &data, &names)?;
    auto_compose(&mut ready, &data, &added)?;
    crate::work::plan(names.len().saturating_add(characters.len()));
    let mut han = compose_characters(&font, &builder, &mut ready, &data, &characters, &mut left_out)?;
    added.extend(han.added);
    for name in &names {
        crate::work::check()?;
        crate::work::advance(1, "composites");
        let g = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        crate::check_unlocked(g)?;
        if !all_masters && !g.layers.iter().any(|l| l.id == layer_id) {
            return Err(p.bad(format!("glyph `{name}` has no layer `{layer_id}`")));
        }
        let by_hand = || g.layers.iter().filter(|l| l.is_master_layer()).flat_map(|l| &l.shapes).any(|s| !matches!(s, Shape::Component(_)));
        if glyphcraft_model::glyphdata::hangul::is_hangul(&g.name, g.unicodes.first().copied()) && by_hand() {
            han.kept.push(name.clone());
            continue;
        }
        match composite_of(&font, &mut ready, &data, name) {
            Ok((parts, composite)) => built.push((name.clone(), parts, composite)),
            // A drawn component of characters, selected along with them, stays as it is.
            Err(_)
                if g.layers.iter().any(|l| l.is_master_layer() && !l.shapes.is_empty())
                    && glyphcraft_model::glyphdata::han_places::is_kept(&g.name, g.unicodes.first().copied()) =>
            {
                han.kept.push(name.clone());
            }
            Err(reason) => left_out.push((name.clone(), reason)),
        }
    }
    if built.is_empty() && han.built.is_empty() && left_out.is_empty() && !han.kept.is_empty() {
        return Err(p.bad("nothing to build: what is drawn or reviewed stays as it is"));
    }
    if let (true, Some((_, reason))) = (built.is_empty() && han.built.is_empty(), left_out.first()) {
        let more = left_out.len().saturating_sub(1);
        return Err(p.bad(if more > 0 { format!("no glyph can be built: {reason} (and {more} more)") } else { reason.clone() }));
    }
    let names: Vec<String> = built.iter().map(|(name, _, _)| name.clone()).collect();
    let first_built: Vec<String> = names.iter().filter(|name| font.glyph(name).is_some_and(|g| blank(g))).cloned().collect();
    let first_master = all_masters || !han.built.is_empty() || font.default_master().is_ok_and(|m| m.id == layer_id);
    let mut names = names;
    names.extend(han.built.iter().map(|(name, _, _)| name.clone()));
    let mut warnings = Vec::new();
    s.edit(if all_masters { "Create Composite (all masters)" } else { "Create Composite" }, |f| {
        let new: Vec<Glyph> = added.iter().filter_map(|part| ready.glyph(part)).map(|g| Glyph::clone(g)).collect();
        insert_by_sort_key(f, &data, new)?;
        // The parts that got anchors.
        let given = ready.glyphs.iter().filter(|g| font.glyph(&g.name).is_some_and(|was| !Arc::ptr_eq(was, g)));
        for from in given {
            for layer in f.glyph_mut(&from.name)?.layers.iter_mut() {
                if let Some(new) = from.layers.iter().find(|l| l.id == layer.id) {
                    layer.anchors.clone_from(&new.anchors);
                }
            }
        }
        for (name, _, composite) in &built {
            let mut g = f.glyph_mut(name)?;
            if g.info != composite.info {
                g.info.clone_from(&composite.info);
            }
            if all_masters {
                for new in composite.layers.iter().filter(|l| l.is_master_layer()) {
                    match g.layers.iter_mut().find(|l| l.id == new.id) {
                        Some(layer) => {
                            replace_all_shapes(layer, &new.shapes);
                            layer.width = new.width;
                        }
                        None => g.layers.push(new.clone()),
                    }
                }
            } else {
                let layer =
                    g.layers.iter_mut().find(|l| l.id == layer_id).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer_id}`")))?;
                let new = composite.layer(&layer.master).ok_or_else(|| p.bad(format!("`{name}` has no composite for master `{}`", layer.master)))?;
                replace_all_shapes(layer, &new.shapes);
                layer.width = new.width;
            }
        }
        for (name, _, composite) in &han.built {
            let mut g = f.glyph_mut(name)?;
            for new in composite.layers.iter().filter(|l| l.is_master_layer()) {
                match g.layers.iter_mut().find(|l| l.id == new.id) {
                    Some(layer) => {
                        replace_all_shapes(layer, &new.shapes);
                        layer.width = new.width;
                    }
                    None => g.layers.push(new.clone()),
                }
            }
        }
        // Bitmaps are drawn from the first master.
        if first_master {
            warnings = super::bitmap_region::reference_composites(f, &names);
        }
        join(f, &data, &first_built)?;
        Ok(())
    })?;
    let out: Vec<Value> = built.iter().chain(&han.built).map(|(name, parts, _)| json!({"glyph": name, "components": parts})).collect();
    let left_out: Vec<Value> = left_out.iter().map(|(name, reason)| json!({"glyph": name, "reason": reason})).collect();
    let mut result = json!({ "glyphs": out, "notComposed": left_out, "skipped": skipped, "kept": han.kept, "parts": added });
    if !warnings.is_empty()
        && let Some(o) = result.as_object_mut()
    {
        o.insert("warnings".into(), json!(warnings));
    }
    Ok(result)
}

/// The characters and syllables of a Create Composite.
struct Characters {
    built: Vec<(String, Vec<String>, Glyph)>,
    /// The components the font lacked.
    added: Vec<String>,
    /// Those that are drawn by hand or reviewed.
    kept: Vec<String>,
}

/// Builds `names`, glyphs whose parts `builder` knows, of what `font` has, adding to `ready` the components it lacks. A
/// component without a drawing that is made of others is built too. Only an empty glyph, or one still To Review that holds
/// components alone, is built.
fn compose_characters(
    font: &Font,
    builder: &build::Builder<'_>,
    ready: &mut Font,
    data: &GlyphData,
    names: &[String],
    left_out: &mut Vec<(String, String)>,
) -> Result<Characters> {
    let mut out = Characters { built: Vec::new(), added: Vec::new(), kept: Vec::new() };
    let mut wanted = Vec::with_capacity(names.len());
    let mut lacking: HashMap<String, Option<u32>> = HashMap::new();
    let mut first: Vec<(String, build::Plan)> = Vec::new();
    // Those that are forms because of their parts.
    let mut forms: HashMap<String, build::Piece> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    for name in names {
        crate::work::check()?;
        let Some(g) = font.glyph(name) else { continue };
        crate::check_unlocked(g)?;
        let shapes = || g.layers.iter().filter(|l| l.is_master_layer()).flat_map(|l| &l.shapes);
        let proposed = g.info.review() == Some(Review::ToReview) && shapes().all(|s| matches!(s, Shape::Component(_)));
        if g.info.review() == Some(Review::Reviewed) || !(proposed || shapes().next().is_none()) {
            out.kept.push(name.clone());
            continue;
        }
        let Some(plan) = builder.plan(g) else { continue };
        if let Some(part) = builder.cycle(name, &plan) {
            left_out.push((name.clone(), format!("a component of `{part}` in `{name}` would make the glyph contain itself")));
            continue;
        }
        let before = builder.first(&plan);
        for piece in plan.pieces.iter().chain(before.iter().flat_map(|(_, inner)| &inner.pieces)) {
            if font.glyph(&piece.glyph).is_none() {
                lacking.insert(piece.glyph.clone(), piece.code_point);
            }
        }
        for (piece, inner) in before {
            // One that is locked, or that the selection builds anyway, is not built for it.
            let open = font.glyph(&piece.glyph).is_none_or(|g| !g.info.locked) && builder.cycle(&piece.glyph, &inner).is_none();
            if open && seen.insert(piece.glyph.clone()) {
                if piece.form.is_some() {
                    forms.insert(piece.glyph.clone(), piece.clone());
                }
                first.push((piece.glyph, inner));
            }
        }
        wanted.push((name.clone(), plan));
    }
    let mut lacking: Vec<(String, Option<u32>)> = lacking.into_iter().collect();
    lacking.sort();
    let new: Vec<Glyph> = lacking.iter().map(|(name, code)| fresh_glyph(ready, data, name, code.as_slice())).collect();
    insert_by_sort_key(ready, data, new)?;
    out.added = lacking.into_iter().map(|(name, _)| name).collect();
    let mut inks = build::Inks::default();
    wanted.retain(|(name, _)| !seen.contains(name));
    let shared = first.len();
    for (at, (name, plan)) in first.into_iter().chain(wanted).enumerate() {
        crate::work::check()?;
        if at >= shared {
            crate::work::advance(1, "characters");
        }
        let Some(mut glyph) = ready.glyph(&name).map(|g| Glyph::clone(g)) else { continue };
        match forms.get(&name).and_then(|piece| super::component_forms::derived(ready, builder, &mut inks, data, piece, &plan)) {
            Some(made) => glyph = made,
            None => builder.compose(ready, &mut inks, &mut glyph, &plan),
        }
        if at < shared {
            // What holds it is placed by its drawing.
            *ready.glyph_mut(&name)? = glyph.clone();
        }
        if font.glyph(&name).is_some() {
            out.built.push((name, plan.pieces.into_iter().map(|p| p.glyph).collect(), glyph));
        }
    }
    Ok(out)
}

/// The parts of the glyph `name` and the glyph built of them, or why it can't be built. `ready` is `font` with the parts as the
/// letters need them.
fn composite_of(font: &Font, ready: &mut Font, data: &GlyphData, name: &str) -> std::result::Result<(Vec<String>, Glyph), String> {
    let parts = compose::components_for(ready, data, name)
        .map_err(|e| e.to_string())?
        .or_else(|| compose::twin_of(font, data, name).map(|twin| vec![twin]))
        .ok_or_else(|| format!("no components are known for `{name}`: add its components yourself"))?;
    first_places::ready_parts(ready, data, name, &parts).map_err(|e| e.to_string())?;
    let composite = compose::composite_glyph(ready, data, name, &parts).map_err(|e| e.to_string())?;
    Ok((parts, composite))
}

/// Puts `shapes` in place of every shape of `layer`. None of them is one of those before, so what was on these goes at the end of
/// the edit, or becomes a number.
fn replace_all_shapes(layer: &mut Layer, shapes: &[Shape]) {
    layer.shapes = shapes.iter().map(|shape| shape.clone().anew()).collect();
}

// ── Add Component ───────────────────────────────────────────────────────────────────────────────

fn add_component(s: &mut Session, v: &Value) -> Result<Value> {
    run_add_component(s, v, "glyph.addComponent", None)
}

fn add_component_all_masters(s: &mut Session, v: &Value) -> Result<Value> {
    run_add_component(s, v, "glyph.addComponentAllMasters", Some(true))
}

fn run_add_component(s: &mut Session, v: &Value, id: &'static str, all: Option<bool>) -> Result<Value> {
    let p = Params::new(id, v)?;
    let t = layer_target(&p)?;
    let all_masters = match all {
        Some(a) => a,
        None => p.bool_or("allMasters", false)?,
    };
    let font = s.doc()?.font.clone();
    let mut behind = side_target(&p)?;
    if behind.side == LayerSide::Background || behind.resolve(&font)?.layer.is_background_layer() {
        behind.layer = Some(behind.resolve(&font)?.layer.id.clone());
        return add_behind(s, &p, &font, &behind, all_masters);
    }
    let base = base_glyph(&p, &font, "component")?;
    check_no_cycle(&p, &ComponentIndex::new(&font), &t.glyph, &base)?;
    let addressed = t.resolve(&font)?.layer.id.clone();
    let label = if all_masters { "Add Component (all masters)" } else { "Add Component" };
    let data = s.glyph_data()?;
    let thinned = build::thins_little(font.glyph(&t.glyph).and_then(|g| glyph_script(g, Some(&data))).as_deref());
    let (layers, shape) = s.edit(label, |f| {
        let mut changed = Vec::new();
        let mut shape = None;
        if all_masters {
            // The checks of the addressed layer (glyph lock, layer) run first.
            t.edit_layer(f, |_| Ok(()))?;
            let mut g = f.glyph_mut(&t.glyph)?;
            for layer in g.layers.iter_mut().filter(|l| l.is_master_layer()) {
                let i = append(&p, layer, &base)?;
                thin(layer, i, thinned);
                if layer.id == addressed {
                    shape = Some(i);
                }
                changed.push(layer.id.clone());
            }
        } else {
            t.edit_layer(f, |layer| {
                let i = append(&p, layer, &base)?;
                thin(layer, i, thinned);
                shape = Some(i);
                changed.push(layer.id.clone());
                Ok(())
            })?;
        }
        stand_on_anchors(f, &data, &t.glyph, &changed)?;
        for id in &changed {
            let last = f.glyph(&t.glyph).and_then(|g| g.layers.iter().find(|l| l.id == *id)).and_then(|l| l.shapes.len().checked_sub(1));
            if let Some(last) = last {
                set_side_by_side(f, &data, &t.glyph, id, last)?;
            }
        }
        Ok((changed, shape))
    })?;
    Ok(json!({ "glyph": t.glyph, "base": base, "layers": layers, "shape": shape }))
}

/// Puts glyphs into a background, or into a layer that is one: the first with its zero point at `at`, each further one beside
/// the one before by its width and the kerning, and nothing aligns them. A glyph that would contain itself goes in as paths.
fn add_behind(s: &mut Session, p: &Params, font: &Font, t: &Targets, all_masters: bool) -> Result<Value> {
    let bases: Vec<String> = match p.opt_array("components")? {
        Some(list) if list.len() > MAX_TARGETS => return Err(p.bad(format!("`components` holds at most {MAX_TARGETS} glyphs"))),
        Some(list) => list
            .iter()
            .map(|one| one.as_str().filter(|name| font.glyph(name).is_some()).map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| p.bad("`components` must hold names of glyphs of the font"))?,
        None => vec![base_glyph(p, font, "component")?],
    };
    if bases.is_empty() {
        return Err(p.bad("`components` is empty"));
    }
    let at = match p.opt_array("at")? {
        Some(at) => match (at.first().and_then(Value::as_f64), at.get(1).and_then(Value::as_f64)) {
            (Some(x), Some(y)) if in_range(x) && in_range(y) => (x, y),
            _ => return Err(p.bad(format!("`at` must be [x, y] within ±{MAX_COORDINATE}"))),
        },
        None => (0.0, 0.0),
    };
    let after = p.opt_str("after")?.map(str::to_owned);
    let resolved = t.resolve(font)?;
    let addressed = resolved.layer;
    let drawings: Vec<&Layer> = if all_masters { resolved.glyph.layers.iter().filter(|l| l.is_master_layer()).collect() } else { vec![addressed] };
    let index = ComponentIndex::new(font);
    let within: HashSet<String> = index.dependents([t.glyph.as_str()]).into_iter().collect();
    let kerning = KernIndex::new(font);
    let mut added: Vec<(String, Vec<Shape>)> = Vec::new();
    let mut end = at.0;
    // Of each glyph on the addressed layer: how many shapes it is, and where the next would stand.
    let mut placed: Vec<(usize, f64)> = Vec::new();
    let mut held = 0usize;
    for layer in drawings {
        let (mut x, mut before, mut shapes) = (at.0, after.as_deref(), Vec::new());
        for base in &bases {
            let from = shapes.len();
            let glyph = font.glyph(base).ok_or_else(|| p.bad(format!("there is no glyph `{base}`")))?;
            let drawn = glyph.layers.iter().find(|l| l.id == layer.master).or_else(|| glyph.layers.first());
            let Some(drawn) = drawn else { return Err(p.bad(format!("glyph `{base}` has no drawing"))) };
            if let Some(before) = before
                && let Ok(Some(pair)) = kerning.lookup(Direction::Ltr, &layer.master, before, base)
            {
                x += pair.value;
            }
            if !in_range(x) {
                return Err(p.bad(format!("the glyphs would reach beyond ±{MAX_COORDINATE}")));
            }
            if *base == t.glyph || within.contains(base) {
                let paths = decompose_with_pens(font, drawn, &drawn.shapes, |_| true).map_err(|m| p.bad(m))?;
                for mut shape in paths {
                    if let Shape::Path(path) = &mut shape {
                        for node in &mut path.nodes {
                            node.x += x;
                            node.y += at.1;
                        }
                    }
                    shapes.push(shape);
                }
            } else {
                let mut part = Component::new(base, x, at.1);
                part.info.alignment = Alignment::Disabled;
                shapes.push(Shape::Component(part));
            }
            held = held.saturating_add(shapes.len().saturating_sub(from));
            if held > MAX_TARGETS {
                return Err(p.bad(format!("that is more than {MAX_TARGETS} shapes")));
            }
            x += drawn.width;
            before = Some(base);
            if layer.id == addressed.id {
                placed.push((shapes.len().saturating_sub(from), x));
            }
        }
        if layer.id == addressed.id {
            end = x;
        }
        added.push((layer.id.clone(), shapes));
    }
    let (layers, numbers) = s.edit("Add Component", |f| {
        let mut changed = Vec::new();
        let mut numbers = Vec::new();
        for (id, shapes) in &added {
            let mut one = t.clone();
            one.layer = Some(id.clone());
            one.edit_side(f, |layer| {
                let from = layer.shapes.len();
                if from.saturating_add(shapes.len()) > MAX_LAYER_COMPONENTS {
                    return Err(p.bad(format!("layer `{id}` would hold more than {MAX_LAYER_COMPONENTS} shapes")));
                }
                layer.shapes.extend(shapes.iter().cloned());
                if t.layer.as_ref() == Some(id) {
                    numbers = (from..layer.shapes.len()).collect();
                }
                Ok(())
            })?;
            changed.push(id.clone());
        }
        Ok((changed, numbers))
    })?;
    Ok(
        json!({ "glyph": t.glyph, "base": bases.first(), "layers": layers, "shape": numbers.first(), "shapes": numbers, "end": end, "placed": placed }),
    )
}

/// Appends a component of `base` at offset zero; its shape index.
fn append(p: &Params, layer: &mut Layer, base: &str) -> Result<usize> {
    let count = layer.shapes.iter().filter(|s| matches!(s, Shape::Component(_))).count();
    if count >= MAX_LAYER_COMPONENTS {
        return Err(p.bad(format!("layer `{}` already holds {MAX_LAYER_COMPONENTS} components", layer.id)));
    }
    layer.shapes.push(Shape::Component(Component::new(base, 0.0, 0.0)));
    Ok(layer.shapes.len().saturating_sub(1))
}

/// Gives the component added at `shape` the share of its scale that the strokes of Han and Hangul take.
fn thin(layer: &mut Layer, shape: usize, thinned: bool) {
    if thinned && let Some(Shape::Component(c)) = layer.shapes.get_mut(shape) {
        c.state_scale_strokes(build::SCALE_STROKES);
    }
}

/// Puts the component that stands last on each of `layers` where its anchors belong, on what each layer holds before it. One
/// that attaches to nothing keeps its place.
fn stand_on_anchors(f: &mut Font, data: &GlyphData, glyph: &str, layers: &[String]) -> Result<()> {
    for id in layers {
        let last = f.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == *id)).and_then(|l| l.shapes.len().checked_sub(1));
        // What the layer lacks for the layout is said when alignment runs after the edit.
        let Some((shape, at)) = last.and_then(|i| Some((i, align::anchored_place(f, data, glyph, id, i).ok()??))) else { continue };
        let mut g = f.glyph_mut(glyph)?;
        if let Some(layer) = g.layers.iter_mut().find(|l| l.id == *id)
            && let Some(Shape::Component(c)) = layer.shapes.get_mut(shape)
        {
            c.transform = Transform::translate(at.x, at.y);
        }
    }
    Ok(())
}

/// Sets the components of a layer from shape index `from` on, just added, beside what was there, where automatic alignment
/// does not ([`align::beside_the_rest`]).
fn set_side_by_side(f: &mut Font, data: &GlyphData, glyph: &str, layer: &str, from: usize) -> Result<()> {
    let placed = f.glyph(glyph).and_then(|g| {
        let l = g.layers.iter().find(|l| l.id == layer)?;
        align::beside_the_rest(f, data, g, l, from)
    });
    let Some(placed) = placed else { return Ok(()) };
    let mut g = f.glyph_mut(glyph)?;
    if let Some(slot) = g.layers.iter_mut().find(|l| l.id == layer) {
        *slot = placed;
    }
    Ok(())
}

// ── Transform ───────────────────────────────────────────────────────────────────────────────────

/// A transform as the Info box shows it: position, scale, rotation in degrees and slant in
/// degrees, in the model's order (translate · slant · rotate · scale).
type Fields = ((f64, f64), (f64, f64), f64, (f64, f64));

/// The Info box values of `t`; `None` for a matrix that is singular or cannot be split.
fn fields_of(t: &Transform) -> Option<Fields> {
    match *t {
        Transform::Decomposed { pos, scale, angle, slant } => Some((pos, scale, angle, slant)),
        Transform::Matrix(m) => split_matrix(m),
    }
}

/// Whether `params` of `component.setTransform` flip one of the components of `layer` they name, or turn it by a quarter or more
/// of them. The numbers say how it is to stand, so what it has now counts too.
pub fn turns_over(layer: &Layer, params: &serde_json::Map<String, Value>) -> bool {
    const NEAR: f64 = 1e-6;
    let number = |key: &str| params.get(key).and_then(Value::as_f64);
    let listed = params.get("components").and_then(Value::as_array).into_iter().flatten();
    let named: HashSet<u64> = params.get("component").into_iter().chain(listed).filter_map(Value::as_u64).collect();
    let turned = |c: &Component| {
        let Some((_, (sx, sy), angle, _)) = fields_of(&c.transform) else { return false };
        let flips = |key: &str, now: f64| number(key).is_some_and(|to| (to < 0.0) != (now < 0.0));
        let quarters = number("rotation").map_or(0.0, |to| (to - angle) / 90.0);
        let whole = quarters.round();
        flips("scaleX", sx) || flips("scaleY", sy) || ((quarters - whole).abs() < NEAR && whole % 4.0 != 0.0)
    };
    // Without a place it is about the only component.
    let about = |i: u64| named.is_empty() || named.contains(&i);
    (0_u64..).zip(&layer.shapes).any(|(i, shape)| matches!(shape, Shape::Component(c) if about(i) && turned(c)))
}

/// Splits a matrix into translate · slant · rotate · scale with a horizontal slant only. The
/// linear part `M = K · R · S` with `K = [[1, k], [0, 1]]` holds exactly when the columns of
/// `K⁻¹ · M` are orthogonal, a quadratic in `k`; of its roots the gentlest slant that gives the
/// matrix back is taken. A mirror is a negative horizontal scale rather than a turn by 180°.
fn split_matrix([a, b, c, d, dx, dy]: [f64; 6]) -> Option<Fields> {
    if ![a, b, c, d, dx, dy].iter().all(|v| v.is_finite()) {
        return None;
    }
    if b == 0.0 && c == 0.0 {
        return (a.abs() > TINY && d.abs() > TINY).then_some(((dx, dy), (a, d), 0.0, (0.0, 0.0)));
    }
    // (a − k·b)(c − k·d) + b·d = 0, that is b·d·k² − (a·d + b·c)·k + (a·c + b·d) = 0.
    let (qa, qb, qc) = (b * d, -(a * d + b * c), a * c + b * d);
    let mut candidates = vec![0.0];
    if qa.abs() > TINY {
        let disc = qb * qb - 4.0 * qa * qc;
        if disc >= 0.0 {
            let r = disc.sqrt();
            candidates.push((-qb + r) / (2.0 * qa));
            candidates.push((-qb - r) / (2.0 * qa));
        }
    } else if qb.abs() > TINY {
        candidates.push(-qc / qb);
    }
    let magnitude = [a, b, c, d].iter().fold(1.0f64, |m, v| m.max(v.abs()));
    let mut best: Option<(f64, Fields)> = None;
    for k in candidates.into_iter().filter(|k| k.is_finite()) {
        let (n00, n01, n10, n11) = (a - k * b, c - k * d, b, d);
        let sx = n00.hypot(n10);
        if sx < TINY {
            continue;
        }
        let angle = n10.atan2(n00);
        let sy = -angle.sin() * n01 + angle.cos() * n11;
        let mut f: Fields = ((dx, dy), (sx, sy), angle.to_degrees(), (k.atan().to_degrees(), 0.0));
        if (f.2.abs() - 180.0).abs() < 1e-9 && sy < 0.0 {
            f = (f.0, (-sx, -sy), 0.0, f.3);
        }
        let back = Transform::Decomposed { pos: f.0, scale: f.1, angle: f.2, slant: f.3 }.affine().as_coeffs();
        let same = back.iter().zip([a, b, c, d]).all(|(p, q)| (p - q).abs() <= 1e-9 * magnitude);
        if same && best.as_ref().is_none_or(|(bk, _)| k.abs() < bk.abs()) {
            best = Some((k, f));
        }
    }
    best.map(|(_, f)| f)
}

/// The values `component.setTransform` sets.
#[derive(Clone, Copy)]
struct TransformEdit {
    x: Option<f64>,
    y: Option<f64>,
    scale_x: Option<f64>,
    scale_y: Option<f64>,
    slant: Option<f64>,
    rotation: Option<f64>,
    scale_strokes: Option<f64>,
}

impl TransformEdit {
    fn read(p: &Params) -> Result<Self> {
        let x = p.opt_f64("x")?;
        let y = p.opt_f64("y")?;
        let scale_x = p.opt_f64("scaleX")?;
        let scale_y = p.opt_f64("scaleY")?;
        let slant = p.opt_f64("slant")?;
        let rotation = p.opt_f64("rotation")?;
        let scale_strokes = p.opt_f64("scaleStrokes")?;
        if [x, y, scale_x, scale_y, slant, rotation, scale_strokes].iter().all(Option::is_none) {
            return Err(p.bad("give at least one of `x`, `y`, `scaleX`, `scaleY`, `slant`, `rotation`, `scaleStrokes`"));
        }
        if scale_strokes.is_some_and(|v| !(0.0..=100.0).contains(&v)) {
            return Err(p.bad("`scaleStrokes` must be from 0 to 100 %"));
        }
        for (key, v) in [("x", x), ("y", y)] {
            if let Some(v) = v
                && !in_range(v)
            {
                return Err(p.bad(format!("`{key}` must be within ±{MAX_COORDINATE}")));
            }
        }
        for (key, v) in [("scaleX", scale_x), ("scaleY", scale_y)] {
            if let Some(v) = v
                && (v == 0.0 || v.abs() > MAX_SCALE_PERCENT)
            {
                return Err(p.bad(format!("`{key}` must not be 0 and must be within ±{MAX_SCALE_PERCENT} %")));
            }
        }
        if slant.is_some_and(|v| v.abs() > MAX_SLANT) {
            return Err(p.bad(format!("`slant` must be within ±{MAX_SLANT}°")));
        }
        if rotation.is_some_and(|v| v.abs() > MAX_ROTATION) {
            return Err(p.bad(format!("`rotation` must be within ±{MAX_ROTATION}°")));
        }
        Ok(Self { x, y, scale_x, scale_y, slant, rotation, scale_strokes })
    }

    /// The same edit for the component of another layer, where the position moves as far as it did from `was` to `now`.
    fn by_distance(&self, was: &Transform, now: &Transform, c: &Component) -> Self {
        let [.., from_x, from_y] = was.affine().as_coeffs();
        let [.., to_x, to_y] = now.affine().as_coeffs();
        let [.., x, y] = c.affine().as_coeffs();
        Self { x: self.x.map(|_| x + to_x - from_x), y: self.y.map(|_| y + to_y - from_y), ..*self }
    }

    /// The transform of `c` with the values set, positions rounded to `step`; or why `c`, aligned as `mode`, cannot
    /// take them.
    fn apply(&self, c: &Component, mode: Option<AlignMode>, step: f64) -> std::result::Result<Transform, String> {
        if c.info.locked {
            return Err("is locked: unlock it to change its transform".into());
        }
        match mode {
            Some(AlignMode::Horizontal) if self.x.is_some() => {
                return Err("is aligned horizontally: only `y` can be set; disable its automatic alignment to place it by hand".into());
            }
            Some(AlignMode::Full) if self.x.is_some() || self.y.is_some() => {
                return Err("is aligned automatically: disable its automatic alignment to place it by hand".into());
            }
            _ => {}
        }
        let x = self.x.map(|v| round_to_grid(v, step));
        let y = self.y.map(|v| round_to_grid(v, step));
        let only_position = [self.scale_x, self.scale_y, self.slant, self.rotation].iter().all(Option::is_none);
        Ok(match (c.transform, only_position) {
            // A position edit keeps a matrix a matrix.
            (Transform::Matrix([a, b, c, d, mx, my]), true) => Transform::Matrix([a, b, c, d, x.unwrap_or(mx), y.unwrap_or(my)]),
            (other, _) => {
                let ((px, py), (sx, sy), angle, (kx, ky)) =
                    fields_of(&other).ok_or("has a transform that cannot be shown as position, scale, slant and rotation")?;
                Transform::Decomposed {
                    pos: (x.unwrap_or(px), y.unwrap_or(py)),
                    scale: (self.scale_x.map_or(sx, |v| v / 100.0), self.scale_y.map_or(sy, |v| v / 100.0)),
                    angle: self.rotation.unwrap_or(angle),
                    slant: (self.slant.unwrap_or(kx), ky),
                }
            }
        })
    }
}

fn set_transform(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("component.setTransform", v)?;
    let t = side_target(&p)?;
    let font = s.doc()?.font.clone();
    let r = t.resolve(&font)?;
    let seen = on_side(r.layer, t.side);
    let (list, many) = component_or_list(&p, &seen)?;
    let edit = TransformEdit::read(&p)?;
    let step = grid(&font);
    let data = s.glyph_data()?;
    let modes: HashMap<usize, AlignMode> = if t.side == LayerSide::Foreground {
        align::aligned_components(&font, &data, r.glyph, r.layer).into_iter().collect()
    } else {
        HashMap::new()
    };
    let mut skipped = Skipped::new();
    let mut next: HashMap<usize, Transform> = HashMap::new();
    for &i in &list {
        let Some(c) = component_at(&seen, i) else { continue };
        match edit.apply(c, modes.get(&i).copied(), step) {
            Ok(t) if within(&t) => {
                next.insert(i, t);
            }
            Ok(_) => return Err(p.bad("the resulting transform is out of range")),
            Err(reason) => skipped.push((i, reason)),
        }
    }
    if next.is_empty() {
        return Err(none_taken(&p, &skipped));
    }
    let mut plan = if t.side == LayerSide::Foreground { Plan::of(&font, &p, &t)? } else { None };
    let on_layer = |layer: &Layer| matching_transforms(&font, &data, r.glyph, &seen, layer, &edit, &next, step);
    if let Some(plan) = &mut plan {
        plan.leave_out(&font, |layer| on_layer(layer).err());
    }
    let others: Vec<(Targets, HashMap<usize, Transform>)> = plan
        .iter()
        .flat_map(|plan| plan.targets(&t).into_iter().zip(plan.layers(&font)))
        .filter_map(|(at, layer)| Some((at, on_layer(layer).ok()?)))
        .collect();
    s.edit("Set Component Transform", |f| {
        for (at, transforms) in std::iter::once((&t, &next)).chain(others.iter().map(|(at, transforms)| (at, transforms))) {
            at.edit_side(f, |layer| {
                for (&i, transform) in transforms {
                    let Some(c) = component_at_mut(layer, i) else { continue };
                    if c.transform != *transform {
                        c.transform = *transform;
                    }
                    if let Some(percent) = edit.scale_strokes.filter(|percent| *percent != shown_share(&font, c)) {
                        // Without a value strokes take 0 and outlines 100: it is stored where either would differ.
                        let (strokes, outlines) = (has_strokes(&font, &c.glyph), has_outlines(&font, &c.glyph));
                        if (percent == 0.0 && !outlines) || (percent == 100.0 && !strokes) {
                            c.set_scale_strokes(0.0);
                        } else {
                            c.state_scale_strokes(percent);
                        }
                    }
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    if many {
        let changed: Vec<usize> = list.iter().copied().filter(|i| next.contains_key(i)).collect();
        let mut left = skipped_json(&seen, &skipped);
        let mut out = with_matched(json!({"glyph": t.glyph, "layer": r.layer.id, "components": changed}), plan);
        if let Some(out) = out.as_object_mut() {
            if let (Some(list), Some(Value::Array(layers))) = (left.as_array_mut(), out.remove("skipped")) {
                list.extend(layers);
            }
            out.insert("skipped".into(), left);
        }
        return Ok(out);
    }
    let (i, mut transform) = next.iter().next().map(|(i, t)| (*i, *t)).ok_or_else(|| p.bad("the layer has no components"))?;
    // The engine places an aligned component again when the command is over: reply with that place. A layer that cannot be aligned is left as the edit made it, and the edit stands.
    let edited = s.doc()?.font.clone();
    let scale_strokes = t.resolve(&edited)?.layer.shapes.get(i).map(|s| if let Shape::Component(c) = s { shown_share(&edited, c) } else { 0.0 });
    if !std::sync::Arc::ptr_eq(&font, &edited)
        && let Some(layer) = realigned(&edited, &data, &t.glyph, &r.layer.id)
        && let Some(Shape::Component(c)) = layer.shapes.get(i)
    {
        transform = c.transform;
    }
    let ((px, py), (sx, sy), angle, (kx, _)) = fields_of(&transform).unwrap_or(((0.0, 0.0), (1.0, 1.0), 0.0, (0.0, 0.0)));
    let reply = json!({
        "glyph": t.glyph,
        "layer": r.layer.id,
        "component": i,
        "x": px,
        "y": py,
        "scaleX": sx * 100.0,
        "scaleY": sy * 100.0,
        "slant": kx,
        "rotation": angle,
        "scaleStrokes": scale_strokes,
    });
    Ok(with_matched(reply, plan))
}

/// The share of its scale the field of `c` shows: the stated one, else what its drawing takes.
pub(super) fn shown_share(font: &Font, c: &Component) -> f64 {
    let unstated = if !has_strokes(font, &c.glyph) && has_outlines(font, &c.glyph) { 100.0 } else { 0.0 };
    c.stated_scale_strokes().unwrap_or(unstated)
}

/// Whether every number of a placement is in range.
fn within(t: &Transform) -> bool {
    t.numbers().iter().all(|v| in_range(*v)) && t.affine().as_coeffs().iter().all(|v| in_range(*v))
}

/// What `edit` makes of the components of `glyph`'s layer `layer` when it gives those of `edited` the transforms `next`; or why one of
/// them cannot take it.
#[allow(clippy::too_many_arguments)]
fn matching_transforms(
    font: &Font,
    data: &GlyphData,
    glyph: &Glyph,
    edited: &Layer,
    layer: &Layer,
    edit: &TransformEdit,
    next: &HashMap<usize, Transform>,
    step: f64,
) -> std::result::Result<HashMap<usize, Transform>, String> {
    let modes: HashMap<usize, AlignMode> = align::aligned_components(font, data, glyph, layer).into_iter().collect();
    let mut out = HashMap::new();
    for (&i, now) in next {
        let (Some(was), Some(c)) = (component_at(edited, i), component_at(layer, i)) else {
            return Err(format!("shape {i} is not a component"));
        };
        let transform =
            edit.by_distance(&was.transform, now, c).apply(c, modes.get(&i).copied(), step).map_err(|reason| format!("component {i} {reason}"))?;
        if !within(&transform) {
            return Err(format!("the transform of component {i} would be out of range"));
        }
        out.insert(i, transform);
    }
    Ok(out)
}

// ── Base glyph ──────────────────────────────────────────────────────────────────────────────────

fn set_base_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("component.setBaseGlyph", v)?;
    let t = side_target(&p)?;
    let font = s.doc()?.font.clone();
    let r = t.resolve(&font)?;
    let (list, many) = component_or_list(&p, &*on_side(r.layer, t.side))?;
    let base = p.str("base")?;
    if font.glyph(base).is_none() {
        return Err(p.bad(format!("`base`: there is no glyph `{base}`")));
    }
    check_no_cycle(&p, &ComponentIndex::new(&font), &t.glyph, base)?;
    let layer_id = r.layer.id.clone();
    s.edit("Change Component Glyph", |f| {
        t.edit_side(f, |layer| {
            for &i in &list {
                if let Some(c) = component_at_mut(layer, i)
                    && c.glyph != base
                {
                    c.glyph = base.to_string();
                }
            }
            Ok(())
        })
    })?;
    if many {
        return Ok(json!({ "glyph": t.glyph, "layer": layer_id, "components": list, "base": base }));
    }
    Ok(json!({ "glyph": t.glyph, "layer": layer_id, "component": list.first(), "base": base }))
}

// ── Move ────────────────────────────────────────────────────────────────────────────────────────

fn move_components(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("component.move", v)?;
    let t = side_target(&p)?;
    let dx = p.opt_f64("dx")?.unwrap_or(0.0);
    let dy = p.opt_f64("dy")?.unwrap_or(0.0);
    if !in_range(dx) || !in_range(dy) {
        return Err(p.bad(format!("`dx` and `dy` must be within ±{MAX_COORDINATE}")));
    }
    let font = s.doc()?.font.clone();
    let r = t.resolve(&font)?;
    let seen = on_side(r.layer, t.side);
    let list = component_indices(&p, &seen)?;
    let data = s.glyph_data()?;
    // Read once for the layer: a layer may hold tens of thousands of components.
    let modes: HashMap<usize, AlignMode> = if t.side == LayerSide::Foreground {
        align::aligned_components(&font, &data, r.glyph, r.layer).into_iter().collect()
    } else {
        HashMap::new()
    };
    // (index, dx, dy) for each component, after the lock and alignment rules.
    let mut moves = Vec::with_capacity(list.len());
    for &i in &list {
        if component_at(&seen, i).is_some_and(|c| c.info.locked) {
            return Err(p.bad(format!("component {i} is locked: unlock it to move it")));
        }
        match modes.get(&i) {
            None => moves.push((i, dx, dy)),
            Some(AlignMode::Horizontal) => {
                if dy == 0.0 && dx != 0.0 {
                    return Err(p.bad(format!("component {i} is aligned horizontally: it moves only up and down")));
                }
                moves.push((i, 0.0, dy));
            }
            Some(AlignMode::Full) => {
                return Err(p.bad(format!("component {i} is aligned automatically: disable its automatic alignment to move it")));
            }
        }
    }
    let step = grid(&font);
    let layer_id = r.layer.id.clone();
    s.edit("Move Component", |f| {
        t.edit_side(f, |layer| {
            for &(i, dx, dy) in &moves {
                let Some(c) = component_at_mut(layer, i) else { continue };
                let (x, y) = match &mut c.transform {
                    Transform::Matrix([.., x, y]) => (x, y),
                    Transform::Decomposed { pos, .. } => (&mut pos.0, &mut pos.1),
                };
                let (nx, ny) = (round_to_grid(*x + dx, step), round_to_grid(*y + dy, step));
                if !in_range(nx) || !in_range(ny) {
                    return Err(p.bad(format!("component {i} would move beyond ±{MAX_COORDINATE}")));
                }
                (*x, *y) = (nx, ny);
            }
            Ok(())
        })
    })?;
    let moved: Vec<usize> = moves.iter().map(|m| m.0).collect();
    Ok(json!({ "glyph": t.glyph, "layer": layer_id, "moved": moved }))
}

// ── Attachment anchor ───────────────────────────────────────────────────────────────────────────

/// Why the component cannot attach by the anchor `name`; `None` when it can: the name of one of its own underscore
/// anchors without the underscore, or that name with a suffix. A flipped component's anchors have the names its flips
/// give them.
pub(super) fn anchor_refusal(p: &Params, font: &Font, data: &GlyphData, layer: &Layer, c: &Component, name: &str) -> Result<Option<String>> {
    // The base layer the component draws and attaches by, as propagation picks it.
    let Some(base) = font.glyph(&c.glyph) else { return Ok(Some(format!("the component's glyph `{}` does not exist", c.glyph))) };
    let Some(from) = base_layer(font, base, layer, c) else {
        return Ok(Some(format!("glyph `{}` has no layer for master `{}`", c.glyph, layer.master)));
    };
    let own = effective_anchors_with(font, Some(data), &c.glyph, &from.id).map_err(|e| components_error(p, e))?;
    let own: Vec<String> = own.iter().map(|a| align::placed_anchor_name(c, &a.name)).collect();
    let plain: Vec<&str> = own.iter().filter_map(|n| n.strip_prefix('_')).filter(|n| !n.is_empty()).collect();
    let fits = plain.iter().any(|base| name == *base || name.strip_prefix(base).is_some_and(|rest| rest.len() > 1 && rest.starts_with('_')));
    Ok(match (fits, plain.is_empty()) {
        (true, _) => None,
        (false, true) => Some(format!("`{}` has no attachment anchors (names starting with an underscore)", c.glyph)),
        (false, false) => Some(format!("`{name}` is not an anchor `{}` attaches to; it attaches to {}", c.glyph, plain.join(", "))),
    })
}

fn set_anchor(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("component.setAnchor", v)?;
    aligns_in_front(&p)?;
    let t = layer_target(&p)?;
    let font = s.doc()?.font.clone();
    let r = t.resolve(&font)?;
    if p.get("component").is_none() && p.get("components").is_none() {
        return Err(p.bad("`component` or `components` is required"));
    }
    let (mut list, many) = component_or_list(&p, r.layer)?;
    let name = p.str("anchor")?;
    let mut skipped = Skipped::new();
    let anchor = if name.is_empty() {
        None
    } else {
        if name.len() > MAX_ANCHOR_NAME_LEN || name.chars().any(char::is_control) {
            return Err(p.bad(format!("`anchor` must be at most {MAX_ANCHOR_NAME_LEN} bytes without control characters")));
        }
        let data = s.glyph_data()?;
        let mut taken = Vec::with_capacity(list.len());
        for &i in &list {
            let Some(c) = component_at(r.layer, i) else { continue };
            match anchor_refusal(&p, &font, &data, r.layer, c, name)? {
                None => taken.push(i),
                Some(reason) if many => skipped.push((i, reason)),
                Some(reason) => return Err(p.bad(reason)),
            }
        }
        if taken.is_empty() {
            return Err(none_taken(&p, &skipped));
        }
        list = taken;
        Some(name.to_string())
    };
    let layer_id = r.layer.id.clone();
    s.edit("Choose Attachment Anchor", |f| {
        t.edit_layer(f, |layer| {
            for &i in &list {
                if let Some(c) = component_at_mut(layer, i)
                    && c.info.anchor != anchor
                {
                    c.info.anchor = anchor.clone();
                }
            }
            Ok(())
        })
    })?;
    if many {
        return Ok(json!({ "glyph": t.glyph, "layer": layer_id, "components": list, "anchor": anchor, "skipped": skipped_json(r.layer, &skipped) }));
    }
    Ok(json!({ "glyph": t.glyph, "layer": layer_id, "component": list.first(), "anchor": anchor }))
}

// ── Alignment and locks ─────────────────────────────────────────────────────────────────────────

fn enable_alignment(s: &mut Session, v: &Value) -> Result<Value> {
    set_flags(s, v, "component.enableAutomaticAlignment", "Enable Automatic Alignment", Flag::Align(true))
}

fn disable_alignment(s: &mut Session, v: &Value) -> Result<Value> {
    set_flags(s, v, "component.disableAutomaticAlignment", "Disable Automatic Alignment", Flag::Align(false))
}

fn lock(s: &mut Session, v: &Value) -> Result<Value> {
    set_flags(s, v, "component.lock", "Lock Component", Flag::Lock(true))
}

fn unlock(s: &mut Session, v: &Value) -> Result<Value> {
    set_flags(s, v, "component.unlock", "Unlock Component", Flag::Lock(false))
}

#[derive(Clone, Copy)]
enum Flag {
    Align(bool),
    Lock(bool),
}

fn set_flags(s: &mut Session, v: &Value, id: &'static str, label: &str, flag: Flag) -> Result<Value> {
    let p = Params::new(id, v)?;
    let t = side_target(&p)?;
    if let Flag::Align(_) = flag {
        aligns_in_front(&p)?;
    }
    let font = s.doc()?.font.clone();
    let r = t.resolve(&font)?;
    let seen = on_side(r.layer, t.side);
    let list = component_indices(&p, &seen)?;
    let data = s.glyph_data()?;
    let aligned: HashSet<usize> = if t.side == LayerSide::Foreground {
        align::aligned_components(&font, &data, r.glyph, r.layer).into_iter().map(|(i, _)| i).collect()
    } else {
        HashSet::new()
    };
    if let Flag::Lock(true) = flag
        && let Some(i) = list.iter().copied().find(|i| aligned.contains(i))
    {
        return Err(p.bad(format!("component {i} is aligned automatically: only components placed by hand can be locked")));
    }
    if let Flag::Align(true) = flag {
        if font.info.settings.disables_automatic_alignment == Some(true) {
            return Err(p.bad("the font's Disable Automatic Alignment setting is on: no component is aligned until it is turned off"));
        }
        let held = |i: usize| component_at(r.layer, i).is_some_and(|c| c.info.locked) && !aligned.contains(&i);
        if let Some(i) = list.iter().copied().find(|&i| held(i)) {
            return Err(p.bad(format!("component {i} is locked: unlock it to align it")));
        }
    }
    // Enabling aligns the component whatever the layer holds: a path on the layer, a drawn shape
    // kept as read, or another component left placed by hand turns the layer's own rule off, so the
    // component is forced there. So is one that the rule leaves in its place, such as a period.
    let chosen: HashSet<usize> = list.iter().copied().collect();
    let released = align::released_components(&font, &data, r.glyph, r.layer);
    let forced = r.layer.shapes.iter().enumerate().any(|(i, s)| match s {
        Shape::Path(_) | Shape::Raw(_) => true,
        Shape::Component(c) => c.info.alignment == Alignment::Disabled && !chosen.contains(&i) && !align::is_painted_pixel(c),
        Shape::Image(_) => false,
    });
    let mut usual = r.layer.clone();
    for &i in &list {
        if let Some(c) = component_at_mut(&mut usual, i) {
            c.info.alignment = Alignment::Default;
        }
    }
    let left = align::released_components(&font, &data, r.glyph, &usual);
    let enabled = |i: usize| if forced || left.contains(&i) { Alignment::Forced } else { Alignment::Default };
    let layer_id = r.layer.id.clone();
    s.edit(label, |f| {
        t.edit_side(f, |layer| {
            if let Flag::Align(_) = flag {
                crate::stated_placement::alignment_chosen(layer);
            }
            for &i in &list {
                let Some(c) = component_at_mut(layer, i) else { continue };
                match flag {
                    Flag::Align(on) => {
                        let want = if on { enabled(i) } else { Alignment::Disabled };
                        if c.info.alignment != want {
                            c.info.alignment = want;
                        }
                    }
                    Flag::Lock(on) => {
                        // Alignment would lay it out once no component is placed by hand any more.
                        if on && released.contains(&i) {
                            c.info.alignment = Alignment::Disabled;
                        }
                        if c.info.locked != on {
                            c.info.locked = on;
                        }
                    }
                }
            }
            Ok(())
        })?;
        // The positions follow at once, also where a component was aligned already but stands
        // elsewhere.
        if let Flag::Align(true) = flag
            && let Some(aligned) = align::align_layer(f, &data, &t.glyph, &layer_id).map_err(|e| components_error(&p, e))?
        {
            t.edit_layer(f, |layer| {
                *layer = aligned;
                Ok(())
            })?;
        }
        Ok(())
    })?;
    Ok(json!({ "glyph": t.glyph, "layer": layer_id, "components": list }))
}

// ── Listing and the Components cell ─────────────────────────────────────────────────────────────

fn list_composites(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.listComposites", v)?;
    let font = s.font()?;
    let glyph = p.str("glyph")?;
    if font.glyph(glyph).is_none() {
        return Err(p.bad(format!("there is no glyph `{glyph}`")));
    }
    let recursive = p.bool_or("recursive", false)?;
    let index = ComponentIndex::new(font);
    let composites: Vec<String> = if p.bool_or("attachments", false)? {
        let attachments = AttachmentIndex::new(font);
        if recursive { index.users_with(&attachments, glyph) } else { index.direct_users_with(&attachments, glyph) }
    } else if recursive {
        index.users(glyph)
    } else {
        index.direct_users(glyph).to_vec()
    };
    Ok(json!({ "glyph": glyph, "composites": composites }))
}

fn set_components(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.setComponents", v)?;
    let t = layer_target(&p)?;
    let raw: Vec<&str> = match p.get("components") {
        Some(Value::String(text)) => text.split(',').collect(),
        Some(_) => p.strings("components")?,
        None => return Err(p.bad("`components` is required")),
    };
    if raw.len() > MAX_LAYER_COMPONENTS {
        return Err(p.bad(format!("`components` holds {} names; at most {MAX_LAYER_COMPONENTS} are allowed", raw.len())));
    }
    let wanted: Vec<String> = raw.iter().map(|n| n.trim()).filter(|n| !n.is_empty()).map(str::to_string).collect();
    let font = s.doc()?.font.clone();
    let users: HashSet<String> = ComponentIndex::new(&font).users(&t.glyph).into_iter().collect();
    for name in &wanted {
        if font.glyph(name).is_none() {
            return Err(p.bad(format!("`components`: there is no glyph `{name}`")));
        }
        if *name == t.glyph || users.contains(name) {
            return Err(cycle(&p, &t.glyph, name));
        }
    }
    let r = t.resolve(&font)?;
    let layer_id = r.layer.id.clone();
    let data = s.glyph_data()?;
    let result = s.edit("Edit Components List", |f| {
        let (result, added) = t.edit_layer(f, |layer| match_components(layer, &wanted).map_err(|m| p.bad(m)))?;
        set_side_by_side(f, &data, &t.glyph, &layer_id, added)?;
        Ok(result)
    })?;
    Ok(json!({ "glyph": t.glyph, "layer": layer_id, "components": result }))
}

/// Makes the components of `layer` match `wanted` by count per name: extra components of a name
/// go from the end, missing ones are appended in the list's order. A locked component that would go refuses the change.
/// The component names after, and the shape index where the added ones begin.
fn match_components(layer: &mut Layer, wanted: &[String]) -> std::result::Result<(Vec<String>, usize), String> {
    let mut want: HashMap<&str, usize> = HashMap::new();
    for n in wanted {
        *want.entry(n.as_str()).or_default() += 1;
    }
    let mut have: HashMap<String, usize> = HashMap::new();
    for s in &layer.shapes {
        if let Shape::Component(c) = s {
            *have.entry(c.glyph.clone()).or_default() += 1;
        }
    }
    // Remove from the end: keep the first `want` components of each name.
    let mut kept: HashMap<String, usize> = HashMap::new();
    let mut keep = vec![true; layer.shapes.len()];
    for (i, s) in layer.shapes.iter().enumerate() {
        if let Shape::Component(c) = s {
            let k = kept.entry(c.glyph.clone()).or_default();
            *k += 1;
            if *k > want.get(c.glyph.as_str()).copied().unwrap_or(0)
                && let Some(slot) = keep.get_mut(i)
            {
                *slot = false;
            }
        }
    }
    let locked: Vec<String> = layer
        .shapes
        .iter()
        .zip(&keep)
        .filter_map(|(s, k)| match s {
            Shape::Component(c) if !k && c.info.locked => Some(format!("`{}`", c.glyph)),
            _ => None,
        })
        .collect();
    if !locked.is_empty() {
        return Err(format!("the locked components {} would be removed: unlock them first", locked.join(", ")));
    }
    let mut flags = keep.into_iter();
    layer.shapes.retain(|_| flags.next().unwrap_or(true));
    let added = layer.shapes.len();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for n in wanted {
        let k = seen.entry(n.as_str()).or_default();
        *k += 1;
        if *k > have.get(n.as_str()).copied().unwrap_or(0) {
            layer.shapes.push(Shape::Component(Component::new(n.as_str(), 0.0, 0.0)));
        }
    }
    let names = layer.shapes.iter().filter_map(|s| match s {
        Shape::Component(c) => Some(c.glyph.clone()),
        _ => None,
    });
    Ok((names.collect(), added))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::{Anchor, Glyph, Path, PerAxis};

    use super::*;
    use glyphcraft_engine::Session;

    fn run(s: &mut Session, id: &str, p: Value) -> Value {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
    }

    fn refused(s: &mut Session, id: &str, p: Value) -> String {
        let before = s.doc().unwrap().font.clone();
        let e = s.execute(id, &p).expect_err("the command should refuse");
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id}: a refused command changes nothing");
        e.to_string()
    }

    /// The numbers say how a component is to stand: a flip or a quarter turn is what differs from how it stands now.
    #[test]
    fn a_flip_or_a_quarter_turn_is_told_from_other_numbers() {
        let mut layer = Layer::new("m", 600.0);
        for (scale, angle) in [((1.0, 1.0), 0.0), ((-1.0, 1.0), 90.0)] {
            let mut c = Component::new("a", 0.0, 0.0);
            c.transform = Transform::Decomposed { pos: (0.0, 0.0), scale, angle, slant: (0.0, 0.0) };
            layer.shapes.push(Shape::Component(c));
        }
        for (params, turns) in [
            (json!({"component": 0, "x": 40, "scaleX": 80, "rotation": 10, "slant": 5}), false),
            (json!({"component": 0, "scaleY": -100}), true),
            (json!({"component": 0, "rotation": 180}), true),
            (json!({"component": 0, "rotation": 360}), false),
            (json!({"component": 1, "scaleX": -80, "rotation": 90}), false),
            (json!({"component": 1, "scaleX": 100}), true),
            (json!({"component": 1, "rotation": 0}), true),
            (json!({"components": [0, 1], "scaleX": 100}), true),
        ] {
            assert_eq!(turns_over(&layer, params.as_object().unwrap()), turns, "{params}");
        }
    }

    /// The starter font plus `A` (outline 20–580, `top` at (300, 700), `top_viet` at (360, 700)),
    /// `acutecomb` and `brevecomb` (`_top` at (0, 500), `top` at (0, 800)), an empty `Aacute`
    /// (U+00C1) and `Acomp` holding A and acutecomb, stored where alignment puts them.
    fn session() -> Session {
        let mut s = Session::with_document();
        s.edit("fixture", |f| {
            {
                let mut a = f.glyph_mut("A")?;
                let l = &mut a.layers[0];
                l.shapes.push(Shape::Path(Path::rect(20.0, 0.0, 580.0, 700.0)));
                l.anchors.push(Anchor::new("top", 300.0, 700.0));
                l.anchors.push(Anchor::new("top_viet", 360.0, 700.0));
            }
            for (name, cp) in [("acutecomb", 0x301), ("brevecomb", 0x306)] {
                let mut g = Glyph::new(name);
                g.unicodes.push(cp);
                let mut l = Layer::new("m01", 0.0);
                l.shapes.push(Shape::Path(Path::rect(-50.0, 520.0, 50.0, 620.0)));
                l.anchors.push(Anchor::new("_top", 0.0, 500.0));
                l.anchors.push(Anchor::new("top", 0.0, 800.0));
                g.layers.push(l);
                f.glyphs.push(g);
            }
            let mut aacute = Glyph::new("Aacute");
            aacute.unicodes.push(0xC1);
            aacute.layers.push(Layer::new("m01", 600.0));
            f.glyphs.push(aacute);
            let mut comp = Glyph::new("Acomp");
            let mut l = Layer::new("m01", 600.0);
            l.shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
            l.shapes.push(Shape::Component(Component::new("acutecomb", 300.0, 200.0)));
            comp.layers.push(l);
            f.glyphs.push(comp);
            Ok(())
        })
        .unwrap();
        s
    }

    fn layer<'a>(s: &'a Session, glyph: &str) -> &'a Layer {
        &s.font().unwrap().glyph(glyph).unwrap().layers[0]
    }

    fn comp(s: &Session, glyph: &str, i: usize) -> Component {
        component_at(layer(s, glyph), i).cloned().expect("a component")
    }

    fn offset(c: &Component) -> (f64, f64) {
        let k = c.affine().as_coeffs();
        (k[4], k[5])
    }

    /// `B` with a path and a component of `A` placed by hand at (10, 20).
    fn manual(s: &mut Session) {
        s.edit("manual", |f| {
            let mut b = f.glyph_mut("B")?;
            let l = &mut b.layers[0];
            l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
            l.shapes.push(Shape::Component(Component::new("A", 10.0, 20.0)));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn create_composite_builds_the_glyph_from_its_database_parts_and_undoes_to_the_very_font() {
        let mut s = session();
        let before = s.doc().unwrap().font.clone();
        let out = run(&mut s, "glyph.createComposite", json!({"glyphs": ["Aacute"]}));
        assert_eq!(out["glyphs"][0]["components"], json!(["A", "acutecomb"]));
        let names: Vec<String> = layer(&s, "Aacute").shapes.iter().filter_map(component_at_ref).collect();
        assert_eq!(names, ["A", "acutecomb"]);
        assert_eq!(offset(&comp(&s, "Aacute", 1)), (300.0, 200.0), "the acute sits on A's top anchor");
        run(&mut s, "edit.undo", json!({}));
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
    }

    fn component_at_ref(s: &Shape) -> Option<String> {
        match s {
            Shape::Component(c) => Some(c.glyph.clone()),
            _ => None,
        }
    }

    #[test]
    fn create_composite_all_masters_replaces_paths_on_every_master_layer() {
        let mut s = session();
        run(&mut s, "path.addPath", json!({"glyph": "Aacute", "nodes": [{"x": 0, "y": 0}, {"x": 10, "y": 0}, {"x": 10, "y": 10}]}));
        run(&mut s, "glyph.createCompositeAllMasters", json!({"glyph": "Aacute"}));
        assert!(layer(&s, "Aacute").shapes.iter().all(|s| matches!(s, Shape::Component(_))), "the path is gone");
        assert_eq!(layer(&s, "Aacute").shapes.len(), 2);
    }

    #[test]
    fn create_composite_takes_the_letter_of_the_same_shape_in_another_script() {
        let mut s = session();
        s.edit("letters", |f| {
            for (name, code) in [("o-cy", 0x43E), ("omicron", 0x3BF), ("zhe-cy", 0x436)] {
                f.add_glyph(name, vec![code], 600.0)?;
            }
            Ok(())
        })
        .unwrap();
        refused(&mut s, "glyph.createComposite", json!({"glyph": "o-cy"}));
        run(&mut s, "path.addRectangle", json!({"glyph": "o", "x": 0, "y": 0, "width": 100, "height": 100}));
        let out = run(&mut s, "glyph.createComposite", json!({"glyphs": ["o-cy", "omicron"]}));
        assert_eq!((&out["glyphs"][0]["components"], &out["glyphs"][1]["components"]), (&json!(["o"]), &json!(["o"])));
        let e = refused(&mut s, "glyph.createComposite", json!({"glyph": "o"}));
        assert!(e.contains("add its components yourself"), "a drawn letter is not made of its copies: {e}");
        refused(&mut s, "glyph.createComposite", json!({"glyph": "zhe-cy"}));
    }

    #[test]
    fn add_component_by_name_or_code_point_and_refuses_cycles() {
        let mut s = session();
        let out = run(&mut s, "glyph.addComponent", json!({"glyph": "C", "component": "A"}));
        assert_eq!(out["shape"], json!(0));
        let out = run(&mut s, "glyph.addComponent", json!({"glyph": "C", "component": "U+0301"}));
        assert_eq!(out["base"], json!("acutecomb"));
        assert_eq!(offset(&comp(&s, "C", 1)), (300.0, 200.0), "a mark added after a base is aligned");
        refused(&mut s, "glyph.addComponent", json!({"glyph": "A", "component": "Acomp"}));
        refused(&mut s, "glyph.addComponent", json!({"glyph": "A", "component": "A"}));
    }

    /// A mark that is added to a drawn glyph stands on the glyph's anchor, and stays there as Automatic Alignment comes on
    /// and as the anchor moves.
    #[test]
    fn a_mark_added_to_a_drawing_stands_on_its_anchor() {
        let mut s = session();
        run(&mut s, "glyph.addComponent", json!({"glyph": "A", "component": "acutecomb"}));
        assert_eq!(offset(&comp(&s, "A", 1)), (300.0, 200.0));
        assert_eq!(comp(&s, "A", 1).info.alignment, Alignment::Default, "beside a path it is free to move");
        run(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "A", "components": [1]}));
        assert_eq!(offset(&comp(&s, "A", 1)), (300.0, 200.0));
        s.edit("anchor", |f| {
            f.glyph_mut("A")?.layers[0].anchors[0].x = 320.0;
            Ok(())
        })
        .unwrap();
        s.execute("component.enableAutomaticAlignment", &json!({"glyph": "A", "components": [1]})).unwrap();
        assert_eq!(offset(&comp(&s, "A", 1)), (320.0, 200.0));
    }

    #[test]
    fn add_component_all_masters_adds_on_each_master_layer() {
        let mut s = session();
        let out = run(&mut s, "glyph.addComponentAllMasters", json!({"glyph": "D", "component": "A"}));
        assert_eq!(out["layers"], json!(["m01"]));
        assert_eq!(comp(&s, "D", 0).glyph, "A");
    }

    #[test]
    fn set_transform_writes_info_box_values_and_refuses_locked_and_aligned_positions() {
        let mut s = session();
        manual(&mut s);
        run(&mut s, "component.setTransform", json!({"glyph": "B", "component": 1, "x": 40, "scaleX": 50, "rotation": 90}));
        let Transform::Decomposed { pos, scale, angle, .. } = comp(&s, "B", 1).transform else { panic!("decomposed") };
        assert_eq!((pos, scale, angle), ((40.0, 20.0), (0.5, 1.0), 90.0));
        run(&mut s, "component.lock", json!({"glyph": "B", "components": [1]}));
        refused(&mut s, "component.setTransform", json!({"glyph": "B", "component": 1, "y": 0}));
        // Acomp's acute is aligned: its position cannot be set, its scale can.
        refused(&mut s, "component.setTransform", json!({"glyph": "Acomp", "component": 1, "x": 0}));
        run(&mut s, "component.setTransform", json!({"glyph": "Acomp", "component": 1, "scaleY": 80}));
    }

    #[test]
    fn component_edits_take_a_list_and_name_the_members_they_skip() {
        let mut s = session();
        manual(&mut s);
        s.edit("more", |f| {
            let mut b = f.glyph_mut("B")?;
            let l = &mut b.layers[0];
            l.shapes.push(Shape::Component(Component::new("A", 50.0, 0.0)));
            l.shapes.push(Shape::Component(Component::new("A", 90.0, 0.0)));
            Ok(())
        })
        .unwrap();
        run(&mut s, "component.lock", json!({"glyph": "B", "components": [2]}));
        let undo = |s: &Session| s.inspect()["documents"][0]["undo"].as_array().map_or(0, Vec::len);
        let before = undo(&s);
        let out = run(&mut s, "component.setTransform", json!({"glyph": "B", "components": [1, 2, 3], "scaleX": 115}));
        assert_eq!(out["components"], json!([1, 3]));
        assert_eq!((&out["skipped"][0]["component"], &out["skipped"][0]["base"]), (&json!(2), &json!("A")));
        assert!(out["skipped"][0]["reason"].as_str().unwrap().contains("locked"), "{out}");
        assert_eq!(undo(&s), before + 1, "one undo step");
        let scale = |s: &Session, i: usize| fields_of(&comp(s, "B", i).transform).unwrap().1;
        assert_eq!((scale(&s, 1), scale(&s, 2), scale(&s, 3)), ((1.15, 1.0), (1.0, 1.0), (1.15, 1.0)));
        refused(&mut s, "component.setTransform", json!({"glyph": "B", "components": [2], "scaleX": 50}));
        refused(&mut s, "component.setTransform", json!({"glyph": "B", "component": 1, "components": [1], "scaleX": 50}));

        run(&mut s, "component.setBaseGlyph", json!({"glyph": "B", "components": [1, 3], "base": "C"}));
        assert_eq!((comp(&s, "B", 1).glyph, comp(&s, "B", 2).glyph, comp(&s, "B", 3).glyph), ("C".into(), "A".into(), "C".into()));
        refused(&mut s, "component.setBaseGlyph", json!({"glyph": "B", "components": [1, 0], "base": "A"}));

        let out = run(&mut s, "component.setAnchor", json!({"glyph": "Acomp", "components": [0, 1], "anchor": "top_viet"}));
        assert_eq!((&out["components"], &out["skipped"][0]["component"]), (&json!([1]), &json!(0)));
    }

    #[test]
    fn a_matrix_splits_into_info_box_values_that_give_it_back() {
        for m in [[0.0, 1.0, -1.0, 0.0, 5.0, 6.0], [-1.0, 0.0, 0.0, 1.0, 0.0, 0.0], [2.0, 0.0, 0.5, 1.0, 0.0, 0.0], [0.6, 0.8, -1.6, 1.2, 1.0, 2.0]] {
            let f = split_matrix(m).unwrap_or_else(|| panic!("{m:?} splits"));
            let back = Transform::Decomposed { pos: f.0, scale: f.1, angle: f.2, slant: f.3 }.affine().as_coeffs();
            for (p, q) in back.iter().zip(m) {
                assert!((p - q).abs() < 1e-9, "{m:?} → {f:?} → {back:?}");
            }
        }
        assert_eq!(split_matrix([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0]).unwrap().2, 0.0, "a mirror is a negative scale, not a turn");
        assert!(split_matrix([1.0, 1.0, 1.0, 1.0, 0.0, 0.0]).is_none(), "a singular matrix does not split");
    }

    #[test]
    fn set_base_glyph_swaps_the_glyph_and_keeps_placement_alignment_and_anchor() {
        let mut s = session();
        run(&mut s, "component.setAnchor", json!({"glyph": "Acomp", "component": 1, "anchor": "top_viet"}));
        let before = comp(&s, "Acomp", 1);
        run(&mut s, "component.setBaseGlyph", json!({"glyph": "Acomp", "component": 1, "base": "brevecomb"}));
        let after = comp(&s, "Acomp", 1);
        assert_eq!(after.glyph, "brevecomb");
        assert_eq!(
            (after.transform, after.info.anchor.clone(), after.info.alignment),
            (before.transform, before.info.anchor.clone(), before.info.alignment)
        );
        refused(&mut s, "component.setBaseGlyph", json!({"glyph": "Acomp", "component": 1, "base": "nosuchglyph"}));
        refused(&mut s, "component.setBaseGlyph", json!({"glyph": "Acomp", "component": 0, "base": "Acomp"}));
    }

    #[test]
    fn component_move_follows_the_arrow_key_increments_and_refuses_locked_and_aligned_components() {
        let mut s = session();
        manual(&mut s);
        for (dx, dy) in [(1.0, 0.0), (10.0, 0.0), (0.0, 100.0)] {
            run(&mut s, "component.move", json!({"glyph": "B", "components": [1], "dx": dx, "dy": dy}));
        }
        assert_eq!(offset(&comp(&s, "B", 1)), (21.0, 120.0));
        let e = refused(&mut s, "component.move", json!({"glyph": "Acomp", "components": [1], "dx": 5}));
        assert!(e.contains("aligned"), "{e}");
        run(&mut s, "component.lock", json!({"glyph": "B", "components": [1]}));
        let e = refused(&mut s, "component.move", json!({"glyph": "B", "components": [1], "dx": 5}));
        assert!(e.contains("locked"), "{e}");
        run(&mut s, "component.unlock", json!({"glyph": "B", "components": [1]}));
        run(&mut s, "component.move", json!({"glyph": "B", "components": [1], "dx": -1}));
        assert_eq!(offset(&comp(&s, "B", 1)), (20.0, 120.0));
    }

    #[test]
    fn a_component_aligned_horizontally_moves_only_vertically() {
        let mut s = session();
        s.edit("horizontal", |f| {
            let mut g = f.glyph_mut("Acomp")?;
            if let Some(c) = component_at_mut(&mut g.layers[0], 1) {
                c.info.alignment = Alignment::Horizontal;
            }
            Ok(())
        })
        .unwrap();
        let x = offset(&comp(&s, "Acomp", 1)).0;
        run(&mut s, "component.move", json!({"glyph": "Acomp", "components": [1], "dx": 50, "dy": 30}));
        assert_eq!(offset(&comp(&s, "Acomp", 1)), (x, 230.0), "the horizontal part is ignored");
        refused(&mut s, "component.move", json!({"glyph": "Acomp", "components": [1], "dx": 50}));
    }

    #[test]
    fn set_anchor_stores_a_suffixed_target() {
        let mut s = session();
        let out = run(&mut s, "component.setAnchor", json!({"glyph": "Acomp", "component": 1, "anchor": "top_viet"}));
        assert_eq!(out["anchor"], json!("top_viet"));
        assert_eq!(comp(&s, "Acomp", 1).info.anchor.as_deref(), Some("top_viet"));
        assert_eq!(offset(&comp(&s, "Acomp", 1)), (360.0, 200.0), "the acute moves to the alternative anchor");
        run(&mut s, "component.setAnchor", json!({"glyph": "Acomp", "component": 1, "anchor": ""}));
        assert_eq!(comp(&s, "Acomp", 1).info.anchor, None);
    }

    /// The anchors offered are those of the base layer the component draws: on a special layer,
    /// the base glyph's layer with the same id, not its master layer.
    #[test]
    fn set_anchor_reads_the_base_layer_the_component_draws() {
        let mut s = session();
        s.edit("special layers", |f| {
            f.glyph_mut("A")?.layers[0].anchors.push(Anchor::new("bottom", 300.0, 0.0));
            {
                let mut acute = f.glyph_mut("acutecomb")?;
                let mut l = acute.layers[0].clone();
                l.id = "x1".into();
                l.info.name = Some("Alt".into());
                l.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
                l.anchors.push(Anchor::new("_bottom", 0.0, 0.0));
                acute.layers.push(l);
            }
            let mut comp = f.glyph_mut("Acomp")?;
            let mut l = comp.layers[0].clone();
            l.id = "x1".into();
            l.info.name = Some("Alt".into());
            l.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
            comp.layers.push(l);
            Ok(())
        })
        .unwrap();
        run(&mut s, "component.setAnchor", json!({"glyph": "Acomp", "layer": "x1", "component": 1, "anchor": "bottom"}));
        refused(&mut s, "component.setAnchor", json!({"glyph": "Acomp", "component": 1, "anchor": "bottom"}));
    }

    #[test]
    fn alignment_can_be_disabled_and_enabled_again() {
        let mut s = session();
        run(&mut s, "component.disableAutomaticAlignment", json!({"glyph": "Acomp", "components": [1]}));
        assert_eq!(comp(&s, "Acomp", 1).info.alignment, Alignment::Disabled);
        run(&mut s, "component.move", json!({"glyph": "Acomp", "components": [1], "dx": 5}));
        assert_eq!(offset(&comp(&s, "Acomp", 1)), (305.0, 200.0));
        run(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "Acomp", "components": [1]}));
        assert_eq!(comp(&s, "Acomp", 1).info.alignment, Alignment::Default, "a layer of components only decides by itself");
        assert_eq!(offset(&comp(&s, "Acomp", 1)), (300.0, 200.0), "the acute is aligned again");
        manual(&mut s);
        run(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "B", "components": [1]}));
        assert_eq!(comp(&s, "B", 1).info.alignment, Alignment::Forced, "a layer with paths needs the forced setting");
    }

    /// A new scale moves an aligned mark's anchor, so alignment places the mark again: the reply
    /// names that place, not the one the edit started from.
    #[test]
    fn set_transform_replies_where_an_aligned_component_ends_up() {
        let mut s = session();
        let out = run(&mut s, "component.setTransform", json!({"glyph": "Acomp", "component": 1, "scaleY": 50}));
        assert_eq!(offset(&comp(&s, "Acomp", 1)), (300.0, 450.0), "its anchor is now 250 above its origin");
        assert_eq!((&out["x"], &out["y"], &out["scaleY"]), (&json!(300.0), &json!(450.0), &json!(50.0)), "{out}");
    }

    /// Enabling alignment moves a component, so a locked one refuses it; and it would do nothing
    /// in a font that turns alignment off.
    #[test]
    fn enabling_alignment_refuses_a_locked_component_and_a_font_that_turns_alignment_off() {
        let mut s = session();
        manual(&mut s);
        run(&mut s, "component.lock", json!({"glyph": "B", "components": [1]}));
        let e = refused(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "B", "components": [1]}));
        assert!(e.contains("locked"), "{e}");
        assert_eq!(offset(&comp(&s, "B", 1)), (10.0, 20.0));
        run(&mut s, "component.unlock", json!({"glyph": "B", "components": [1]}));
        s.edit("off", |f| {
            Arc::make_mut(&mut f.info).settings.disables_automatic_alignment = Some(true);
            Ok(())
        })
        .unwrap();
        refused(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "B", "components": [1]}));
    }

    /// A drawn shape kept as read turns the layer's own alignment off, as a path does.
    #[test]
    fn enabling_alignment_beside_a_shape_kept_as_read_forces_it() {
        use glyphcraft_model::{Family, RawShape, plist};
        let mut s = session();
        s.edit("raw shape", |f| {
            let mut b = f.glyph_mut("B")?;
            let l = &mut b.layers[0];
            l.shapes.push(Shape::Raw(RawShape::new(Family::Glyphs, plist::Value::String("group".into()))));
            l.shapes.push(Shape::Component(Component::new("A", 10.0, 20.0)));
            Ok(())
        })
        .unwrap();
        run(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "B", "components": [1]}));
        assert_eq!(comp(&s, "B", 1).info.alignment, Alignment::Forced);
        assert_eq!(offset(&comp(&s, "B", 1)), (0.0, 0.0), "the component is aligned");
    }

    #[test]
    fn lock_refuses_aligned_components_and_unlock_releases() {
        let mut s = session();
        let e = refused(&mut s, "component.lock", json!({"glyph": "Acomp", "components": [1]}));
        assert!(e.contains("aligned"), "{e}");
        manual(&mut s);
        run(&mut s, "component.lock", json!({"glyph": "B"}));
        assert!(comp(&s, "B", 1).info.locked);
        run(&mut s, "component.unlock", json!({"glyph": "B", "components": [1]}));
        assert!(!comp(&s, "B", 1).info.locked);
    }

    #[test]
    fn list_composites_names_direct_and_recursive_users() {
        let mut s = session();
        run(&mut s, "glyph.addComponent", json!({"glyph": "E", "component": "Acomp"}));
        assert_eq!(run(&mut s, "glyph.listComposites", json!({"glyph": "A"}))["composites"], json!(["Acomp"]));
        assert_eq!(run(&mut s, "glyph.listComposites", json!({"glyph": "A", "recursive": true}))["composites"], json!(["Acomp", "E"]));
        assert!(s.execute("glyph.listComposites", &json!({"glyph": "nosuchglyph"})).is_err());
    }

    #[test]
    fn set_components_adds_and_removes_to_match_the_list() {
        let mut s = session();
        let out = run(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "components": "A, brevecomb, acutecomb"}));
        assert_eq!(out["components"], json!(["A", "acutecomb", "brevecomb"]));
        let out = run(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "components": ["A"]}));
        assert_eq!(out["components"], json!(["A"]));
        refused(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "components": ["nosuchglyph"]}));
        refused(&mut s, "glyph.setComponents", json!({"glyph": "A", "components": ["Acomp"]}));
    }

    /// Hints follow their shapes when components before them go; a locked component is never
    /// removed silently.
    #[test]
    fn set_components_renumbers_hints_and_refuses_to_remove_a_locked_component() {
        use glyphcraft_model::corner::{self, CornerHint, CornerTarget};
        let mut s = session();
        s.edit("path and hint", |f| {
            let mut g = f.glyph_mut("Acomp")?;
            let l = &mut g.layers[0];
            l.shapes.insert(1, Shape::Path(Path::rect(0.0, -100.0, 10.0, -90.0)));
            l.info.hints = vec![CornerHint::new("_corner.one", 1, 0).to_hint()];
            Ok(())
        })
        .unwrap();
        run(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "components": ["acutecomb"]}));
        let l = layer(&s, "Acomp");
        assert!(matches!(l.shapes[0], Shape::Path(_)), "{:?}", l.shapes);
        let hint = corner::corner_hint(&l.info.hints[0]).unwrap().unwrap();
        assert!(matches!(hint.target, CornerTarget::Node { shape: 0, .. }), "the hint follows its path to index 0: {:?}", hint.target);

        s.edit("lock", |f| {
            let mut g = f.glyph_mut("Acomp")?;
            if let Some(Shape::Component(c)) = g.layers[0].shapes.get_mut(1) {
                c.info.locked = true;
            }
            Ok(())
        })
        .unwrap();
        let e = refused(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "components": ["A"]}));
        assert!(e.contains("locked") && e.contains("acutecomb"), "{e}");
    }

    /// PostScript hints count paths: removing the component before a path moves its shape index
    /// but not its path index, so a stem hint on the path stays on its nodes.
    #[test]
    fn set_components_keeps_a_stem_hint_on_the_path_after_a_removed_component() {
        use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
        let mut s = session();
        let node = |n| Edge::Node(NodeRef::new(0, n));
        s.edit("path and stem", |f| {
            let mut g = f.glyph_mut("Acomp")?;
            let l = &mut g.layers[0];
            l.shapes.insert(1, Shape::Path(Path::rect(0.0, -100.0, 10.0, -90.0)));
            set_ps_hints(l, &[PsHint::stem(false, node(0), node(1))]).unwrap();
            Ok(())
        })
        .unwrap();
        let r = run(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "components": ["acutecomb"]}));
        let l = layer(&s, "Acomp");
        let ps = ps_hints(l).unwrap();
        assert_eq!(ps.len(), 1, "the stem is kept: {:?}", l.info.hints);
        assert_eq!((ps[0].1.origin, ps[0].1.other), (node(0), Some(node(1))));
        assert_eq!(ps[0].1.edges(l).unwrap(), (0.0, 10.0));
        assert!(r.get("hintUpkeep").is_none(), "nothing is unlinked or removed: {r}");
    }

    /// Create Composite replaces every path: a stem hint's ends become numbers at their places,
    /// and the result says so.
    #[test]
    fn create_composite_unlinks_the_stem_hints_on_the_replaced_paths() {
        use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
        let mut s = session();
        s.edit("path and stem", |f| {
            let mut g = f.glyph_mut("Aacute")?;
            let l = &mut g.layers[0];
            l.shapes.push(Shape::Path(Path::rect(100.0, 0.0, 180.0, 700.0)));
            let node = |n| Edge::Node(NodeRef::new(0, n));
            set_ps_hints(l, &[PsHint::stem(false, node(0), node(1))]).unwrap();
            Ok(())
        })
        .unwrap();
        let r = run(&mut s, "glyph.createComposite", json!({"glyph": "Aacute"}));
        let l = layer(&s, "Aacute");
        assert!(l.shapes.iter().all(|sh| matches!(sh, Shape::Component(_))), "{:?}", l.shapes);
        let ps = ps_hints(l).unwrap();
        assert_eq!(ps.len(), 1, "the stem is kept: {:?}", l.info.hints);
        assert_eq!((ps[0].1.origin, ps[0].1.other), (Edge::Value(100.0), Some(Edge::Value(180.0))));
        assert_eq!(r["hintUpkeep"]["unlinked"], json!(2), "{r}");
    }
}
