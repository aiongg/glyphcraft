//! Evaluating the CFF and CFF2 charstrings of a font under one budget. read-fonts stops a single
//! charstring at a million operations, but nested subroutines let a small font ask for that in
//! every glyph.

use std::cell::Cell;

use read_fonts::ps::cff::blend::BlendState;
use read_fonts::ps::cff::index::Index;
use read_fonts::ps::cff::{CffFontRef, Subfont};
use read_fonts::ps::cs::{self, CharstringContext, CharstringKind, CommandSink};
use read_fonts::ps::error::Error;
use read_fonts::types::{F2Dot14, Fixed, GlyphId};

use crate::TablesError;

/// Most bytes of charstrings and subroutines one pass over a font's glyphs runs, a subroutine
/// counting at each call. An operation takes at least one byte, so this bounds the operations too.
/// The largest CJK fonts run well under half of it.
pub(crate) const MAX_CHARSTRING_WORK: usize = 1 << 28;

/// Why [`evaluate`] stopped.
#[derive(Debug)]
pub(crate) enum Stopped {
    /// The budget ran out.
    Budget,
    /// The charstring cannot be read.
    Unreadable(Error),
}

impl Stopped {
    /// The error to report, `unreadable` saying which charstring cannot be read.
    pub fn into_error(self, unreadable: impl FnOnce(Error) -> TablesError) -> TablesError {
        match self {
            Stopped::Budget => TablesError::TooLarge { what: "the work of the font's charstrings", limit: MAX_CHARSTRING_WORK },
            Stopped::Unreadable(e) => unreadable(e),
        }
    }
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
pub(crate) fn evaluate(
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
