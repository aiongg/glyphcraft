//! Evaluating the CFF and CFF2 charstrings of a font under one budget. read-fonts stops a single
//! charstring at a million operations, but nested subroutines let a small font ask for that in
//! every glyph, at every master.

use std::cell::Cell;

use skrifa::raw::ps::cff::blend::BlendState;
use skrifa::raw::ps::cff::index::Index;
use skrifa::raw::ps::cff::{CffFontRef, Subfont};
use skrifa::raw::ps::cs::{self, CharstringContext, CharstringKind, CommandSink, NopFilterSink};
use skrifa::raw::ps::error::Error;
use skrifa::raw::ps::transform::Transform;
use skrifa::raw::types::{F2Dot14, Fixed, GlyphId, Tag};
use skrifa::raw::{FontRef, TableProvider};

use glyphcraft_model::{NodeKind, Path};

use crate::{CubicPen, DecompileError, Segment, contour};

/// Most bytes of charstrings and subroutines one pass over a font's glyphs runs, a subroutine
/// counting at each call. An operation takes at least one byte, so this bounds the operations too.
pub const MAX_CHARSTRING_WORK: usize = 1 << 28;

/// Why [`evaluate`] stopped.
#[derive(Debug)]
pub enum Stopped {
    /// The budget ran out.
    Budget,
    /// The charstring cannot be read.
    Unreadable(Error),
}

/// What is left of a budget while one charstring runs.
struct Budget {
    left: Cell<usize>,
    spent: Cell<bool>,
}

impl Budget {
    /// Takes the bytes of `code`, at least one.
    fn run(&self, code: &[u8]) -> Result<(), Error> {
        self.take(code.len().max(1))
    }

    fn take(&self, n: usize) -> Result<(), Error> {
        match self.left.get().checked_sub(n) {
            Some(left) => {
                self.left.set(left);
                Ok(())
            }
            None => {
                self.spent.set(true);
                Err(Error::Malformed)
            }
        }
    }
}

/// read-fonts' own context, charging what it hands out to the budget.
struct Counted<'a, C> {
    inner: C,
    budget: &'a Budget,
    glyphs: usize,
}

impl<C: CharstringContext> CharstringContext for Counted<'_, C> {
    fn kind(&self) -> CharstringKind {
        self.inner.kind()
    }

    fn seac_components(&self, base_code: i32, accent_code: i32) -> Result<[&[u8]; 2], Error> {
        // The charset is searched for both parts.
        self.budget.take(self.glyphs)?;
        let parts = self.inner.seac_components(base_code, accent_code)?;
        for part in parts {
            self.budget.run(part)?;
        }
        Ok(parts)
    }

    fn global_subr(&self, index: i32) -> Result<&[u8], Error> {
        let code = self.inner.global_subr(index)?;
        self.budget.run(code)?;
        Ok(code)
    }

    fn subr(&self, index: i32) -> Result<&[u8], Error> {
        let code = self.inner.subr(index)?;
        self.budget.run(code)?;
        Ok(code)
    }
}

/// [`CffFontRef::evaluate_charstring`], taking the work from `left` (start a pass over the font
/// at [`MAX_CHARSTRING_WORK`]). The budget counts what a charstring that fails ran before.
pub fn evaluate(
    cff: &CffFontRef<'_>,
    subfont: &Subfont,
    gid: GlyphId,
    coords: &[F2Dot14],
    sink: &mut impl CommandSink,
    left: &mut usize,
) -> Result<Option<Fixed>, Stopped> {
    let subrs = match subfont.subrs_offset() {
        0 => Index::Empty,
        at => {
            let data = cff.data().get(at as usize..).ok_or(Stopped::Unreadable(Error::Malformed))?;
            Index::new(data, cff.version() == 2).map_err(Stopped::Unreadable)?
        }
    };
    let charstrings = cff.charstrings();
    let code = charstrings.get(gid.to_u32() as usize).ok_or(Stopped::Unreadable(Error::Malformed))?;
    let blend = cff.var_store().and_then(|store| BlendState::new(store.clone(), coords, subfont.vs_index()).ok());
    let budget = Budget { left: Cell::new(*left), spent: Cell::new(false) };
    let context = Counted { inner: (cff.data(), charstrings, cff.global_subrs(), &subrs), budget: &budget, glyphs: cff.num_glyphs() as usize };
    let ran = budget.run(code).and_then(|()| cs::evaluate(&context, blend, code, sink));
    *left = budget.left.get();
    match ran {
        Ok(Some(width)) => Ok(Some(width + subfont.nominal_width())),
        Ok(None) => Ok(subfont.default_width()),
        Err(_) if budget.spent.get() => Err(Stopped::Budget),
        Err(e) => Err(Stopped::Unreadable(e)),
    }
}

