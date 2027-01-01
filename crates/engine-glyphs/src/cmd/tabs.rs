//! The Edit View tabs as commands: opening, showing, closing and reopening tabs, the glyph, master, layer and side a tab
//! shows, and `tabs.list`, which reports them. The state is [`crate::edit_tabs`]; none of it is an undo step.

use glyphcraft_model::{Font, LayerSide};
use glyphcraft_textlayout::{Item, MAX_ITEMS, Text};
use serde_json::{Map, Value, json};

use super::layers_rows::panel_rows;
use super::*;
use crate::EngineError;
use crate::edit_tabs::{DocTabs, Preview, PreviewSettings, Shows, edited_glyph};
use crate::params::Params;
use crate::prelude::*;
use crate::tabs::{TabError, TabSet};
use crate::text_session::{TextSession, glyph_item, parse_items};

/// Most glyphs one `layers.select` names.
const MAX_GLYPHS: usize = 4096;
/// The glyph names a tab's title shows.
const TITLE_GLYPHS: usize = 4;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "tabs.list",
            "List Tabs",
            [],
            None,
            "{} the active document's tab strip: Font View at position 1, then the Edit View tabs → {document: id, position (the showing tab's), active: tab id | null (Font View shows), master: id | null (the one the showing tab or Font View draws in), tabs: [{id (also its text's `tab` in the editView commands), position, title (its first four glyphs), more: bool (it has others), glyph: name | null (the edited one), layer: id | null (the layer it shows and edits), master: id | null, side: \"foreground\" | \"background\", layers: {glyph: layer id} (glyphs shown in another layer than their master's), preview: {area, panel}: each {shows: \"master\" | \"instance\" | \"location\" | \"all\", instance?: name, location?: {axis tag: internal value}, invert, flip, blur, offset, alwaysCenter}}], closed (how many Reopen Last Closed Tab can bring back)}",
            has_doc,
            list
        ),
        cmd!(
            "fontView.show",
            "Show Font View",
            ["View"],
            Some("Cmd+Alt+1"),
            "{} show Font View, the first tab → {tab: null, position: 1}",
            has_doc,
            show_font_view
        ),
        cmd!(
            "view.newTab",
            "New Tab",
            ["View"],
            Some("Cmd+T"),
            "{glyphs?: [names], text?: string} open a new Edit View tab with these glyphs (default: the glyph the showing tab edits, or in a window Font View's selection while Font View shows); `text` names them by their characters or as /name. It draws in the master of the tab it was opened from → {tab: id, position}",
            has_doc,
            new_tab
        ),
        cmd!(
            "view.editSelectedGlyphs",
            "Edit Selected Glyphs",
            [],
            Some("Cmd+Down"),
            "{glyphs?: [names]} open the glyphs (default: the glyph the showing tab edits, or in a window Font View's selection) in Edit View: the tab that holds exactly them, else a new tab → {tab: id, position}",
            has_doc,
            edit_glyphs
        ),
        cmd!(
            "view.showTab",
            "Show Tab",
            [],
            None,
            "{index: integer} show the tab at this position (1 is Font View). Cmd+Alt+2 to Cmd+Alt+9 show tabs 2 to 9 → {tab: id | null, position}",
            has_doc,
            show_tab
        ),
        cmd!(
            "view.showNextTab",
            "Show Next Tab",
            ["View"],
            Some("Ctrl+Tab"),
            "{} show the tab to the right (after the last: Font View) → {tab: id | null, position}",
            has_doc,
            |s, v| step(s, v, "view.showNextTab", TabSet::show_next)
        ),
        cmd!(
            "view.showPreviousTab",
            "Show Previous Tab",
            ["View"],
            Some("Ctrl+Shift+Tab"),
            "{} show the tab to the left (before Font View: the last tab) → {tab: id | null, position}",
            has_doc,
            |s, v| step(s, v, "view.showPreviousTab", TabSet::show_previous)
        ),
        cmd!(
            "view.closeTab",
            "Close Tab",
            ["View"],
            Some("Cmd+Shift+W"),
            "{index?: integer} close the tab at this position (default: the showing tab; Font View cannot be closed) → {closed: [id], tab: id | null, position}",
            has_doc,
            close_tab
        ),
        cmd!(
            "view.closeOtherTabs",
            "Close Other Tabs",
            [],
            None,
            "{keep?: integer} close every Edit View tab but the one at this position (default: the showing tab) → {closed: [id], tab: id | null, position}",
            has_doc,
            close_others
        ),
        cmd!(
            "view.reopenLastClosedTab",
            "Reopen Last Closed Tab",
            ["View"],
            Some("Cmd+Alt+Shift+W"),
            "{} bring back the most recently closed tab where it was, with its text, master, layers and preview settings → {tab: id, position}",
            has_doc,
            reopen
        ),
        cmd!(
            "view.selectMaster",
            "Select Master",
            [],
            None,
            "{master: index (0 is the first master) | id | name} draw every glyph of the showing tab (of Font View and the tab shown last, while Font View shows) in this master; layers picked for single glyphs are dropped. A text item with its own layer keeps it, except the edited one, which shows this master. Cmd+1 to Cmd+9 select the first nine masters → {master: id}",
            has_doc,
            select_master
        ),
        cmd!(
            "layers.select",
            "Select Layer",
            [],
            None,
            "{glyphs?: [names] (default: the glyph the tab edits), layer: id} show these glyphs in the layer, in the tab that shows (while Font View shows, the tab shown last); for the edited glyph it becomes the layer the tab edits. A master layer switches only these glyphs to that master. `layer` is a layer of the first glyph; each further glyph shows the layer that layers.rows lists with it. While the edited text item has a layer of its own, that item alone changes → {layers: {glyph: layer id}}",
            has_doc,
            select_layer
        ),
        cmd!(
            "path.editBackground",
            "Edit Background",
            ["Path"],
            Some("Cmd+B"),
            "{on?: bool} edit the background of the layer instead of its foreground (omitted: switch sides) → {on: bool}",
            has_doc,
            edit_background
        ),
        cmd!(
            "image.editMask",
            "Edit Mask",
            [],
            None,
            "{on?: bool (default: the other way round)} edit the mask of the image behind the layer, or of the image in its background while that is edited, instead of the drawing; refused when that image has no mask → {on: bool}",
            has_doc,
            edit_mask
        ),
    ]
}

