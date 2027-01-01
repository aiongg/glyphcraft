//! `font.transform` on a source: the affine transform of the compiled path applied to every
//! layer of every selected glyph (masters, intermediate, alternate and backup layers, and their
//! backgrounds), so a source and its compiled font move alike.
//!
//! - A component takes `own ∘ component ∘ base⁻¹`, so a composite shows its transformed base
//!   transformed once.
//! - Points and offsets round to the font's grid, halves up as the compiled transform rounds.
//! - Anchors, guides, annotations and the points of interpolation curves move; advance widths
//!   follow the widths policy.
//! - PostScript hints stay under a shift or a positive scale (numeric edges move with it) and are
//!   removed otherwise; TrueType instructions are removed by any transform.
//! - Kerning scales, and master guides move, only when the whole font is transformed.
//! - Master metrics, zones and stems stay, as the compiled transform leaves line metrics.

use std::collections::{BTreeSet, HashMap, HashSet};

use glyphcraft_geom::{Affine, grid_step};
use glyphcraft_hinting::ps::is_ps;
use glyphcraft_model::attach::map_cap_place;
use glyphcraft_model::drawing::{self, Change, NodeAt, NoteMut, PartAt};
use glyphcraft_model::guide_follow::{Holder, Reference, reference};
use glyphcraft_model::{
    Font, GlyphReference, GlyphTable, Guide, Hint, HoiCurve, LayerSide, MAX_COORDINATE, RawShape, Shape, Transform, guide_data, hint_place, nib,
};
use glyphcraft_tables::transform::{GlyphKey, GlyphTableEntry, TransformOptions, Widths, options_matrix, settings_by_glyph};
use serde_json::json;

use crate::cmd::common::locked_entry;
use crate::cmd::glyph::rewritten_without;
use crate::cmd::glyph_selector::{Lists, Roster, Rules};
use crate::params::Params;
use crate::{EngineError, Result, Session};

const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
/// Most places that keep an old glyph name one warning lists.
const MAX_STILL_USED: usize = 10;

/// What the transform did to a source.
pub(super) struct Done {
    pub font: Font,
    pub matrix: Option<[f64; 6]>,
    pub units_per_em: Option<(u16, u16)>,
    pub hints_kept: bool,
    pub glyphs_changed: usize,
    /// The `skipped` entries of the locked glyphs left as they are.
    pub skipped: Vec<serde_json::Value>,
    pub warnings: Vec<String>,
}

/// Halves round up, as fontTools' `otRound` and the compiled transform do.
fn round(v: f64, step: f64) -> f64 {
    if step > 0.0 { (v / step + 0.5).floor() * step } else { v }
}

struct Ctx<'a> {
    p: &'a Params<'a>,
    step: f64,
}

