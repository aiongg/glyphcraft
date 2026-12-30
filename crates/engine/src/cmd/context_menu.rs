//! The canvas context menu as a query (`contextMenu.items`): which items the menu of a click offers, in which sections,
//! greyed out with which refusal, checked or not, and the parameters each item runs with. A window draws the answer;
//! a headless caller runs the items it names. The window's own menu (`crates/ui/src/app/context_menu`) keeps its copy
//! until the new UI replaces it.
//!
//! The click is hit-tested outside the engine (`glyphcraft_tools::hit_test`); the caller passes the object it found
//! and the selection as JSON addresses. The engine holds no selection (decision 0004).
//!
//! - The menu has a section for the object, then `canvas.path` when that object's path is wholly selected, then the
//!   glyph (`canvas`). With no object, the section follows the selection ([`kinds`]).
//! - An object that is not selected becomes the selection first, as a click makes it; the reply's `selection` is the one
//!   the items were judged on. Entries of the given selection that the layer does not have are dropped.
//! - Items are the commands whose `CommandSpec::context` names the section, in the order of [`ORDER`],
//!   plus the items of [`OBJECT_ITEMS`], [`GLYPH_ITEMS`] and [`SHELL_ITEMS`]. A command listed for several
//!   sections appears in the first only.
//! - Rules that hide, relabel or check an item are in `context_menu_rules`. A locked glyph, a locked guide and a
//!   background whose objects the command cannot take grey an item out ([`Menu::targets_ready`]).
//! - Every item and submenu choice lists the `steps` choosing it runs, in order: its command, or the dialog or glyph
//!   picker that asks first, and what follows (a new guide becomes the selection, deleted instructions leave the
//!   instruction selection empty). Engine commands at the start that are more than one run as one `command.batch`, one
//!   undo step. A window command the engine does not run is marked `shell`.
//! - The glyph section starts with the colour swatches and ends with the Copy Glyph Names submenu ([`glyph`]).

mod glyph;
mod hint;

use std::collections::HashMap;

use glyphcraft_geom::Point;
use glyphcraft_tools::{GuideRef, GuideScope, Hit, HitResult, Item, Scene, Selection, guide_drag, segment};
use serde_json::{Map, Value, json};

use self::hint::{Extras, HINT, HOI, IMAGE, IMAGE_ITEMS, Instructor, PS_ITEMS, SET_STEM_REFERENCE, TT_INSTRUCTION, TT_INSTRUCTOR, TT_ITEMS};
use super::context_menu_rules as rules;
use super::*;
use crate::model::{LayerSide, Shape};
use crate::params::{Params, TargetKind};
use crate::selection_targets::{selected_paths, selection_targets, takes_param};

/// Most addresses one list of the selection or one parameter may hold.
const MAX_LIST: usize = 100_000;

pub const CANVAS: &str = "canvas";
pub const NODE: &str = "canvas.node";
pub const SEGMENT: &str = "canvas.segment";
pub const PATH: &str = "canvas.path";
pub const ANCHOR: &str = "canvas.anchor";
pub const COMPONENT: &str = "canvas.component";
pub const GUIDE: &str = "canvas.guide";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "contextMenu.items",
        "Get Canvas Context Menu",
        [],
        None,
        "{glyph: name, layer?: id (default the layer of the first master), side?: \"foreground\" | \"background\" (default foreground), selection?: {points?: [[shape, node]], segments?: [[shape, node]] (by the node that ends them), shapes?: [index], components?: [shape index], anchors?: [name], guides?: [{scope: \"local\" | \"global\", index}], annotations?: [index], hints?: [index], intersections?: [[shape, node, shape, node]]}, object?: {kind: \"node\" | \"handle\" | \"implied\" | \"segment\" | \"anchor\" | \"component\" | \"guide\" | \"extraNode\" | \"attachment\" | \"hint\" | \"image\" | \"instruction\" | \"knob\", index? (a hint or instruction), shape?, node?, before?, after?, start?, name?, guide?: {scope, index}, key?: [shape, node, shape, node], hint?, at?: [x, y]} (what the click hit, as glyphcraft_tools::hit_test reports it), at?: [x, y] (the click in font units, default [0, 0]), focus?: [shape] (the paths that have the focus), tool?: id (the active tool; default none; `trueTypeInstructor` adds the Instructor's items), hintsShown?: bool (Show Hints is on: the hint items join the menu), instructor?: {direction?: \"vertical\" | \"horizontal\", selected?: [instruction position], pixelPreview?: bool, pointIndexes?: bool, previewScale?: 1 | 2 | 4} (the Instructor's state, read while `tool` is the Instructor), hoi?: {axis: tag, picks: [{shape, node, toward: \"up\" | \"down\", kind: \"linear\" | \"intermediatePoint\" | \"handles\" | \"rotation\"}]} (the picked knobs, with the kind of each one's span), textGlyphs?: [name] (text mode with glyphs of the text selected: the menu is the glyph section, with only the items that act on whole glyphs, acting on these glyphs), includeHidden?: bool} → {glyph, layer, side, at, selection, instructions? (the selected instructions, while the Instructor is the tool), sections: [{context, items: [{command, label, visible, enabled, reason?, checked?, alternate?, params, asks?}]}]}; `params` are what the item's command runs with (the selection's targets plus the click); an item that is not enabled carries the refusal in `reason`; a submenu item (Set Stem Reference, Interpolation) lists `choices: [{value, label, checked, params}]` and runs its command with a choice's `params`; the Instructor's view items run `runs` when it is given; `asks` says what the item opens first instead of running (`{dialog}` or `{glyphPicker: purpose}`); every item and choice lists `steps: [{command, params, shell?: true}]`, what choosing it runs in order (`shell` marks a window command the engine does not run; leading engine commands that are several are one `command.batch`); `destructive: true` marks an item that removes something; the glyph section also holds `colors: [{value: 0-11 | null, label, checked, steps, layerSteps}]` (the swatches; `layerSteps` color the edited layer, as with Alt held) and ends with the Copy Glyph Names item, whose `choices` are the formats; items that do not apply to the selection are left out unless `includeHidden`, which lists them with `visible: false`",
        has_doc,
        context_menu_items
    )]
}

