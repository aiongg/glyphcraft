//! `public.fontInfo` of a designspace and of its instances, laid over a static instance
//! (rows `compile.instancePublicFontInfo`).
//!
//! The dictionary's keys are `fontinfo.plist` keys. Ported from ufo2ft's `instantiator`
//! (`merge_public_font_info`, `_generate_instance_info`; 3.x, MIT License, see `NOTICE`): the
//! designspace's own dictionary goes over the interpolated values and under the instance's names;
//! the instance's goes over everything, the OS/2 classes its location gives included.

use glyphcraft_model::master_lists::{Laying, NAME_ENTRY, name_id};
use glyphcraft_model::plist::{Dict, Value};
use glyphcraft_model::{DEFAULT_LANGUAGE, Font, Instance, Localized, Param, Property, PropertyValue, is_ufo_family, metric};

use crate::fontinfo::{self, Info};

/// The lib key, in the designspace's `<lib>` and an instance's.
pub const KEY: &str = "public.fontInfo";

/// Keys of the designspace's dictionary that an instance's own name stands over.
const INSTANCE_NAMED: [&str; 3] = ["styleName", "styleMapFamilyName", "styleMapStyleName"];
const FAMILY_PROPERTY: &str = "familyNames";
/// The units per em the `head` table allows.
const UNITS_PER_EM: std::ops::RangeInclusive<f64> = 16.0..=16384.0;
/// The most keys one dictionary's warnings name.
const MAX_WARNINGS: usize = 20;

fn dict(value: Option<&Value>) -> Option<&Dict> {
    value.and_then(Value::as_dict).filter(|d| !d.is_empty())
}

/// Whether static instance `instance` of `font` has `public.fontInfo` to apply.
pub fn stated(font: &Font, instance: usize) -> bool {
    is_ufo_family(font.source.format)
        && font.instances.get(instance).is_some_and(|i| dict(i.user_data.get(KEY)).is_some() || dict(font.info.user_data.get(KEY)).is_some())
}

/// Lays the `public.fontInfo` of `source` and of its static instance `instance` over `made`, the
/// one-master font interpolated at that instance. With `on_instance`, the index of the instance
/// in `made`, the instance's own values are put on it too, where a compile reads them after the
/// location's classes. Unknown keys and unusable values are named in `warnings` and left out.
pub fn apply(source: &Font, instance: usize, made: &mut Font, on_instance: Option<usize>, warnings: &mut Vec<String>) {
    if !stated(source, instance) {
        return;
    }
    let Some(inst) = source.instances.get(instance) else { return };
    // Names and records go in beside those the master has.
    let info = std::sync::Arc::clone(&made.info);
    let laying = std::sync::Arc::make_mut(&mut made.masters).first_mut().map(|m| Laying::begin(&info, &mut m.properties, &m.params));
    if let Some(root) = dict(source.info.user_data.get(KEY)) {
        let mut root = root.clone();
        root.entries.retain(|(k, _)| !overridden_by_instance(k.as_str(), inst));
        lay(&root, made, None, laying, "the designspace's", warnings);
    }
    if let Some(own) = dict(inst.user_data.get(KEY)) {
        lay(own, made, on_instance, laying, "the instance's", warnings);
    }
    if let Some(laying) = laying
        && let Some(master) = std::sync::Arc::make_mut(&mut made.masters).first_mut()
    {
        laying.end(&info, &mut master.properties, &mut master.params);
    }
}

fn overridden_by_instance(key: &str, inst: &Instance) -> bool {
    let has = |names: &[&str]| names.iter().any(|n| inst.properties.value(n).is_some() || inst.params.get(n).is_some());
    INSTANCE_NAMED.contains(&key)
        || (key == "familyName" && has(&[FAMILY_PROPERTY, "familyName"]))
        || (key == "postscriptFontName" && has(&["postscriptFontName"]))
}

fn lay(dict: &Dict, made: &mut Font, on_instance: Option<usize>, laying: Option<Laying>, whose: &str, warnings: &mut Vec<String>) {
    let upm = f64::from(made.units_per_em);
    let (info, mut left_out) = fontinfo::overrides(dict, upm);
    fields(dict, made, on_instance, laying, &info, &mut left_out);
    let more = left_out.len().saturating_sub(MAX_WARNINGS);
    warnings.extend(left_out.into_iter().take(MAX_WARNINGS).map(|w| format!("{whose} {KEY}: {w}; it was left out")));
    if more > 0 {
        warnings.push(format!("{whose} {KEY}: {more} more {entries} left out", entries = glyphcraft_model::noun(more, "entry was", "entries were")));
    }
}

