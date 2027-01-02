//! 23.2.4 Missing Glyphs: what the font lacks for the entry that is selected in the sidebar. All of it comes in but what is
//! clicked away. Below stand the glyphs of the font that still have to be drawn for that entry.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::dialog::rows_apart;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::message::{self, Tone};
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, Value, gap, json, ours, size};
use glyphcraft_widgets::blocks::{Cell, CellGrid, Count, Drawn, GlyphState, grouped, headline};
use glyphcraft_widgets::form;

use super::{bring_in, names, path, shown, sidebar_sets};

const COMMAND: &str = "fontView.generateMissingGlyphs";
/// More than these are not tried on a copy of the font: that would take long, and a block of so many characters is not one of
/// letters built from others.
const TRIED: usize = 5_000;

#[derive(Default)]
pub struct Missing {
    /// What a list was last asked for.
    asked: Option<Of>,
    found: Rc<RefCell<Found>>,
}

/// The font, its state and the entry of the sidebar.
type Of = (u64, u64, String);

#[derive(Default)]
struct Found {
    /// What it was worked out for; `None` until the first answer.
    of: Option<Of>,
    /// The name of the entry.
    label: String,
    /// How many glyphs the entry has, at least 1.
    expected: u64,
    cells: CellGrid,
    /// What the font has for the entry and still has to be drawn.
    empty: CellGrid,
    /// How many of the entry are drawn.
    drawn: u64,
    /// The accents and other parts that come in with them because glyphs are built from them. The entry doesn't expect them.
    parts: HashSet<String>,
    /// A copy of the font with all of them added, for their pictures.
    copy: Option<Session>,
    letters: Letters,
    problem: Option<String>,
}

/// The language, script, block or character set that is selected in the sidebar.
fn language<'a>(cx: &Cx<'a>) -> Option<&'a String> {
    cx.stand.overview.entries.first().filter(|entry| entry.starts_with("languages/"))
}

/// The name of the entry `wanted` among `entries` and what lies under them.
fn label(entries: &[Value], wanted: &str) -> Option<String> {
    entries.iter().find_map(|entry| {
        let own = path(entry);
        if own == wanted {
            return entry.get("label").and_then(Value::as_str).map(str::to_owned);
        }
        let under = wanted.strip_prefix(&own).is_some_and(|rest| rest.starts_with('/'));
        entry.get("children").and_then(Value::as_array).filter(|_| under).and_then(|children| label(children, wanted))
    })
}

/// The font with everything added that `entry` needs, the names of what was built from components, and those of the parts that
/// came in for it.
fn tried(session: &Session, entry: &str) -> Result<(Session, HashSet<String>, Vec<String>), EngineError> {
    let mut copy = Session::from(session.detached()?.session());
    let answer = copy.execute(COMMAND, &json!({ "entry": entry }))?;
    Ok((copy, names(&answer, "composed").into_iter().collect(), names(&answer, "parts")))
}

impl Found {
    fn read(session: &mut Session, entry: &str) -> Result<Found, EngineError> {
        let answer = session.query("fontView.listMissingGlyphs", &json!({ "entry": entry }))?;
        let label = label(&sidebar_sets(session)?, entry).unwrap_or_default();
        let mut missing = names(&answer, "missing");
        // Without a copy the glyphs stand there without a word about what becomes of them; adding them says what is wrong.
        let tried = if (1..=TRIED).contains(&missing.len()) { tried(session, entry).ok() } else { None };
        let (copy, composed, mut parts) = tried.map_or((None, None, Vec::new()), |(copy, composed, parts)| (Some(copy), Some(composed), parts));
        parts.retain(|part| !missing.contains(part));
        missing.extend(parts.iter().cloned());
        let data = session.glyph_data()?;
        let cell = |name: String| {
            let code = data.lookup(&name, &[]).unicode.map(|unicode| unicode.value);
            let state = composed.as_ref().map(|built| if built.contains(&name) { GlyphState::FromComponents } else { GlyphState::Empty });
            Cell { letter: shown(&data, code.and_then(char::from_u32)), name, code, state }
        };
        let cells = CellGrid::new(missing.into_iter().map(&cell).collect());
        let empty = names(&answer, "toDraw").into_iter().map(|name| Cell { state: None, ..cell(name) });
        let empty = CellGrid::new(empty.collect()).still().fitted();
        let expected = answer.get("expected").and_then(Value::as_u64).unwrap_or_default().max(1);
        let drawn = answer.get("present").and_then(Value::as_u64).unwrap_or_default();
        Ok(Found { label, expected, cells, empty, drawn, parts: parts.into_iter().collect(), copy, ..Found::default() })
    }
}

