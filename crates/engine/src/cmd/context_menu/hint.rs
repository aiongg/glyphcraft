//! The parts of the canvas context menu (`contextMenu.items`) that depend on more than the selection: the image, the
//! PostScript hints, the TrueType Instructor and the Higher-Order Interpolation tool. The window keeps that state in
//! its tool and view models; the query takes it as parameters.
//!
//! - `canvas.image`: Unlock Image on a locked image, Set Crop to Layer Bounds and Reset Crop on an unlocked one.
//! - `canvas.hint`: Make Ghost Hint and Delete Hints, on a clicked hint. While `hintsShown`, the hint items also join the
//!   node, path and glyph sections.
//! - `canvas.ttInstruction`: on an instruction's badge, Reverse and Set Stem Reference (a submenu of the stem choices)
//!   on Stem instructions, Make Triple Hint on three vertical ones, Delete Instructions.
//! - `canvas.ttInstructor`: the Instructor's view items, last, while that tool is active.
//! - While the Instructor is active, the node and path sections start with the instructions added on the selected points,
//!   each greyed out with the refusal its command would give ([`Menu::point_ready`]), and the glyph section offers
//!   Autohint and Remove Hints.
//! - `canvas.hoi`: the Interpolation submenu of the picked knobs.

use std::collections::BTreeSet;

use glyphcraft_tools::hint_drag::{self, HintMark, HintMarks};
use glyphcraft_tools::hoi::{Kind, Toward};
use glyphcraft_tools::tt_instructor::{self, TtDirection};
use serde_json::{Map, Value, json};

use super::{CANVAS, Menu, NODE, PATH};
use crate::hinting::settings::is_hint_master;
use crate::hinting::stem_choice::stem_choices;
use crate::hinting::{Direction, NodeRef, StemRef, TouchedState, TtInstruction, TtKind, TtPoint, ZoneRef, tt_instructions};
use crate::model::LayerSide;
use crate::params::Params;

/// The image's section.
pub const IMAGE: &str = "canvas.image";
/// A PostScript hint's badge or marker, while the hints show.
pub const HINT: &str = "canvas.hint";
/// A TrueType instruction's badge, while the TrueType Instructor is the active tool.
pub const TT_INSTRUCTION: &str = "canvas.ttInstruction";
/// The TrueType Instructor's view items, the last section while that tool is active.
pub const TT_INSTRUCTOR: &str = "canvas.ttInstructor";
/// The knobs of the Higher-Order Interpolation tool, and the command of their submenu.
pub const HOI: &str = "canvas.hoi";
pub const INTERPOLATION: &str = "hoi.setInterpolationType";
/// The instruction section's submenu of stem choices.
pub const SET_STEM_REFERENCE: &str = "hint.tt.setStemReference";

/// The image section's items: Unlock Image shows on a locked image, the others on an unlocked one.
pub const IMAGE_ITEMS: &[&str] = &["image.unlock", "image.setCropToLayerBounds", "image.resetCrop"];

/// The PostScript hint commands the menus show while the hints show, with the menus that show them (their rows name
/// no `context`: these menus exist only while hints are shown).
pub const PS_ITEMS: &[(&str, &[&str])] = &[
    ("hint.ps.addHorizontalHint", &[NODE, PATH, CANVAS]),
    ("hint.ps.addVerticalHint", &[NODE, PATH, CANVAS]),
    ("hint.ps.makeGhostHint", &[HINT]),
    ("hint.ps.deleteHints", &[HINT]),
    ("hint.ps.autohintGlyph", &[CANVAS]),
    ("hint.ps.clearGlyphHints", &[CANVAS]),
];

/// The TrueType commands the menus show while the Instructor is active, with their sections (their rows name no
/// `context`: the instruction section exists only on an instruction's badge, and the glyph section offers the two
/// glyph items only in the Instructor).
pub const TT_ITEMS: &[(&str, &[&str])] = &[
    ("hint.tt.reverse", &[TT_INSTRUCTION]),
    (SET_STEM_REFERENCE, &[TT_INSTRUCTION]),
    ("hint.tt.makeTripleHint", &[TT_INSTRUCTION]),
    ("hint.tt.deleteInstructions", &[TT_INSTRUCTION]),
    ("hint.tt.autohintGlyph", &[CANVAS]),
    ("hint.tt.removeHints", &[CANVAS]),
];

