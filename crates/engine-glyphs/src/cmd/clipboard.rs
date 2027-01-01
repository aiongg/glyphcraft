//! Edit menu: Cut, Copy and Paste; File › Import › Outlines.
//!
//! The engine never touches the system clipboard. Copy and Cut return the clipboard text in three
//! flavours (our JSON fragment, an SVG document for drawing apps and a GLIF document for other
//! font editors), Paste takes clipboard text in its parameters (and a drawing app's PDF flavour as
//! base64), and the desktop shell moves the data to and from the system clipboard.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_fontinfo::ScaleError;
use glyphcraft_geom::{Point, Rect, Segment, Vec2, bounds, round_to_grid};
use glyphcraft_hinting::ps::is_ps;
use glyphcraft_hinting::{Copied as CopiedShape, hints_on};
use glyphcraft_io_pdf as io_pdf;
use glyphcraft_io_svg::clipboard::{self, Fragment, FragmentGuide, FragmentShape, GuideScope as FragmentScope};
use glyphcraft_io_svg::{
    Placement, glyph_name_for_file, is_on_baseline, looks_like_eps, looks_like_svg, on_baseline, read_eps, read_svg, read_svg_painted, shapes_to_svg,
};
use glyphcraft_io_ufo::glif;
use glyphcraft_model::guide_data::{self, Link};
use glyphcraft_model::guide_follow::{can_place, place_x, placed_x};
use glyphcraft_model::plist::openstep::{self, Dialect};
use glyphcraft_model::plist::{Array, Dict, Number, Str, Value as PlistValue};
use glyphcraft_model::{
    Anchor, Component, Font, Glyph, Guide, Hint, Layer, LayerParts, LayerPartsMut, LayerSide, MAX_COORDINATE, MAX_GLYPHS, MAX_LAYER_GUIDES,
    MAX_NAME_LEN, NodeKind, Path, Shape, ShapeId, Transform, metric,
};
use serde_json::{Map, Value, json};

use super::clipboard_hints::{self, Fitting};
use super::clipboard_masters::{CopiedFrom, Drawn, Each, Gets, Hand, Most, Open, Others, TOO_MUCH, Taker};
use super::common::{grid, in_range};
use super::keep_marks::Marks;
use super::node::{TOGETHER, is_together, shift_hints};
use super::paste_scale::{self, PasteScale};
use super::widths::new_layer_width;
use super::*;
use crate::EngineError;
use crate::params::{GuideRef, GuideScope, Params, TargetKind, Targets};

/// Most files one `file.importOutlines` call reads.
pub const MAX_IMPORT_FILES: usize = 4096;
/// Most nodes one `file.importOutlines` call adds, over all its files.
pub(super) const MAX_IMPORT_NODES: usize = 2_000_000;
/// How far the height of a drawing's page may be from the letter field's to count as the same, in units: drawing
/// apps round a page to whole points.
pub(super) const SAME_HEIGHT: f64 = 1.0;
/// Largest PDF `edit.paste` reads from the clipboard, in bytes.
const MAX_PASTED_PDF_BYTES: usize = 64 << 20;
/// Largest GLIF or `.glyphs` text `edit.paste` reads, in bytes.
const MAX_PASTED_TEXT: usize = 4 << 20;
/// The master id of the minimal document a pasted `.glyphs` layer is read through, and of the
/// layer a GLIF is read into.
const PASTED_MASTER: &str = "m01";
/// Most masters the layers of a pasted `.glyphs` text may name.
const MAX_PASTED_MASTERS: usize = 1_024;
/// Keys that make a `.glyphs` dictionary without a `glyphname` a layer.
const LAYER_KEYS: &[&str] = &["shapes", "paths", "components", "anchors", "width", "layerId"];

