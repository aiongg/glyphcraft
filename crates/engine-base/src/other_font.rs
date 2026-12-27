//! Part of `other_font`: what more than one area uses of it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use glyphcraft_geom::Shape as _;
use glyphcraft_model::{Font, Master, Shape};

use crate::io::Stamp;
use crate::{EngineError, Result, Session};

/// How far two values lie apart that count as one, in units: between sources, and with a compiled font, which rounds.
pub const EXACT: f64 = 1e-3;

// ── Reading ─────────────────────────────────────────────────────────────────────────────────────

/// A font read from a file to be held against the document.
#[derive(Clone, Debug)]
pub struct OtherFont {
    pub path: PathBuf,
    pub font: Arc<Font>,
    /// The units per em the file has, when the font was brought to other ones.
    pub scaled: Option<u16>,
    /// The files as they were read; `None` when they cannot be told from later ones.
    stamp: Option<Stamp>,
}

/// `font` with `units_per_em`, and the ones it had when they were others.
pub fn at_units_per_em(font: Arc<Font>, units_per_em: u16) -> Result<(Arc<Font>, Option<u16>)> {
    let had = font.units_per_em;
    if had == units_per_em {
        return Ok((font, None));
    }
    let (scaled, _) = glyphcraft_fontinfo::scale::scale_font_reporting(&font, units_per_em)
        .map_err(|e| EngineError::Io(format!("the other font cannot be brought to {units_per_em} units per em: {e}")))?;
    Ok((Arc::new(scaled), Some(had)))
}

impl OtherFont {
    /// Reads the font at `path`, a source or a compiled font, and brings it to `units_per_em`.
    pub fn read(path: &Path, units_per_em: u16) -> Result<OtherFont> {
        let before = crate::io::stamp(path);
        let (font, _) = crate::io::open(path, None)?;
        // A file that changed while it was read cannot be told apart from a later one.
        let stamp = crate::io::document_stamp(path, &font, font.source.format).filter(|_| before == crate::io::stamp(path));
        let (font, scaled) = at_units_per_em(Arc::new(font), units_per_em)?;
        Ok(OtherFont { path: path.to_path_buf(), font, scaled, stamp })
    }
}

/// The font lent last ([`Session::lend_font`]).
#[derive(Default)]
struct Lent(Option<LentFont>);

struct LentFont {
    path: PathBuf,
    scaled: Option<u16>,
    stamp: Stamp,
    font: Weak<Font>,
}

impl Session {
    /// Tells the session of a font a window read on a thread of its own and still holds: a command that reads the same
    /// file takes this one as long as the file has not changed since.
    pub fn lend_font(&mut self, other: &OtherFont) {
        let Some(stamp) = other.stamp.clone() else { return };
        let lent = LentFont { path: other.path.clone(), scaled: other.scaled, stamp, font: Arc::downgrade(&other.font) };
        self.slot_mut::<Lent>().0 = Some(lent);
    }

    /// The font at `path` with `units_per_em`: the one lent, else read now.
    pub fn other_font(&self, path: &Path, units_per_em: u16) -> Result<OtherFont> {
        let lent = self.slot::<Lent>().and_then(|l| l.0.as_ref()).filter(|l| l.path == path);
        if let Some((lent, font)) = lent.and_then(|l| Some((l, l.font.upgrade()?)))
            && font.units_per_em == units_per_em
            && crate::io::document_stamp(path, &font, font.source.format).as_ref() == Some(&lent.stamp)
        {
            return Ok(OtherFont { path: path.to_path_buf(), font, scaled: lent.scaled, stamp: Some(lent.stamp.clone()) });
        }
        OtherFont::read(path, units_per_em)
    }
}

/// The masters both fonts have, each once, in the order of `now`: by place and name, by a name each font has once, by place, by
/// name: two fonts need not measure their places alike. The id here, the id there. An id says something only when both are one document, where it comes first: fonts that have nothing to do with each
/// other all begin at `m01`.
pub fn masters_in_common(now: &Font, then: &Font, one_document: bool) -> Vec<(String, String)> {
    let axes_alike = !now.axes.is_empty() && now.axes.len() == then.axes.len() && now.axes.iter().zip(then.axes.iter()).all(|(a, b)| a.tag == b.tag);
    let place = |a: &Master, b: &Master| {
        axes_alike && (0..now.axes.len()).all(|i| (a.location.design(&now.axes, i) - b.location.design(&then.axes, i)).abs() < EXACT)
    };
    let name = |a: &Master, b: &Master| now.master_name(a).eq_ignore_ascii_case(then.master_name(b));
    let mut used: HashSet<&str> = HashSet::new();
    let mut found: HashMap<&str, &str> = HashMap::new();
    let once = |a: &Master, b: &Master| {
        name(a, b) && now.masters.iter().filter(|x| name(x, b)).count() == 1 && then.masters.iter().filter(|x| name(a, x)).count() == 1
    };
    for pass in usize::from(!one_document)..5 {
        for a in now.masters.iter() {
            if found.contains_key(a.id.as_str()) {
                continue;
            }
            let fits = |b: &Master| match pass {
                0 => a.id == b.id,
                1 => place(a, b) && name(a, b),
                2 => once(a, b),
                3 => place(a, b),
                _ => name(a, b),
            };
            let b = then.masters.iter().find(|b| !used.contains(b.id.as_str()) && fits(b));
            if let Some(b) = b {
                used.insert(b.id.as_str());
                found.insert(a.id.as_str(), b.id.as_str());
            }
        }
    }
    now.masters.iter().filter_map(|a| found.get(a.id.as_str()).map(|b| (a.id.clone(), (*b).to_string()))).collect()
}
