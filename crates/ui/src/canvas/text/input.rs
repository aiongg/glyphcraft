//! The Text tool's input, run in `drain`: a click places the cursor, a drag selects, Shift with a click extends the
//! selection, a double-click on a glyph edits it; letters type, the deletes delete, the arrows move the cursor (with
//! Alt by word, with Cmd across the line to the text's start and end), and the spacing and kerning shortcuts (`when = textMode`) act on the glyphs at the cursor.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::cmd::CommandSpec;
use glyphcraft_engine::command_specs;
use glyphcraft_engine::shortcuts::{Custom, Platform};
use glyphcraft_textlayout::{KerningMode, Layout};
use glyphcraft_tools::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};
use serde_json::{Value, json};

use super::WritingDirection;
use crate::app::models::text as model;
use crate::app::{GlyphCraftApp, Msg};
use crate::canvas::tools::ToolInput;

/// Where the engine's commands say a shortcut works in text mode.
pub const TEXT_MODE: &str = "textMode";

/// Hands one event to text mode. Returns the errors, in order.
pub fn input(app: &mut GlyphCraftApp, input: ToolInput) -> Vec<String> {
    let result = match input {
        ToolInput::Pointer(ev) => pointer(app, ev),
        ToolInput::Key(ev) => key(app, ev),
        ToolInput::Modifiers(_) => Ok(()),
    };
    result.err().into_iter().collect()
}

/// Whether text mode takes the key: every key but a character or Space with Cmd or Ctrl (the app's shortcuts),
/// Cmd+A aside, which selects the whole text.
pub fn takes_key(ev: &KeyEvent) -> bool {
    let m = ev.mods;
    match ev.key {
        Key::Char('a') if m.cmd && !m.ctrl && !m.alt && !m.shift => true,
        Key::Char(_) | Key::Space => !(m.cmd || m.ctrl),
        _ => true,
    }
}

/// Escape in edit mode that no tool took: back to text mode, the cursor before the edited glyph. In the window with
/// places it is that of the drawing tools ([`crate::places::edit::drawing::escape`]).
pub fn escape_to_text(app: &mut GlyphCraftApp, ev: &KeyEvent) -> Option<Result<(), String>> {
    let m = ev.mods;
    if !ev.pressed || ev.key != Key::Escape || m.cmd || m.ctrl || m.alt || m.shift || super::text_mode(&app.view) {
        return None;
    }
    if app.places.is_some() {
        return Some(crate::places::edit::drawing::escape(app));
    }
    Some(shell(app, "editView.toggleTextMode", json!({"mode": "text"})))
}

fn shell(app: &mut GlyphCraftApp, id: &str, params: Value) -> Result<(), String> {
    app.apply_msg(Msg::Shell(CommandRef::with_params(id, params)))
}

/// Runs the engine's text command `id` on the live tab's text (`commands::before_engine`).
fn engine(app: &mut GlyphCraftApp, id: &str, params: Value) -> Result<(), String> {
    app.apply_msg(Msg::run(id, params))
}

/// The layout of the text as it is now: the projected one while nothing changed since, else a fresh one.
fn layout(app: &mut GlyphCraftApp) -> Option<Arc<Layout>> {
    let current = model::key(&app.session, &app.view);
    match (&app.models.text.layout, &app.models.text.key) {
        (Some(layout), Some(key)) if current.as_ref() == Some(key) => Some(layout.clone()),
        _ => {
            let shaper = app.models.text.shaper.for_preview(super::features::preview(&app.session, &app.view.text.features));
            model::layout(&mut app.session, &app.view, &shaper)
        }
    }
}

