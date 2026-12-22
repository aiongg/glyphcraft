//! The edit view's text commands. Editing the text, moving its cursor, stepping the current glyph, the writing direction
//! and the kerning mode are engine commands (`glyphcraft_engine::text_session`); the window runs them on the live tab's
//! text ([`before_engine`], [`after_engine`]). The shell commands here change view state only: text mode, the group
//! members, the measurement line and showing a kerning pair. None makes an undo step, and a command that fails changes
//! nothing. `ui.inspect` reports the text under `editText`.

use std::ops::Range;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::model::{Font, MAX_COORDINATE};
use glyphcraft_engine::prelude::SessionTextExt;
use glyphcraft_engine::text_session::TextSession;
pub(crate) use glyphcraft_engine::text_session::{glyph_item, parse_items as items};
use glyphcraft_spacing::kerning::{Position, facing, members};
use glyphcraft_textlayout::Item;
use serde_json::{Map, Value, json};

use super::{EditText, TEXT_TOOL};
use crate::app::GlyphCraftApp;
use crate::shell::commands::{Module, UiCommand};

pub const MODULE: Module = Module { commands: COMMANDS, run };

const fn command(
    id: &'static str,
    label: &'static str,
    menu: &'static [&'static str],
    shortcut: Option<&'static str>,
    params: &'static str,
) -> UiCommand {
    UiCommand { id, label, menu, shortcut, params }
}

const COMMANDS: &[UiCommand] = &[
    command(
        "editView.toggleTextMode",
        "Toggle Text Mode",
        &[],
        None,
        "{mode?: \"text\" | \"edit\"} switch the edit view between typing text (the Text tool) and editing the current glyph (the Select tool); omitted: the other one. Entering text mode puts the cursor before the edited glyph",
    ),
    command(
        "kerning.showPairInEditView",
        "Show Pair in Edit View",
        &[],
        None,
        "{left: name|\"@group\", right: name|\"@group\"} put a kerning pair into the edit view's text in place of the pair at the current glyph (the current glyph and the one before it; with no glyph before it, at the cursor); the cursor ends between the two. A group stands for its first member on the side facing the pair in the tab's direction. While Font View shows, the tab shown last comes to the front; with none open the pair opens in a new tab",
    ),
    command(
        "view.showGroupMembers",
        "Show Group Members",
        &["View"],
        None,
        "{on?: bool} draw, behind the edited pair, the other members of the edited glyph's facing kerning group and of the preceding glyph's (omitted: toggle)",
    ),
    command(
        "view.showMeasurementLine",
        "Show Measurement Line",
        &["View"],
        None,
        "{on?: bool} show the measurement line in text mode (omitted: toggle): a line at an adjustable height with each glyph's sidebearings measured on it, and thin lines at the edges of every advance. It shows only while the Text tool is active, in horizontal text",
    ),
    command(
        "view.setMeasurementLineHeight",
        "Set Measurement Line Height",
        &[],
        None,
        "{y: number (from -32768 to 32767)} put the measurement line at this height above the baseline, in font units",
    ),
];

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let empty = Map::new();
    let p = command.params.as_object().unwrap_or(&empty);
    let id = command.id.as_str();
    if id == "editView.toggleTextMode" {
        return toggle(app, p);
    }
    if id == "view.showGroupMembers" {
        let on = flag(p, "on")?.unwrap_or(!app.view.text.group_members);
        app.view.text.group_members = on;
        app.view.text.touch();
        return Ok(());
    }
    if id == "view.showMeasurementLine" {
        let on = flag(p, "on")?.unwrap_or(!app.view.text.measurement);
        app.view.text.measurement = on;
        app.view.text.touch();
        return Ok(());
    }
    if id == "view.setMeasurementLineHeight" {
        let y = p.get("y").and_then(Value::as_f64).ok_or("`y` (height above the baseline) is required")?;
        if !y.is_finite() || y.abs() > MAX_COORDINATE {
            return Err(format!("`y` must lie within ±{MAX_COORDINATE}"));
        }
        app.view.text.measurement_height = Some(y);
        app.view.text.touch();
        return Ok(());
    }
    if id == "kerning.showPairInEditView" {
        return show_pair(app, p);
    }
    Err(format!("unknown command `{id}`"))
}

/// `editView.toggleTextMode`: the Text tool for text mode, the Select tool for edit mode.
fn toggle(app: &mut GlyphCraftApp, p: &Map<String, Value>) -> Result<(), String> {
    let on = super::text_mode(&app.view);
    let text = match string(p, "mode")? {
        None => !on,
        Some("text") => true,
        Some("edit") => false,
        Some(other) => return Err(format!("`mode` must be \"text\" or \"edit\", got \"{other}\"")),
    };
    if text == on {
        return Ok(());
    }
    if text {
        super::hold_shown_glyph(app);
        // The cursor goes before the edited glyph; at the end of the text it stays after the last one.
        let state = &mut app.view.text;
        let len = state.text.len();
        let cursor = state.text.cursor();
        let before = match state.edited_index() {
            Some(i) if i + 1 == cursor && cursor == len => cursor,
            Some(i) => i,
            None => cursor,
        };
        let current = state.current().map(str::to_string);
        state.text.set_cursor(before);
        state.text.set_current_glyph(current.as_deref());
        state.touch();
    }
    let tool = if text { TEXT_TOOL } else { "select" };
    app.view.tool = tool;
    app.view_changed();
    crate::canvas::tools::apply::select_tool(app, tool)?;
    super::sync(app);
    Ok(())
}

