//! How thick the thick and the thin strokes of a master are, as Change Weight names them, and how thick they usually are in
//! the Light and the Bold of a Regular.
//!
//! | Number | Where it comes from |
//! |---|---|
//! | Thick | The usual upright straight stroke of the master's small letters, else of all its letters; the master's first upright stem where the two are nearly alike, or where there is no such stroke |
//! | Thin | The usual one of the straight upright and steep strokes well under Thick, as in M, U, A and v; without such strokes, and in Han, Hangul and kana, of the level strokes |
//!
//! The letters are A to Z and a to z, or some of those the font has where it has none of these; for Han, Hangul and kana
//! some of its own. An italic is measured upright.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use glyphcraft_components::undrawn::is_cjk;
use glyphcraft_interp::Location;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::Value as PValue;
use glyphcraft_model::{Font, Glyph, Master, Shape, StyleClass, axes, shown_metrics};
use glyphcraft_pathops::strokes::{Measured, Strokes, THICKNESS, measured, middle};
use glyphcraft_pathops::{contours_from_bez, medial};
use serde_json::{Value, json};

use super::layer_display::resolved;
use super::stem_filters::layer_contours;
use super::*;
use crate::interp_cache::SessionInterpExt as _;
use crate::params::Params;

/// Most letters of a script without A to Z that are measured.
const SOME: usize = 60;
/// Most glyphs whose drawings one measurement depends on.
const MAX_PARTS: usize = 2_000;
/// What one measurement of a master may cost, in segment visits.
const WORK: usize = 200_000_000;
/// Measurements that are kept.
const KEPT: usize = 24;
/// A stroke runs upright or level within this many degrees.
const STRAIGHT_DEGREES: f64 = 8.0;
/// A stroke is steep from this many degrees on.
const STEEP_DEGREES: f64 = 40.0;
/// An upright or steep stroke under this part of Thick is a thin one.
const THIN: f64 = 0.75;
/// The part of all strokes that are not level which the thin ones make up at least.
const LEAST_THIN: f64 = 0.03;
/// The stem that a master states counts when it differs from the drawn ones by at most this part of them: a change of weight
/// leaves it as it was.
const STATED: f64 = 0.15;
/// What is wider than this many thick strokes is no stroke.
const WIDEST: f64 = 1.7;
/// A letter has contrast when its level strokes are under this part of the thick ones.
const CONTRAST: f64 = 0.8;
/// The weights that are a Regular.
const REGULAR: std::ops::RangeInclusive<f64> = 350.0..=450.0;
/// The weight of a font that states none.
const UNSTATED: f64 = 400.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "filter.strokeThickness",
        "Thickness of Thick and Thin Strokes",
        [],
        None,
        "{glyph?: name (a Han, Hangul or kana glyph is told by the strokes of such glyphs; default: by the letters A to Z), masters?: [ids] (default all), thick?: units (a wanted thickness of the thick strokes) | addThick?: units (added to each master's own)} how thick the thick and the thin strokes of each master are, in whole units, as `filter.changeWeight` takes them when `thickNow` and `thinNow` are left out: `thick` is measured on the upright stems of its letters, and is the master's first upright stem where that is within 15% of them; `thin` is measured on thin upright and steep strokes, else on level ones. `light` and `bold`: the usual numbers of a Light and a Bold, only for a master that is a Regular (weight 350 to 450). `thinFor`: with `thick` or `addThick`, the thin strokes that go with it. `alike`: the two are within 6%, so `filter.changeWeight` changes all strokes by the share of the thick ones. While a preview runs, the numbers are those from before it → {masters: [{master: id, name, weight, thick: units | null (nothing to measure), thin: units | null, contrast: bool, alike: bool, light: {thick, thin} | null, bold: {thick, thin} | null, thinFor?: units}]}",
        has_doc,
        stroke_thickness
    )]
}

/// Which glyphs tell how thick the strokes of a glyph are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Script {
    Letters,
    Cjk,
}

impl Script {
    pub(super) fn of(font: &Font, data: &GlyphData, glyph: &str) -> Self {
        if is_cjk(font, Some(data), glyph) { Self::Cjk } else { Self::Letters }
    }
}

/// How thick the strokes of a master are, in whole units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Numbers {
    pub thick: f64,
    pub thin: f64,
    /// Whether level strokes are clearly thinner than upright ones.
    pub contrast: bool,
}

