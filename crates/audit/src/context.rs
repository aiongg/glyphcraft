//! The contexts the runners of the glyph, source, binary and family scopes receive. The layer
//! scope keeps [`crate::AuditContext`] with its per-layer input.

use std::cell::OnceCell;
use std::collections::BTreeMap;

use glyphcraft_model::Glyph;
use read_fonts::FontRef;

use crate::AuditContext;
use crate::budget::WorkLimits;
use crate::checks::compat::Compared;
use crate::checks::family::Faces;
use crate::checks::hinting::{CffGlyphs, read_cff_glyphs};
use crate::profile::ProjectValue;
use crate::services::AuditServices;

/// One glyph with all its masters (its layers), for checks that compare masters.
pub struct GlyphCtx<'a> {
    pub audit: &'a AuditContext<'a>,
    pub glyph: &'a Glyph,
    pub services: &'a dyn AuditServices,
    /// The glyph's layers and contours as the compatibility tests compare them, built by the
    /// first of those tests and shared by the others.
    compat: OnceCell<Compared<'a>>,
}

impl<'a> GlyphCtx<'a> {
    pub fn new(audit: &'a AuditContext<'a>, glyph: &'a Glyph, services: &'a dyn AuditServices) -> Self {
        Self { audit, glyph, services, compat: OnceCell::new() }
    }

    pub(crate) fn compat(&self) -> &Compared<'a> {
        self.compat.get_or_init(|| Compared::new(self.audit, self.glyph))
    }
}

/// The whole source.
pub struct SourceCtx<'a> {
    pub audit: &'a AuditContext<'a>,
    pub services: &'a dyn AuditServices,
}

/// How a compiled font maps back to the source it was compiled from, so binary findings can name
/// source glyphs, masters and Font Info fields (`audit.scopeResolution`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceMap {
    /// The source instance compiled; `None` for the variable font.
    pub instance: Option<String>,
    /// Source glyph name per glyph id.
    pub glyphs: Vec<String>,
    /// Compiled field → the source field or custom parameter that produces it. Keys are
    /// `table.field` (`OS/2.usWinAscent` → `master.customParameters.winAscent`) and, for
    /// findings without a field, `table[instance][axis]`, `table[instance]`, `table[axis]` and
    /// the bare table tag (`gasp` → `font.customParameters.gasp Table`).
    pub fields: BTreeMap<String, String>,
}

impl SourceMap {
    /// The source glyph of a glyph id.
    pub fn glyph(&self, glyph_id: u32) -> Option<&str> {
        self.glyphs.get(usize::try_from(glyph_id).ok()?).map(String::as_str)
    }

    /// The source field behind `table.field`.
    pub fn field(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }

    /// The source field behind a finding's location. A location with a field is looked up as
    /// `table.field` only, so an unmapped field never falls back to a key of the whole table.
    /// One without a field tries its named instance with its axis, the instance, the axis, then
    /// the table.
    pub fn locate(&self, location: &crate::Location) -> Option<&str> {
        let table = location.table.as_deref()?.trim_end();
        if let Some(field) = &location.field {
            return self.field(&format!("{table}.{field}"));
        }
        let (instance, axis) = (location.instance.is_some(), location.axis.is_some());
        [
            (instance && axis).then(|| format!("{table}[instance][axis]")),
            instance.then(|| format!("{table}[instance]")),
            axis.then(|| format!("{table}[axis]")),
            Some(table.to_string()),
        ]
        .into_iter()
        .flatten()
        .find_map(|key| self.field(&key))
    }
}

/// The file a compiled font was read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFile {
    /// The path as the run was given it.
    pub path: String,
    /// The file's size in bytes, before any WOFF unwrapping.
    pub size: u64,
}

impl FontFile {
    /// The file name: the path after its last slash or backslash.
    pub fn name(&self) -> &str {
        self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path)
    }

    /// The directory: the path before its last slash or backslash, or `.` when it has none.
    pub fn directory(&self) -> &str {
        match self.path.rfind(['/', '\\']) {
            Some(0) => "/",
            Some(i) => self.path.get(..i).unwrap_or("."),
            None => ".",
        }
    }
}

/// One compiled font.
pub struct BinaryCtx<'a> {
    /// The font's id in the result document (`f0`, `f1`…).
    pub id: &'a str,
    /// The file's bytes (the sfnt, after any WOFF unwrapping).
    pub bytes: &'a [u8],
    pub font: FontRef<'a>,
    /// Set when the font was compiled from a source in this run.
    pub source: Option<&'a SourceMap>,
    /// Set when the font was read from a file; `None` for a font compiled in memory.
    pub file: Option<FontFile>,
    /// The project values of the run's source (`audit.projectValues`); `None` when the run has
    /// none to pass, as for compiled fonts read on their own.
    pub values: Option<&'a BTreeMap<String, ProjectValue>>,
    pub services: &'a dyn AuditServices,
    /// The CFF glyphs' hints, read by the first hinting check that needs them.
    cff_hints: OnceCell<Result<CffGlyphs, String>>,
    /// The face of a collection as a font of its own ([`BinaryCtx::shaper_bytes`]).
    single: OnceCell<Vec<u8>>,
    /// The work units one run of each glyph's charstring takes; empty for a font without CFF outlines.
    charstring_work: OnceCell<Vec<usize>>,
    /// The work budgets of the checks that go over every glyph.
    pub(crate) limits: WorkLimits,
}