impl Ctx<'_> {
    fn value(&self, v: f64, what: &str) -> Result<f64> {
        let out = round(v, self.step);
        if !out.is_finite() || out.abs() > MAX_COORDINATE {
            return Err(self.p.bad(format!("{what} would leave the range of ±{MAX_COORDINATE}")));
        }
        Ok(out + 0.0)
    }

    fn point(&self, m: [f64; 6], x: f64, y: f64, what: &str) -> Result<(f64, f64)> {
        Ok((self.value(m[0] * x + m[2] * y + m[4], what)?, self.value(m[1] * x + m[3] * y + m[5], what)?))
    }

    /// A guide's position, direction, thickness and markers. The x of a guide referenced to the
    /// right counts from the advance width, and that of a master's guide referenced to both from the
    /// middle of it ([`Holder`]); `widths` are those of its layer before and after the transform.
    /// `None` is for a master's guide where the widths follow the matrix: that moves the right edge
    /// by the matrix's whole x offset and the middle by half of it, so the guide's own x takes the
    /// rest.
    fn guide(&self, m: [f64; 6], g: &mut Guide, holder: Holder, widths: Option<(f64, f64)>, what: &str) -> Result<()> {
        // How much of the width the x counts from.
        let part = match (reference(g), holder) {
            (Reference::Right, _) => 1.0,
            (Reference::Both, Holder::Master) => 0.5,
            (Reference::Both, Holder::Layer) | (Reference::Left, _) => 0.0,
        };
        (g.x, g.y) = match widths {
            Some((before, after)) => {
                let (x, y) = self.point(m, part * before + g.x, g.y, what)?;
                let x = if part == 0.0 { x } else { self.value(m[0] * (part * before + g.x) + m[2] * g.y + m[4] - part * after, what)? };
                (x, y)
            }
            None => self.point([m[0], m[1], m[2], m[3], m[4] * (1.0 - part), m[5]], g.x, g.y, what)?,
        };
        let (along, across) = guide_data::length_factors(g.angle, Affine::new(m));
        guide_data::scale_lengths(g, along, across, |v| round(v, self.step)).map_err(|e| self.p.bad(format!("{what}: {e}")))?;
        if m[1] != 0.0 || m[2] != 0.0 || m[0] < 0.0 || m[3] < 0.0 || m[0] != m[3] {
            let (sin, cos) = g.angle.to_radians().sin_cos();
            // Rounded to 1e-9 degree so 90° stays 90° after cos and sin.
            let angle = ((m[1] * cos + m[3] * sin).atan2(m[0] * cos + m[2] * sin).to_degrees() * 1e9).round() / 1e9;
            g.angle = if angle.is_finite() { angle } else { g.angle };
        }
        Ok(())
    }

    /// `own ∘ component ∘ base⁻¹`. The stored form is kept when only the offset changes.
    fn component(&self, own: [f64; 6], base: [f64; 6], t: &mut Transform, what: &str) -> Result<()> {
        if own == IDENTITY && base == IDENTITY {
            return Ok(());
        }
        let old = t.affine().as_coeffs();
        let new = (Affine::new(own) * Affine::new(old) * Affine::new(base).inverse()).as_coeffs();
        let (dx, dy) = (self.value(new[4], what)?, self.value(new[5], what)?);
        let linear = new.iter().zip(&old).take(4).all(|(a, b)| (a - b).abs() < 1e-9);
        match t {
            Transform::Decomposed { pos, .. } if linear => *pos = (dx, dy),
            Transform::Matrix(m) if linear => (m[4], m[5]) = (dx, dy),
            _ => {
                if new.iter().any(|v| !v.is_finite()) {
                    return Err(self.p.bad(format!("{what}: the matrix cannot be inverted")));
                }
                *t = Transform::Matrix([new[0], new[1], new[2], new[3], dx, dy]);
            }
        }
        Ok(())
    }
}

/// What the transform does with each part of a layer.
struct Transformed<'a> {
    ctx: &'a Ctx<'a>,
    /// The matrix of the layer's glyph; the identity for one that only holds transformed components.
    own: [f64; 6],
    /// The matrix of every glyph that takes one, by name.
    bases: &'a HashMap<String, [f64; 6]>,
    /// The layer, in a refusal.
    what: &'a str,
    /// Its advance width before and after.
    widths: (f64, f64),
    /// Images and unread shapes left as they were.
    left: usize,
    hints_removed: bool,
}

impl Transformed<'_> {
    fn point(&self, x: &mut f64, y: &mut f64) -> Result<()> {
        if self.own != IDENTITY {
            (*x, *y) = self.ctx.point(self.own, *x, *y, self.what)?;
        }
        Ok(())
    }

    fn leave(&mut self) {
        if self.own != IDENTITY {
            self.left += 1;
        }
    }
}

