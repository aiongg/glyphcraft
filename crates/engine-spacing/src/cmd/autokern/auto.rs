//! `kerning.autoKern`: a kerning value for each pair, from the white between its two glyphs.
//!
//! # The value
//! The white is [`optical::gap`]: ink seen under [`SLOPE`], each row held to `depth` (one x-height by default), the
//! harmonic mean from the baseline to the cap height. The value goes [`STRENGTH`] of the way from the pair's white to its
//! target: designers take out part of a hole. It stops, but for the rounding, where two glyphs come as close as [`CLOSEST`]
//! of what n n have between them. Most tight pairs they leave alone, so a pair gets looser only where the ink of the two
//! would touch, half as far as it would get tighter ([`LOOSEN`]) and no further than to be clear of each other.
//!
//! With `touching` the white is the closest approach of the two instead, and the value goes [`TOUCHING_STRENGTH`] of the
//! way. With it, and with a target of the call's own, a value may loosen any pair. With `whole` the value goes all of the
//! way, for any pair, also when it loosens.
//!
//! The target is the mean of the two glyphs' references: the white of H H for a capital or figure, of n n for the rest, of
//! the like letters in other scripts ([`REFERENCES`]). A punctuation mark or symbol takes the reference of its neighbour,
//! moved [`OWN`] of the way to the white it has itself beside that reference: its sidebearings are drawn for that.
//!
//! The numbers were set on the stored kerning of five open fonts and checked on others (`docs/plans/M13.md` § "R21.K").
//!
//! # Where a value goes
//! A pair that has a value, of its own or through its groups, is stored already. A new value replaces it where it is
//! stored; a pair without one is stored for the groups of its glyphs. Several pairs asked for can be one stored pair: it is
//! measured once, on one member of each group. A pair with no value to give is removed; an exception is stored as 0
//! instead, as without it the pair would take what its groups have, now or after the same call.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use glyphcraft_spacing::kerning::Table;
use glyphcraft_spacing::optical;

use super::*;

/// How much further away ink counts per unit of height to a row above or below it.
const SLOPE: f64 = 2.0;
/// The same for the closest approach that limits tightening.
const CLOSEST_SLOPE: f64 = 1.0;
/// How far a value goes toward the target.
const STRENGTH: f64 = 0.45;
const TOUCHING_STRENGTH: f64 = 0.3;
/// The part of a loosening value that is kept.
const LOOSEN: f64 = 0.5;
/// How far a mark's target goes to the white the mark has beside a straight stem.
const OWN: f64 = 0.75;
/// The closest a value brings two glyphs, as a share of the closest approach of the lowercase reference pair.
const CLOSEST: f64 = 0.7;
/// The most one row counts by default, in x-heights.
const DEPTH_SHARE: f64 = 1.0;
/// The rows sampled reach this far below the baseline and above the cap height, in ems: ink there counts through the slope.
const BELOW: f64 = 0.3;
const ABOVE: f64 = 0.4;
/// A height metric below this share of the em is taken as not set.
const LEAST_HEIGHT: f64 = 0.1;
/// Heights where neither the metric nor the reference letter gives one, in ems.
const X_HEIGHT: f64 = 0.5;
const CAP_HEIGHT: f64 = 0.7;

/// The letters with straight stems a script's sides are compared with: script, letter for lowercase and letters without
/// case, letter for capitals and figures.
const REFERENCES: [(&str, char, char); 5] = [
    ("latin", 'n', 'H'),
    ("cyrillic", '\u{43D}', '\u{41D}'),
    ("greek", '\u{3B7}', '\u{397}'),
    ("hebrew", '\u{5D7}', '\u{5D7}'),
    ("arabic", '\u{627}', '\u{627}'),
];

/// Units new values are rounded to by default: 5, less in a font with fewer than 1000 units per em.
pub fn default_round(font: &Font) -> f64 {
    (f64::from(font.units_per_em) / 200.0).round().clamp(1.0, 5.0)
}