/// What the strokes of the Light and the Bold are in parts of those of the Regular: (thick, thin). They are the middle values
/// of variable fonts with a weight axis.
struct Usual {
    light: (f64, f64),
    bold: (f64, f64),
}

const WITH_CONTRAST: Usual = Usual { light: (0.69, 0.81), bold: (1.61, 1.33) };
const WITHOUT_CONTRAST: Usual = Usual { light: (0.75, 0.77), bold: (1.69, 1.61) };

impl Numbers {
    pub(super) fn as_they_are(&self) -> Strokes {
        Strokes { thick: (self.thick, self.thick), thin: (self.thin, self.thin) }
    }

    fn usual(&self) -> &'static Usual {
        if self.contrast { &WITH_CONTRAST } else { &WITHOUT_CONTRAST }
    }

    /// How thick the thin strokes become with thick ones of `thick` units: on the line from no change to the usual Bold or
    /// Light, and by the same share where both are as good as one.
    pub(super) fn thin_for(&self, thick: f64) -> f64 {
        let more = thick / self.thick - 1.0;
        let (by_thick, by_thin) = if self.as_they_are().alike() {
            (1.0, 1.0)
        } else {
            let of = if more < 0.0 { self.usual().light } else { self.usual().bold };
            (of.0 - 1.0, of.1 - 1.0)
        };
        whole(self.thin * (1.0 + more * by_thin / by_thick))
    }

    fn style(&self, thick: f64) -> Value {
        let thick = whole(self.thick * thick);
        json!({ "thick": thick, "thin": self.thin_for(thick) })
    }
}

fn whole(units: f64) -> f64 {
    units.round().clamp(THICKNESS.0, THICKNESS.1)
}

// ── Measuring ───────────────────────────────────────────────────────────────────────────────────

/// What a measurement depends on. The glyphs are held, so none of them can have become another one at the same address.
struct Known {
    glyphs: Vec<Arc<Glyph>>,
    master: String,
    /// The units per em, the first stem and the slant of each letter.
    numbers: Vec<u64>,
    script: Script,
    found: Option<Numbers>,
}

static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());

/// The glyphs that tell how thick the strokes of `script` are, and whether they are of that script.
fn letters<'f>(font: &'f Font, data: &GlyphData, script: Script) -> (Vec<&'f Arc<Glyph>>, bool) {
    let drawn = |g: &Glyph| g.layers.iter().any(|l| !l.shapes.is_empty());
    // Some of all, spread over the font: the first ones of a Han font have the fewest strokes.
    let some = |fits: &dyn Fn(&Glyph) -> bool| -> Vec<&'f Arc<Glyph>> {
        let all: Vec<&Arc<Glyph>> = font.glyphs.as_arcs().iter().filter(|g| fits(g) && drawn(g)).collect();
        let step = all.len().div_ceil(SOME).max(1);
        all.into_iter().step_by(step).collect()
    };
    let cjk = |g: &Glyph| is_cjk(font, Some(data), &g.name);
    if script == Script::Cjk {
        let own = some(&|g| !g.unicodes.is_empty() && cjk(g));
        if !own.is_empty() {
            return (own, true);
        }
    }
    font.glyphs.index_codes();
    let latin: Vec<_> = ('a'..='z').chain('A'..='Z').filter_map(|c| font.glyphs.find_by_code(u32::from(c), drawn)).collect();
    if !latin.is_empty() {
        return (latin, script == Script::Letters);
    }
    let letter = |g: &Glyph| g.unicodes.first().copied().and_then(char::from_u32).is_some_and(char::is_alphabetic);
    let others = some(&|g| letter(g) && !cjk(g));
    if !others.is_empty() {
        return (others, script == Script::Letters);
    }
    (some(&cjk), script == Script::Cjk)
}

