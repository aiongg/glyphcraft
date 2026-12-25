//! The view state of the TrueType Instructor and the axis of the Higher-Order Interpolation tool: what
//! `view.getDisplayOptions` reports under `instructor` and `hoiAxis`. Like the view switches these change the session
//! alone: no document, no undo step, no modified mark, and they run while a drag is under way.
//!
//! Rows: `hint.tt.toggleDirection`, `hint.tt.increasePixelSize`, `hint.tt.decreasePixelSize`,
//! `hint.tt.showPointIndexes`, `hint.tt.selectInstructions`, `hint.tt.showPixelPreview`, `hint.tt.setPixelSize`,
//! `hint.tt.setRenderingIntent`, `hoi.selectAxis`.

use std::collections::BTreeSet;

use glyphcraft_hinting::settings::main_master;
use glyphcraft_hinting::{Direction, MAX_INSTRUCTOR_PPM, MAX_LAYER_HINTS, MIN_INSTRUCTOR_PPM, tt_instructions};
use glyphcraft_model::LayerSide;
use serde_json::{Value, json};

use super::*;
use crate::params::Params;
use crate::view_state::{SelectedInstructions, direction_name};

/// The `instance` value of `hint.tt.showPixelPreview` that previews the edited master.
const MASTER: &str = "master";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "hint.tt.toggleDirection",
            "Toggle Hinting Direction",
            [],
            Some("X"),
            "{direction?: \"vertical\" | \"horizontal\" (omitted: the other one)} the TrueType Instructor's hinting direction: vertical instructions move points in y, horizontal ones in x. New instructions take it; the other direction's instructions cannot be selected. A change clears the instruction selection → {direction, ppm, pointIndexes, pixelPreview, intent, instance, selected}",
            always,
            toggle_direction
        )
        .when("tool:trueTypeInstructor"),
        cmd!(
            "hint.tt.increasePixelSize",
            "Increase Pixel Size",
            [],
            Some("."),
            "{} raise the TrueType Instructor's preview pixel size by one, up to 400 PPM → {direction, ppm, pointIndexes, pixelPreview, intent, instance, selected}",
            always,
            |s, v| step_pixel_size(s, v, "hint.tt.increasePixelSize", true)
        )
        .when("tool:trueTypeInstructor"),
        cmd!(
            "hint.tt.decreasePixelSize",
            "Decrease Pixel Size",
            [],
            Some(","),
            "{} lower the TrueType Instructor's preview pixel size by one, down to 4 PPM → {direction, ppm, pointIndexes, pixelPreview, intent, instance, selected}",
            always,
            |s, v| step_pixel_size(s, v, "hint.tt.decreasePixelSize", false)
        )
        .when("tool:trueTypeInstructor"),
        cmd!(
            "hint.tt.showPointIndexes",
            "Show Point Indexes",
            [],
            None,
            "{on?: bool} label each on-curve node of the edited glyph with its point number in the exported TrueType outline (omitted: toggle) → {direction, ppm, pointIndexes, pixelPreview, intent, instance, selected}",
            always,
            show_point_indexes
        ),
        cmd!(
            "hint.tt.selectInstructions",
            "Select Instructions",
            [],
            None,
            "{instructions: [index], mode?: \"replace\" | \"add\" | \"remove\" | \"toggle\" (default replace), glyph?: name (default: the glyph the showing tab edits), layer?: id (default: the edited layer, or the main master's when `glyph` is given)} select TrueType instructions of a layer by their position in its instruction list. Instructions of the other direction cannot be selected; an unknown position or another direction changes nothing. An empty replacing list with no `glyph` and `layer` clears the selection → {direction, ppm, pointIndexes, pixelPreview, intent, instance, selected}",
            has_doc,
            select_instructions
        ),
        cmd!(
            "hint.tt.showPixelPreview",
            "Show Pixel Preview",
            [],
            None,
            "{on?: bool (omitted: toggle, or on when `instance` is given), instance?: name (an instance by name, `#n` for the instance at position n counted from 0, or \"master\" for the edited master)} show or hide the outlines of the previewed instance before and after its instructions ran, and choose the instance → {direction, ppm, pointIndexes, pixelPreview, intent, instance, selected}",
            always,
            show_pixel_preview
        ),
        cmd!(
            "hint.tt.setPixelSize",
            "Set Preview Pixel Size",
            [],
            None,
            "{ppm: whole number 4 to 400} the pixels per em of the TrueType Instructor's grid-fitted outline and pixel backdrop → {direction, ppm, pointIndexes, pixelPreview, intent, instance, selected}",
            always,
            set_pixel_size
        ),
        cmd!(
            "hint.tt.setRenderingIntent",
            "Set Rendering Intent",
            [],
            None,
            "{intent: \"grayscale\" | \"cleartype\" | \"directwrite\"} the rendering the TrueType Instructor's grid-fitted outline and pixel backdrop imitate, and the one TrueType previews take when given none → {direction, ppm, pointIndexes, pixelPreview, intent, instance, selected}",
            always,
            set_rendering_intent
        ),
        cmd!(
            "hoi.selectAxis",
            "HOI Axis",
            [],
            None,
            "{axis: tag} the axis along which the Higher-Order Interpolation tool finds the neighboring layers and edits their curves; the first axis until one is chosen → {axis}",
            has_doc,
            select_axis
        ),
    ]
}