/// What a glyph is in a pair.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Capital,
    Letter,
    /// Punctuation, a symbol.
    Mark,
}

#[derive(Clone, Copy)]
struct Kind {
    class: Class,
    /// Row of [`REFERENCES`].
    script: usize,
    /// Why the glyph takes no kerning.
    refused: Option<&'static str>,
}

fn kind_of(g: &Glyph, data: &GlyphData) -> Kind {
    let props = glyph_props(g, data, false);
    let category = props.category.as_deref();
    let mark = if category == Some("Mark") { props.sub_category.as_deref() } else { None };
    let class = if props.case.as_deref() == Some("upper") || category == Some("Number") {
        Class::Capital
    } else if matches!(category, Some("Punctuation" | "Symbol" | "Separator")) || mark == Some("Spacing") {
        Class::Mark
    } else {
        Class::Letter
    };
    let script = props.script.as_deref().and_then(|s| REFERENCES.iter().position(|(name, ..)| *name == s)).unwrap_or(0);
    let combining = category == Some("Mark") && !matches!(mark, Some("Spacing" | "Spacing Combining"));
    Kind { class, script, refused: combining.then_some("a combining mark takes no kerning") }
}

/// The reference glyphs the font has, by row of [`REFERENCES`]: lowercase, capitals.
fn reference_glyphs(font: &Font) -> Vec<[Option<String>; 2]> {
    let find = |c: char| {
        let named = font.glyph(c.encode_utf8(&mut [0; 4])).map(|g| g.name.clone());
        named.or_else(|| font.encoded_glyph(u32::from(c)).map(|g| g.name.clone()))
    };
    REFERENCES.iter().map(|(_, lower, upper)| [find(*lower), find(*upper)]).collect()
}

/// The white at every sampled row on both sides of a glyph.
struct Whites {
    left: Vec<f64>,
    right: Vec<f64>,
    /// The same under [`CLOSEST_SLOPE`].
    near_left: Vec<f64>,
    near_right: Vec<f64>,
}

/// The gap of a pair, and what it should be.
struct Judged {
    gap: f64,
    target: f64,
    /// The closest approach, under [`CLOSEST_SLOPE`] and under [`SLOPE`].
    near: f64,
    clear: f64,
}

/// One master, measured as its pairs ask for it.
struct Measure<'a> {
    font: &'a Font,
    master: &'a str,
    sampled: Band,
    step: f64,
    /// The rows from the baseline to the cap height.
    rows: Range<usize>,
    least: f64,
    most: f64,
    touching: bool,
    whole: bool,
    references: &'a [[Option<String>; 2]],
    whites: RefCell<HashMap<String, std::result::Result<Rc<Whites>, String>>>,
    /// Gaps with a reference glyph, by left and right glyph.
    beside: RefCell<HashMap<(String, String), Option<f64>>>,
}

