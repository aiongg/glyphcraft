//! Part of `other_font`: what more than one area uses of it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use glyphcraft_model::axes::mapping;
use glyphcraft_model::{Font, Master};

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

/// A master as [`masters_in_common`] sees it: its id, its name and its value on each axis of its font, in the numbers people see.
struct Stand<'f> {
    id: &'f str,
    name: &'f str,
    at: Vec<f64>,
}

impl Stand<'_> {
    fn is_called_as(&self, other: &Stand) -> bool {
        self.name.eq_ignore_ascii_case(other.name)
    }

    /// Whether the two have the same values on the `shared` axes, this one's first.
    fn stands_with(&self, other: &Stand, shared: &[(usize, usize)]) -> bool {
        shared.iter().all(|(i, j)| self.at.get(*i).zip(other.at.get(*j)).is_some_and(|(a, b)| (a - b).abs() < EXACT))
    }
}

/// Where the masters of `font` stand. What a font calls its weights inside is its own affair.
fn stands(font: &Font) -> Vec<Stand<'_>> {
    let maps: Vec<_> = (0..font.axes.len()).map(|i| mapping(font, i)).collect();
    let at = |m: &Master| maps.iter().enumerate().map(|(i, map)| map.to_user(m.location.design(&font.axes, i))).collect();
    font.masters.iter().map(|m| Stand { id: &m.id, name: font.master_name(m), at: at(m) }).collect()
}

fn only<T>(mut found: impl Iterator<Item = T>) -> Option<T> {
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// The one of `masters` that `a`, one of another font, goes with by its place on the `shared` axes, its own first. `None` when none
/// stands there, or several do and not exactly one of them has its name. In fonts without a common axis only the name says it.
fn fit<'m, 'f>(masters: &'m [Stand<'f>], a: &Stand<'_>, shared: &[(usize, usize)]) -> Option<&'m Stand<'f>> {
    let there = || masters.iter().filter(move |b| a.stands_with(b, shared));
    only(there().filter(|b| a.is_called_as(b))).or_else(|| only(there()).filter(|_| !shared.is_empty()))
}

/// The masters both fonts have, each once, in the order of `now`: the id here, the id there. Those alike in name and place first,
/// then by a name each font has once, then by the place on the axes both fonts have, where each is the only one for the other.
/// Where several fit, none is chosen.
///
/// A name that each font has once goes before the place: a font that states no numbers for people is read by its inner ones, and
/// there the 700 of a light master can be the 700 of a bold one. An id says something only when both are one document, where it
/// comes first: fonts that have nothing to do with each other all begin at `m01`.
pub fn masters_in_common(now: &Font, then: &Font, one_document: bool) -> Vec<(String, String)> {
    let shared: Vec<(usize, usize)> =
        now.axes.iter().enumerate().filter_map(|(i, axis)| Some((i, then.axes.iter().position(|other| other.tag == axis.tag)?))).collect();
    let back: Vec<(usize, usize)> = shared.iter().map(|(i, j)| (*j, *i)).collect();
    let axes_alike = now.axes.len() == then.axes.len() && shared.iter().all(|(i, j)| i == j) && shared.len() == now.axes.len();
    let (here, there) = (stands(now), stands(then));
    let once = |a: &Stand, b: &Stand| {
        a.is_called_as(b) && here.iter().filter(|x| x.is_called_as(b)).count() == 1 && there.iter().filter(|x| x.is_called_as(a)).count() == 1
    };
    let mut used: HashSet<&str> = HashSet::new();
    let mut found: HashMap<&str, &str> = HashMap::new();
    for pass in usize::from(!one_document)..4 {
        for a in &here {
            if found.contains_key(a.id) {
                continue;
            }
            let mut free = there.iter().filter(|b| !used.contains(b.id));
            let b = match pass {
                0 => free.find(|b| a.id == b.id),
                1 => free.find(|b| axes_alike && a.is_called_as(b) && a.stands_with(b, &shared)),
                2 => free.find(|b| once(a, b)),
                _ => fit(&there, a, &shared).filter(|b| !used.contains(b.id) && fit(&here, b, &back).is_some_and(|one| one.id == a.id)),
            };
            if let Some(b) = b {
                used.insert(b.id);
                found.insert(a.id, b.id);
            }
        }
    }
    here.iter().filter_map(|a| found.get(a.id).map(|b| (a.id.to_string(), (*b).to_string()))).collect()
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::Axis;

    use super::*;

    fn font(tags: &[&str], masters: &[(&str, &[f64])]) -> Font {
        let mut f = Font::new("Stands");
        f.axes = tags.iter().map(|tag| Axis { tag: (*tag).into(), ..Axis::default() }).collect::<Vec<_>>().into();
        let master = |(name, at): &(&str, &[f64])| Master {
            id: (*name).into(),
            name: (*name).into(),
            location: f.axes.at(at.iter().copied()),
            ..Master::default()
        };
        f.masters = Arc::new(masters.iter().map(master).collect());
        f
    }

    /// Kerning and drawings taken from another font land in the weight they belong to, or nowhere.
    #[test]
    fn a_master_goes_with_the_only_one_that_fits_on_the_axes_both_fonts_have() {
        let wide = font(
            &["opsz", "wght"],
            &[("6pt Regular", &[6.0, 400.0]), ("6pt Bold", &[6.0, 700.0]), ("72pt Regular", &[72.0, 400.0]), ("72pt Black", &[72.0, 900.0])],
        );
        let narrow = font(&["wght"], &[("Bold", &[700.0]), ("Regular", &[400.0])]);
        assert_eq!(masters_in_common(&wide, &narrow, false), [("6pt Bold".to_string(), "Bold".to_string())], "two fit Regular");
        // Without a common axis the place says nothing.
        let slanted = font(&["slnt"], &[("Regular", &[0.0]), ("Italic", &[-10.0])]);
        assert_eq!(masters_in_common(&narrow, &slanted, false), [("Regular".to_string(), "Regular".to_string())]);
    }
}