impl Missing {
    /// Has the list worked out again when the font or the entry is another.
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some((doc, entry)) = cx.doc().zip(language(cx)) else { return };
        let of = (doc.id, doc.revision, entry.clone());
        if self.asked.as_ref() == Some(&of) {
            return;
        }
        self.asked = Some(of.clone());
        let found = Rc::clone(&self.found);
        cx.work(move |session, _, _| {
            let next = Found::read(session, &of.2).unwrap_or_else(|e| Found { problem: Some(plain(&e)), ..Found::default() });
            *found.borrow_mut() = Found { of: Some(of), ..next };
            None
        });
        ui.ctx().request_repaint();
    }
}

impl Part for Missing {
    fn room(&self) -> Room {
        Room::Size([520.0, size::control() + rows_apart() + size::LISTED])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if language(cx).is_none() {
            if message::strip(ui, Tone::Plain, "No glyph set selected", Some("Add Glyph Sets…")) && fresh(ui) {
                cx.close("23.2.4");
                cx.open("23.2.3");
            }
            return;
        }
        self.look(ui, cx);
        let mut found = self.found.borrow_mut();
        let Found { of, label, expected, cells, empty, drawn, copy, letters, problem, .. } = &mut *found;
        if let Some(problem) = problem {
            form::warn(ui, problem);
            return;
        }
        let count = match (of, cells.len() as u64) {
            (None, _) => Count::None,
            (_, 0) => Count::Of(*drawn, *expected),
            (_, missing) => Count::Number(missing),
        };
        headline(ui, ours(label.as_str()), &count);
        let doc = copy.as_ref().and_then(|copy| copy.active());
        if !cells.is_empty() {
            let shapes = doc.zip(cx.master()).map(|(doc, master)| Drawn { letters, doc, master });
            if empty.is_empty() {
                cells.show(ui, shapes);
            } else {
                // The list leaves room under it for what has to be drawn: the heading To Draw with two rows of cells.
                let to_draw = 32.0 + 2.0 * (size::CELL + gap::xs()) + 3.0 * gap::s();
                let height = form::room_for_above(ui, to_draw, size::LISTED);
                ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| cells.show(ui, shapes));
            }
        }
        if !empty.is_empty() {
            headline(ui, "To draw", &Count::Number(empty.len() as u64));
            ui.push_id("empty", |ui| empty.show(ui, None));
        }
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Add" || language(cx).is_some() && self.found.borrow().cells.count() > 0
    }

    /// The button says how many come in.
    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        let count = self.found.borrow().cells.count();
        (button == "Add" && count > 0).then(|| glyphcraft_kit::fill!("Add {count}", count = grouped(count as u64)))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Add" {
            return true;
        }
        let found = self.found.borrow();
        let Some((.., entry)) = found.of.as_ref().filter(|_| found.cells.count() > 0) else { return false };
        // A part comes in by itself with what is built from it.
        let chosen = found.cells.chosen().map(|cell| cell.name.as_str());
        let glyphs: Vec<&str> = chosen.filter(|name| !found.parts.contains(*name)).collect();
        bring_in(cx, COMMAND, json!({ "entry": entry, "glyphs": glyphs }));
        true
    }
}
