//! 22.2 The separate windows. A file for each.
#![forbid(unsafe_code)]

mod all_glyphs;
mod checks;
mod compare;
mod export;
mod extensions;
mod fold;
mod opened;
mod project;
mod proof;
mod repair_pictures;
mod rows;
mod sample_texts;
mod settings;
mod tables;

use glyphcraft_kit::PartDef;

pub use rows::ROWS;

/// The windows by their numbers. One that is missing here shows the names of its rows.
pub const PARTS: &[PartDef] = &[
    PartDef::new("22.2.1", || Box::<export::Export>::default()),
    PartDef::new("22.2.2", || Box::<settings::Settings>::default()),
    PartDef::new("22.2.3", || Box::<checks::Checks>::default()),
    PartDef::new("22.2.4", || Box::<compare::CompareFonts>::default()),
    PartDef::new("22.2.5", || Box::<compare::CompareFamily>::default()),
    PartDef::new("22.2.6", || Box::<proof::Proof>::default()),
    PartDef::new("22.2.7", || Box::<tables::Tables>::default()),
    PartDef::new("22.2.12", || Box::<extensions::Extensions>::default()),
    PartDef::new("22.2.13", || Box::<project::ExportProject>::default()),
];
