//! The measure of `kerning.buildGroups` and `kerning.similarGlyphs`: how far the sides of two glyphs differ.
//!
//! Per side, each glyph's clipped profile becomes, per row, its depth inward from the extreme. Two glyphs differ by the
//! root mean square of the depth differences: rows where both have ink compare depths; rows between the baseline and the
//! x-height (cap height for capitals and figures) where only one has ink count as the full clipping depth; rows in the
//! overshoot zones where only one has ink are left out. Over several masters the largest difference counts. Only glyphs
//! whose [`Kind`]s go together are compared.
//!
//! The x-height and the cap height say nothing of a glyph of a script without them (Arabic, Hebrew, Devanagari…), of a
//! glyph the glyph data does not know, or of any glyph when the master has no such height: many font files hold 0. Such
//! glyphs are compared over their **own height**: at every row where either has ink, and a row where only one has ink
//! counts as the full clipping depth unless it lies within [`OWN_SLACK`] of the ink of the other.
//!
//! Two sides never differ by more than the clipping depth, so with too small a depth all glyphs would count as alike:
//! [`tells_apart`].

use super::*;
use crate::joined_letters::joined_sides;

/// The band of the glyphs that neither the x-height nor the cap height says anything of.
const OWN: usize = 2;
/// The scripts whose letters stand between the baseline and the x-height or the cap height.
const SCRIPTS_WITH_HEIGHTS: [&str; 5] = ["latin", "greek", "cyrillic", "armenian", "coptic"];
/// The x-height the clipping depth is a share of in a master that has none, as a share of the em.
const USUAL_X_HEIGHT: f64 = 0.5;
/// How much further than another glyph one may reach before the rows count, among glyphs compared over their own height, as
/// a share of the em: overshoots.
const OWN_SLACK: f64 = 0.02;
/// How far from the baseline a glyph compared over its own height may reach, in ems. All these glyphs have the same rows, so
/// one that reaches very far would leave few of them to the others.
const OWN_REACH: f64 = 3.0;

/// What is compared with what ([`Kind::goes_with`]): glyphs of one band and one script; those without a script, such as
/// figures, for themselves. A side that is joined to the next letter, as in the forms of Arabic letters, is compared with
/// joined ones only.
#[derive(Clone, Debug)]
pub(super) struct Kind {
    band: usize,
    script: Option<String>,
    /// Whether the left and the right side are joined to another letter.
    joined: (bool, bool),
}

impl Kind {
    pub(super) fn of(g: &Glyph, data: &GlyphData) -> Kind {
        let props = glyph_props(g, data, false);
        let by_code = || glyph_code_script(g, data);
        let script = props.script.as_deref().filter(|script| !script.is_empty()).or_else(by_code);
        let joined = joined_sides(g, props.direction.as_deref() == Some("RTL"), data);
        let heights = props.category.as_deref().is_some() && script.is_none_or(|script| SCRIPTS_WITH_HEIGHTS.contains(&script));
        Kind { band: if heights { band_of(g, data) } else { OWN }, script: script.map(str::to_string), joined }
    }

    /// Whether the glyph belongs to no script, as a figure or a part of letters does.
    pub(super) fn is_of_no_script(&self) -> bool {
        self.script.is_none()
    }

    /// Whether `side` is joined to the next letter.
    pub(super) fn is_joined(&self, side: GroupSide) -> bool {
        match side {
            GroupSide::Left => self.joined.0,
            GroupSide::Right => self.joined.1,
            GroupSide::Top | GroupSide::Bottom => false,
        }
    }

    /// Whether the glyph stands between the baseline and the x-height or the cap height.
    pub(super) fn has_heights(&self) -> bool {
        self.band != OWN
    }

    /// Whether `side` of a glyph of this kind is compared with that of one of the kind `other`.
    pub(super) fn goes_with(&self, other: &Kind, side: GroupSide) -> bool {
        self.band == other.band && self.script == other.script && self.is_joined(side) == other.is_joined(side)
    }
}

/// The script of the character a glyph stands for, where the glyph data says none by its name, as for some ligatures with a
/// code of their own.
fn glyph_code_script<'d>(glyph: &Glyph, data: &'d GlyphData) -> Option<&'d str> {
    glyph.unicodes.iter().find_map(|code| data.script_for_code_point(*code))
}

/// Whether sides clipped to `depth` can be told apart when they may differ by `most`: two that differ by the whole depth in
/// half of their rows must not count as alike.
pub(super) fn tells_apart(depth: f64, most: f64) -> bool {
    depth > most * std::f64::consts::SQRT_2
}