fn pointer(app: &mut GlyphCraftApp, ev: PointerEvent) -> Result<(), String> {
    if ev.kind == PointerKind::Move || !app.models.text.shown {
        return Ok(());
    }
    let Some(layout) = layout(app) else { return Ok(()) };
    // The event is in the font units of the glyph the canvas drew as edited; the text point is where that glyph sat.
    let [ox, oy] = app.models.text.origin;
    let (x, y) = (ev.pos.x + ox, ev.pos.y + oy);
    if let Some(result) = measurement_pointer(app, &layout, &ev, x, y) {
        app.view.text.drag = None;
        return result;
    }
    let index = layout.hit(x, y);
    let text = &app.view.text.text;
    match ev.kind {
        PointerKind::DoubleClick => {
            app.view.text.drag = None;
            if let Some(item) = model::item_at(&layout, x, y) {
                engine(app, "editView.setCursor", json!({"index": item}))?;
                // Leaving text mode makes the Select tool active, as Escape does.
                shell(app, "editView.toggleTextMode", json!({"mode": "edit"}))?;
            }
            Ok(())
        }
        PointerKind::Down | PointerKind::Drag | PointerKind::Up => {
            let anchor = match (ev.kind, app.view.text.drag) {
                // Shift keeps the end of the selection away from the click.
                (PointerKind::Down, _) if ev.mods.shift => {
                    let s = text.selection();
                    Some(if index < s.start { s.end } else { s.start })
                }
                (PointerKind::Down, _) => Some(index),
                // A drag or release without a press on the text gives `None`.
                (_, anchor) => anchor,
            };
            let Some(anchor) = anchor else { return Ok(()) };
            let changed = text.selection() != (anchor.min(index)..anchor.max(index)) || text.cursor() != index;
            app.view.text.drag = (ev.kind != PointerKind::Up).then_some(anchor);
            if changed { engine(app, "editView.setCursor", json!({"index": index, "anchor": anchor})) } else { Ok(()) }
        }
        PointerKind::Move => Ok(()),
    }
}

/// Cmd+Ctrl+Alt with a press or a drag, while the measurement line shows: moves the line to the pointer's height
/// above the baseline of the line under it. (x, y) is in text coordinates. `None` when the event is not the line's.
fn measurement_pointer(app: &mut GlyphCraftApp, layout: &Layout, ev: &PointerEvent, x: f64, y: f64) -> Option<Result<(), String>> {
    let m = ev.mods;
    if !(m.cmd && m.ctrl && m.alt) || app.models.text.measurement.is_none() {
        return None;
    }
    match ev.kind {
        PointerKind::Down | PointerKind::Drag => {}
        PointerKind::Up => return Some(Ok(())),
        PointerKind::DoubleClick | PointerKind::Move => return None,
    }
    let line = layout.placed.get(layout.hit(x, y)).or(layout.placed.last()).map_or(0, |p| p.line);
    let base = layout.lines.get(line).map_or(0.0, |l| l.baseline);
    let height = (y - base).round().clamp(-glyphcraft_engine::model::MAX_COORDINATE, glyphcraft_engine::model::MAX_COORDINATE);
    if !height.is_finite() {
        return Some(Ok(()));
    }
    Some(shell(app, "view.setMeasurementLineHeight", json!({"y": height})))
}