impl Change for Transformed<'_> {
    type Error = EngineError;

    fn width(&mut self, width: &mut f64) -> Result<()> {
        *width = self.widths.1;
        Ok(())
    }

    /// The compiled transform leaves the vertical metrics as they were.
    fn vert_width(&mut self, _height: &mut f64) -> Result<()> {
        Ok(())
    }

    fn vert_origin(&mut self, _origin: &mut f64) -> Result<()> {
        Ok(())
    }

    fn node(&mut self, _at: NodeAt, x: &mut f64, y: &mut f64) -> Result<()> {
        self.point(x, y)
    }

    fn curve(&mut self, _at: NodeAt, curve: &mut HoiCurve) -> Result<()> {
        if let Some((x, y)) = curve.position_mut() {
            self.point(x, y)?;
        }
        if Affine::new(self.own).determinant() < 0.0 {
            curve.mirror();
        }
        Ok(())
    }

    /// Strokes and shadows keep their size.
    fn node_widths(&mut self, _at: NodeAt, _widths: &mut [f64; 2]) -> Result<()> {
        Ok(())
    }

    fn component(&mut self, _at: PartAt, base: &str, placement: &mut Transform) -> Result<()> {
        let base = self.bases.get(base).copied().unwrap_or(IDENTITY);
        self.ctx.component(self.own, base, placement, self.what)
    }

    /// Images stay. Only those among the shapes are counted: the placed ones are no part of the glyph.
    fn image(&mut self, side: LayerSide, shape: Option<usize>, _placement: &mut Transform) -> Result<()> {
        if side == LayerSide::Foreground && shape.is_some() {
            self.leave();
        }
        Ok(())
    }

    fn raw(&mut self, at: PartAt, _shape: &mut RawShape) -> Result<()> {
        if at.side == LayerSide::Foreground {
            self.leave();
        }
        Ok(())
    }

    fn stroke(&mut self, _at: PartAt, _size: &mut f64) -> Result<()> {
        Ok(())
    }

    /// Turned with the glyph, whose paths are all transformed.
    fn nib(&mut self, _at: PartAt, angle: &mut f64) -> Result<()> {
        *angle = nib::turned(*angle, Affine::new(self.own));
        Ok(())
    }

    fn shadow(&mut self, _at: PartAt, _blur: &mut f64, _offset: &mut [f64; 2]) -> Result<()> {
        Ok(())
    }

    fn anchor(&mut self, _at: PartAt, x: &mut f64, y: &mut f64) -> Result<()> {
        self.point(x, y)
    }

    fn guide(&mut self, _at: PartAt, guide: &mut Guide) -> Result<()> {
        if self.own == IDENTITY { Ok(()) } else { self.ctx.guide(self.own, guide, Holder::Layer, Some(self.widths), self.what) }
    }

    /// Leaves out the hints the matrix makes wrong: every TrueType instruction, and every PostScript
    /// hint unless the outline stays upright.
    fn hint(&mut self, at: PartAt, hint: &mut Hint) -> Result<bool> {
        let m = self.own;
        if m == IDENTITY {
            return Ok(true);
        }
        let upright = m[1] == 0.0 && m[2] == 0.0 && m[0] > 0.0 && m[3] > 0.0;
        let kept = if hint.kind().is_some_and(|k| k.starts_with("TT")) {
            false
        } else if is_ps(hint) {
            if hint.value.as_dict().is_some_and(|d| d.get("place").is_some()) && hint_place::get(hint).is_none() {
                return Err(self.ctx.p.bad(format!("{}: the position of hint {} is not a pair of numbers", self.what, at.index)));
            }
            upright && hint_place::map(hint, Affine::new(m), |v| self.ctx.value(v, self.what))?
        } else {
            map_cap_place(hint, |v| self.ctx.value(v * Affine::new(m).determinant().abs().sqrt(), self.what))?;
            true
        };
        self.hints_removed |= !kept;
        Ok(kept)
    }

    fn annotation(&mut self, _at: PartAt, note: NoteMut<'_>) -> Result<()> {
        self.point(note.x, note.y)
    }
}

