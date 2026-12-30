//! PostScript hints of an opened CFF font: its stems become numeric layer hints and its Private
//! dict becomes zones, stems and the blue parameters (`docs/plans/M10.md` § 3 › Imported
//! hinting).
//!
//! Rows: `open.postscriptHintsPreserved`.
//!
//! The `CFF ` table is a CFF font program, so it is read as a bare CFF font is
//! ([`crate::bare_cff::read_cff`]) and its hints are taken over as a Type 1 font's are
//! ([`crate::type1`]):
//!
//! | In the font | In the document |
//! |---|---|
//! | the stems a glyph's charstring declares (`hstem`, `vstem`, their `hm` forms, the stems a `hintmask` implies), whether or not a hint mask selects them | the glyph's distinct stems as numeric hints on its layer, in declaration order, at most [`MAX_IMPORTED_STEMS`]; a width of −20 or −21 as a top or bottom ghost hint. Hint replacement and counter hints are not kept: export builds the masks again |
//! | BlueValues | the first zone that holds the baseline as the baseline's overshoot; a zone starting at the ascender, cap height or x-height as that metric's overshoot; any other as an alignment zone of the master |
//! | OtherBlues | a zone ending at the descender as its overshoot; any other as an alignment zone |
//! | StdHW, StdVW, then the rest of StemSnapH, StemSnapV | the font's stems, `hStem0`… and `vStem0`…, with the master's widths |
//! | BlueScale, BlueShift, BlueFuzz | the blueScale, blueShift and blueFuzz parameters of the master, when the dict sets them |
//! | FamilyBlues, FamilyOtherBlues | the font's Family Alignment Zones parameter: a zone from each FamilyBlues pair (position its lower edge) and from each FamilyOtherBlues pair (position its upper edge, size negative), so an export writes the same lists |
//!
//! The hints are numbers, not linked to nodes, as the handbook says of imported hints. A font
//! whose `CFF ` table cannot be read this way keeps its outlines without hints, with a warning.
//!
//! A variable `CFF2` font ([`Cff2Hints`]) gets the same at each master: the Private DICT's
//! numbers with every `blend` evaluated at the master's location give that master's zones,
//! stems and blue parameters, and each glyph's charstring evaluated there gives that master
//! layer's stems, all in whole units as the outlines are. A stem repeats only when it repeats at
//! every master, so the masters keep the same stems. The Private DICT read is the first font DICT's. A glyph's `vsindex` and its
//! blends are followed by the charstring reader of read-fonts, which also bounds their size. A `CFF2` font without axes is
//! read the same way, as one master.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_hinting::settings::FAMILY_ALIGNMENT_ZONES;
use glyphcraft_model::plist::{Array, Dict, Number, Value};
use glyphcraft_model::{AlignmentZone, Font, Hint, MAX_COORDINATE, MetricId, Params, StemDef, metric};
use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::ps::cff::blend::BlendState;
use skrifa::raw::ps::cff::dict::{self, Entry};
use skrifa::raw::ps::cff::index::Index;
use skrifa::raw::ps::cs::CommandSink;
use skrifa::raw::ps::hinting::Blues;
use skrifa::raw::types::{F2Dot14, Fixed, GlyphId, Tag};
use skrifa::raw::{FontRef, TableProvider};

use crate::DecompileError;
use crate::type1::{PrivateDict, PsOp, StemKind, layer_hints, stem_hints};
use crate::variable::MAX_OPENED_HINTS;

/// Most stem hints read from one charstring (the Type 2 limit).
pub const MAX_IMPORTED_STEMS: usize = 96;