/// A key in text mode: the Text tool's keys (`docs/spec/08` § 1.3 and § 3.4). Releases do nothing.
fn key(app: &mut GlyphCraftApp, ev: KeyEvent) -> Result<(), String> {
    if !ev.pressed {
        return Ok(());
    }
    let m = ev.mods;
    let plain = !m.cmd && !m.ctrl && !m.alt;
    match ev.key {
        Key::Char('a') if m.cmd && !m.ctrl && !m.alt && !m.shift => select_all(app),
        Key::Char(_) | Key::Space if m.cmd || m.ctrl => Ok(()),
        Key::Char(c) => {
            // The tools keep letters in lower case, with Shift in the modifiers.
            let c = if m.shift { c.to_ascii_uppercase() } else { c };
            type_chars(app, &c.to_string())
        }
        Key::Space => type_chars(app, " "),
        Key::Return if plain => type_chars(app, "\n"),
        Key::Backspace | Key::Delete if plain && !m.shift => delete(app, ev.key == Key::Delete),
        Key::Escape if plain && !m.shift => shell(app, "editView.toggleTextMode", json!({"mode": "edit"})),
        Key::Home | Key::End if plain => {
            let id = match (ev.key == Key::End, m.shift) {
                (false, false) => "editView.previousGlyph",
                (true, false) => "editView.nextGlyph",
                (false, true) => "editView.previousVisibleGlyph",
                (true, true) => "editView.nextVisibleGlyph",
            };
            engine(app, id, json!({}))
        }
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End => {
            let custom = app.catalog.custom();
            let id = shortcut_key(app.view.text.direction, ev.key).and_then(|key| text_mode_command(custom, key, m));
            match id {
                Some(id) => shortcut(app, id),
                // Home and End have no other use with Cmd, Ctrl or Alt.
                None if matches!(ev.key, Key::Home | Key::End) => Ok(()),
                None if plain => move_cursor(app, ev.key, m.shift),
                None if m.alt && !m.cmd && !m.ctrl => move_by_word(app, ev.key, m.shift),
                None if m.cmd && !m.alt && !m.ctrl && along_line(app.view.text.direction, ev.key).is_none() => {
                    to_text_end(app, next_line(ev.key), m.shift)
                }
                None => Ok(()),
            }
        }
        Key::Return | Key::Backspace | Key::Delete | Key::Tab | Key::Escape => Ok(()),
    }
}

/// The key a spacing or kerning shortcut is written with when `key` is pressed in `direction`: in top-to-bottom text Up
/// stands for Left and Down for Right, as the top sidebearing stands for the left one. `None` for an arrow across the
/// line, which has no such shortcut. Home and End are the same in every direction.
fn shortcut_key(direction: WritingDirection, key: Key) -> Option<Key> {
    match (direction, key) {
        (WritingDirection::Ttb, Key::Up) => Some(Key::Left),
        (WritingDirection::Ttb, Key::Down) => Some(Key::Right),
        (WritingDirection::Ttb, Key::Left | Key::Right) => None,
        (_, key) => Some(key),
    }
}

/// The engine command whose text-mode shortcut (the user's own, else its built-in one) is `key` with `mods`; one
/// of the user's own comes before a built-in one.
pub fn text_mode_command(custom: &Custom, key: Key, mods: Modifiers) -> Option<&'static str> {
    // Off macOS Cmd and Ctrl are one key.
    let held = |m: Modifiers| if Platform::here() == Platform::Mac { m } else { Modifiers { cmd: m.cmd || m.ctrl, ctrl: false, ..m } };
    let shortcut = |c: &CommandSpec| custom.shortcut(c.id, c.shortcut).as_deref().and_then(parse_shortcut);
    let runs = |c: &CommandSpec| c.when == Some(TEXT_MODE) && shortcut(c).is_some_and(|(k, m)| k == key && held(m) == held(mods));
    let own = command_specs().iter().find(|c| runs(c) && custom.get(c.id).is_some());
    own.or_else(|| command_specs().iter().find(|c| runs(c))).map(|c| c.id)
}

/// Whether an arrow to the side, Home or End runs the text-mode command `id` with Cmd, Ctrl or Alt: it may have another
/// key, or share its key with a command that comes first.
pub fn on_line_key(custom: &Custom, id: &str) -> bool {
    let key = glyphcraft_engine::find_command(id).and_then(|spec| custom.shortcut(spec.id, spec.shortcut)).as_deref().and_then(parse_shortcut);
    let line = |key: Key| matches!(key, Key::Left | Key::Right | Key::Home | Key::End);
    key.is_some_and(|(k, m)| line(k) && (m.cmd || m.ctrl || m.alt) && text_mode_command(custom, k, m) == Some(id))
}

/// The command `id` when it is one of the spacing and kerning shortcuts of text mode, which [`shortcut`] runs.
pub fn side_shortcut(id: &str) -> Option<&'static str> {
    let spec = glyphcraft_engine::find_command(id)?;
    let side = spec.id.starts_with("spacing.") || spec.id.starts_with("kerning.");
    (side && spec.when == Some(TEXT_MODE)).then_some(spec.id)
}

