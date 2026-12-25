//! The Text tool headless (`docs/spec/03b-edit-view-display.md` Text mode, `docs/spec/08-spacing-kerning.md` § 1.3
//! and § 3.4): `editView.pointer` turns clicks, drags, Shift-clicks and double-clicks on a tab's laid-out text into
//! cursor and selection changes, and drags the measurement line; `editView.key` types, deletes, moves the cursor by
//! writing direction, steps the current glyph and runs the spacing and kerning shortcuts on the glyphs at the cursor.
//! Both work on the tab's text session ([`crate::text_session`]); points are in `editView.layout`'s coordinates.

use std::sync::Arc;

use glyphcraft_model::{Font, MAX_COORDINATE, MAX_GLYPHS};
use glyphcraft_textlayout::edit_view::item_at;
use glyphcraft_textlayout::{Charmap, Direction, KerningMode, Layout, Text, kerning_master};
use glyphcraft_tools::{Key, Modifiers};
use serde_json::{Value, json};

use super::edit_view_layout::{apply_layers, chosen_master, item_layer, lay_out_tab};
use super::text::{no_tab, tab};
use super::*;
use crate::params::Params;
use crate::shortcuts::{Custom, Platform};
use crate::text_session::{SessionTextExt, Step, TextSession, WritingDirection};

/// Where the engine's commands say a shortcut works in text mode.
const TEXT_MODE: &str = "textMode";
/// What the ids of the kerning commands start with.
const KERNING: &str = "kerning.";
/// Most events one `editView.pointer` call takes.
const MAX_EVENTS: usize = 1_000;
/// Most modifier names one event lists.
const MAX_MODS: usize = 8;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "editView.pointer",
            "Text Tool Pointer",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), events: [{kind: \"down\" | \"drag\" | \"up\" | \"double\", x: number, y: number, mods?: [\"shift\" | \"alt\" | \"cmd\" | \"ctrl\"]}], measurementLine?: bool (whether the measurement line shows; default: whether Show Measurement Line is on), master?, width?, layers?, origin? (as editView.layout)} the Text tool's clicks on the tab's text, in order, at points in editView.layout's coordinates: a press puts the cursor at the nearest place (editView.hit's index), a drag after it selects from the press to the pointer, a release ends the drag, Shift with a press extends the selection from its far end; a double-click on a glyph puts the cursor before it, makes it the current glyph and asks to leave text mode. Cmd+Ctrl+Alt with a press or a drag, while the line shows, moves the measurement line to the pointer's height above the baseline of the line under it. A drag keeps its start in the tab between calls → {handled, cursor, selection: [start, end], current, mode: \"edit\" | null (leave text mode), measurementHeight: number | null}",
            has_doc,
            pointer
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.key",
            "Text Tool Key",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), key: key name (as ui.key spells it: a character, Left, Right, Up, Down, Return, Delete, Backspace, Tab, Escape, Space, Home, End), mods?: [\"shift\" | \"alt\" | \"cmd\" | \"ctrl\"], listed?: [names] (Shift+Home and Shift+End: the glyphs as Font View lists them; default the glyph order), master?, width?, layers? (as editView.layout)} one key pressed in text mode: a character or Space types it (Shift: upper case), Return a line break, Backspace and Delete delete, Cmd+A selects the whole text, Escape asks to leave text mode, Home and End step the current glyph (with Shift through `listed`). The arrows move the cursor along the line by writing direction (right to left: Left goes forward; top to bottom: Down does), across lines to the nearest place (Up and Down; columns with Left and Right), with Alt by word, with Cmd to the text's start or end; Shift extends the selection. An arrow, or Home or End with Cmd, Ctrl or Alt, that is a spacing or kerning shortcut of text mode (the user's own, else this platform's built-in one, as settings.listShortcuts gives it; on Windows and Linux cmd and ctrl are one key; Up and Down stand for Left and Right in top-to-bottom text) runs that command instead: a spacing key on the current glyph in its item's layer (off in locked kerning mode), a kerning key on the pair on the current glyph's left or right as the text shows it, in the master the line kerns that pair in (off without kerning). In a tab with lines of both directions (editView.setWritingDirection) the arrows keep the tab's direction and go through the text in its own order, and a kerning key takes the pair and the kerning direction of the run the current glyph stands in; between two runs there is no pair to kern. A character or Space with Cmd or Ctrl is not the Text tool's (`handled` false) → {handled, cursor, selection: [start, end], current, mode: \"edit\" | null, command: {id, params, result} | null}",
            has_doc,
            key
        ).on_showing_tab(no_tab),
    ]
}

