//! The Layers palette's commands: listing a glyph's layers, their visibility, and adding,
//! deleting, renaming, reordering and restoring backup layers (`docs/spec/04-palette.md`
//! § Layers). Master layers follow the masters: they are never added, deleted, renamed or moved
//! here.

pub use glyphcraft_engine_base::cmd::layers::*;

use std::collections::HashSet;

use glyphcraft_interp::sources::{is_inactive, set_inactive};
use glyphcraft_model::backgrounds::{BACKGROUND_NAME, KEPT, SHAPE_NAME};
use glyphcraft_model::plist::{Number, Value as PValue};
use glyphcraft_model::{Font, Glyph, HELD_KEY, Layer, LayerAttrs, Shape};
use serde_json::{Value, json};

use super::common::skip_locked;
use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind};
use crate::stated_placement::Copies;

/// Most layer ids one `layers` list may hold.
const MAX_LAYER_IDS: usize = 1024;
/// Most bytes in a layer name.
const MAX_LAYER_NAME: usize = 255;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "layers.list",
            "List Layers",
            [],
            None,
            "{glyph: name} the glyph's layers in palette order: by master in master order, each master layer first, then that master's other layers → {glyph, layers: [{id, name, kind: \"master\" | \"backup\" | \"background\" | \"intermediate\" | \"alternate\" | \"color\" | \"other\", master, visible}]} (a master layer's name is its master's; another layer without a name has null)",
            has_doc,
            list
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "layers.setLocked",
            "Lock / Unlock Layer",
            [],
            None,
            "{glyph: name, layer: id, locked: bool} lock the layer as a whole, or unlock it: its paths, components and anchors are locked one by one, and while all of them are, its width, drawing and anchors stay under every command but those for the whole font or a master; a command that names the glyph is refused, one over several glyphs lists it in `skipped` → {glyph, layer, locked}",
            has_doc,
            set_locked
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "layers.toggleVisibility",
            "Show / Hide Layer",
            [],
            None,
            "{glyphs: [names], layer: id, visible?: bool (default: the opposite of the first glyph's)} set whether the layer is drawn as an outline while another layer of the glyph is edited; saved with the document. Every glyph must have the layer; locked glyphs are skipped → {glyphs: [names], layer, visible, skipped: [{glyph, reason}]}",
            has_doc,
            toggle_visibility
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "layers.addBackupLayer",
            "New Backup Layer",
            [],
            None,
            "{glyphs: [names], master?: id (default: the first master), from?: layer id (default: the master's layer), name?: string (default: Version 1, Version 2 and so on, counted for each glyph and master)} add a backup layer to each glyph: a copy of `from`, placed after that master's other layers. The new layer has the same id in every glyph; locked glyphs are skipped → {glyphs: [names], layer: id (null when every glyph is locked), name (in the first glyph), selection: {glyph, layer} (one glyph), skipped: [{glyph, reason}]}",
            has_doc,
            add_backup_layer
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "layers.delete",
            "Delete Layer",
            [],
            None,
            "{glyphs: [names], layers: [ids]} remove the layers from each glyph that has them; every id must name a layer of at least one glyph. Master layers are refused (they go with their master); locked glyphs are skipped → {glyphs: [names], deleted: count, skipped: [{glyph, reason}]}",
            has_doc,
            delete
        )
        .targets(&[TargetKind::Glyphs])
        .context(&["layers.row"]),
        cmd!(
            "layers.rename",
            "Rename Layer",
            [],
            None,
            "{glyph: name | glyphs: [names], layer: id, side?: \"background\", name: string (1 to 255 bytes, no control characters)} rename a layer that is not a master layer, or with `side` the background the layer holds itself, in one glyph or in several that all have it; a locked `glyph` is refused, one in `glyphs` skipped → {glyph | glyphs, layer, name, skipped?: [{glyph, reason}] (with `glyphs`)}",
            has_doc,
            rename
        )
        .targets(&[TargetKind::Layer])
        .context(&["layers.row"]),
        cmd!(
            "layers.reorder",
            "Reorder Layer",
            [],
            None,
            "{glyph: name | glyphs: [names], layer: id, toIndex: number} move a layer that is not a master layer to position `toIndex` among its master's other layers (0 is right under the master layer). With `glyphs` every glyph must have the layer, and in a glyph with fewer layers under the master it goes last, and `placed` gives each glyph's position; a locked `glyph` is refused, one in `glyphs` skipped → {glyph | glyphs, layer, index, placed?: {glyph: index}, skipped?: [{glyph, reason}] (with `glyphs`)}",
            has_doc,
            reorder
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "layers.useAsMaster",
            "Use as Master",
            [],
            None,
            "{glyphs: [names], layer: id, name?: string (for the new backup; default: the next Version number of its master)} restore a backup layer in each glyph: the master layer's content goes to a new backup layer in the backup's place, the backup's content becomes the master layer's, and the backup is removed. Only backup layers (no special attributes) are taken; locked glyphs are skipped → {glyphs: [names], backup: id (the new backup layer, same in every glyph that had master content; null when none had), skipped: [{glyph, reason}]}",
            has_doc,
            use_as_master
        )
        .targets(&[TargetKind::Glyphs])
        .context(&["layers.row"]),
    ]
}

