//! The part of a font drawn at a location where only some glyphs have a source: the glyphs with
//! an intermediate layer or a curve sample there, the composites that take them in, and
//! everything those are built from (`intermediateLayer.sparseInExport`). The variable compile
//! and the interpolatable masters draw this part at each location, not the whole font.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use glyphcraft_interp::{Designspace, GlyphSources, InterpError, Location};
use glyphcraft_model::{Font, GlyphTable, Shape};

use crate::CompileError;

/// Most distinct intermediate-layer locations one variable font is built from: the most sources
/// a designspace may have.
pub const MAX_INTERMEDIATE_LOCATIONS: usize = glyphcraft_interp::MAX_SOURCES;
/// Most glyphs drawn at all locations of one font together: 64 locations of a font with every
/// glyph id in use.
const MAX_DRAWN_GLYPHS: usize = 64 * 65_536;

/// A location as a map key; −0 and 0 are the same.
pub(crate) fn key(location: &Location) -> Vec<u64> {
    location.0.iter().map(|v| (v + 0.0).to_bits()).collect()
}

/// A location where glyphs have intermediate layers.
pub(super) struct Place {
    pub location: Location,
    /// The master the first layer there belongs to.
    pub master: String,
    /// The glyphs with a layer there.
    pub glyphs: Vec<String>,
    /// Whether it lies within the axes of the designspace. A layer beyond them (a setting that
    /// disables masters can narrow them) is no source.
    pub inside: bool,
}

/// The locations of the intermediate layers of `glyphs`, sorted.
pub(super) fn places<'a>(designspace: &Designspace, glyphs: impl Iterator<Item = &'a GlyphSources>) -> Result<Vec<Place>, CompileError> {
    let mut out: Vec<Place> = Vec::new();
    let mut index: HashMap<Vec<u64>, usize> = HashMap::new();
    for g in glyphs {
        for s in g.main.iter().filter(|s| !s.is_master) {
            let key = key(&s.location);
            if let Some(place) = index.get(&key).and_then(|i| out.get_mut(*i)) {
                place.glyphs.push(g.glyph.clone());
                continue;
            }
            if out.len() >= MAX_INTERMEDIATE_LOCATIONS {
                return Err(InterpError::LimitExceeded { what: "intermediate layer locations", limit: MAX_INTERMEDIATE_LOCATIONS }.into());
            }
            let inside = designspace.to_normalized(&s.location)?.0.iter().all(|v| (-1.0..=1.0).contains(v)) && !designspace.is_past_cut(&s.location);
            index.insert(key, out.len());
            out.push(Place { location: s.location.clone(), master: s.master.clone(), glyphs: vec![g.glyph.clone()], inside });
        }
    }
    out.sort_by(|a, b| a.location.0.partial_cmp(&b.location.0).unwrap_or(std::cmp::Ordering::Equal));
    Ok(out)
}

/// Makes the reduced fonts of one font. Glyphs are numbered by their place in it.
pub(super) struct Reducer<'a> {
    font: &'a Font,
    index: HashMap<&'a str, usize>,
    /// The glyphs each glyph's layers use as components.
    bases: Vec<Vec<usize>>,
    /// The glyphs that use each glyph as a component.
    users: Vec<Vec<usize>>,
    /// The glyphs each glyph trades names with (Rename Glyphs): without them the glyph would
    /// come out under another name than in the whole font.
    renamed: Vec<Vec<usize>>,
    left: usize,
}

/// Adds to `set` everything its members reach through `edges`.
fn close(set: &mut BTreeSet<usize>, edges: [&[Vec<usize>]; 2]) {
    let mut todo: Vec<usize> = set.iter().copied().collect();
    while let Some(i) = todo.pop() {
        for &j in edges.iter().filter_map(|e| e.get(i)).flatten() {
            if set.insert(j) {
                todo.push(j);
            }
        }
    }
}

