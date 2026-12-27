//! The Font Audit panel's logic without the panel (H11.audit.1): `audit.listResults` filters and
//! groups a result document as the panel's list does, `audit.revealPlan` works out what revealing a
//! result opens, selects and zooms to (a window runs the view commands itself), and
//! `audit.profileDraft` gives the `audit.profile.save` parameters of the profile editor's draft.
//!
//! This module is a child of [`super`] (the audit module) so it reads the kept run through the
//! same code as `audit.results`: the ids it lists are the kept run's result ids.

use std::collections::HashMap;

use glyphcraft_model::{Layer, Shape};

use super::*;

/// The list groupings of `audit.listResults`.
const GROUP_BY: [&str; 3] = ["check", "glyph", "severity"];
/// Longest search text, in characters.
const MAX_TEXT: usize = 256;
/// Most group names one filter takes.
const MAX_FILTER_GROUPS: usize = 64;
/// Most results one listing reads from a result document; the rest are counted, not listed.
const MAX_LISTED: usize = 100_000;
/// Most addresses of each kind a reveal plan reads from a result's location.
const MAX_ADDRESSES: usize = 1_000;
/// Smallest side of the area a reveal shows, in font units.
const MIN_REVEAL_SPAN: f64 = 200.0;
/// The area shown around a result's bounds, as a multiple of their size.
const REVEAL_MARGIN: f64 = 1.5;
/// Most numbered copies looked at for a free id of a duplicated profile.
const MAX_COPIES: usize = 1_000;

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "audit.listResults",
            "List Audit Results",
            [],
            None,
            "{report?: result document (as audit.run or audit.results gives it; default the kept run of the target), runId?: id (refused unless the kept run is that one; not with report), target?: \"document\" (default) | path (not with report), filter?: {severity?: \"info\" | \"warn\" | \"fail\" = \"info\" (the least severe listed), ignored?: bool = false (also list results on the ignore list), fixable?: bool (true: only results audit.fix can repair; false: only the others), glyph?: name (only that glyph's results), text?: string (matched, ignoring case, against the check id, the glyph, the table or instance and the message), groups?: [check group]}, groupBy?: \"check\" | \"glyph\" | \"severity\" = \"check\"} the results the filter keeps, grouped: groups in the order their first result comes (by severity: failures, warnings, notes), results in report order within a group. A group's key is the grouping and the value (`check:<id>`, `glyph:<name>`, `severity:<name>`; font-wide results group under `glyph:`), its name the check's description, the glyph or the severity. The kept run is read as audit.results reads it, with the ignore list as it is now and stale results marked; changes nothing → {runId, groupBy, groups: [{key, name, items: [result ids]}], counts: {results (in the report), listed, groups, fail, warn, info, ignored, fixable, stale (each among the listed)}}",
            always,
            list_results
        )
        .files(const { &[FileParam::read("target").keywords(&["document"])] }),
        cmd!(
            query "audit.revealPlan",
            "Plan Reveal of Audit Result",
            [],
            None,
            "{result: result id (of the open document's kept run), runId?: id (refused unless the kept run is that one)} what revealing the result opens, without opening anything: for a glyph result the glyph, the layer (the result's layer, else its master's layer; null when neither exists any more), the selection of the nodes it names, the end node of each segment it names and its shapes (every node of a path it names when it names no node; components and other shapes as shape indices), and the rect [x, y, width, height] that shows its bounds (else its point) with half their size again around them and at least 200 units each way. A stale result gets no selection and no rect. A result on a kerning pair gives the pair and its master. Any other result gives the Font Info tab where it is put right (font, masters, exports or features) with the source field, master, instance and feature it names; for a compiled table, the tab with the values the table is made of. The one line that counts the results of a capped check is refused → {result, runId, document: id, documentIndex, stale, kind: \"glyph\" | \"kerning\" | \"fontInfo\", glyph, layer, selection: {nodes: [[shape, node]], shapes: [index]} | null, rect: [x, y, w, h] | null, pair?: [left, right], tab?, field?, master?: id, instance?: name, feature?: tag}",
            has_doc,
            reveal_plan
        ),
        cmd!(
            query "audit.profileDraft",
            "Audit Profile Draft",
            [],
            None,
            "{profile?: id (default the profile audit.run uses when the call names none), duplicate?: bool = false} the profile editor's draft of a profile as the audit.profile.save parameters that store it. A built-in profile gives a read-only draft that includes it, in the user's profiles; a user or project profile gives its own lists, overrides and thresholds and names the saved profile it replaces. duplicate makes an editable copy in the user's profiles under the first free id of <id>-copy, <id>-copy-2… among every listed profile, with \" Copy\" after a label; nothing is stored → {profile, readOnly, original: {id, store} | null, saveParams: {profile, label, include, checks, exclude, overrides, config, store}}",
            always,
            profile_draft
        ),
    ]
}