fn is_backup(l: &Layer) -> bool {
    l.is_version()
}

/// The time of the session's clock as a version is dated.
fn kept_now(s: &Session) -> Option<String> {
    s.clock.as_ref().and_then(|clock| clock()).and_then(crate::clock::last_change_text)
}

/// `glyphs`, all existing, not empty.
fn glyph_list(p: &Params, font: &Font) -> Result<Vec<String>> {
    let glyphs = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if glyphs.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    Ok(glyphs)
}

/// A layer name: not blank, at most [`MAX_LAYER_NAME`] bytes, no control characters.
pub(super) fn layer_name(p: &Params, key: &str) -> Result<Option<String>> {
    let Some(name) = p.opt_str(key)? else { return Ok(None) };
    if name.trim().is_empty() {
        return Err(p.bad(format!("`{key}` is empty")));
    }
    if name.len() > MAX_LAYER_NAME {
        return Err(p.bad(format!("`{key}` is longer than {MAX_LAYER_NAME} bytes")));
    }
    if name.chars().any(char::is_control) {
        return Err(p.bad(format!("`{key}` contains a control character")));
    }
    Ok(Some(name.to_string()))
}

/// The default name of a new backup layer: the date and time, UTC.
/// The name of the next version of `master`: one more than the highest number among those the glyph has.
fn version_name(glyph: &Glyph, master: &str) -> String {
    let numbers = glyph.layers.iter().filter(|l| l.master == master && !l.is_master_layer());
    let last = numbers.filter_map(|l| l.info.name.as_deref()?.strip_prefix("Version ")?.parse::<u32>().ok()).max();
    format!("Version {}", last.unwrap_or(0).saturating_add(1))
}

/// `secs` after the Unix epoch as `YYYY-MM-DD HH:MM`, UTC.
pub(super) fn date_time(secs: i64) -> String {
    // Years 1970 to 9999 keep every step below in range.
    let secs = secs.clamp(0, 253_402_300_799);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days to a civil date (the proleptic Gregorian calendar), after Howard Hinnant's
    // public-domain `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", rest / 3_600, rest % 3_600 / 60)
}

/// An id that is new in every one of `glyphs`.
fn fresh_id(p: &Params, font: &Font, glyphs: &[String], seed: &str) -> Result<String> {
    let targeted: Vec<&Glyph> = glyphs.iter().filter_map(|n| font.glyph(n).map(|g| &**g)).collect();
    let count: usize = targeted.iter().map(|g| g.layers.len()).sum();
    new_layer_id(&format!("{}|{seed}|{count}", glyphs.join("/")), |id| targeted.iter().any(|g| g.layers.iter().any(|l| l.id == id)))
        .ok_or_else(|| p.bad("could not find a free layer id"))
}

