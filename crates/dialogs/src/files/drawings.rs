//! Drawings and pictures from files: File › Import › Outlines…, Glyph › Add Image…, and 23.5.10, the question about files
//! that are named after no glyph.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::{Cx, FilePick, Part, Room, RowDef, RowState, Ui, Value, json, size};
use glyphcraft_widgets::blocks::{Cell, CellGrid, Drawn};
use glyphcraft_widgets::files_in::{self, bring_in};

pub const IMPORT: RowDef = RowDef::new("file.import.outlines", import).when(|cx| if cx.font().is_some() { RowState::ON } else { RowState::OFF });
pub const ADD_IMAGE: RowDef = RowDef::new("glyph.add-image", add_image).when(|cx| if cx.font().is_some() { RowState::ON } else { RowState::OFF });

fn import(cx: &Cx<'_>) {
    let pick =
        FilePick { title: "Import Outlines".to_owned(), kinds: vec![("Drawings".to_owned(), vec!["svg", "pdf", "eps"])], ..FilePick::default() };
    cx.pick_files(pick, |cx, files| files_in::outlines(cx, files, None));
}

/// One picture goes to the letter in hand; several go to the glyphs they are named after.
fn add_image(cx: &Cx<'_>) {
    let kinds = vec![("Pictures".to_owned(), vec!["png", "jpg", "jpeg", "tif", "tiff", "psd", "pdf", "svg"])];
    cx.pick_files(FilePick { title: "Add Image".to_owned(), kinds, ..FilePick::default() }, |cx, files| {
        let letter = cx.letter().zip(cx.layer()).map(|(letter, layer)| (letter.to_owned(), layer.to_owned()));
        files_in::pictures(cx, files, letter);
    });
}

#[derive(Default)]
pub struct NoGlyph {
    /// The drawings were asked for.
    asked: bool,
    seen: Rc<RefCell<Option<Seen>>>,
}

/// A copy of the font with the files brought in, to show what they hold.
struct Seen {
    cells: CellGrid,
    copy: Option<Session>,
    letters: Letters,
}

/// Brings the files into a copy of the font; one that can't be read stands there by its name alone.
fn try_out(session: &Session, params: &Value, names: &[String]) -> Seen {
    let mut params = params.clone();
    if let Some(map) = params.as_object_mut() {
        map.insert("onMissingGlyph".to_owned(), json!("add"));
    }
    let tried = session.detached().ok().and_then(|detached| {
        let mut copy = Session::from(detached.session());
        let reply = copy.execute("file.importOutlines", &params).ok()?;
        Some((copy, reply))
    });
    let (copy, reply) = tried.map_or((None, Value::Null), |(copy, reply)| (Some(copy), reply));
    let imported = reply.get("imported").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let cell = |name: &String| {
        let file = Path::new(name);
        let brought = imported.iter().find(|one| {
            let path = one.get("file").and_then(Value::as_str).map(Path::new);
            path.and_then(Path::file_name) == file.file_name()
        });
        let glyph = brought.and_then(|one| one.get("glyph")?.as_str()).map(str::to_owned);
        let glyph = glyph.or_else(|| file.file_stem().map(|stem| stem.to_string_lossy().into_owned()));
        Cell { name: glyph.unwrap_or_else(|| name.clone()), ..Cell::default() }
    };
    let cells = CellGrid::new(names.iter().map(cell).collect()).drawn().fitted().still();
    Seen { cells, copy, letters: Letters::default() }
}

impl Part for NoGlyph {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(question) = &cx.stand.question else { return };
        if !std::mem::replace(&mut self.asked, true) {
            let (params, names, seen) = (question.params.clone(), question.names.clone(), Rc::clone(&self.seen));
            cx.work(move |session, _, _| {
                *seen.borrow_mut() = Some(try_out(session, &params, &names));
                None
            });
            ui.ctx().request_repaint();
        }
        let mut seen = self.seen.borrow_mut();
        let Some(Seen { cells, copy, letters }) = seen.as_mut() else { return };
        let doc = copy.as_ref().and_then(|copy| copy.active());
        cells.show(ui, doc.zip(cx.master()).map(|(doc, master)| Drawn { letters, doc, master }));
    }

    fn room(&self) -> Room {
        Room::Size([420.0, size::LISTED])
    }

    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<String> {
        let count = cx.stand.question.as_ref()?.names.len();
        (button == "Add Glyphs").then(|| format!("Add {count}"))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let answer = match button {
            "Skip" => Some("skip"),
            "Add Glyphs" => Some("add"),
            _ => None,
        };
        if let (Some(answer), Some(question)) = (answer, &cx.stand.question) {
            let mut params = question.params.clone();
            if let Some(map) = params.as_object_mut() {
                map.insert("onMissingGlyph".to_owned(), json!(answer));
            }
            bring_in(cx, params);
        }
        cx.desk(|_, stand| stand.question = None);
        true
    }
}