const COPY_TARGETS: &[TargetKind] =
    &[TargetKind::Layer, TargetKind::Points, TargetKind::Segments, TargetKind::Shapes, TargetKind::Anchors, TargetKind::Guides];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "edit.cut",
            "Cut",
            ["Edit"],
            Some("Cmd+X"),
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", points?: [[shape, node]], segments?: [[shape, node]], shapes?: [index], anchors?: [name], guides?: [{scope: local|global, index}], annotations?: [index], image?: bool, everyMaster?: bool (default false)} copies the targets as edit.copy does, then deletes them with edit.delete, as one undo step; a PostScript hint that goes along with its nodes is removed too, where a deletion leaves it as numbers. Without a target list it cuts what edit.copy copies. `everyMaster: true` puts the same into `json` as with edit.copy, and still takes the targets from this layer only; as a step of command.batch with `everyMaster` the cut also takes them from each layer that matches, as edit.delete does there, and all there is from the layer it names only. A locked glyph refuses it, and so do `corners`, `caps`, `segmentComponents` and `brushes`: attachments are copied, not cut → {json: string, svg: string, glif?: string, selection, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}] (the other layers, as a step of command.batch with `everyMaster`)}",
            has_doc,
            cut
        ).own_text(const { &["glif", "json", "svg"] })
        .targets(COPY_TARGETS),
        cmd!(
            query "edit.copy",
            "Copy",
            ["Edit"],
            Some("Cmd+C"),
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", points?: [[shape, node]], segments?: [[shape, node]], shapes?: [index], anchors?: [name], guides?: [{scope: local|global, index}], annotations?: [index], image?: bool, everyMaster?: bool (default false)} the targets as clipboard text, at their own coordinates; our fragment also states the font's units per em, for a paste into another font. A path is copied whole when it is in `shapes` or every on-curve node of it is in `points`; otherwise each run of its selected segments (both end nodes in `points`, or the segment in `segments`) becomes an open path. Without a target list the whole side of the layer is copied with its local guides. With `annotations` and no other target list it copies those notes, with `image: true` the picture behind the letter (its file and how it is placed, not the file’s content); otherwise images, notes and shapes the model keeps unread are not copied. What hangs on the copied nodes goes along in the fragment: corner, cap and segment components, brushes, PostScript hints and TrueType instructions whose nodes are all copied; of a piece of a path a corner with the segments on both sides of it, and a cap, a segment component or a brush with its own segment. `glif` holds the copied outlines, components, anchors and local guides as a GLIF document (format 2) for other font editors; it is left out when they cannot be written as one. With a Point To Unit Ratio parameter on the master (else the font), the SVG is written in points, that many font units to the point, with its size in pt. With `everyMaster: true` the fragment also holds the masters of the font and the same parts as every other layer draws them that blends with this one and has the same shapes and node types, for an edit.paste that gives each master its own: shapes and nodes by their place in the list, anchors by their name; the parts of more than 64 other layers, or more than 50,000 nodes, shapes and anchors in them, are left out, and only the masters are named (up to 1024). With `glyphs: [names]` (and `master?: id`, the master shown) it copies those glyphs whole instead, for edit.paste and edit.pasteSpecial; `shown?: {layer: id, side?: \"foreground\" | \"background\"}` then names the drawing shown of a single glyph, which edit.paste with `intoGlyph` pastes and `svg` and `glif` hold (without `shown` it is the one of the master shown, `svg` holds the glyphs side by side and there is no `glif`); with `corners: [hint index]` it copies those corner components without their nodes, for edit.paste onto other nodes; with `caps`, `segmentComponents` or `brushes: [hint index]` (one of them) it copies those attachments without their segments, for edit.paste onto other segments → {json: our clipboard fragment, svg: an SVG document for other apps, glif?: a GLIF document, skipped?: shapes left out} | {json: the copied glyphs, glyphs: [names], svg?: the drawing in `shown`, without it all the glyphs side by side on the master, glif?: the drawing in `shown`} | {json: the copied corners, corners: count} | {json: the copied attachments, caps | segmentComponents | brushes: count}",
            has_doc,
            copy
        ).own_text(const { &["glif", "json", "svg"] })
        .targets(COPY_TARGETS),
        cmd!(
            "edit.paste",
            "Paste",
            ["Edit"],
            Some("Cmd+V"),
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", json?: string, glif?: string, glyphs?: string, svg?: string, pdf?: base64, text?: string, at?: [x, y], points?: [[shape, node]], scale?: bool (default true), holes?: bool (default false), fillOthers?: bool (default false), intoGlyph?: bool (default false), onExisting?: \"copy\" | \"keep\" (default copy)} adds clipboard contents to the layer. With `holes`, a pasted closed path that lies wholly inside one that was there and crosses none runs against the smallest one around it, so that it is a hole there, or filled inside a hole. `json` is our fragment, `glif` a GLIF document (a `<glyph>` root, as UFO editors copy a glyph) whose contours, components, anchors and guides are pasted, `glyphs` `.glyphs` source text: a glyph dictionary (`{glyphname = A; layers = (...);}`), whose first master layer is pasted, a layer dictionary (`{shapes = (...); width = 600;}`), or a list of glyph dictionaries, each added as a new glyph as copied glyphs are (below), its masters matched to the font's by id, else in order; `glif` and `glyphs` are read up to 4 MiB, `svg` a drawing read at one font unit per SVG unit, `pdf` a drawing app's PDF clipboard data as base64 (at most 64 MiB), read as outlines at one font unit per point with the page's left edge at x = 0, `text` any of `json`, `glif`, `glyphs` or `svg`, told apart by its content. `json` wins, then `glif`, `glyphs`, `svg` and `pdf`: a flavour that cannot be read gives way to the next one given. Things copied in a font of other units per em (our fragment and copied glyphs say which) are scaled to this font's: nodes, handles, anchors, guides, hints, stroke widths, advance widths, component offsets, images and the lengths in metrics keys, rounded to the grid; component scales and angles are kept, and `scale: false` pastes the numbers as they are. The other flavours name no units per em and are never scaled. A scaling that would pass ±32768 units is refused. With `at` the bottom left of the pasted things' box lands there. Without it an `svg` or `pdf` whose page (the SVG's `viewBox`, or its width and height) is as high as the letter field, from the master's descender to its ascender, keeps its place in it, the top of the page at the ascender, and any other one is moved up or down until its lowest point is on the baseline; everything else keeps its coordinates, the SVG that edit.copy gives too. Coordinates are rounded to the font's grid unless its spacing is 0, except where a master gets its own back unmoved (below). A pasted anchor replaces the layer's anchor of the same name, global guides go to the layer's master. What hung on the copied nodes hangs on the pasted ones. Left out are a corner, cap, segment component or brush whose glyph this font does not have or that would be part of its own glyph, TrueType Delta instructions from a font of another family, and what a layer has no room for; an instruction takes the zone or stem that has the same name in this font, and finds its own when there is none. `warnings` says so. As a step of command.batch with `everyMaster`, a fragment that edit.copy or edit.cut made with `everyMaster` gives each layer that matches this one its own shapes and anchors, this one too, moved and scaled alike, when the font has the masters of the one it is from: the same ids at the same places on the same axes. Another layer the fragment has nothing for is left alone and listed with `why: \"nothing\"`; with `fillOthers`, in another glyph than the fragment names as its own, it gets the same shapes as this one instead (`filled: true`), with the hints and instructions on them only where the hints of its master count, and of the anchors those it lacks: one it has stays, and a layer that lacks nothing is left alone. Another glyph is one of another name, or one in another document while the one copied from is open too, which is known of a copy made in the same run of the app, and never in the browser. This one gets the parts as they were copied when the fragment has no entry for it, and nothing when the entry is empty, but where `fillOthers` counts those of the copied anchors that it lacks. A layer that cannot take its shapes, as when they would lie out of range there, is left alone and listed too. Where this layer gets its own, and nothing is moved or scaled, the shapes, anchors and guides keep their coordinates, also beside the grid. A fragment of a font with other masters, or without that part, is pasted as outside such a batch. `outOfBounds` is true when the pasted box lies more than half an em outside the glyph box, and `correction` is the move that puts its bottom left at the origin. A locked glyph refuses it. When `json` or `text` holds copied glyphs (edit.copy with `glyphs`), each is added as a new glyph at its place in the default sort order, with the first free counter suffix (A.001) and no code points when its name is taken, and no `glyph` is needed; a code point that another glyph has stays with that one, with a warning; the base glyphs, corners, caps and brushes they are drawn with come along where the font has no glyph of the name (`baseGlyphs` lists them), and one the font has stays as it is; masters without a partner in the other font are named in a warning; an intermediate layer that would stand where another source of the glyph does becomes a backup layer, with a warning. With `intoGlyph` a single copied glyph is not added: its drawing goes into the layer, as when edit.copy had made a fragment of it with `everyMaster` that holds every layer that matches (up to 1,024), however many nodes that is, taken from the drawing shown when it was copied; the width, the kerning groups, the anchors and all else of `glyph` stay, and of the copied anchors each layer gets those it lacks, and a warning names the base glyphs of its components that this font lacks. Several copied glyphs go into the layer side by side, each moved right by the widths before it, without their anchors, hints and guides, and no glyph is added. With `onExisting: \"keep\"`, a copied glyph whose name the font has is not added and the font's stays as it is (`kept` lists them); to replace it instead, use edit.pasteSpecial with mode sameName. Copied corner components (edit.copy with `corners`) go onto the nodes in `points`: one corner onto every node, several onto as many nodes in order; any other selection is refused. Each is turned to fit: on a node where the level edge ends instead of begins, or the other way round, it is mirrored and its alignment changes sides, and where no edge is level it goes on as it was copied. One that would reach past the end of a side is refused. Copied caps, segment components and brushes go onto the segments whose two end nodes are in `points` and those in `segments: [[shape, node]]` (by their end node), a cap onto straight segments only: one onto every segment, several onto as many segments in path order; a selection with no such segment is refused. `matchLayers?: bool | \"together\"` puts copied corners, caps, segment components and brushes also onto the same nodes of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types, in the same undo step, and command.batch with `everyMaster` asks for it; a master or intermediate layer that differs is left alone and listed in `skipped`, and with \"together\", which edit.pasteTarget and such a batch give, so is one on which they cannot sit, where `true` refuses the paste ({glyph, layer, reason}, the master's name in the reason) → {pasted: count, flavour: \"json\" | \"glif\" | \"glyphsText\" | \"svg\" | \"pdf\" | \"glyphs\" | \"corners\" | \"caps\" | \"segmentComponents\" | \"brushes\", glyphs?: [names], corners?: [hint index], caps?, segmentComponents?, brushes?: [hint index], renamed?: [{from, to}], baseGlyphs?: [names] (added with the copied glyphs), kept?: [names] (with onExisting keep), outOfBounds: bool, bounds?: [xMin, yMin, xMax, yMax], correction?: [dx, dy], notes?: that text or pictures of an SVG or PDF were not pasted, scaled?: {from, to} (units per em, when the paste was scaled), matched?: [{glyph, layer, shapes: [index], anchors: [name], filled?: true}] (what the other layers got) and skippedLayers?: [{glyph, layer, reason, why?}] (when each master gets its own), warnings?: [string] (shapes kept at their old size, layers that became backup layers, what hung on the copied nodes and was left out or changed), selection}",
            has_doc,
            paste
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "edit.pasteColorDrawing",
            "Paste Color Drawing",
            [],
            None,
            "{json: string (what edit.copy returns for the whole drawing of a color layer), glyphs: [names], colorsOnly?: bool (default false), scale?: bool (default true)} gives each glyph the copied color drawing in every master, as one undo step: in a master where the copied glyph has its own drawing in that color, that one. A glyph that has such a drawing keeps it, and the shapes are added to it. With `colorsOnly` each glyph gets a color drawing of its own shape in the copied colors, or has the one it has painted in them: the letter in the color of the copied letter, its marks in that of the copied marks. Marks are the components whose glyph is a mark. A component of a letter with marks is replaced by its own components where the two colors differ. A copied drawing of a letter alone, or of marks alone, gives everything its color; where one of the two is unpainted, that part of each glyph stays as it is. A copied drawing with several colors in the letter or in its marks is refused. A locked glyph is left out and listed in `skipped` → {glyphs: [changed], skipped: [{glyph, reason}]}",
            has_doc,
            super::clipboard_color::paste
        ),
        cmd!(
            "file.importOutlines",
            "Outlines…",
            ["File", "Import"],
            None,
            "{files: [paths], glyphs?: [names], layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", onMissingGlyph?: \"add\" | \"skip\" (default skip), scale?: \"unscaled\" | \"em\" (default unscaled), as?: \"icons\" | \"glyphs\" | \"part\", size?: \"artboard\" | \"capHeight\" | \"xHeight\" | \"original\", width?: \"artboard\" | \"sidebearings\" | \"keep\" (default artboard), sidebearings?: number (default 50 of 1000 units per em), unicodeFrom?: hex | number | \"none\" (default the first free code from E000), names?: [name | null], existing?: \"replace\" | \"add\" | \"skip\" | [these or null], allMasters?: bool (default false)} imports SVG, EPS or PDF files (EPS by its `%!` or DOS EPS header, PDF by its `%PDF-` header) as outlines, added to the glyph's layer after its shapes, as one undo step. Each file goes to the glyph named by its base name (A.svg into A), or to the glyph at the same position in `glyphs`. A file whose glyph does not exist is listed in `unmatched`, or with add the glyph is created. unscaled reads one font unit per SVG unit, or per point of a PDF or EPS. A drawing whose box (`viewBox` or width and height, page, bounding box) is as high as the letter field, from the master's descender to its ascender, keeps its place in it, the top of the box at the ascender; any other drawing is moved up or down until its lowest point is on the baseline. em scales the drawing's box to the em with its top edge at the ascender. Coordinates are rounded to the grid; styling is dropped and named in `notes`; a PDF path's line width is kept as its stroke width; with `as` an SVG is read as it looks in one color: lines keep their thickness, white is cut out of what is below it, and what has no paint is not read. A PDF gives the paths of its first page. A file whose glyph is locked is listed in `skipped`. A file that cannot be read is listed in `failed`; when no file is imported and one failed, the command fails. At most 4096 files and 2,000,000 nodes. With `as` icons or glyphs each file becomes a glyph of its own, drawn in every master, and `glyphs`, `layer`, `side`, `allMasters`, `onMissingGlyph` and `scale` are refused; the parameters from `size` on are for `as` only. icons: the category is Symbol, and the codes go up from `unicodeFrom` in the order of the files, past those the font has. glyphs: code and category follow from the name. size: artboard puts the artboard from the descender to the ascender (a drawing without one becomes as high as a capital), capHeight and xHeight make the drawing that high on the baseline, original takes a unit of the file for a unit of the font; the default is artboard when an SVG file has one, else capHeight. width: the artboard's, or the drawing's with `sidebearings` on both sides, which a drawing without an artboard always gets. `names` has one entry for each file, null for the file's own name. `existing` says what a file does whose name is taken, for all or for each file: add puts it beside the other as name.1; the default is replace for a glyph with nothing drawn, and for icons also for a glyph with a code of the private use area, else add. An SVG icon with a gradient, more than one color, or a color with white also gets a full-color layer in every master, where a clipped, masked or filtered part is drawn without that; `notes` says when colors were left out. part: the one file is drawn in the one glyph of `glyphs`, after the shapes of `layer` on `side`, at `size`; its name, code and category stay, and `unicodeFrom`, `names` and `existing` are refused. With `allMasters`, and while the glyph has no drawing in any master, it goes into every master, fitted to each; on a background, and on a layer that is no master's, it stays alone. width keep leaves the advance width, which is the default for a glyph with a drawing and the only one on a background; the artboard's left edge then goes to 0, and with original nothing moves sideways. file.importPlan tells what it would do → {imported: [{file, glyph, paths, unicode?, layers?: [ids] (with part), notes?}], added: [names], replaced?: [names] (with icons and glyphs), leftOut?: [files] (with icons and glyphs), unmatched: [files], failed: [{file, error}], skipped: [{file, glyph, reason}], selection? (with part): the new paths on `layer`}",
            has_doc,
            import_outlines
        ).files(const { &[FileParam::read("files")] }),
    ]
}

// ── Copy and cut ────────────────────────────────────────────────────────────────────────────────

/// What a copy takes from one layer.
struct Copied {
    /// The copied things as a target object: what a cut deletes.
    targets: Targets,
    /// Shapes left out: images and shapes the model keeps unread.
    skipped: usize,
    json: String,
    svg: String,
    glif: Option<String>,
    /// Why the fragment does not hold the same parts of the other masters, when it was asked to.
    alone: Option<String>,
}

fn copy(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("edit.copy", p)?;
    if p.get("glyphs").is_some() {
        return super::glyph_set::copy_glyphs(s, &p);
    }
    if p.get("corners").is_some() {
        return super::corner::copy_corners(s, &p);
    }
    if let Some(copied) = super::attach_clipboard::copy(s, &p)? {
        return Ok(copied);
    }
    if let Some(copied) = super::thing_clipboard::copy(s, &p)? {
        return Ok(copied);
    }
    let mut c = gather(s.font()?, CopiedFrom::active(s)?, &p)?;
    // The whole drawing of a color layer says that it is one, also when all its shapes are selected.
    let t = Targets::parse(&p)?;
    if t.side == LayerSide::Foreground {
        let font = s.font()?;
        let layer = t.resolve(font)?.layer;
        if !t.has_lists() || has_every_shape(layer, &t, grid(font)) {
            c.json = super::clipboard_color::mark(font, &t.glyph, layer, c.json);
        }
    }
    let mut out = json!({"json": c.json, "svg": c.svg});
    if let Some(o) = out.as_object_mut() {
        if let Some(glif) = c.glif {
            o.insert("glif".into(), json!(glif));
        }
        if c.skipped > 0 {
            o.insert("skipped".into(), json!(c.skipped));
        }
    }
    Ok(out)
}

