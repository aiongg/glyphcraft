//! The positions of a variable font's mark anchors: each anchor varies over the sources of its
//! own glyph.
//!
//! Rows: `compile.markFeatureWriter`, `compile.gdefLigatureCarets`,
//! `intermediateLayer.sparseInExport`.
//!
//! The writer runs for the origin alone, which decides the lookups, the glyphs in them and the
//! classes. Each anchor of those lookups then gets a value at every place where its glyph has an
//! anchor of the same name: the masters the glyph has a layer for and the locations of its
//! intermediate layers ([`VarLayout::intermediate`]). Its deltas come from a model of those
//! places alone, as fontc (`fontir`'s `GlyphAnchors`, one variable position per anchor) and ufo2ft
//! (`baseFeatureWriter._getAnchor`, which reads every source layer) work them out. So a master
//! that lacks an anchor changes nothing for the other anchors, and an intermediate layer changes
//! only its own glyph.
//!
//! An anchor a master's layer lacks is reported ([`MarkSources::report`]); an intermediate layer
//! without the anchors its master has is common and is not.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use write_fonts::types::GlyphId16;

use super::{Anchor, AnchorKind, Budget, LeftOut, MarkRequest, NAMED_IN_WARNING, Point16, anchor_kind, listed, read_list};
use crate::FeatureError;
use crate::var_layout::{VarLayout, VarMaster, VarValue};

/// An anchor of the origin: its glyph and its name.
pub(crate) type AnchorRef = (GlyphId16, String);

/// One glyph's anchors.
#[derive(Default)]
struct GlyphAnchors {
    /// The origin's, in order.
    origin: Vec<Anchor>,
    /// The origin's by what they are; of two that are the same, the last, as the writer reads them.
    by_kind: HashMap<AnchorKind, usize>,
    /// The positions by name at each place (an index into [`MarkSources::places`]) the glyph has
    /// a source, in place order.
    at: Vec<(usize, BTreeMap<String, Point16>)>,
}

/// The anchors of every glyph at every place of a variable font.
pub(crate) struct MarkSources<'a> {
    layout: &'a VarLayout,
    /// The masters, the origin first, then the intermediate locations no master sits at.
    places: Vec<&'a VarMaster>,
    names: Vec<&'a str>,
    glyphs: Vec<GlyphAnchors>,
}

impl<'a> MarkSources<'a> {
    /// The anchors of `req`'s glyphs; `req` is the request of `layout`'s origin.
    pub(crate) fn new(req: &MarkRequest<'a>, layout: &'a VarLayout) -> Result<Self, FeatureError> {
        let mut places: Vec<&VarMaster> = layout.masters().iter().collect();
        let mut ids: HashMap<&str, usize> = HashMap::new();
        for (i, m) in layout.masters().iter().enumerate() {
            ids.entry(m.id.as_str()).or_insert(i);
        }
        for m in layout.intermediate() {
            let place = match places.iter().position(|p| p.location == m.location) {
                Some(p) => p,
                None => {
                    places.push(m);
                    places.len() - 1
                }
            };
            ids.entry(m.id.as_str()).or_insert(place);
        }
        let mut budget = Budget::new(req.limits.work);
        // The writer's own run reports the anchors left out.
        let mut left_out = LeftOut::default();
        let mut names = Vec::with_capacity(req.input.glyphs.len());
        let mut glyphs = Vec::with_capacity(req.input.glyphs.len());
        for glyph in &req.input.glyphs {
            let mut own = GlyphAnchors::default();
            for source in &glyph.anchors {
                let Some(&place) = ids.get(source.master.as_str()) else { continue };
                budget.spend(source.anchors.len().saturating_add(1))?;
                let list = read_list(&glyph.name, &source.anchors, req.tags.quantization, &mut left_out);
                own.at.push((place, list.iter().map(|a| (a.name.clone(), a.point())).collect()));
                if source.master == req.master {
                    own.by_kind = list.iter().enumerate().map(|(i, a)| (a.kind.clone(), i)).collect();
                    own.origin = list;
                }
            }
            own.at.sort_by_key(|(place, _)| *place);
            names.push(glyph.name.as_str());
            glyphs.push(own);
        }
        Ok(Self { layout, places, names, glyphs })
    }

    fn glyph(&self, gid: GlyphId16) -> Option<&GlyphAnchors> {
        self.glyphs.get(usize::from(gid.to_u16()))
    }

    /// The origin's anchor of `gid` that is a `kind`.
    pub(crate) fn find(&self, gid: GlyphId16, kind: &AnchorKind) -> Option<AnchorRef> {
        let g = self.glyph(gid)?;
        let a = g.origin.get(*g.by_kind.get(kind)?)?;
        Some((gid, a.name.clone()))
    }

    /// The origin's ligature carets of `gid` in the order `GDEF` lists them, by position: each
    /// anchor, and whether its position is its y.
    pub(crate) fn carets(&self, gid: GlyphId16) -> Vec<(AnchorRef, bool)> {
        let mut found: Vec<(i16, &str, bool)> = self
            .glyph(gid)
            .into_iter()
            .flat_map(|g| &g.origin)
            .filter_map(|a| match a.kind {
                AnchorKind::Caret(_) => Some((a.x, a.name.as_str(), false)),
                AnchorKind::VCaret(_) => Some((a.y, a.name.as_str(), true)),
                _ => None,
            })
            .collect();
        found.sort_by_key(|(at, ..)| *at);
        found.into_iter().map(|(_, name, vertical)| ((gid, name.to_string()), vertical)).collect()
    }