fn refused(p: &Params, e: TabError) -> EngineError {
    p.bad(e.to_string())
}

/// `{tab, position}` of the showing tab.
fn showing(s: &Session) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("tab".into(), json!(s.showing_tab()));
    out.insert("position".into(), json!(s.edit_tabs().map_or(1, |t| t.strip().position())));
    out
}

/// Changes the strip, then puts away the texts of the tabs it closed, which `change` returns.
fn strip_change(
    s: &mut Session,
    p: &Params,
    change: impl FnOnce(&mut TabSet<crate::edit_tabs::EditTab>) -> std::result::Result<Vec<u64>, TabError>,
) -> Result<Vec<u64>> {
    let closed = s.change_tabs(|tabs| tabs.change(change).map_err(|e| refused(p, e)))?;
    if !closed.is_empty() {
        s.park_texts(&closed)?;
    }
    Ok(closed)
}

/// A tab position given at `key`, 1 or more; the strip checks it against its length.
fn position(p: &Params, key: &str) -> Result<Option<usize>> {
    let Some(value) = p.get(key) else { return Ok(None) };
    let at = value.as_u64().and_then(|n| usize::try_from(n).ok());
    at.map(Some).ok_or_else(|| p.bad(format!("`{key}` must be a tab position (1 is Font View)")))
}

fn show_font_view(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.show", v)?;
    strip_change(s, &p, |strip| {
        strip.show(None);
        Ok(Vec::new())
    })?;
    Ok(Value::Object(showing(s)))
}

/// The glyph the showing tab edits, as the one item of a text.
fn edited_item(s: &Session, font: &Font) -> Vec<Item> {
    s.showing_tab().and_then(|id| s.edited_in(id)).map(|e| glyph_item(font, &e.glyph)).into_iter().collect()
}