// ── audit.listResults ───────────────────────────────────────────────────────────────────────────

/// Which results a listing keeps.
struct Filter {
    /// The least severe result listed.
    min: Severity,
    ignored: bool,
    fixable: Option<bool>,
    glyph: Option<String>,
    /// Lower-case search text; empty: every result.
    needle: String,
    /// Check groups; empty: every group.
    groups: Vec<String>,
}

fn read_filter(p: &Params) -> Result<Filter> {
    let value = match p.get("filter") {
        None | Some(Value::Null) => {
            return Ok(Filter { min: Severity::Info, ignored: false, fixable: None, glyph: None, needle: String::new(), groups: Vec::new() });
        }
        Some(v) if v.is_object() => v,
        Some(_) => return Err(p.bad("`filter` must be an object")),
    };
    let f = Params::new(p.command(), value)?;
    let min = match f.opt_str("severity")? {
        None => Severity::Info,
        Some(s) => Severity::parse(s).ok_or_else(|| p.bad("`filter.severity` must be \"info\", \"warn\" or \"fail\""))?,
    };
    let fixable = match f.get("fixable") {
        None | Some(Value::Null) => None,
        Some(_) => Some(f.bool_or("fixable", false)?),
    };
    let text = f.opt_str("text")?.unwrap_or("");
    if text.chars().count() > MAX_TEXT {
        return Err(p.bad(format!("`filter.text` holds at most {MAX_TEXT} characters")));
    }
    if f.opt_array("groups")?.is_some_and(|a| a.len() > MAX_FILTER_GROUPS) {
        return Err(p.bad(format!("`filter.groups` holds at most {MAX_FILTER_GROUPS} names")));
    }
    let groups = f.opt_strings("groups")?.unwrap_or_default();
    if let Some(g) = groups.iter().find(|g| !GROUPS.contains(*g)) {
        return Err(p.bad(format!("`filter.groups` names `{g}`, which is not a check group: {}", GROUPS.join(", "))));
    }
    Ok(Filter {
        min,
        ignored: f.bool_or("ignored", false)?,
        fixable,
        glyph: f.opt_str("glyph")?.map(str::to_string),
        needle: text.trim().to_lowercase(),
        groups: groups.into_iter().map(str::to_string).collect(),
    })
}

/// The text at `ptr` in a result.
fn text_at<'v>(raw: &'v Value, ptr: &str) -> Option<&'v str> {
    raw.pointer(ptr).and_then(Value::as_str)
}

/// One result of a result document, as a listing reads it.
struct Item<'r> {
    id: &'r str,
    check: &'r str,
    severity: Severity,
    /// Empty for a font-wide result.
    glyph: &'r str,
    fixable: bool,
    ignored: bool,
    stale: bool,
    raw: &'r Value,
}

