//! The dialogs about shapes, glyphs, spacing and kerning (23.1 to 23.3), about files (23.5), and about the app (23.7), and
//! the window Kerning Groups (22.2.14). A folder for each group.
//!
//! A dialog takes what it is about from the window: the selection of the Glyphs view, or the question in
//! `Stand::question`. It is made new each time it opens.
#![forbid(unsafe_code)]

mod app;
mod files;
mod glyphs;
mod shapes;
mod spacing;

use glyphcraft_kit::{PartDef, RowDef};

/// What stands in the questions about files that the shell asks by itself.
pub use files::asked::asked;

/// Looks for a new version for a page that shows the answer.
pub use app::version::answer as look_now;
/// Looks for a new version when the app starts.
pub use app::version::look_out as look_for_updates;
/// The content of the question about a file with several fonts (23.5.4).
pub use files::fonts::in_file as fonts_in_file;
/// Reads the last filter and the steps kept under a name when the app starts.
pub use shapes::filter::from_settings as filters_from_settings;

/// The dialogs by their numbers. One that is missing here shows the names of its rows.
pub const PARTS: &[PartDef] = &[
    PartDef::new("23.1.1", || Box::new(shapes::filter::FilterWindow::default())),
    PartDef::new("23.1.2", || Box::new(shapes::at_export::AtExport::default())),
    PartDef::new("23.1.3", || Box::new(shapes::size::Size::default())),
    PartDef::new("23.1.6", || Box::new(shapes::scope::Scope::default())),
    PartDef::new("23.1.4", || Box::new(shapes::reorder::Reorder::default())),
    PartDef::new("23.1.5", || Box::new(shapes::assign::Choose::default())),
    PartDef::new("22.2.14", || Box::new(spacing::groups::Groups::default())),
    PartDef::new("23.2.1", || Box::new(glyphs::add::Add::default())),
    PartDef::new("23.2.2", || Box::new(glyphs::already::Already::default())),
    PartDef::new("23.2.3", || Box::new(glyphs::glyph_sets::GlyphSets::default())),
    PartDef::new("23.2.4", || Box::new(glyphs::missing::Missing::default())),
    PartDef::new("23.2.5", || Box::new(glyphs::rename::Rename::default())),
    PartDef::new("23.2.6", || Box::new(glyphs::delete::Delete::default())),
    PartDef::new("23.2.7", || Box::new(glyphs::same_change::SameChange::default())),
    PartDef::new("23.2.8", || Box::new(glyphs::part::NewPart::default())),
    PartDef::new("23.2.10", || Box::new(glyphs::replace::Replace::default())),
    PartDef::new("23.2.11", || Box::new(glyphs::paste::Paste::default())),
    PartDef::new("23.2.12", || Box::new(glyphs::filters::list::List::default())),
    PartDef::new("23.2.13", || Box::new(glyphs::filters::smart::Smart::default())),
    PartDef::new("23.2.14", || Box::new(glyphs::find::Find::default())),
    PartDef::new("23.2.15", || Box::new(glyphs::component::Component::default())),
    PartDef::new("23.3.1", || Box::new(spacing::sample_text::SampleText::default())),
    PartDef::new("23.3.2", || Box::new(spacing::transform::Transform::default())),
    PartDef::new("23.3.3", || Box::new(spacing::auto_space::AutoSpace::default())),
    PartDef::new("23.3.4", || Box::new(spacing::suggest::Suggest::default())),
    PartDef::new("23.3.5", || Box::new(spacing::auto_kern::AutoKern::default())),
    PartDef::new("23.3.6", || Box::new(spacing::clean_up::CleanUp::default())),
    PartDef::new("23.3.7", || Box::new(spacing::merge::Merge::default())),
    PartDef::new("23.3.8", || Box::new(spacing::there::There::default())),
    PartDef::new("23.3.10", || Box::new(spacing::scale::Scale::default())),
    PartDef::new("23.5.1", || Box::new(files::languages::Languages::default())),
    PartDef::new("23.5.5", || Box::new(files::lost::Lost::default())),
    PartDef::new("23.5.8", || Box::new(files::versions::Versions::default())),
    PartDef::new("23.5.10", || Box::new(files::drawings::NoGlyph::default())),
    PartDef::new("23.5.11", || Box::new(files::metrics::Metrics::default())),
    PartDef::new("23.7.3", || Box::new(app::version::NewVersion::default())),
    PartDef::new("23.7.8", || Box::new(app::about::About::default())),
];

/// The menu rows that belong to the dialogs.
pub fn rows() -> impl Iterator<Item = RowDef> {
    let glyphs = glyphs::find::ROWS.into_iter().chain(glyphs::component::ROWS);
    let shapes = shapes::filter::ROWS.into_iter().chain(shapes::reorder::ROWS).chain(shapes::assign::ROWS);
    files::ROWS.into_iter().chain(app::ROWS).chain(glyphs).chain(shapes).chain(spacing::rows())
}