/// What a pointer event is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Down,
    Drag,
    Up,
    Double,
}

struct Event {
    kind: Kind,
    x: f64,
    y: f64,
    mods: Modifiers,
}

/// `mods`: a list of modifier names.
fn modifiers(p: &Params, value: Option<&Value>) -> Result<Modifiers> {
    let Some(value) = value.filter(|v| !v.is_null()) else { return Ok(Modifiers::NONE) };
    let list = value
        .as_array()
        .filter(|l| l.len() <= MAX_MODS)
        .ok_or_else(|| p.bad(format!("`mods` must be a list of at most {MAX_MODS} modifier names")))?;
    let names: Vec<&str> = list.iter().map(|v| v.as_str().ok_or_else(|| p.bad("`mods` must be a list of modifier names"))).collect::<Result<_>>()?;
    Modifiers::from_names(names).map_err(|e| p.bad(e))
}

fn event(p: &Params, i: usize, value: &Value) -> Result<Event> {
    let o = value.as_object().ok_or_else(|| p.bad(format!("event {i} must be an object")))?;
    let kind = match o.get("kind").and_then(Value::as_str) {
        Some("down") => Kind::Down,
        Some("drag") => Kind::Drag,
        Some("up") => Kind::Up,
        Some("double") => Kind::Double,
        _ => return Err(p.bad(format!("event {i}: `kind` must be \"down\", \"drag\", \"up\" or \"double\""))),
    };
    let coordinate = |key: &str| {
        o.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).ok_or_else(|| p.bad(format!("event {i}: `{key}` must be a finite number")))
    };
    Ok(Event { kind, x: coordinate("x")?, y: coordinate("y")?, mods: modifiers(p, o.get("mods"))? })
}

fn pointer(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.pointer", v)?;
    let tab = tab(s, &p)?;
    let list = p.array("events")?;
    if list.len() > MAX_EVENTS {
        return Err(p.bad(format!("`events` holds at most {MAX_EVENTS} events")));
    }
    let events: Vec<Event> = list.iter().enumerate().map(|(i, e)| event(&p, i, e)).collect::<Result<_>>()?;
    let measurement_line = p.bool_or("measurementLine", s.view_switches().measurement_line)?;
    let laid = lay_out_tab(s, &p, &tab)?;
    let mut session = laid.session.clone();
    let mut leave = false;
    for ev in &events {
        let (x, y) = (ev.x + laid.shift.0, ev.y + laid.shift.1);
        leave |= pointer_event(&laid.layout, &mut session, ev, x, y, measurement_line);
    }
    let reply = reply(&session, true, leave, None);
    s.put_text_session(&tab, session).map_err(|e| p.bad(e.to_string()))?;
    Ok(reply)
}