/// The outlines of a font's `CFF2` or `CFF ` table with the fractions their charstrings hold.
/// skrifa drops the fraction of every coordinate of an unscaled outline, as FreeType does.
pub(crate) struct Outlines<'a> {
    cff: CffFontRef<'a>,
    whole: bool,
}

impl<'a> Outlines<'a> {
    /// `None` when skrifa draws the font from another table or the table cannot be read. `whole`:
    /// round every coordinate to a whole unit, half up.
    pub(crate) fn new(sfnt: &FontRef<'a>, units_per_em: u16, whole: bool) -> Option<Self> {
        let table = |tag: &[u8; 4]| sfnt.table_data(Tag::new(tag)).map(|d| d.as_bytes());
        if table(b"VARC").is_some() || table(b"glyf").is_some() {
            return None;
        }
        let upem = Some(i32::from(units_per_em));
        let cff = table(b"CFF2")
            .and_then(|data| CffFontRef::new_cff2(data, upem).ok())
            .or_else(|| table(b"CFF ").and_then(|data| CffFontRef::new_cff(data, 0, upem).ok()))?;
        Some(Self { cff, whole })
    }

    /// The contours of glyph `gid` at `coords`. `None` when its charstring cannot be read, or when
    /// a FontMatrix changes its units: skrifa applies one. The caller has run [`check`] at `coords`.
    pub(crate) fn draw(&self, gid: GlyphId, coords: &[F2Dot14]) -> Option<Vec<Path>> {
        let subfont = self.cff.subfont(self.cff.subfont_index(gid).unwrap_or(0), coords).ok()?;
        if self.cff.transform(&subfont, None) != Transform::IDENTITY {
            return None;
        }
        let mut sink = PathSink { pen: CubicPen::default(), whole: self.whole };
        self.cff.evaluate_charstring(&subfont, gid, coords, &mut NopFilterSink::new(&mut sink)).ok()?;
        Some(sink.pen.finish())
    }

    /// The contours of glyph `gid` at each of `places`, in whole units and with the same points at
    /// every place, so that they still interpolate. A line without a length and the return to the
    /// start are left out only where that holds at all the places. `None` as for [`Self::draw`].
    pub(crate) fn draw_matching(&self, gid: GlyphId, places: &[&[F2Dot14]]) -> Option<Vec<Vec<Path>>> {
        let mut drawn = Vec::with_capacity(places.len());
        for coords in places {
            let subfont = self.cff.subfont(self.cff.subfont_index(gid).unwrap_or(0), coords).ok()?;
            if self.cff.transform(&subfont, None) != Transform::IDENTITY {
                return None;
            }
            let mut sink = RawSink::default();
            self.cff.evaluate_charstring(&subfont, gid, coords, &mut sink).ok()?;
            drawn.push(sink.contours.into_iter());
        }
        let mut paths: Vec<Vec<Path>> = places.iter().map(|_| Vec::new()).collect();
        // One charstring has the same operators everywhere, so the contours come in step.
        loop {
            let mut contours: Vec<RawContour> = drawn.iter_mut().filter_map(Iterator::next).collect();
            if contours.is_empty() {
                return Some(paths);
            }
            let first = contours.first()?;
            let count = first.segments.len();
            let same = |c: &RawContour| c.segments.iter().map(|s| s.2).eq(first.segments.iter().map(|s| s.2));
            if contours.len() != places.len() || !contours.iter().all(same) {
                return None;
            }
            let without_length: Vec<bool> = (0..count).map(|i| contours.iter().all(|c| c.is_point(i))).collect();
            for c in &mut contours {
                let mut drop = without_length.iter();
                c.segments.retain(|_| !drop.next().copied().unwrap_or(false));
            }
            let closes = contours.iter().all(|c| c.segments.last().is_some_and(|(_, end, _)| near(*end, c.start)));
            for (c, paths) in contours.into_iter().zip(&mut paths) {
                let segments = c.segments.into_iter().map(|(offs, end, kind)| (offs.into_iter().map(whole).collect(), whole(end), kind)).collect();
                paths.extend(contour(whole(c.start), segments, closes));
            }
        }
    }
}

/// The whole units a place is rounded to, half up.
fn whole((x, y): (f64, f64)) -> (f64, f64) {
    ((x + 0.5).floor(), (y + 0.5).floor())
}

/// Whether two places are one: the sums of blended numbers are off by a few 65536ths.
fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1.0 / 64.0 && (a.1 - b.1).abs() < 1.0 / 64.0
}

/// A contour as its charstring draws it, lines without a length included.
struct RawContour {
    start: (f64, f64),
    segments: Vec<Segment>,
}

impl RawContour {
    /// Whether segment `i` is a line that ends where it begins.
    fn is_point(&self, i: usize) -> bool {
        let from = i.checked_sub(1).map_or(Some(self.start), |i| self.segments.get(i).map(|s| s.1));
        let line = self.segments.get(i).filter(|s| s.2 == NodeKind::Line);
        from.zip(line).is_some_and(|(from, (_, end, _))| near(from, *end))
    }
}