/// The width before and after of one glyph of `master`, when the matrix, whose first number is
/// `scale`, moves the right edge of every glyph equally far from its new width. `None` when it does
/// not. A master without glyphs gives widths of 0.
fn edges_alike(before: &Font, after: &GlyphTable, master: &str, scale: f64) -> Option<(f64, f64)> {
    let mut found: Option<(f64, f64)> = None;
    for (old, new) in before.glyphs.iter().zip(after.iter()) {
        let (Some(old), Some(new)) = (old.layer(master), new.layer(master)) else { continue };
        let pair = (old.width, new.width);
        match found {
            None => found = Some(pair),
            Some((b, a)) if ((scale * b - a) - (scale * pair.0 - pair.1)).abs() < 1e-6 => {}
            Some(_) => return None,
        }
    }
    Some(found.unwrap_or((0.0, 0.0)))
}

fn advance(widths: Widths, m: [f64; 6], old: f64, upem: u16) -> f64 {
    match widths {
        Widths::Keep => old,
        Widths::Em => f64::from(upem),
        Widths::Transform => m[0] * old + m[4],
        Widths::Auto if m[1] == 0.0 => m[0] * old + m[4],
        Widths::Auto => f64::from(upem),
    }
}

/// The matrix of every glyph that takes one, by name, and the advances a glyph table sets.
type Matrices = (HashMap<String, [f64; 6]>, HashMap<String, f64>);

fn matrices(p: &Params<'_>, font: &Font, m: [f64; 6], table: Option<&[GlyphTableEntry]>) -> Result<Matrices> {
    let mut own = HashMap::new();
    let mut advances = HashMap::new();
    let lists = Lists::read(p)?;
    let roster = Roster::of_source(font, &lists.all()).map_err(|e| p.bad(e))?;
    let picked: Option<HashSet<String>> =
        lists.choose(p, &roster, Rules::REFUSE, |_| false)?.map(|picked| roster.names_of(&picked.glyphs).into_iter().collect());
    let chosen = |name: &str| picked.as_ref().is_none_or(|s| s.contains(name));
    let Some(entries) = table else {
        for g in font.glyphs.iter().filter(|g| chosen(&g.name)) {
            own.insert(g.name.clone(), m);
        }
        return Ok((own, advances));
    };
    if entries.iter().any(|e| matches!(e.source, GlyphKey::Cid(_)) || matches!(e.output, GlyphKey::Cid(_))) {
        return Err(p.bad("a glyph table names the glyphs of a source by name, not by CID"));
    }
    let names: Vec<&str> = font.glyphs.iter().map(|g| g.name.as_str()).collect();
    let ids: HashMap<&str, u16> = names.iter().enumerate().filter_map(|(i, n)| Some((*n, u16::try_from(i).ok()?))).collect();
    let settings = settings_by_glyph(entries, |key| match key {
        GlyphKey::Name(n) => ids.get(n.as_str()).copied(),
        GlyphKey::Cid(_) => None,
    })
    .map_err(|e| p.bad(e.to_string()))?;
    if let Some(notdef) = ids.get(".notdef")
        && !settings.contains_key(notdef)
    {
        return Err(p.bad("the glyph table must list .notdef"));
    }
    for (gid, s) in settings {
        let Some(name) = names.get(usize::from(gid)).filter(|n| chosen(n)) else { continue };
        own.insert((*name).to_string(), [m[0], m[1], m[2], m[3], s.offset.0, s.offset.1]);
        if let Some(a) = s.advance {
            advances.insert((*name).to_string(), a);
        }
    }
    Ok((own, advances))
}