/// One pointer event at the text point (x, y). Returns whether it asks to leave text mode.
fn pointer_event(layout: &Layout, session: &mut TextSession, ev: &Event, x: f64, y: f64, measurement_line: bool) -> bool {
    let m = ev.mods;
    if measurement_line && m.cmd && m.ctrl && m.alt && ev.kind != Kind::Double {
        session.drag = None;
        if ev.kind != Kind::Up {
            let base = layout.lines.get(layout.line_at(x, y)).map_or(0.0, |l| l.baseline);
            let height = (y - base).round().clamp(-MAX_COORDINATE, MAX_COORDINATE);
            if height.is_finite() {
                session.measurement_height = Some(height);
            }
        }
        return false;
    }
    let index = layout.hit(x, y);
    match ev.kind {
        Kind::Double => {
            session.drag = None;
            match item_at(layout, x, y) {
                Some(item) => {
                    session.text.set_cursor(item);
                    true
                }
                None => false,
            }
        }
        Kind::Down | Kind::Drag | Kind::Up => {
            let anchor = match (ev.kind, session.drag) {
                // Shift keeps the end of the selection away from the click.
                (Kind::Down, _) if m.shift => {
                    let selection = session.text.selection();
                    Some(if index < selection.start { selection.end } else { selection.start })
                }
                (Kind::Down, _) => Some(index),
                // A drag or release without a press on the text does nothing.
                (_, anchor) => anchor,
            };
            let Some(anchor) = anchor else { return false };
            session.drag = (ev.kind != Kind::Up).then_some(anchor);
            session.text.select(anchor, index);
            false
        }
    }
}

fn key(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.key", v)?;
    let tab = tab(s, &p)?;
    let name = p.str("key")?;
    let key = Key::parse(name).ok_or_else(|| p.bad(format!("`key` names no key: \"{}\"", name.chars().take(16).collect::<String>())))?;
    let m = modifiers(&p, p.get("mods"))?;
    let mut session = s.text_session(&tab).cloned().unwrap_or_default();
    let font = Arc::clone(&s.doc()?.font);
    let plain = !m.cmd && !m.ctrl && !m.alt;
    let (mut handled, mut leave, mut command) = (true, false, None);
    match key {
        Key::Char('a') if m.cmd && !m.ctrl && !m.alt && !m.shift => {
            let len = session.text.len();
            session.text.select(0, len);
        }
        Key::Char(_) | Key::Space if m.cmd || m.ctrl => handled = false,
        // Key names come in lower case, with Shift in the modifiers.
        Key::Char(c) => type_char(&font, &mut session, if m.shift { shifted(c) } else { c }).map_err(|e| p.bad(e))?,
        Key::Space => type_char(&font, &mut session, ' ').map_err(|e| p.bad(e))?,
        Key::Return if plain => type_char(&font, &mut session, '\n').map_err(|e| p.bad(e))?,
        Key::Backspace | Key::Delete if plain && !m.shift => session.delete(key == Key::Delete).map_err(|e| p.bad(e))?,
        Key::Escape if plain && !m.shift => leave = true,
        Key::Home | Key::End if plain => {
            let forward = key == Key::End;
            if m.shift {
                let names: Vec<&str> = match p.opt_strings("listed")? {
                    Some(names) if names.len() > MAX_GLYPHS => return Err(p.bad(format!("`listed` holds at most {MAX_GLYPHS} names"))),
                    Some(names) => names,
                    None => font.glyphs.iter().map(|g| g.name.as_str()).collect(),
                };
                session.step_listed(&font, &names, forward).map_err(|e| p.bad(e))?;
            } else {
                session.step_glyph(&font, forward).map_err(|e| p.bad(e))?;
            }
        }
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End => {
            let custom = Custom::of(s.settings());
            let direction = session.direction;
            match shortcut_key(direction, key).and_then(|k| text_mode_command(&custom, k, m)) {
                Some(id) => {
                    let master = chosen_master(s, &p, &font, &tab)?.id.clone();
                    // The items as the call shows them: `layers` picks the layer a key spaces or kerns in.
                    let mut shown = session.clone();
                    apply_layers(&p, &font, &mut shown.text)?;
                    // Only the laid-out lines say which run of a mixed line a glyph stands in.
                    let mixed = if session.bidi && id.starts_with(KERNING) { Some(lay_out_tab(s, &p, &tab)?.layout) } else { None };
                    let params = shortcut_params(&font, &master, &shown, mixed.as_ref(), id).map_err(|e| p.bad(e))?;
                    let result = s.execute(id, &params)?;
                    command = Some(json!({"id": id, "params": params, "result": result}));
                }
                // Home and End have no other use with Cmd, Ctrl or Alt.
                None if matches!(key, Key::Home | Key::End) => {}
                None if plain => match along_line(direction, key) {
                    Some(forward) => session.move_cursor(Step::Item, forward, m.shift),
                    None => {
                        let laid = lay_out_tab(s, &p, &tab)?;
                        if let Some(target) = across_lines(&laid.layout, &session.text, direction, key) {
                            let text = &mut session.text;
                            let (cursor, selection) = (text.cursor(), text.selection());
                            let anchor = if cursor == selection.start { selection.end } else { selection.start };
                            let target = target.min(text.len());
                            text.select(if m.shift { anchor } else { target }, target);
                        }
                    }
                },
                None if m.alt && !m.cmd && !m.ctrl => {
                    if let Some(forward) = along_line(direction, key) {
                        session.move_cursor(Step::Word, forward, m.shift);
                    }
                }
                None if m.cmd && !m.alt && !m.ctrl && along_line(direction, key).is_none() => {
                    session.move_cursor(Step::Text, next_line(key), m.shift);
                }
                None => {}
            }
        }
        Key::Return | Key::Backspace | Key::Delete | Key::Tab | Key::Escape => {}
    }
    let reply = reply(&session, handled, leave, command);
    s.put_text_session(&tab, session).map_err(|e| p.bad(e.to_string()))?;
    Ok(reply)
}