/// Collects a charstring's contours without leaving anything out.
#[derive(Default)]
struct RawSink {
    contours: Vec<RawContour>,
}

impl RawSink {
    fn add(&mut self, offs: Vec<(f64, f64)>, end: (f64, f64), kind: NodeKind) {
        if let Some(c) = self.contours.last_mut() {
            c.segments.push((offs, end, kind));
        }
    }
}

impl CommandSink for RawSink {
    fn move_to(&mut self, x: Fixed, y: Fixed) {
        self.contours.push(RawContour { start: (x.to_f64(), y.to_f64()), segments: Vec::new() });
    }
    fn line_to(&mut self, x: Fixed, y: Fixed) {
        self.add(Vec::new(), (x.to_f64(), y.to_f64()), NodeKind::Line);
    }
    fn curve_to(&mut self, x1: Fixed, y1: Fixed, x2: Fixed, y2: Fixed, x: Fixed, y: Fixed) {
        self.add(vec![(x1.to_f64(), y1.to_f64()), (x2.to_f64(), y2.to_f64())], (x.to_f64(), y.to_f64()), NodeKind::Curve);
    }
    fn close(&mut self) {}
}

/// Collects a charstring's contours.
struct PathSink {
    pen: CubicPen,
    whole: bool,
}

impl PathSink {
    fn units(&self, v: Fixed) -> f64 {
        let v = v.to_f64();
        if self.whole { (v + 0.5).floor() } else { v }
    }
}

impl CommandSink for PathSink {
    fn move_to(&mut self, x: Fixed, y: Fixed) {
        self.pen.start_at(self.units(x), self.units(y));
    }
    fn line_to(&mut self, x: Fixed, y: Fixed) {
        self.pen.line(self.units(x), self.units(y));
    }
    fn curve_to(&mut self, x1: Fixed, y1: Fixed, x2: Fixed, y2: Fixed, x: Fixed, y: Fixed) {
        self.pen.curve([x1, y1, x2, y2, x, y].map(|v| self.units(v)));
    }
    fn close(&mut self) {
        self.pen.flush();
    }
}

/// Refuses a font without `glyf` outlines whose charstrings run more than `limit` bytes when every
/// glyph is drawn once at each of `locations`. A charstring that cannot be read counts what it
/// ran; drawing leaves its outline out.
pub(crate) fn check(sfnt: &FontRef, locations: &[&[F2Dot14]], limit: usize) -> Result<(), DecompileError> {
    if sfnt.glyf().is_ok() {
        return Ok(());
    }
    let table = |tag: &[u8; 4]| sfnt.table_data(Tag::new(tag)).map(|d| d.as_bytes());
    let cff = match (table(b"CFF2"), table(b"CFF ")) {
        (Some(data), _) => CffFontRef::new_cff2(data, None),
        (None, Some(data)) => CffFontRef::new_cff(data, 0, None),
        (None, None) => return Ok(()),
    };
    let Ok(cff) = cff else { return Ok(()) };
    let mut left = limit;
    for coords in locations {
        for gid in (0..cff.num_glyphs()).map(GlyphId::new) {
            let Ok(subfont) = cff.subfont(cff.subfont_index(gid).unwrap_or(0), coords) else { continue };
            if let Err(Stopped::Budget) = evaluate(&cff, &subfont, gid, coords, &mut cs::NullSink, &mut left) {
                return Err(DecompileError::Unreadable(format!(
                    "the glyphs' charstrings call subroutines for more than {limit} bytes of drawing instructions"
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use glyphcraft_compile::{Flavour, Options, compile};
    use glyphcraft_model::{Font, Path, Shape};

    use super::*;

    #[test]
    fn every_glyph_counts_at_every_location() {
        let mut f = Font::new("Eight Boxes");
        for i in 0..40u32 {
            let name = format!("g{i}");
            f.add_glyph(&name, vec![0xE000 + i], 500.0).unwrap();
            for k in 0..8 {
                let at = f64::from(k) * 60.0;
                f.glyph_mut(&name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(at, at, at + 37.0, at + 41.0)));
            }
        }
        let out = compile(&f, &f.default_target().unwrap(), Flavour::Cff, &Options::default()).unwrap();
        let sfnt = FontRef::new(&out.bytes).unwrap();
        // Each glyph runs at least three operands and operators for each of its rectangles.
        let least = 40 * 8 * 3;
        let default: &[F2Dot14] = &[];
        assert!(check(&sfnt, &[default], least).is_err());
        assert!(check(&sfnt, &[default], 60 * least).is_ok());
        assert!(check(&sfnt, &[default; 61], 60 * least).is_err());
        crate::decompile(&out.bytes, None).unwrap();
    }
}