/// How thick the strokes of `script` are in `master`; `None` where nothing can be measured.
pub(super) fn numbers(font: &Font, data: &GlyphData, master: &Master, script: Script) -> Result<Option<Numbers>> {
    let (letters, own) = letters(font, data, script);
    // The stems of a font with letters are theirs, not those of its Han glyphs.
    let has_latin = || font.glyphs.find_by_code(u32::from('n'), |_| true).is_some();
    let stem = if script == Script::Cjk && own && has_latin() { None } else { font.first_stem(master, false) };
    let slants: Vec<f64> = letters.iter().map(|g| shown_metrics::glyph_slant(font, master, Some(g), Some(data))).collect();
    let em = f64::from(font.units_per_em.max(1));
    let keys: Vec<u64> = [em, stem.unwrap_or(0.0)].iter().chain(&slants).map(|v| v.to_bits()).collect();
    let glyphs = with_parts(font, &letters);

    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |k: &Known| {
        k.script == script
            && k.master == master.id
            && k.numbers == keys
            && k.glyphs.len() == glyphs.len()
            && k.glyphs.iter().zip(&glyphs).all(|(a, b)| Arc::ptr_eq(a, b))
    };
    if let Some(k) = known().iter().find(|k| same(k)) {
        return Ok(k.found);
    }
    let found = measure(font, master, (&letters, &slants), (stem, script == Script::Cjk && own), em)?;
    let mut list = known();
    if list.len() >= KEPT {
        list.remove(0);
    }
    list.push(Known { glyphs, master: master.id.clone(), numbers: keys, script, found });
    Ok(found)
}

/// `letters` with all glyphs that their components show, through nested ones.
fn with_parts(font: &Font, letters: &[&Arc<Glyph>]) -> Vec<Arc<Glyph>> {
    let mut out: Vec<Arc<Glyph>> = letters.iter().map(|g| Arc::clone(g)).collect();
    let mut seen: HashSet<String> = out.iter().map(|g| g.name.clone()).collect();
    let mut next = 0;
    while let Some(glyph) = out.get(next).cloned() {
        next += 1;
        for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
            if let Shape::Component(c) = shape
                && out.len() < MAX_PARTS
                && !seen.contains(c.glyph.as_str())
                && let Some(part) = font.glyph(&c.glyph)
            {
                seen.insert(part.name.clone());
                out.push(Arc::clone(part));
            }
        }
    }
    out
}

fn measure(
    font: &Font,
    master: &Master,
    (letters, slants): (&[&Arc<Glyph>], &[f64]),
    (stem, level_first): (Option<f64>, bool),
    em: f64,
) -> Result<Option<Numbers>> {
    let mut work = WORK;
    let (mut small, mut all): (Vec<Measured>, Vec<Measured>) = (Vec::new(), Vec::new());
    for (glyph, slant) in letters.iter().zip(slants) {
        crate::work::check()?;
        let Some(layer) = glyph.layer(&master.id) else { continue };
        let mut contours = if layer.shapes.iter().any(|s| matches!(s, Shape::Component(_))) {
            contours_from_bez(&resolved(font, &layer.shapes, &master.id))
        } else {
            layer_contours(&layer.resolved()).0
        };
        contours.retain(|c| c.closed && c.to_bez().is_ok());
        let slant = medial::leaning(&contours, *slant);
        contours.iter_mut().flat_map(|c| &mut c.nodes).for_each(|n| n.point.x -= slant * n.point.y);
        // A drawing that cannot be measured says nothing.
        let Ok(places) = measured(&contours, em, &mut work) else { continue };
        if glyph.unicodes.first().copied().and_then(char::from_u32).is_some_and(char::is_lowercase) {
            small.extend(places.iter().copied());
        }
        all.extend(places);
    }
    Ok(told_by(&small, &all, stem, level_first))
}

/// The numbers that the places of the strokes tell, `small` being those of small letters.
fn told_by(small: &[Measured], all: &[Measured], stem: Option<f64>, level_first: bool) -> Option<Numbers> {
    let part = |degrees: f64| degrees.to_radians().sin();
    let is_level = |m: &Measured| m.run.y.abs() < part(STRAIGHT_DEGREES);
    let is_upright = |m: &Measured| m.run.x.abs() < part(STRAIGHT_DEGREES);
    let usual = |list: &[Measured], fits: &dyn Fn(&Measured) -> bool| middle(list.iter().filter(|m| fits(m)).map(|m| (m.width, m.length)));
    let stems = |list: &[Measured]| usual(list, &|m| m.straight && is_upright(m)).or_else(|| usual(list, &is_upright));
    let drawn = stems(small).or_else(|| stems(all));
    let stated = stem.filter(|stem| drawn.is_none_or(|drawn| (stem - drawn).abs() <= STATED * drawn));
    let thick = stated.or(drawn).or_else(|| usual(all, &|_| true)).map(whole)?;

    let stroke = |m: &Measured| m.width < WIDEST * thick;
    let level = usual(all, &|m| is_level(m) && stroke(m));
    let is_thin = |m: &Measured| m.straight && m.run.y.abs() > part(STEEP_DEGREES) && m.width < THIN * thick;
    let length = |fits: &dyn Fn(&Measured) -> bool| all.iter().filter(|m| fits(m)).map(|m| m.length).sum::<f64>();
    let enough = length(&is_thin) > LEAST_THIN * length(&|m| !is_level(m) && stroke(m));
    let steep = usual(all, &is_thin).filter(|_| enough);
    let thin = if level_first { level.or(steep) } else { steep.or(level) };
    Some(Numbers { thick, thin: thin.map_or(thick, whole), contrast: level.is_some_and(|level| level < CONTRAST * thick) })
}

