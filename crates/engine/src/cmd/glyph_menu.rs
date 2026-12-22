//! Font View's glyph menu as a query (`fontView.glyphContextMenu`): the colour swatches, the Exports switch, the Tags
//! and Status submenus, the Copy Glyph Names formats and the Hinting items for a set of glyphs, each with the command
//! and parameters that choosing it runs. The window only draws what this returns.

use std::collections::{BTreeSet, HashMap};

use glyphcraft_model::{ColorLabel, Font};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

/// Most tags the Tags submenu lists; past this it ends with More Tags….
pub const MAX_MENU_TAGS: usize = 512;

/// Most glyph names the items of the Tags submenu hold together: each item repeats the glyphs it
/// acts on, so a menu for many glyphs lists fewer tags.
pub const MAX_TAG_ITEM_NAMES: usize = 1 << 20;

/// The colour label names and the labels the swatches carry, in index order.
const SWATCHES: [&str; 12] =
    ["red", "orange", "brown", "yellow", "lightGreen", "darkGreen", "cyan", "blue", "purple", "pink", "lightGray", "darkGray"];

/// The formats of Copy Glyph Names: the `glyph.copyGlyphNames` format and the item's label.
const COPY_FORMATS: [(&str, &str); 6] = [
    ("spaceSeparated", "Space Separated"),
    ("onePerLine", "One per Line"),
    ("commaSeparated", "Comma Separated"),
    ("slashed", "Slashed"),
    ("pythonList", "Python List"),
    ("unicodes", "Unicodes"),
];

/// The Hinting submenu's commands, in order.
const HINTING: [&str; 4] = ["hint.tt.autohintGlyph", "hint.tt.removeHints", "hint.ps.autohintGlyph", "hint.ps.clearGlyphHints"];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "fontView.glyphMenu",
        "Get Glyph Menu",
        [],
        None,
        "{glyphs: [names] (at least one), master?: id (the master whose layer the Alt swatches colour; default the first master)} the items of Font View's glyph menu for those glyphs → {glyphs: [names], colors: {swatches: [{index, name, checked, command, params}], none: {checked, command, params}, mixed: bool}, layerColors: {layer: master id, swatches, none, mixed} (the swatches with Alt held, on the layer), exports: {state: \"all\"|\"some\"|\"none\", command, params} (choosing turns export on, or off when all export), tags: {items: [{tag, state: \"all\"|\"some\"|\"none\", command, params}], more: bool} (the first 512 tags the font uses, sorted, and fewer for more than 2,048 glyphs: the items hold at most 1,048,576 glyph names together; `more` when tags are left out, which adds More Tags…), copyNames: [{format, label, command, params}], status?: {items: [{code, name, color: [r, g, b, a] (0..255), state: \"all\"|\"some\"|\"none\", command, params}], none: {command, params}} (only when the font defines statuses; a glyph with no stored status is in the default one), hinting: [{command, label, enabled, reason?, params}] (the hint commands on the glyphs, on the main master's layer)}; `checked` marks the colour every glyph has; `state` is a check for all, a dash for some",
        has_doc,
        glyph_menu
    )]
}

/// How many of a menu's glyphs have something.
fn mark(count: usize, total: usize) -> &'static str {
    match count {
        0 => "none",
        n if n == total => "all",
        _ => "some",
    }
}

fn glyph_menu(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.glyphMenu", v)?;
    let font = s.font()?;
    let glyphs = p.opt_glyphs("glyphs", font)?.unwrap_or_default();
    if glyphs.is_empty() {
        return Err(p.bad("`glyphs` must name at least one glyph"));
    }
    let master = match p.opt_str("master")? {
        Some(id) => font.master(id).map_err(|e| p.bad(e.to_string()))?.id.clone(),
        None => font.default_master().map_err(|e| p.bad(e.to_string()))?.id.clone(),
    };
    let total = glyphs.len();
    let shown: Vec<_> = glyphs.iter().filter_map(|n| font.glyph(n)).collect();
    let colors = swatches(shown.iter().map(|g| g.info.color), "glyph.setColorLabel", json!({"glyphs": glyphs}));
    let mut layer_colors = swatches(
        shown.iter().map(|g| g.layer(&master).and_then(|l| l.info.color)),
        "glyph.setLayerColorLabel",
        json!({"glyphs": glyphs, "layer": master}),
    );
    if let Some(m) = layer_colors.as_object_mut() {
        m.insert("layer".into(), json!(master));
    }

    let exporting = shown.iter().filter(|g| g.export).count();
    let exports = mark(exporting, total);
    let exports = json!({"state": exports, "command": "glyph.setExport", "params": {"glyphs": glyphs, "export": exports != "all"}});

    let used: BTreeSet<&str> = font.glyphs.iter().flat_map(|g| g.info.tags.iter().map(String::as_str)).collect();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for g in &shown {
        for tag in &g.info.tags {
            *counts.entry(tag.as_str()).or_insert(0) += 1;
        }
    }
    let listed = MAX_MENU_TAGS.min(MAX_TAG_ITEM_NAMES.checked_div(total).unwrap_or(0));
    let tags: Vec<Value> = used
        .iter()
        .take(listed)
        .map(|tag| {
            json!({"tag": tag, "state": mark(counts.get(tag).copied().unwrap_or(0), total), "command": "glyph.addTag", "params": {"glyphs": glyphs, "tag": tag}})
        })
        .collect();
    let tags = json!({"items": tags, "more": used.len() > listed});

    let copy: Vec<Value> = COPY_FORMATS
        .iter()
        .map(|(format, label)| json!({"format": format, "label": label, "command": "glyph.copyGlyphNames", "params": {"glyphs": glyphs, "format": format}}))
        .collect();

    let mut out = json!({
        "glyphs": glyphs, "colors": colors, "layerColors": layer_colors, "exports": exports, "tags": tags, "copyNames": copy,
        "hinting": hinting(s, font, &glyphs),
    });
    if let (Some(status), Some(m)) = (statuses(font, &glyphs), out.as_object_mut()) {
        m.insert("status".into(), status);
    }
    Ok(out)
}