impl<'a> Measure<'a> {
    fn new(
        font: &'a Font,
        m: &'a Master,
        step: f64,
        depth: Option<f64>,
        depth_share: f64,
        (touching, whole): (bool, bool),
        references: &'a [[Option<String>; 2]],
    ) -> std::result::Result<Measure<'a>, String> {
        let em = f64::from(font.units_per_em).max(1.0);
        let top_of = |upper: usize| {
            let name = references.first()?.get(upper)?.as_deref()?;
            Outline::of(font, font.glyph(name)?, &m.id).ok().map(|o| o.y1)
        };
        // Some fonts leave a height at 0: the ink of the reference letter tells it then.
        let height = |kind: &str, upper: usize, share: f64| {
            let usable = |v: &f64| v.is_finite() && *v >= LEAST_HEIGHT * em && *v <= MAX_COORDINATE;
            font.metric(m, kind).map(|v| v.pos).filter(usable).or_else(|| top_of(upper).filter(usable)).unwrap_or(share * em)
        };
        let base = font.metric(m, metric::BASELINE).map_or(0.0, |v| v.pos);
        let (x_height, cap_height) = (height(metric::X_HEIGHT, LOWER, X_HEIGHT), height(metric::CAP_HEIGHT, CAPS, CAP_HEIGHT));
        let top = cap_height.max(base + LEAST_HEIGHT * em);
        let sampled = Band { bottom: base - BELOW * em, top: top + ABOVE * em };
        let (empty, _) = profile::profiles(&BezPath::new(), sampled, step).map_err(|e| format!("master `{}`: {e}", font.master_label(m)))?;
        let first = (0..empty.samples.len()).find(|i| empty.height(*i) >= base).unwrap_or(0);
        let end = (0..empty.samples.len()).rev().find(|i| empty.height(*i) <= top).map_or(0, |i| i.saturating_add(1));
        let least = em / 1_000.0;
        Ok(Measure {
            font,
            master: &m.id,
            sampled,
            step,
            rows: first..end.max(first.saturating_add(1)),
            least,
            most: depth.unwrap_or(depth_share * x_height).max(least),
            touching,
            whole,
            references,
            whites: RefCell::default(),
            beside: RefCell::default(),
        })
    }

    fn whites(&self, name: &str) -> std::result::Result<Rc<Whites>, String> {
        if let Some(found) = self.whites.borrow().get(name) {
            return found.clone();
        }
        let take = || {
            let g = self.font.glyph(name).ok_or("there is no such glyph")?;
            let outline = Outline::of(self.font, g, self.master)?;
            let (l, r) = profile::profiles(&outline.path, self.sampled, self.step).map_err(|e| e.to_string())?;
            let left = |slope| optical::white(&l, 0.0, slope).ok_or("no ink near the letters' heights");
            let right = |slope| optical::white(&r, outline.width, slope).ok_or("no ink near the letters' heights");
            Ok(Whites { left: left(SLOPE)?, right: right(SLOPE)?, near_left: left(CLOSEST_SLOPE)?, near_right: right(CLOSEST_SLOPE)? })
        };
        let found = take().map(Rc::new).map_err(|e: String| format!("glyph `{name}`: {e}"));
        self.whites.borrow_mut().insert(name.to_string(), found.clone());
        found
    }

    /// The white between `left` and `right` standing side by side without kerning.
    fn gap(&self, left: &str, right: &str) -> std::result::Result<f64, String> {
        let (l, r) = (self.whites(left)?, self.whites(right)?);
        let gap = if self.touching {
            optical::closest(&l.right, &r.left)
        } else {
            optical::gap(&l.right, &r.left, self.rows.clone(), self.least, self.most)
        };
        gap.ok_or_else(|| format!("`{left}` and `{right}` could not be measured"))
    }

    /// [`Self::gap`] where one of the two is a reference glyph; each is measured once.
    fn gap_beside(&self, left: &str, right: &str) -> Option<f64> {
        let key = (left.to_string(), right.to_string());
        if let Some(found) = self.beside.borrow().get(&key) {
            return *found;
        }
        let gap = self.gap(left, right).ok();
        self.beside.borrow_mut().insert(key, gap);
        gap
    }

    /// The reference glyph for a script and case: the script's own, else its other case, else Latin's, else any.
    fn reference(&self, script: usize, class: Class) -> Option<&'a str> {
        let (case, other) = if class == Class::Capital { (CAPS, LOWER) } else { (LOWER, CAPS) };
        let of = |row: usize, case: usize| self.references.get(row)?.get(case)?.as_deref();
        let measurable = |name: &&str| self.whites(name).is_ok();
        [of(script, case), of(script, other), of(0, case), of(0, other)]
            .into_iter()
            .chain((0..self.references.len()).map(|row| of(row, case)))
            .flatten()
            .find(measurable)
    }

    /// Judges `left` and `right`, in visual order, by the target `separation` or by that of the reference glyphs.
    fn judge(&self, (left, a): (&str, &Kind), (right, b): (&str, &Kind), separation: Option<f64>) -> std::result::Result<Judged, String> {
        let gap = self.gap(left, right)?;
        let (wl, wr) = (self.whites(left)?, self.whites(right)?);
        let near = optical::closest(&wl.near_right, &wr.near_left).unwrap_or(gap);
        let clear = optical::closest(&wl.right, &wr.left).unwrap_or(gap);
        // A mark goes with the letter beside it.
        let (ka, kb) = match (a.class, b.class) {
            (Class::Mark, Class::Mark) => (a, b),
            (Class::Mark, _) => (b, b),
            (_, Class::Mark) => (a, a),
            _ => (a, b),
        };
        let target = || {
            let (ra, rb) = (self.reference(ka.script, ka.class)?, self.reference(kb.script, kb.class)?);
            let (ga, gb) = (self.gap_beside(ra, ra)?, self.gap_beside(rb, rb)?);
            let mut target = (ga + gb) / 2.0;
            if a.class == Class::Mark {
                target += OWN * (self.gap_beside(left, rb)? - gb);
            }
            if b.class == Class::Mark {
                target += OWN * (self.gap_beside(ra, right)? - ga);
            }
            Some(target)
        };
        let target = separation.or_else(target).ok_or("there is no letter to compare with")?;
        Ok(Judged { gap, target, near, clear })
    }

    /// The closest approach of the lowercase reference pair of a script.
    fn least_near(&self, script: usize) -> Option<f64> {
        let w = self.whites(self.reference(script, Class::Letter)?).ok()?;
        optical::closest(&w.near_right, &w.near_left)
    }

    /// The value for a pair. With `loosens`, or with `whole`, it may move any two glyphs apart, else only two that touch.
    fn value(&self, judged: &Judged, script: usize, loosens: bool) -> f64 {
        let (strength, loosen) = match (self.whole, self.touching) {
            (true, _) => (1.0, 1.0),
            (false, true) => (TOUCHING_STRENGTH, LOOSEN),
            (false, false) => (STRENGTH, LOOSEN),
        };
        let value = strength * (judged.target - judged.gap);
        if value > 0.0 {
            let value = value * loosen;
            return if loosens || self.whole { value } else { value.min(-judged.clear).max(0.0) };
        }
        let limit = self.least_near(script).map_or(f64::NEG_INFINITY, |n| CLOSEST * n - judged.near);
        value.max(limit.min(0.0))
    }
}

