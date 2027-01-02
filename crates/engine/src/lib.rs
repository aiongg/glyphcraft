//! The engine: sessions, undo history and the command registry. The shared part is in `glyphcraft_engine_base`, each command
//! area in a crate of its own (`glyphcraft_engine_drawing`, `glyphcraft_engine_glyphs`…); this crate puts the command tables together
//! and offers everything under one path.
#![forbid(unsafe_code)]
// A module that an area or this crate adds to stands under its own name, in place of the part of it that the glob of
// `glyphcraft_engine_base` has.
#![allow(hidden_glob_reexports)]

pub use glyphcraft_engine_audit::audit_grade;
pub mod cmd;
pub use glyphcraft_engine_drawing::cmd::traced_letter;
pub use glyphcraft_engine_drawing::{compare_fonts, page_work};
pub use glyphcraft_engine_glyphs::color_drawing;
pub mod crash_reports;
pub mod dialog;
pub use glyphcraft_engine_base::clock::same_but_last_change;
pub use glyphcraft_engine_base::dimension_cuts::same_but_cuts;
pub use glyphcraft_engine_base::{TABS_KEY, TabsForFile};
pub mod events;
pub(crate) mod export_steps;
pub use glyphcraft_engine_automation::extension_index;
pub use glyphcraft_engine_automation::extension_sync;
pub mod extensions;
pub mod feature_state;
pub mod file_access;
pub use glyphcraft_engine_glyphs::finished;
pub mod font_record;
pub mod glyph_data;
pub use glyphcraft_engine_automation::help;
mod image_carry;
pub mod include_files;
pub mod io;
pub use glyphcraft_engine_export::lost_kerning;
pub use glyphcraft_engine_glyphs::live_lines;
pub use glyphcraft_engine_spacing::joined_letters;
pub mod menu_layout;
pub use glyphcraft_engine_automation::menu_tables;
pub use glyphcraft_engine_glyphs::preview_shapers;
pub use glyphcraft_engine_masters::ready_letters;
pub use glyphcraft_engine_spacing::other_font;
pub mod recovery;
#[cfg(not(target_arch = "wasm32"))]
pub mod settings_file;
pub mod settings_text;
pub use glyphcraft_engine_automation::shortcuts;
pub use glyphcraft_engine_automation::window_commands;
pub use glyphcraft_engine_glyphs::text_session;
pub use glyphcraft_engine_spacing::stem_width;
#[cfg(not(target_arch = "wasm32"))]
pub use glyphcraft_engine_spacing::versions;

mod session;
pub use cmd::{command_specs, find_command};
/// The session inside [`Session`]: what [`Session::one_step`] and its like hand to their closures. A function that takes
/// `&mut BaseSession` can be called with either.
pub use glyphcraft_engine_base::Session as BaseSession;
/// The font files the last export of the session wrote.
pub use glyphcraft_engine_base::cmd::text_preview_fonts::LastExport;
pub use glyphcraft_engine_base::*;
pub use session::Session;

pub use cmd::audit::AuditMemory;
pub use cmd::audit_services::NOT_COMPILED as AUDIT_NOT_COMPILED;
pub use export_steps::filtered_master;

/// The registered name of the language a name's language tag (`model::LANGUAGES`) stands for: `DEU` is German.
pub fn language_name(tag: &str) -> Option<&'static str> {
    padded(tag).and_then(glyphcraft_audit::data::tags::language_name)
}

/// The registered name of an OpenType script tag: `latn` is Latin.
pub fn script_name(tag: &str) -> Option<&'static str> {
    padded(tag).and_then(glyphcraft_audit::data::tags::script_name)
}

/// The registered name of an OpenType feature: `smcp` is Small Capitals.
pub fn feature_name(tag: &str) -> Option<&'static str> {
    padded(tag).and_then(glyphcraft_audit::data::tags::feature_name)
}

/// The OpenType tag of the language called `name` in the registry, whatever its case: Turkish is `TRK`.
pub fn language_tag(name: &str) -> Option<String> {
    glyphcraft_audit::data::tags::language_tag(name).map(unpadded)
}

/// The OpenType tag of the script called `name` in the registry, whatever its case: Latin is `latn`.
pub fn script_tag(name: &str) -> Option<String> {
    glyphcraft_audit::data::tags::script_tag(name).map(unpadded)
}

fn unpadded(tag: [u8; 4]) -> String {
    String::from_utf8_lossy(&tag).trim_end().to_string()
}

/// `tag` with spaces up to four bytes, as a font stores it.
fn padded(tag: &str) -> Option<[u8; 4]> {
    let mut out = *b"    ";
    for (to, from) in out.iter_mut().zip(tag.as_bytes()) {
        *to = *from;
    }
    (tag.len() <= out.len()).then_some(out)
}

/// The format [`format_name`] calls `name`.
#[cfg(not(target_arch = "wasm32"))]
fn format_named(name: &str) -> Option<glyphcraft_model::SourceFormat> {
    use glyphcraft_model::SourceFormat as F;
    [F::Native, F::NativeFolder, F::Glyphs, F::GlyphsPackage, F::Ufo, F::Ufoz, F::Designspace, F::Binary]
        .into_iter()
        .find(|f| format_name(*f) == name)
}