/// The Instructor's state as the commands reply with it.
fn state(s: &Session) -> Value {
    s.tool_state().instructor.to_json(s.active().map(|d| d.id))
}

/// The parameter `on`, else the other state than `now`.
fn switched(p: &Params, now: bool) -> Result<bool> {
    p.bool_or("on", !now)
}

fn toggle_direction(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.toggleDirection", v)?;
    let now = s.tool_state.instructor.direction;
    let next = match p.opt_str("direction")? {
        Some("vertical") => Direction::Vertical,
        Some("horizontal") => Direction::Horizontal,
        Some(other) => return Err(p.bad(format!("`direction` must be \"vertical\" or \"horizontal\", got \"{other}\""))),
        None if now == Direction::Vertical => Direction::Horizontal,
        None => Direction::Vertical,
    };
    if next != now {
        s.tool_state.instructor.selected = None;
    }
    s.tool_state.instructor.direction = next;
    Ok(state(s))
}

fn step_pixel_size(s: &mut Session, v: &Value, id: &'static str, up: bool) -> Result<Value> {
    Params::new(id, v)?;
    let ppm = s.tool_state.instructor.ppm;
    let next = if up { ppm.saturating_add(1) } else { ppm.saturating_sub(1) };
    s.tool_state.instructor.ppm = next.clamp(MIN_INSTRUCTOR_PPM, MAX_INSTRUCTOR_PPM);
    Ok(state(s))
}

fn set_pixel_size(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.setPixelSize", v)?;
    let ppm = p.get("ppm").and_then(Value::as_f64).ok_or_else(|| p.bad("`ppm` is required"))?;
    if ppm.fract() != 0.0 || ppm < f64::from(MIN_INSTRUCTOR_PPM) || ppm > f64::from(MAX_INSTRUCTOR_PPM) {
        return Err(p.bad(format!("`ppm`: {ppm} is not a whole pixel size from {MIN_INSTRUCTOR_PPM} to {MAX_INSTRUCTOR_PPM}")));
    }
    s.tool_state.instructor.ppm = ppm as u16;
    Ok(state(s))
}

fn show_point_indexes(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.showPointIndexes", v)?;
    s.tool_state.instructor.point_indexes = switched(&p, s.tool_state.instructor.point_indexes)?;
    Ok(state(s))
}

fn set_rendering_intent(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.setRenderingIntent", v)?;
    s.tool_state.instructor.intent = match p.str("intent")? {
        "grayscale" => "grayscale",
        "cleartype" => "cleartype",
        "directwrite" => "directwrite",
        other => return Err(p.bad(format!("unknown intent `{other}`; the intents are grayscale, cleartype and directwrite"))),
    };
    Ok(state(s))
}

fn show_pixel_preview(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.showPixelPreview", v)?;
    let given = p.opt_str("instance")?;
    let on = match given {
        Some(_) => p.bool_or("on", true)?,
        None => switched(&p, s.tool_state.instructor.pixel_preview)?,
    };
    match given {
        None => {}
        Some(MASTER) => s.tool_state.instructor.instance = None,
        Some(name) => {
            let doc = s.active().ok_or_else(|| p.bad("no document open: there is no instance to preview"))?;
            let known = match name.strip_prefix('#') {
                Some(n) => n.parse::<usize>().is_ok_and(|n| n < doc.font.instances.len()),
                None => doc.font.instances.iter().any(|i| i.name == name),
            };
            if !known {
                return Err(p.bad(format!("the font has no instance `{name}`")));
            }
            let id = doc.id;
            s.tool_state.instructor.instance = Some((id, name.to_string()));
        }
    }
    s.tool_state.instructor.pixel_preview = on;
    Ok(state(s))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Replace,
    Add,
    Remove,
    Toggle,
}