/// Applies the options to `font`. A locked glyph takes no matrix and is listed in `skipped`; a glyph
/// table still renames it.
pub(super) fn transform(p: &Params<'_>, mut font: Font, o: &TransformOptions, table: Option<&[GlyphTableEntry]>) -> Result<Done> {
    if o.fds.is_some() || o.exclude_fds.is_some() {
        return Err(EngineError::Unsupported("`fd` and `excludeFd` on a source: it has no Font DICTs to select".into()));
    }
    let matrix = options_matrix(o).map_err(|e| p.bad(e.to_string()))?.or_else(|| table.map(|_| IDENTITY));
    if o.scale_em && (o.units_per_em.is_some() || matrix.is_none()) {
        return Err(p.bad("`scaleEm` needs a matrix or a scale, and excludes `unitsPerEm`"));
    }
    if matrix.is_none() && o.units_per_em.is_none() {
        return Err(p.bad("nothing to do: give a matrix, a rotation, a shift, a scale, a slant or new units per em"));
    }
    if matrix.is_none() && ["glyphs", "excludeGlyphs"].iter().any(|k| p.get(k).is_some()) {
        return Err(p.bad("`glyphs` and `excludeGlyphs` choose what a matrix transforms; units per em scale the whole font"));
    }
    let before = font.clone();
    let mut warnings = Vec::new();
    let mut skipped = Vec::new();
    let mut hints_removed = false;
    if let Some(m) = matrix {
        let ctx = Ctx { p, step: grid_step(font.info.settings.grid_length.unwrap_or(1.0), font.info.settings.grid_sub_division.unwrap_or(1.0)) };
        let (mut own, advances) = matrices(p, &font, m, table)?;
        for g in font.glyphs.iter().filter(|g| g.info.locked) {
            if own.remove(&g.name).is_some() {
                skipped.push(locked_entry(&g.name));
            }
        }
        if !skipped.is_empty() {
            warnings.push(format!(
                "{} {glyphs}",
                skipped.len(),
                glyphs = glyphcraft_model::noun(skipped.len(), "locked glyph is left as it is", "locked glyphs are left as they are")
            ));
        }
        let whole = own.len() == font.glyphs.len() && table.is_none();
        let upem = font.units_per_em;
        let mut negative = 0usize;
        let mut left = 0usize;
        for i in 0..font.glyphs.len() {
            let Some(glyph) = before.glyphs.as_arcs().get(i) else { continue };
            let selected = own.get(&glyph.name).copied();
            let uses_transformed = glyph.layers.iter().any(|l| {
                let background = l.info.background.iter().flat_map(|b| &b.shapes);
                l.shapes.iter().chain(background).any(|s| matches!(s, Shape::Component(c) if own.contains_key(&c.glyph)))
            });
            if selected.is_none() && !uses_transformed {
                continue;
            }
            if glyph.info.locked {
                warnings.push(format!("locked glyph `{}` keeps its component offsets", glyph.name));
                continue;
            }
            let Some(mut guard) = font.glyphs.get_mut_at(i) else { continue };
            let name = guard.name.clone();
            let mine = selected.unwrap_or(IDENTITY);
            for layer in &mut guard.layers {
                let what = format!("glyph `{name}`, layer `{}`", layer.id);
                let before = layer.width;
                let mut after = before;
                if selected.is_some() {
                    after = advances.get(&name).copied().unwrap_or_else(|| advance(o.widths, mine, before, upem));
                    if after != before {
                        after = ctx.value(after, &what)?;
                    }
                    if after < 0.0 {
                        negative += 1;
                        after = 0.0;
                    }
                }
                let mut change =
                    Transformed { ctx: &ctx, own: mine, bases: &own, what: &what, widths: (before, after), left: 0, hints_removed: false };
                drawing::change_layer(layer, &mut change)?;
                left += change.left;
                hints_removed |= change.hints_removed;
            }
        }
        if negative > 0 {
            warnings.push(format!(
                "{negative} {widths} set to 0",
                widths = glyphcraft_model::noun(negative, "advance width would be negative and is", "advance widths would be negative and are")
            ));
        }
        if left > 0 {
            warnings.push(format!(
                "{left} {images}",
                images = glyphcraft_model::noun(
                    left,
                    "image or shape the editor cannot read is left as it was",
                    "images or shapes the editor cannot read are left as they were"
                )
            ));
        }
        if whole && m != IDENTITY {
            let follow = matches!(o.widths, Widths::Transform) || (matches!(o.widths, Widths::Auto) && m[1] == 0.0);
            let mut unsettled = 0usize;
            let labels: Vec<String> = font.masters.iter().map(|m| font.master_label(m).to_string()).collect();
            for (master, label) in std::sync::Arc::make_mut(&mut font.masters).iter_mut().zip(&labels) {
                let what = format!("master `{label}`");
                // Where the edges of all glyphs move alike, any glyph's widths place the guides.
                let alike = if follow { None } else { edges_alike(&before, &font.glyphs, &master.id, m[0]) };
                let widths = (!follow).then(|| alike.unwrap_or((0.0, 0.0)));
                for g in &mut master.guides {
                    if !follow && alike.is_none() && reference(g) != Reference::Left {
                        unsettled += 1;
                    }
                    ctx.guide(m, g, Holder::Master, widths, &what)?;
                }
            }
            if unsettled > 0 {
                warnings.push(format!(
                    "{unsettled} of the masters' {guides} from the right sidebearing or the middle of the width, which this transform moves differently in each glyph: {they}",
            guides = glyphcraft_model::noun(unsettled, "guides counts", "guides count"),
            they = glyphcraft_model::noun(unsettled, "it is placed as for a width of 0, so check it", "they are placed as for a width of 0, so check them"),
                ));
            }
        }
        if m[3] != 1.0 || m[1] != 0.0 || m[5] != 0.0 {
            warnings.push("the masters' metrics, alignment zones and stems are left as they were".into());
        }
        kerning(&ctx, &mut font, m, o.widths, whole, &mut warnings)?;
        if o.scale_em {
            let target = round(f64::from(upem) * m[0].abs(), 1.0);
            if !(f64::from(glyphcraft_tables::limits::MIN_UNITS_PER_EM)..=f64::from(glyphcraft_tables::limits::MAX_UNITS_PER_EM)).contains(&target) {
                return Err(p.bad(format!("units per em would be {target}")));
            }
            font.units_per_em = target as u16;
        }
    }
    if let Some(target) = o.units_per_em {
        let (mut scaled, notes) = glyphcraft_fontinfo::scale::scale_font_reporting(&font, target).map_err(|e| p.bad(e.to_string()))?;
        glyphcraft_fontinfo::scale::keep_underline(&mut scaled, font.units_per_em);
        warnings.extend(notes);
        if scaled.units_per_em != font.units_per_em {
            warnings.extend(glyphcraft_fontinfo::scale::unscaled_texts(&scaled));
        }
        font = scaled;
    }
    let units_per_em = (before.units_per_em != font.units_per_em).then_some((before.units_per_em, font.units_per_em));
    // Counted among the glyphs that are written: a table drops the others below.
    let written = table.map(listed_names);
    // A listed glyph that uses one that goes is written with outlines, and without its metrics keys.
    let rewritten = written.as_ref().map_or_else(HashSet::new, |names| {
        let unlisted: HashSet<&str> = font.glyphs.iter().map(|g| g.name.as_str()).filter(|name| !names.contains(*name)).collect();
        rewritten_without(&font, &unlisted)
    });
    let glyphs_changed = font
        .glyphs
        .iter()
        .filter(|g| written.as_ref().is_none_or(|names| names.contains(g.name.as_str())))
        .filter(|g| rewritten.contains(&g.name) || before.glyph(&g.name).is_none_or(|old| old.layers != g.layers))
        .count();
    if let Some(entries) = table {
        let (kept, still_used) = keep_listed(font, entries)?;
        font = kept;
        warnings.extend(still_used_warning(&still_used));
    }
    Ok(Done { font, matrix, units_per_em, hints_kept: !hints_removed, glyphs_changed, skipped, warnings })
}