fn cut(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("edit.cut", p)?;
    // Without this, `corners` would be ignored and the cut would take the whole layer.
    if p.get("corners").is_some() {
        return Err(p.bad("corner components cannot be cut: copy them with edit.copy, then remove them from their nodes"));
    }
    super::attach_clipboard::refuse_cut(&p)?;
    if let Some(cut) = super::thing_clipboard::cut(s, &p)? {
        return Ok(cut);
    }
    let c = gather(s.font()?, CopiedFrom::active(s)?, &p)?;
    if let Ok(r) = c.targets.resolve(s.font()?) {
        crate::check_unlocked(r.glyph)?;
    }
    let mut targets = c.targets.to_json();
    if is_together(&p) {
        if let Some(why) = c.alone {
            return Err(p.bad(why));
        }
        if let Some(targets) = targets.as_object_mut() {
            targets.insert("matchLayers".into(), json!(TOGETHER));
        }
    }
    let deleted = s.one_step("Cut", |s| {
        let font = s.font()?;
        let (t, step) = (Targets::parse(&p)?, grid(font));
        let r = t.resolve(font)?;
        let mut layers = vec![r.layer.id.clone()];
        let was = r.glyph.clone();
        let deleted = s.execute("edit.delete", &targets)?;
        let matched = deleted.get("matched").and_then(Value::as_array).into_iter().flatten();
        layers.extend(matched.filter_map(|entry| entry.get("layer")?.as_str()).map(str::to_string));
        take_loose_stems(s, &was, &layers, &t, step)?;
        Ok(deleted)
    })?;
    let selection =
        deleted.get("selection").cloned().unwrap_or_else(|| Targets::new("edit.cut", c.targets.glyph.clone(), c.targets.layer.clone()).to_json());
    let mut out = json!({"json": c.json, "svg": c.svg, "selection": selection});
    if let Some(o) = out.as_object_mut() {
        if let Some(glif) = c.glif {
            o.insert("glif".into(), json!(glif));
        }
        for key in ["matched", "skipped"] {
            if let Some(list) = deleted.get(key) {
                o.insert(key.into(), list.clone());
            }
        }
    }
    Ok(out)
}

/// Removes the PostScript hints that a cut took along from those `layers` of the glyph, which was `was`. Where its nodes are deleted
/// a hint stays as numbers, and the paste brings it back on the nodes: both would be there.
fn take_loose_stems(s: &mut Session, was: &Glyph, layers: &[String], t: &Targets, step: f64) -> Result<()> {
    let mut taken: Vec<(&str, HashSet<ShapeId>)> = Vec::new();
    for layer in was.layers.iter().filter(|layer| layers.contains(&layer.id)) {
        let hints = hints_on(layer, t.side);
        if !hints.iter().any(is_ps) {
            continue;
        }
        let hung = picked(layer, t.side, t, step).hung;
        let ids = hung.iter().filter_map(|at| hints.get(*at)).filter(|hint| is_ps(hint)).map(|hint| hint.id);
        taken.push((layer.id.as_str(), ids.filter(|id| !id.is_none()).collect()));
    }
    taken.retain(|(_, ids)| !ids.is_empty());
    if taken.is_empty() {
        return Ok(());
    }
    s.edit("Cut", |font| {
        let mut glyph = font.glyph_mut(&was.name)?;
        for (id, ids) in &taken {
            let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.id == *id) else { continue };
            let stays = |hint: &Hint| !(ids.contains(&hint.id) && clipboard_hints::is_loose(hint));
            match t.side {
                LayerSide::Foreground => layer.info.hints.retain(stays),
                LayerSide::Background => {
                    if let Some(background) = layer.info.background.as_mut() {
                        background.hints.retain(stays);
                    }
                }
                LayerSide::Mask | LayerSide::BackgroundMask => {}
            }
        }
        Ok(())
    })
}

/// The targets of `p` as a clipboard fragment and its two flavours. `from` names the document that `font` is in.
fn gather(font: &Font, from: CopiedFrom, p: &Params) -> Result<Copied> {
    let t = Targets::parse(p)?;
    let r = t.resolve(font)?;
    let parts = r.parts;
    let mut copied = Targets::new(p.command(), t.glyph.clone(), t.layer.clone());
    copied.side = t.side;
    let mut fragment =
        Fragment { units_per_em: Some(font.units_per_em), glyphs_version: Some(paste_scale::mask_version(font)), ..Fragment::default() };
    let Picked { shapes, places, hints, skipped, .. } = picked(r.layer, t.side, &t, grid(font));
    (fragment.shapes, fragment.hints) = (shapes, hints);
    if !t.has_lists() {
        copied.shapes = places.keys().copied().collect();
        (fragment.anchors, fragment.guides) = beside(parts);
        copied.anchors = parts.anchors.iter().map(|a| a.name.clone()).collect();
        copied.guides = (0..parts.guides.len()).map(|index| GuideRef { scope: GuideScope::Local, index }).collect();
    } else {
        let whole: BTreeSet<usize> = t.shapes.iter().copied().collect();
        let names: HashSet<&str> = t.anchors.iter().map(String::as_str).collect();
        fragment.anchors = parts.anchors.iter().filter(|a| names.contains(a.name.as_str())).cloned().collect();
        let mut guides = t.guides.clone();
        guides.sort_by_key(|g| (g.scope == GuideScope::Global, g.index));
        for g in &guides {
            let (scope, guide) = match g.scope {
                GuideScope::Local => (FragmentScope::Local, parts.guides.get(g.index)),
                GuideScope::Global => (FragmentScope::Global, r.master.guides.get(g.index)),
            };
            if let Some(guide) = guide {
                fragment.guides.push(FragmentGuide { scope, guide: guide.clone() });
            }
        }
        copied.points = t.points.iter().copied().filter(|(shape, _)| !whole.contains(shape)).collect();
        copied.segments = t.segments.iter().copied().filter(|(shape, _)| !whole.contains(shape)).collect();
        copied.shapes = whole.iter().copied().filter(|i| matches!(parts.shapes.get(*i), Some(Shape::Path(_) | Shape::Component(_)))).collect();
        copied.anchors = t.anchors.clone();
        copied.guides = t.guides.clone();
    }
    link_guides(&mut fragment, &places);
    if fragment.is_empty() {
        return Err(p.bad("nothing to copy: select a shape, both nodes of a segment, an anchor or a guide"));
    }
    let mut alone = None;
    if p.bool_or("everyMaster", false)? || is_together(p) {
        Others { masters: fragment.masters, alone } = super::clipboard_masters::others((font, from), r.glyph, r.layer, (&t, &fragment), Most::COPIED);
    }
    fragment.hinting = clipboard_hints::hinting_for_fragment(font, &fragment);
    let too_large = |json: &std::result::Result<String, clipboard::ClipboardError>| matches!(json, Err(clipboard::ClipboardError::TooLarge { .. }));
    let mut json = clipboard::encode(&fragment);
    if too_large(&json)
        && let Some(masters) = fragment.masters.as_mut().filter(|masters| !masters.layers.is_empty())
    {
        masters.layers.clear();
        alone = Some(TOO_MUCH.into());
        json = clipboard::encode(&fragment);
    }
    if too_large(&json) && fragment.masters.take().is_some() {
        // The parts of the layer in hand alone may just fit.
        json = clipboard::encode(&fragment);
    }
    let json = json.map_err(|e| p.bad(e.to_string()))?;
    let (svg, glif) = for_others(font, &t.glyph, r.layer, &fragment).map_err(|why| p.bad(why))?;
    Ok(Copied { targets: copied, skipped, json, svg, glif, alone })
}

/// What other apps read of the copy `fragment` of `layer`: its shapes as an SVG document, and all of it as a GLIF one.
pub(super) fn for_others(font: &Font, glyph: &str, layer: &Layer, fragment: &Fragment) -> std::result::Result<(String, Option<String>), String> {
    let shapes: Vec<Shape> = fragment.shapes.iter().cloned().map(FragmentShape::into_shape).collect();
    let master = layer.master.as_str();
    let svg = shapes_to_svg(&shapes, &|c: &Component| font.component_outline(c, master).ok(), None).map_err(|e| e.to_string())?;
    let svg = super::clipboard_scale::scale_copy(font, master, &shapes, svg).map_err(|e| e.to_string())?;
    Ok((on_baseline(&svg), glif_text(glyph, layer.width, fragment)))
}

/// The anchors and local guides of one side of a layer.
fn beside(parts: LayerParts) -> (Vec<Anchor>, Vec<FragmentGuide>) {
    let guides = parts.guides.iter().map(|g| FragmentGuide { scope: FragmentScope::Local, guide: g.clone() }).collect();
    (parts.anchors.to_vec(), guides)
}

/// Has the local guides of a copy follow its own shapes: `places` says where each of the layer's is.
fn link_guides(fragment: &mut Fragment, places: &BTreeMap<usize, usize>) {
    for g in fragment.guides.iter_mut().filter(|g| g.scope == FragmentScope::Local) {
        relink(&mut g.guide, |shape| places.get(&shape).copied());
    }
}

/// All that `layer` of `glyph` draws on `side`, as a copy without a target list takes it, and the targets of that copy.
pub(super) fn whole_side(glyph: &str, layer: &Layer, side: LayerSide) -> (Targets, Fragment) {
    let mut t = Targets::new("edit.copy", glyph, Some(layer.id.clone()));
    t.side = side;
    let parts = layer.parts(side);
    // Whole shapes: nothing goes to the grid.
    let Picked { shapes, places, hints, .. } = picked(layer, side, &t, 0.0);
    let (anchors, guides) = beside(parts);
    let mut fragment = Fragment { shapes, anchors, guides, hints, ..Fragment::default() };
    link_guides(&mut fragment, &places);
    (t, fragment)
}

/// The shapes that a copy takes from one side of a layer.
pub(super) struct Picked {
    pub shapes: Vec<FragmentShape>,
    /// Where each whole one is in `shapes`, by its place in the layer.
    pub places: BTreeMap<usize, usize>,
    /// What hangs on them, which counts them as `shapes` has them.
    pub hints: Vec<Hint>,
    /// Which ones of the layer these are, by their index there.
    pub hung: Vec<usize>,
    /// How many were left out: images and shapes the model keeps unread.
    pub skipped: usize,
}

/// What `t` names of the shapes on `side` of `layer`, in their order: those in `shapes`, and the selected pieces of the other paths; all of
/// them without a target list. `step` is the grid's.
pub(super) fn picked(layer: &Layer, side: LayerSide, t: &Targets, step: f64) -> Picked {
    let parts = layer.parts(side);
    let whole: BTreeSet<usize> = if t.has_lists() { t.shapes.iter().copied().collect() } else { (0..parts.shapes.len()).collect() };
    let mut nodes: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &(shape, node) in t.points.iter().filter(|(shape, _)| !whole.contains(shape)) {
        nodes.entry(shape).or_default().insert(node);
    }
    let mut ends: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &(shape, node) in t.segments.iter().filter(|(shape, _)| !whole.contains(shape)) {
        ends.entry(shape).or_default().insert(node);
    }
    let partial: BTreeSet<usize> = nodes.keys().chain(ends.keys()).copied().collect();
    let none = BTreeSet::new();
    let mut out = Picked { shapes: Vec::new(), places: BTreeMap::new(), hints: Vec::new(), hung: Vec::new(), skipped: 0 };
    let mut copied: Vec<CopiedShape> = Vec::new();
    for &i in whole.union(&partial) {
        let Some(shape) = parts.shapes.get(i) else { continue };
        if whole.contains(&i) {
            match FragmentShape::from_shape(shape) {
                Some(f) => {
                    out.places.insert(i, out.shapes.len());
                    copied.push(CopiedShape::whole(i, out.shapes.len()));
                    out.shapes.push(f);
                }
                None => out.skipped += 1,
            }
        } else if let Shape::Path(path) = shape {
            let pieces = selected_pieces(path, nodes.get(&i).unwrap_or(&none), ends.get(&i).unwrap_or(&none), step);
            for (piece, part) in pieces {
                copied.push(CopiedShape { part, ..CopiedShape::whole(i, out.shapes.len()) });
                out.shapes.push(FragmentShape::Path(piece));
            }
        }
    }
    (out.hints, out.hung) = clipboard_hints::on_copy(layer, side, &out.shapes, &copied);
    out
}