/// The rows the glyphs of one band are measured at.
struct Rows {
    band: Band,
    step: f64,
    /// The heights between which a row counts where only one of two glyphs has ink. `None` for glyphs compared over their own
    /// height.
    core: Option<(f64, f64)>,
}

impl Rows {
    /// The rows of the band up to `height`; `None` when the master has no such height above its baseline.
    fn up_to(font: &Font, m: &Master, height: &str, step: f64) -> Option<Rows> {
        let base = font.metric(m, metric::BASELINE).map_or(0.0, |base| base.pos);
        font.metric(m, height).filter(|top| top.pos > base)?;
        let (band, core) = band(font, m, height, 0.0);
        Some(Rows { band, step, core: Some(core) })
    }

    /// Rows over all of `outlines`, further apart than `step` where there would be too many; `None` without outlines.
    fn over<'a>(outlines: impl Iterator<Item = &'a Outline>, step: f64) -> Option<Rows> {
        let (bottom, top) = outlines.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), o| (lo.min(o.y0), hi.max(o.y1)));
        let most_rows = (profile::MAX_PROFILE_SAMPLES - 1) as f64;
        (bottom <= top).then(|| Rows { band: Band { bottom, top }, step: step.max((top - bottom) / most_rows), core: None })
    }
}

/// The sides of a set of glyphs in one master.
pub(super) struct Shapes {
    rows: [Option<Rows>; 3],
    /// [`OWN_SLACK`] in units.
    slack: f64,
    /// How far inward from its extreme each side is compared.
    pub(super) depth: f64,
    /// The clipped profiles of each glyph, or why it has none.
    sides: HashMap<String, std::result::Result<Profiles, String>>,
}

impl Shapes {
    /// Measures `glyphs`, each with its kind, every `step` units, clipped to `depth` or to `share` of the x-height. `Err`
    /// when the bands of the master cannot be sampled at `step`.
    pub(super) fn new(
        font: &Font,
        m: &Master,
        step: f64,
        (depth, share): (Option<f64>, f64),
        glyphs: &[(String, Kind)],
    ) -> std::result::Result<Shapes, String> {
        let refused = |e: profile::ProfileError| format!("master `{}`: {e}", font.master_label(m));
        let em = f64::from(font.units_per_em);
        let reach = OWN_REACH * em;
        let [lower, caps] = [metric::X_HEIGHT, metric::CAP_HEIGHT].map(|height| Rows::up_to(font, m, height, step));
        for rows in [&lower, &caps].into_iter().flatten() {
            profile::profiles(&BezPath::new(), rows.band, step).map_err(refused)?;
        }
        let x_height = lower.as_ref().and_then(|rows| rows.core).map_or(USUAL_X_HEIGHT * em, |(base, top)| top - base);
        let depth = depth.unwrap_or(share * x_height);
        let mut rows = [lower, caps, None];
        let mut outlines = Vec::with_capacity(glyphs.len());
        for (name, kind) in glyphs {
            let outline = font.glyph(name).ok_or_else(|| "there is no such glyph".to_string()).and_then(|g| Outline::of(font, g, &m.id));
            let own = rows.get(kind.band).is_none_or(Option::is_none);
            let outline = outline.and_then(|o| {
                let far = own && (o.y0 < -reach || o.y1 > reach);
                if far { Err(format!("it reaches more than {OWN_REACH} ems from the baseline")) } else { Ok(o) }
            });
            outlines.push((name, kind.band, outline));
        }
        for (i, slot) in rows.iter_mut().enumerate().filter(|(_, slot)| slot.is_none()) {
            let drawn = outlines.iter().filter(|(_, band, _)| *band == i).filter_map(|(.., outline)| outline.as_ref().ok());
            *slot = Rows::over(drawn, step);
        }
        let mut sides = HashMap::with_capacity(outlines.len());
        for (name, band, outline) in outlines {
            let measured = match (outline, rows.get(band).and_then(Option::as_ref)) {
                (Err(e), _) => Err(format!("glyph `{name}`: {e}")),
                (Ok(outline), Some(rows)) => {
                    let (l, r) = profile::profiles(&outline.path, rows.band, rows.step).map_err(refused)?;
                    let inked = l.inked_rows() > 0;
                    let clipped = || (profile::clip_depth(&l, depth), profile::clip_depth(&r, depth));
                    inked.then(clipped).ok_or_else(|| format!("glyph `{name}` has no ink between the band's heights"))
                }
                (Ok(_), None) => Err(format!("glyph `{name}` was not measured")),
            };
            sides.insert(name.clone(), measured);
        }
        Ok(Shapes { rows, slack: OWN_SLACK * em, depth, sides })
    }