/// The instruction section's items, which act on the selected instructions.
const INSTRUCTION_ITEMS: &[&str] = &["hint.tt.reverse", SET_STEM_REFERENCE, "hint.tt.makeTripleHint", "hint.tt.deleteInstructions"];

/// The instructions the node and path sections add on the selected points while the Instructor is active.
const POINT_ITEMS: &[&str] = &["hint.tt.snapPoint", "hint.tt.addStemHint", "hint.tt.shiftPoints", "hint.tt.interpolate", "hint.tt.addDelta"];

/// The Hinting Preview scale items: (item id, label, scale).
const PREVIEW_SCALES: [(&str, &str, u8); 3] = [
    ("contextMenu.hintingPreviewScale1x", "Hinting Preview 1×", 1),
    ("contextMenu.hintingPreviewScale2x", "Hinting Preview 2×", 2),
    ("contextMenu.hintingPreviewScale4x", "Hinting Preview 4×", 4),
];

/// The command a scale item runs.
const SCALE_COMMAND: &str = "hint.tt.setPreviewScale";

/// The state the sections of this module read, from the parameters.
#[derive(Debug, Default)]
pub struct Extras {
    pub instructor: Option<Instructor>,
    pub hoi: Option<Hoi>,
    /// Whether the edited side's image is locked; `None` without an image there.
    pub image_locked: Option<bool>,
}

/// The TrueType Instructor's view state.
#[derive(Clone, Debug)]
pub struct Instructor {
    pub direction: TtDirection,
    /// The selected instructions, by position in the layer's instruction list.
    pub selected: BTreeSet<usize>,
    pub pixel_preview: bool,
    pub point_indexes: bool,
    pub scale: u8,
}

/// The picked knobs of the Higher-Order Interpolation tool.
#[derive(Clone, Debug)]
pub struct Hoi {
    pub axis: String,
    pub picks: Vec<Pick>,
}

/// One picked knob and the kind of its span.
#[derive(Clone, Copy, Debug)]
pub struct Pick {
    pub shape: usize,
    pub node: usize,
    pub toward: Toward,
    pub kind: Kind,
}

impl Instructor {
    /// The Instructor's state when `tool` is the Instructor and the foreground is edited.
    pub fn parse(p: &Params, tool: &str, side: LayerSide) -> crate::Result<Option<Self>> {
        if tool != tt_instructor::ID || side != LayerSide::Foreground {
            return Ok(None);
        }
        let obj = p.opt_object("instructor")?;
        let get = |key: &str| obj.and_then(|o| o.get(key));
        let direction = match get("direction").and_then(Value::as_str) {
            None | Some("vertical") => TtDirection::Vertical,
            Some("horizontal") => TtDirection::Horizontal,
            Some(other) => return Err(p.bad(format!("`instructor.direction` is `vertical` or `horizontal`, not `{other}`"))),
        };
        let selected = match get("selected").and_then(Value::as_array) {
            Some(list) => super::indices(p, "instructor.selected", list)?.into_iter().collect(),
            None => BTreeSet::new(),
        };
        let scale = match get("previewScale").and_then(Value::as_u64) {
            None => 1,
            Some(n @ (1 | 2 | 4)) => n as u8,
            Some(n) => return Err(p.bad(format!("`instructor.previewScale` is 1, 2 or 4, not {n}"))),
        };
        let on = |key: &str| get(key).and_then(Value::as_bool).unwrap_or(false);
        Ok(Some(Instructor { direction, selected, pixel_preview: on("pixelPreview"), point_indexes: on("pointIndexes"), scale }))
    }

