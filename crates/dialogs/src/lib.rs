//! The dialogs about shapes, glyphs, spacing and kerning (23.1 to 23.3), and about files (23.5). A folder for each group.
//!
//! A dialog takes what it is about from the window: the selection of the Glyphs view, or the question in
//! `Stand::question`. It is made new each time it opens.
#![forbid(unsafe_code)]

mod files;
mod glyphs;
mod shapes;

use glyphcraft_kit::PartDef;

pub use files::drawings::ROWS;

/// The dialogs by their numbers. One that is missing here shows the names of its rows.
pub const PARTS: &[PartDef] = &[
    PartDef::new("23.1.3", || Box::new(shapes::size::Size::default())),
    PartDef::new("23.1.6", || Box::new(shapes::scope::Scope::default())),
    PartDef::new("23.2.1", || Box::new(glyphs::add::Add::default())),
    PartDef::new("23.2.2", || Box::new(glyphs::already::Already)),
    PartDef::new("23.2.3", || Box::new(glyphs::languages::Languages::default())),
    PartDef::new("23.2.4", || Box::new(glyphs::missing::Missing::default())),
    PartDef::new("23.2.5", || Box::new(glyphs::rename::Rename::default())),
    PartDef::new("23.2.6", || Box::new(glyphs::delete::Delete::default())),
    PartDef::new("23.2.7", || Box::new(glyphs::same_change::SameChange::default())),
    PartDef::new("23.2.8", || Box::new(glyphs::part::NewPart::default())),
    PartDef::new("23.2.10", || Box::new(glyphs::replace::Replace::default())),
    PartDef::new("23.2.11", || Box::new(glyphs::paste::Paste::default())),
    PartDef::new("23.2.12", || Box::new(glyphs::filters::list::List::default())),
    PartDef::new("23.2.13", || Box::new(glyphs::filters::smart::Smart::default())),
    PartDef::new("23.5.1", || Box::new(files::languages::Languages::default())),
    PartDef::new("23.5.10", || Box::new(files::drawings::NoGlyph)),
];