/// The keys the model holds in fields of its own, then the properties and parameters of `info`.
fn fields(dict: &Dict, made: &mut Font, on_instance: Option<usize>, laying: Option<Laying>, info: &Info, left_out: &mut Vec<String>) {
    let wrong = |key: &str| format!("`{key}` has a value of the wrong type");
    let number = |key: &str| dict.get(key).and_then(Value::as_num).map(|n| n.as_f64()).filter(|n| n.is_finite());
    let text = |key: &str| dict.get(key).and_then(Value::as_str);
    let mut properties = info.properties.0.clone();
    for key in ["familyName", "styleName", "note"] {
        if dict.get(key).is_none() {
            continue;
        }
        let Some(value) = text(key) else {
            left_out.push(wrong(key));
            continue;
        };
        match key {
            "familyName" => {
                made.family_name = value.to_string();
                properties.push(Property { key: FAMILY_PROPERTY.into(), value: PropertyValue::Single(value.into()), extra: Default::default() });
            }
            "styleName" => {
                if let Some(m) = std::sync::Arc::make_mut(&mut made.masters).first_mut() {
                    m.name = value.to_string();
                }
                if let Some(i) = on_instance
                    && let Some(inst) = std::sync::Arc::make_mut(&mut made.instances).get_mut(i)
                {
                    inst.name = value.to_string();
                }
            }
            _ => made.note = value.to_string(),
        }
    }
    for key in ["versionMajor", "versionMinor", "unitsPerEm"] {
        if dict.get(key).is_none() {
            continue;
        }
        let whole = number(key).filter(|n| n.fract() == 0.0 && (0.0..=f64::from(u16::MAX)).contains(n));
        // In range and whole, so the conversion is exact.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        match whole.filter(|n| key != "unitsPerEm" || UNITS_PER_EM.contains(n)).map(|n| n as u16) {
            Some(v) if key == "versionMajor" => made.version_major = v,
            Some(v) if key == "versionMinor" => made.version_minor = v,
            Some(v) => made.units_per_em = v,
            None => left_out.push(wrong(key)),
        }
    }
    let metrics = [
        ("ascender", metric::ASCENDER),
        ("capHeight", metric::CAP_HEIGHT),
        ("xHeight", metric::X_HEIGHT),
        ("descender", metric::DESCENDER),
        ("italicAngle", metric::ITALIC_ANGLE),
    ];
    for (key, kind) in metrics {
        if dict.get(key).is_none() {
            continue;
        }
        let Some(mut v) = number(key) else {
            left_out.push(wrong(key));
            continue;
        };
        // A UFO measures the italic angle counter-clockwise; the model clockwise.
        if kind == metric::ITALIC_ANGLE && v != 0.0 {
            v = -v;
        }
        let at = made.metrics.iter().find(|d| d.is_plain(kind)).map(|d| d.id);
        let last = made.metrics.last().map(|d| d.id);
        let master = std::sync::Arc::make_mut(&mut made.masters).first_mut();
        let slot = at.zip(master).and_then(|(id, m)| {
            // Those of the font's other metrics are stated as well.
            last.and_then(|last| m.metric_values.entry(&made.metrics, last))?;
            m.metric_values.entry(&made.metrics, id)
        });
        match slot {
            Some(slot) => slot.pos = v,
            None => left_out.push(format!("`{key}`: the font has no such metric")),
        }
    }
    if let Some(date) = &info.date {
        std::sync::Arc::make_mut(&mut made.info).date = Some(date.clone());
    }
    let shared = std::sync::Arc::clone(&made.info);
    let of_font = |key: &str| match laying {
        Some(laying) => laying.from_font(&shared, key),
        None => shared.properties.get(key).cloned(),
    };
    let mut of_master = Vec::new();
    if let Some(master) = std::sync::Arc::make_mut(&mut made.masters).first_mut() {
        put(&mut master.properties.0, &mut master.params.0, &properties, info, of_font);
        of_master = master.properties.0.clone();
    }
    if let Some(i) = on_instance
        && let Some(inst) = std::sync::Arc::make_mut(&mut made.instances).get_mut(i)
    {
        // The master has each of these names by now, in the languages it goes out in.
        put(&mut inst.properties.0, &mut inst.params.0, &properties, info, |key| of_master.iter().find(|p| p.key == key).cloned());
    }
}

/// Puts `new` properties and the parameters of `info` in place of those of the same key, or of
/// the same UFO key. A name keeps its other languages (`fallback` gives the property `own` does
/// not have); a name record replaces the one with the same ids.
fn put(own: &mut Vec<Property>, params: &mut Vec<Param>, new: &[Property], info: &Info, fallback: impl Fn(&str) -> Option<Property>) {
    for p in new {
        let old = own.iter().find(|q| q.key == p.key).cloned().or_else(|| fallback(&p.key));
        let merged = old.map_or_else(|| p.clone(), |old| merge(old, p));
        match own.iter_mut().find(|q| q.key == p.key) {
            Some(q) => *q = merged,
            None => own.push(merged),
        }
    }
    let ids = |v: &Value| v.as_str().and_then(|t| t.split_once(';')).map(|(ids, _)| ids.to_string());
    for p in &info.params.0 {
        if p.name == NAME_ENTRY {
            params.retain(|q| q.name != NAME_ENTRY || ids(&q.value) != ids(&p.value));
            // The same record as another language of a name.
            if let Some((id, language)) = p.value.as_str().and_then(fontinfo::localized_entry) {
                for q in own.iter_mut().filter(|q| name_id(&q.key) == Some(id)) {
                    if let PropertyValue::Localized(values) = &mut q.value {
                        values.retain(|l| l.language != language);
                    }
                }
            }
        } else {
            let key = fontinfo::ufo_key_of(&p.name);
            params.retain(|q| fontinfo::ufo_key_of(&q.name) != key);
        }
        params.push(p.clone());
    }
}

/// `new`'s default-language value in `old`, whose other languages stay.
fn merge(old: Property, new: &Property) -> Property {
    let text = match &new.value {
        PropertyValue::Single(s) => Some(s.clone()),
        PropertyValue::Localized(v) => v.iter().find(|l| l.language == DEFAULT_LANGUAGE).map(|l| l.value.clone()),
    };
    let (Some(text), PropertyValue::Localized(mut languages)) = (text, old.value) else { return new.clone() };
    match languages.iter_mut().find(|l| l.language == DEFAULT_LANGUAGE) {
        Some(l) => l.value = text,
        None => languages.insert(0, Localized { language: DEFAULT_LANGUAGE.into(), value: text, extra: Default::default() }),
    }
    Property { key: new.key.clone(), value: PropertyValue::Localized(languages), extra: old.extra }
}