/// Adds the CFF hints of `sfnt` to `font` (one master, glyphs in the font's order). A font
/// without a `CFF ` or `CFF2` table, or without hints, is left alone. What cannot be read goes to
/// `warnings`; only a model error fails.
pub fn import(sfnt: &FontRef, font: &mut Font, warnings: &mut Vec<String>) -> Result<(), DecompileError> {
    let Some(data) = sfnt.table_data(Tag::new(b"CFF ")) else { return import_static_cff2(sfnt, font, warnings) };
    // The outlines were read already; what this second reading finds wrong with them is not
    // news to the user.
    let mut ignored = Vec::new();
    let ps = match crate::bare_cff::read_cff(data.as_bytes(), &mut ignored) {
        Ok(ps) => ps,
        Err(e) => {
            warnings.push(format!("the PostScript hints were not kept: {e}"));
            return Ok(());
        }
    };

    crate::cid::import(&ps, font, warnings);
    if ps.glyphs.len() == font.glyphs.as_arcs().len() {
        let mut cut = 0usize;
        for (gid, g) in ps.glyphs.iter().enumerate() {
            let mut hints = layer_hints(g);
            if hints.is_empty() {
                continue;
            }
            if hints.len() > MAX_IMPORTED_STEMS {
                hints.truncate(MAX_IMPORTED_STEMS);
                cut += 1;
            }
            let Some(mut glyph) = font.glyphs.get_mut_at(gid) else { continue };
            if let Some(layer) = glyph.layers.first_mut() {
                layer.info.hints = hints;
            }
        }
        if cut > 0 {
            warnings.push(format!("{cut} glyphs have more than {MAX_IMPORTED_STEMS} stem hints; the first {MAX_IMPORTED_STEMS} of each were kept"));
        }
    } else {
        warnings.push("the CFF table and the font disagree on the number of glyphs, so the glyphs' PostScript hints were not kept".into());
    }

    private_dict(&ps.private, font, 0, warnings);
    font.check()?;
    Ok(())
}

/// The hints of a font with a `CFF2` table and no axes. A font with axes gets them at each master
/// ([`import_cff2_master`]).
fn import_static_cff2(sfnt: &FontRef, font: &mut Font, warnings: &mut Vec<String>) -> Result<(), DecompileError> {
    if sfnt.fvar().is_ok() {
        return Ok(());
    }
    let Some(hints) = Cff2Hints::new(sfnt) else { return Ok(()) };
    let (mut held, mut unhinted) = (0usize, 0usize);
    for gid in 0..font.glyphs.len() {
        if held > MAX_OPENED_HINTS {
            unhinted += 1;
            continue;
        }
        let Ok(id) = u32::try_from(gid) else { break };
        let stems = hints.glyph_hints(id, &[&[]]).into_iter().next().unwrap_or_default();
        if stems.is_empty() {
            continue;
        }
        held = held.saturating_add(stems.len());
        let Some(mut glyph) = font.glyphs.get_mut_at(gid) else { continue };
        if let Some(layer) = glyph.layers.first_mut() {
            layer.info.hints = stems;
        }
    }
    if unhinted > 0 {
        let glyphs = glyphcraft_model::noun(unhinted, "glyph was", "glyphs were");
        warnings.push(format!("{unhinted} {glyphs} opened without PostScript stem hints: the font would hold more than {MAX_OPENED_HINTS}"));
    }
    import_cff2_master(&hints, &[], font, 0, warnings);
    font.check()?;
    Ok(())
}

pub(crate) fn usable(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_COORDINATE
}

/// The stem widths of one direction, the standard width first: that is the stem an export writes
/// as StdHW or StdVW, beside the sorted list.
pub(crate) fn stem_widths(snaps: &[f64], standard: Option<f64>) -> Vec<f64> {
    let mut widths: Vec<f64> = snaps.iter().copied().filter(|w| usable(*w)).collect();
    if let Some(standard) = standard.filter(|w| usable(*w)) {
        // A blended width can differ from its entry in the list by a fraction.
        let same = |tolerance: f64| widths.iter().position(|w| (w - standard).abs() <= tolerance);
        if let Some(at) = same(0.0).or_else(|| same(0.5)) {
            widths.remove(at);
        }
        widths.insert(0, standard);
    }
    widths
}