/// Whether the lists of `t` name every shape of the drawing, each of them whole.
fn has_every_shape(layer: &Layer, t: &Targets, step: f64) -> bool {
    let whole = Targets::new("edit.copy", t.glyph.clone(), t.layer.clone());
    let (chosen, all) = (picked(layer, t.side, t, step).shapes, picked(layer, t.side, &whole, step).shapes);
    !all.is_empty() && chosen == all
}

/// A fragment as a GLIF document (format 2) for other font editors: its outlines, components,
/// anchors and local guides in a layer `width` wide. `None` when the writer refuses something in
/// it, so that the other flavours still go out.
fn glif_text(glyph: &str, width: f64, f: &Fragment) -> Option<String> {
    let mut layer = Layer::new(PASTED_MASTER, width);
    layer.shapes = f.shapes.iter().cloned().map(FragmentShape::into_shape).collect();
    layer.anchors = f.anchors.clone();
    layer.info.guides = f.guides.iter().filter(|g| g.scope == FragmentScope::Local).map(|g| g.guide.clone()).collect();
    let head = glif::Head {
        name: glyph,
        unicodes: &[],
        note: "",
        mark_color: glif::MarkColor::Keep,
        vertical_origin: None,
        height: None,
        lib_keys: &glif::NO_KEYS,
    };
    glif::write(head, &layer, 2, &glif::Style::fonttools()).ok()
}

/// The selected part of `path`: the whole path when every on-curve node is in `nodes` or every
/// segment is selected, else one open path per run of selected segments. A segment is selected
/// when both its end nodes are in `nodes`, or its end node is in `ends`. With each piece the nodes of `path` that its nodes are;
/// `None` for the whole path.
fn selected_pieces(path: &Path, nodes: &BTreeSet<usize>, ends: &BTreeSet<usize>, step: f64) -> Vec<(Path, Option<Vec<usize>>)> {
    let mut on_curve = path.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()).map(|(i, _)| i).peekable();
    if on_curve.peek().is_some() && on_curve.all(|i| nodes.contains(&i)) {
        return vec![(path.clone(), None)];
    }
    let segs = path.segments();
    // A path of off-curve nodes only has no node that ends a segment.
    if segs.is_empty() && !path.nodes.is_empty() && (0..path.nodes.len()).all(|i| nodes.contains(&i)) {
        return vec![(path.clone(), None)];
    }
    let picked: Vec<bool> = segs.iter().map(|s| ends.contains(&s.end) || (nodes.contains(&s.start) && nodes.contains(&s.end))).collect();
    if !picked.is_empty() && picked.iter().all(|b| *b) {
        return vec![(path.clone(), None)];
    }
    // The pieces look as the path does there: a super-smooth node that becomes an end stands where the outline passed it.
    let marks = Marks::of([path]);
    let path = &*path.settled();
    let count = segs.len();
    // In a closed path, start after an unselected segment so that no run is split at the seam.
    let first = if path.closed { picked.iter().position(|b| !*b).map_or(0, |u| u + 1) } else { 0 };
    let mut out = Vec::new();
    let mut run: Vec<&Segment> = Vec::new();
    for k in 0..count {
        let at = (first + k) % count;
        let (Some(seg), Some(&on)) = (segs.get(at), picked.get(at)) else { continue };
        let joins = run.last().is_some_and(|last| last.end == seg.start);
        if !(on && joins) {
            out.extend(open_path(path, &run));
            run.clear();
        }
        if on {
            run.push(seg);
        }
    }
    out.extend(open_path(path, &run));
    marks.put_all(out.iter_mut().map(|(piece, _)| piece), step);
    out
}

/// A run of consecutive segments of `path` as an open path with the path's attributes, and the nodes of `path` that its nodes are.
fn open_path(path: &Path, run: &[&Segment]) -> Option<(Path, Option<Vec<usize>>)> {
    let first = run.first()?;
    let mut start = path.nodes.get(first.start)?.clone();
    start.kind = NodeKind::Line;
    start.smooth = false;
    let mut nodes = vec![start];
    let mut part = vec![first.start];
    for &at in run.iter().flat_map(|seg| seg.handles.iter().chain([&seg.end])) {
        nodes.push(path.nodes.get(at)?.clone());
        part.push(at);
    }
    if let Some(last) = nodes.last_mut() {
        last.smooth = false;
    }
    Some((Path { id: Default::default(), closed: false, nodes, info: path.info.clone(), extra: path.extra.clone() }, Some(part)))
}

// ── Paste ───────────────────────────────────────────────────────────────────────────────────────

/// The pasted contents for the target layer, the flavour they came in, and what the reader left
/// out.
type Pasted = (Fragment, &'static str, Option<String>);

/// The page of a drawing from another app: an SVG's `viewBox`, or its width and height, a PDF's page, an EPS's bounding box.
#[derive(Clone, Copy)]
pub(super) struct Page {
    pub(super) left: f64,
    /// Where its top edge lies among the coordinates the drawing was read at.
    pub(super) top: f64,
    pub(super) width: f64,
    pub(super) height: f64,
    /// The file says how large it is.
    pub(super) stated: bool,
}

impl Page {
    /// The page of a PDF or an EPS, `[left, bottom, right, top]` in points, read with its top edge at `top`.
    fn of_points([left, bottom, right, upper]: [f64; 4], top: f64) -> Page {
        Page { left, top, width: right - left, height: upper - bottom, stated: true }
    }
}

/// How far up a drawing of another app goes to stand where a letter does. One whose page is as high as the letter field,
/// from `descender` to `ascender`, was drawn in that field and keeps its place in it; the page of any other says nothing
/// about the letter, so the lowest point of `paths` goes on the baseline.
fn rise<'a>(page: Option<Page>, paths: impl Iterator<Item = &'a Path>, ascender: f64, descender: f64) -> f64 {
    match page {
        Some(page) if (page.height - (ascender - descender)).abs() <= SAME_HEIGHT => ascender - page.top,
        _ => paths.filter_map(super::transform::path_box).reduce(|a, b| a.union(b)).map_or(0.0, |b| -b.min_y()),
    }
}

/// What clipboard text brings.
enum Incoming {
    /// Things for the target layer, at the coordinates they were copied from.
    Fragment(Pasted),
    /// A drawing of another app, whose page has yet to be put where a letter stands ([`rise`]).
    Drawing(Pasted, Option<Page>),
    /// Whole glyphs from a list of `.glyphs` glyph dictionaries, and the master ids their layers
    /// name, master layers' first.
    Glyphs(Vec<Glyph>, Vec<String>),
}

/// What a paste of a drawing says about what it could not read. Only text and pictures count: colors and styling are
/// lost in every such paste.
fn not_pasted(elements: &BTreeMap<String, usize>) -> Option<String> {
    let what = match (elements.contains_key("text"), elements.contains_key("image")) {
        (true, true) => "Text and pictures were",
        (true, false) => "Text was",
        (false, true) => "Pictures were",
        (false, false) => return None,
    };
    Some(format!("{what} not pasted"))
}

/// Reads the clipboard data in `json`, `glif`, `glyphs`, `svg`, `pdf` or `text`. A `.glyphs`
/// text is read as part of a document with `units_per_em`.
fn incoming(p: &Params, units_per_em: u16) -> Result<Incoming> {
    let from_json = |text: &str| -> Result<Incoming> {
        let f = clipboard::decode(text).map_err(|e| p.bad(format!("the clipboard fragment cannot be pasted: {e}")))?;
        Ok(Incoming::Fragment((f, "json", None)))
    };
    let from_glif = |text: &str| -> Result<Incoming> {
        let read = pasted_glif(text).map_err(|why| p.bad(format!("the GLIF cannot be pasted: {why}")))?;
        Ok(Incoming::Fragment(read))
    };
    let from_glyphs = |text: &str| -> Result<Incoming> {
        pasted_glyphs_text(text, units_per_em).map_err(|why| p.bad(format!("the .glyphs text cannot be pasted: {why}")))
    };
    let from_svg = |text: &str| -> Result<Incoming> {
        let read = read_svg(text.as_bytes(), Placement::Unscaled { top: 0.0 }).map_err(|e| p.bad(format!("the SVG cannot be pasted: {e}")))?;
        let [left, y, width, height] = read.frame;
        let page = Page { left, top: -y, width, height, stated: read.artboard };
        let shapes = read.paths.into_iter().map(FragmentShape::Path).collect();
        let pasted = (Fragment { shapes, ..Fragment::default() }, "svg", not_pasted(&read.dropped.elements));
        let ours = is_on_baseline(text);
        Ok(if ours { Incoming::Fragment(pasted) } else { Incoming::Drawing(pasted, Some(page)) })
    };
    let from_pdf = |data: &str| -> Result<Incoming> {
        let read = pasted_pdf(data).map_err(|why| p.bad(format!("the PDF cannot be pasted: {why}")))?;
        let page = read.frame.map(|frame @ [_, bottom, _, top]| Page::of_points(frame, top - bottom));
        let shapes = read.paths.into_iter().map(FragmentShape::Path).collect();
        Ok(Incoming::Drawing((Fragment { shapes, ..Fragment::default() }, "pdf", not_pasted(&read.dropped.elements)), page))
    };
    // Each flavour given is tried in turn; the last one's error is reported when none reads.
    let mut failed = None;
    let given = [
        ("json", p.opt_str("json")?),
        ("glif", p.opt_str("glif")?),
        ("glyphs", p.opt_str("glyphs")?),
        ("svg", p.opt_str("svg")?),
        ("pdf", p.opt_str("pdf")?),
    ];
    for (flavour, data) in given {
        let Some(data) = data else { continue };
        let read = match flavour {
            "json" => from_json(data),
            "glif" => from_glif(data),
            "glyphs" => from_glyphs(data),
            "svg" => from_svg(data),
            _ => from_pdf(data),
        };
        match read {
            Ok(read) => return Ok(read),
            Err(e) => failed = Some(e),
        }
    }
    if let Some(e) = failed {
        return Err(e);
    }
    match p.opt_str("text")? {
        Some(text) if clipboard::looks_like_fragment(text) => from_json(text),
        Some(text) if looks_like_glif(text) => from_glif(text),
        Some(text) if looks_like_glyphs_text(text) => from_glyphs(text),
        Some(text) if looks_like_svg(text) => from_svg(text),
        Some(_) => Err(p.bad("the clipboard holds no shapes")),
        None => Err(p.bad("give the clipboard data as `json`, `glif`, `glyphs`, `svg`, `pdf` or `text`")),
    }
}

