//! Drawings and pictures from files: File › Import › Outlines…, Glyph › Add Image…, and 23.5.10, the question about files
//! that are named after no glyph.

use std::path::{Path, PathBuf};

use egui::{Align2, FontId, Label, RichText, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, RowDef, RowState, Ui, Value, gap, json, plain, size};
use glyphcraft_widgets::form;

const OUTLINES: &str = "file.importOutlines";
const IMAGE: &str = "glyph.addImage";
/// The number of the question.
const NO_GLYPH: &str = "23.5.10";
/// The most files named one by one.
const NAMED: usize = 3;

pub const IMPORT: RowDef = RowDef::new("file.import.outlines", import).when(|cx| if cx.font().is_some() { RowState::ON } else { RowState::OFF });
pub const ADD_IMAGE: RowDef = RowDef::new("glyph.add-image", add_image).when(|cx| if cx.font().is_some() { RowState::ON } else { RowState::OFF });

fn import(cx: &Cx<'_>) {
    let pick =
        FilePick { title: "Import Outlines".to_owned(), kinds: vec![("Drawings".to_owned(), vec!["svg", "pdf", "eps"])], ..FilePick::default() };
    cx.pick_files(pick, |cx, files| {
        let Some(font) = cx.font() else { return };
        let named = |file: &PathBuf| file.file_stem().and_then(|stem| stem.to_str()).is_some_and(|stem| font.glyph(stem).is_some());
        let names: Vec<String> = files.iter().filter(|file| !named(file)).map(|file| shown(file)).collect();
        if is_icon_set(font) {
            bring_in(cx, json!({ "files": files, "as": "icons" }));
            return;
        }
        let params = json!({ "files": files, "layer": cx.master() });
        if names.is_empty() {
            bring_in(cx, params);
            return;
        }
        cx.desk(move |_, stand| stand.question = Some(Question { command: OUTLINES, params, names }));
        cx.open(NO_GLYPH);
    });
}

/// Whether the font holds icons and no letters: each glyph but .notdef and space has a code of the private area, or there
/// is no other yet.
fn is_icon_set(font: &glyphcraft_kit::engine::model::Font) -> bool {
    let mut others = font.glyphs.iter().filter(|glyph| glyph.name != ".notdef" && glyph.name != "space");
    others.all(|glyph| !glyph.unicodes.is_empty() && glyph.unicodes.iter().all(|code| (0xE000..=0xF8FF).contains(code)))
}

/// One picture goes to the letter in hand; several go to the glyphs they are named after.
fn add_image(cx: &Cx<'_>) {
    let kinds = vec![("Pictures".to_owned(), vec!["png", "jpg", "jpeg", "tif", "tiff", "psd", "pdf", "svg"])];
    cx.pick_files(FilePick { title: "Add Image".to_owned(), kinds, ..FilePick::default() }, |cx, files| {
        let mut params = json!({ "files": files, "layer": cx.layer() });
        if let (Some(map), Some(letter), 1) = (params.as_object_mut(), cx.letter(), files.len()) {
            map.insert("glyphs".to_owned(), json!([letter]));
        }
        cx.work(move |session, _, _| match session.execute(IMAGE, &params) {
            Ok(reply) => left_out(&reply, "placed", "picture"),
            Err(e) => Some(plain(&e)),
        });
    });
}

fn bring_in(cx: &Cx<'_>, params: Value) {
    cx.work(move |session, _, _| match session.execute(OUTLINES, &params) {
        Ok(reply) => left_out(&reply, "imported", "drawing"),
        Err(e) => Some(plain(&e)),
    });
}

fn shown(file: &Path) -> String {
    file.file_name().map_or_else(|| file.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// What the foot of the window says: how many came in, and which files didn't.
fn left_out(reply: &Value, done: &str, what: &str) -> Option<String> {
    let list = |key: &str| reply.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let count = list(done).len();
    let mut words = if count == 1 { format!("1 {what} added") } else { format!("{count} {what}s added") };
    let file = |entry: &Value| entry.as_str().or_else(|| entry.get("file")?.as_str()).map(|file| shown(Path::new(file)));
    let without = list("unmatched");
    let failed = list("failed");
    for (entries, why) in [(without, "no glyph of that name"), (failed, "could not be read")] {
        if entries.is_empty() {
            continue;
        }
        let names: Vec<String> = entries.iter().filter_map(file).take(NAMED).collect();
        let more = entries.len().saturating_sub(names.len());
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        words.push_str(&format!("; {why}: {}{more}", names.join(", ")));
    }
    if !list("skipped").is_empty() {
        words.push_str(&format!("; {} left out because the glyph is locked", list("skipped").len()));
    }
    Some(words)
}

pub struct NoGlyph;

impl Part for NoGlyph {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(question) = &cx.stand.question else { return };
        let look = Look::of(ui);
        let head = match question.names.len() {
            1 => "The font has no glyph with the name of this file:".to_owned(),
            count => format!("The font has no glyphs with the names of these {count} files:"),
        };
        ui.add(Label::new(RichText::new(head).color(look.text)).wrap());
        ui.add_space(gap::S);
        let (list, height) = form::listing(ui, size::CONTROL, question.names.len());
        list.show_rows(ui, height, question.names.len(), |ui, shown| {
            for name in question.names.get(shown).unwrap_or_default() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                words_in(ui, rect.shrink2(vec2(gap::S, 0.0)), name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
            }
        });
    }

    fn room(&self) -> Room {
        Room::Size([420.0, 240.0])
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