/// The names Rename Glyphs links, directly or through other lines, also through a name no glyph
/// has: every glyph of a group can end up with the name of any other.
fn rename_groups(font: &Font) -> Vec<Vec<String>> {
    let mut group_of: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<Vec<String>> = Vec::new();
    let params = std::iter::once(&font.info.params).chain(font.masters.iter().map(|m| &m.params));
    for (old, new) in params.flat_map(crate::export_params::rename_pairs) {
        let mut group = |name: String| {
            *group_of.entry(name.clone()).or_insert_with(|| {
                groups.push(vec![name]);
                groups.len() - 1
            })
        };
        let (a, b) = (group(old), group(new));
        if a == b {
            continue;
        }
        // The smaller group joins the larger one, so a name moves only a few times.
        let size = |i: usize| groups.get(i).map_or(0, Vec::len);
        let (from, to) = if size(a) < size(b) { (a, b) } else { (b, a) };
        let moved = groups.get_mut(from).map(std::mem::take).unwrap_or_default();
        for name in &moved {
            group_of.insert(name.clone(), to);
        }
        if let Some(list) = groups.get_mut(to) {
            list.extend(moved);
        }
    }
    groups
}

impl<'a> Reducer<'a> {
    pub fn new(font: &'a Font) -> Self {
        let count = font.glyphs.len();
        let mut index: HashMap<&str, usize> = HashMap::with_capacity(count);
        for (i, g) in font.glyphs.iter().enumerate() {
            index.entry(g.name.as_str()).or_insert(i);
        }
        let mut users: Vec<Vec<usize>> = vec![Vec::new(); count];
        let mut bases: Vec<Vec<usize>> = Vec::with_capacity(count);
        for (i, g) in font.glyphs.iter().enumerate() {
            let used: BTreeSet<usize> = g
                .layers
                .iter()
                .flat_map(|l| &l.shapes)
                .filter_map(|s| match s {
                    Shape::Component(c) => index.get(c.glyph.as_str()).copied(),
                    _ => None,
                })
                .collect();
            for &base in &used {
                if let Some(list) = users.get_mut(base) {
                    list.push(i);
                }
            }
            bases.push(used.into_iter().collect());
        }
        let mut renamed: Vec<Vec<usize>> = vec![Vec::new(); count];
        for names in rename_groups(font) {
            let members: Vec<usize> = names.iter().filter_map(|n| index.get(n.as_str()).copied()).collect();
            // A ring reaches every member from any of them.
            for (&from, &to) in members.iter().zip(members.iter().cycle().skip(1)) {
                if let Some(list) = renamed.get_mut(from) {
                    list.push(to);
                }
            }
        }
        Reducer { font, index, bases, users, renamed, left: MAX_DRAWN_GLYPHS }
    }

    /// The font with only the glyphs `sources`, the composites that take them in, nested ones
    /// included, and everything those are built from, without kerning: no intermediate source has
    /// any.
    pub fn reduced<'s>(&mut self, sources: impl Iterator<Item = &'s str>) -> Result<Font, CompileError> {
        let mut kept: BTreeSet<usize> = sources.filter_map(|name| self.index.get(name).copied()).collect();
        close(&mut kept, [&self.users, &self.renamed]);
        close(&mut kept, [&self.bases, &self.renamed]);
        #[cfg(test)]
        {
            if WHOLE.get() {
                kept = (0..self.font.glyphs.len()).collect();
            }
        }
        self.left = self
            .left
            .checked_sub(kept.len())
            .ok_or(InterpError::LimitExceeded { what: "glyphs drawn at intermediate locations", limit: MAX_DRAWN_GLYPHS })?;
        let glyphs = self.font.glyphs.as_arcs();
        let mut out = self.font.clone();
        out.glyphs = GlyphTable::from_glyphs(kept.iter().filter_map(|i| glyphs.get(*i)).map(Arc::clone).collect());
        out.kerning = Arc::default();
        Ok(out)
    }
}

#[cfg(test)]
thread_local! {
    /// Keeps the whole font at every location, to compare a build with.
    pub(super) static WHOLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