/// `kerning.showPairInEditView`: the pair in place of the pair at the current glyph, the cursor between the two.
pub fn show_pair(app: &mut GlyphCraftApp, p: &Map<String, Value>) -> Result<(), String> {
    let left = string(p, "left")?.ok_or("`left` (a glyph name or @group) is required")?.to_string();
    let right = string(p, "right")?.ok_or("`right` (a glyph name or @group) is required")?.to_string();
    show_pair_of(app, &left, &right, None)
}

/// Shows the pair of the sides `left` and `right`, whose groups face each other in `direction` (`None`: the tab's).
pub(crate) fn show_pair_of(
    app: &mut GlyphCraftApp,
    left: &str,
    right: &str,
    direction: Option<glyphcraft_textlayout::Direction>,
) -> Result<(), String> {
    let font = app.session.font().map_err(|e| e.to_string())?;
    let direction = direction.unwrap_or_else(|| app.view.text.direction.layout());
    let l = side_glyph(font, direction, Position::First, left)?;
    let r = side_glyph(font, direction, Position::Second, right)?;
    if !crate::shell::tabs::bring_edit_view(app) {
        crate::shell::tabs::open_glyphs(app, &[l, r])?;
        super::set_direction(app, direction);
        app.view.text.text.set_cursor(1);
        super::follow(app);
        return Ok(());
    }
    let font = app.session.font().map_err(|e| e.to_string())?;
    if !super::shows_text(font, &app.view) {
        super::hold_shown_glyph(app);
    }
    let font = app.session.font().map_err(|e| e.to_string())?;
    let mut next = app.view.text.clone();
    let range = match next.edited_index() {
        Some(i) if i > 0 && next.item_glyph(i - 1).is_some() => i - 1..i + 1,
        _ => {
            let c = next.text.cursor();
            c..c
        }
    };
    let start = range.start;
    edit(&mut next, range, vec![glyph_item(font, &l), glyph_item(font, &r)])?;
    next.text.set_cursor(start + 1);
    app.view.text = next;
    super::follow(app);
    Ok(())
}

/// The glyph a pair side shows: the glyph itself, or the first member of the group on the side facing the pair.
fn side_glyph(font: &Font, direction: glyphcraft_textlayout::Direction, position: Position, side: &str) -> Result<String, String> {
    match side.strip_prefix('@') {
        None => font.glyph(side).map(|g| g.name.clone()).ok_or_else(|| format!("the font has no glyph `{side}`")),
        Some(group) => {
            let side = facing(direction, position);
            members(font, side, group)
                .first()
                .map(|m| m.to_string())
                .ok_or_else(|| format!("no glyph has the {} kerning group `{group}`", side.name()))
        }
    }
}

/// Replaces `range` of the text with `items`.
fn edit(text: &mut EditText, range: Range<usize>, items: Vec<Item>) -> Result<(), String> {
    text.text.replace(range, items).map_err(|e| e.to_string())
}

fn string<'a>(p: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

fn flag(p: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("`{key}` must be true or false")),
    }
}

/// The engine's text commands, which the window runs on the live tab's text.
pub const ENGINE_TEXT: &[&str] = &[
    "editView.insertText",
    "editView.setText",
    "editView.getText",
    "editView.setCursor",
    "editView.moveCursor",
    "editView.delete",
    "edit.addPlaceholder",
    "editView.previousGlyph",
    "editView.nextGlyph",
    "editView.previousVisibleGlyph",
    "editView.nextVisibleGlyph",
    "editView.setWritingDirection",
    "kerning.setMode",
];

/// The engine tab id the window gives the text of its tab `tab` (0: no tab is live).
fn window_tab(tab: Option<u64>) -> String {
    format!("window:{}", tab.unwrap_or(0))
}

/// Before an engine text command that names no tab: the live tab's text, made to show the edited glyph, goes to the
/// engine under the window's tab id, which `params` gets, and Font View's list goes into a visible-glyph step. Returns
/// that tab id, for [`after_engine`]. A command that names its own `tab` works on the engine's text of that tab alone.
pub fn before_engine(app: &mut GlyphCraftApp, id: &str, params: &mut Value) -> Option<String> {
    if !ENGINE_TEXT.contains(&id) || params.get("tab").is_some_and(|t| !t.is_null()) {
        return None;
    }
    if id != "editView.getText"
        && let Ok(font) = app.session.font()
        && !super::shows_text(font, &app.view)
    {
        super::hold_shown_glyph(app);
    }
    let tab = window_tab(app.view.tabs.live());
    let map = params.as_object_mut()?;
    map.insert("tab".into(), json!(tab));
    if id.ends_with("VisibleGlyph") && !map.contains_key("listed") {
        let listed: Vec<&str> = app.models.font_view.rows.iter().map(|r| r.name.as_str()).collect();
        map.insert("listed".into(), json!(listed));
    }
    let state = &app.view.text;
    let session = TextSession { text: state.text.clone(), direction: state.direction, kerning: state.kerning, ..TextSession::default() };
    app.session.put_text_session(&tab, session).ok()?;
    Some(tab)
}

/// After the engine text command `id` ran on the window's tab `tab`: the engine's text comes back to the live tab when
/// the command succeeded, and the shown glyph follows its current glyph. The engine keeps no copy.
pub fn after_engine(app: &mut GlyphCraftApp, id: &str, tab: &str, ok: bool) {
    let Some(session) = app.session.take_text_session(tab) else { return };
    if !ok || id == "editView.getText" {
        return;
    }
    let state = &mut app.view.text;
    state.text = session.text;
    state.direction = session.direction;
    state.kerning = session.kerning;
    if id == "editView.setText" {
        state.fit_pending = true;
    }
    super::follow(app);
}
