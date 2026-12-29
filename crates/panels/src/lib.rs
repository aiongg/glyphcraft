//! The panels, area 20 of the list: a file or a folder for each, named after it, with its number in the first line. A panel
//! knows no other panel and nothing of the window; what two of them need lies in the kit. How to add one: `docs/window.md`.
#![forbid(unsafe_code)]

mod color;
mod curves;
mod dimensions;
mod glyph_info;
mod glyph_list;
mod head;
mod history;
mod kerning;
mod layers;
mod lines;
mod picture;
mod properties;
mod target;
mod transform;
mod used_in;

use glyphcraft_kit::PartDef;

pub use used_in::follow;

/// Every panel, by its number. One that is missing here shows the names of its rows.
pub const PARTS: &[PartDef] = &[
    PartDef::new("20.1.1", || Box::new(color::Color::default())),
    PartDef::new("20.1.2", || Box::new(curves::Curves::default())),
    PartDef::new("20.1.3", || Box::new(glyph_list::GlyphList::default())),
    PartDef::new("20.1.4", || Box::new(history::History::default())),
    PartDef::new("20.1.5", || Box::new(kerning::Kerning::default())),
    PartDef::new("20.1.6", || Box::new(layers::Layers::default())),
    PartDef::new("20.1.7", || Box::new(lines::Lines::default())),
    PartDef::new("20.1.9", || Box::new(transform::Transform::default())),
    PartDef::new("20.1.10", || Box::new(glyph_info::GlyphInfo::default())),
    PartDef::new("20.1.11", || Box::new(dimensions::Dimensions::default())),
    PartDef::new("20.1.12", || Box::new(used_in::UsedIn::default())),
    PartDef::new("20.2", || Box::new(properties::Properties::default())),
];
