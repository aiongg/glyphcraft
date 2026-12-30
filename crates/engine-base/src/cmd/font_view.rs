//! Part of `cmd::font_view`: what more than one area uses of it.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_glyphquery::{self as gq, Catalog, Env, Filter, FilterFile, Groups, LanguageIndex, Selection};
use glyphcraft_model::Font;
use serde_json::json;

use super::*;
use crate::EngineError;
use crate::font_record as record;
use crate::params::Params;
use crate::prelude::*;
use crate::settings::Reserved;

// ── The stored filters and scripts ──────────────────────────────────────────────────────────────

/// The Filters section; until the user changes it, the built-in filters.
pub fn stored_filters(s: &Session) -> Result<Vec<Filter>> {
    Ok(s.settings().reserved::<Vec<Filter>>(Reserved::Filters)?.unwrap_or_else(gq::default_filters))
}

/// The first part of the path of a filter the font keeps itself (`fontFilters/Name`).
pub use gq::FONT_FILTERS;
/// The name of these filters in the font's record.
pub const FONT_FILTERS_RECORD: &str = "glyphs.sets";

/// The filters `font` keeps itself; none when what is there cannot be read.
pub fn font_filters(font: &Font) -> Vec<Filter> {
    let stored = record::get(font, FONT_FILTERS_RECORD).and_then(|(_, value)| serde_json::from_value::<Vec<Filter>>(value).ok());
    stored.filter(|items| gq::validate_filters(items).is_ok()).unwrap_or_default()
}

/// Checks the whole tree and stores it, which Undo takes back; a refused tree changes nothing.
pub fn store_filters(s: &mut Session, p: &Params, items: &[Filter]) -> Result<()> {
    gq::validate_filters(items).map_err(|e| p.bad(e.to_string()))?;
    let before = stored_filters(s)?;
    s.settings_mut().set_reserved(Reserved::Filters, items)?;
    let label = registry::find(p.command()).map_or("Filters", |c| c.label);
    s.filters_changed(label, before, items.to_vec());
    Ok(())
}

/// The name of the languages and character sets a font keeps, in the font's record.
pub const LANGUAGES_RECORD: &str = "glyphs.languages";

/// The languages and character sets `font` keeps (`latin/de`), for whoever opens it. What does not read as such is left out.
pub fn font_languages(font: &Font) -> Vec<String> {
    let stored = record::get(font, LANGUAGES_RECORD).and_then(|(_, value)| serde_json::from_value::<Vec<String>>(value).ok());
    let mut ids = stored.unwrap_or_default();
    ids.retain(|id| id.contains('/'));
    ids.truncate(gq::MAX_VISIBLE_SCRIPTS);
    ids
}

/// Keeps `ids` as the languages and character sets of `font`.
pub fn keep_languages(font: &mut Font, ids: &[String]) -> std::result::Result<(), String> {
    let data = &mut Arc::make_mut(&mut font.info).user_data;
    if ids.is_empty() {
        record::remove(data, LANGUAGES_RECORD);
        return Ok(());
    }
    record::put(data, record::Kind::Made, LANGUAGES_RECORD, &json!(ids)).map_err(|e| e.to_string())?;
    Ok(())
}

/// What the Languages section lists by choice: what the user settings keep, then what the active document's font keeps.
pub fn visible_scripts(s: &Session) -> Result<Vec<String>> {
    let mut out = set_scripts(s)?;
    let kept = s.font().map(font_languages).unwrap_or_default();
    let listed: HashSet<&String> = out.iter().collect();
    let new: Vec<String> = kept.iter().filter(|id| !listed.contains(id)).cloned().collect();
    out.extend(new);
    Ok(out)
}

/// The choice the user settings keep.
pub fn set_scripts(s: &Session) -> Result<Vec<String>> {
    Ok(s.settings()
        .reserved::<Vec<String>>(Reserved::VisibleScripts)?
        .unwrap_or_else(|| gq::DEFAULT_VISIBLE_SCRIPTS.iter().map(|x| (*x).to_string()).collect()))
}

/// What a catalog is built from besides the font: the stored filters, the listed scripts, the
/// language sets and the user's groups.
pub struct Sources {
    filters: Vec<Filter>,
    /// The filters the active document's font keeps itself.
    font_filters: Vec<Filter>,
    scripts: Vec<String>,
    languages: Arc<LanguageIndex>,
    groups: Option<Arc<Groups>>,
    /// The filter files beside the active document's source.
    filter_files: Arc<Vec<FilterFile>>,
}

impl Sources {
    pub fn read(s: &mut Session, with_filters: bool) -> Result<Sources> {
        Ok(Sources {
            filters: if with_filters { stored_filters(s)? } else { Vec::new() },
            font_filters: if with_filters { s.font().map(font_filters).unwrap_or_default() } else { Vec::new() },
            scripts: visible_scripts(s)?,
            languages: s.language_index()?,
            groups: s.user_groups(),
            filter_files: s.doc().map(|d| d.filter_files.clone()).unwrap_or_default(),
        })
    }

    pub fn catalog<'a>(&'a self, env: Env<'a>) -> Result<Catalog<'a>> {
        let catalog = Catalog::new(env)
            .with_filters(&self.filters)
            .with_font_filters(&self.font_filters)
            .with_filter_files(&self.filter_files)
            .with_visible_scripts(&self.scripts)
            .with_language_index(&self.languages);
        Ok(match self.groups.as_deref() {
            Some(g) => catalog.with_groups(g),
            None => catalog,
        })
    }
}

// ── Queries ─────────────────────────────────────────────────────────────────────────────────────

/// The glyphs each filter of `names` shows (a path such as `Folder/Name`, without `filters/`); `None` for a name no
/// filter has. The catalog and the scans of the font behind it are made once for all the names.
pub fn filters_glyphs(s: &mut Session, names: &[&str]) -> Result<Vec<Option<Vec<String>>>> {
    let sources = Sources::read(s, true)?;
    let (stale, invalid) = key_problems(s)?;
    let incompatible = s.incompatible_glyphs();
    let props = s.effective_props()?;
    let data = s.glyph_data()?;
    let env = Env::new(s.font()?, &data, None)
        .map_err(|e| EngineError::Interaction(e.to_string()))?
        .with_props(&props)
        .with_out_of_sync(&stale)
        .with_invalid_keys(&invalid)
        .with_incompatible(&incompatible);
    let catalog = sources.catalog(env)?;
    let shown = |name: &&str| {
        let path = gq::parse_path(&json!(format!("filters/{name}"))).ok()?;
        catalog.select(&Selection { entries: vec![path], rules: None, search: None }).ok()
    };
    Ok(names.iter().map(shown).collect())
}

/// The glyphs with a metrics key whose value differs from the metric it sets, on any layer the
/// scan covers (Font View's badge reads the same findings), and the glyphs with a key that names a
/// missing glyph or cannot be evaluated.
pub fn key_problems(s: &mut Session) -> Result<(HashSet<String>, HashSet<String>)> {
    let sync = s.metrics_sync()?;
    let (mut stale, mut invalid) = (HashSet::new(), HashSet::new());
    for f in sync.findings() {
        match f.problem {
            glyphcraft_spacing::Problem::OutOfSync { .. } => stale.insert(f.glyph.clone()),
            glyphcraft_spacing::Problem::Unlinked { .. } | glyphcraft_spacing::Problem::Error(_) => invalid.insert(f.glyph.clone()),
        };
    }
    Ok((stale, invalid))
}