/// The colour swatches for the glyphs' (or layers') labels: a check on the one every glyph has.
fn swatches(labels: impl Iterator<Item = Option<ColorLabel>>, command: &str, base: Value) -> Value {
    let labels: Vec<Option<ColorLabel>> = labels.collect();
    let first = labels.first().copied().unwrap_or(None);
    let uniform = labels.iter().all(|l| *l == first);
    let shared = first.filter(|_| uniform);
    let all_none = labels.iter().all(Option::is_none);
    let mixed = !uniform;
    let with = |color: Value| {
        let mut params = base.clone();
        if let Some(m) = params.as_object_mut() {
            m.insert("color".into(), color);
        }
        params
    };
    let items: Vec<Value> = SWATCHES
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let checked = matches!(shared, Some(ColorLabel::Index(n)) if usize::from(n) == i);
            json!({"index": i, "name": name, "checked": checked, "command": command, "params": with(json!(i))})
        })
        .collect();
    json!({"swatches": items, "none": {"checked": all_none, "command": command, "params": with(Value::Null)}, "mixed": mixed})
}

/// The Status submenu, when the font defines statuses: each with how many of `glyphs` are in it (their stored status,
/// else the default one).
fn statuses(font: &Font, glyphs: &[String]) -> Option<Value> {
    let defs = status::definitions(font);
    if defs.is_empty() {
        return None;
    }
    let default = defs.iter().find(|d| d.is_default).map(|d| d.code);
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for name in glyphs {
        if let Some(code) = status::stored_status(font, name).or(default) {
            *counts.entry(code).or_insert(0) += 1;
        }
    }
    let byte = |c: f64| if c.is_finite() { (c.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 };
    let items: Vec<Value> = defs
        .iter()
        .map(|d| {
            let state = mark(counts.get(&d.code).copied().unwrap_or(0), glyphs.len());
            json!({
                "code": d.code, "name": d.name, "color": d.color.map(byte), "state": state,
                "command": "glyph.setStatus", "params": {"glyphs": glyphs, "status": d.code},
            })
        })
        .collect();
    Some(json!({"items": items, "none": {"command": "glyph.setStatus", "params": {"glyphs": glyphs, "status": null}}}))
}

/// The Hinting submenu: each hint command on the glyphs, with its enabled rule. They run on the main master's layer,
/// where an export reads the hints; Clear Hints takes no layer and clears them all, and the TrueType commands take none
/// where a discrete axis gives several hint masters.
fn hinting(s: &Session, font: &Font, glyphs: &[String]) -> Vec<Value> {
    let main = crate::hinting::settings::main_master(font);
    // Without a `layer` the TrueType commands run on every hint master.
    let several = crate::hinting::settings::hint_masters(font).len() > 1;
    HINTING
        .iter()
        .filter_map(|id| find_command(id))
        .map(|spec| {
            let mut params = json!({"glyphs": glyphs});
            if spec.id != "hint.ps.clearGlyphHints"
                && !(several && spec.id.starts_with("hint.tt."))
                && !main.is_empty()
                && let Some(m) = params.as_object_mut()
            {
                m.insert("layer".into(), json!(main));
            }
            let check = (spec.enabled)(s);
            let mut item = json!({"command": spec.id, "label": spec.label, "enabled": check.is_ok(), "params": params});
            if let (Err(why), Some(m)) = (check, item.as_object_mut()) {
                m.insert("reason".into(), json!(why));
            }
            item
        })
        .collect()
}