/// What of the Private dict becomes a font parameter: the family zones and ForceBold.
pub(crate) fn private_params(p: &PrivateDict, params: &mut Params) {
    // The compiler writes FamilyBlues and FamilyOtherBlues from this parameter by the master zones'
    // rule: a top zone and the baseline from FamilyBlues, a bottom zone from FamilyOtherBlues.
    let family: Vec<Value> = pairs(&p.family_blues)
        .into_iter()
        .map(|(lo, hi)| (lo, hi - lo))
        .chain(pairs(&p.family_other_blues).into_iter().map(|(lo, hi)| (hi, lo - hi)))
        .map(|(pos, size)| {
            let mut zone = Dict::new();
            zone.insert("pos", number(pos));
            zone.insert("size", number(size));
            Value::Dict(zone)
        })
        .collect();
    if !family.is_empty() {
        params.set(FAMILY_ALIGNMENT_ZONES, Value::Array(Array { items: family, ..Default::default() }));
    }
    if p.force_bold == Some(true) {
        params.set("postscriptForceBold", Value::Number(Number::int(1)));
    }
}

/// The (lower, upper) edges of a list of blue values.
pub(crate) fn pairs(v: &[f64]) -> Vec<(f64, f64)> {
    v.as_chunks::<2>().0.iter().map(|&[a, b]| (a, b)).filter(|(a, b)| usable(*a) && usable(*b)).collect()
}

pub(crate) fn number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        Value::Number(Number::int(v as i64))
    } else {
        Value::Number(Number::float(v).unwrap_or_else(|| Number::int(0)))
    }
}

/// The Private dict as zones, stems and blue parameters of master number `index`. The first
/// master defines the font's stems; another master's widths follow them, or are left out with a
/// warning when its stems differ in number or direction.
fn private_dict(p: &PrivateDict, font: &mut Font, index: usize, warnings: &mut Vec<String>) {
    let slot = |kind: &str| font.metrics.iter().find(|d| d.is_plain(kind)).map(|d| d.id);
    let [baseline, descender] = [slot(metric::BASELINE), slot(metric::DESCENDER)];
    let tops: Vec<MetricId> = [metric::ASCENDER, metric::CAP_HEIGHT, metric::X_HEIGHT].into_iter().filter_map(slot).collect();

    let mut stems = Vec::new();
    let mut widths = Vec::new();
    for (horizontal, snaps, std) in [(true, &p.stem_snap_h, p.std_hw), (false, &p.stem_snap_v, p.std_vw)] {
        for (i, w) in stem_widths(snaps, std).into_iter().enumerate() {
            stems.push(StemDef { name: format!("{}Stem{i}", if horizontal { 'h' } else { 'v' }), horizontal, ..Default::default() });
            widths.push(w);
        }
    }

    let label = font.masters.get(index).map(|m| font.master_label(m).to_string()).unwrap_or_default();
    let masters = Arc::make_mut(&mut font.masters);
    let Some(master) = masters.get_mut(index) else { return };
    let mut zones = Vec::new();
    let mut baseline_taken = false;
    for (lo, hi) in pairs(&p.blue_values) {
        if !baseline_taken && lo <= 0.0 && hi >= 0.0 {
            baseline_taken = true;
            if let Some(v) = baseline.and_then(|id| master.metric_values.on_mut(id)).filter(|v| v.over == 0.0) {
                v.over = lo;
                continue;
            }
        }
        let at = tops.iter().copied().find(|id| master.metric_values.on(*id).is_some_and(|v| v.pos == lo && v.over == 0.0));
        match at.and_then(|id| master.metric_values.on_mut(id)) {
            Some(v) => v.over = hi - lo,
            None => zones.push(AlignmentZone { pos: lo, size: hi - lo }),
        }
    }
    for (lo, hi) in pairs(&p.other_blues) {
        match descender.and_then(|id| master.metric_values.on_mut(id)).filter(|v| v.pos == hi && v.over == 0.0) {
            Some(v) => v.over = lo - hi,
            None => zones.push(AlignmentZone { pos: hi, size: lo - hi }),
        }
    }
    master.zones.extend(zones);
    if !stems.is_empty() {
        if index == 0 && font.stems.is_empty() {
            font.stems = stems.into();
            master.stem_values = font.stems.at(widths);
        } else if index > 0 {
            let same = font.stems.len() == stems.len() && font.stems.iter().zip(&stems).all(|(a, b)| a.horizontal == b.horizontal);
            if same {
                master.stem_values = font.stems.at(widths);
            } else {
                warnings.push(format!("the stem widths of master `{label}` do not match the default master's stems, so they were not kept"));
            }
        }
    }
    for (key, v) in [("blueScale", p.blue_scale), ("blueShift", p.blue_shift), ("blueFuzz", p.blue_fuzz)] {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            master.params.set(key, number(v));
        }
    }
    // The parameters are the font's, so the default master's values are the ones kept.
    if index == 0 {
        private_params(p, &mut Arc::make_mut(&mut font.info).params);
    }
}

