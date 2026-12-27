//! 8.7 Copy settings: what Copy and Paste carry beside the rows the engine has a form for: lines and stems of a master,
//! whole exports, and whole masters.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::model::ids::StyleId;
use glyphcraft_kit::engine::model::{Axis, axes};
use glyphcraft_kit::engine::{BaseSession, Result as Done, Session};
use glyphcraft_kit::{Value, json};

use crate::exports::external;
use crate::masters::rounded;
use crate::other_glyphs::Offer;
use crate::sheet::{Row, warnings, with};

/// What tells this text from any other in the clipboard.
const MARK: &str = "glyphcraftSettings";
/// The most text that is read, and the most things of one kind it may hold.
const MOST_BYTES: usize = 8 << 20;
const MOST: usize = 1000;

/// What a paste leaves for the page to go on with.
pub enum Came {
    /// New or changed exports, to choose.
    Exports(Vec<StyleId>),
    /// Masters of another open font, and the glyphs only that font has.
    Masters(Offer),
    /// Copies of masters of this font, to choose.
    Copies(Vec<String>),
}
pub type Arrived = Rc<RefCell<Option<Came>>>;

fn list<'a>(of: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    of.get(name).and_then(Value::as_array).into_iter().flatten().take(MOST)
}

fn exports(session: &BaseSession) -> Vec<StyleId> {
    session.font().map(|font| font.instances.iter().map(|instance| instance.style_id).collect()).unwrap_or_default()
}

fn masters(session: &BaseSession) -> Vec<String> {
    session.font().map(|font| font.masters.iter().map(|master| master.id.clone()).collect()).unwrap_or_default()
}

/// The text for the chosen rows of `about`. `lines` and `stems` are places in the lists of the font; their numbers come from
/// the first master.
pub fn copy_rows(session: &mut Session, about: &Value, rows: &[Value], lines: &[u64], stems: &[u64]) -> Result<String, String> {
    let entries = if rows.is_empty() {
        None
    } else {
        let answer = session.query("font.info.copyRows", &with(about, &[("rows", json!(rows))])).map_err(|e| plain(&e))?;
        answer.get("json").and_then(Value::as_str).map(str::to_owned)
    };
    if lines.is_empty() && stems.is_empty() {
        return entries.ok_or_else(|| "Nothing is chosen.".to_owned());
    }
    let master = json!({"master": about.get("targets").and_then(|of| of.get(0)).cloned().unwrap_or_default()});
    let mut chosen = |query: &str, name: &str, at: &[u64]| -> Result<Vec<Value>, String> {
        let answer = session.query(query, &master).map_err(|e| plain(&e))?;
        let is_chosen = |line: &&Value| line.get("index").and_then(Value::as_u64).is_some_and(|index| at.contains(&index));
        Ok(list(&answer, name).filter(is_chosen).cloned().collect())
    };
    let lines = chosen("font.metrics.list", "metrics", lines)?;
    let stems = chosen("font.stems.list", "stems", stems)?;
    Ok(json!({MARK: 1, "rows": entries, "lines": lines, "stems": stems}).to_string())
}

/// The text for whole masters or exports, which `about` names.
pub fn copy_whole(session: &mut Session, about: &Value) -> Result<String, String> {
    let targets: Vec<Value> = list(about, "targets").cloned().collect();
    let doc = session.doc().map_err(|e| plain(&e))?;
    let from = json!({"font": format!("document:{}", doc.id), "title": doc.shown_name()});
    if about.get("scope").and_then(Value::as_str) == Some("master") {
        return Ok(json!({MARK: 1, "from": from, "masters": targets}).to_string());
    }
    let mut exports = Vec::new();
    for target in &targets {
        let answer = session.query("font.instance.get", &json!({"instance": target})).map_err(|e| plain(&e))?;
        let rows = session.query("font.info.copyRows", &json!({"scope": "instance", "target": target})).map_err(|e| plain(&e))?;
        let export = answer.get("instance").cloned().unwrap_or_default();
        // Another font may count its axes otherwise, so the numbers users see come along.
        let font = session.font().map_err(|e| plain(&e))?;
        let instance = target.as_u64().and_then(|at| usize::try_from(at).ok()).and_then(|at| font.instances.get(at));
        let place = |(at, axis): (usize, &Axis)| Some((axis.tag.clone(), json!(rounded(external(font, at, instance?)))));
        let seen: serde_json::Map<String, Value> = font.axes.iter().enumerate().filter_map(place).collect();
        exports.push(json!({"export": export, "rows": rows.get("json"), "seen": seen}));
    }
    Ok(json!({MARK: 1, "from": from, "exports": exports}).to_string())
}

