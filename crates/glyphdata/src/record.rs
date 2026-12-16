//! One glyph data record, as a `GlyphData.xml` file holds it.

use crate::types::{Case, Category, Direction, SubCategory};

/// A database record. Built-in records come from the bundled tables; custom records come from a
/// user's `GlyphData.xml` and may also carry the five fields the published data leaves out
/// (`sort_name`, `sort_name_keep`, `decompose`, `anchors`, `marks`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// The nice name, the record's primary key.
    pub name: String,
    pub category: Option<Category>,
    pub sub_category: Option<SubCategory>,
    /// The code point the name maps to.
    pub unicode: Option<u32>,
    /// A compatibility or presentation-form code point; never assigned to a glyph.
    pub unicode_legacy: Option<u32>,
    /// The export name when it differs from `name`.
    pub production: Option<String>,
    /// Lowercase script id (`latin`, `arabic`, `han`…).
    pub script: Option<String>,
    pub case: Option<Case>,
    /// The direction the record states. [`crate::GlyphData::direction`] fills a missing one.
    pub direction: Option<Direction>,
    pub description: Option<String>,
    /// Other names that resolve to this record.
    pub alt_names: Vec<String>,
    pub sort_name: Option<String>,
    pub sort_name_keep: Option<String>,
    pub decompose: Option<String>,
    pub anchors: Option<String>,
    pub marks: Option<String>,
}

impl Record {
    /// The name this record exports under: its production name, or its nice name when it has
    /// none (05-font-view.md § 4.4, step 2).
    pub fn export_name(&self) -> &str {
        self.production.as_deref().unwrap_or(&self.name)
    }
}

/// The attribute names of a glyph data file, in the order the writer emits them: the published
/// files' order, then the five fields only custom files carry.
pub const FIELDS: [&str; 16] = [
    "unicode",
    "unicodeLegacy",
    "name",
    "category",
    "subCategory",
    "case",
    "script",
    "production",
    "direction",
    "altNames",
    "description",
    "sortName",
    "sortNameKeep",
    "decompose",
    "anchors",
    "marks",
];

impl Record {
    /// The value of the attribute `key` as a file writes it (code points as uppercase hex of at
    /// least four digits, alternative names joined by ", "); `None` when the record leaves it
    /// out or `key` is not in [`FIELDS`].
    pub fn field(&self, key: &str) -> Option<String> {
        let text = |v: &Option<String>| v.as_ref().filter(|s| !s.is_empty()).cloned();
        match key {
            "unicode" => self.unicode.map(|cp| format!("{cp:04X}")),
            "unicodeLegacy" => self.unicode_legacy.map(|cp| format!("{cp:04X}")),
            "name" => (!self.name.is_empty()).then(|| self.name.clone()),
            "category" => self.category.map(|v| v.as_str().to_string()),
            "subCategory" => self.sub_category.map(|v| v.as_str().to_string()),
            "case" => self.case.map(|v| v.as_str().to_string()),
            "direction" => self.direction.map(|v| v.as_str().to_string()),
            "script" => text(&self.script),
            "production" => text(&self.production),
            "description" => text(&self.description),
            "altNames" => (!self.alt_names.is_empty()).then(|| self.alt_names.join(", ")),
            "sortName" => text(&self.sort_name),
            "sortNameKeep" => text(&self.sort_name_keep),
            "decompose" => text(&self.decompose),
            "anchors" => text(&self.anchors),
            "marks" => text(&self.marks),
            _ => None,
        }
    }
}