/// Engine commands the object sections show, whose registry entries list no context.
/// The attachment items show only for a selection they can act on ([`rules::visible`]).
const OBJECT_ITEMS: &[(&str, &[&str])] = &[
    ("cornerComponent.add", &[NODE]),
    ("cornerComponent.decompose", &[NODE]),
    ("capComponent.add", &[NODE]),
    ("capComponent.decompose", &[NODE]),
    ("segmentComponent.add", &[NODE, SEGMENT, PATH]),
    ("segmentComponent.decompose", &[NODE, SEGMENT]),
    ("brush.add", &[NODE, SEGMENT, PATH]),
    ("brush.decompose", &[NODE, SEGMENT]),
    ("component.flatten", &[COMPONENT]),
    ("anchor.remove", &[ANCHOR]),
];

/// Engine commands the glyph section shows, whose registry entries list no context.
const GLYPH_ITEMS: &[&str] = &["glyph.setExport"];

/// Items of the window's shell, which the engine does not run: id, label and sections. A caller that has a shell runs
/// them there.
const SHELL_ITEMS: &[(&str, &str, &[&str])] = &[
    ("path.focusOnSelectedPath", "Focus on Selected Path", &[NODE, PATH]),
    ("path.clearFocusOnPaths", "Clear Focus on Paths", &[CANVAS]),
    ("glyph.showGlyphsUsingAsComponent", "Show all glyphs that use this glyph as a component", &[CANVAS]),
    (SHOW_IN_FONT_VIEW, "Show Glyph in Font View", &[CANVAS]),
    (rules::GUIDE_PROPERTIES, "Guide Properties…", &[GUIDE]),
    ("smartGlyph.showSettings", "Show Smart Glyph Settings", &[COMPONENT]),
    (EDIT_BASE_GLYPH, "Edit Base Glyph", &[COMPONENT]),
    ("anchor.editName", "Edit Anchor Name", &[ANCHOR]),
];

/// The component section's Edit Base Glyph.
const EDIT_BASE_GLYPH: &str = "component.editBaseGlyph";

/// The glyph section's Show Glyph in Font View: selects the edited glyph in Font View and shows Font View.
pub const SHOW_IN_FONT_VIEW: &str = "contextMenu.showGlyphInFontView";

/// Items whose command removes something from the glyph: their rows show the danger tone.
const DESTRUCTIVE: &[&str] =
    &["guide.remove", "anchor.remove", "hint.ps.deleteHints", "hint.ps.clearGlyphHints", "hint.tt.deleteInstructions", "hint.tt.removeHints"];

/// What runs several engine commands as one undo step.
const BATCH: &str = "command.batch";

/// The window command that opens the glyph picker (`asks.glyphPicker`).
const GLYPH_PICKER: &str = "editView.chooseGlyph";

/// Commands whose registry entries list a context but that the menus leave out: the attachment anchor is chosen from
/// the anchor menu of the component Info box, and the guide settings need a number or colour that a click does not give.
const HIDDEN: &[&str] = &["component.setAnchor", "guide.setThickness", "guide.addMarkers", "guide.setAppearance"];

/// Items that run on a locked glyph: they change no drawing of it.
const ON_LOCKED: &[&str] = &["glyph.toggleLocked", "glyph.setExport", "glyph.makeAlternate", "guide.addGlobal"];

/// Parameters that name objects of the edited side.
const SIDE_OBJECTS: &[&str] = &["points", "segments", "shapes", "extraNodes", "corners", "caps", "segmentComponents", "brushes"];

/// Items that open a dialog for their choice instead of running at once.
const ASKS: &[&str] = &["glyph.componentFromSelection"];

/// Items that open the glyph picker of their kind on the targets the selection gives, and the picker's purpose.
const PICKS: &[(&str, &str)] = &[
    ("glyph.addComponent", "addComponent"),
    ("component.setBaseGlyph", "baseGlyph"),
    ("cornerComponent.add", "addCorner"),
    ("capComponent.add", "addCap"),
    ("segmentComponent.add", "addSegment"),
    ("brush.add", "addBrush"),
];

/// Items drawn only while Alt is held, in place of the item before them.
const ALTERNATES: &[&str] = &[
    "guide.addGlobal",
    "path.expandOutlineForAllMasters",
    "path.toggleNodeTypeInAllMasters",
    "path.convertSegmentToCurveInAllMasters",
    "path.connectNodesInAllMasters",
    "path.closeOpenPathsInAllMasters",
    "path.openCornerInAllMasters",
    "path.reconnectNodesInAllMasters",
    "path.makeNodeFirstInAllMasters",
    "path.insertNodeInAllMasters",
];

/// The order of context menu items. A command missing here comes after these, in
/// registry order.
const ORDER: &[&str] = &[
    "hint.tt.snapPoint",
    "hint.tt.addStemHint",
    "hint.tt.shiftPoints",
    "hint.tt.interpolate",
    "hint.tt.addDelta",
    "path.toggleNodeType",
    "path.toggleNodeTypeInAllMasters",
    "path.toggleSuperSmooth",
    "path.convertSegmentToCurve",
    "path.convertSegmentToCurveInAllMasters",
    "path.connectNodes",
    "path.connectNodesInAllMasters",
    "path.closeOpenPaths",
    "path.closeOpenPathsInAllMasters",
    "path.openCorner",
    "path.openCornerInAllMasters",
    "path.reconnectNodes",
    "path.reconnectNodesInAllMasters",
    "path.sharpenCorner",
    "path.makeNodeFirst",
    "path.makeNodeFirstInAllMasters",
    "path.reverseContours",
    "path.insertNode",
    "path.insertNodeInAllMasters",
    "path.focusOnSelectedPath",
    "path.clearFocusOnPaths",
    "path.lockPath",
    "path.unlockPath",
    "glyph.setExport",
    "glyph.toggleLocked",
    "glyph.makeAlternate",
    SHOW_IN_FONT_VIEW,
    "path.expandOutline",
    "path.expandOutlineForAllMasters",
    "path.addPenPoint",
    "path.setMask",
    "guide.add",
    "guide.addGlobal",
    "guide.makeGlobal",
    "guide.makeLocal",
    "guide.lock",
    "guide.unlock",
    "guide.remove",
    "guide.toggleMeasurement",
    "guide.sliceContours",
    "hint.ps.addHorizontalHint",
    "hint.ps.addVerticalHint",
    "hint.ps.makeGhostHint",
    "hint.ps.deleteHints",
    "hint.ps.autohintGlyph",
    "hint.ps.clearGlyphHints",
    "hint.tt.reverse",
    "hint.tt.setStemReference",
    "hint.tt.makeTripleHint",
    "hint.tt.deleteInstructions",
    "hint.tt.autohintGlyph",
    "hint.tt.removeHints",
];