    /// The positions of `anchor` at the places its glyph has it, the origin's first; empty when
    /// the origin does not have it. Of two sources at one place, the first that has it counts.
    pub(crate) fn values(&self, (gid, name): &AnchorRef) -> Vec<(usize, Point16)> {
        let mut out: Vec<(usize, Point16)> = Vec::new();
        for (place, anchors) in self.glyph(*gid).into_iter().flat_map(|g| &g.at) {
            if let Some(p) = anchors.get(name)
                && out.last().is_none_or(|(last, _)| last != place)
            {
                out.push((*place, *p));
            }
        }
        if out.first().is_none_or(|(place, _)| *place != 0) { Vec::new() } else { out }
    }

    /// The normalized location of a place [`Self::values`] gives.
    pub(crate) fn location(&self, place: usize) -> &[f64] {
        self.places.get(place).map_or(&[][..], |m| m.location.as_slice())
    }

    /// The varying x and y of each of `wanted`, `None` for one the origin does not have.
    pub(crate) fn resolve(&self, wanted: &[AnchorRef]) -> Result<Vec<Option<(VarValue, VarValue)>>, FeatureError> {
        // The anchors that exist at the same places share a model.
        let mut groups: BTreeMap<Vec<usize>, Vec<(usize, Vec<Point16>)>> = BTreeMap::new();
        for (slot, anchor) in wanted.iter().enumerate() {
            let (at, points): (Vec<usize>, Vec<Point16>) = self.values(anchor).into_iter().unzip();
            if !at.is_empty() {
                groups.entry(at).or_default().push((slot, points));
            }
        }
        let mut out: Vec<Option<(VarValue, VarValue)>> = vec![None; wanted.len()];
        for (at, members) in groups {
            let own;
            let layout = if at.iter().copied().eq(0..self.layout.masters().len()) {
                self.layout
            } else {
                own = self.layout.over(at.iter().filter_map(|&p| self.places.get(p).map(|m| VarMaster::clone(m))).collect())?;
                &own
            };
            let row = |m: usize| -> Vec<f64> {
                members
                    .iter()
                    .flat_map(|(_, points)| {
                        let (x, y) = points.get(m).copied().unwrap_or_default();
                        [f64::from(x), f64::from(y)]
                    })
                    .collect()
            };
            let resolved = layout.resolve(&(0..at.len()).map(row).collect::<Vec<_>>())?;
            for ((slot, _), [x, y]) in members.iter().zip(resolved.as_chunks::<2>().0) {
                if let Some(o) = out.get_mut(*slot) {
                    *o = Some((x.clone(), y.clone()));
                }
            }
        }
        Ok(out)
    }

    /// Warns about the anchors that some master with a layer of the glyph lacks: those of `used`,
    /// which vary over the other sources, and those the origin lacks, which the font cannot have.
    /// `groups` are the names marks attach by in the font; `cursive` and `carets` say whether the
    /// font has cursive attachment and ligature carets.
    pub(crate) fn report(&self, used: &[AnchorRef], groups: &HashSet<String>, cursive: bool, carets: bool, warnings: &mut Vec<String>) {
        let masters = self.layout.masters().len();
        let glyph_name = |gid: GlyphId16| self.names.get(usize::from(gid.to_u16())).copied().unwrap_or_default();
        let master_id = |place: usize| self.places.get(place).map_or("", |m| m.id.as_str());

        let mut shown = Vec::new();
        let mut count = 0usize;
        for (gid, name) in used.iter().collect::<BTreeSet<_>>() {
            let lacks = |(place, anchors): &&(usize, BTreeMap<String, Point16>)| *place < masters && !anchors.contains_key(name);
            let Some((place, _)) = self.glyph(*gid).and_then(|g| g.at.iter().find(lacks)) else { continue };
            count += 1;
            if shown.len() < NAMED_IN_WARNING {
                shown.push(format!("`{name}` of `{}` (not in master `{}`)", glyph_name(*gid), master_id(*place)));
            }
        }
        if count > 0 {
            warnings.push(format!(
                "{count} {anchors}: {}",
                listed(&shown, count),
                anchors = glyphcraft_model::noun(
                    count,
                    "anchor is not in every master, so it varies over the layers that have it",
                    "anchors are not in every master, so they vary over the layers that have them"
                )
            ));
        }

        let attaches = |name: &str| match anchor_kind(name) {
            Ok(AnchorKind::Base(g) | AnchorKind::Mark(g) | AnchorKind::Ligature { group: g, .. }) => groups.contains(&g),
            Ok(AnchorKind::CursiveEntry(_) | AnchorKind::CursiveExit(_)) => cursive,
            Ok(AnchorKind::Caret(_) | AnchorKind::VCaret(_)) => carets,
            Ok(AnchorKind::ComponentMarker(_)) | Err(_) => false,
        };
        let mut shown = Vec::new();
        let mut count = 0usize;
        for (g, glyph) in self.glyphs.iter().zip(&self.names) {
            let Some((0, origin)) = g.at.first() else { continue };
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            for (place, anchors) in g.at.iter().filter(|(place, _)| *place < masters) {
                for name in anchors.keys().filter(|n| !origin.contains_key(*n) && attaches(n)) {
                    if !seen.insert(name) {
                        continue;
                    }
                    count += 1;
                    if shown.len() < NAMED_IN_WARNING {
                        shown.push(format!("`{name}` of `{glyph}` (in master `{}`)", master_id(*place)));
                    }
                }
            }
        }
        if count > 0 {
            warnings.push(format!(
                "{count} {anchors}: {}",
                listed(&shown, count),
                anchors = glyphcraft_model::noun(
                    count,
                    "anchor is not in the default master, so the font does not have it",
                    "anchors are not in the default master, so the font does not have them"
                )
            ));
        }
    }
}

#[cfg(test)]
#[path = "mark_sources_tests.rs"]
mod tests;
