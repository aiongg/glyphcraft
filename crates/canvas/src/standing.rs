//! 23.8.1 What one should know before drawing on: the open letter is locked, or a kept version of it is on show.

use egui::{Rect, Ui};
use glyphcraft_kit::json;
use glyphcraft_kit::message::{Tone, at};

use crate::Page;
use crate::open::Open;

pub(crate) fn show(ui: &mut Ui, page: &Page<'_>) {
    let Some(open) = Open::of(page) else { return };
    let (cx, room) = (page.cx, page.room);
    let foot = open.at(open.layer.width, crate::behind::bottom(&open));
    let letter = Rect::from_two_pos(open.at(0.0, crate::behind::top(&open)), foot);
    if open.glyph.info.locked {
        if at(ui, letter, room, Tone::Plain, "This letter is locked", Some("Unlock")) {
            cx.run("glyph.toggleLocked", json!({ "glyphs": [open.glyph.name], "locked": false }));
        }
    } else if open.layer.is_backup_layer() && at(ui, letter, room, Tone::Plain, "This is a version. It is not in the font.", Some("Show Master")) {
        let master = open.master.id.clone();
        cx.desk(move |desk, stand| desk.show_letter_master(stand, &master));
    }
}
