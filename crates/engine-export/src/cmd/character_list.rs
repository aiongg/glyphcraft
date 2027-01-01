//! The character list of a CID-keyed font and its hint values by script (14.2.10, 22.1.3): `font.characterList`,
//! `font.characterList.set` and `font.scriptHintValues.set`.
//!
//! The list is the parameter `ROS`, on the font or on a style; a list read from a CMap file is kept in the font, so the font
//! doesn't depend on that file.

use std::path::Path;
use std::sync::Arc;

use glyphcraft_cid_lists::{List, REGISTRY, built_in};
use glyphcraft_compile::cid::{MAX_CMAP_BYTES, ROS_PARAM, groups, lists};
use glyphcraft_model::cid::{Ros, stated_ros};
use glyphcraft_model::hint_groups::{self, GroupValues, ScriptGroup};
use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{AlignmentZone, Font, Param, Params as FontParams};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

/// Glyphs of a group that are measured for the window.
const MEASURED: usize = 2_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.characterList",
            "Character List",
            [],
            None,
            "{instance?: index (default: the font), missing?: bool, groups?: bool, master?: id (default: the first)} the character list an OpenType font with PostScript outlines is numbered by (the parameter ROS, else what the font was opened with) → {list: \"Japan1\", \"Identity\" or null, ros: \"Registry-Ordering-Supplement\" or null, supplement, newest: the last supplement the list has or null, own: whether it came from a CMap file, problem: string or null, have: how many exported glyphs are on the list, of: how many there are; both null for Identity, lists: [{list, ros, newest}] the built-in ones, byScript: whether each script has hint values of its own}. missing: also missing: [names] of the exported glyphs not on the list. groups: also groups: [{group: \"Han\"|\"Kana\"|\"Hangul\"|\"Latin\"|\"Other\", glyphs: count, first: name of its first glyph, edited: bool, zones: [[position, size]], horizontalStems: [width], verticalStems: [width]}] for the master; what was not edited is measured: Han, Kana and Hangul have stems only, and Latin has the zones of the master where there are any",
            has_doc,
            read
        ),
        cmd!(
            "font.characterList.set",
            "Character List",
            [],
            None,
            "{list?: \"Registry-Ordering-Supplement\", \"None\" or null, file?: path of a Unicode CMap file, instances?: [index]} sets the character list of the font, or of these styles; null takes the style's or the font's own away, None exports with glyph names. file: the list is read from the file and kept in the font → {ros}",
            has_doc,
            set
        )
        .files(const { &[FileParam::read("file")] }),
        cmd!(
            "font.scriptHintValues.set",
            "Hint Values",
            [],
            None,
            "{byScript?: bool, master?: id (default: the first), group?: \"Han\"|\"Kana\"|\"Hangul\"|\"Latin\"|\"Other\", zones?: [[position, size]], horizontalStems?: [width], verticalStems?: [width], measured?: bool} byScript: each script has zones and stems of its own in a CID-keyed font, or all have the font's. group: gives it these values in the master, what is not named stays as it is; a zone below its position has a negative size, and the usual stem stands first. measured: the group's values are measured on its glyphs again, in every master → {}",
            has_doc,
            set_values
        ),
    ]
}

/// The name the window and the menus have for a collection: without the registry.
fn short(ros: &Ros) -> &str {
    &ros.ordering
}

fn stated(params: &FontParams) -> Option<&str> {
    params.get(ROS_PARAM).and_then(Plist::as_str)
}