/// A shortcut such as `Cmd+Ctrl+Shift+Left` as a key of the tools and its modifiers.
fn parse_shortcut(text: &str) -> Option<(Key, Modifiers)> {
    let mut mods = Modifiers::NONE;
    let mut key = None;
    for part in text.split('+') {
        match part {
            "Cmd" => mods.cmd = true,
            "Ctrl" => mods.ctrl = true,
            "Alt" | "Option" => mods.alt = true,
            "Shift" => mods.shift = true,
            other => key = Some(Key::parse(other)?),
        }
    }
    Some((key?, mods))
}

/// Types `chars` at the cursor, in place of the selection.
pub fn type_chars(app: &mut GlyphCraftApp, chars: &str) -> Result<(), String> {
    if chars.is_empty() {
        return Ok(());
    }
    engine(app, "editView.insertText", json!({"chars": chars}))
}

/// Backspace (`forward` false) or Delete: removes the selection, else the item before or after the cursor.
fn delete(app: &mut GlyphCraftApp, forward: bool) -> Result<(), String> {
    engine(app, "editView.delete", json!({"forward": forward}))
}

fn select_all(app: &mut GlyphCraftApp) -> Result<(), String> {
    let len = app.view.text.text.len();
    engine(app, "editView.setCursor", json!({"index": len, "anchor": 0}))
}

/// Whether an arrow key moves forward in the text along the line in `direction` (right to left: Left steps forward;
/// top to bottom: Down does), backward, or neither (it moves across lines).
fn along_line(direction: WritingDirection, key: Key) -> Option<bool> {
    match (direction, key) {
        (WritingDirection::Ltr, Key::Left) | (WritingDirection::Rtl, Key::Right) | (WritingDirection::Ttb, Key::Up) => Some(false),
        (WritingDirection::Ltr, Key::Right) | (WritingDirection::Rtl, Key::Left) | (WritingDirection::Ttb, Key::Down) => Some(true),
        _ => None,
    }
}

/// Alt with an arrow along the line: the cursor moves to the end of the word after it or the start of the word
/// before it (`editView.moveCursor`). Alt with an arrow across lines does nothing.
fn move_by_word(app: &mut GlyphCraftApp, key: Key, extend: bool) -> Result<(), String> {
    let Some(forward) = along_line(app.view.text.direction, key) else { return Ok(()) };
    engine(app, "editView.moveCursor", json!({"by": "word", "forward": forward, "extend": extend}))
}

/// Cmd with an arrow across the line (Up and Down; in top-to-bottom text Right and Left): the cursor to the start (`end`
/// false) or the end of the text. With Shift the selection runs from where it was anchored to there.
fn to_text_end(app: &mut GlyphCraftApp, end: bool, extend: bool) -> Result<(), String> {
    engine(app, "editView.moveCursor", json!({"by": "text", "forward": end, "extend": extend}))
}

/// An arrow key: along the line in the writing direction (right to left: Left steps forward in the text), or to the
/// nearest place on the line before or after. Without Shift a selection collapses to its end on the arrow's side;
/// with Shift the selection follows the cursor.
fn move_cursor(app: &mut GlyphCraftApp, key: Key, extend: bool) -> Result<(), String> {
    if let Some(forward) = along_line(app.view.text.direction, key) {
        return engine(app, "editView.moveCursor", json!({"by": "item", "forward": forward, "extend": extend}));
    }
    let state = &app.view.text;
    let (cursor, len, selection) = (state.text.cursor(), state.text.len(), state.text.selection());
    let anchor = if cursor == selection.start { selection.end } else { selection.start };
    let Some(target) = across_lines(app, key).map(|at| at.min(len)) else { return Ok(()) };
    let anchor = if extend { anchor } else { target };
    engine(app, "editView.setCursor", json!({"index": target, "anchor": anchor}))
}