/// A command a context menu may show.
struct Candidate {
    id: &'static str,
    label: &'static str,
    context: &'static [&'static str],
    spec: Option<&'static CommandSpec>,
}

/// An item of the reply: `check` says whether it can run and why not, `checked` its check mark.
fn entry(command: &str, label: &str, check: &std::result::Result<(), String>, checked: Option<bool>, params: Value) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("command".into(), json!(command));
    m.insert("label".into(), json!(label));
    m.insert("enabled".into(), json!(check.is_ok()));
    if let Err(reason) = check {
        m.insert("reason".into(), json!(reason));
    }
    if let Some(on) = checked {
        m.insert("checked".into(), json!(on));
    }
    m.insert("params".into(), params);
    m
}

/// One step of an item: `command` with `params`, marked `shell` when it is a window command the engine does not run.
fn step(command: &str, params: Value) -> Value {
    let mut m = Map::new();
    m.insert("command".into(), json!(command));
    m.insert("params".into(), params);
    if crate::find_command(command).is_none() {
        m.insert("shell".into(), json!(true));
    }
    Value::Object(m)
}

/// `steps` with the engine commands they start with as one `command.batch` labelled `label`, so that they are one undo
/// step and all or none take effect. One engine command stays as it is.
fn one_transaction(mut steps: Vec<Value>, label: &str) -> Vec<Value> {
    // A command that changes view state alone is no part of the undo step, so the batch ends before it.
    let edits = |s: &Value| s.get("shell").is_none() && !s.get("command").and_then(Value::as_str).is_some_and(crate::view_state::is_view_command);
    let runs = steps.iter().take_while(|s| edits(s)).count();
    if runs < 2 {
        return steps;
    }
    let rest = steps.split_off(runs);
    let batch: Vec<Value> = steps
        .into_iter()
        .map(|s| match s.get("params") {
            Some(Value::Null) | None => json!({"command": s.get("command")}),
            Some(params) => json!({"command": s.get("command"), "params": params}),
        })
        .collect();
    std::iter::once(step(BATCH, json!({"label": label, "steps": batch}))).chain(rest).collect()
}

/// Whether item `id` acts on whole glyphs: the items text mode shows.
fn glyph_item(id: &str) -> bool {
    id == SHOW_IN_FONT_VIEW || crate::find_command(id).is_some_and(|spec| spec.targets.contains(&TargetKind::Glyphs))
}

/// What a click hit besides the objects `tools::hit_test` finds.
enum Clicked {
    Hit(HitResult),
    /// A PostScript hint's badge or marker.
    Hint(usize),
    /// The edited side's image, where no other object lies.
    Image,
    /// A TrueType instruction's badge.
    Instruction(usize),
    /// A knob of the Higher-Order Interpolation tool.
    Knob,
}

/// Everything the items are judged on.
struct Menu<'a> {
    session: &'a Session,
    scene: Scene<'a>,
    selection: Selection,
    hit: Option<HitResult>,
    click: Point,
    extras: Extras,
    /// Text mode: the glyphs of the text selection, which the glyph items act on. Empty otherwise.
    text_glyphs: Vec<String>,
}

/// Every command a menu may show, in menu order. A command whose `when` names a tool shows only while `tool` is it.
fn candidates(tool: &str, hints_shown: bool, instructor: bool) -> Vec<Candidate> {
    let mut all: Vec<Candidate> = crate::command_specs()
        .iter()
        .filter(|c| !c.context.is_empty())
        .filter(|c| c.when.and_then(|w| w.strip_prefix("tool:")).is_none_or(|t| t == tool))
        .map(|c| Candidate { id: c.id, label: c.label, context: c.context, spec: Some(c) })
        .collect();
    for (id, label, context) in SHELL_ITEMS {
        all.push(Candidate { id, label, context, spec: None });
    }
    for spec in GLYPH_ITEMS.iter().filter_map(|id| crate::find_command(id)) {
        all.push(Candidate { id: spec.id, label: spec.label, context: &[CANVAS], spec: Some(spec) });
    }
    for (id, context) in OBJECT_ITEMS {
        if let Some(spec) = crate::find_command(id).filter(|s| s.context.is_empty()) {
            all.push(Candidate { id: spec.id, label: spec.label, context, spec: Some(spec) });
        }
    }
    let mut ours: Vec<(&str, &'static [&'static str])> = Vec::new();
    if hints_shown {
        ours.extend(PS_ITEMS.iter().copied());
    }
    if instructor {
        ours.extend(TT_ITEMS.iter().copied());
    }
    for (id, context) in ours {
        if let Some(spec) = crate::find_command(id) {
            all.push(Candidate { id: spec.id, label: spec.label, context, spec: Some(spec) });
        }
    }
    let rank = |id: &str| ORDER.iter().position(|o| *o == id).unwrap_or(ORDER.len());
    all.sort_by_key(|c| rank(c.id));
    all
}

