//! 22.2.19 Trace Pages: scanned pages of type or handwriting, their letters with names, which examples become glyphs, and their outlines.
#![forbid(unsafe_code)]

mod add;
mod board;
mod drawings;
mod fonts;
mod letters;
mod numbers;
mod outlines;
mod page;
mod past;
mod pictures;
mod read;
mod rows;
mod window;
mod work;

use glyphcraft_kit::{Cx, FilePick, PartDef, RowDef, RowState, t};
use glyphcraft_widgets::files_in::{self, SCANS};

pub const WINDOW: &str = files_in::TRACE_PAGES;

pub const PARTS: &[PartDef] = &[PartDef::new(WINDOW, || Box::<window::TracePages>::default())];

pub const ROWS: &[RowDef] =
    &[RowDef::new("file.import.trace-pages", choose).when(|cx| if cx.font().is_some() { RowState::ON } else { RowState::OFF })];

fn choose(cx: &Cx<'_>) {
    let kinds = vec![(t("Scans").to_owned(), SCANS.to_vec())];
    cx.pick_files(FilePick { title: t("Trace Pages").to_owned(), kinds, ..FilePick::default() }, files_in::trace);
}