/// The hints of a `CFF2` table, read at any location of the designspace.
pub struct Cff2Hints<'a> {
    cff: CffFontRef<'a>,
    data: &'a [u8],
    /// The first font DICT's Private DICT.
    private: Option<Range<usize>>,
}

/// A blended value in whole units, rounded half up as OpenType rounds.
fn whole(v: Fixed) -> f64 {
    (v.to_f64() + 0.5).floor()
}

/// Collects the stems a charstring declares.
#[derive(Default)]
struct StemSink {
    stems: Vec<PsOp>,
}

impl CommandSink for StemSink {
    fn move_to(&mut self, _: Fixed, _: Fixed) {}
    fn line_to(&mut self, _: Fixed, _: Fixed) {}
    fn curve_to(&mut self, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed) {}
    fn close(&mut self) {}
    // The evaluator hands over the two edges of a stem, not its width.
    fn hstem(&mut self, y: Fixed, dy: Fixed) {
        let (a, b) = (whole(y), whole(dy));
        self.stems.push(PsOp::HStem { y: a, dy: b - a, kind: StemKind::Stem });
    }
    fn vstem(&mut self, x: Fixed, dx: Fixed) {
        let (a, b) = (whole(x), whole(dx));
        self.stems.push(PsOp::VStem { x: a, dx: b - a, kind: StemKind::Stem });
    }
}

impl<'a> Cff2Hints<'a> {
    /// The `CFF2` table of `sfnt`, or `None` when the font has none or it cannot be read.
    pub fn new(sfnt: &FontRef<'a>) -> Option<Self> {
        let data: &'a [u8] = sfnt.table_data(Tag::new(b"CFF2"))?.as_bytes();
        let cff = CffFontRef::new_cff2(data, None).ok()?;
        let top = sfnt.cff2().ok()?.top_dict_data();
        let fd_array = dict::entries(top, None).filter_map(Result::ok).find_map(|e| match e {
            Entry::FdArrayOffset(offset) => Some(offset),
            _ => None,
        })?;
        let fonts = Index::new(data.get(fd_array..)?, true).ok()?;
        let private = fonts.get(0).and_then(|font_dict| {
            dict::entries(font_dict, None).filter_map(Result::ok).find_map(|e| match e {
                Entry::PrivateDictRange(range) => Some(range),
                _ => None,
            })
        });
        Some(Self { cff, data, private })
    }