impl<'r> Item<'r> {
    /// `None` for a result without an id.
    fn read(raw: &'r Value) -> Option<Item<'r>> {
        let text = |ptr: &str| text_at(raw, ptr).unwrap_or("");
        let flag = |ptr: &str| raw.pointer(ptr).and_then(Value::as_bool).unwrap_or(false);
        Some(Item {
            id: raw.get("id").and_then(Value::as_str)?,
            check: text("/check"),
            severity: raw.get("severity").and_then(Value::as_str).and_then(Severity::parse).unwrap_or(Severity::Info),
            glyph: text("/location/glyph"),
            fixable: flag("/fix/available"),
            ignored: flag("/ignored"),
            stale: flag("/stale"),
            raw,
        })
    }

    /// Whether the search text `needle` (lower case, not empty) is in the check id, the glyph, the
    /// table (else the instance) or the message.
    fn mentions(&self, needle: &str) -> bool {
        let table = text_at(self.raw, "/location/table").or_else(|| text_at(self.raw, "/location/instance")).unwrap_or("");
        [self.check, self.glyph, table, text_at(self.raw, "/message").unwrap_or("")].iter().any(|t| t.to_lowercase().contains(needle))
    }

    fn keeps(&self, f: &Filter) -> bool {
        self.severity <= f.min
            && (f.ignored || !self.ignored)
            && f.fixable.is_none_or(|x| x == self.fixable)
            && f.glyph.as_deref().is_none_or(|g| g == self.glyph)
            && (f.groups.is_empty() || f.groups.iter().any(|g| g == group_of(self.check)))
            && (f.needle.is_empty() || self.mentions(&f.needle))
    }
}

/// The name of a group: the check's description (else its label), the glyph or the severity.
fn group_name(by: &str, key: &str) -> String {
    match by {
        "check" => audit::find(key).map_or_else(|| key.to_string(), |c| (if c.description.is_empty() { c.label } else { c.description }).to_string()),
        _ => key.to_string(),
    }
}

/// The kept run's result document, every result included, as `audit.results` gives it.
fn kept_report(s: &mut Session, p: &Params, keys: &[&str]) -> Result<Value> {
    let mut q = Map::new();
    q.insert("includeIgnored".into(), json!(true));
    for key in keys {
        if let Some(v) = p.get(key) {
            q.insert((*key).into(), v.clone());
        }
    }
    results(s, &Value::Object(q))
}

fn list_results(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.listResults", v)?;
    let filter = read_filter(&p)?;
    let by = match p.opt_str("groupBy")? {
        None => "check",
        Some(b) if GROUP_BY.contains(&b) => b,
        Some(b) => return Err(p.bad(format!("`groupBy` must be \"check\", \"glyph\" or \"severity\", got \"{b}\""))),
    };
    let kept;
    let report: &Value = match p.get("report") {
        Some(r) => {
            if p.get("runId").is_some() || p.get("target").is_some() {
                return Err(p.bad("`report` lists the results it holds: it takes no `runId` or `target`"));
            }
            r
        }
        None => {
            kept = kept_report(s, &p, &["runId", "target"])?;
            &kept
        }
    };
    let list = report.get("results").and_then(Value::as_array).ok_or_else(|| p.bad("`report` is not a result document: it has no `results` list"))?;
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let (mut severities, mut ignored, mut fixable, mut stale) = ([0usize; 3], 0usize, 0usize, 0usize);
    for item in list.iter().take(MAX_LISTED).filter_map(Item::read) {
        if !item.keeps(&filter) {
            continue;
        }
        if let Some(n) = severities.get_mut(item.severity as usize) {
            *n += 1;
        }
        ignored += usize::from(item.ignored);
        fixable += usize::from(item.fixable);
        stale += usize::from(item.stale);
        let key = match by {
            "glyph" => item.glyph.to_string(),
            "severity" => item.severity.as_str().to_string(),
            _ => item.check.to_string(),
        };
        match index.get(&key).and_then(|&g| groups.get_mut(g)) {
            Some((_, ids)) => ids.push(item.id),
            None => {
                index.insert(key.clone(), groups.len());
                groups.push((key, vec![item.id]));
            }
        }
    }
    if by == "severity" {
        groups.sort_by_key(|(k, _)| Severity::parse(k).unwrap_or(Severity::Info));
    }
    let listed: usize = groups.iter().map(|(_, ids)| ids.len()).sum();
    let group_count = groups.len();
    let groups: Vec<Value> =
        groups.into_iter().map(|(key, items)| json!({"key": format!("{by}:{key}"), "name": group_name(by, &key), "items": items})).collect();
    let [fail, warn, info] = severities;
    Ok(json!({
        "runId": report.get("runId").cloned().unwrap_or(Value::Null),
        "groupBy": by,
        "groups": groups,
        "counts": {
            "results": list.len(),
            "listed": listed,
            "groups": group_count,
            "fail": fail,
            "warn": warn,
            "info": info,
            "ignored": ignored,
            "fixable": fixable,
            "stale": stale,
        },
    }))
}

// ── audit.revealPlan ────────────────────────────────────────────────────────────────────────────

/// `[[shape, node]]` a result's location gives under `key` (`points`, `segments`).
fn addresses(raw: &Value, key: &str) -> Vec<[usize; 2]> {
    let Some(list) = raw.pointer(&format!("/location/{key}")).and_then(Value::as_array) else { return Vec::new() };
    list.iter()
        .take(MAX_ADDRESSES)
        .filter_map(|p| {
            let p = p.as_array()?;
            Some([usize::try_from(p.first()?.as_u64()?).ok()?, usize::try_from(p.get(1)?.as_u64()?).ok()?])
        })
        .collect()
}

/// The shape indices a result's location gives under `shapes` and `components`.
fn shape_indices(raw: &Value) -> Vec<usize> {
    ["/location/shapes", "/location/components"]
        .iter()
        .filter_map(|ptr| raw.pointer(ptr).and_then(Value::as_array))
        .flat_map(|a| a.iter().take(MAX_ADDRESSES).filter_map(|s| usize::try_from(s.as_u64()?).ok()))
        .collect()
}

/// The selection of what a result reports on `layer`: its nodes, the end node of its segments, and
/// its shapes (a path's every node when the result names no node). `None` when nothing resolves.
fn selection(layer: &Layer, raw: &Value) -> Option<(Vec<[usize; 2]>, Vec<usize>)> {
    let nodes = |s: usize| match layer.shapes.get(s) {
        Some(Shape::Path(p)) => Some(p.nodes.len()),
        _ => None,
    };
    let named: Vec<[usize; 2]> = addresses(raw, "points").into_iter().chain(addresses(raw, "segments")).collect();
    let mut points: Vec<[usize; 2]> = named.iter().copied().filter(|&[s, n]| nodes(s).is_some_and(|len| n < len)).collect();
    let mut shapes = Vec::new();
    for s in shape_indices(raw) {
        match (layer.shapes.get(s), nodes(s)) {
            (Some(Shape::Path(_)), Some(len)) if named.is_empty() => points.extend((0..len).map(|n| [s, n])),
            (Some(Shape::Path(_)), _) | (None, _) => {}
            (Some(_), _) => shapes.push(s),
        }
    }
    points.sort_unstable();
    points.dedup();
    shapes.sort_unstable();
    shapes.dedup();
    (!points.is_empty() || !shapes.is_empty()).then_some((points, shapes))
}

/// `[x0, y0, x1, y1]` in font units: the result's bounds, else its point.
fn result_bounds(raw: &Value) -> Option<[f64; 4]> {
    let numbers = |key: &str| -> Option<Vec<f64>> {
        let list = raw.pointer(&format!("/location/{key}"))?.as_array().filter(|a| a.len() <= 4)?;
        list.iter().map(|v| v.as_f64().filter(|n| n.is_finite())).collect()
    };
    if let Some(b) = numbers("bounds") {
        return Some([*b.first()?, *b.get(1)?, *b.get(2)?, *b.get(3)?]);
    }
    let p = numbers("point")?;
    let (x, y) = (*p.first()?, *p.get(1)?);
    Some([x, y, x, y])
}

/// The area `[x, y, width, height]` that shows a result's spot with room around it.
fn reveal_rect(raw: &Value) -> Option<[f64; 4]> {
    let [x0, y0, x1, y1] = result_bounds(raw)?;
    let w = ((x1 - x0).abs() * REVEAL_MARGIN).max(MIN_REVEAL_SPAN);
    let h = ((y1 - y0).abs() * REVEAL_MARGIN).max(MIN_REVEAL_SPAN);
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let rect = [cx - w / 2.0, cy - h / 2.0, w, h];
    rect.iter().all(|v| v.is_finite()).then_some(rect)
}

/// The Font Info tab that holds `field` (`master.…`, `instance.…`, `font.…`).
fn font_info_tab(field: &str) -> &'static str {
    match field.split('.').next().unwrap_or("") {
        "master" | "masters" => "masters",
        "instance" | "instances" => "exports",
        "feature" | "features" => "features",
        _ => "font",
    }
}