/// Pastes `text` into what `about` names, in one step of Undo. Gives what the person should know of it.
pub fn paste(session: &mut Session, about: &Value, text: &str, arrived: &Arrived) -> Result<String, String> {
    if text.len() > MOST_BYTES {
        return Err("This text is too long for Font Info.".to_owned());
    }
    let carried = serde_json::from_str::<Value>(text).ok().filter(|all| all.get(MARK).is_some());
    let Some(all) = carried else {
        return paste_text(session, about, text).map(|lines| lines.join("\n")).map_err(|e| plain(&e));
    };
    let scope = about.get("scope").and_then(Value::as_str).unwrap_or_default().to_owned();
    if list(&all, "masters").next().is_some() {
        if scope != "master" {
            return Err("These are masters. Paste them on the page Masters.".to_owned());
        }
        return paste_masters(session, &all, arrived).map(|()| String::new());
    }
    if list(&all, "exports").next().is_some() {
        if scope != "instance" {
            return Err("These are exports. Paste them on the page Exports.".to_owned());
        }
        let own = is_from_here(session, &all);
        let (told, chosen) = session.one_step("Paste Exports", |session| paste_exports(session, &all, own)).map_err(|e| plain(&e))?;
        *arrived.borrow_mut() = Some(Came::Exports(chosen));
        return Ok(told.join("\n"));
    }
    if scope != "master" {
        return Err("These are values of a master. Paste them on the page Masters.".to_owned());
    }
    let told = session.one_step("Paste Rows", |session| {
        let of = about.get("targets").cloned().unwrap_or_default();
        let mut told = match all.get("rows").and_then(Value::as_str) {
            Some(rows) => paste_text(session, about, rows)?,
            None => Vec::new(),
        };
        for line in list(&all, "lines") {
            told.extend(paste_line(session, &of, line)?);
        }
        for stem in list(&all, "stems") {
            told.extend(paste_stem(session, &of, stem)?);
        }
        Ok(told)
    });
    told.map(|lines| lines.join("\n")).map_err(|e| plain(&e))
}

/// The rows the engine has a form for; gives those that can't stand here, and the warnings.
fn paste_text(session: &mut BaseSession, about: &Value, text: &str) -> Done<Vec<String>> {
    let answer = session.execute("font.info.pasteRows", &with(about, &[("text", json!(text))]))?;
    let left_out = list(&answer, "skipped").map(Row).map(|row| format!("Not pasted: {}. {}", row.key(), row.text("reason")));
    let mut lines: Vec<String> = left_out.collect();
    lines.dedup();
    lines.extend(Some(warnings(&answer)).filter(|words| !words.is_empty()));
    Ok(lines)
}

/// The place of the entry in `all` that says the same under each of `keys`.
fn same(all: &Value, name: &str, one: &Value, keys: &[&str]) -> Option<Value> {
    let text = |of: &Value, key: &str| of.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    list(all, name).find(|other| keys.iter().all(|key| text(other, key) == text(one, key)))?.get("index").cloned()
}

/// Some of the entries of `one`, by name.
fn only(one: &Value, keys: &[&str]) -> Value {
    let all = keys.iter().filter_map(|key| Some(((*key).to_owned(), one.get(*key).filter(|value| !value.is_null())?.clone())));
    Value::Object(all.collect())
}

/// A line of the same kind, name and letters takes the height; otherwise the font gets the line.
fn paste_line(session: &mut BaseSession, of: &Value, line: &Value) -> Done<Option<String>> {
    let there = session.query("font.metrics.list", &json!({}))?;
    let at = match same(&there, "metrics", line, &["category", "name", "scope"]) {
        Some(at) => at,
        None => session.execute("font.metrics.add", &only(line, &["category", "name", "scope"]))?.get("index").cloned().unwrap_or_default(),
    };
    let still = line.get("category").and_then(Value::as_str) == Some("baseline");
    let values = only(line, if still { &["zone"] } else { &["position", "zone"] });
    if values.as_object().is_some_and(|values| !values.is_empty()) {
        session.execute("font.master.setMetric", &with(&values, &[("masters", of.clone()), ("metric", at)]))?;
    }
    Ok(None)
}

/// A stem of the same name takes the width; otherwise the font gets the stem.
fn paste_stem(session: &mut BaseSession, of: &Value, stem: &Value) -> Done<Option<String>> {
    let there = session.query("font.stems.list", &json!({}))?;
    let name = stem.get("name").and_then(Value::as_str).unwrap_or_default();
    if same(&there, "stems", stem, &["name", "orientation"]).is_none() && same(&there, "stems", stem, &["name"]).is_some() {
        return Ok(Some(format!("Not pasted: {name}. The font has a stem of this name in the other direction.")));
    }
    let at = match same(&there, "stems", stem, &["name", "orientation"]) {
        Some(at) => at,
        None => session.execute("font.stems.add", &only(stem, &["name", "orientation", "scope"]))?.get("index").cloned().unwrap_or_default(),
    };
    if let Some(value) = stem.get("value").filter(|value| value.is_number()) {
        session.execute("font.master.setStem", &json!({"masters": of, "stem": at, "value": value}))?;
    }
    Ok(None)
}

/// Whether what was copied is from the font in front.
fn is_from_here(session: &BaseSession, all: &Value) -> bool {
    let from = all.get("from").and_then(|from| from.get("font")).and_then(Value::as_str);
    session.doc().is_ok_and(|doc| from == Some(format!("document:{}", doc.id).as_str()) && title(all) == doc.shown_name())
}