    /// The Private DICT with its blends evaluated at `coords` (normalized, one per axis), or
    /// `None` when the font has no readable Private DICT.
    pub fn private_dict(&self, coords: &[F2Dot14]) -> Option<PrivateDict> {
        let bytes = self.data.get(self.private.clone()?)?;
        let blend = match self.cff.var_store() {
            Some(store) => Some(BlendState::new(store.clone(), coords, 0).ok()?),
            None => None,
        };
        let pairs = |b: &Blues| -> Vec<f64> { b.values().iter().flat_map(|(lo, hi)| [whole(*lo), whole(*hi)]).collect() };
        let mut p = PrivateDict::default();
        for entry in dict::entries(bytes, blend).filter_map(Result::ok) {
            match entry {
                Entry::BlueValues(b) => p.blue_values = pairs(&b),
                Entry::OtherBlues(b) => p.other_blues = pairs(&b),
                Entry::FamilyBlues(b) => p.family_blues = pairs(&b),
                Entry::FamilyOtherBlues(b) => p.family_other_blues = pairs(&b),
                // 16.16 numbers: six decimals are what the dict held.
                Entry::BlueScale(v) => p.blue_scale = Some((v.to_f64() * 1e6).round() / 1e6),
                Entry::BlueShift(v) => p.blue_shift = Some(v.to_f64()),
                Entry::BlueFuzz(v) => p.blue_fuzz = Some(v.to_f64()),
                Entry::StdHw(v) => p.std_hw = Some(v.to_f64()),
                Entry::StdVw(v) => p.std_vw = Some(v.to_f64()),
                Entry::StemSnapH(s) => p.stem_snap_h = s.values().iter().map(|v| v.to_f64()).collect(),
                Entry::StemSnapV(s) => p.stem_snap_v = s.values().iter().map(|v| v.to_f64()).collect(),
                _ => {}
            }
        }
        Some(p)
    }

    /// The stems glyph `gid`'s charstring declares at each of `locations`, as numeric layer hints
    /// (at most [`MAX_IMPORTED_STEMS`] each). A stem the charstring declares again is left out when
    /// it is the same at every location. A charstring that cannot be evaluated gives none.
    pub fn glyph_hints(&self, gid: u32, locations: &[&[F2Dot14]]) -> Vec<Vec<Hint>> {
        let at: Vec<Vec<PsOp>> = locations.iter().map(|coords| self.stems(gid, coords)).collect();
        let count = at.first().map_or(0, Vec::len);
        if at.iter().any(|stems| stems.len() != count) {
            return vec![Vec::new(); locations.len()];
        }
        let mut seen: HashSet<Vec<(bool, u64, u64)>> = HashSet::new();
        let mut keep: Vec<bool> = (0..count).map(|i| seen.insert(at.iter().filter_map(|stems| stems.get(i).and_then(stem_key)).collect())).collect();
        let mut kept = 0usize;
        for k in &mut keep {
            kept += usize::from(*k);
            *k &= kept <= MAX_IMPORTED_STEMS;
        }
        at.into_iter()
            .map(|stems| {
                let distinct: Vec<PsOp> = stems.into_iter().zip(&keep).filter(|(_, k)| **k).map(|(s, _)| s).collect();
                stem_hints(&distinct)
            })
            .collect()
    }

    /// The stems of glyph `gid` at `coords`, in declaration order.
    fn stems(&self, gid: u32, coords: &[F2Dot14]) -> Vec<PsOp> {
        let id = GlyphId::new(gid);
        let Some(index) = self.cff.subfont_index(id) else { return Vec::new() };
        let Ok(subfont) = self.cff.subfont(index, coords) else { return Vec::new() };
        let mut sink = StemSink::default();
        if self.cff.evaluate_charstring(&subfont, id, coords, &mut sink).is_err() {
            return Vec::new();
        }
        sink.stems
    }
}

/// What tells two stems apart: direction, position and width.
fn stem_key(op: &PsOp) -> Option<(bool, u64, u64)> {
    match op {
        PsOp::HStem { y, dy, .. } => Some((true, y.to_bits(), dy.to_bits())),
        PsOp::VStem { x, dx, .. } => Some((false, x.to_bits(), dx.to_bits())),
        _ => None,
    }
}