/// The Font Info tab with the values a compiled `table` is made of.
fn table_tab(table: &str) -> Option<&'static str> {
    match table.trim_end() {
        "GSUB" | "GPOS" | "GDEF" | "BASE" => Some("features"),
        "name" | "OS/2" | "head" | "post" | "fvar" | "avar" | "STAT" => Some("font"),
        "hhea" | "vhea" | "CFF" | "CFF2" | "cvt" | "prep" | "gasp" => Some("masters"),
        _ => None,
    }
}

/// Where a result that names no glyph is put right: its kerning pair, or its place in Font Info.
/// `None` for a check that only counts its results.
fn font_place(raw: &Value) -> Option<Map<String, Value>> {
    if text_at(raw, "/code") == Some("too-many-results") {
        return None;
    }
    let text = |key: &str| text_at(raw, &format!("/location/{key}")).filter(|t| !t.is_empty());
    let mut out = Map::new();
    for key in ["master", "instance", "feature"] {
        if let Some(value) = text(key) {
            out.insert(key.into(), json!(value));
        }
    }
    if let Some(pair) = raw.pointer("/location/pair").filter(|v| v.is_array()) {
        out.insert("kind".into(), json!("kerning"));
        out.insert("pair".into(), pair.clone());
        return Some(out);
    }
    let tab = match text("sourceField") {
        Some(field) => {
            out.insert("field".into(), json!(field));
            font_info_tab(field)
        }
        None if text("feature").is_some() => "features",
        None if text("master").is_some() => "masters",
        None => text("table").and_then(table_tab).unwrap_or(if text("instance").is_some() { "exports" } else { "font" }),
    };
    out.insert("kind".into(), json!("fontInfo"));
    out.insert("tab".into(), json!(tab));
    Some(out)
}