/// Whether text is XML with a `<glyph>` element and no `<svg>` one (an SVG font has glyphs too).
pub(super) fn looks_like_glif(text: &str) -> bool {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    t.starts_with('<') && t.contains("<glyph") && !looks_like_svg(t)
}

/// Whether text opens like a `.glyphs` dictionary or list. Our own fragment and copied glyphs,
/// which open with `{` as well, are recognised before this is asked.
pub(super) fn looks_like_glyphs_text(text: &str) -> bool {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    t.starts_with('{') || t.starts_with('(')
}

fn too_long(text: &str) -> Option<String> {
    (text.len() > MAX_PASTED_TEXT).then(|| format!("it is {} bytes; at most {} MiB are read", text.len(), MAX_PASTED_TEXT >> 20))
}

/// Moves a local guide's power-guide links to the shapes `place` gives; links to other shapes go.
fn relink(g: &mut Guide, place: impl Fn(usize) -> Option<usize>) {
    let links = guide_data::links(g);
    if links.is_empty() {
        return;
    }
    let moved: Vec<Link> =
        links.into_iter().filter(|l| l.glyph.is_none()).filter_map(|l| place(l.shape).map(|shape| Link::local(shape, l.node))).collect();
    // No longer than the list just read, so storing it cannot fail.
    let _ = guide_data::set_links(g, &moved);
}

/// The things a layer holds, as a fragment: outlines with what hangs on them, components, anchors and local guides.
/// Images and shapes the model keeps unread are left out and counted in the note.
fn layer_fragment(layer: &Layer, flavour: &'static str) -> Pasted {
    let shapes: Vec<FragmentShape> = layer.shapes.iter().filter_map(FragmentShape::from_shape).collect();
    let left_out = layer.shapes.len().saturating_sub(shapes.len());
    let kept: Vec<usize> = layer.shapes.iter().enumerate().filter(|(_, s)| FragmentShape::from_shape(s).is_some()).map(|(i, _)| i).collect();
    let mut guides: Vec<FragmentGuide> = layer.info.guides.iter().map(|g| FragmentGuide { scope: FragmentScope::Local, guide: g.clone() }).collect();
    for g in &mut guides {
        relink(&mut g.guide, |shape| kept.binary_search(&shape).ok());
    }
    let notes = (left_out > 0).then(|| {
        format!("{left_out} {images} left out", images = glyphcraft_model::noun(left_out, "image or unread shape", "images or unread shapes"))
    });
    let copied: Vec<CopiedShape> = kept.iter().enumerate().map(|(to, from)| CopiedShape::whole(*from, to)).collect();
    let (hints, _) = clipboard_hints::on_copy(layer, LayerSide::Foreground, &shapes, &copied);
    (Fragment { shapes, anchors: layer.anchors.clone(), guides, hints, ..Fragment::default() }, flavour, notes)
}

/// A pasted GLIF document's layer as a fragment.
fn pasted_glif(text: &str) -> std::result::Result<Pasted, String> {
    if let Some(why) = too_long(text) {
        return Err(why);
    }
    let g = glif::read(text, "the clipboard", PASTED_MASTER, PASTED_MASTER).map_err(|e| e.to_string())?;
    Ok(layer_fragment(&g.layer, "glif"))
}

fn plist_str(s: &str) -> PlistValue {
    PlistValue::String(Str::new(s))
}

fn plist_array(items: Vec<PlistValue>) -> PlistValue {
    PlistValue::Array(Array { items, ..Array::default() })
}

/// Pasted `.glyphs` text, read through a minimal document around it: the masters its layers
/// name, the glyphs, and `units_per_em`. A glyph dictionary or a layer gives the first master
/// layer as a fragment; a list gives the glyphs whole.
fn pasted_glyphs_text(text: &str, units_per_em: u16) -> std::result::Result<Incoming, String> {
    if let Some(why) = too_long(text) {
        return Err(why);
    }
    let value = openstep::parse_value(text).map_err(|e| e.to_string())?;
    let (items, list) = match value {
        PlistValue::Array(a) => (a.items, true),
        PlistValue::Dict(d) if d.get("glyphname").is_some() => (vec![PlistValue::Dict(d)], false),
        PlistValue::Dict(mut d) if LAYER_KEYS.iter().any(|k| d.get(k).is_some()) => {
            // A bare layer becomes the master layer of a glyph of its own.
            if let Some(i) = d.entries.iter().position(|(k, _)| k.as_str() == "associatedMasterId") {
                d.remove_at(i);
            }
            d.insert("layerId", plist_str(PASTED_MASTER));
            let mut g = Dict::new();
            g.insert("glyphname", plist_str("clipboard"));
            g.insert("layers", plist_array(vec![PlistValue::Dict(d)]));
            (vec![PlistValue::Dict(g)], false)
        }
        _ => return Err("it is neither a glyph, a list of glyphs nor a layer".into()),
    };
    if items.is_empty() {
        return Err("the list holds no glyphs".into());
    }
    if items.len() > MAX_GLYPHS {
        return Err(format!("it holds {} glyphs; at most {MAX_GLYPHS} are allowed", items.len()));
    }
    // Every layer must belong to a master of the document: master layers name theirs in
    // `layerId`, the others in `associatedMasterId`.
    let mut masters: Vec<String> = Vec::new();
    let (mut shapes_key, mut v2_keys) = (false, false);
    for pass in ["layerId", "associatedMasterId"] {
        for item in &items {
            let Some(glyph) = item.as_dict().filter(|g| g.get("glyphname").is_some()) else {
                return Err("an entry of the list is not a glyph".into());
            };
            let layers = glyph.get("layers").and_then(PlistValue::as_array).map(|a| a.items.as_slice()).unwrap_or_default();
            for layer in layers.iter().filter_map(PlistValue::as_dict) {
                let associated = layer.get("associatedMasterId").is_some();
                let id = match (pass, associated) {
                    ("layerId", false) => layer.get("layerId").and_then(PlistValue::as_str),
                    ("associatedMasterId", true) => layer.get("associatedMasterId").and_then(PlistValue::as_str),
                    _ => None,
                };
                if let Some(id) = id
                    && !masters.iter().any(|m| m == id)
                {
                    if masters.len() >= MAX_PASTED_MASTERS {
                        return Err(format!("its layers name more than {MAX_PASTED_MASTERS} masters"));
                    }
                    masters.push(id.to_string());
                }
                shapes_key |= layer.get("shapes").is_some();
                v2_keys |= layer.get("paths").is_some() || layer.get("components").is_some();
            }
        }
    }
    if masters.is_empty() {
        masters.push(PASTED_MASTER.to_string());
    }
    // Layers with `paths` or `components` and no `shapes` are written in format version 2.
    let v2 = v2_keys && !shapes_key;
    let mut root = Dict::new();
    if !v2 {
        root.insert(".formatVersion", PlistValue::Number(Number::int(3)));
    }
    let font_masters = masters
        .iter()
        .map(|id| {
            let mut m = Dict::new();
            m.insert("id", plist_str(id));
            PlistValue::Dict(m)
        })
        .collect();
    root.insert("fontMaster", plist_array(font_masters));
    root.insert("glyphs", plist_array(items));
    root.insert("unitsPerEm", PlistValue::Number(Number::int(i64::from(units_per_em))));
    let mut doc = String::new();
    openstep::write_value(&mut doc, &PlistValue::Dict(root), if v2 { Dialect::Glyphs2 } else { Dialect::Glyphs3 });
    let font = glyphcraft_io_glyphs::read(&doc).map_err(|e| e.to_string())?;
    let glyphs: Vec<Glyph> = font.glyphs.iter().map(|g| g.as_ref().clone()).collect();
    if list {
        return Ok(Incoming::Glyphs(glyphs, masters));
    }
    let first_master = masters.first().map_or(PASTED_MASTER, String::as_str);
    let layer = glyphs.first().and_then(|g| g.layers.iter().find(|l| l.id == first_master)).ok_or("the glyph has no master layer")?;
    Ok(Incoming::Fragment(layer_fragment(layer, "glyphsText")))
}

/// Pasted master id → the font's master id: the same id, else the first master not used yet.
fn pasted_master_map(ids: &[String], font: &Font) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut used: HashSet<&str> = HashSet::new();
    for id in ids {
        if let Some(m) = font.masters.iter().find(|m| &m.id == id) {
            used.insert(m.id.as_str());
            map.insert(id.clone(), id.clone());
        }
    }
    for id in ids {
        if map.contains_key(id) {
            continue;
        }
        if let Some(m) = font.masters.iter().find(|m| !used.contains(m.id.as_str())) {
            used.insert(m.id.as_str());
            map.insert(id.clone(), m.id.clone());
        }
    }
    map
}

/// The outlines of a pasted PDF given as base64: one unit per point, the page's bottom-left
/// corner on the origin.
fn pasted_pdf(data: &str) -> std::result::Result<io_pdf::PdfOutlines, String> {
    let data = data.trim();
    // Four characters hold three bytes; anything longer would decode past the limit.
    if data.len() > MAX_PASTED_PDF_BYTES / 3 * 4 + 4 {
        return Err(format!("it is larger than the limit of {} MiB", MAX_PASTED_PDF_BYTES >> 20));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("`pdf` is not base64: {e}"))?;
    if bytes.len() > MAX_PASTED_PDF_BYTES {
        return Err(format!("it is larger than the limit of {} MiB", MAX_PASTED_PDF_BYTES >> 20));
    }
    io_pdf::read_pdf(&bytes, io_pdf::Placement::Origin).map_err(|e| e.to_string())
}

/// An `[x, y]` parameter: finite numbers within the model's coordinate range.
fn opt_point(p: &Params, key: &str) -> Result<Option<Point>> {
    let Some(v) = p.get(key) else { return Ok(None) };
    let bad = || p.bad(format!("`{key}` must be [x, y], two numbers within ±{MAX_COORDINATE}"));
    let Value::Array(a) = v else { return Err(bad()) };
    let [x, y] = a.as_slice() else { return Err(bad()) };
    let (Some(x), Some(y)) = (x.as_f64(), y.as_f64()) else { return Err(bad()) };
    if !(in_range(x) && in_range(y)) {
        return Err(bad());
    }
    Ok(Some(Point::new(x, y)))
}

/// `f` with every length in it scaled.
pub(super) fn scale_fragment(f: Fragment, scale: &PasteScale) -> std::result::Result<Fragment, ScaleError> {
    let scopes: Vec<FragmentScope> = f.guides.iter().map(|g| g.scope).collect();
    let mut layer = Layer::new(PASTED_MASTER, 0.0);
    layer.shapes = f.shapes.into_iter().map(FragmentShape::into_shape).collect();
    layer.anchors = f.anchors;
    layer.info.guides = f.guides.into_iter().map(|g| g.guide).collect();
    layer.info.hints = f.hints;
    scale.scaler.layer(&mut layer, "the copied drawing")?;
    let (guides, hints) = (std::mem::take(&mut layer.info.guides), std::mem::take(&mut layer.info.hints));
    Ok(Fragment {
        shapes: layer.shapes.iter().filter_map(FragmentShape::from_shape).collect(),
        anchors: layer.anchors,
        guides: scopes.into_iter().zip(guides).map(|(scope, guide)| FragmentGuide { scope, guide }).collect(),
        hints,
        ..Fragment::default()
    })
}