fn select_instructions(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.selectInstructions", v)?;
    let given = p.array("instructions")?;
    if given.len() > MAX_LAYER_HINTS {
        return Err(p.bad(format!("`instructions` names more than {MAX_LAYER_HINTS} instructions")));
    }
    let wanted: Vec<usize> = given
        .iter()
        .map(|v| v.as_u64().and_then(|n| usize::try_from(n).ok()))
        .collect::<Option<_>>()
        .ok_or_else(|| p.bad("`instructions` must hold whole numbers"))?;
    let mode = match p.opt_str("mode")? {
        None | Some("replace") => Mode::Replace,
        Some("add") => Mode::Add,
        Some("remove") => Mode::Remove,
        Some("toggle") => Mode::Toggle,
        Some(other) => return Err(p.bad(format!("unknown mode `{other}`; the modes are replace, add, remove and toggle"))),
    };
    let layer_given = p.opt_str("layer")?.map(str::to_string);
    // Clearing the selection needs no layer.
    if wanted.is_empty() && mode == Mode::Replace && layer_given.is_none() && p.get("glyph").is_none() {
        s.tool_state.instructor.selected = None;
        return Ok(state(s));
    }
    let (glyph, layer) = match p.opt_str("glyph")? {
        Some(glyph) => (glyph.to_string(), layer_given),
        None => {
            let edited = s.showing_tab().and_then(|tab| s.edited_in(tab)).ok_or_else(|| p.bad("no glyph is being edited: give `glyph`"))?;
            if layer_given.is_none() && edited.side == LayerSide::Background {
                return Err(p.bad("instructions belong to the foreground; the background is being edited"));
            }
            (edited.glyph, layer_given.or(edited.layer).or(Some(edited.master)))
        }
    };
    // An earlier step of a batch may have changed the list.
    s.follow_instructions();
    let doc = s.active().ok_or_else(|| p.bad("no document open"))?;
    let font = doc.font.clone();
    let layer = layer.unwrap_or_else(|| main_master(&font));
    let found = font.glyph(&glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
    let found = found.layers.iter().find(|l| l.id == layer).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{layer}`")))?;
    let list = tt_instructions(found).map_err(|e| p.bad(e.to_string()))?;
    let direction = s.tool_state.instructor.direction;
    for &i in &wanted {
        let Some((_, t)) = list.get(i) else {
            return Err(p.bad(format!("the layer has no instruction {i} (it has {})", list.len())));
        };
        if t.direction != direction {
            return Err(p.bad(format!("instruction {i} is {}: switch the direction to select it", direction_name(t.direction))));
        }
    }
    let mut current: BTreeSet<usize> = s
        .tool_state
        .instructor
        .selected
        .as_ref()
        .filter(|sel| sel.doc == doc.id && sel.glyph == glyph && sel.layer == layer)
        .map(|sel| sel.instructions.clone())
        .unwrap_or_default();
    current.retain(|&i| i < list.len());
    match mode {
        Mode::Replace => current = wanted.into_iter().collect(),
        Mode::Add => current.extend(wanted),
        Mode::Remove => current.retain(|i| !wanted.contains(i)),
        Mode::Toggle => {
            for i in wanted {
                if !current.remove(&i) {
                    current.insert(i);
                }
            }
        }
    }
    let selected = SelectedInstructions::of(doc, glyph, layer, current);
    s.tool_state.instructor.selected = Some(selected);
    Ok(state(s))
}

fn select_axis(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hoi.selectAxis", v)?;
    let tag = p.str("axis")?;
    if !s.font()?.axes.iter().any(|a| a.tag == tag) {
        let tag: String = tag.chars().take(16).collect();
        return Err(p.bad(format!("the font has no axis `{tag}`")));
    }
    s.tool_state.hoi_axis = Some(tag.to_string());
    Ok(json!({ "axis": tag }))
}