const JOINED: &str = "the two letters join";

/// Whether two glyphs, in logical order, join: their names end in the forms that connect.
fn join(first: &str, second: &str) -> bool {
    let ends = |name: &str, forms: [&str; 2]| name.split('.').skip(1).any(|part| forms.contains(&part));
    ends(first, ["init", "medi"]) && ends(second, ["medi", "fina"])
}

/// The groups a pair's sides have, in place of its glyphs: where a pair without a value is stored.
fn in_groups(index: &KernIndex, direction: Direction, first: &Side, second: &Side) -> (Side, Side) {
    let lift = |side: &Side, position: Position| match side {
        Side::Glyph(name) => index.group(name, facing(direction, position)).map_or_else(|| side.clone(), |g| Side::Group(g.to_string())),
        Side::Group(_) => side.clone(),
    };
    (lift(first, Position::First), lift(second, Position::Second))
}

/// The stored pair a pair comes to: the first of its own and its groups' pairs that has a value, in lookup order, or that of
/// its groups.
fn stored_pair(index: &KernIndex, stored: &Stored, direction: Direction, f: &Side, s: &Side) -> (Side, Side) {
    let groups = in_groups(index, direction, f, s);
    let (fg, sg) = &groups;
    let at = [(f, s), (f, sg), (fg, s), (fg, sg)].into_iter().map(|(a, b)| (a.clone(), b.clone())).find(|pair| stored.contains_key(pair));
    at.unwrap_or(groups)
}