    /// Why the glyph `name` has no sides here.
    pub(super) fn unmeasured(&self, name: &str) -> Option<String> {
        match self.sides.get(name) {
            Some(Ok(_)) => None,
            Some(Err(reason)) => Some(reason.clone()),
            None => Some(format!("glyph `{name}` was not measured")),
        }
    }

    /// The measured `side` of the glyph `name`.
    pub(super) fn side(&self, name: &str, side: GroupSide) -> Option<&SideProfile> {
        let (left, right) = self.sides.get(name)?.as_ref().ok()?;
        Some(if side == GroupSide::Left { left } else { right })
    }

    /// The rows of `side` of the glyph `name`, ready to compare; none when it was not measured.
    pub(super) fn compared(&self, name: &str, kind: &Kind, side: GroupSide) -> Vec<Row> {
        let Some(prof) = self.side(name, side) else { return Vec::new() };
        let extreme = prof.extreme().unwrap_or(0.0);
        let depth_of = |x: f64| if side == GroupSide::Left { x - extreme } else { extreme - x };
        let counts: Vec<bool> = match self.rows.get(kind.band).and_then(|rows| rows.as_ref()?.core) {
            Some((bottom, top)) => (0..prof.samples.len()).map(|i| (bottom..=top).contains(&prof.height(i))).collect(),
            None => far_from_ink(&prof.samples, self.slack / prof.step),
        };
        prof.samples.iter().zip(counts).map(|(x, counts)| Row { depth: x.map(depth_of), counts }).collect()
    }
}

/// For each of `samples`, whether it lies more than `slack` rows from every one with ink.
fn far_from_ink(samples: &[Option<f64>], slack: f64) -> Vec<bool> {
    let mut far = vec![true; samples.len()];
    let mark = |since: &mut f64, x: &Option<f64>, far: &mut bool| {
        *since = if x.is_some() { 0.0 } else { *since + 1.0 };
        *far &= *since > slack;
    };
    let (mut below, mut above) = (f64::INFINITY, f64::INFINITY);
    for (x, far) in samples.iter().zip(far.iter_mut()) {
        mark(&mut below, x, far);
    }
    for (x, far) in samples.iter().zip(far.iter_mut()).rev() {
        mark(&mut above, x, far);
    }
    far
}

/// One row of a glyph's side.
#[derive(Clone, Copy)]
pub(super) struct Row {
    /// The depth inward from the extreme; `None` without ink.
    depth: Option<f64>,
    /// Whether the row counts when this glyph has no ink there and the other one has.
    counts: bool,
}

/// How far two rows differ. `None` where nothing is compared: neither has ink, or only one has and the row does not count for
/// the other.
pub(super) fn row_difference(a: Row, b: Row, depth: f64) -> Option<f64> {
    match (a.depth, b.depth) {
        (Some(x), Some(y)) => Some((x - y).abs()),
        (None, None) => None,
        (None, Some(_)) => a.counts.then_some(depth),
        (Some(_), None) => b.counts.then_some(depth),
    }
}

/// One glyph's side, ready to compare: its rows in each master.
pub(super) struct Candidate {
    pub(super) name: String,
    pub(super) kind: Kind,
    rows: Vec<Vec<Row>>,
}

impl Candidate {
    /// `side` of a glyph that every one of `shapes` measured.
    pub(super) fn of(shapes: &[Shapes], name: &str, kind: &Kind, side: GroupSide) -> Candidate {
        Candidate { name: name.to_string(), kind: kind.clone(), rows: shapes.iter().map(|one| one.compared(name, kind, side)).collect() }
    }
}

/// The difference between two candidates: the root mean square of their depth differences, the largest over the masters.
pub(super) fn difference(a: &Candidate, b: &Candidate, depths: &[f64]) -> f64 {
    let mut worst: f64 = 0.0;
    for ((ra, rb), depth) in a.rows.iter().zip(&b.rows).zip(depths) {
        let mut sum = 0.0;
        let mut n = 0usize;
        for d in ra.iter().zip(rb).filter_map(|(a, b)| row_difference(*a, *b, *depth)) {
            sum += d * d;
            n += 1;
        }
        let rms = if n == 0 { *depth } else { (sum / n as f64).sqrt() };
        worst = worst.max(rms);
    }
    worst
}