/// The context menus a click shows, object first, `canvas` last.
fn kinds_of(scene: &Scene, selection: &Selection, hit: Option<&Hit>) -> Vec<&'static str> {
    let whole = selected_paths(scene, selection);
    let object = match hit {
        Some(Hit::Node { shape, .. } | Hit::Handle { shape, .. } | Hit::Implied { shape, .. } | Hit::Segment { shape, .. })
            if whole.contains(shape) =>
        {
            Some(PATH)
        }
        Some(Hit::Node { .. } | Hit::Handle { .. } | Hit::Implied { .. }) => Some(NODE),
        Some(Hit::Segment { .. }) => Some(SEGMENT),
        Some(Hit::Anchor { .. }) => Some(ANCHOR),
        Some(Hit::Component { .. }) => Some(COMPONENT),
        Some(Hit::Guide { .. }) => Some(GUIDE),
        // An attachment's items (Decompose Corner, Decompose Cap…) are in the node menu, and so is an extra node's
        // Add Corner Component.
        Some(Hit::Attachment { .. } | Hit::ExtraNode { .. }) => Some(NODE),
        None if !whole.is_empty() || selection.shapes.iter().any(|&s| scene.path(s).is_some()) => Some(PATH),
        None if !selection.on_curve_points(scene).is_empty() || !selection.intersections.is_empty() => Some(NODE),
        None if !selection.guides.is_empty() => Some(GUIDE),
        None if !selection.anchors.is_empty() => Some(ANCHOR),
        None if !selection.shapes.is_empty() => Some(COMPONENT),
        None if !scene.ps_hints.selected(selection).is_empty() => Some(HINT),
        None if !glyphcraft_tools::attachment::items(scene, selection).is_empty() => Some(NODE),
        None => None,
    };
    object.into_iter().chain([CANVAS]).collect()
}