// ── What Change Weight is asked for ─────────────────────────────────────────────────────────────

/// The thicknesses a call of Change Weight names.
#[derive(Clone, Copy, Debug)]
pub(super) enum Wanted {
    /// The same for every master, with what the strokes are now where the call says so.
    To { thick: Option<f64>, thin: Option<f64>, thick_now: Option<f64>, thin_now: Option<f64> },
    /// Units that each master adds to its own.
    Add { thick: Option<f64>, thin: Option<f64> },
}

impl Wanted {
    /// `None` when the call names no thickness.
    pub(super) fn parse(p: &Params) -> Result<Option<Self>> {
        let of = |key: &str| p.opt_f64(key);
        let (thick, thin, thick_now, thin_now) = (of("thick")?, of("thin")?, of("thickNow")?, of("thinNow")?);
        let (add_thick, add_thin) = (of("addThick")?, of("addThin")?);
        let (to, now, add) = (thick.or(thin).is_some(), thick_now.or(thin_now).is_some(), add_thick.or(add_thin).is_some());
        if !(to || now || add) {
            return Ok(None);
        }
        if p.get("amount").is_some() || p.get("horizontal").is_some() {
            return Err(p.bad("give `amount`, or the thickness of thick and thin strokes, not both"));
        }
        if add && (to || now) {
            return Err(
                p.bad("`addThick` and `addThin` go by each master's own strokes: give them without `thick`, `thin`, `thickNow` and `thinNow`")
            );
        }
        if now && !to {
            return Err(p.bad("`thickNow` and `thinNow` need a wanted `thick` or `thin`"));
        }
        for (key, value) in [("thick", thick), ("thin", thin), ("thickNow", thick_now), ("thinNow", thin_now)] {
            if value.is_some_and(|v| !(THICKNESS.0..=THICKNESS.1).contains(&v)) {
                return Err(p.bad(format!("`{key}` must be from {} to {} units", THICKNESS.0, THICKNESS.1)));
            }
        }
        for (key, value) in [("addThick", add_thick), ("addThin", add_thin)] {
            if value.is_some_and(|v| v.abs() > THICKNESS.1) {
                return Err(p.bad(format!("`{key}` must be within ±{} units", THICKNESS.1)));
            }
        }
        Ok(Some(if add { Self::Add { thick: add_thick, thin: add_thin } } else { Self::To { thick, thin, thick_now, thin_now } }))
    }

    /// Whether the master has to be measured.
    fn measures(&self) -> bool {
        !matches!(self, Self::To { thick_now: Some(_), thin_now: Some(_), .. })
    }

    /// What the strokes of a master with `own` numbers are to be.
    fn strokes(&self, own: Option<Numbers>) -> Option<Strokes> {
        let (now, thick, thin) = match *self {
            Self::To { thick, thin, thick_now, thin_now } => {
                let (thick_now, thin_now) = (thick_now.or(own.map(|o| o.thick))?, thin_now.or(own.map(|o| o.thin))?);
                // Without a measurement the numbers themselves tell the contrast.
                let contrast = own.map_or(thin_now < CONTRAST * thick_now, |o| o.contrast);
                (Numbers { thick: thick_now, thin: thin_now, contrast }, thick, thin)
            }
            Self::Add { thick, thin } => {
                let own = own?;
                (own, thick.map(|more| own.thick + more), thin.map(|more| own.thin + more))
            }
        };
        let wanted = thick.unwrap_or(now.thick);
        let chained = || if thick.is_some() && wanted != now.thick { now.thin_for(wanted) } else { now.thin };
        Some(Strokes { thick: (now.thick, wanted), thin: (now.thin, thin.unwrap_or_else(chained)) })
    }
}

/// The strokes that Change Weight asks of each master, measured on a font as it was before the change.
pub(super) struct Asked {
    font: Arc<Font>,
    data: Arc<GlyphData>,
    wanted: Wanted,
    known: HashMap<(String, Script), Strokes>,
}