/// A tab's text of `items`, with the cursor before the first glyph, which it edits.
fn text_of(p: &Params, items: Vec<Item>) -> Result<TextSession> {
    let first = items.iter().find_map(|item| match item {
        Item::Glyph { name, .. } => Some(name.clone()),
        _ => None,
    });
    let first = first.ok_or_else(|| p.bad("no glyph is selected: give `glyphs`"))?;
    let mut text = Text::new();
    text.replace(0..0, items).map_err(|e| p.bad(e.to_string()))?;
    text.set_cursor(0);
    text.set_current_glyph(Some(&first));
    Ok(TextSession { text, ..TextSession::default() })
}

fn new_tab(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.newTab", v)?;
    let font = s.doc()?.font.clone();
    let empty = Map::new();
    let items = parse_items(&font, v.as_object().unwrap_or(&empty)).map_err(|e| p.bad(e))?.unwrap_or_else(|| edited_item(s, &font));
    let text = text_of(&p, items)?;
    s.add_tab(text, true).map_err(|e| p.bad(e))?;
    Ok(Value::Object(showing(s)))
}

fn edit_glyphs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.editSelectedGlyphs", v)?;
    let font = s.doc()?.font.clone();
    let items = match p.opt_glyphs("glyphs", &font)? {
        Some(names) if names.len() > MAX_ITEMS => return Err(p.bad(format!("at most {MAX_ITEMS} glyphs open in one tab"))),
        Some(names) => names.iter().map(|name| glyph_item(&font, name)).collect(),
        None => edited_item(s, &font),
    };
    let text = text_of(&p, items)?;
    let holding = s.edit_tabs().and_then(|tabs| {
        tabs.strip().tabs().iter().map(|t| t.id).find(|id| s.text_session(&id.to_string()).is_some_and(|open| holds(&open.text, &text.text)))
    });
    match holding {
        Some(id) => {
            strip_change(s, &p, |strip| {
                strip.show(Some(id));
                Ok(Vec::new())
            })?;
        }
        None => {
            s.add_tab(text, true).map_err(|e| p.bad(e))?;
        }
    }
    Ok(Value::Object(showing(s)))
}

/// Whether two texts are the same glyphs, with nothing else.
fn holds(open: &Text, asked: &Text) -> bool {
    let name = |item: &Item| match item {
        Item::Glyph { name, .. } => Some(name.clone()),
        _ => None,
    };
    open.len() == asked.len() && open.items().iter().zip(asked.items()).all(|(a, b)| name(a).is_some_and(|a| Some(a) == name(b)))
}

fn show_tab(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.showTab", v)?;
    let at = position(&p, "index")?.ok_or_else(|| p.bad("`index` (a tab position, 1 for Font View) is required"))?;
    strip_change(s, &p, |strip| strip.show_position(at).map(|()| Vec::new()))?;
    Ok(Value::Object(showing(s)))
}

fn step(s: &mut Session, v: &Value, id: &'static str, to: fn(&mut TabSet<crate::edit_tabs::EditTab>)) -> Result<Value> {
    let p = Params::new(id, v)?;
    strip_change(s, &p, |strip| {
        to(strip);
        Ok(Vec::new())
    })?;
    Ok(Value::Object(showing(s)))
}

fn closed_reply(s: &Session, closed: &[u64]) -> Value {
    let mut out = showing(s);
    out.insert("closed".into(), json!(closed));
    Value::Object(out)
}

fn close_tab(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.closeTab", v)?;
    let at = position(&p, "index")?;
    let closed = strip_change(s, &p, |strip| {
        let at = at.unwrap_or_else(|| strip.position());
        Ok(strip.close_position(at)?.into_iter().collect())
    })?;
    Ok(closed_reply(s, &closed))
}

fn close_others(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.closeOtherTabs", v)?;
    let keep = position(&p, "keep")?;
    let closed = strip_change(s, &p, |strip| {
        let keep = strip.check_position(keep.unwrap_or_else(|| strip.position()))?;
        let keep = strip.id_at(keep);
        Ok(strip.close_others(keep))
    })?;
    Ok(closed_reply(s, &closed))
}

fn reopen(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.reopenLastClosedTab", v)?;
    let id = s.change_tabs(|tabs| tabs.change(TabSet::reopen).map_err(|e| refused(&p, e)))?;
    s.unpark_text(id)?;
    Ok(Value::Object(showing(s)))
}