fn context_menu_items(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("contextMenu.items", v)?;
    let name = p.str("glyph")?;
    let side = match p.opt_str("side")? {
        None | Some("foreground") => LayerSide::Foreground,
        Some("background") => LayerSide::Background,
        Some(other) => return Err(p.bad(format!("`side` is `foreground` or `background`, not `{other}`"))),
    };
    let layer_id = p.opt_str("layer")?;
    let tool = p.opt_str("tool")?.unwrap_or_default();
    let include_hidden = p.bool_or("includeHidden", false)?;
    let text_glyphs: Vec<String> = match p.opt_strings("textGlyphs")? {
        Some(names) if names.len() > MAX_LIST => {
            return Err(p.bad(format!("`textGlyphs` holds {} names; at most {MAX_LIST} are allowed", names.len())));
        }
        Some(names) => {
            let font = s.font()?;
            let mut seen = std::collections::BTreeSet::new();
            names.into_iter().filter(|n| font.glyph(n).is_some() && seen.insert(*n)).map(str::to_string).collect()
        }
        None => Vec::new(),
    };
    let instructor = Instructor::parse(&p, tool, side)?;
    let hoi = hint::Hoi::parse(&p)?;
    // The PostScript hints come from a query, which needs the session whole: ask before the scene borrows the font.
    let hints = if p.bool_or("hintsShown", false)? && side == LayerSide::Foreground {
        let font = s.font()?;
        let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        let layer = match layer_id {
            Some(id) => Some(id.to_string()),
            None => font.masters.first().and_then(|m| glyph.layer(&m.id)).map(|l| l.id.clone()),
        };
        let listed = layer.and_then(|layer| s.query("hint.ps.listHints", &json!({"glyph": name, "layer": layer})).ok());
        listed.map(|list| list.get("hints").and_then(Value::as_array).cloned().unwrap_or_default())
    } else {
        None
    };
    let font = s.font()?;
    if font.glyph(name).is_none() {
        return Err(p.bad(format!("there is no glyph `{name}`")));
    }
    let data = s.glyph_data().ok();
    let mut scene = Scene::from_font_side(font, data.as_deref(), name, layer_id, side)
        .ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{}`", layer_id.unwrap_or("of the first master"))))?;
    scene.guides_shown = true;
    scene.focus = match p.opt_array("focus")? {
        Some(list) => Some(indices(&p, "focus", list)?),
        None => None,
    };
    if let Some(entries) = &hints {
        scene.ps_hints = hint::marks(entries);
    }
    let image_locked = font
        .glyph(&scene.glyph)
        .and_then(|g| g.layers.iter().find(|l| l.id == scene.layer_id))
        .and_then(|l| match side {
            LayerSide::Foreground => l.info.image.as_ref(),
            LayerSide::Background => l.info.background.as_ref()?.image.as_ref(),
        })
        .map(|image| image.locked);
    let click = match p.get("at") {
        Some(at) => point(&p, "at", at)?,
        None => Point::new(0.0, 0.0),
    };
    let mut selection = match p.get("selection") {
        Some(sel) => selection_of(&p, &scene, sel)?,
        None => Selection::new(),
    };
    selection.retain_valid(&scene);
    let clicked = match p.get("object") {
        Some(object) => Some(clicked_of(&p, &scene, object, click)?),
        None => None,
    };
    let mut extras = Extras { instructor, hoi, image_locked };
    // A click on an object that is not selected selects it.
    let mut hit = None;
    let mut kinds = match clicked {
        Some(Clicked::Hit(h)) => {
            if !h.selected_in(&selection) {
                selection = Selection::from_items(h.items());
                let named = selection.len();
                selection.retain_valid(&scene);
                if selection.len() != named {
                    return Err(p.bad("`object` names something the layer does not have"));
                }
            }
            hit = Some(h);
            None
        }
        Some(Clicked::Hint(index)) => {
            if !selection.hints.contains(&index) {
                selection = Selection::from_items([Item::Hint(index)]);
            }
            Some(vec![HINT, CANVAS])
        }
        Some(Clicked::Image) => {
            if image_locked == Some(false) {
                selection = Selection::new();
            }
            Some(vec![IMAGE, CANVAS])
        }
        Some(Clicked::Instruction(index)) => {
            let instructor =
                extras.instructor.as_mut().ok_or_else(|| p.bad("`object` is an instruction, but the Instructor is not the active `tool`"))?;
            if !instructor.selected.contains(&index) {
                instructor.selected = [index].into_iter().collect();
            }
            Some(vec![TT_INSTRUCTION, CANVAS])
        }
        Some(Clicked::Knob) => Some(vec![HOI, CANVAS]),
        None => None,
    };
    let on_knob = kinds.as_ref().is_some_and(|k| k.contains(&HOI));
    let mut kinds = kinds.take().unwrap_or_else(|| kinds_of(&scene, &selection, hit.as_ref().map(|h| &h.hit)));
    if !text_glyphs.is_empty() {
        // Text mode: the click hits no object, and the menu is the glyph section.
        kinds = vec![CANVAS];
        hit = None;
        selection = Selection::new();
    }
    if extras.instructor.is_some() && !on_knob && text_glyphs.is_empty() {
        kinds.push(TT_INSTRUCTOR);
    }
    let menu = Menu { session: s, scene, selection, hit, click, extras, text_glyphs };
    let all = candidates(tool, menu.scene.ps_hints.shown, menu.extras.instructor.is_some());
    let on_guide = kinds.contains(&GUIDE);
    let mut shown: Vec<&'static str> = Vec::new();
    let mut sections = Vec::new();
    for kind in kinds {
        if kind == HOI || kind == TT_INSTRUCTOR {
            let section = if kind == HOI { menu.hoi_section() } else { menu.instructor_section() };
            sections.extend(section);
            continue;
        }
        let mut items = Vec::new();
        let here: Vec<&Candidate> = all.iter().filter(|c| c.context.contains(&kind) && !shown.contains(&c.id)).collect();
        for c in here {
            let visible = menu.visible(c.id, on_guide);
            if visible || include_hidden {
                items.push(menu.item(c, visible));
                if visible {
                    shown.push(c.id);
                }
            }
        }
        if kind == CANVAS {
            items.push(menu.copy_names_item());
        }
        if items.iter().any(|i| i["visible"] == true) || (include_hidden && !items.is_empty()) {
            let mut section = json!({"context": kind, "items": items});
            if kind == CANVAS
                && let (Some(m), Ok(font)) = (section.as_object_mut(), menu.session.font())
            {
                m.insert(
                    "colors".into(),
                    json!(glyph::colors(font, &menu.glyphs(), Some(menu.scene.layer_id.as_str()), &menu.session.settings().label_names())),
                );
            }
            sections.push(section);
        }
    }
    let selection = serde_json::to_value(&menu.selection).map_err(|e| p.bad(e.to_string()))?;
    let mut reply = json!({
        "glyph": menu.scene.glyph,
        "layer": menu.scene.layer_id,
        "side": if side == LayerSide::Background { "background" } else { "foreground" },
        "at": [click.x, click.y],
        "selection": selection,
        "sections": sections,
    });
    if let (Some(instructor), Some(m)) = (&menu.extras.instructor, reply.as_object_mut()) {
        m.insert("instructions".into(), json!(instructor.selected));
    }
    Ok(reply)
}

impl Menu<'_> {
    /// Whether item `id` shows for this selection; `on_guide` when the menu has the guide section.
    fn visible(&self, id: &str, on_guide: bool) -> bool {
        // On a guide the menu offers the guide's commands; adding a guide is for clicks off guides.
        if on_guide && matches!(id, "guide.add" | "guide.addGlobal") || HIDDEN.contains(&id) {
            return false;
        }
        if !self.text_glyphs.is_empty() && !glyph_item(id) {
            return false;
        }
        if IMAGE_ITEMS.contains(&id) {
            return self.image_item_visible(id);
        }
        rules::component_targets(self.session.font().ok(), &self.scene, &self.selection, id).is_none_or(|list| !list.is_empty())
            && rules::visible(&self.scene, &self.selection, id)
    }

    /// The item as the reply lists it.
    fn item(&self, c: &Candidate, visible: bool) -> Value {
        let params = self.params_for(c.id);
        let check = match c.spec {
            Some(spec) => (spec.enabled)(self.session)
                .and_then(|()| rules::supplies(&self.scene, &self.selection, spec))
                .and_then(|()| self.hint_ready(c.id))
                .and_then(|()| self.instruction_ready(c.id))
                .and_then(|()| self.point_ready(c.id))
                .and_then(|()| self.targets_ready(spec, &params)),
            None => self.shell_enabled(c.id),
        };
        let label = rules::label(&self.scene, &self.selection, c.id).unwrap_or(c.label);
        let checked = match c.id {
            "glyph.setExport" => self.session.font().ok().and_then(|f| f.glyph(&self.scene.glyph)).map(|g| g.export),
            _ => rules::checked(&self.scene, &self.selection, c.id),
        };
        let steps = self.steps_for(c.id, &params, label);
        let mut m = entry(c.id, label, &check, checked, params);
        m.insert("visible".into(), json!(visible));
        m.insert("steps".into(), Value::Array(steps));
        if DESTRUCTIVE.contains(&c.id) {
            m.insert("destructive".into(), json!(true));
        }
        if ALTERNATES.contains(&c.id) {
            m.insert("alternate".into(), json!(true));
        }
        if c.id == SET_STEM_REFERENCE && check.is_ok() {
            m.insert("choices".into(), Value::Array(self.stem_choices()));
        }
        if let Some((_, purpose)) = PICKS.iter().find(|(item, _)| *item == c.id) {
            m.insert("asks".into(), json!({"glyphPicker": purpose}));
        } else if ASKS.contains(&c.id) {
            m.insert("asks".into(), json!({"dialog": c.id}));
        }
        Value::Object(m)
    }

    /// The refusals of `spec`'s command that depend on what `params` name: objects of the background for a command that
    /// edits the foreground only (it would change the foreground's objects at the same indices), a locked glyph, a
    /// locked guide, a locked component that would be decomposed.
    fn targets_ready(&self, spec: &CommandSpec, params: &Value) -> std::result::Result<(), String> {
        let id = spec.id;
        if self.scene.side == LayerSide::Background && !takes_param(spec, "side?") && SIDE_OBJECTS.iter().any(|key| params.get(key).is_some()) {
            return Err("it acts on the foreground; leave the background first".into());
        }
        let one = params.get("guide").into_iter();
        let list = params.get("guides").and_then(Value::as_array).into_iter().flatten();
        let guides: Vec<GuideRef> = one.chain(list).filter_map(|g| serde_json::from_value(g.clone()).ok()).collect();
        // Global guides belong to the master, so a locked glyph leaves them free.
        let master_only = matches!(id, "guide.lock" | "guide.unlock" | "guide.remove" | "guide.toggleMeasurement")
            && !guides.is_empty()
            && guides.iter().all(|g| g.scope == GuideScope::Global);
        if spec.journal && !master_only && !ON_LOCKED.contains(&id) {
            self.glyphs_unlocked()?;
        }
        if id.starts_with("guide.")
            && !matches!(id, "guide.lock" | "guide.unlock")
            && let Some(g) = guides.iter().find(|g| guide_drag::guide(&self.scene, **g).is_some_and(|guide| guide.locked))
        {
            return Err(format!("{} guide {} is locked: unlock it first (guide.unlock)", g.scope.as_str(), g.index));
        }
        if id == "component.decompose" {
            let locked = |i: &usize| matches!(self.scene.layer.shapes.get(*i), Some(Shape::Component(c)) if c.info.locked);
            let named = ["components", "shapes"].iter().filter_map(|key| params.get(key)?.as_array()).flatten();
            if let Some(i) = named.filter_map(Value::as_u64).filter_map(|i| usize::try_from(i).ok()).find(locked) {
                return Err(format!("component {i} is locked: unlock it to decompose it"));
            }
        }
        Ok(())
    }

    /// The refusal of a command that edits a locked glyph, when every glyph the items act on is locked. With an
    /// unlocked one among them the command runs and leaves the locked ones out.
    fn glyphs_unlocked(&self) -> std::result::Result<(), String> {
        let Ok(font) = self.session.font() else { return Ok(()) };
        let glyphs = self.glyphs();
        if !glyphs.iter().all(|n| font.glyph(n).is_some_and(|g| g.info.locked)) {
            return Ok(());
        }
        match glyphs.into_iter().next() {
            Some(name) => Err(crate::EngineError::Locked(name).to_string()),
            None => Ok(()),
        }
    }

    /// The glyphs the glyph items act on: the text selection's in text mode, else the edited glyph.
    fn glyphs(&self) -> Vec<String> {
        if self.text_glyphs.is_empty() { vec![self.scene.glyph.clone()] } else { self.text_glyphs.clone() }
    }

    /// The glyph section's last item: Copy Glyph Names, a submenu of the formats.
    fn copy_names_item(&self) -> Value {
        let glyphs = self.glyphs();
        let choices: Vec<Value> = glyph::COPY_FORMATS
            .iter()
            .map(|(format, label)| {
                let params = json!({"glyphs": glyphs, "format": format});
                let steps = [step("glyph.copyGlyphNames", params.clone())];
                json!({"value": format, "label": label, "checked": false, "params": params, "steps": steps})
            })
            .collect();
        let mut m = entry("glyph.copyGlyphNames", "Copy Glyph Names", &Ok(()), None, json!({"glyphs": glyphs}));
        m.insert("visible".into(), json!(true));
        m.insert("choices".into(), Value::Array(choices));
        Value::Object(m)
    }

    /// What choosing item `id` runs, in order, given the `params` it runs with: the dialog or glyph picker that asks
    /// first, else its command, then what follows it.
    fn steps_for(&self, id: &str, params: &Value, label: &str) -> Vec<Value> {
        let scene = &self.scene;
        if id == rules::GUIDE_PROPERTIES {
            return vec![step("dialog.open", params.clone())];
        }
        if id == SHOW_IN_FONT_VIEW {
            return vec![step("fontView.setSelection", json!({"glyphs": self.glyphs(), "reveal": true})), step("fontView.show", json!({}))];
        }
        if id == "smartGlyph.showSettings" {
            let base = match self.hit.as_ref().map(|h| &h.hit) {
                Some(Hit::Component { shape }) => match scene.layer.shapes.get(*shape) {
                    Some(Shape::Component(c)) => Some(c.glyph.clone()),
                    _ => None,
                },
                _ => None,
            };
            return vec![step(id, base.map_or_else(|| json!({}), |glyph| json!({"glyph": glyph})))];
        }
        if let Some((_, purpose)) = PICKS.iter().find(|(item, _)| *item == id) {
            let mut m = params.as_object().cloned().unwrap_or_default();
            m.insert("purpose".into(), json!(purpose));
            return vec![step(GLYPH_PICKER, Value::Object(m))];
        }
        if ASKS.contains(&id) {
            return vec![step("dialog.open", json!({"command": id, "params": params}))];
        }
        let mut out = vec![step(id, params.clone())];
        match id {
            "guide.add" => out.push(step("selection.set", json!({"guides": [{"scope": "local", "index": scene.local_guides().len()}]}))),
            "guide.addGlobal" => out.push(step("selection.set", json!({"guides": [{"scope": "global", "index": scene.global_guides.len()}]}))),
            // The positions after deleted instructions move, so no instruction stays selected.
            "hint.tt.deleteInstructions" => out.push(step("hint.tt.selectInstructions", json!({"instructions": [], "mode": "replace"}))),
            _ => {}
        }
        one_transaction(out, label)
    }

    /// The component Edit Base Glyph opens: the clicked one, else the only selected one.
    fn component_meant(&self) -> Option<usize> {
        if let Some(Hit::Component { shape }) = self.hit.as_ref().map(|h| &h.hit) {
            return Some(*shape);
        }
        let mut selected = self.selection.shapes.iter().copied().filter(|i| matches!(self.scene.layer.shapes.get(*i), Some(Shape::Component(_))));
        selected.next().filter(|_| selected.next().is_none())
    }

    /// Whether a shell item of [`SHELL_ITEMS`] can run now.
    fn shell_enabled(&self, id: &str) -> std::result::Result<(), String> {
        match id {
            "path.focusOnSelectedPath" if self.selection.points.is_empty() => Err("select a point of the paths to focus on first".into()),
            "path.clearFocusOnPaths" if self.scene.focus.is_none() => Err("no path has the focus".into()),
            rules::GUIDE_PROPERTIES if self.selection.guides.len() != 1 => Err("select one guide first".into()),
            "anchor.editName" if self.selection.anchors.len() != 1 => Err("select one anchor first".into()),
            "anchor.editName" if self.scene.locked => Err("the glyph is locked: unlock it first".into()),
            EDIT_BASE_GLYPH if self.component_meant().is_none() => Err("select one component first".into()),
            _ => Ok(()),
        }
    }

    /// The parameters item `id` runs with: [`Self::object_params`], and in text mode the text selection's glyphs for
    /// an item that acts on whole glyphs.
    fn params_for(&self, id: &str) -> Value {
        let mut params = self.object_params(id);
        if !self.text_glyphs.is_empty()
            && glyph_item(id)
            && let Some(m) = params.as_object_mut()
        {
            m.remove("glyph");
            m.insert("glyphs".into(), json!(self.text_glyphs));
        }
        params
    }

    /// The parameters item `id` runs with: the targets from the selection, plus what the click adds.
    fn object_params(&self, id: &str) -> Value {
        let scene = &self.scene;
        let selection = &self.selection;
        if id == EDIT_BASE_GLYPH {
            return self.component_meant().map_or_else(|| json!({}), |component| json!({"component": component}));
        }
        if id == rules::GUIDE_PROPERTIES {
            let one = selection.guides.iter().next().copied().and_then(|r| guide_drag::guide(scene, r).map(|g| (r, g)));
            return match one {
                Some((r, g)) => json!({"dialog": rules::GUIDE_PROPERTIES, "params": guide_drag::properties(scene, r, g)}),
                None => Value::Null,
            };
        }
        if let Some(params) = self.targets(id) {
            return params;
        }
        let Some(spec) = crate::find_command(id) else { return json!({}) };
        let mut m = if spec.targets.is_empty() { Map::new() } else { selection_targets(scene, selection, spec) };
        let takes = |k: TargetKind| spec.targets.contains(&k);
        let hit = self.hit.as_ref().map(|h| &h.hit);
        let hit_at = self.hit.as_ref().map_or(self.click, |h| h.at);
        let click = self.click;
        if takes(TargetKind::Segments)
            && !takes(TargetKind::Points)
            && let Some(Hit::Segment { shape, node, .. }) = hit
        {
            m.insert("segments".into(), json!([[shape, node]]));
        }
        // A guide goes through the clicked node, else through the click.
        let place = if matches!(hit, Some(Hit::Node { .. })) { hit_at } else { click };
        if let Some(components) = rules::component_targets(self.session.font().ok(), scene, selection, id) {
            m.insert("components".into(), json!(components));
            m.remove("shapes");
        }
        match rules::one_layer(id) {
            "path.makeNodeFirst" => {
                if let Some(Hit::Node { shape, node }) = hit {
                    m.remove("points");
                    m.insert("point".into(), json!([shape, node]));
                }
            }
            "path.insertNode" | "path.addPenPoint" => {
                let near = if matches!(hit, Some(Hit::Segment { .. })) { hit_at } else { click };
                m.insert("near".into(), json!([near.x, near.y]));
            }
            "guide.add" => match selection.on_curve_points(scene).as_slice() {
                [a, b] => {
                    m.insert("throughPoints".into(), json!([[a.0, a.1], [b.0, b.1]]));
                }
                _ => {
                    m.insert("x".into(), json!(place.x));
                    m.insert("y".into(), json!(place.y));
                }
            },
            "guide.addGlobal" | "anchor.add" => {
                m.insert("x".into(), json!(place.x));
                m.insert("y".into(), json!(place.y));
            }
            // Each moves the selected guides of the other scope only.
            "guide.makeGlobal" | "guide.makeLocal" => {
                let from = if id == "guide.makeGlobal" { GuideScope::Local } else { GuideScope::Global };
                if let Some(list) = m.get_mut("guides").and_then(Value::as_array_mut) {
                    list.retain(|g| g.get("scope").and_then(Value::as_str) == Some(from.as_str()));
                }
            }
            "guide.toggleMeasurement" => {
                let guide = match hit {
                    Some(Hit::Guide { guide }) => Some(*guide),
                    _ => selection.guides.iter().next().copied(),
                };
                if let Some(g) = guide {
                    m.insert("guide".into(), json!({"scope": g.scope.as_str(), "index": g.index}));
                }
            }
            "cornerComponent.decompose" => {
                m.insert("corners".into(), json!(rules::selected_corners(scene, selection)));
            }
            "capComponent.decompose" | "segmentComponent.decompose" | "brush.decompose" => {
                if let Some(kind) = rules::decompose_kind(id) {
                    m.insert(kind.list_key().into(), json!(rules::selected_attachments(scene, selection, kind)));
                }
                m.entry("glyph").or_insert_with(|| json!(scene.glyph));
                m.entry("layer").or_insert_with(|| json!(scene.layer_id));
            }
            "glyph.setExport" => {
                let exports = self.session.font().ok().and_then(|f| f.glyph(&scene.glyph)).is_none_or(|g| g.export);
                m.insert("glyphs".into(), json!([scene.glyph]));
                m.insert("export".into(), json!(!exports));
            }
            "path.setReversePaths" => {
                m.insert("reverse".into(), json!(!rules::paths_reversed(scene, selection)));
            }
            "path.setMask" => {
                let shapes: Vec<usize> = m
                    .get("shapes")
                    .and_then(Value::as_array)
                    .map(|list| list.iter().filter_map(Value::as_u64).filter_map(|v| usize::try_from(v).ok()).collect())
                    .unwrap_or_default();
                let masked = !shapes.is_empty() && shapes.iter().all(|&s| scene.path(s).is_some_and(|p| p.info.attrs.mask.is_some()));
                m.insert("mask".into(), json!(!masked));
            }
            _ => {}
        }
        Value::Object(m)
    }
}

/// A list of at most [`MAX_LIST`] indices.
fn indices(p: &Params, key: &str, list: &[Value]) -> Result<Vec<usize>> {
    if list.len() > MAX_LIST {
        return Err(p.bad(format!("`{key}` holds {} entries; at most {MAX_LIST} are allowed", list.len())));
    }
    list.iter()
        .map(|v| v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| p.bad(format!("`{key}` holds indices; `{v}` is not one"))))
        .collect()
}

/// `[x, y]`, both finite.
fn point(p: &Params, key: &str, v: &Value) -> Result<Point> {
    let xy = v.as_array().filter(|a| a.len() == 2).and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)));
    match xy {
        Some((x, y)) if x.is_finite() && y.is_finite() => Ok(Point::new(x, y)),
        _ => Err(p.bad(format!("`{key}` is [x, y], two finite numbers"))),
    }
}

/// The selection a `selection` parameter names: the lists of [`Selection::from_value`], plus `segments` (each selects
/// the two end nodes of the segment that ends at the node) and `components` (shape indices).
fn selection_of(p: &Params, scene: &Scene, v: &Value) -> Result<Selection> {
    let mut selection = Selection::from_value(v).map_err(|e| p.bad(format!("`selection`: {e}")))?;
    if let Some(list) = v.get("components").and_then(Value::as_array) {
        selection.shapes.extend(indices(p, "selection.components", list)?);
    }
    if let Some(list) = v.get("segments").and_then(Value::as_array) {
        if list.len() > MAX_LIST {
            return Err(p.bad(format!("`selection.segments` holds {} entries; at most {MAX_LIST} are allowed", list.len())));
        }
        // By shape: the node that starts the segment ending at each node.
        let mut starts: HashMap<usize, HashMap<usize, usize>> = HashMap::new();
        for entry in list {
            let pair = entry.as_array().filter(|a| a.len() == 2).and_then(|a| {
                let n = |i: usize| a.get(i)?.as_u64().and_then(|n| usize::try_from(n).ok());
                Some((n(0)?, n(1)?))
            });
            let (shape, node) = pair.ok_or_else(|| p.bad("`selection.segments` holds [shape, node] pairs"))?;
            let of_shape = starts.entry(shape).or_insert_with(|| {
                scene.path(shape).map(|path| segment::segments(shape, path).into_iter().map(|seg| (seg.end, seg.start)).collect()).unwrap_or_default()
            });
            let start = *of_shape.get(&node).ok_or_else(|| p.bad(format!("shape {shape} has no segment ending at node {node}")))?;
            selection.points.insert((shape, start));
            selection.points.insert((shape, node));
        }
    }
    Ok(selection)
}

/// What an `object` parameter says the click hit.
fn clicked_of(p: &Params, scene: &Scene, v: &Value, click: Point) -> Result<Clicked> {
    let kind = v.get("kind").and_then(Value::as_str).ok_or_else(|| p.bad("`object.kind` is required"))?;
    let num = |key: &str| -> Result<usize> {
        v.get(key)
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| p.bad(format!("`object.{key}` is an index (kind `{kind}`)")))
    };
    match kind {
        "hint" => return Ok(Clicked::Hint(num("index")?)),
        "image" => return Ok(Clicked::Image),
        "instruction" => return Ok(Clicked::Instruction(num("index")?)),
        "knob" => return Ok(Clicked::Knob),
        _ => {}
    }
    let hit = match kind {
        "node" => Hit::Node { shape: num("shape")?, node: num("node")? },
        "handle" => Hit::Handle { shape: num("shape")?, node: num("node")? },
        "implied" => Hit::Implied { shape: num("shape")?, before: num("before")?, after: num("after")? },
        "segment" => {
            let (shape, node) = (num("shape")?, num("node")?);
            let start = match v.get("start") {
                Some(_) => num("start")?,
                None => scene
                    .path(shape)
                    .and_then(|path| segment::segments(shape, path).into_iter().find(|seg| seg.end == node).map(|seg| seg.start))
                    .ok_or_else(|| p.bad(format!("shape {shape} has no segment ending at node {node}")))?,
            };
            let t = v.get("t").and_then(Value::as_f64).filter(|t| t.is_finite()).unwrap_or(0.5);
            Hit::Segment { shape, node, start, t, line: v.get("line").and_then(Value::as_bool).unwrap_or(false) }
        }
        "anchor" => {
            Hit::Anchor { name: v.get("name").and_then(Value::as_str).ok_or_else(|| p.bad("`object.name` is required (kind `anchor`)"))?.to_string() }
        }
        "component" => Hit::Component { shape: num("shape")? },
        "guide" => {
            let guide = v
                .get("guide")
                .and_then(|g| serde_json::from_value(g.clone()).ok())
                .ok_or_else(|| p.bad("`object.guide` is {scope, index} (kind `guide`)"))?;
            Hit::Guide { guide }
        }
        "extraNode" => {
            let key = v
                .get("key")
                .and_then(Value::as_array)
                .filter(|a| a.len() == 4)
                .and_then(|a| {
                    let n = |i: usize| a.get(i)?.as_u64().and_then(|n| usize::try_from(n).ok());
                    Some([n(0)?, n(1)?, n(2)?, n(3)?])
                })
                .ok_or_else(|| p.bad("`object.key` is [shape, node, shape, node] (kind `extraNode`)"))?;
            Hit::ExtraNode { key }
        }
        "attachment" => Hit::Attachment { hint: num("hint")? },
        other => return Err(p.bad(format!("unknown `object.kind` `{other}`"))),
    };
    let at = match v.get("at") {
        Some(at) => point(p, "object.at", at)?,
        None => match &hit {
            Hit::Node { shape, node } | Hit::Handle { shape, node } => scene.node(*shape, *node).map_or(click, |n| Point::new(n.x, n.y)),
            _ => click,
        },
    };
    let locked = match &hit {
        Hit::Node { shape, .. } | Hit::Handle { shape, .. } | Hit::Segment { shape, .. } => scene.path(*shape).is_some_and(|path| path.info.locked),
        _ => false,
    };
    Ok(Clicked::Hit(HitResult { hit, at, locked: locked || scene.locked }))
}
