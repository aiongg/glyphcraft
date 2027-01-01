//! The adjustments of a scan behind a letter: numbers that say how its page is shown ([`glyphcraft_model::ScanPage`]). The file
//! stays as it is, and every number can be changed, hidden or deleted at any time.
//!
//! They belong to the page, so they count for every image of the font that shows it. One glyph can have other values for one of
//! them, or hide it: its image holds those ([`glyphcraft_model::Image::own`]). Which adjustments there are, and their order, is
//! always the page's. They can be changed while the image is locked, and on a page that lies behind locked glyphs too: no outline
//! changes.
//!
//! Commands: `image.addAdjustment`, `image.setAdjustment`, `image.moveAdjustment`, `image.deleteAdjustment`.

use std::sync::Arc;

use glyphcraft_geom::{Point, Rect, Shape as _};
use glyphcraft_model::{Adjustment, AdjustmentKind, Font, Image, Layer, LayerSide, MAX_ADJUSTMENTS, MOST_TILT, ScanPage, metric};
use serde_json::{Map, Value, json};

use super::image::{current, layer_targets};
use super::*;
use crate::params::{Params, TargetKind, Targets};

/// The levels a new adjustment starts with: nothing changes yet.
const ALL_LEVELS: AdjustmentKind = AdjustmentKind::Levels { black: 0.0, white: 1.0 };

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "image.addAdjustment",
            "Add Adjustment",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", kind: \"levels\" | \"invert\" | \"evenPaper\" | \"straighten\", black?, white?: percent of brightness, 0 to 100 (levels: what is darker than `black` becomes black, what is lighter than `white` white), angle?: degrees counterclockwise, -180 to 180 (straighten), tilt?: [across, down] percent, -36 to 36 (straighten: lays a tilted photo flat), to?: index (default: after the others)} add an adjustment to the page the layer's image shows, for every image of the font that shows the same page. The adjustments are applied in their order. A locked image takes it too → {glyph, layer, adjustment: id, adjustments: [{id, kind, hidden, onlyThis, black?, white?, angle?, tilt?}]}",
            has_doc,
            add
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.setAdjustment",
            "Set Adjustment",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", adjustment: id, hidden?: bool, black?, white?: percent, angle?: degrees, tilt?: [across, down] percent, onlyThis?: bool} change the values of an adjustment or hide it, for every image of the page. `onlyThis: true` gives the image of this layer values of its own, which later calls without it change; `onlyThis: false` lets it follow its page again, and the values given count for the page → {glyph, layer, adjustments}",
            has_doc,
            set
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.moveAdjustment",
            "Move Adjustment",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", adjustment: id, to: index} apply an adjustment at another place among those of the page; the first is applied first → {glyph, layer, adjustments}",
            has_doc,
            reorder
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.deleteAdjustment",
            "Delete Adjustment",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", adjustment: id} delete an adjustment of the page, with the values single glyphs have for it → {glyph, layer, adjustments}",
            has_doc,
            delete
        )
        .targets(&[TargetKind::Layer]),
    ]
}

// ── describing ──────────────────────────────────────────────────────────────────────────────────

/// A share as the percent commands take.
fn percent(share: f64) -> f64 {
    (share * 1e8).round() / 1e6
}

/// The adjustments of `image` as they count for it, the first one applied first.
pub(super) fn described(font: &Font, image: &Image) -> Vec<Value> {
    let describe = |one: Adjustment| {
        let mut out = Map::new();
        out.insert("id".into(), json!(one.id));
        out.insert("kind".into(), json!(one.kind.name()));
        out.insert("hidden".into(), json!(one.hidden));
        out.insert("onlyThis".into(), json!(image.own.iter().any(|own| own.id == one.id && own.kind.same_kind(&one.kind))));
        match one.kind {
            AdjustmentKind::Levels { black, white } => {
                out.insert("black".into(), json!(percent(black)));
                out.insert("white".into(), json!(percent(white)));
            }
            AdjustmentKind::Straighten { angle, tilt, .. } => {
                out.insert("angle".into(), json!(angle));
                out.insert("tilt".into(), json!(tilt.map(percent)));
            }
            AdjustmentKind::Invert | AdjustmentKind::EvenPaper => {}
        }
        Value::Object(out)
    };
    font.adjustments_of(image).into_iter().map(describe).collect()
}

fn answer(s: &Session, p: &Params, t: &Targets) -> Result<Value> {
    Ok(json!({ "glyph": t.glyph, "layer": t.layer, "adjustments": described(s.font()?, current(s, p, t)?) }))
}