/// The session after a Text tool event, as `editView.pointer` and `editView.key` answer.
fn reply(session: &TextSession, handled: bool, leave: bool, command: Option<Value>) -> Value {
    let selection = session.text.selection();
    let skipped = command.as_ref().and_then(|c| c.pointer("/result/skipped")).cloned();
    let mut out = json!({
        "handled": handled,
        "cursor": session.text.cursor(),
        "selection": [selection.start, selection.end],
        "current": session.text.current_glyph(),
        "mode": leave.then_some("edit"),
        "measurementHeight": session.measurement_height,
        "command": command,
    });
    // What the key's command skipped is listed at the top, where notices read it.
    if let (Some(skipped), Some(o)) = (skipped, out.as_object_mut()) {
        o.insert("skipped".into(), skipped);
    }
    out
}

/// `c` as Shift types it: its upper-case letter, or `c` itself when that takes more than one character (`ß`).
fn shifted(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// Types `c` at the cursor, in place of the selection.
fn type_char(font: &Font, session: &mut TextSession, c: char) -> std::result::Result<(), String> {
    session.insert(vec![Charmap::new(font).item(c)], None, None)
}

/// The key a spacing or kerning shortcut is written with when `key` is pressed in `direction`: in top-to-bottom text
/// Up stands for Left and Down for Right, as the top sidebearing stands for the left one. `None` for an arrow across
/// the line, which has no such shortcut. Home and End are the same in every direction.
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
pub(crate) fn text_mode_command(custom: &Custom, key: Key, mods: Modifiers) -> Option<&'static str> {
    // Off macOS Cmd and Ctrl are one key.
    let held = |m: Modifiers| if Platform::here() == Platform::Mac { m } else { Modifiers { cmd: m.cmd || m.ctrl, ctrl: false, ..m } };
    let shortcut = |c: &CommandSpec| custom.shortcut(c.id, c.shortcut).as_deref().and_then(parse_shortcut);
    let runs = |c: &CommandSpec| c.when == Some(TEXT_MODE) && shortcut(c).is_some_and(|(k, m)| k == key && held(m) == held(mods));
    let own = command_specs().iter().find(|c| runs(c) && custom.get(c.id).is_some());
    own.or_else(|| command_specs().iter().find(|c| runs(c))).map(|c| c.id)
}

/// A shortcut such as `Cmd+Ctrl+Shift+Left` as a key and its modifiers.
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

/// Whether an arrow key moves forward in the text along the line in `direction` (right to left: Left steps forward;
/// top to bottom: Down does), backward, or neither (it moves across lines).
fn along_line(direction: WritingDirection, key: Key) -> Option<bool> {
    match (direction, key) {
        (WritingDirection::Ltr, Key::Left) | (WritingDirection::Rtl, Key::Right) | (WritingDirection::Ttb, Key::Up) => Some(false),
        (WritingDirection::Ltr, Key::Right) | (WritingDirection::Rtl, Key::Left) | (WritingDirection::Ttb, Key::Down) => Some(true),
        _ => None,
    }
}