impl<'a> BinaryCtx<'a> {
    /// Reads face `face` of `bytes`. Fails with a message when read-fonts cannot read the table
    /// directory.
    pub fn new(id: &'a str, bytes: &'a [u8], face: u32, services: &'a dyn AuditServices) -> Result<Self, String> {
        let font = FontRef::from_index(bytes, face).map_err(|e| format!("cannot read the font: {e}"))?;
        Ok(Self {
            id,
            bytes,
            font,
            source: None,
            file: None,
            values: None,
            services,
            cff_hints: OnceCell::new(),
            single: OnceCell::new(),
            charstring_work: OnceCell::new(),
            limits: WorkLimits::default(),
        })
    }

    /// The font for [`AuditServices::shape`], which reads one font and no collection: the file's
    /// bytes, or for a face of a collection that face as a file of its own.
    pub(crate) fn shaper_bytes(&self) -> &[u8] {
        if !self.bytes.starts_with(b"ttcf") {
            return self.bytes;
        }
        self.single.get_or_init(|| single_font(&self.font, self.bytes.len()))
    }

    pub(crate) fn cff_hints(&self) -> &Result<CffGlyphs, String> {
        self.cff_hints.get_or_init(|| read_cff_glyphs(self))
    }

    /// The work units one run of the charstring of glyph `gid` takes, drawing or not: a short charstring can call
    /// subroutines for a million operations and draw nothing. 0 for a glyph without a charstring.
    pub(crate) fn charstring_work(&self, gid: u32) -> usize {
        let work = self.charstring_work.get_or_init(|| crate::checks::tables::charstring_work(self));
        usize::try_from(gid).ok().and_then(|i| work.get(i)).copied().unwrap_or(0)
    }

    /// Records the file the font was read from.
    pub fn with_file(mut self, path: impl Into<String>, size: u64) -> Self {
        self.file = Some(FontFile { path: path.into(), size });
        self
    }

    /// Passes the project values the checks compare against.
    pub fn with_values(mut self, values: &'a BTreeMap<String, ProjectValue>) -> Self {
        self.values = Some(values);
        self
    }

    /// The project value `name`, when the run passes one.
    pub fn value(&self, name: &str) -> Option<&'a ProjectValue> {
        self.values?.get(name)
    }
}

/// `font` as a file of its own. Empty when its tables take more than `limit` bytes together: the
/// tables of a sound face do not overlap, so they fit in the collection's size. The search fields
/// and checksums stay 0, since shaping reads neither.
fn single_font(font: &FontRef<'_>, limit: usize) -> Vec<u8> {
    let records = font.table_directory.table_records();
    let mut out = Vec::new();
    out.extend(font.table_directory.sfnt_version().to_be_bytes());
    out.extend(font.table_directory.num_tables().to_be_bytes());
    out.extend([0u8; 6]);
    let mut at = 12usize.saturating_add(records.len().saturating_mul(16));
    let mut body: Vec<u8> = Vec::new();
    for record in records {
        let data = font.table_data(record.tag()).map(|d| d.as_bytes()).unwrap_or_default();
        if body.len().saturating_add(data.len()) > limit {
            return Vec::new();
        }
        out.extend(record.tag().to_be_bytes());
        out.extend(0u32.to_be_bytes());
        out.extend(u32::try_from(at).unwrap_or(u32::MAX).to_be_bytes());
        out.extend(u32::try_from(data.len()).unwrap_or(u32::MAX).to_be_bytes());
        body.extend(data);
        body.resize(body.len().next_multiple_of(4), 0);
        at = 12usize.saturating_add(records.len().saturating_mul(16)).saturating_add(body.len());
    }
    out.extend(body);
    out
}

/// Two or more compiled fonts of one family (at most `MAX_FAMILY_FONTS` of `glyphcraft-tables`,
/// checked by the caller).
pub struct FamilyCtx<'a> {
    pub fonts: &'a [BinaryCtx<'a>],
    pub services: &'a dyn AuditServices,
    /// What the family checks read from each font, built by the first check that needs it.
    faces: OnceCell<Faces<'a>>,
}

impl<'a> FamilyCtx<'a> {
    pub fn new(fonts: &'a [BinaryCtx<'a>], services: &'a dyn AuditServices) -> Self {
        Self { fonts, services, faces: OnceCell::new() }
    }

    pub(crate) fn faces(&self) -> &Faces<'a> {
        self.faces.get_or_init(|| Faces::build(self.fonts))
    }
}
