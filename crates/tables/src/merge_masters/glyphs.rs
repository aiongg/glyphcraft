//! The masters' glyphs matched by name, and what varies between them: the points of `gvar`, the
//! advances of `HVAR` and `VVAR`. Follows `_add_gvar`, `_get_advance_metrics` and
//! `_unset_inconsistent_use_my_metrics_flags` of fontTools' `varLib` (MIT License).

use std::borrow::Cow;
use std::collections::HashMap;

use glyphcraft_compile::var::VarValue;
use glyphcraft_compile::var::gvar::{Models, SourceOutlines};

use super::{MAX_NAMED, Master, bad, cff, listed, value};
use crate::instance::glyf::{Glyph, Metrics, has_outline, read_glyf, read_metrics, write_glyf};
use crate::instance::iup::Pair;
use crate::instance::static_tables::{put_u16, u16_at};
use crate::sfnt::{SfntFont, Tag, tag_str};
use crate::{Result, TablesError};

const USE_MY_METRICS: u16 = 0x0200;
/// The point flags that must agree: on-curve and cubic.
const SHAPE_FLAGS: u8 = 0x01 | 0x80;
/// The advance of a glyph a sparse master has only because another glyph needs it.
const NO_ADVANCE: u16 = 0xFFFF;

/// One master's glyphs and metrics.
pub(super) struct MasterGlyphs {
    /// By this master's glyph ids, as are the names and metrics.
    pub glyphs: Vec<Glyph>,
    names: Vec<String>,
    stores_names: bool,
    hmtx: Metrics,
    vmtx: Option<Metrics>,
    /// This master's glyph id of each glyph of the default master.
    pub ids: Vec<Option<usize>>,
    /// The outlines of a CFF master, whose `glyphs` then hold the same points.
    pub cff: Option<cff::CffGlyphs>,
}

impl MasterGlyphs {
    /// Reads `master`. Its glyphs are matched with those of the default master (none given: this
    /// is the default master) by name, or by glyph id when one of the two stores no names and
    /// both have the same number of glyphs.
    pub fn read(master: &Master, default: Option<&MasterGlyphs>) -> Result<Self> {
        Self::read_font(&master.font, default).map_err(|e| match e {
            TablesError::Invalid(what) => bad(format!("master `{}`: {what}", master.name)),
            TablesError::BadOptions(what) => TablesError::BadOptions(format!("master `{}`: {what}", master.name)),
            other => other,
        })
    }

    fn read_font(font: &SfntFont, default: Option<&MasterGlyphs>) -> Result<Self> {
        let count = u16_at(table(font, *b"maxp")?, 4).map(usize::from).ok_or_else(|| bad("the 'maxp' table is too short"))?;
        let names = crate::ttx::glyph_order(font)?;
        // Versions 1, 2, 2.5 and 4 of `post` name the glyphs, as the charset of a CFF table does.
        let stores_names = font.get(*b"CFF ").is_some() || font.get(*b"post").and_then(|p| u16_at(p, 0)).is_some_and(|v| matches!(v, 1 | 2 | 4));
        let ids = match default {
            None => (0..count).map(Some).collect(),
            Some(d) if stores_names && d.stores_names => {
                let mut index: HashMap<&str, usize> = HashMap::with_capacity(count);
                for (i, name) in names.iter().take(count).enumerate() {
                    index.entry(name).or_insert(i);
                }
                (0..d.glyphs.len()).map(|g| index.get(d.name(g)).copied()).collect()
            }
            Some(d) if d.glyphs.len() == count => (0..count).map(Some).collect(),
            Some(d) => {
                return Err(TablesError::BadOptions(format!(
                    "its {count} glyphs cannot be matched with the {} of the default master, since one of the two fonts stores no glyph names",
                    d.glyphs.len()
                )));
            }
        };
        let head = table(font, *b"head")?;
        let (cff, glyphs) = if font.get(*b"CFF ").is_some() {
            let (cff, glyphs) = cff::read(font, u16_at(head, 18).unwrap_or(1000))?;
            if glyphs.len() != count {
                return Err(bad(format!("its 'CFF ' table has {} glyphs and its 'maxp' table {count}", glyphs.len())));
            }
            (Some(cff), glyphs)
        } else {
            let long_loca = u16_at(head, 50).is_some_and(|f| f != 0);
            (None, read_glyf(table(font, *b"glyf")?, table(font, *b"loca")?, long_loca, count)?)
        };
        let hmtx = metrics(font, *b"hmtx", *b"hhea", count)?.ok_or_else(|| bad("the font has no 'hmtx' table"))?;
        let vmtx = metrics(font, *b"vmtx", *b"vhea", count)?;
        Ok(Self { glyphs, names, stores_names, hmtx, vmtx, ids, cff })
    }