/// Horizontal pairs follow the horizontal factor and vertical pairs the vertical one, when the
/// whole font is transformed and the advances follow too.
fn kerning(ctx: &Ctx<'_>, font: &mut Font, m: [f64; 6], widths: Widths, whole: bool, warnings: &mut Vec<String>) -> Result<()> {
    let follows = matches!(widths, Widths::Auto | Widths::Transform) && m[1] == 0.0;
    let across = (follows && m[0] > 0.0).then_some(m[0]);
    let down = (follows && m[2] == 0.0 && m[3] > 0.0).then_some(m[3]);
    if font.kerning.is_empty() || (m[0] == 1.0 && m[3] == 1.0 && m[1] == 0.0) {
        return Ok(());
    }
    if !whole || across.is_none() {
        warnings.push("kerning is left as it was".into());
    }
    if !whole {
        return Ok(());
    }
    let kerning = std::sync::Arc::make_mut(&mut font.kerning);
    let tables = [(&mut kerning.ltr, across), (&mut kerning.rtl, across), (&mut kerning.vertical, down)];
    for (table, factor) in tables {
        let Some(factor) = factor else { continue };
        for master in &mut table.0 {
            for first in &mut master.firsts {
                for (_, v) in &mut first.seconds {
                    *v = ctx.value(*v * factor, "a kerning value")?;
                }
            }
        }
    }
    if let Some(factor) = across {
        for context in &mut kerning.context {
            for (_, v) in &mut context.values {
                *v = ctx.value(*v * factor, "a contextual kerning value")?;
            }
        }
    }
    Ok(())
}