/// The further spellings a table stores some pairs under: the first one applies, and once it is gone the next would.
fn other_spellings(font: &Font, direction: Direction, master: &str, stored: &Stored) -> HashMap<(Side, Side), Vec<(String, String)>> {
    let mut out: HashMap<(Side, Side), Vec<(String, String)>> = HashMap::new();
    for lp in stored_pairs(font, direction, master) {
        let pair = (lp.left(), lp.right());
        if stored.get(&pair).is_some_and(|(f, s, _)| (f.as_str(), s.as_str()) != (lp.first, lp.second)) {
            out.entry(pair).or_default().push((lp.first.to_string(), lp.second.to_string()));
        }
    }
    out
}

/// What the glyphs of a run are, and the member each group is measured on, looked up once.
struct Members<'a> {
    font: &'a Font,
    data: &'a GlyphData,
    index: &'a KernIndex,
    direction: Direction,
    kinds: HashMap<String, Option<Kind>>,
    groups: HashMap<(Position, String), Option<String>>,
}

impl Members<'_> {
    /// `None` for a glyph the font does not have.
    fn kind(&mut self, name: &str) -> Option<Kind> {
        if let Some(kind) = self.kinds.get(name) {
            return *kind;
        }
        let kind = self.font.glyph(name).map(|g| kind_of(g, self.data));
        self.kinds.insert(name.to_string(), kind);
        kind
    }

    /// The glyph `side` is measured on: of a group the member that stands for it, or the first that takes kerning when that
    /// one does not.
    fn of(&mut self, side: &Side, position: Position) -> Option<String> {
        let (index, direction) = (self.index, self.direction);
        let Side::Group(group) = side else { return representative(index, side, direction, position) };
        let key = (position, group.clone());
        if let Some(found) = self.groups.get(&key) {
            return found.clone();
        }
        let stands = representative(index, side, direction, position);
        let mut takes = |name: &str| self.kind(name).is_some_and(|kind| kind.refused.is_none());
        let found = match &stands {
            Some(name) if !takes(name) => index.members(facing(direction, position), group).find(|name| takes(name)).map(str::to_string),
            _ => None,
        };
        let found = found.or(stands);
        self.groups.insert(key, found.clone());
        found
    }

    /// Why a pair asked for takes no kerning, whatever its groups hold.
    fn refused(&mut self, first: &Side, second: &Side) -> Option<&'static str> {
        let mut own = |side: &Side| match side {
            Side::Glyph(name) => self.kind(name).and_then(|kind| kind.refused),
            Side::Group(_) => None,
        };
        own(first).or_else(|| own(second)).or_else(|| match (first, second) {
            (Side::Glyph(f), Side::Glyph(s)) => join(f, s).then_some(JOINED),
            _ => None,
        })
    }
}

/// One stored pair a run judges, and the pairs asked for that it answers.
struct Place {
    pair: (Side, Side),
    asked: Vec<(Side, Side)>,
    previous: Option<f64>,
}

impl Place {
    /// The two glyphs to measure on, given the members that stand for the sides: where those join, the first two glyphs
    /// asked for by name, which don't ([`Members::refused`]). `None` when there are only joined ones.
    fn measured_on(&self, first: String, second: String) -> Option<(String, String)> {
        if !join(&first, &second) {
            return Some((first, second));
        }
        self.asked.iter().find_map(|pair| match pair {
            (Side::Glyph(f), Side::Glyph(s)) => Some((f.clone(), s.clone())),
            _ => None,
        })
    }
}