    /// The name of a glyph of this master.
    pub fn name(&self, id: usize) -> &str {
        self.names.get(id).map_or("?", String::as_str)
    }

    /// This master's form of the glyph `gid` of the default master.
    pub fn glyph(&self, gid: usize) -> Option<(usize, &Glyph)> {
        let id = self.ids.get(gid).copied().flatten()?;
        Some((id, self.glyphs.get(id)?))
    }
}

fn table(font: &SfntFont, tag: Tag) -> Result<&[u8]> {
    font.get(tag).ok_or_else(|| bad(format!("the font has no '{}' table", tag_str(tag))))
}

/// `hmtx` or `vmtx` of a font of `count` glyphs. A sparse master has the table without its header;
/// its length then tells how many glyphs state an advance.
fn metrics(font: &SfntFont, tag: Tag, header: Tag, count: usize) -> Result<Option<Metrics>> {
    let Some(data) = font.get(tag) else { return Ok(None) };
    let header = match font.get(header) {
        Some(h) => Cow::Borrowed(h),
        None => {
            let long = (data.len().saturating_sub(2 * count) / 2).min(count);
            let mut h = vec![0u8; 34];
            h.extend_from_slice(&u16::try_from(long).unwrap_or(u16::MAX).to_be_bytes());
            Cow::Owned(h)
        }
    };
    read_metrics(data, &header, count).map(Some)
}

/// A number some masters state, each with its location; the default master's first.
#[derive(Default)]
struct Known {
    locations: Vec<Vec<f64>>,
    values: Vec<f64>,
}

impl Known {
    fn push(&mut self, master: &Master, value: f64) {
        self.locations.push(master.location.clone());
        self.values.push(value);
    }

    /// What the masters that state it give at `location`.
    fn at(&self, models: &mut Models, location: &[f64]) -> Result<f64> {
        let model = models.get(&self.locations).map_err(bad)?;
        Ok(model.master_scalars(location).iter().zip(&self.values).map(|(s, v)| s * v).sum::<f64>().round_ties_even())
    }
}

/// What the masters' glyphs give the variation tables, one entry per glyph of the default master.
pub(super) struct Built {
    pub outlines: Vec<SourceOutlines>,
    pub advances: Vec<VarValue>,
    /// `None` when the default master has no vertical metrics.
    pub heights: Option<Vec<VarValue>>,
}

/// One master's points of a glyph, and the parts of its phantom points.
struct Drawn<'a> {
    master: &'a Master,
    points: Vec<Pair>,
    left: f64,
    /// `None`: the master states no advance for the glyph.
    advance: Option<f64>,
    /// The y of the vertical origin and the vertical advance; `None`: the master states none.
    vertical: Option<(f64, f64)>,
}