/// The glyphs a glyph table keeps, by the names they have in the source.
fn listed_names(entries: &[GlyphTableEntry]) -> BTreeSet<&str> {
    entries.iter().filter_map(|e| if let GlyphKey::Name(n) = &e.source { Some(n.as_str()) } else { None }).collect()
}

/// The font with only the glyphs the table lists, renamed as it says, and what still uses an old name. A listed composite of a
/// glyph that goes is turned into outlines.
fn keep_listed(mut font: Font, entries: &[GlyphTableEntry]) -> Result<(Font, Vec<GlyphReference>)> {
    let listed = listed_names(entries);
    let unlisted: Vec<String> = font.glyphs.iter().filter(|g| !listed.contains(g.name.as_str())).map(|g| g.name.clone()).collect();
    // A lock keeps a glyph from being changed by hand; the list says which ones this file has.
    for name in &unlisted {
        font.glyph_mut(name)?.info.locked = false;
    }
    let settings = font.info.settings.clone();
    let mut session = Session::new();
    session.push_document(crate::cmd::shared::with_stated_positions(font), None);
    if !unlisted.is_empty() {
        session.execute("glyph.removeGlyph", &json!({"glyphs": unlisted, "components": "decompose", "metricsKeys": "dissolve"}))?;
    }
    let mut font = session.font()?.clone();
    std::sync::Arc::make_mut(&mut font.info).settings = settings;
    // All at once, so that glyphs can take each other's names.
    let renames: Vec<(String, String)> = entries
        .iter()
        .filter_map(|e| match (&e.source, &e.output) {
            (GlyphKey::Name(from), GlyphKey::Name(to)) if from != to => Some((from.clone(), to.clone())),
            _ => None,
        })
        .collect();
    let report = glyphcraft_model::rename_glyphs(&mut font, &renames)?;
    Ok((font, report.still_used))
}

/// The warning that names what keeps the old name of a renamed glyph; `None` when nothing does.
fn still_used_warning(uses: &[GlyphReference]) -> Option<String> {
    if uses.is_empty() {
        return None;
    }
    let mut shown: Vec<String> = uses.iter().take(MAX_STILL_USED).map(|u| format!("{} ({})", u.name, u.place)).collect();
    let more = uses.len().saturating_sub(MAX_STILL_USED);
    if more > 0 {
        shown.push(format!("{more} more"));
    }
    Some(format!("old glyph names still in use; change them by hand: {}", shown.join(", ")))
}