fn select_master(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.selectMaster", v)?;
    let font = s.doc()?.font.clone();
    let given = p.get("master").ok_or_else(|| p.bad("`master` (an index, id or name) is required"))?;
    let master = match given {
        Value::Number(n) => {
            let at = n.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| p.bad("`master` must be an index of 0 or more"))?;
            font.masters.get(at).ok_or_else(|| {
                p.bad(format!(
                    "the font has {} {masters}; there is no master {at}",
                    font.masters.len(),
                    masters = glyphcraft_model::noun(font.masters.len(), "master", "masters")
                ))
            })?
        }
        Value::String(name) => font
            .masters
            .iter()
            .find(|m| m.id == *name)
            .or_else(|| font.masters.iter().find(|m| m.name == *name))
            .ok_or_else(|| p.bad(format!("no master has the id or name `{name}`")))?,
        _ => return Err(p.bad("`master` must be an index, an id or a name")),
    };
    s.change_tabs(|tabs| {
        tabs.select_master(&master.id);
        Ok(())
    })?;
    // With Font View in front, the text item behind it is left alone.
    if let Some(tab) = s.showing_tab() {
        let tab = tab.to_string();
        if let Some(mut session) = s.text_session(&tab).cloned()
            && let Some(at) = session.text.edited_index()
            && session.text.layer(at).is_some()
        {
            let has = session.text.item_glyph(at).and_then(|name| font.glyph(name)).is_some_and(|g| g.layer(&master.id).is_some());
            session.text.set_layer(at, has.then_some(master.id.as_str()));
            s.put_text_session(&tab, session)?;
        }
    }
    Ok(json!({ "master": master.id }))
}

/// The tab view commands change: the showing one, or while Font View shows, the one shown last.
pub(super) fn current_tab(s: &Session, p: &Params) -> Result<u64> {
    let tabs = s.edit_tabs();
    tabs.and_then(DocTabs::current).ok_or_else(|| {
        p.bad(match tabs {
            // The tab shown last was closed or lost its glyphs, or none of the open ones was shown yet.
            Some(tabs) if !tabs.strip().tabs().is_empty() => {
                "Font View shows, and none of the open tabs is the one shown last: view.showTab shows one"
            }
            _ => "no Edit View tab is open: view.newTab opens one",
        })
    })
}

fn select_layer(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.select", v)?;
    let font = s.doc()?.font.clone();
    let id = current_tab(s, &p)?;
    let edited = s.edited_in(id).map(|e| e.glyph);
    let glyphs = match p.opt_glyphs("glyphs", &font)? {
        Some(names) if names.len() > MAX_GLYPHS => return Err(p.bad(format!("`glyphs` names at most {MAX_GLYPHS} glyphs"))),
        Some(names) => names,
        None => edited.clone().into_iter().collect(),
    };
    let first = glyphs.first().ok_or_else(|| p.bad("no glyph is shown: give `glyphs`"))?;
    let layer = p.str("layer")?;
    let rows = if glyphs.len() > 1 { panel_rows(&font, &glyphs) } else { Vec::new() };
    let row = rows.iter().find(|r| r.id == layer);
    if glyphs.len() > 1 && row.is_none() {
        return Err(p.bad(format!("`{layer}` is not a layer all these glyphs have")));
    }
    let mut picked = Vec::with_capacity(glyphs.len());
    for (at, name) in glyphs.iter().enumerate() {
        let wanted = row.map_or(layer, |r| r.layer_in(at));
        let found = font.glyph(name).and_then(|g| g.layers.iter().find(|l| l.id == wanted));
        picked.push((name, found.ok_or_else(|| p.bad(format!("`{first}` has no layer `{layer}`")))?));
    }
    let mut out = Map::new();
    let tab = id.to_string();
    let mut session = s.text_session(&tab).cloned();
    let own = session.as_ref().and_then(|t| t.text.edited_index().filter(|at| t.text.layer(*at).is_some()));
    s.change_tabs(|tabs| {
        for (name, layer) in &picked {
            out.insert((*name).clone(), json!(layer.id));
            match (&mut session, own) {
                (Some(session), Some(at)) if edited.as_ref() == Some(*name) => {
                    session.text.set_layer(at, Some(&layer.id));
                }
                _ => {
                    if let Some(tab) = tabs.tab_mut(id) {
                        tab.pick_layer(name, layer);
                    }
                }
            }
        }
        Ok(())
    })?;
    if let (Some(session), Some(_)) = (session, own) {
        s.put_text_session(&tab, session)?;
    }
    Ok(json!({ "layers": out }))
}