/// Makes the masks of `shapes`, from a font whose masks read as version `from`, do in `font` what they do there.
pub(super) fn keep_masks(shapes: &mut [FragmentShape], from: u32, font: &Font) {
    for shape in shapes {
        let attrs = match shape {
            FragmentShape::Path(path) if path.info.attrs.mask.is_some() => &mut path.info.attrs,
            FragmentShape::Component(c) if c.info.attrs.mask.is_some() => &mut c.info.attrs,
            _ => continue,
        };
        glyphcraft_io_glyphs::keep_attrs_mask_mode(attrs, from, paste_scale::mask_version(font));
    }
}

/// Adds pasted things to a layer, an anchor in the place of one of the same name. Returns the index of the first shape.
fn add(parts: &mut LayerPartsMut, mut shapes: Vec<Shape>, anchors: Vec<Anchor>) -> usize {
    let first = parts.shapes.len();
    super::shared::name_copies(parts.shapes, &mut shapes);
    parts.shapes.extend(shapes);
    for a in anchors {
        match parts.anchors.iter_mut().rfind(|x| x.name == a.name) {
            Some(existing) => *existing = a,
            None => parts.anchors.push(a),
        }
    }
    first
}

/// Whether the paste that `params` ask for gives each master its own shapes ([`super::clipboard_masters`]).
pub fn pastes_own(font: &Font, params: &Map<String, Value>) -> bool {
    // That is so whatever document the copy is from.
    each_of(font, params, &Open::default()).is_some()
}

/// Whether the `edit.paste` that `params` ask for hangs copied corners, caps, segment components or brushes on nodes of the
/// foreground: every master with these nodes takes them.
pub fn hangs_on_nodes(params: &Map<String, Value>) -> bool {
    params.get("side").and_then(Value::as_str) != Some(LayerSide::Background.as_str())
        && ["json", "text"]
            .iter()
            .filter_map(|key| params.get(*key).and_then(Value::as_str))
            .any(|text| super::corner::holds_corners(text) || super::attach_clipboard::holds_attachments(text))
}

/// Whether that paste has something for a master beside the one in hand.
pub fn pastes_into_others(font: &Font, params: &Map<String, Value>, open: &Open) -> bool {
    if hangs_on_nodes(params) {
        let glyph = params.get("glyph").and_then(Value::as_str).and_then(|name| font.glyph(name));
        return glyph.is_some_and(|glyph| glyph.layers.iter().filter(|layer| layer.is_source_layer()).nth(1).is_some());
    }
    each_of(font, params, open).is_some_and(|each| each.gives_others())
}

fn each_of(font: &Font, params: &Map<String, Value>, open: &Open) -> Option<Each> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let others = ["glif", "glyphs", "svg", "pdf"].iter().any(|key| text(key).is_some());
    let whole = ["json", "text"].into_iter().filter_map(text).find(|text| super::glyph_set::looks_like_glyphs(text));
    if whole.is_some() && params.get("intoGlyph").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let given = whole.or_else(|| text("json")).or_else(|| text("text").filter(|text| !others && clipboard::looks_like_fragment(text)));
    // Few texts have them, and reading a long one takes time.
    let given = given.filter(|text| text.contains("\"masters\""))?;
    let layer = text("layer").or_else(|| font.masters.first().map(|m| m.id.as_str()))?;
    if text("side") == Some(LayerSide::Background.as_str()) {
        return None;
    }
    let fill = params.get("fillOthers").and_then(Value::as_bool) == Some(true);
    let hand = Hand { open, glyph: text("glyph")?, layer, keeps_anchors: whole.is_some() };
    let fragment = if whole.is_some() { super::glyph_set::drawing(given).ok()??.0 } else { clipboard::decode(given).ok()? };
    Each::of(font, &fragment, &hand, fill)
}

/// The box around what a fragment places in a layer `width` wide: nodes, component origins and
/// anchors, or the guides' places when it holds nothing else.
fn content_bounds(f: &Fragment, width: f64) -> Option<Rect> {
    let mut points = Vec::new();
    for shape in &f.shapes {
        match shape {
            FragmentShape::Path(path) => points.extend(path.nodes.iter().map(|n| n.point())),
            FragmentShape::Component(c) => {
                let [.., dx, dy] = c.affine().as_coeffs();
                points.push(Point::new(dx, dy));
            }
        }
    }
    points.extend(f.anchors.iter().map(|a| Point::new(a.x, a.y)));
    if points.is_empty() {
        points.extend(f.guides.iter().map(|g| Point::new(placed_x(&g.guide, g.scope.into(), width), g.guide.y)));
    }
    bounds(points)
}

/// Moves everything in `f` by `(dx, dy)` and rounds it to the grid, in a layer `width` wide. `false` when a guide's x
/// went further from what it counts from than it can be stored.
#[must_use]
fn place(f: &mut Fragment, dx: f64, dy: f64, step: f64, width: f64) -> bool {
    let r = |v: f64, d: f64| round_to_grid(v + d, step);
    for shape in &mut f.shapes {
        match shape {
            FragmentShape::Path(path) => {
                for n in &mut path.nodes {
                    n.move_to(Point::new(r(n.x, dx), r(n.y, dy)));
                }
            }
            FragmentShape::Component(c) => match &mut c.transform {
                Transform::Decomposed { pos, .. } => *pos = (r(pos.0, dx), r(pos.1, dy)),
                Transform::Matrix([.., x, y]) => {
                    *x = r(*x, dx);
                    *y = r(*y, dy);
                }
            },
        }
    }
    for a in &mut f.anchors {
        a.x = r(a.x, dx);
        a.y = r(a.y, dy);
    }
    shift_hints(&mut f.hints, Vec2::new(dx, dy), step);
    let mut fits = true;
    for g in &mut f.guides {
        let now = placed_x(&g.guide, g.scope.into(), width);
        let x = r(now, dx);
        fits &= x == now || can_place(&g.guide, x, g.scope.into(), width);
        place_x(&mut g.guide, x, g.scope.into(), width);
        g.guide.y = r(g.guide.y, dy);
    }
    fits
}

/// Takes out of `f` what a mask cannot hold, and says what that was.
fn paths_alone(f: &mut Fragment) -> Option<String> {
    let all = f.shapes.len();
    f.shapes.retain(|shape| matches!(shape, FragmentShape::Path(_)));
    let (anchors, guides) = (std::mem::take(&mut f.anchors), std::mem::take(&mut f.guides));
    f.hints.clear();
    let left = [(all - f.shapes.len(), "component"), (anchors.len(), "anchor"), (guides.len(), "guide")];
    let left: Vec<String> =
        left.into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}{}", if n == 1 { "" } else { "s" })).collect();
    (!left.is_empty()).then(|| format!("a mask takes paths only: {} left out", left.join(", ")))
}