fn read(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.characterList", raw)?;
    let data = s.glyph_data_of(s.doc()?)?;
    let font = s.font()?;
    let style = match p.opt_int("instance", 0, i64::from(u32::MAX))? {
        Some(at) => Some(usize::try_from(at).ok().and_then(|at| font.instances.get(at)).ok_or_else(|| p.bad("there is no such style"))?),
        None => None,
    };
    let text = style.and_then(|style| stated(&style.params)).or_else(|| stated(&font.info.params));
    let mut problem = None;
    let ros = match text {
        Some(lists::NONE) => None,
        Some(text) => {
            let ros = Ros::parse(text);
            if ros.is_none() {
                problem = Some(format!("“{text}” is no character list"));
            }
            ros
        }
        None => stated_ros(font),
    };
    let exported = || font.glyphs.iter().filter(|glyph| glyph.export).map(|glyph| (glyph.name.as_str(), glyph.unicodes.as_slice()));
    let list = ros.as_ref().and_then(|ros| lists::of(font, ros));
    if let Some(ros) = ros.as_ref().filter(|ros| list.is_none() && !ros.is_identity() && lists::damaged(font, ros)) {
        problem = Some(format!("The character list {} in this font is damaged. Choose the CMap file again.", short(ros)));
    }
    let mut out = json!({
        "list": ros.as_ref().map(short),
        "ros": ros.as_ref().map(Ros::text),
        "supplement": ros.as_ref().map(|ros| ros.supplement),
        "newest": list.as_ref().filter(|list| !list.last.is_empty()).map(|list| list.newest()),
        "own": ros.as_ref().is_some_and(|ros| lists::has_own(font, ros)),
        "problem": problem,
        "have": null,
        "of": null,
        "lists": built_in().iter().map(|list| json!({
            "list": list.ordering,
            "ros": format!("{REGISTRY}-{}-{}", list.ordering, list.newest()),
            "newest": list.newest(),
        })).collect::<Vec<_>>(),
        "byScript": hint_groups::by_script(font),
    });
    let mut put = |key: &str, value: Value| {
        if let Some(out) = out.as_object_mut() {
            out.insert(key.to_owned(), value);
        }
    };
    if let (Some(list), Some(ros)) = (&list, &ros) {
        let numbers = lists::numbers(list, ros.supplement, exported());
        // `.notdef` is the first of every list.
        let missing: Vec<&str> =
            exported().map(|(name, _)| name).filter(|name| *name != glyphcraft_compile::order::NOTDEF && !numbers.contains_key(name)).collect();
        let of = exported().count();
        put("have", json!(of.saturating_sub(missing.len())));
        put("of", json!(of));
        if p.bool_or("missing", false)? {
            put("missing", json!(missing));
        }
    }
    if p.bool_or("groups", false)? {
        let master = master(&p, font)?;
        put("groups", json!(group_rows(font, &master, &data)));
    }
    Ok(out)
}

fn master(p: &Params, font: &Font) -> Result<String> {
    match p.opt_str("master")? {
        Some(id) => font.master(id).map(|master| master.id.clone()).map_err(|e| p.bad(e.to_string())),
        None => font.masters.first().map(|master| master.id.clone()).ok_or_else(|| p.bad("the font has no master")),
    }
}

/// The groups of the exported glyphs with their values in `master`.
fn group_rows(font: &Font, master: &str, data: &glyphcraft_model::glyphdata::GlyphData) -> Vec<Value> {
    let glyphs: Vec<(&str, &[u32])> =
        font.glyphs.iter().filter(|glyph| glyph.export).map(|glyph| (glyph.name.as_str(), glyph.unicodes.as_slice())).collect();
    let (there, index) = groups::of(glyphs.iter().copied(), Some(data));
    let values = font.master(master).ok();
    let own_zones = values.map(|master| font.alignment_zones(master)).unwrap_or_default();
    let row = |(at, group): (usize, &ScriptGroup)| {
        let names: Vec<&str> = glyphs
            .iter()
            .zip(&index)
            .filter(|((name, _), of)| **of == at && *name != glyphcraft_compile::order::NOTDEF)
            .map(|((name, _), _)| *name)
            .collect();
        let edited = values.and_then(|master| hint_groups::edited(master, *group));
        let own = edited.is_some();
        let found = edited.unwrap_or_else(|| {
            let some = names.iter().step_by(names.len().div_ceil(MEASURED).max(1));
            let outlines: Vec<(&str, _)> = some.filter_map(|name| font.outline(name, master).ok().map(|path| (*name, path))).collect();
            groups::measure(*group, &outlines.iter().map(|(name, path)| (*name, path)).collect::<Vec<_>>(), &own_zones, f64::from(font.units_per_em))
        });
        json!({
            "group": group.name(),
            "glyphs": names.len(),
            "first": names.first(),
            "edited": own,
            "zones": found.zones.iter().map(|zone| [zone.pos, zone.size]).collect::<Vec<_>>(),
            "horizontalStems": found.stems_h,
            "verticalStems": found.stems_v,
        })
    };
    there.iter().enumerate().map(row).filter(|row| row.get("glyphs") != Some(&json!(0))).collect()
}