fn reveal_plan(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.revealPlan", v)?;
    let id = p.str("result")?;
    let report = kept_report(s, &p, &["runId"])?;
    let raw = report
        .get("results")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().find(|r| r.get("id").and_then(Value::as_str) == Some(id)))
        .ok_or_else(|| p.bad(format!("the document's last audit run has no result `{id}`")))?;
    let doc = s.doc()?;
    let text = |ptr: &str| text_at(raw, ptr).filter(|t| !t.is_empty());
    let stale = raw.get("stale").and_then(Value::as_bool).unwrap_or(false);
    let mut out = Map::new();
    out.insert("result".into(), json!(id));
    out.insert("runId".into(), report.get("runId").cloned().unwrap_or(Value::Null));
    out.insert("document".into(), json!(doc.id));
    out.insert("documentIndex".into(), json!(s.documents().iter().position(|d| d.id == doc.id)));
    out.insert("stale".into(), json!(stale));
    if let Some(glyph) = text("/location/glyph") {
        let g = doc.font.glyph(glyph).ok_or_else(|| p.bad(format!("the font has no glyph `{glyph}` any more")))?;
        let layer = text("/location/layer").and_then(|l| g.layers.iter().find(|x| x.id == l)).or_else(|| {
            let master = text("/location/master")?;
            g.layers.iter().find(|x| x.is_master_layer() && x.master == master)
        });
        let picked = layer.filter(|_| !stale).and_then(|l| selection(l, raw));
        let rect = layer.filter(|_| !stale).and_then(|_| reveal_rect(raw));
        out.insert("kind".into(), json!("glyph"));
        out.insert("glyph".into(), json!(glyph));
        out.insert("layer".into(), json!(layer.map(|l| l.id.as_str())));
        out.insert("selection".into(), picked.map_or(Value::Null, |(nodes, shapes)| json!({"nodes": nodes, "shapes": shapes})));
        out.insert("rect".into(), json!(rect));
    } else {
        let empty = ["glyph", "layer", "selection", "rect"].map(|key| (key.to_string(), Value::Null));
        out.extend(empty);
        out.extend(font_place(raw).ok_or_else(|| p.bad(format!("result `{id}` is about the whole font and has no one place to open")))?);
    }
    Ok(Value::Object(out))
}