    fn hinting_direction(&self) -> Direction {
        match self.direction {
            TtDirection::Vertical => Direction::Vertical,
            TtDirection::Horizontal => Direction::Horizontal,
        }
    }
}

impl Hoi {
    /// The picked knobs: `hoi: {axis, picks: [{shape, node, toward: "up" | "down", kind}]}`.
    pub fn parse(p: &Params) -> crate::Result<Option<Self>> {
        let Some(obj) = p.opt_object("hoi")? else { return Ok(None) };
        let axis = obj.get("axis").and_then(Value::as_str).ok_or_else(|| p.bad("`hoi.axis` is an axis tag"))?.to_string();
        let list = obj.get("picks").and_then(Value::as_array).ok_or_else(|| p.bad("`hoi.picks` is a list"))?;
        if list.len() > super::MAX_LIST {
            return Err(p.bad(format!("`hoi.picks` holds {} entries; at most {} are allowed", list.len(), super::MAX_LIST)));
        }
        let mut picks = Vec::new();
        for entry in list {
            let num = |key: &str| entry.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
            let toward = match entry.get("toward").and_then(Value::as_str) {
                Some("up") => Toward::Up,
                Some("down") => Toward::Down,
                _ => return Err(p.bad("`hoi.picks[].toward` is `up` or `down`")),
            };
            let kind = entry
                .get("kind")
                .and_then(Value::as_str)
                .and_then(|name| Kind::ALL.into_iter().find(|k| k.as_str() == name))
                .ok_or_else(|| p.bad("`hoi.picks[].kind` is `linear`, `intermediatePoint`, `handles` or `rotation`"))?;
            let (Some(shape), Some(node)) = (num("shape"), num("node")) else { return Err(p.bad("`hoi.picks[]` names `shape` and `node`")) };
            picks.push(Pick { shape, node, toward, kind });
        }
        Ok(Some(Hoi { axis, picks }))
    }
}

/// The PostScript hints of the layer, placed for selection only (the caller hit-tests).
pub fn marks(entries: &[Value]) -> HintMarks {
    HintMarks { shown: true, hints: entries.iter().filter_map(HintMark::from_value).collect(), ..HintMarks::default() }
}