fn title(all: &Value) -> &str {
    all.get("from").and_then(|from| from.get("title")).and_then(Value::as_str).unwrap_or_default()
}

/// Exports of another font: one of the same name takes the values, the others are added. In their own font they are doubled.
fn paste_exports(session: &mut BaseSession, all: &Value, own: bool) -> Done<(Vec<String>, Vec<StyleId>)> {
    let before = exports(session);
    let (mut told, mut changed) = (Vec::new(), Vec::new());
    // As they are before the first export comes, because new exports can change what the numbers of a font mean.
    let font = session.font()?;
    let axes: BTreeMap<String, axes::Mapping> = font.axes.iter().enumerate().map(|(at, axis)| (axis.tag.clone(), axes::mapping(font, at))).collect();
    for one in list(all, "exports") {
        let export = one.get("export").cloned().unwrap_or_default();
        let name = export.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        let variable = export.get("type").and_then(Value::as_str) == Some("variable");
        let there = session.query("font.instance.list", &json!({}))?;
        let at = if own { None } else { same(&there, "instances", &export, &["name", "type"]) };
        let is_new = at.is_none();
        let at = match at {
            Some(at) => at,
            None => {
                let taken: Vec<&str> = list(&there, "instances").filter_map(|other| other.get("name")?.as_str()).collect();
                let numbered = (2..=taken.len().saturating_add(2)).map(|n| format!("{name} {n}"));
                let free = std::iter::once(name.clone()).chain(numbered).find(|name| !taken.contains(&name.as_str())).unwrap_or_default();
                let answer = if variable {
                    session.execute("font.instance.addVariableFontSetting", &json!({"name": free}))?
                } else {
                    session.execute("font.instance.add", &json!({"styleName": free}))?
                };
                answer.get("index").cloned().unwrap_or_default()
            }
        };
        let id = at.as_u64().and_then(|at| usize::try_from(at).ok()).and_then(|at| exports(session).get(at).copied());
        if let Some(rows) = one.get("rows").and_then(Value::as_str).filter(|rows| rows.contains("\"kind\"")) {
            told.extend(paste_text(session, &json!({"scope": "instance", "targets": [at]}), rows)?);
        }
        let mut values =
            only(&export, if variable { &["active"] } else { &["active", "weightClass", "widthClass", "isBold", "isItalic", "linkStyle"] });
        if !variable {
            let places = export.get("axes").and_then(Value::as_object).into_iter().flatten();
            let (known, lacking): (Vec<_>, Vec<_>) = places.partition(|(tag, _)| axes.contains_key(*tag));
            let here = |tag: &str, value: &Value| {
                let seen = one.get("seen").and_then(|seen| seen.get(tag)).and_then(Value::as_f64).filter(|_| !own);
                seen.zip(axes.get(tag)).map_or_else(|| value.clone(), |(seen, scale)| json!(rounded(scale.to_design(seen))))
            };
            if !known.is_empty() {
                let known: Value = Value::Object(known.into_iter().map(|(tag, value)| (tag.clone(), here(tag, value))).collect());
                values = with(&values, &[("axes", known)]);
            }
            told.extend(lacking.iter().map(|(tag, _)| format!("Not pasted: {tag}. This font has no such axis.")));
        }
        session.execute("font.instance.set", &with(&values, &[("instances", json!([at]))]))?;
        if !is_new {
            changed.extend(id);
        }
    }
    told.dedup();
    let new = exports(session).into_iter().filter(|id| !before.contains(id));
    changed.extend(new);
    Ok((told, changed))
}

/// Masters of another open font come with their drawings, so that font must still be open. In their own font they are doubled.
fn paste_masters(session: &mut Session, all: &Value, arrived: &Arrived) -> Result<(), String> {
    let wanted: Vec<Value> = list(all, "masters").cloned().collect();
    if is_from_here(session, all) {
        let before = masters(session);
        session.execute("font.master.duplicate", &json!({"masters": wanted})).map_err(|e| plain(&e))?;
        let new = masters(session).into_iter().filter(|id| !before.contains(id)).collect();
        *arrived.borrow_mut() = Some(Came::Copies(new));
        return Ok(());
    }
    let from = all.get("from").and_then(|from| from.get("font")).and_then(Value::as_str).unwrap_or_default();
    let own = session.font().map_err(|e| plain(&e))?;
    let other = session.documents().iter().find(|doc| format!("document:{}", doc.id) == from && doc.shown_name() == title(all));
    let Some(other) = other else {
        return Err(format!("Open the font {} first. Its masters come with their drawings.", title(all)));
    };
    let glyphs = other.font.glyphs.iter().filter(|glyph| own.glyph(&glyph.name).is_none()).map(|glyph| glyph.name.clone());
    let glyphs = Arc::new(glyphs.collect::<Vec<_>>());
    let sources = wanted.iter().map(|master| json!({"font": from, "master": master})).collect();
    *arrived.borrow_mut() = Some(Came::Masters(Offer { sources, glyphs }));
    Ok(())
}