fn edit_background(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.editBackground", v)?;
    let id = current_tab(s, &p)?;
    let now = s.edit_tab(&id.to_string()).is_some_and(|t| !t.side.is_outline());
    let on = p.bool_or("on", !now)?;
    s.change_tabs(|tabs| {
        if let Some(tab) = tabs.tab_mut(id) {
            tab.side = if on { LayerSide::Background } else { LayerSide::Foreground };
        }
        Ok(())
    })?;
    Ok(json!({ "on": on }))
}

fn edit_mask(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("image.editMask", v)?;
    let id = current_tab(s, &p)?;
    let edited = s.edited_in(id).ok_or_else(|| p.bad("no glyph is edited"))?;
    let on = p.bool_or("on", !edited.side.is_mask())?;
    let side = if on { edited.side.of_mask() } else { edited.side.of_image() };
    let layer = s.font()?.glyph(&edited.glyph).and_then(|glyph| glyph.layers.iter().find(|l| Some(&l.id) == edited.layer.as_ref()));
    if on && layer.is_none_or(|layer| layer.mask_on(side).is_none()) {
        return Err(p.bad("the image has no mask: image.addMask gives it one"));
    }
    s.change_tabs(|tabs| {
        if let Some(tab) = tabs.tab_mut(id) {
            tab.side = side;
        }
        Ok(())
    })?;
    Ok(json!({ "on": on }))
}

pub(super) fn preview_json(settings: &PreviewSettings) -> Value {
    let mut out = Map::new();
    let shows = match &settings.shows {
        Shows::Master => "master",
        Shows::Instance(name) => {
            out.insert("instance".into(), json!(name));
            "instance"
        }
        Shows::Location(at) => {
            out.insert("location".into(), json!(at));
            "location"
        }
        Shows::All => "all",
    };
    out.insert("shows".into(), json!(shows));
    out.insert("invert".into(), json!(settings.invert));
    out.insert("flip".into(), json!(settings.flip));
    out.insert("blur".into(), json!(settings.blur));
    out.insert("offset".into(), json!(settings.offset));
    out.insert("alwaysCenter".into(), json!(settings.always_center));
    Value::Object(out)
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("tabs.list", v)?;
    let doc = s.doc()?;
    let font = &doc.font;
    let none = DocTabs::default();
    let tabs = s.edit_tabs().unwrap_or(&none);
    let strip = tabs.strip();
    let rows: Vec<Value> = strip
        .tabs()
        .iter()
        .enumerate()
        .map(|(at, tab)| {
            let text = s.text_session(&tab.id.to_string());
            let shown = |i: usize| text.and_then(|t| t.text.item_glyph(i));
            let names: Vec<&str> = (0..text.map_or(0, |t| t.text.len())).filter_map(shown).take(TITLE_GLYPHS + 1).collect();
            let edited = s.edited_in(tab.id);
            json!({
                "id": tab.id,
                "position": at.saturating_add(2),
                "title": crate::text_session::text_of(font, names.iter().take(TITLE_GLYPHS).copied()),
                "more": names.len() > TITLE_GLYPHS,
                "glyph": text.and_then(edited_glyph),
                "layer": edited.and_then(|e| e.layer),
                "master": tab.payload.current_master(font).map(|m| m.id.as_str()),
                "side": tab.payload.side.as_str(),
                "layers": tab.payload.picked_layers(font),
                "preview": {"area": preview_json(tab.payload.preview(Preview::Area)), "panel": preview_json(tab.payload.preview(Preview::Panel))},
            })
        })
        .collect();
    Ok(json!({
        "document": doc.id,
        "position": strip.position(),
        "active": strip.active(),
        "master": tabs.current_master(font).map(|m| m.id.as_str()),
        "tabs": rows,
        "closed": strip.closed_count(),
    }))
}