// ── audit.profileDraft ──────────────────────────────────────────────────────────────────────────

/// The first free id of `<id>-copy`, `<id>-copy-2`… among `taken`.
fn copy_id(id: &str, taken: &[&str]) -> String {
    let base = format!("{id}-copy");
    if !taken.contains(&base.as_str()) {
        return base;
    }
    (2..MAX_COPIES).map(|n| format!("{base}-{n}")).find(|c| !taken.contains(&c.as_str())).unwrap_or(base)
}

fn profile_draft(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.profileDraft", v)?;
    let duplicate = p.bool_or("duplicate", false)?;
    let listed = s.execute("audit.profile.list", &json!({}))?;
    let profiles: &[Value] = listed.get("profiles").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let asked = match p.opt_str("profile")? {
        Some(id) => id.to_string(),
        None => profiles
            .iter()
            .find(|pr| pr.get("default").and_then(Value::as_bool) == Some(true))
            .and_then(|pr| pr.get("id").and_then(Value::as_str))
            .unwrap_or(Profile::Universal.as_str())
            .to_string(),
    };
    let shown = s.execute("audit.profile.show", &json!({"profile": asked}))?;
    let field = |key: &str, empty: Value| shown.get(key).cloned().unwrap_or(empty);
    let id = shown.get("id").and_then(Value::as_str).unwrap_or(&asked).to_string();
    let store = shown.get("store").and_then(Value::as_str).unwrap_or("builtIn").to_string();
    let built_in = shown.get("builtIn").and_then(Value::as_bool).unwrap_or(store == "builtIn");
    let label = shown.get("label").and_then(Value::as_str).unwrap_or_default().to_string();
    let (include, checks, exclude, overrides, config, store_to) = if built_in {
        (json!([id]), json!([]), json!([]), json!([]), json!({}), "user".to_string())
    } else {
        (
            field("include", json!([])),
            field("checks", json!([])),
            field("exclude", json!([])),
            field("overrides", json!([])),
            field("config", json!({})),
            store.clone(),
        )
    };
    let mut draft_id = id.clone();
    let mut draft_label = label;
    let mut draft_store = store_to;
    let mut original = (!built_in).then(|| json!({"id": id, "store": store}));
    let mut read_only = built_in;
    if duplicate {
        let taken: Vec<&str> = profiles.iter().filter_map(|pr| pr.get("id").and_then(Value::as_str)).collect();
        draft_id = copy_id(&id, &taken);
        if !draft_label.is_empty() {
            draft_label = format!("{draft_label} Copy");
        }
        draft_store = "user".into();
        original = None;
        read_only = false;
    }
    Ok(json!({
        "profile": draft_id,
        "readOnly": read_only,
        "original": original,
        "saveParams": {
            "profile": draft_id,
            "label": draft_label,
            "include": include,
            "checks": checks,
            "exclude": exclude,
            "overrides": overrides,
            "config": config,
            "store": draft_store,
        },
    }))
}