/// The glyphs a command that takes `glyph` or `glyphs` changes, all existing, and the `skipped` entries of the locked
/// ones in `glyphs`. A locked `glyph` is refused.
fn one_or_more(p: &Params, font: &Font) -> Result<(Vec<String>, Vec<Value>)> {
    match (p.get("glyph"), p.get("glyphs")) {
        (Some(_), Some(_)) => Err(p.bad("give `glyph` or `glyphs`, not both")),
        (None, Some(_)) => {
            let mut glyphs = glyph_list(p, font)?;
            let skipped = skip_locked(font, &mut glyphs);
            Ok((glyphs, skipped))
        }
        _ => {
            let glyph = p.str("glyph")?;
            let g = font.glyph(glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
            crate::check_unlocked(g)?;
            Ok((vec![glyph.to_string()], Vec::new()))
        }
    }
}

/// `reply` with `glyph`, or `glyphs` and `skipped` when the command was given a list.
fn with_glyphs(p: &Params, glyphs: &[String], skipped: Vec<Value>, mut reply: Value) -> Value {
    if let Some(o) = reply.as_object_mut() {
        if let ([glyph], None) = (glyphs, p.get("glyphs")) {
            o.insert("glyph".into(), json!(glyph));
        } else {
            o.insert("glyphs".into(), json!(glyphs));
            o.insert("skipped".into(), Value::Array(skipped));
        }
    }
    reply
}

fn no_layer(p: &Params, glyph: &str, id: &str) -> EngineError {
    p.bad(format!("glyph `{glyph}` has no layer `{id}`"))
}

// ── Commands ────────────────────────────────────────────────────────────────────────────────────

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("layers.list", p)?;
    let name = p.str("glyph")?;
    let font = s.font()?;
    let g = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let rows: Vec<Value> = palette_order(font, g)
        .into_iter()
        .map(|l| {
            let name = match font.master(&l.master) {
                Ok(m) if l.is_master_layer() => Some(m.name.clone()),
                _ => l.info.name.clone(),
            };
            json!({"id": l.id, "name": name, "kind": kind(l), "master": l.master, "visible": l.info.visible})
        })
        .collect();
    Ok(json!({"glyph": g.name, "layers": rows}))
}

fn set_locked(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("layers.setLocked", p)?;
    let name = p.str("glyph")?.to_string();
    let id = p.str("layer")?.to_string();
    let locked = p.bool_or("locked", true)?;
    s.edit(if locked { "Lock" } else { "Unlock" }, |font| {
        let mut g = font.glyph_mut(&name)?;
        crate::check_unlocked(&g)?;
        let layer = g.layers.iter_mut().find(|l| l.id == id).ok_or_else(|| no_layer(&p, &name, &id))?;
        for shape in &mut layer.shapes {
            match shape {
                Shape::Path(path) => path.info.locked = locked,
                Shape::Component(part) => part.info.locked = locked,
                _ => {}
            }
        }
        for anchor in &mut layer.anchors {
            anchor.info.locked = locked;
        }
        if locked {
            layer.info.user_data.0.insert(HELD_KEY, PValue::Number(Number::int(1)));
        } else {
            layer.info.user_data.0.retain(|key, _| key != HELD_KEY);
        }
        Ok(())
    })?;
    Ok(json!({"glyph": name, "layer": id, "locked": locked}))
}

fn toggle_visibility(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("layers.toggleVisibility", p)?;
    let font = s.font()?;
    let mut glyphs = glyph_list(&p, font)?;
    let id = p.str("layer")?.to_string();
    let current = |name: &str| font.glyph(name).and_then(|g| g.layers.iter().find(|l| l.id == id)).map(|l| l.info.visible);
    // The default flips the first glyph the run can change.
    let skipped = skip_locked(font, &mut glyphs);
    let visible = match (p.get("visible"), glyphs.first()) {
        (Some(_), _) => p.bool_or("visible", true)?,
        (None, Some(first)) => !current(first).ok_or_else(|| no_layer(&p, first, &id))?,
        (None, None) => false,
    };
    s.edit(if visible { "Show Layer" } else { "Hide Layer" }, |font| {
        for name in &glyphs {
            let mut g = font.glyph_mut(name)?;
            let layer = g.layers.iter_mut().find(|l| l.id == id).ok_or_else(|| no_layer(&p, name, &id))?;
            layer.info.visible = visible;
        }
        Ok(())
    })?;
    Ok(json!({"glyphs": glyphs, "layer": id, "visible": visible, "skipped": skipped}))
}