/// The sources of every glyph, from the masters `read` (the default first). Refuses outlines that
/// do not match, naming the glyphs.
pub(super) fn sources(masters: &[&Master], read: &[MasterGlyphs], models: &mut Models, warnings: &mut Vec<String>) -> Result<Built> {
    let default = read.first().ok_or_else(|| bad("there is no default master"))?;
    let mut outlines = Vec::with_capacity(default.glyphs.len());
    let mut advance_values = Vec::with_capacity(default.glyphs.len());
    let mut height_values = default.vmtx.as_ref().map(|_| Vec::with_capacity(default.glyphs.len()));
    let mut problems: Vec<String> = Vec::new();
    let mut emptied: Vec<String> = Vec::new();
    for (gid, own) in default.glyphs.iter().enumerate() {
        let name = default.name(gid);
        let (mut advances, mut heights, mut tops) = (Known::default(), Known::default(), Known::default());
        let mut drawn: Vec<Drawn<'_>> = Vec::new();
        let mut empty_somewhere = false;
        for (k, (&master, r)) in masters.iter().zip(read).enumerate() {
            let Some((id, glyph)) = r.glyph(gid) else { continue };
            let metric = |m: &Metrics| (m.advances.get(id).copied().unwrap_or(0), m.bearings.get(id).copied().unwrap_or(0));
            let stated = |advance: u16| (k == 0 || advance != NO_ADVANCE).then(|| f64::from(advance));
            let [x_min, _, _, y_max] = glyph.bbox().map(f64::from);
            let (advance, bearing) = metric(&r.hmtx);
            let (advance, left) = (stated(advance), x_min - f64::from(bearing));
            if let Some(a) = advance {
                advances.push(master, a);
            }
            let vertical = r.vmtx.as_ref().filter(|_| height_values.is_some()).and_then(|v| {
                let (height, bearing) = metric(v);
                Some((f64::from(bearing) + y_max, stated(height)?))
            });
            if let Some((_, height)) = vertical {
                heights.push(master, height);
            }
            if k > 0 && !has_outline(glyph) && (has_outline(own) || advance.is_none()) {
                empty_somewhere |= advance.is_some();
                continue;
            }
            if k > 0
                && let Some(why) = mismatch(default, own, r, glyph)
            {
                problems.push(format!("`{name}` in master `{}` {why}", master.name));
                continue;
            }
            if let Some((top, _)) = vertical {
                tops.push(master, top);
            }
            let points = match glyph {
                Glyph::Empty => Vec::new(),
                Glyph::Simple(s) => s.points.clone(),
                Glyph::Composite(c) => c.components.iter().map(|c| (c.dx, c.dy)).collect(),
            };
            drawn.push(Drawn { master, points, left, advance, vertical });
        }
        if empty_somewhere {
            emptied.push(format!("`{name}`"));
        }
        if !problems.is_empty() {
            // The run fails; the other glyphs are only compared.
            continue;
        }
        let mut locations = Vec::with_capacity(drawn.len());
        let mut points = Vec::with_capacity(drawn.len());
        for d in drawn {
            let location = &d.master.location;
            let advance = match d.advance {
                Some(a) => a,
                None => advances.at(models, location)?,
            };
            let (top, height) = match d.vertical {
                Some(v) => v,
                None if height_values.is_none() => (0.0, 0.0),
                None => (tops.at(models, location)?, heights.at(models, location)?),
            };
            let mut all = d.points;
            all.extend([(d.left, 0.0), (d.left + advance, 0.0), (0.0, top), (0.0, top - height)]);
            locations.push(location.clone());
            points.push(all);
        }
        let contour_ends = match own {
            Glyph::Simple(s) => s.end_pts.iter().map(|e| usize::from(*e)).collect(),
            _ => Vec::new(),
        };
        outlines.push(SourceOutlines { glyph: name.to_string(), locations, points, contour_ends, samples: 0 });
        advance_values.push(value(models, &advances.locations, &advances.values, || format!("the advance of glyph `{name}`"))?);
        if let Some(list) = height_values.as_mut() {
            list.push(value(models, &heights.locations, &heights.values, || format!("the vertical advance of glyph `{name}`"))?);
        }
    }
    if !problems.is_empty() {
        let more = match problems.len().saturating_sub(MAX_NAMED) {
            0 => String::new(),
            n => format!("; and {n} more"),
        };
        problems.truncate(MAX_NAMED);
        return Err(TablesError::BadOptions(format!("the masters' outlines do not match: {}{more}", problems.join("; "))));
    }
    if !emptied.is_empty() {
        warnings.push(format!("glyphs without an outline in some master vary between the other masters: {}", listed(&emptied)));
    }
    Ok(Built { outlines, advances: advance_values, heights: height_values })
}