/// Gives master number `index` of `font` the zones, stems and blue parameters its location has
/// in the font's `CFF2` Private DICT. Run after the masters' metric values are set, since a
/// zone is matched to a metric by position.
pub fn import_cff2_master(hints: &Cff2Hints, coords: &[F2Dot14], font: &mut Font, index: usize, warnings: &mut Vec<String>) {
    if let Some(p) = hints.private_dict(coords) {
        private_dict(&p, font, index, warnings);
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_compile::{Flavour, Options, compile};
    use glyphcraft_hinting::{Edge, PsHint, PsHintKind, ps_hints, set_ps_hints};
    use glyphcraft_model::{Path, Shape, Target};

    use super::*;

    /// `l`, a stem from x 100 to 180 and 0 to 700 high, hinted with a vertical stem, a
    /// horizontal stem and a top ghost; the font has the default zones (16 units at every
    /// metric) and a horizontal stem of 40 and a vertical one of 80.
    fn hinted() -> Font {
        let mut f = Font::new("Hint Back");
        {
            let mut l = f.glyph_mut("l").unwrap();
            l.layers[0].shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 180.0, 700.0))];
            let hints = [
                PsHint::stem(false, Edge::Value(100.0), Edge::Value(180.0)),
                PsHint::stem(true, Edge::Value(0.0), Edge::Value(40.0)),
                PsHint::ghost(true, Edge::Value(700.0)),
            ];
            set_ps_hints(&mut l.layers[0], &hints).unwrap();
        }
        f.stems = vec![
            StemDef { name: "bar".into(), horizontal: true, ..Default::default() },
            StemDef { name: "stem".into(), horizontal: false, ..Default::default() },
        ]
        .into();
        Arc::make_mut(&mut f.masters)[0].stem_values = glyphcraft_model::Keyed::as_read(vec![40.0, 80.0]);
        f
    }

    #[test]
    fn an_opened_cff_font_keeps_its_stem_hints_zones_and_stems() {
        let source = hinted();
        let out = compile(&source, &Target::Master("m01".into()), Flavour::Cff, &Options::default()).unwrap();
        let d = crate::decompile(&out.bytes, None).unwrap();
        let f = d.font;

        // Stem hints, as numbers.
        let layer = f.glyph("l").unwrap().layers[0].clone();
        let got: Vec<(bool, PsHintKind, (f64, f64))> =
            ps_hints(&layer).unwrap().into_iter().map(|(_, h)| (h.horizontal, h.kind, h.edges(&layer).unwrap())).collect();
        let want = [(false, PsHintKind::Stem, (100.0, 180.0)), (true, PsHintKind::Stem, (0.0, 40.0)), (true, PsHintKind::GhostTop, (700.0, 700.0))];
        assert_eq!(got.len(), want.len(), "{got:?}");
        assert!(want.iter().all(|w| got.contains(w)), "{got:?}");
        assert!(ps_hints(&layer).unwrap().iter().all(|(_, h)| !matches!(h.origin, Edge::Node(_))), "imported hints are not linked to nodes");
        assert!(f.glyph("o").unwrap().layers[0].info.hints.is_empty(), "an unhinted glyph stays unhinted");

        // Zones: each metric gets its overshoot back.
        let m = f.default_master().unwrap();
        for kind in [metric::ASCENDER, metric::CAP_HEIGHT, metric::X_HEIGHT, metric::BASELINE, metric::DESCENDER] {
            let want = if matches!(kind, metric::BASELINE | metric::DESCENDER) { -16.0 } else { 16.0 };
            assert_eq!(f.metric(m, kind).map(|v| v.over), Some(want), "{kind}");
        }
        assert!(m.zones.is_empty(), "{:?}", m.zones);

        // Stems.
        let stems: Vec<(bool, f64)> = f.stems.with(&m.stem_values).map(|(s, w)| (s.horizontal, *w)).collect();
        assert_eq!(stems, vec![(true, 40.0), (false, 80.0)]);
        assert!(!d.warnings.iter().any(|w| w.contains("hints were not kept")), "{:?}", d.warnings);
    }

    #[test]
    fn the_standard_stems_and_force_bold_come_back_as_they_were_exported() {
        let mut source = hinted();
        let stem = |name: &str, horizontal: bool| StemDef { name: name.into(), horizontal, ..Default::default() };
        source.stems = vec![stem("bar", true), stem("thin", true), stem("stem", false), stem("hairline", false)].into();
        Arc::make_mut(&mut source.masters)[0].stem_values = glyphcraft_model::Keyed::as_read(vec![50.0, 40.0, 80.0, 30.0]);
        Arc::make_mut(&mut source.info).params.set("postscriptForceBold", Value::Number(Number::int(1)));
        let private = |font: &Font| {
            let out = compile(font, &Target::Master("m01".into()), Flavour::Cff, &Options::default()).unwrap();
            let sfnt = FontRef::new(&out.bytes).unwrap();
            let table = sfnt.table_data(Tag::new(b"CFF ")).unwrap();
            let p = crate::bare_cff::read_cff(table.as_bytes(), &mut Vec::new()).unwrap().private;
            (out.bytes, p)
        };
        let (bytes, first) = private(&source);
        assert_eq!((first.std_hw, first.std_vw, first.force_bold), (Some(50.0), Some(80.0), Some(true)));
        let back = crate::decompile(&bytes, None).unwrap().font;
        assert_eq!(*back.default_master().unwrap().stem_values.in_order(&back.stems), [50.0, 40.0, 80.0, 30.0]);
        assert_eq!(private(&back).1, first);
    }

    #[test]
    fn family_blues_come_back_as_family_alignment_zones_and_export_the_same_lists() {
        let mut source = hinted();
        let zone = |pos: f64, size: f64| {
            let mut d = Dict::new();
            d.insert("pos", number(pos));
            d.insert("size", number(size));
            Value::Dict(d)
        };
        let zones = Value::Array(Array { items: vec![zone(0.0, -12.0), zone(700.0, 12.0), zone(-250.0, -10.0)], ..Default::default() });
        Arc::make_mut(&mut source.info).params.set(FAMILY_ALIGNMENT_ZONES, zones);
        let out = compile(&source, &Target::Master("m01".into()), Flavour::Cff, &Options::default()).unwrap();
        let private = |bytes: &[u8]| {
            let font = FontRef::new(bytes).unwrap();
            let data = font.table_data(Tag::new(b"CFF ")).unwrap();
            crate::bare_cff::read_cff(data.as_bytes(), &mut Vec::new()).unwrap().private
        };
        let written = private(&out.bytes);
        assert_eq!(written.family_blues, [-12.0, 0.0, 700.0, 712.0]);
        assert_eq!(written.family_other_blues, [-260.0, -250.0]);

        let d = crate::decompile(&out.bytes, None).unwrap();
        assert!(d.font.info.params.get(FAMILY_ALIGNMENT_ZONES).is_some());
        assert!(!d.warnings.iter().any(|w| w.contains("FamilyBlues")), "{:?}", d.warnings);
        let again = compile(&d.font, &Target::Master("m01".into()), Flavour::Cff, &Options::default()).unwrap();
        let rewritten = private(&again.bytes);
        assert_eq!((rewritten.family_blues, rewritten.family_other_blues), (written.family_blues, written.family_other_blues));
    }

    #[test]
    fn a_truetype_font_has_no_cff_hints_to_read() {
        let out = glyphcraft_compile::compile_ttf(&hinted(), &Options::default()).unwrap();
        let d = crate::decompile(&out.bytes, None).unwrap();
        assert!(d.font.glyph("l").unwrap().layers[0].info.hints.is_empty());
        assert!(d.font.stems.is_empty());
    }
}
