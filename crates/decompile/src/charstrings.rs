//! A limit on what the charstrings of an opened CFF or CFF2 font run. read-fonts stops one
//! charstring at a million operations, but nested subroutines let a small font ask for that in
//! every glyph, at every master.

use std::cell::Cell;

use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::ps::cff::blend::BlendState;
use skrifa::raw::ps::cff::index::Index;
use skrifa::raw::ps::cs::{self, CharstringContext, CharstringKind, NullSink};
use skrifa::raw::ps::error::Error;
use skrifa::raw::types::{F2Dot14, GlyphId, Tag};
use skrifa::raw::{FontRef, TableProvider};

use crate::DecompileError;

/// Most bytes of charstrings and subroutines one drawing of every glyph at each location runs, a
/// subroutine counting at each call. An operation takes at least one byte, so this bounds the
/// operations too. The largest CJK fonts run well under half of it at one location.
pub const MAX_CHARSTRING_WORK: usize = 1 << 28;

/// read-fonts' own context, charging what it hands out to `left`.
struct Counted<'a, C> {
    inner: C,
    left: &'a Cell<Option<usize>>,
    glyphs: usize,
}

/// Takes `n` from `left`, which becomes `None` when that is more than it holds.
fn charge(left: &Cell<Option<usize>>, n: usize) -> Result<(), Error> {
    left.set(left.get().and_then(|l| l.checked_sub(n)));
    if left.get().is_some() { Ok(()) } else { Err(Error::Malformed) }
}

impl<C: CharstringContext> CharstringContext for Counted<'_, C> {
    fn kind(&self) -> CharstringKind {
        self.inner.kind()
    }

    fn seac_components(&self, base_code: i32, accent_code: i32) -> Result<[&[u8]; 2], Error> {
        // The charset is searched for both parts.
        charge(self.left, self.glyphs)?;
        let parts = self.inner.seac_components(base_code, accent_code)?;
        for part in parts {
            charge(self.left, part.len().max(1))?;
        }
        Ok(parts)
    }

    fn global_subr(&self, index: i32) -> Result<&[u8], Error> {
        let code = self.inner.global_subr(index)?;
        charge(self.left, code.len().max(1))?;
        Ok(code)
    }

    fn subr(&self, index: i32) -> Result<&[u8], Error> {
        let code = self.inner.subr(index)?;
        charge(self.left, code.len().max(1))?;
        Ok(code)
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
    let left = Cell::new(Some(limit));
    for coords in locations {
        for gid in (0..cff.num_glyphs()).map(GlyphId::new) {
            run(&cff, gid, coords, &left);
            if left.get().is_none() {
                return Err(DecompileError::Unreadable(format!(
                    "the glyphs' charstrings call subroutines for more than {limit} bytes of drawing instructions"
                )));
            }
        }
    }
    Ok(())
}

fn run(cff: &CffFontRef, gid: GlyphId, coords: &[F2Dot14], left: &Cell<Option<usize>>) {
    let Some(code) = cff.charstrings().get(gid.to_u32() as usize) else { return };
    let Ok(subfont) = cff.subfont(cff.subfont_index(gid).unwrap_or(0), coords) else { return };
    let subrs = match subfont.subrs_offset() {
        0 => Index::Empty,
        at => match cff.data().get(at as usize..).map(|data| Index::new(data, cff.version() == 2)) {
            Some(Ok(index)) => index,
            _ => return,
        },
    };
    let blend = cff.var_store().and_then(|store| BlendState::new(store.clone(), coords, subfont.vs_index()).ok());
    let context = Counted { inner: (cff.data(), cff.charstrings(), cff.global_subrs(), &subrs), left, glyphs: cff.num_glyphs() as usize };
    if charge(left, code.len().max(1)).is_ok() {
        // Drawing reports what goes wrong here.
        let _ = cs::evaluate(&context, blend, code, &mut NullSink);
    }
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