/// How the glyph `theirs` of the master `other` differs from `own`, the default master's, in what
/// must be the same for the two to interpolate.
fn mismatch(default: &MasterGlyphs, own: &Glyph, other: &MasterGlyphs, theirs: &Glyph) -> Option<String> {
    match (own, theirs) {
        (Glyph::Composite(a), Glyph::Composite(b)) => {
            let (n, m) = (a.components.len(), b.components.len());
            if n != m {
                return Some(format!("has {m} components, not {n}"));
            }
            for (i, (a, b)) in a.components.iter().zip(&b.components).enumerate() {
                let (base, their_base) = (default.name(usize::from(a.gid)), other.name(usize::from(b.gid)));
                // By id for masters matched by id, whose names may be made up.
                let same = if default.stores_names && other.stores_names { base == their_base } else { a.gid == b.gid };
                if !same {
                    return Some(format!("has the component `{their_base}`, not `{base}`"));
                }
                let matrix = |t: Option<[f64; 4]>| t.unwrap_or([1.0, 0.0, 0.0, 1.0]);
                if matrix(a.transform) != matrix(b.transform) {
                    return Some(format!("scales or turns its component {} (`{base}`) differently", i + 1));
                }
                if a.is_xy() != b.is_xy() || a.points != b.points {
                    return Some(format!("places its component {} (`{base}`) by other points", i + 1));
                }
            }
            None
        }
        (Glyph::Composite(_), _) => Some("is drawn with contours, not components".into()),
        (_, Glyph::Composite(_)) => Some("is drawn with components, not contours".into()),
        (Glyph::Simple(a), Glyph::Simple(b)) => {
            let (n, m) = (a.end_pts.len(), b.end_pts.len());
            if n != m {
                return Some(format!("has {m} contours, not {n}"));
            }
            let (n, m) = (a.points.len(), b.points.len());
            if n != m {
                return Some(format!("has {m} points, not {n}"));
            }
            if a.end_pts != b.end_pts {
                return Some("has the same points in contours of other lengths".into());
            }
            let kinds = |f: &[u8]| f.iter().map(|f| f & SHAPE_FLAGS).collect::<Vec<u8>>();
            let (a, b) = (kinds(&a.flags), kinds(&b.flags));
            let at = a.iter().zip(&b).position(|(a, b)| a != b)?;
            Some(format!("has another kind of point at point {at}"))
        }
        (Glyph::Empty, _) if has_outline(theirs) => Some("has an outline, which the default master's has not".into()),
        _ => None,
    }
}

/// Takes `USE_MY_METRICS` off the components of `out` (the default master's glyphs) that do not
/// have it in every master with the composite: the glyph's advance is then not its component's
/// everywhere.
pub(super) fn clear_uneven_metrics_flags(out: &mut SfntFont, read: &[MasterGlyphs]) -> Result<()> {
    let Some((default, others)) = read.split_first() else { return Ok(()) };
    let uneven: Vec<usize> = default
        .glyphs
        .iter()
        .enumerate()
        .filter(|(gid, glyph)| {
            let Glyph::Composite(own) = glyph else { return false };
            others.iter().filter_map(|r| r.glyph(*gid)).any(|(_, theirs)| match theirs {
                Glyph::Composite(c) => {
                    own.components.iter().zip(&c.components).any(|(a, b)| a.flags & USE_MY_METRICS != 0 && b.flags & USE_MY_METRICS == 0)
                }
                _ => false,
            })
        })
        .map(|(gid, _)| gid)
        .collect();
    if uneven.is_empty() {
        return Ok(());
    }
    let mut glyphs = default.glyphs.clone();
    for gid in uneven {
        if let Some(Glyph::Composite(c)) = glyphs.get_mut(gid) {
            c.components.iter_mut().for_each(|c| c.flags &= !USE_MY_METRICS);
        }
    }
    let (glyf, loca, long) = write_glyf(&glyphs)?;
    out.insert(*b"glyf", glyf);
    out.insert(*b"loca", loca);
    put_u16(out, *b"head", 50, u16::from(long));
    Ok(())
}