fn paste(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("edit.paste", p)?;
    // The drawing of a glyph that was copied whole.
    let mut whole: Option<Fragment> = None;
    // The name of the master whose foreground was shown.
    let mut shown_in: Option<String> = None;
    if let Some(text) = super::glyph_set::glyphs_text(&p)? {
        if p.bool_or("intoGlyph", false)?
            && let Some((fragment, master)) = super::glyph_set::drawing(text).map_err(|why| p.bad(why))?
        {
            (whole, shown_in) = (Some(fragment), master);
        }
        if whole.is_none() {
            return super::glyph_set::paste_glyphs(s, &p, text);
        }
    } else if let Some(pasted) = super::corner::paste_onto_nodes(s, &p)? {
        return Ok(pasted);
    } else if let Some(pasted) = super::attach_clipboard::paste(s, &p)? {
        return Ok(pasted);
    } else if let Some(pasted) = super::thing_clipboard::paste(s, &p)? {
        return Ok(pasted);
    }
    let of_glyph = whole.is_some();
    // The errors keep their order: target parameters first, then the clipboard data. A list of
    // `.glyphs` glyphs needs no target: its glyphs are added to the font.
    let targets = Targets::parse(&p);
    let units_per_em = s.font().map_or(1000, |f| f.units_per_em);
    // Set for a drawing of another app: its page, if it has one.
    let mut drawn_on: Option<Option<Page>> = None;
    let brought = match whole {
        Some(fragment) => Ok(Incoming::Fragment((fragment, "json", None))),
        None => incoming(&p, units_per_em),
    };
    let read = match brought {
        Ok(Incoming::Glyphs(mut glyphs, masters)) => {
            let font = s.font()?;
            glyphs.iter_mut().flat_map(|glyph| &mut glyph.layers).for_each(|layer| layer.join_axes(&font.axes));
            let map = pasted_master_map(&masters, font);
            let dropped = masters.len().saturating_sub(map.len());
            let warnings = (dropped > 0)
                .then(|| format!("{dropped} masters of the copied glyphs have no partner in this font, so what is drawn there was left out"));
            return super::glyph_set::add_pasted_glyphs(
                s,
                glyphs,
                (Vec::new(), &Default::default(), &[]),
                &map,
                "glyphsText",
                warnings.into_iter().collect(),
            );
        }
        Ok(Incoming::Fragment(read)) => Ok(read),
        Ok(Incoming::Drawing(read, page)) => {
            drawn_on = Some(page);
            Ok(read)
        }
        Err(e) => Err(e),
    };
    let mut t = targets?;
    if t.has_lists() {
        return Err(p.bad("takes no target lists: it adds to the layer"));
    }
    let at = opt_point(&p, "at")?;
    let holes = p.bool_or("holes", false)?;
    let fill = p.bool_or("fillOthers", false)?;
    let (mut fragment, flavour, notes) = read?;
    if fragment.is_empty() && of_glyph {
        return Err(match shown_in {
            Some(master) => p.bad(format!("Nothing pasted. The copied glyph has no drawing in {master}.")),
            None => p.bad("Nothing pasted. The copied glyph has no drawing on the layer it was copied from."),
        });
    }
    if fragment.is_empty() {
        return Err(p.bad("nothing to paste: the clipboard text holds no outline, anchor or guide"));
    }
    let without = if t.side.is_mask() { paths_alone(&mut fragment) } else { None };
    if fragment.is_empty() {
        return Err(p.bad("nothing to paste: a mask takes paths only"));
    }
    if fragment.shapes.iter().any(|f| matches!(f, FragmentShape::Component(c) if c.glyph == t.glyph)) {
        return Err(p.bad(format!("a component of `{0}` cannot be pasted into `{0}` itself", t.glyph)));
    }

    let font = s.font()?;
    let r = t.resolve(font)?;
    crate::check_unlocked(r.glyph)?;
    let (layer_id, master_id, width) = (r.layer.id.clone(), r.layer.master.clone(), r.layer.width);
    let em = f64::from(font.units_per_em);
    let ascender = font.metric_pos(r.master, metric::ASCENDER, em * 0.8);
    let descender = font.metric_pos(r.master, metric::DESCENDER, -em * 0.2);
    let step = grid(font);

    let hand = Hand { open: &Open::of(s), glyph: &t.glyph, layer: &layer_id, keeps_anchors: of_glyph };
    let each = if is_together(&p) && t.side == LayerSide::Foreground { Each::of(font, &fragment, &hand, fill) } else { None };
    let has_own = each.as_ref().is_some_and(|each| each.own.is_some());
    let mut keeps = HashSet::new();
    let takers = each.map(|each| {
        if let Some(own) = each.own {
            (fragment.shapes, fragment.anchors, fragment.hints) = (own.shapes, own.anchors, own.hints);
        }
        keeps = each.keeps;
        each.others
    });
    if of_glyph {
        keeps.extend(r.layer.parts(t.side).anchors.iter().map(|anchor| anchor.name.clone()));
    }
    let mut fitting = Fitting::new(font, &t.glyph, fragment.hinting.take());
    fragment.hints = fitting.fit(fragment.hints);
    let version = fragment.glyphs_version;
    if let Some(from) = version {
        keep_masks(&mut fragment.shapes, from, font);
    }
    let scale = PasteScale::new(&p, fragment.units_per_em, font)?;
    if let Some(scale) = &scale {
        fragment = scale_fragment(fragment, scale).map_err(|e| paste_scale::refused(&p, &e))?;
    }
    // The anchors that the layer in hand has and keeps are still for those that lack them.
    let (kept, anchors) = std::mem::take(&mut fragment.anchors).into_iter().partition(|anchor| keeps.contains(&anchor.name));
    fragment.anchors = anchors;
    let mut kept = Fragment { anchors: kept, ..Fragment::default() };
    let each = takers.is_some();
    let (mut matched, mut left): (Vec<(String, Fragment)>, Vec<Value>) = (Vec::new(), Vec::new());
    // Those that get the same shapes as the one in hand, each with the names of the anchors it lacks.
    let mut same: Vec<(String, HashSet<String>)> = Vec::new();
    for Taker { layer, gets } in takers.into_iter().flatten() {
        let Drawn { mut shapes, anchors, hints } = match gets {
            Gets::Own(drawn) => drawn,
            Gets::Same(lacks) => {
                same.push((layer, lacks));
                continue;
            }
            Gets::Nothing => {
                left.push(json!({"glyph": t.glyph, "layer": layer, "why": "nothing", "reason": "the copy has nothing for it"}));
                continue;
            }
        };
        if let Some(from) = version {
            keep_masks(&mut shapes, from, font);
        }
        let own = Fragment { shapes, anchors, hints: fitting.fit(hints), ..Fragment::default() };
        let ready = match &scale {
            Some(scale) => scale_fragment(own, scale).map_err(|e| format!("it cannot be scaled to this font's units per em: {e}")),
            None => Ok(own),
        };
        match ready {
            // Such as an anchor that this master lacked, or keeps.
            Ok(own) if own.is_empty() => {}
            Ok(own) => matched.push((layer, own)),
            Err(reason) => left.push(json!({"glyph": t.glyph, "layer": layer, "reason": reason})),
        }
    }
    // The layer in hand may have had nothing where the others had something.
    let pasted_box = content_bounds(&fragment, width).or_else(|| content_bounds(&kept, width));
    let pasted_box = pasted_box.or_else(|| matched.iter().find_map(|(_, own)| content_bounds(own, 0.0)));
    let (dx, dy) = match (at, pasted_box) {
        (Some(at), Some(b)) => (at.x - b.min_x(), at.y - b.min_y()),
        _ => {
            let paths = fragment.shapes.iter().filter_map(|shape| match shape {
                FragmentShape::Path(path) => Some(path),
                FragmentShape::Component(_) => None,
            });
            (0.0, drawn_on.map_or(0.0, |page| rise(page, paths, ascender, descender)))
        }
    };
    // What goes back unmoved stands where it stood, also beside the grid.
    let still = dx == 0.0 && dy == 0.0 && scale.is_none();
    if !(still && has_own) {
        if !place(&mut fragment, dx, dy, step, width) {
            return Err(p.bad(format!("a guide would be further than {MAX_COORDINATE} from what its x counts from")));
        }
        // Anchors only.
        let _ = place(&mut kept, dx, dy, step, width);
    }
    if !still {
        // As far as the one in hand: what lies further right in a wider master stays so.
        // Shapes and anchors only: no guide to refuse.
        for (_, own) in &mut matched {
            let _ = place(own, dx, dy, step, 0.0);
        }
    }
    let placed = content_bounds(&fragment, width);
    if drawn_on.is_some() && placed.is_some_and(|b| !(in_range(b.min_y()) && in_range(b.max_y()))) {
        return Err(p.bad(format!("the drawing reaches beyond ±{MAX_COORDINATE}")));
    }
    let margin = em / 2.0;
    let glyph_box = Rect::new(-margin, descender.min(ascender) - margin, width.max(0.0) + margin, ascender.max(descender) + margin);
    // A guide is an endless line: alone it is never outside the letter.
    let drawn = !(fragment.shapes.is_empty() && fragment.anchors.is_empty());
    let out_of_bounds = drawn
        && placed.is_some_and(|b| {
            b.min_x() > glyph_box.max_x() || b.max_x() < glyph_box.min_x() || b.min_y() > glyph_box.max_y() || b.max_y() < glyph_box.min_y()
        });

    let shape_count = fragment.shapes.len();
    let anchor_names: Vec<String> = fragment.anchors.iter().map(|a| a.name.clone()).collect();
    let pasted = shape_count + fragment.anchors.len() + fragment.guides.len();
    let (local, global): (Vec<FragmentGuide>, Vec<FragmentGuide>) = fragment.guides.into_iter().partition(|g| g.scope == FragmentScope::Local);
    let shapes: Vec<Shape> = fragment.shapes.into_iter().map(FragmentShape::into_shape).collect();
    let (anchors, hints) = (fragment.anchors, fragment.hints);
    let data = s.glyph_data().ok();
    // What each of the others gets, on a layer such as a master without one in the glyph gets, and whether it is the same as what
    // the one in hand gets.
    let mut others: Vec<(Layer, bool)> = Vec::new();
    let made = |id: String, shapes: Vec<Shape>, anchors: Vec<Anchor>, hints: Vec<Hint>| {
        let width = new_layer_width(font, data.as_deref(), &t.glyph, &id);
        let mut layer = Layer { shapes, anchors, ..Layer::new(id, width) };
        // Writing through an empty box would allocate one.
        if !hints.is_empty() {
            layer.info.hints = hints;
        }
        layer
    };
    for (id, own) in matched {
        let own = made(id, own.shapes.into_iter().map(FragmentShape::into_shape).collect(), own.anchors, own.hints);
        // The edit would be refused for all of them.
        match own.check_contents() {
            Ok(()) => others.push((own, false)),
            Err(reason) => left.push(json!({"glyph": t.glyph, "layer": own.id, "reason": reason})),
        }
    }
    others.extend(same.into_iter().map(|(id, lacks)| {
        let anchors = anchors.iter().chain(&kept.anchors).filter(|anchor| lacks.contains(&anchor.name)).cloned().collect();
        // A master without a layer in the glyph gets the one of its own id.
        let there = font.glyph(&t.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == id));
        let hints = clipboard_hints::for_filled(font, there.map_or(id.as_str(), |layer| layer.master.as_str()), &hints);
        (made(id, shapes.clone(), anchors, hints), true)
    }));
    t.layer = Some(layer_id);
    let side = t.side;
    let mut said = fitting.said();
    let in_hand = Layer { shapes: shapes.clone(), ..Layer::new(String::new(), 0.0) };
    let undrawn = super::glyph_set::undrawn(font, std::iter::once(&in_hand).chain(others.iter().map(|(layer, _)| layer)), &[]);
    // The shapes as the hints count them, before any is turned round.
    let pasted_shapes = if hints.is_empty() { Vec::new() } else { shapes.clone() };
    let (first_shape, guide_refs, took, full) = s.edit("Paste", |font| {
        // Which way round a path runs is settled on the layer in hand, so that the others still match it.
        let mut turned = Vec::new();
        let (first, mut refs, mut full) = t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(side);
            let first = add(&mut parts, shapes, anchors);
            if holes {
                let new: Vec<usize> = (first..parts.shapes.len()).collect();
                turned = super::holes::turn(parts.shapes, &new);
            }
            if parts.guides.len().saturating_add(local.len()) > MAX_LAYER_GUIDES {
                return Err(EngineError::BadParams {
                    command: "edit.paste".into(),
                    message: format!("the layer would have more than {MAX_LAYER_GUIDES} guides"),
                });
            }
            let refs: Vec<GuideRef> =
                (parts.guides.len()..parts.guides.len() + local.len()).map(|index| GuideRef { scope: GuideScope::Local, index }).collect();
            parts.guides.extend(local.into_iter().map(|mut g| {
                // The links count the fragment's shapes.
                relink(&mut g.guide, |shape| (shape < shape_count).then_some(first + shape));
                g.guide
            }));
            let full = clipboard_hints::put(layer, side, (first, &pasted_shapes), &hints, &turned);
            Ok((first, refs, full))
        })?;
        let mut took = Vec::new();
        for (Layer { id, width, shapes, anchors, info, .. }, filled) in others {
            let mut glyph = font.glyph_mut(&t.glyph)?;
            if !glyph.layers.iter().any(|l| l.id == id) {
                glyph.layers.push(Layer::new(id.as_str(), width));
            }
            let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == id) else { continue };
            let mut parts = layer.parts_mut(LayerSide::Foreground);
            let names: Vec<String> = anchors.iter().map(|a| a.name.clone()).collect();
            let own = if info.hints.is_empty() { Vec::new() } else { shapes.clone() };
            let first = add(&mut parts, shapes, anchors);
            // It had as many shapes as the one in hand.
            let turned = super::holes::turn_round(parts.shapes, &turned);
            let made: Vec<usize> = (first..parts.shapes.len()).collect();
            full = full.saturating_add(clipboard_hints::put(layer, LayerSide::Foreground, (first, &own), &info.hints, &turned));
            let mut entry = json!({"glyph": t.glyph, "layer": id, "shapes": made, "anchors": names});
            if let Some(entry) = entry.as_object_mut().filter(|_| filled) {
                entry.insert("filled".into(), json!(true));
            }
            took.push(entry);
        }
        if !global.is_empty() {
            let masters = Arc::make_mut(&mut font.masters);
            let master =
                masters.iter_mut().find(|m| m.id == master_id).ok_or_else(|| EngineError::Internal(format!("master `{master_id}` vanished")))?;
            if master.guides.len().saturating_add(global.len()) > MAX_LAYER_GUIDES {
                return Err(EngineError::BadParams {
                    command: "edit.paste".into(),
                    message: format!("the master would have more than {MAX_LAYER_GUIDES} guides"),
                });
            }
            let start = master.guides.len();
            refs.extend((start..start + global.len()).map(|index| GuideRef { scope: GuideScope::Global, index }));
            master.guides.extend(global.into_iter().map(|g| g.guide));
        }
        Ok((first, refs, took, full))
    })?;

    t.shapes = (first_shape..first_shape + shape_count).collect();
    t.anchors = anchor_names;
    t.guides = guide_refs;
    let mut out = json!({"pasted": pasted, "flavour": flavour, "outOfBounds": out_of_bounds, "selection": t.to_json()});
    if let Some(o) = out.as_object_mut() {
        if let Some(b) = placed {
            o.insert("bounds".into(), json!([b.min_x(), b.min_y(), b.max_x(), b.max_y()]));
            if out_of_bounds {
                o.insert("correction".into(), json!([round_to_grid(-b.min_x(), step), round_to_grid(-b.min_y(), step)]));
            }
        }
        if let Some(n) = notes {
            o.insert("notes".into(), json!(n));
        }
        if each {
            o.insert("matched".into(), Value::Array(took));
            o.insert("skippedLayers".into(), Value::Array(left));
        }
    }
    if let Some(scale) = &scale {
        scale.report(&mut out);
    }
    said.full = full;
    let mut said = said.warnings();
    said.extend(undrawn);
    said.extend(without);
    if let Some(o) = out.as_object_mut().filter(|_| !said.is_empty()) {
        match o.entry("warnings").or_insert_with(|| json!([])) {
            // First, since the window shows the first one: what is missing counts for more than what kept its size.
            Value::Array(list) => drop(list.splice(0..0, said.into_iter().map(Value::String))),
            other => *other = json!(said),
        }
    }
    Ok(out)
}