/// Whether an arrow across the line goes forward in the text: lines follow downwards, columns leftwards.
fn next_line(key: Key) -> bool {
    matches!(key, Key::Down | Key::Left)
}

/// The cursor place on the next line (`Down`; in vertical text the next column, `Left`) or the previous one nearest
/// to the cursor along the line. Past the last line: the end of the text; before the first: its start.
fn across_lines(app: &mut GlyphCraftApp, key: Key) -> Option<usize> {
    let layout = layout(app)?;
    let state = &app.view.text;
    let cursor = state.text.cursor();
    let line = match layout.placed.get(cursor) {
        Some(p) => p.line,
        None => layout.lines.len().checked_sub(1)?,
    };
    let next = next_line(key);
    let target = if next { line.checked_add(1).filter(|l| *l < layout.lines.len()) } else { line.checked_sub(1) };
    let Some(to) = target.and_then(|l| layout.lines.get(l)) else { return Some(if next { state.text.len() } else { 0 }) };
    let (x, y) = layout.caret(cursor);
    Some(match state.direction {
        WritingDirection::Ttb => layout.hit(to.baseline, y),
        // Half a line above the line's lower edge, where `hit` finds that line.
        WritingDirection::Ltr | WritingDirection::Rtl => layout.hit(x, to.baseline + layout.ascender - 0.5 * layout.line_height),
    })
}

/// A spacing or kerning shortcut in text mode. A spacing key acts on the current glyph in its shown layer; it is off
/// in locked kerning mode. A kerning key acts on the pair on the current glyph's left (`…Left`) or right (`…Right`)
/// as the text shows it, so in right-to-left text the left pair is the current glyph and the one after it, and in
/// top-to-bottom text the glyph above and the current one; it is off in no-kerning mode. The pair is kerned in the
/// master the line kerns it in ([`super::EditText::pair_master`]).
pub fn shortcut(app: &mut GlyphCraftApp, id: &'static str) -> Result<(), String> {
    let state = &app.view.text;
    let font = app.session.font().map_err(|e| e.to_string())?;
    let kerning = id.starts_with("kerning.");
    match (kerning, state.kerning) {
        (true, KerningMode::None) => return Err("The kerning keys are off in the no-kerning mode".into()),
        (false, KerningMode::Locked) => return Err("The spacing keys are off in the locked kerning mode".into()),
        _ => {}
    }
    let params = if kerning {
        let current = state.edited_index().ok_or("the edit view has no current glyph")?;
        let rtl = state.direction == WritingDirection::Rtl;
        let first = if id.contains("Left") != rtl { current.checked_sub(1) } else { Some(current) };
        let pair = first.and_then(|first| Some((first, first.checked_add(1)?)));
        let glyphs = pair.and_then(|(first, second)| state.item_glyph(first).zip(state.item_glyph(second)));
        let (Some((first, second)), Some((left, right))) = (pair, glyphs) else {
            return Err("A kerning key needs a glyph on each side of the pair".into());
        };
        let master = state.pair_master(font, &app.view.layers, first, second).ok_or("the font has no master")?;
        json!({"left": left, "right": right, "master": master.id, "direction": state.direction.layout().name()})
    } else {
        let name = state.current().ok_or("the edit view has no current glyph")?;
        let glyph = font.glyph(name).ok_or_else(|| format!("there is no glyph `{name}`"))?;
        let layer = crate::shell::masters::shown_layer(font, &app.view.layers, glyph)
            .map(|l| l.id.clone())
            .or_else(|| crate::canvas::tools::active_master(font, &app.view).map(|m| m.id.clone()))
            .ok_or("the font has no master")?;
        let mut params = json!({"glyphs": [name], "layer": layer});
        if state.direction == WritingDirection::Ttb
            && let Some(m) = params.as_object_mut()
        {
            m.insert("vertical".into(), json!(true));
        }
        params
    };
    app.apply_msg(Msg::run(id, params))
}