// ── the page ────────────────────────────────────────────────────────────────────────────────────

const SIDES: [LayerSide; 2] = [LayerSide::Foreground, LayerSide::Background];

/// Runs `change` on every image of the font for which `which` holds.
fn on_images(font: &mut Font, which: impl Fn(&Layer, &Image) -> bool, mut change: impl FnMut(&mut Image, Rect)) {
    let found = |layer: &Layer| SIDES.map(|side| layer.image_on(side).is_some_and(|image| which(layer, image)));
    let names: Vec<String> =
        font.glyphs.iter().filter(|glyph| glyph.layers.iter().any(|layer| found(layer) != [false; 2])).map(|glyph| glyph.name.clone()).collect();
    for name in names {
        let boxes: Vec<Rect> = font.glyph(&name).map(|glyph| glyph.layers.iter().map(|layer| letter_box(font, layer)).collect()).unwrap_or_default();
        let Some(mut glyph) = font.glyphs.get_mut(&name) else { continue };
        for (layer, letter) in glyph.layers.iter_mut().zip(boxes) {
            let found = found(layer);
            for (side, _) in SIDES.into_iter().zip(found).filter(|(_, found)| *found) {
                if let Some(image) = layer.image_on_mut(side) {
                    change(image, letter);
                }
            }
        }
    }
}

/// The room of the letter: from 0 to the width, and from the descender to the ascender of its master.
pub(super) fn letter_box(font: &Font, layer: &Layer) -> Rect {
    let upm = f64::from(font.units_per_em);
    let (low, high) = match font.master(&layer.master) {
        Ok(master) => (font.metric_pos(master, metric::DESCENDER, -upm * 0.2), font.metric_pos(master, metric::ASCENDER, upm * 0.8)),
        Err(_) => (-upm * 0.2, upm * 0.8),
    };
    Rect::new(0.0, low, layer.width, high)
}

/// Gives `image` the place the page is turned around, where it has none: the middle of its mask, else of the letter.
pub(super) fn set_pivot(image: &mut Image, letter: Rect) {
    if image.pivot.is_none() {
        let shown = image.mask.as_ref().and_then(|mask| mask.outline()).map(|outline| outline.bounding_box());
        let Point { x, y } = shown.unwrap_or(letter).center();
        image.pivot = Some((x, y));
    }
}

pub(super) fn straightens(page: &ScanPage) -> bool {
    page.adjustments.iter().any(|one| matches!(one.kind, AdjustmentKind::Straighten { .. }))
}

/// Puts `image`, new on `layer`, on the page its file has adjustments for already.
pub(super) fn join_page(font: &Font, layer: &Layer, image: &mut Image) {
    // Called for each of thousands of images placed at once.
    if font.scans.is_empty() || layer.exports_image() {
        return;
    }
    let images = font.glyphs.iter().flat_map(|glyph| &glyph.layers).flat_map(|layer| SIDES.into_iter().filter_map(|side| layer.image_on(side)));
    if let Some(page) = images.filter(|other| other.scan.is_some() && other.same_page(image)).find_map(|other| font.scan_of(other)) {
        image.scan = Some(page.id.clone());
        if straightens(page) {
            set_pivot(image, letter_box(font, layer));
        }
    }
}

/// An id for the page `image` shows, by what its file holds, so that two fonts of one scan give it the same one.
fn new_id(font: &Font, image: &Image) -> String {
    let file = crate::links::Linked::of(image).map(|linked| linked.sum).or_else(|| image.path.clone()).unwrap_or_default();
    let sum = crate::links::sum_of(format!("{file}#{}", image.page.unwrap_or(1)).as_bytes());
    let stem: String = sum.chars().take(12).collect();
    let mut names = std::iter::once(stem.clone()).chain((2..).map(|n| format!("{stem}-{n}")));
    names.find(|id| font.scans.iter().all(|page| page.id != *id)).unwrap_or(stem)
}

// ── the commands ────────────────────────────────────────────────────────────────────────────────

fn share(p: &Params, key: &str) -> Result<Option<f64>> {
    match p.opt_f64(key)? {
        Some(v) if !(0.0..=100.0).contains(&v) => Err(p.bad(format!("`{key}` must be from 0 to 100, got {v}"))),
        v => Ok(v.map(|v| v / 100.0)),
    }
}