/// The stored pairs `asked` comes to in one master, in the order asked.
fn places(asked: &[(Side, Side)], index: &KernIndex, table: &Table<'_>, stored: &Stored, direction: Direction) -> Result<Vec<Place>> {
    let mut out: Vec<Place> = Vec::new();
    let mut at: HashMap<(Side, Side), usize> = HashMap::new();
    for (first, second) in asked {
        crate::work::check()?;
        let pair = stored_pair(index, stored, direction, first, second);
        if let Some(place) = at.get(&pair).and_then(|i| out.get_mut(*i)) {
            place.asked.push((first.clone(), second.clone()));
            continue;
        }
        at.insert(pair.clone(), out.len());
        out.push(Place { pair, asked: vec![(first.clone(), second.clone())], previous: table.value(first, second) });
    }
    Ok(out)
}

pub fn auto_kern(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.autoKern", v)?;
    let direction = horizontal(&p)?;
    let step = opt_in(&p, "step", profile::MIN_PROFILE_STEP..=MAX_COORDINATE)?;
    let (depth, share) = clipping(&p, DEPTH_SHARE)?;
    let separation = opt_in(&p, "separation", SIDEBEARING_RANGE)?;
    let min_kern = opt_in(&p, "minKern", 0.0..=MAX_KERN_VALUE)?.unwrap_or(0.0);
    let unit = opt_in(&p, "round", 1.0..=1_000.0)?;
    let only_closer = p.bool_or("onlyCloser", false)?;
    let touching = p.bool_or("touching", false)?;
    let whole = p.bool_or("whole", false)?;
    let keep_existing = p.bool_or("keepExisting", true)?;
    let apply = p.bool_or("apply", true)?;
    let mut skip: HashMap<String, Vec<(Side, Side)>> = HashMap::new();
    for (master, first, second) in skips(&p)? {
        skip.entry(master).or_default().push((first, second));
    }
    let data = s.glyph_data()?;
    let font = s.font()?;
    let step = step.unwrap_or((f64::from(font.units_per_em) / 200.0).max(profile::MIN_PROFILE_STEP));
    let unit = unit.unwrap_or_else(|| default_round(font));
    let index = KernIndex::new(font);
    let pairs = read_pairs(&p, font, &index, direction)?.ok_or_else(|| p.bad("give `pairs`, or `glyphsLeft` and `glyphsRight`"))?;
    if pairs.is_empty() {
        return Err(p.bad("there are no pairs to kern"));
    }
    let masters = master_ids(&p, font)?;
    if pairs.len().saturating_mul(masters.len()) > MAX_PAIRS {
        return Err(p.bad(format!("{} pairs in {} masters are more than {MAX_PAIRS}", pairs.len(), masters.len())));
    }
    let references = reference_glyphs(font);
    let mut members = Members { font, data: &data, index: &index, direction, kinds: HashMap::new(), groups: HashMap::new() };
    let mut refused = Vec::new();
    let mut taken = Vec::with_capacity(pairs.len());
    for pair in pairs {
        match members.refused(&pair.0, &pair.1) {
            Some(reason) => refused.push((pair, reason)),
            None => taken.push(pair),
        }
    }
    let pairs = taken;
    let mut skipped = Vec::new();
    let mut out = Vec::new();
    let mut targets = Map::new();
    let mut changes = Vec::new();
    for id in &masters {
        let m = font.master(id)?;
        if let Some(reason) = linked(font, m) {
            skipped.push(json!({"master": id, "reason": reason}));
            continue;
        }
        let measure = Measure::new(font, m, step, depth, share, (touching, whole), &references).map_err(|e| p.bad(e))?;
        let reference = |class: Class| measure.reference(0, class).and_then(|name| measure.gap_beside(name, name));
        let (lower, caps) = (reference(Class::Letter), reference(Class::Capital));
        targets.insert(id.clone(), json!({"lowercase": lower, "capitals": caps}));
        if separation.is_none() && lower.is_none() && caps.is_none() {
            return Err(p.bad(format!("master `{}` has neither n nor H to measure the target on; give `separation`", font.master_label(m))));
        }
        let stored = stored_by_sides(font, direction, id);
        let spellings = other_spellings(font, direction, id, &stored);
        let table = index.table(direction, id).map_err(|e| p.bad(e.to_string()))?;
        skipped.extend(refused.iter().map(|((first, second), reason)| pair_skip(first, second, id, *reason)));
        let places = places(&pairs, &index, &table, &stored, direction)?;
        let left_alone: HashSet<(Side, Side)> =
            skip.get(id).into_iter().flatten().map(|(f, sd)| stored_pair(&index, &stored, direction, f, sd)).collect();
        crate::work::plan(places.len());
        for place in places {
            crate::work::check()?;
            crate::work::advance(1, "pairs");
            let (first, second) = (&place.pair.0, &place.pair.1);
            let (Some(f), Some(sd)) = (members.of(first, Position::First), members.of(second, Position::Second)) else {
                skipped.push(pair_skip(first, second, id, "a group of the pair has no members"));
                continue;
            };
            let Some((f, sd)) = place.measured_on(f, sd) else {
                skipped.push(pair_skip(first, second, id, JOINED));
                continue;
            };
            let (left, right) = if direction == Direction::Rtl { (&sd, &f) } else { (&f, &sd) };
            let (Some(a), Some(b)) = (members.kind(left), members.kind(right)) else {
                skipped.push(pair_skip(first, second, id, "the pair names a glyph the font does not have"));
                continue;
            };
            if let Some(reason) = a.refused.or(b.refused) {
                skipped.push(pair_skip(first, second, id, reason));
                continue;
            }
            let judged = match measure.judge((left, &a), (right, &b), separation) {
                Ok(judged) => judged,
                Err(reason) => {
                    skipped.push(pair_skip(first, second, id, reason));
                    continue;
                }
            };
            let script = if a.class == Class::Mark { b.script } else { a.script };
            let value = round_to(measure.value(&judged, script, touching || separation.is_some()), unit);
            if !(value.is_finite() && value.abs() <= MAX_KERN_VALUE) {
                skipped.push(pair_skip(first, second, id, format!("the value would be {value}, beyond ±{MAX_KERN_VALUE}")));
                continue;
            }
            let dropped = value == 0.0 || value.abs() < min_kern || (only_closer && value > 0.0);
            let own = stored.get(&place.pair);
            let result = if left_alone.contains(&place.pair) {
                "skipped"
            } else if place.previous.is_some() && keep_existing {
                "kept"
            } else if !dropped {
                changes.push(Change::set(&stored, direction, id, first, second, value));
                "set"
            } else if in_groups(&index, direction, first, second) != place.pair {
                // An exception: without it the pair would take what its groups have.
                changes.push(Change::set(&stored, direction, id, first, second, 0.0));
                "set"
            } else if let Some((f, sd, _)) = own {
                let others = spellings.get(&place.pair).into_iter().flatten().cloned();
                changes.extend(std::iter::once((f.clone(), sd.clone())).chain(others).map(|(first, second)| Change {
                    master: id.clone(),
                    first,
                    second,
                    value: None,
                }));
                "removed"
            } else {
                "dropped"
            };
            let stored_value = if result == "set" && dropped { 0.0 } else { value };
            out.push(json!({
                "left": first.command(), "right": second.command(), "master": id, "value": stored_value,
                "gap": judged.gap, "target": judged.target, "previous": place.previous, "result": result,
                "for": place.asked.iter().map(|(l, r)| json!([l.command(), r.command()])).collect::<Vec<_>>(),
            }));
        }
    }
    if apply && !changes.is_empty() {
        s.edit("Auto Kern", |font| {
            apply_changes(font, direction, &changes);
            Ok(())
        })?;
    }
    let mut reply = json!({"pairs": out, "targets": targets, "skipped": skipped});
    with_preview_rows("kerning.autoKern", apply, &mut reply);
    Ok(reply)
}
