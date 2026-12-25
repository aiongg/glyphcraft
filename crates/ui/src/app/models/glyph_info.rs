//! The Glyph Info view model: the rows `glyphData.search` finds for the panel's query and sort, and the selected ones.
//! The search runs again only when the query, the sort, the font or the glyph data changed, and not while the panel is
//! hidden.

use std::collections::HashMap;
use std::sync::Arc;

use craft::ui::contract::{PlainData, Tracked};
use glyphcraft_engine::model::glyphdata::GlyphData;
use serde_json::Value;

use super::ProjectCx;
use crate::shell::dock::PanelId;
use crate::shell::glyph_info::{Column, search_params};

/// One result of the search, as the table shows it.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct InfoRow {
    pub name: String,
    pub unicode: String,
    pub category: String,
    pub sub_category: String,
    pub script: String,
    pub description: String,
}

impl InfoRow {
    fn of(v: &Value) -> Option<InfoRow> {
        let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        Some(InfoRow {
            name: v.get("name").and_then(Value::as_str)?.to_string(),
            unicode: text("unicode"),
            category: text("category"),
            sub_category: text("subCategory"),
            script: text("script"),
            description: text("description"),
        })
    }

    pub fn cell(&self, c: Column) -> &str {
        match c {
            Column::Name => &self.name,
            Column::Unicode => &self.unicode,
            Column::Category => &self.category,
            Column::SubCategory => &self.sub_category,
            Column::Script => &self.script,
            Column::Description => &self.description,
        }
    }
}

#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct GlyphInfoModel {
    pub query: String,
    /// The sorted column; `None`: by name.
    pub sort_by: Option<Column>,
    pub rows: Vec<InfoRow>,
    /// The selected rows, as indices into `rows`, in the order they were picked.
    pub selected: Vec<usize>,
    /// Why the search was refused.
    pub error: Option<String>,
    /// A font is open: Add to Font has somewhere to add.
    pub has_font: bool,
}

/// What a search was run for: the query, the sort, the font (its document and revision) and the glyph data. The data
/// is held, so no other one can have its address.
struct Key {
    query: String,
    sort_by: Option<Column>,
    font: Option<(u64, u64)>,
    data: Option<Arc<GlyphData>>,
}

impl Key {
    fn is(&self, other: &Key) -> bool {
        let same_data = match (&self.data, &other.data) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same_data && self.query == other.query && self.sort_by == other.sort_by && self.font == other.font
    }

    /// Whether the two differ in the font's revision alone, if at all.
    fn but_for_revision(&self, other: &Key) -> bool {
        let document = |k: &Key| k.font.map(|(id, _)| id);
        document(self) == document(other)
            && Key { font: other.font, query: self.query.clone(), sort_by: self.sort_by, data: self.data.clone() }.is(other)
    }
}

/// The last search: what it was run for and what it found.
#[derive(Default)]
pub struct SearchCache {
    key: Option<Key>,
    rows: Vec<InfoRow>,
    error: Option<String>,
}

pub fn project(model: &mut Tracked<GlyphInfoModel>, cache: &mut SearchCache, cx: &mut ProjectCx<'_>) {
    let state = &cx.view.glyph_info;
    let has_font = cx.session.font().is_ok();
    if !cx.view.panel_shows(PanelId::GlyphInfo) {
        super::set(model, GlyphInfoModel { query: state.query.clone(), sort_by: state.sort_by, has_font, ..GlyphInfoModel::default() });
        return;
    }
    let key = Key {
        query: state.query.clone(),
        sort_by: state.sort_by,
        font: cx.session.active().map(|d| (d.id, d.revision)),
        data: cx.session.glyph_data().ok(),
    };
    // A drag moves the revision at every step and adds no glyph, which is all the search reads of the font: it waits.
    let dragging = cx.session.interaction().is_some();
    if !cache.key.as_ref().is_some_and(|k| k.is(&key) || (dragging && k.but_for_revision(&key))) {
        match cx.session.query("glyphData.search", &search_params(&state.query, state.sort_by)) {
            Ok(v) => {
                let rows = v.get("results").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                *cache = SearchCache { key: None, rows: rows.iter().filter_map(InfoRow::of).collect(), error: None };
            }
            Err(e) => *cache = SearchCache { key: None, rows: Vec::new(), error: Some(e.to_string()) },
        }
        cache.key = Some(key);
    }
    let at: HashMap<&str, usize> = cache.rows.iter().enumerate().map(|(i, r)| (r.name.as_str(), i)).collect();
    let selected = state.selected.iter().filter_map(|n| at.get(n.as_str()).copied()).collect();
    let value = GlyphInfoModel {
        query: state.query.clone(),
        sort_by: state.sort_by,
        rows: cache.rows.clone(),
        selected,
        error: cache.error.clone(),
        has_font,
    };
    super::set(model, value);
}