/// Whether an arrow across the line goes forward in the text: lines follow downwards, columns leftwards.
fn next_line(key: Key) -> bool {
    matches!(key, Key::Down | Key::Left)
}

/// The cursor place on the next line (`Down`; in vertical text the next column, `Left`) or the previous one nearest
/// to the cursor along the line. Past the last line: the end of the text; before the first: its start.
fn across_lines(layout: &Layout, text: &Text, direction: WritingDirection, key: Key) -> Option<usize> {
    let cursor = text.cursor();
    let line = match layout.placed.get(cursor) {
        Some(p) => p.line,
        None => layout.lines.len().checked_sub(1)?,
    };
    let next = next_line(key);
    let target = if next { line.checked_add(1).filter(|l| *l < layout.lines.len()) } else { line.checked_sub(1) };
    let Some(to) = target.and_then(|l| layout.lines.get(l)) else { return Some(if next { text.len() } else { 0 }) };
    let (x, y) = layout.caret(cursor);
    Some(match direction {
        WritingDirection::Ttb => layout.hit(to.baseline, y),
        // Half a line above the line's lower edge, where `hit` finds that line.
        WritingDirection::Ltr | WritingDirection::Rtl => layout.hit(x, to.baseline + layout.ascender - 0.5 * layout.line_height),
    })
}

/// The parameters of the spacing or kerning shortcut `id` in text mode. A spacing key acts on the current glyph in
/// its item's layer; it is off in locked kerning mode. A kerning key acts on the pair on the current glyph's left
/// (`…Left`) or right (`…Right`) as the text shows it, so in right-to-left text the left pair is the current glyph and
/// the one after it; it is off in no-kerning mode. The pair is kerned in the master the line kerns it in. `mixed` is the
/// tab's layout when lines of both directions are on: the pair and its direction are then those of the current glyph's
/// run.
fn shortcut_params(font: &Font, master: &str, session: &TextSession, mixed: Option<&Layout>, id: &str) -> std::result::Result<Value, String> {
    let kerning = id.starts_with(KERNING);
    match (kerning, session.kerning) {
        (true, KerningMode::None) => return Err("the kerning keys are off in the no-kerning mode".into()),
        (false, KerningMode::Locked) => return Err("the spacing keys are off in the locked kerning mode".into()),
        _ => {}
    }
    let text = &session.text;
    if kerning {
        let current = text.edited_index().ok_or("the text has no current glyph")?;
        let direction = mixed.map_or(session.direction.layout(), |l| l.run_direction(current));
        let first = if id.contains("Left") != (direction == Direction::Rtl) { current.checked_sub(1) } else { Some(current) };
        let pair = first.and_then(|first| Some((first, first.checked_add(1)?)));
        let glyphs = pair.and_then(|(first, second)| text.item_glyph(first).zip(text.item_glyph(second)));
        let (Some((first, second)), Some((left, right))) = (pair, glyphs) else {
            return Err("a kerning key needs a glyph on each side of the pair".into());
        };
        if mixed.is_some_and(|l| !l.same_run(first, second)) {
            return Err("the glyphs on that side of the current glyph run in different directions, which do not kern".into());
        }
        let master = kerning_master(font, master, text, None, first, second).ok_or("the font has no master")?;
        return Ok(json!({"left": left, "right": right, "master": master.id, "direction": direction.name()}));
    }
    let name = text.current_glyph().ok_or("the text has no current glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| format!("there is no glyph `{name}`"))?;
    let own = text.edited_index().and_then(|i| text.layer_of(i, name));
    let layer = item_layer(glyph, own, master).map_or_else(|| master.to_string(), |l| l.id.clone());
    let mut params = json!({"glyphs": [name], "layer": layer});
    if session.direction == WritingDirection::Ttb
        && let Some(m) = params.as_object_mut()
    {
        m.insert("vertical".into(), json!(true));
    }
    Ok(params)
}