fn add_backup_layer(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("layers.addBackupLayer", p)?;
    let font = s.font()?;
    let mut glyphs = glyph_list(&p, font)?;
    let skipped = skip_locked(font, &mut glyphs);
    let master = match p.opt_str("master")? {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    let from = p.opt_str("from")?.map(str::to_string);
    let name = layer_name(&p, "name")?;
    let id = fresh_id(&p, font, &glyphs, from.as_deref().unwrap_or(&master))?;
    let data = s.glyph_data()?;
    let now = kept_now(s);
    let named = s.edit("New Backup Layer", |font| {
        let mut named = name.clone();
        let mut copies = Copies::new(font, font, &data);
        for glyph in &glyphs {
            let mut g = font.glyph_mut(glyph)?;
            if g.layers.len() >= MAX_LAYERS {
                return Err(p.bad(format!("glyph `{glyph}` has {} layers; at most {MAX_LAYERS} are allowed", g.layers.len())));
            }
            let source = match &from {
                Some(from) => g.layers.iter().find(|l| l.id == *from).ok_or_else(|| no_layer(&p, glyph, from))?,
                None => g.layer(&master).ok_or_else(|| no_layer(&p, glyph, &master))?,
            };
            if source.master != master && p.get("master").is_some() {
                return Err(p.bad(format!("layer `{}` of glyph `{glyph}` belongs to master `{}`, not `{master}`", source.id, source.master)));
            }
            let mut layer = source.clone();
            copies.place(glyph, [source], &mut layer);
            layer.id = id.clone();
            let own = name.clone().unwrap_or_else(|| version_name(&g, &layer.master));
            named.get_or_insert_with(|| own.clone());
            layer.info.name = Some(own);
            layer.info.attrs = LayerAttrs::default();
            layer.forget_role();
            layer.set_own_text(KEPT, now.as_deref());
            set_inactive(&mut layer, false);
            layer.info.visible = false;
            let at = g.layers.iter().rposition(|l| l.master == layer.master).map_or(g.layers.len(), |i| i + 1);
            g.layers.insert(at, layer);
        }
        Ok(named)
    })?;
    let added = (!glyphs.is_empty()).then_some(&id);
    let mut v = json!({"glyphs": glyphs, "layer": added, "name": named, "skipped": skipped});
    if let ([glyph], Some(o)) = (glyphs.as_slice(), v.as_object_mut()) {
        o.insert("selection".into(), json!({"glyph": glyph, "layer": id}));
    }
    Ok(v)
}

fn delete(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("layers.delete", p)?;
    let font = s.font()?;
    let mut glyphs = glyph_list(&p, font)?;
    if let Some(Value::Array(a)) = p.get("layers")
        && a.len() > MAX_LAYER_IDS
    {
        return Err(p.bad(format!("`layers` holds {} ids; at most {MAX_LAYER_IDS} are allowed", a.len())));
    }
    let ids: HashSet<String> = p.strings("layers")?.into_iter().map(str::to_string).collect();
    if ids.is_empty() {
        return Err(p.bad("`layers` is empty"));
    }
    let mut found = HashSet::new();
    for name in &glyphs {
        let Some(g) = font.glyph(name) else { continue };
        for l in g.layers.iter().filter(|l| ids.contains(&l.id)) {
            if l.is_master_layer() {
                return Err(p.bad(format!("layer `{}` of glyph `{name}` is a master layer: it is deleted with its master", l.id)));
            }
            found.insert(l.id.clone());
        }
    }
    if let Some(id) = ids.iter().find(|id| !found.contains(*id)) {
        return Err(p.bad(format!("no glyph given has a layer `{id}`")));
    }
    let skipped = skip_locked(font, &mut glyphs);
    let deleted = s.edit("Delete Layer", |font| {
        let mut deleted = 0usize;
        for name in &glyphs {
            let mut g = font.glyph_mut(name)?;
            let before = g.layers.len();
            if !g.layers.iter().any(|l| ids.contains(&l.id)) {
                continue;
            }
            g.layers.retain(|l| !ids.contains(&l.id));
            deleted = deleted.saturating_add(before.saturating_sub(g.layers.len()));
        }
        Ok(deleted)
    })?;
    Ok(json!({"glyphs": glyphs, "deleted": deleted, "skipped": skipped}))
}

fn rename(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("layers.rename", p)?;
    let (glyphs, skipped) = one_or_more(&p, s.font()?)?;
    let id = p.str("layer")?.to_string();
    let name = layer_name(&p, "name")?.ok_or_else(|| p.bad("`name` is required"))?;
    let behind = match p.opt_str("side")? {
        None => false,
        Some("background") => true,
        Some(side) => return Err(p.bad(format!("`side` must be \"background\", got \"{side}\""))),
    };
    s.edit("Rename Layer", |font| {
        for glyph in &glyphs {
            let mut g = font.glyph_mut(glyph)?;
            let layer = g.layers.iter_mut().find(|l| l.id == id).ok_or_else(|| no_layer(&p, glyph, &id))?;
            if behind {
                layer.set_own_text(BACKGROUND_NAME, Some(&name));
                continue;
            }
            if layer.is_master_layer() {
                return Err(p.bad("a master layer carries its master's name: rename the master in Font Info"));
            }
            layer.info.name = Some(name.clone());
        }
        Ok(())
    })?;
    Ok(with_glyphs(&p, &glyphs, skipped, json!({"layer": id, "name": name})))
}

fn reorder(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("layers.reorder", p)?;
    let (glyphs, skipped) = one_or_more(&p, s.font()?)?;
    let several = p.get("glyphs").is_some();
    let id = p.str("layer")?.to_string();
    let to = p.opt_int("toIndex", 0, MAX_LAYERS as i64)?.ok_or_else(|| p.bad("`toIndex` is required"))?;
    let to = usize::try_from(to).map_err(|_| p.bad("`toIndex` is out of range"))?;
    let placed = s.edit("Reorder Layer", |font| {
        let mut placed = serde_json::Map::new();
        for glyph in &glyphs {
            let mut g = font.glyph_mut(glyph)?;
            let from = g.layers.iter().position(|l| l.id == id).ok_or_else(|| no_layer(&p, glyph, &id))?;
            let master = match g.layers.get(from) {
                Some(l) if l.is_master_layer() => return Err(p.bad("master layers stay at the top of their master's rows")),
                Some(l) => l.master.clone(),
                None => return Err(no_layer(&p, glyph, &id)),
            };
            let siblings = g.layers.iter().filter(|l| l.master == master && !l.is_master_layer()).count();
            if to >= siblings && !several {
                return Err(p.bad(format!("`toIndex` must be below {siblings}, the number of layers under master `{master}`")));
            }
            let layer = g.layers.remove(from);
            let group: Vec<usize> = g.layers.iter().enumerate().filter(|(_, l)| l.master == master && !l.is_master_layer()).map(|(i, _)| i).collect();
            let at = match (group.get(to), group.last()) {
                (Some(&i), _) => i,
                (None, Some(&last)) => last + 1,
                (None, None) => from.min(g.layers.len()),
            };
            let len = g.layers.len();
            g.layers.insert(at.min(len), layer);
            placed.insert(glyph.clone(), json!(to.min(group.len())));
        }
        Ok(placed)
    })?;
    let mut out = json!({"layer": id, "index": to});
    if let (true, Some(o)) = (several, out.as_object_mut()) {
        o.insert("placed".into(), Value::Object(placed));
    }
    Ok(with_glyphs(&p, &glyphs, skipped, out))
}

fn use_as_master(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("layers.useAsMaster", p)?;
    let font = s.font()?;
    let mut glyphs = glyph_list(&p, font)?;
    let skipped = skip_locked(font, &mut glyphs);
    let id = p.str("layer")?.to_string();
    let name = layer_name(&p, "name")?;
    let backup = fresh_id(&p, font, &glyphs, &id)?;
    let data = s.glyph_data()?;
    let now = kept_now(s);
    // The backup's hints and guides come with its drawing, so they are on their nodes as they are.
    let kept_any = s.edit_told("Use as Master", |font, told| {
        let mut kept_any = false;
        let mut copies = Copies::new(font, font, &data);
        for glyph in &glyphs {
            let mut g = font.glyph_mut(glyph)?;
            let li = g.layers.iter().position(|l| l.id == id).ok_or_else(|| no_layer(&p, glyph, &id))?;
            let chosen = g.layers.get(li).cloned().ok_or_else(|| no_layer(&p, glyph, &id))?;
            if !is_backup(&chosen) {
                return Err(p.bad(format!("layer `{id}` of glyph `{glyph}` is a {} layer: only a backup layer can be used as master", kind(&chosen))));
            }
            let master = chosen.master.clone();
            let mi = g.layers.iter().position(|l| l.id == master && l.is_master_layer());
            let mut restored = chosen.clone();
            copies.place(glyph, [&chosen], &mut restored);
            restored.id = master.clone();
            restored.forget_role();
            // The nodes of each layer are counted by themselves: which one is which of the master's is found by where they are.
            restored.forget_ids();
            told.done.put_back(glyph, &master);
            match mi.and_then(|mi| g.layers.get(mi).cloned()) {
                Some(old) => {
                    restored.info.name = old.info.name.clone();
                    // The layer's role (a smart glyph's poles, colour settings, whether it is left out of interpolation)
                    // belongs to the master layer; a backup has none.
                    restored.info.attrs = old.info.attrs.clone();
                    restored.set_own_text(SHAPE_NAME, old.own_text(SHAPE_NAME));
                    set_inactive(&mut restored, is_inactive(&old));
                    restored.info.visible = old.info.visible;
                    let mut kept = old.clone();
                    copies.place(glyph, [&old], &mut kept);
                    kept.id = backup.clone();
                    kept.info.name = Some(name.clone().unwrap_or_else(|| version_name(&g, &master)));
                    kept.info.attrs = LayerAttrs::default();
                    kept.forget_role();
                    kept.set_own_text(KEPT, now.as_deref());
                    set_inactive(&mut kept, false);
                    kept.info.visible = false;
                    if let Some(mi) = mi
                        && let Some(slot) = g.layers.get_mut(mi)
                    {
                        *slot = restored;
                    }
                    if let Some(slot) = g.layers.get_mut(li) {
                        *slot = kept;
                    }
                    kept_any = true;
                }
                None => {
                    // The glyph has no master layer for this master: the backup becomes it.
                    restored.info.name = None;
                    set_inactive(&mut restored, false);
                    if let Some(slot) = g.layers.get_mut(li) {
                        *slot = restored;
                    }
                }
            }
        }
        Ok(kept_any)
    })?;
    Ok(json!({"glyphs": glyphs, "backup": kept_any.then_some(backup), "skipped": skipped}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_civil_utc() {
        assert_eq!(date_time(0), "1970-01-01 00:00");
        assert_eq!(date_time(951_782_400), "2000-02-29 00:00");
        assert_eq!(date_time(1_791_633_900), "2026-10-10 12:05");
        assert_eq!(date_time(-5), "1970-01-01 00:00");
        assert_eq!(date_time(i64::MAX), "9999-12-31 23:59");
    }

    #[test]
    fn layer_ids_avoid_taken_ones() {
        let first = new_layer_id("seed", |_| false).unwrap();
        assert_eq!(first.len(), 36);
        assert_eq!(new_layer_id("seed", |_| false).unwrap(), first);
        let second = new_layer_id("seed", |id| id == first).unwrap();
        assert_ne!(second, first);
        assert_eq!(new_layer_id("seed", |_| true), None);
    }
}
