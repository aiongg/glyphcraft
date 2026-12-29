//! The settings of the Info box and the Transformations section, held in the session so that every host sees the same
//! ones. They change view state alone: no document, no undo step, and they run while a drag is under way. The
//! transform and selection commands take their values as parameters and do not read them; the Rotate and Scale tools go
//! about the origin.
//!
//! Rows: `infoBox.setReferencePoint`, `infoBox.setSizeLock`, `transform.setOrigin`, `transform.setScaleLock`,
//! `transform.setSettings`, `transform.getSettings`. The Fit Curve range is `fitCurve.setRange`.

use glyphcraft_model::MAX_COORDINATE;
use serde_json::Value;

use super::transform::{BoxPoint, MetricPoint};
use super::*;
use crate::params::Params;
use crate::view_state::OriginMode;

/// Largest scale percentage and rotation angle the Transformations fields hold.
const MAX_SCALE: f64 = 1_000_000.0;
const MAX_ANGLE: f64 = 3_600.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "infoBox.setReferencePoint",
            "Set Info Box Reference Point",
            [],
            None,
            "{point: \"topLeft\" | \"top\" | \"topRight\" | \"left\" | \"center\" | \"right\" | \"bottomLeft\" | \"bottom\" | \"bottomRight\"} the point of the selection's box that the Info box X and Y report and edit → {referencePoint, sizeLocked, imageSizeLocked}",
            always,
            set_reference_point
        ),
        cmd!(
            "infoBox.setSizeLock",
            "Lock Info Box Proportions",
            [],
            None,
            "{locked?: bool (omitted: toggle), image?: bool (default false)} locked: editing the Info box width or height scales both; image: the lock of a placed image's width and height, which starts closed → {referencePoint, sizeLocked, imageSizeLocked}",
            always,
            set_size_lock
        ),
        cmd!(
            "transform.setOrigin",
            "Set Transformation Origin",
            [],
            None,
            "{mode?: \"box\" | \"reference\" | \"metrics\" | \"layer\", boxPoint?: \"topLeft\" | \"top\" | \"topRight\" | \"left\" | \"center\" | \"right\" | \"bottomLeft\" | \"bottom\" | \"bottomRight\", metric?: \"ascender\" | \"capHeight\" | \"halfCapHeight\" | \"xHeight\" | \"halfXHeight\" | \"baseline\" | \"descender\", point?: [x, y] | null} choose the fixed point of the Transformations section. `point` places the reference point and makes the mode \"reference\" unless `mode` says another (a click with the Rotate or Scale tool sends it); without `point` and `mode` the mode stays. The Rotate and Scale tools turn and scale about the origin chosen here. `point: null` takes the reference point away, and mode \"reference\" becomes \"box\" → {origin: {mode, boxPoint, metric, point}, scale: {x, y, locked}, rotateAngle, slantAngle}",
            always,
            set_origin
        ),
        cmd!(
            "transform.setScaleLock",
            "Lock Scale Proportions",
            [],
            None,
            "{locked?: bool} lock the vertical scale field to the horizontal one (omitted: toggle) → {origin: {mode, boxPoint, metric, point}, scale: {x, y, locked}, rotateAngle, slantAngle}",
            always,
            set_scale_lock
        ),
        cmd!(
            "transform.setSettings",
            "Set Transformation Values",
            [],
            None,
            "{scaleX?: percent (non-zero, within ±1000000), scaleY?: percent, rotate?: degrees (within ±3600), slant?: degrees (between -90 and 90)} the values of the Transformations fields → {origin: {mode, boxPoint, metric, point}, scale: {x, y, locked}, rotateAngle, slantAngle}",
            always,
            set_settings
        ),
        cmd!(
            query "transform.getSettings",
            "Get Transformation Settings",
            [],
            None,
            "{} the Transformations section's settings → {origin: {mode, boxPoint, metric, point}, scale: {x, y, locked}, rotateAngle, slantAngle}",
            always,
            get_settings
        ),
    ]
}

fn get_settings(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("transform.getSettings", v)?;
    Ok(s.tool_state().palette.transform.to_json())
}

fn set_reference_point(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("infoBox.setReferencePoint", v)?;
    let name = p.str("point")?;
    if BoxPoint::parse(name).is_none() {
        return Err(p.bad("`point` must be a point of the box, such as \"bottomLeft\" or \"center\""));
    }
    s.tool_state.palette.reference_point = name.to_string();
    Ok(s.tool_state.palette.info_box_json())
}