impl Menu<'_> {
    /// Whether image item `id` shows: Unlock Image on a locked image, the crop items on an unlocked one.
    pub(super) fn image_item_visible(&self, id: &str) -> bool {
        match (id, self.extras.image_locked) {
            (_, None) => false,
            ("image.unlock", Some(locked)) => locked,
            (_, Some(locked)) => !locked,
        }
    }

    /// The hint items that act on selected hints need one.
    pub(super) fn hint_ready(&self, id: &str) -> Result<(), String> {
        match id {
            "hint.ps.makeGhostHint" | "hint.ps.deleteHints" if self.selection.hints.is_empty() => Err("select a hint first".into()),
            _ => Ok(()),
        }
    }

    /// The instructions of the edited layer, by position.
    fn instructions(&self) -> Vec<TtInstruction> {
        tt_instructions(&self.scene.layer).map(|v| v.into_iter().map(|(_, t)| t).collect()).unwrap_or_default()
    }

    /// The instruction items need selected instructions of the edited layer: Reverse and Set Stem Reference Stem
    /// instructions only, Make Triple Hint three vertical Stem instructions outside any triple hint.
    pub(super) fn instruction_ready(&self, id: &str) -> Result<(), String> {
        if !INSTRUCTION_ITEMS.contains(&id) {
            return Ok(());
        }
        let Some(instructor) = &self.extras.instructor else { return Err("select an instruction first".into()) };
        let list = self.instructions();
        let marks: Vec<&TtInstruction> = instructor.selected.iter().filter_map(|&i| list.get(i)).collect();
        if marks.is_empty() {
            return Err("select an instruction first".into());
        }
        let stem = |t: &&TtInstruction| matches!(t.kind, TtKind::Stem { .. });
        match id {
            "hint.tt.reverse" if !marks.iter().all(stem) => {
                Err("Reverse swaps the points of Stem instructions; select only Stem instructions".into())
            }
            SET_STEM_REFERENCE if !marks.iter().all(stem) => {
                Err("Set Stem Reference sets the stem of Stem instructions; select only Stem instructions".into())
            }
            "hint.tt.makeTripleHint"
                if marks.len() != 3
                    || !marks.iter().all(|t| matches!(t.kind, TtKind::Stem { triple: None, .. }) && t.direction == Direction::Vertical) =>
            {
                Err("select three vertical Stem instructions that belong to no triple hint".into())
            }
            _ => Ok(()),
        }
    }

    /// The point items need selected points that the command would take: Snap Point untouched ones, Stem pairs that
    /// are not both touched, Shift Points one touched origin and untouched targets, Interpolate two touched references
    /// and an untouched target, Delta a point of a hint master's layer in the vertical direction. Touched means
    /// touched in the Instructor's direction by the layer's instructions, as the commands check it
    /// (`TouchedState`), and the reason is the commands' own where they give one.
    pub(super) fn point_ready(&self, id: &str) -> Result<(), String> {
        if !POINT_ITEMS.contains(&id) {
            return Ok(());
        }
        let (scene, selection) = (&self.scene, &self.selection);
        if scene.side != LayerSide::Foreground {
            return Err("instructions belong to the foreground; leave the background first".into());
        }
        let Some(instructor) = &self.extras.instructor else { return Err("select a point first".into()) };
        let direction = instructor.hinting_direction();
        let mut chosen = tt_instructor::selected_points(scene, selection);
        if id == "hint.tt.addStemHint" {
            chosen = tt_instructor::stem_pairs(chosen, instructor.direction);
        }
        let points: Vec<TtPoint> = chosen.iter().map(tt_point).collect();
        let mut state = TouchedState::replay(&self.instructions(), usize::MAX);
        match id {
            "hint.tt.snapPoint" => {
                if points.is_empty() {
                    return Err("select a point first".into());
                }
                points.iter().try_for_each(|&p| add(&mut state, TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, direction, p)))
            }
            "hint.tt.addStemHint" => {
                if points.len() < 2 {
                    return Err("select two points first".into());
                }
                if !points.len().is_multiple_of(2) {
                    return Err(format!(
                        "{} {points} selected: Stem pairs them, so select an even number first",
                        points.len(),
                        points = glyphcraft_model::noun(points.len(), "point is", "points are")
                    ));
                }
                for pair in points.chunks(2) {
                    let [a, b] = pair else { continue };
                    let (origin, target) = if state.is_touched(b, direction) && !state.is_touched(a, direction) { (*b, *a) } else { (*a, *b) };
                    let mut t = TtInstruction::new(TtKind::Stem { stem: StemRef::Auto, triple: None }, direction, target);
                    t.origin = Some(origin);
                    add(&mut state, t)?;
                }
                Ok(())
            }
            "hint.tt.shiftPoints" => {
                let (touched, untouched): (Vec<TtPoint>, Vec<TtPoint>) = points.iter().copied().partition(|p| state.is_touched(p, direction));
                let ([origin], false) = (touched.as_slice(), untouched.is_empty()) else {
                    return Err("select one touched point, the origin, and untouched points to shift first".into());
                };
                let origin = *origin;
                untouched.into_iter().try_for_each(|target| {
                    let mut t = TtInstruction::new(TtKind::Shift, direction, target);
                    t.origin = Some(origin);
                    add(&mut state, t)
                })
            }
            "hint.tt.interpolate" => {
                let (touched, untouched): (Vec<TtPoint>, Vec<TtPoint>) = points.iter().copied().partition(|p| state.is_touched(p, direction));
                let ([a, b], [target]) = (touched.as_slice(), untouched.as_slice()) else {
                    return Err("select two touched points, the references, and one untouched point first".into());
                };
                let mut t = TtInstruction::new(TtKind::Interpolate, direction, *target);
                t.origin = Some(*a);
                t.other = Some(*b);
                add(&mut state, t)
            }
            _ => {
                if points.is_empty() {
                    return Err("select a point first".into());
                }
                if direction != Direction::Vertical {
                    return Err("Delta instructions are vertical; switch the Instructor to the vertical direction first".into());
                }
                if !self.session.font().is_ok_and(|f| is_hint_master(f, &scene.layer.master)) {
                    return Err(
                        "Delta instructions belong to the main master, or the hint master of a discrete axis value; edit its layer first".into()
                    );
                }
                Ok(())
            }
        }
    }

    /// Set Stem Reference's choices for the selected instructions: `{value, label, checked, params}`.
    pub(super) fn stem_choices(&self) -> Vec<Value> {
        let (Some(instructor), Ok(font)) = (&self.extras.instructor, self.session.font()) else { return Vec::new() };
        let base = self.targets(SET_STEM_REFERENCE).unwrap_or(Value::Null);
        stem_choices(font, &self.scene.glyph, &self.scene.layer, &instructor.selected)
            .into_iter()
            .map(|(choice, checked)| {
                let mut params = base.as_object().cloned().unwrap_or_default();
                params.insert("stem".into(), json!(choice.param()));
                let steps = [super::step(SET_STEM_REFERENCE, Value::Object(params.clone()))];
                json!({"value": choice.param(), "label": choice.label(), "checked": checked, "params": params, "steps": steps})
            })
            .collect()
    }

    /// The parameters a `hint.ps.*` or `hint.tt.*` command takes from the canvas: the PostScript commands
    /// ([`hint_drag::menu_params`]) the selected nodes or hints, the edited glyph and layer; the TrueType commands the
    /// selected instructions, or the selected points and the Instructor's direction. `None` for other commands.
    pub(super) fn targets(&self, id: &str) -> Option<Value> {
        let (scene, selection) = (&self.scene, &self.selection);
        if id.starts_with("hint.ps.") {
            return hint_drag::menu_params(scene, selection, id);
        }
        let base = || {
            let mut m = Map::new();
            m.insert("glyph".into(), json!(scene.glyph));
            m.insert("layer".into(), json!(scene.layer_id));
            m
        };
        let direction = self.extras.instructor.as_ref().map_or(TtDirection::Vertical, |i| i.direction);
        match id {
            "hint.tt.snapPoint" | "hint.tt.addStemHint" | "hint.tt.shiftPoints" | "hint.tt.interpolate" | "hint.tt.addDelta" => {
                let mut points = tt_instructor::selected_points(scene, selection);
                if id == "hint.tt.addStemHint" {
                    points = tt_instructor::stem_pairs(points, direction);
                }
                let mut m = base();
                if !points.is_empty() {
                    m.insert("nodes".into(), Value::Array(points.iter().map(tt_instructor::HintPoint::param).collect()));
                }
                m.insert("direction".into(), json!(direction.as_str()));
                Some(Value::Object(m))
            }
            "hint.tt.deleteInstructions"
            | "hint.tt.reverse"
            | "hint.tt.setRounding"
            | "hint.tt.setSnapZone"
            | "hint.tt.setStemReference"
            | "hint.tt.setDeltas"
            | "hint.tt.makeTripleHint" => {
                let count = self.instructions().len();
                let chosen: Vec<usize> = self.extras.instructor.iter().flat_map(|i| i.selected.iter().copied()).filter(|&i| i < count).collect();
                let mut m = base();
                if !chosen.is_empty() {
                    m.insert("instructions".into(), json!(chosen));
                }
                Some(Value::Object(m))
            }
            "hint.tt.autohintGlyph" => Some(json!({"glyphs": [scene.glyph], "layer": scene.layer.master})),
            "hint.tt.removeHints" => Some(json!({"glyphs": [scene.glyph], "layer": scene.layer_id})),
            _ => None,
        }
    }

    /// The Instructor's view items, checked as their state is. `None` while the Instructor is not the active tool.
    pub(super) fn instructor_section(&self) -> Option<Value> {
        let state = self.extras.instructor.as_ref()?;
        let item = |command: &str, label: &str, checked: Option<bool>, runs: Option<&str>, params: Value| {
            let mut m = super::entry(command, label, &Ok(()), checked, params.clone());
            m.insert("visible".into(), json!(true));
            m.insert("steps".into(), json!([super::step(runs.unwrap_or(command), params.clone())]));
            if let Some(runs) = runs {
                m.insert("runs".into(), json!(runs));
            }
            Value::Object(m)
        };
        let mut items =
            vec![item("hint.tt.showPixelPreview", "Show Pixel Preview", Some(state.pixel_preview), None, json!({"on": !state.pixel_preview}))];
        for (id, label, scale) in PREVIEW_SCALES {
            items.push(item(id, label, Some(scale == state.scale), Some(SCALE_COMMAND), json!({"scale": scale})));
        }
        items.push(item("hint.tt.showPreviewAddress", "Show Preview Address…", None, None, json!({})));
        items.push(item("hint.tt.showPointIndexes", "Show Point Indexes", Some(state.point_indexes), None, json!({"on": !state.point_indexes})));
        Some(json!({"context": TT_INSTRUCTOR, "items": items}))
    }

    /// The Interpolation submenu of the picked knobs: the four types, the one the picked knobs share checked, each with
    /// the parameters of its command, one run per side of the layer the knobs are on. `None` without picks.
    pub(super) fn hoi_section(&self) -> Option<Value> {
        let hoi = self.extras.hoi.as_ref()?;
        let mut kinds = hoi.picks.iter().map(|k| k.kind);
        let first = kinds.next()?;
        let shared = kinds.all(|k| k == first).then_some(first);
        let label = |kind: Kind| match kind {
            Kind::Linear => "Linear",
            Kind::IntermediatePoint => "Intermediate Point",
            Kind::Handles => "Handles",
            Kind::Rotation => "Rotation",
        };
        let mut sides: std::collections::BTreeMap<Toward, BTreeSet<(usize, usize)>> = std::collections::BTreeMap::new();
        for k in &hoi.picks {
            sides.entry(k.toward).or_default().insert((k.shape, k.node));
        }
        let choices: Vec<Value> = Kind::ALL
            .into_iter()
            .map(|kind| {
                let runs: Vec<Value> = sides
                    .iter()
                    .map(|(toward, nodes)| {
                        let mut m = self.scene.target();
                        m.insert("points".into(), json!(nodes.iter().map(|(s, n)| [s, n]).collect::<Vec<_>>()));
                        m.insert("axis".into(), json!(hoi.axis));
                        m.insert("toward".into(), json!(toward.as_str()));
                        m.insert("type".into(), json!(kind.as_str()));
                        Value::Object(m)
                    })
                    .collect();
                let steps = super::one_transaction(runs.iter().map(|r| super::step(INTERPOLATION, r.clone())).collect(), "Interpolation");
                json!({"value": kind.as_str(), "label": label(kind), "checked": shared == Some(kind), "params": runs, "steps": steps})
            })
            .collect();
        let check = crate::find_command(INTERPOLATION).map_or(Ok(()), |spec| (spec.enabled)(self.session)).and_then(|()| self.glyphs_unlocked());
        let mut m = super::entry(INTERPOLATION, "Interpolation", &check, None, Value::Null);
        m.insert("visible".into(), json!(true));
        m.insert("choices".into(), Value::Array(choices));
        Some(json!({"context": HOI, "items": [Value::Object(m)]}))
    }
}

/// Checks `t` against `state` as the commands do, then runs it, so the next instruction sees the points it touched.
fn add(state: &mut TouchedState, t: TtInstruction) -> Result<(), String> {
    state.check(&t)?;
    state.run(&t);
    Ok(())
}

/// A selected point as the instructions name it.
fn tt_point(p: &tt_instructor::HintPoint) -> TtPoint {
    match p.other {
        None => TtPoint::Node(NodeRef::new(p.path, p.node)),
        Some([path, node]) => TtPoint::Intersection { a: NodeRef::new(p.path, p.node), b: NodeRef::new(path, node) },
    }
}