// ── Import outlines ─────────────────────────────────────────────────────────────────────────────

/// One file read for import, before the font changes.
struct ImportJob {
    file: String,
    glyph: String,
    /// The glyph does not exist yet and is created.
    new: bool,
    paths: Vec<Path>,
    notes: Option<String>,
}

/// The outlines of a file.
pub(super) struct Drawing {
    pub(super) paths: Vec<Path>,
    /// What the reader left out.
    pub(super) notes: Option<String>,
    pub(super) page: Option<Page>,
    pub(super) svg: bool,
}

pub(super) fn read_bytes(path: &str) -> Result<Vec<u8>> {
    crate::io::read_file(std::path::Path::new(path))
}

/// What is read of an SVG drawing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Looks {
    /// Its outlines alone, as every drawing is pasted.
    Outlines,
    /// The drawing as it looks in one colour (`read_svg_painted`).
    Painted,
}

/// The drawing in `bytes`, read at one font unit per SVG unit or point with the top of its page at `top`; with `em` its page
/// becomes that high, and its left edge goes to 0. PDF and EPS files are told apart by their headers; everything else is
/// read as SVG.
pub(super) fn read_drawing(bytes: &[u8], top: f64, em: Option<f64>, looks: Looks) -> Result<Drawing> {
    let placement = em.map_or(Placement::Unscaled { top }, |units_per_em| Placement::FitEm { units_per_em, ascender: top });
    if looks_like_eps(bytes) {
        let read = read_eps(bytes, placement).map_err(|e| EngineError::Io(e.to_string()))?;
        let page = read.bounding_box.map(|frame| Page::of_points(frame, top));
        Ok(Drawing { paths: read.paths, notes: read.dropped.summary(), page, svg: false })
    } else if io_pdf::looks_like_pdf(bytes) {
        let placement = em.map_or(io_pdf::Placement::Unscaled { top }, |units_per_em| io_pdf::Placement::FitEm { units_per_em, ascender: top });
        let read = io_pdf::read_pdf(bytes, placement).map_err(|e| EngineError::Io(e.to_string()))?;
        let page = read.frame.map(|frame| Page::of_points(frame, top));
        Ok(Drawing { paths: read.paths, notes: read.dropped.summary(), page, svg: false })
    } else {
        let read = if looks == Looks::Painted { read_svg_painted(bytes, placement) } else { read_svg(bytes, placement) };
        let read = read.map_err(|e| EngineError::Io(e.to_string()))?;
        let [left, y, width, height] = read.frame;
        let page = Page { left, top: top - y, width, height, stated: read.artboard };
        Ok(Drawing { paths: read.paths, notes: read.dropped.summary(), page: Some(page), svg: true })
    }
}

/// Why `name` cannot be a new glyph's name, by the model's rule.
fn name_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("is empty")
    } else if name.len() > MAX_NAME_LEN {
        Some("is longer than 255 bytes")
    } else if name.chars().any(char::is_control) {
        Some("contains a control character")
    } else {
        None
    }
}

/// The `files` of an import.
pub(super) fn import_files<'a>(p: &Params<'a>) -> Result<Vec<&'a str>> {
    let files = p.strings("files")?;
    if files.is_empty() {
        return Err(p.bad("`files` is empty"));
    }
    if files.len() > MAX_IMPORT_FILES {
        return Err(p.bad(format!("`files` holds {} paths; at most {MAX_IMPORT_FILES} are allowed", files.len())));
    }
    Ok(files)
}

fn import_outlines(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("file.importOutlines", p)?;
    if p.get("as").is_some() {
        return super::import_drawings::import(s, &p);
    }
    let files = import_files(&p)?;
    let names = p.opt_strings("glyphs")?;
    if let Some(n) = &names
        && n.len() != files.len()
    {
        return Err(p.bad(format!("`glyphs` needs one glyph for each file: it has {} for {}", n.len(), files.len())));
    }
    let add = match p.opt_str("onMissingGlyph")? {
        None | Some("skip") => false,
        Some("add") => true,
        Some(other) => return Err(p.bad(format!("`onMissingGlyph` must be \"add\" or \"skip\", got \"{other}\""))),
    };
    let fit_em = match p.opt_str("scale")? {
        None | Some("unscaled") => false,
        Some("em") => true,
        Some(other) => return Err(p.bad(format!("`scale` must be \"unscaled\" or \"em\", got \"{other}\""))),
    };
    let side = match p.opt_str("side")? {
        None => LayerSide::Foreground,
        Some(side) => LayerSide::parse(side).ok_or_else(|| p.bad(format!("`side` must be \"foreground\" or \"background\", got \"{side}\"")))?,
    };
    let font = s.font()?;
    let layer_id = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let step = grid(font);
    let em = f64::from(font.units_per_em);

    let mut jobs: Vec<ImportJob> = Vec::new();
    let mut unmatched: Vec<String> = Vec::new();
    let mut failed: Vec<(String, String)> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut total_nodes = 0usize;
    for (i, &file) in files.iter().enumerate() {
        let name = match &names {
            Some(n) => n.get(i).copied().unwrap_or_default(),
            None => glyph_name_for_file(file),
        };
        let (master_id, new) = match font.glyph(name) {
            Some(g) if g.info.locked => {
                skipped.push(json!({"file": file, "glyph": name, "reason": super::common::LOCKED}));
                continue;
            }
            Some(g) => match g.layers.iter().find(|l| l.id == layer_id) {
                Some(l) => (l.master.clone(), false),
                None => {
                    failed.push((file.into(), format!("glyph `{name}` has no layer `{layer_id}`")));
                    continue;
                }
            },
            None if !add => {
                unmatched.push(file.into());
                continue;
            }
            None => {
                if let Some(problem) = name_problem(name) {
                    failed.push((file.into(), format!("a glyph cannot be added for it: its name {problem}")));
                    continue;
                }
                match font.master(&layer_id) {
                    Ok(m) => (m.id.clone(), true),
                    Err(_) => {
                        failed.push((
                            file.into(),
                            format!("glyph `{name}` would be new, and a new glyph has master layers only; `{layer_id}` is not a master"),
                        ));
                        continue;
                    }
                }
            }
        };
        let master = font.master(&master_id)?;
        let ascender = font.metric_pos(master, metric::ASCENDER, em * 0.8);
        let descender = font.metric_pos(master, metric::DESCENDER, -em * 0.2);
        let read = read_bytes(file).and_then(|bytes| read_drawing(&bytes, ascender, fit_em.then_some(em), Looks::Outlines));
        let Drawing { mut paths, notes, page, .. } = match read {
            Ok(read) => read,
            Err(e) => {
                failed.push((file.into(), e.to_string()));
                continue;
            }
        };
        if paths.is_empty() {
            failed.push((file.into(), "the file has no outlines".into()));
            continue;
        }
        let up = if fit_em { 0.0 } else { rise(page, paths.iter(), ascender, descender) };
        if !paths.iter().flat_map(|path| path.nodes.iter()).all(|n| in_range(n.y + up)) {
            failed.push((file.into(), format!("the drawing reaches beyond ±{MAX_COORDINATE}")));
            continue;
        }
        total_nodes = paths.iter().fold(total_nodes, |sum, path| sum.saturating_add(path.nodes.len()));
        if total_nodes > MAX_IMPORT_NODES {
            return Err(p.bad(format!("the files hold more than {MAX_IMPORT_NODES} nodes together: import fewer at a time")));
        }
        for n in paths.iter_mut().flat_map(|path| path.nodes.iter_mut()) {
            n.x = round_to_grid(n.x, step);
            n.y = round_to_grid(n.y + up, step);
        }
        jobs.push(ImportJob { file: file.into(), glyph: name.into(), new, paths, notes });
    }

    let failed_json: Vec<Value> = failed.iter().map(|(file, error)| json!({"file": file, "error": error})).collect();
    if jobs.is_empty() {
        if let Some((file, error)) = failed.first() {
            let more = if failed.len() > 1 {
                format!(" ({} {files} failed)", failed.len() - 1, files = glyphcraft_model::noun(failed.len() - 1, "more file", "more files"))
            } else {
                String::new()
            };
            return Err(p.bad(format!("nothing was imported: {file}: {error}{more}")));
        }
        return Ok(json!({"imported": [], "added": [], "unmatched": unmatched, "failed": failed_json, "skipped": skipped}));
    }

    let mut added: Vec<String> = Vec::new();
    let data = s.glyph_data().ok();
    let imported = s.edit("Import Outlines", |font| {
        let mut out = Vec::with_capacity(jobs.len());
        for job in jobs {
            if job.new && font.glyph(&job.glyph).is_none() {
                let layers = super::widths::new_glyph_layers(font, data.as_deref(), &job.glyph, &[]);
                font.add_glyph(&job.glyph, Vec::new(), super::widths::BUILT_IN_LAYER_WIDTH)?;
                font.glyph_mut(&job.glyph)?.layers = layers;
                added.push(job.glyph.clone());
            }
            let count = job.paths.len();
            let t = Targets::new("file.importOutlines", job.glyph.clone(), Some(layer_id.clone()));
            t.edit_layer(font, |layer| {
                layer.parts_mut(side).shapes.extend(job.paths.into_iter().map(Shape::Path));
                Ok(())
            })?;
            let mut entry = json!({"file": job.file, "glyph": job.glyph, "paths": count});
            if let (Some(n), Some(o)) = (job.notes, entry.as_object_mut()) {
                o.insert("notes".into(), json!(n));
            }
            out.push(entry);
        }
        Ok(out)
    })?;
    Ok(json!({"imported": imported, "added": added, "unmatched": unmatched, "failed": failed_json, "skipped": skipped}))
}