fn set_size_lock(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("infoBox.setSizeLock", v)?;
    let image = p.bool_or("image", false)?;
    let palette = &mut s.tool_state.palette;
    let lock = if image { &mut palette.image_size_locked } else { &mut palette.size_locked };
    *lock = p.bool_or("locked", !*lock)?;
    Ok(s.tool_state.palette.info_box_json())
}

fn set_scale_lock(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("transform.setScaleLock", v)?;
    s.tool_state.palette.transform.scale_locked = p.bool_or("locked", !s.tool_state.palette.transform.scale_locked)?;
    Ok(s.tool_state.palette.transform.to_json())
}

fn set_origin(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("transform.setOrigin", v)?;
    let mut next = s.tool_state.palette.transform.clone();
    // `Params::get` reads null as absent, and here null takes the point away.
    let cleared = v.get("point").is_some_and(Value::is_null);
    let placed = match p.get("point").filter(|v| !v.is_null()) {
        None => None,
        Some(given) => {
            let list = given.as_array().filter(|l| l.len() == 2).ok_or_else(|| p.bad("`point` must be [x, y]"))?;
            let at = |i: usize| list.get(i).and_then(Value::as_f64).filter(|n| n.is_finite() && n.abs() <= MAX_COORDINATE);
            match (at(0), at(1)) {
                (Some(x), Some(y)) => Some([x, y]),
                _ => return Err(p.bad(format!("`point` must be two numbers within ±{MAX_COORDINATE}"))),
            }
        }
    };
    if placed.is_some() {
        next.point = placed;
        next.mode = OriginMode::Reference;
    }
    if cleared {
        next.point = None;
        if next.mode == OriginMode::Reference {
            next.mode = OriginMode::Box;
        }
    }
    let box_point = p.opt_str("boxPoint")?;
    if let Some(name) = box_point {
        if BoxPoint::parse(name).is_none() {
            return Err(p.bad("`boxPoint` must be a point of the box, such as \"bottomLeft\" or \"center\""));
        }
        next.box_point = name.to_string();
    }
    let metric = p.opt_str("metric")?;
    if let Some(name) = metric {
        if MetricPoint::parse(name).is_none() {
            return Err(p.bad("`metric` must be ascender, capHeight, halfCapHeight, xHeight, halfXHeight, baseline or descender"));
        }
        next.metric = name.to_string();
    }
    match p.opt_str("mode")? {
        None if placed.is_none() && !cleared && box_point.is_none() && metric.is_none() => {
            return Err(p.bad("give `mode`, `point`, `boxPoint` or `metric`"));
        }
        None => {}
        Some("box") => next.mode = OriginMode::Box,
        Some("reference") => {
            if next.point.is_none() {
                return Err(p.bad("mode \"reference\" needs `point: [x, y]`: no reference point is placed yet"));
            }
            next.mode = OriginMode::Reference;
        }
        Some("metrics") => next.mode = OriginMode::Metrics,
        Some("layer") => next.mode = OriginMode::Layer,
        Some(_) => return Err(p.bad("`mode` must be box, reference, metrics or layer")),
    }
    s.tool_state.palette.transform = next;
    Ok(s.tool_state.palette.transform.to_json())
}

fn set_settings(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("transform.setSettings", v)?;
    let (sx, sy, rotate, slant) = (p.opt_f64("scaleX")?, p.opt_f64("scaleY")?, p.opt_f64("rotate")?, p.opt_f64("slant")?);
    if [sx, sy, rotate, slant].iter().all(Option::is_none) {
        return Err(p.bad("give `scaleX`, `scaleY`, `rotate` or `slant`"));
    }
    if [sx, sy, rotate, slant].iter().flatten().any(|n| !n.is_finite()) {
        return Err(p.bad("the values must be numbers"));
    }
    if [sx, sy].iter().flatten().any(|n| *n == 0.0 || n.abs() > MAX_SCALE) {
        return Err(p.bad(format!("a scale must be non-zero and within ±{MAX_SCALE} percent")));
    }
    if rotate.is_some_and(|r| r.abs() > MAX_ANGLE) {
        return Err(p.bad(format!("`rotate` must be within ±{MAX_ANGLE} degrees")));
    }
    if slant.is_some_and(|n| n.abs() >= 90.0) {
        return Err(p.bad("`slant` must lie between -90 and 90 degrees"));
    }
    let t = &mut s.tool_state.palette.transform;
    let [x, y] = t.scale;
    t.scale = [sx.unwrap_or(x), sy.unwrap_or(y)];
    t.rotate_angle = rotate.unwrap_or(t.rotate_angle);
    t.slant_angle = slant.unwrap_or(t.slant_angle);
    Ok(t.to_json())
}