impl Asked {
    pub(super) fn new(font: Arc<Font>, data: Arc<GlyphData>, wanted: Wanted) -> Self {
        Self { font, data, wanted, known: HashMap::new() }
    }

    pub(super) fn of(&mut self, p: &Params, glyph: &str, master: &str) -> Result<Strokes> {
        let script = Script::of(&self.font, &self.data, glyph);
        let key = (master.to_string(), script);
        if let Some(strokes) = self.known.get(&key) {
            return Ok(*strokes);
        }
        let master = self.font.master(master).ok().or_else(|| self.font.masters.first()).ok_or_else(|| p.bad("the font has no masters"))?;
        let own = if self.wanted.measures() { numbers(&self.font, &self.data, master, script)? } else { None };
        let strokes = self.wanted.strokes(own).ok_or_else(|| {
            p.bad(format!("master `{}` has no strokes to measure: give `thickNow` and `thinNow` with `thick` and `thin`", master.name))
        })?;
        for (name, (now, wanted)) in [("thick", strokes.thick), ("thin", strokes.thin)] {
            if !(THICKNESS.0..=THICKNESS.1).contains(&wanted) {
                return Err(p.bad(format!("the {name} strokes of master `{}` are {now} units and would become {wanted}", master.name)));
            }
        }
        self.known.insert(key, strokes);
        Ok(strokes)
    }
}

// ── filter.strokeThickness ──────────────────────────────────────────────────────────────────────

/// The weight of `master`, 400 for a Regular: what it states, else where it lies on the weight axis.
fn weight(s: &mut Session, font: &Font, master: &Master) -> f64 {
    if let Some(i) = font.axes.iter().position(|a| a.tag == "wght") {
        if let Some(stated) = axes::master_stated_value(font, i, master) {
            return stated;
        }
        let place = s.designspace().ok().and_then(|ds| ds.to_external(&Location(master.location.in_order(&font.axes).into_owned())).ok());
        return place.and_then(|place| place.0.get(i).copied()).unwrap_or_else(|| master.location.design(&font.axes, i));
    }
    let number = |v: &PValue| v.as_num().map(|n| n.as_f64()).or_else(|| v.as_str()?.trim().parse().ok());
    let class = master.params.get("weightClass").or_else(|| font.info.params.get("weightClass")).and_then(number);
    let named = || glyphcraft_fontinfo::editor::weight_class(Some(&StyleClass::Name(master.name_parts.weight.clone()?)));
    class.or_else(named).filter(|v| v.is_finite()).unwrap_or(UNSTATED)
}

fn stroke_thickness(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("filter.strokeThickness", v)?;
    let font = s.font_before_preview()?;
    let data = s.glyph_data()?;
    let script = match p.opt_str("glyph")? {
        Some(name) if font.glyph(name).is_none() => return Err(p.bad(format!("there is no glyph `{name}`"))),
        Some(name) => Script::of(&font, &data, name),
        None => Script::Letters,
    };
    let (thick, add) = (p.opt_f64("thick")?, p.opt_f64("addThick")?);
    if thick.is_some() && add.is_some() {
        return Err(p.bad("give `thick` or `addThick`, not both"));
    }
    let masters: Vec<&Master> = match p.opt_strings("masters")? {
        Some(ids) => ids.into_iter().map(|id| font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))).collect::<Result<_>>()?,
        None => font.masters.iter().collect(),
    };
    let mut out = Vec::with_capacity(masters.len());
    for master in masters {
        let weight = weight(s, &font, master);
        let mut entry = json!({ "master": master.id, "name": master.name, "weight": weight, "thick": null, "thin": null, "contrast": false, "alike": false, "light": null, "bold": null });
        if let (Some(own), Some(o)) = (numbers(&font, &data, master, script)?, entry.as_object_mut()) {
            o.insert("thick".into(), json!(own.thick));
            o.insert("thin".into(), json!(own.thin));
            o.insert("contrast".into(), json!(own.contrast));
            o.insert("alike".into(), json!(own.as_they_are().alike()));
            if REGULAR.contains(&weight) {
                o.insert("light".into(), own.style(own.usual().light.0));
                o.insert("bold".into(), own.style(own.usual().bold.0));
            }
            if let Some(wanted) = thick.or(add.map(|more| own.thick + more)) {
                o.insert("thinFor".into(), json!(own.thin_for(whole(wanted))));
            }
        }
        out.push(entry);
    }
    Ok(json!({ "masters": out }))
}