fn set(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.characterList.set", raw)?;
    let (mut ros, mut own): (Option<Ros>, Option<List>) = (None, None);
    let mut text = p.opt_str("list")?.map(str::to_owned);
    if let Some(path) = p.opt_str("file")? {
        let input = super::file_io::read_input_up_to(Path::new(path), MAX_CMAP_BYTES)?;
        if input.bytes.len() > MAX_CMAP_BYTES {
            return Err(p.bad("The file is too large for a CMap file."));
        }
        let (of, list) = lists::from_cmap(&input.bytes).map_err(|why| p.bad(format!("The CMap file can't be used: {why}.")))?;
        text = Some(of.text());
        (ros, own) = (Some(of), Some(list));
    } else if let Some(text) = text.as_deref().filter(|text| *text != lists::NONE) {
        ros = Some(Ros::parse(text).ok_or_else(|| p.bad(format!("`{text}` is not Registry-Ordering-Supplement")))?);
    }
    let count = s.font()?.instances.len();
    let mut styles = Vec::new();
    for at in p.opt_array("instances")?.into_iter().flatten() {
        let at = at.as_u64().and_then(|at| usize::try_from(at).ok()).filter(|at| *at < count);
        styles.push(at.ok_or_else(|| p.bad("there is no such style"))?);
    }
    let change = |params: &mut FontParams| match &text {
        Some(text) => {
            let value = Plist::String(Str::new(text.as_str()));
            match params.0.iter_mut().find(|param| param.name == ROS_PARAM) {
                Some(param) => param.set_value(value),
                None => params.0.push(Param::new(ROS_PARAM, value)),
            }
        }
        None => {
            params.remove(ROS_PARAM);
        }
    };
    s.edit("Character List", |font| {
        if let Some(ros) = &ros
            && (own.is_some() || lists::built_in_has(ros))
        {
            lists::keep(&mut Arc::make_mut(&mut font.info).user_data, ros, own.as_ref());
        }
        if styles.is_empty() {
            change(&mut Arc::make_mut(&mut font.info).params);
        } else {
            let all = Arc::make_mut(&mut font.instances);
            for at in &styles {
                if let Some(style) = all.get_mut(*at) {
                    change(&mut style.params);
                }
            }
        }
        Ok(())
    })?;
    Ok(json!({ "ros": text }))
}

/// Most units a zone's or a stem's number may be away from 0.
const MAX_UNITS: f64 = 32_767.0;

fn number(p: &Params, value: &Value) -> Result<f64> {
    value.as_f64().filter(|v| v.abs() <= MAX_UNITS).ok_or_else(|| p.bad("a position, a size or a width must be a number up to 32,767"))
}

fn set_values(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.scriptHintValues.set", raw)?;
    let data = s.glyph_data_of(s.doc()?)?;
    let font = s.font()?;
    let by_script = p.get("byScript").filter(|v| !v.is_null()).map(|_| p.bool_or("byScript", false)).transpose()?;
    let group = match p.opt_str("group")? {
        Some(name) => Some(ScriptGroup::named(name).ok_or_else(|| p.bad(format!("there is no group `{name}`")))?),
        None => None,
    };
    let measured = p.bool_or("measured", false)?;
    let master = master(&p, font)?;
    let mut given = None;
    if let Some(group) = group.filter(|_| !measured) {
        let widths = |key: &str| -> Result<Option<Vec<f64>>> {
            let Some(list) = p.opt_array(key)? else { return Ok(None) };
            if list.len() > hint_groups::MAX_VALUES {
                return Err(p.bad(format!("`{key}` has more than {} entries", hint_groups::MAX_VALUES)));
            }
            list.iter().map(|value| number(&p, value).map(f64::abs)).collect::<Result<Vec<f64>>>().map(Some)
        };
        let (h, v) = (widths("horizontalStems")?, widths("verticalStems")?);
        let zones = match p.opt_array("zones")? {
            Some(list) if list.len() > hint_groups::MAX_VALUES => {
                return Err(p.bad(format!("`zones` has more than {} entries", hint_groups::MAX_VALUES)));
            }
            Some(list) => Some(
                list.iter()
                    .map(|zone| match zone.as_array().map(Vec::as_slice) {
                        Some([pos, size]) => Ok(AlignmentZone { pos: number(&p, pos)?, size: number(&p, size)? }),
                        _ => Err(p.bad("a zone is [position, size]")),
                    })
                    .collect::<Result<Vec<_>>>()?,
            ),
            None => None,
        };
        // What was measured until now stays what it is when one number is edited.
        let now = group_rows(font, &master, &data).into_iter().find(|row| row.get("group") == Some(&json!(group.name()))).unwrap_or_default();
        let old = |key: &str| now.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        let old_widths = |key: &str| old(key).iter().filter_map(Value::as_f64).collect::<Vec<f64>>();
        let old_zone = |zone: &Value| Some(AlignmentZone { pos: zone.get(0)?.as_f64()?, size: zone.get(1)?.as_f64()? });
        let values = GroupValues {
            zones: zones.unwrap_or_else(|| old("zones").iter().filter_map(old_zone).collect()),
            stems_h: h.unwrap_or_else(|| old_widths("horizontalStems")),
            stems_v: v.unwrap_or_else(|| old_widths("verticalStems")),
        };
        given = Some((group, values));
    }
    s.edit("Hint Values", |font| {
        if let Some(on) = by_script {
            hint_groups::set_by_script(&mut Arc::make_mut(&mut font.info).user_data, on);
        }
        let masters = Arc::make_mut(&mut font.masters);
        if let Some((group, values)) = &given {
            for one in masters.iter_mut().filter(|one| one.id == master) {
                hint_groups::set_edited(&mut one.user_data, *group, Some(values));
            }
        } else if let Some(group) = group {
            masters.iter_mut().for_each(|one| hint_groups::set_edited(&mut one.user_data, group, None));
        }
        Ok(())
    })?;
    Ok(json!({}))
}