/// `kind` with the values `p` gives.
fn with_values(p: &Params, kind: AdjustmentKind) -> Result<AdjustmentKind> {
    let (black, white, angle) = (share(p, "black")?, share(p, "white")?, p.opt_f64("angle")?);
    let most = MOST_TILT * 100.0;
    let tilt = match p.get("tilt") {
        None | Some(Value::Null) => None,
        Some(_) => match p.array("tilt")?.as_slice() {
            [across, down] => match (across.as_f64(), down.as_f64()) {
                (Some(across), Some(down)) if across.abs() <= most && down.abs() <= most => Some([across / 100.0, down / 100.0]),
                _ => return Err(p.bad(format!("`tilt` must be two numbers from -{most} to {most}"))),
            },
            _ => return Err(p.bad("`tilt` must be [across, down]")),
        },
    };
    let out = match kind {
        AdjustmentKind::Levels { black: was_black, white: was_white } if angle.is_none() && tilt.is_none() => {
            AdjustmentKind::Levels { black: black.unwrap_or(was_black), white: white.unwrap_or(was_white) }
        }
        AdjustmentKind::Straighten { angle: was_angle, tilt: was_tilt, photo } if black.is_none() && white.is_none() => AdjustmentKind::Straighten {
            angle: angle.unwrap_or(was_angle),
            tilt: tilt.unwrap_or(was_tilt),
            // They were found together with the tilt.
            photo: photo.filter(|_| tilt.is_none_or(|tilt| tilt == was_tilt)),
        },
        other if black.is_none() && white.is_none() && angle.is_none() && tilt.is_none() => other,
        other => return Err(p.bad(format!("an adjustment of the kind \"{}\" has no such value", other.name()))),
    };
    out.check().map_err(|why| p.bad(why))?;
    Ok(out)
}

fn index(p: &Params, key: &str) -> Result<Option<usize>> {
    match p.opt_f64(key)? {
        None => Ok(None),
        Some(v) if v >= 0.0 && v.fract() == 0.0 && v <= MAX_ADJUSTMENTS as f64 => Ok(Some(v as usize)),
        Some(v) => Err(p.bad(format!("`{key}` must be the index of an adjustment, got {v}"))),
    }
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("image.addAdjustment", v)?;
    let t = layer_targets(s, &p)?;
    let kind = match p.str("kind")? {
        "levels" => ALL_LEVELS,
        "invert" => AdjustmentKind::Invert,
        "evenPaper" => AdjustmentKind::EvenPaper,
        "straighten" => AdjustmentKind::Straighten { angle: 0.0, tilt: [0.0, 0.0], photo: None },
        other => return Err(p.bad(format!("`kind` must be \"levels\", \"invert\", \"evenPaper\" or \"straighten\", got \"{other}\""))),
    };
    let kind = with_values(&p, kind)?;
    let to = index(&p, "to")?;
    let image = current(s, &p, &t)?.clone();
    let font = s.font()?;
    if t.resolve(font)?.layer.exports_image() {
        return Err(p.bad("the image is a part of the exported glyph, which shows its file as it is"));
    }
    if image.path.is_none() {
        return Err(p.bad("the image names no file"));
    }
    let known = font.scan_of(&image);
    if known.is_some_and(|page| page.adjustments.len() >= MAX_ADJUSTMENTS) {
        return Err(p.bad(format!("a page has at most {MAX_ADJUSTMENTS} adjustments")));
    }
    let mut page = known.cloned().unwrap_or_else(|| ScanPage { id: new_id(font, &image), adjustments: Vec::new() });
    let (is_new, adjustment) = (known.is_none(), page.free_id());
    let to = to.unwrap_or(usize::MAX).min(page.adjustments.len());
    page.adjustments.insert(to, Adjustment { id: adjustment, hidden: false, kind });
    s.edit("Add Adjustment", |font| {
        let id = page.id.clone();
        if is_new {
            // An image can name a page that has no adjustments any more.
            let known: std::collections::HashSet<String> = font.scans.iter().map(|page| page.id.clone()).collect();
            on_images(
                font,
                |layer, other| !layer.exports_image() && other.scan.as_ref().is_none_or(|scan| !known.contains(scan)) && other.same_page(&image),
                |other, _| (other.scan, other.own) = (Some(id.clone()), Vec::new()),
            );
        }
        if straightens(&page) {
            on_images(font, |_, other| other.scan.as_ref() == Some(&id) && other.pivot.is_none(), set_pivot);
        }
        let pages = Arc::make_mut(&mut font.scans);
        match pages.iter_mut().find(|one| one.id == id) {
            Some(one) => *one = page,
            None => pages.push(page),
        }
        Ok(())
    })?;
    let mut out = answer(s, &p, &t)?;
    if let Some(out) = out.as_object_mut() {
        out.insert("adjustment".into(), json!(adjustment));
    }
    Ok(out)
}

