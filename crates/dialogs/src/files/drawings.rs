//! Drawings and pictures from files: File › Import › Outlines…, Glyph › Add Image…, and 23.5.10, the question about files
//! that are named after no glyph.

use egui::{Align2, FontId, Label, RichText, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, RowDef, RowState, Ui, Value, gap, json, plain, size};
use glyphcraft_widgets::files_in::{self, NO_GLYPH, bring_in};
use glyphcraft_widgets::form;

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
