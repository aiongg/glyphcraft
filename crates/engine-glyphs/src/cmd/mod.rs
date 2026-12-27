//! Part of `cmd`: what only this area uses of it.

pub mod appearance;
pub mod clipboard;
pub mod clipboard_hints;
pub mod clipboard_masters;
pub mod clipboard_route;
pub mod clipboard_scale;
pub mod component;
pub mod component_describe;
pub mod component_instance;
pub mod construction;
pub mod decompose;
pub mod derived_glyphs;
pub mod edit_view_input;
pub mod edit_view_text;
pub mod every_master;
pub mod expressions;
pub mod file_helpers;
pub mod font_view;
pub mod font_view_rows;
pub mod glyph;
pub mod glyph_artwork;
pub mod glyph_data_file;
pub mod glyph_find;
pub mod glyph_info;
pub mod glyph_menu;
pub mod glyph_order;
pub mod glyph_outlines;
pub mod glyph_properties;
pub mod glyph_search;
pub mod glyph_set;
pub mod glyph_sources;
pub mod glyph_sources_query;
pub mod glyph_unicode_swap;
pub mod import_drawings;
pub mod make_component;
mod missing_anchors;
pub mod overlay;
pub mod preview;
pub mod preview_compare;
pub mod preview_line;
pub mod related;
pub mod replace_part;
pub mod reporter_draw;
pub mod selection_describe;
pub mod selection_edits;
pub mod smart;
pub mod status;
pub mod tab_previews;
pub mod tabs;
pub mod text_preview;
pub mod text_preview_find;
pub mod text_preview_fonts;
pub mod text_preview_lines;
pub mod text_preview_picture;
pub mod text_preview_waterfall;
pub mod tokens;
pub mod view_export;

pub use glyphcraft_engine_base::cmd::*;

pub use self::clipboard_route::over_another;
pub use self::glyph_set::copied_names;

use serde_json::Value;

use crate::params::TargetKind;
use crate::{Result, Session};