/// The id of the page of the addressed image, and the place of the adjustment `p` names.
fn named(s: &Session, p: &Params, t: &Targets) -> Result<(String, usize)> {
    let (font, image) = (s.font()?, current(s, p, t)?);
    let id = p.opt_f64("adjustment")?.ok_or_else(|| p.bad("`adjustment` is missing"))?;
    let page = font.scan_of(image).ok_or_else(|| p.bad("the image has no adjustments"))?;
    let at = page.adjustments.iter().position(|one| f64::from(one.id) == id);
    Ok((page.id.clone(), at.ok_or_else(|| p.bad(format!("the image has no adjustment {id}")))?))
}

/// Runs `change` on the adjustments of the page `id`.
fn change_page<T>(font: &mut Font, p: &Params, id: &str, change: impl FnOnce(&mut Vec<Adjustment>) -> Option<T>) -> Result<T> {
    let page = Arc::make_mut(&mut font.scans).iter_mut().find(|page| page.id == id);
    page.and_then(|page| change(&mut page.adjustments)).ok_or_else(|| p.bad("the image has no such adjustment"))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("image.setAdjustment", v)?;
    let t = layer_targets(s, &p)?;
    let (id, at) = named(s, &p, &t)?;
    let image = current(s, &p, &t)?;
    let page = s.font()?.scan_of(image).and_then(|page| page.adjustments.get(at)).cloned().ok_or_else(|| p.bad("the image has no adjustments"))?;
    let own = image.own.iter().find(|own| own.id == page.id && own.kind.same_kind(&page.kind));
    let only_this = match p.get("onlyThis") {
        None | Some(Value::Null) => own.is_some(),
        Some(_) => p.bool_or("onlyThis", false)?,
    };
    let was = own.filter(|_| only_this).unwrap_or(&page);
    let now = Adjustment { id: page.id, hidden: p.bool_or("hidden", was.hidden)?, kind: with_values(&p, was.kind)? };
    s.edit("Set Adjustment", |font| {
        let mut glyph = font.glyphs.get_mut(&t.glyph).ok_or_else(|| p.bad("the glyph is gone"))?;
        let layer = glyph.layers.iter_mut().find(|layer| Some(&layer.id) == t.layer.as_ref());
        if let Some(image) = layer.and_then(|layer| layer.image_on_mut(t.side)) {
            let others = image.own.iter().filter(|own| own.id != now.id).cloned();
            let own: Vec<Adjustment> = others.chain(only_this.then(|| now.clone())).collect();
            if own != image.own {
                image.own = own;
            }
        }
        drop(glyph);
        if !only_this && now != page {
            change_page(font, &p, &id, |list| list.get_mut(at).map(|one| *one = now))?;
        }
        Ok(())
    })?;
    answer(s, &p, &t)
}

fn reorder(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("image.moveAdjustment", v)?;
    let t = layer_targets(s, &p)?;
    let (id, at) = named(s, &p, &t)?;
    let to = index(&p, "to")?.ok_or_else(|| p.bad("`to` is missing"))?;
    s.edit("Move Adjustment", |font| {
        change_page(font, &p, &id, |list| {
            let one = (at < list.len()).then(|| list.remove(at))?;
            list.insert(to.min(list.len()), one);
            Some(())
        })
    })?;
    answer(s, &p, &t)
}

fn delete(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("image.deleteAdjustment", v)?;
    let t = layer_targets(s, &p)?;
    let (id, at) = named(s, &p, &t)?;
    s.edit("Delete Adjustment", |font| {
        let gone = change_page(font, &p, &id, |list| (at < list.len()).then(|| list.remove(at)))?;
        let page = font.scans.iter().find(|page| page.id == id);
        let (empty, turned) = (page.is_none_or(|page| page.adjustments.is_empty()), page.is_some_and(straightens));
        on_images(
            font,
            |_, image| {
                let on = image.scan.as_ref() == Some(&id);
                on && (empty || (!turned && image.pivot.is_some()) || image.own.iter().any(|own| own.id == gone.id))
            },
            |image, _| {
                image.own.retain(|own| own.id != gone.id);
                if empty {
                    image.scan = None;
                }
                // The next one that straightens turns the page around where the letter is by then.
                if !turned {
                    image.pivot = None;
                }
            },
        );
        if empty {
            Arc::make_mut(&mut font.scans).retain(|page| page.id != id);
        }
        Ok(())
    })?;
    answer(s, &p, &t)
}
