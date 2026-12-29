//! Dimension cuts on reference glyphs: a list of letters per script, the strokes cut through on each, what every cut
//! measures in a master and the target noted for it. A script starts with a first set of letters whose cuts are found
//! from the outlines; the font keeps nothing of it until a command here changes something. Nothing of this changes a
//! drawing or an exported font.

use glyphcraft_engine_base::dimension_cuts::{Cut, MAX_CUTS, Outline, Places, cuts_of, glyph_list, read_number, set_cuts, set_glyph_list};
use glyphcraft_geom::{Point, Rect, Vec2};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::Value as PValue;
use glyphcraft_model::{Font, Glyph, Layer, MAX_COORDINATE, Shape, shown_metrics};
use serde_json::{Value, json};

use super::dimensions::{KEY, master_id, write_values};
use super::*;
use crate::params::Params;

/// Most reference glyphs of one script.
const MAX_GLYPHS: usize = 100;

/// The line a first cut is looked for on, as a share of the box around the drawing. In a leaning master all of it is meant in the
/// drawing set upright, so that an upright line leans with the letter.
#[derive(Clone, Copy)]
enum On {
    /// A level line at this share of the height.
    Row(f64),
    /// An upright line at this share of the width.
    Column(f64),
    /// An upright line between two stems, this far of the way from the left one to the right one.
    Between(f64),
    /// An upright line through the arm of a crossbar: right of the stem, or left of it where the right has no level stroke.
    Arm,
}

/// Which stretch of ink on that line, from the left or from below.
#[derive(Clone, Copy)]
enum Pick {
    First,
    Last,
    SecondLast,
    Middle,
}

#[derive(Clone, Copy)]
struct Slot {
    key: Option<&'static str>,
    on: On,
    pick: Pick,
}

const fn slot(key: Option<&'static str>, on: On, pick: Pick) -> Slot {
    Slot { key, on, pick }
}

use On::{Arm, Between, Column, Row};
use Pick::{First, Last, Middle, SecondLast};

/// The first letters of each script, with their cuts in the order of their numbers.
const FIRST: &[(&str, char, &[Slot])] = &[
    ("latin", 'H', &[slot(Some("HV"), Row(0.25), First), slot(Some("HH"), Between(0.5), Middle)]),
    ("latin", 'O', &[slot(Some("OV"), Row(0.5), First), slot(Some("OH"), Column(0.5), Last)]),
    ("latin", 'V', &[slot(None, Row(0.6), First), slot(None, Row(0.6), Last)]),
    ("latin", 'n', &[slot(Some("nV"), Row(0.3), First), slot(Some("nd"), Between(0.65), Last)]),
    ("latin", 'o', &[slot(Some("oV"), Row(0.5), First), slot(Some("oH"), Column(0.5), Last)]),
    ("latin", 't', &[slot(None, Row(0.3), First), slot(Some("tH"), Arm, Last)]),
    ("latin", 'v', &[slot(None, Row(0.6), First), slot(None, Row(0.6), Last)]),
    ("arabic", '\u{627}', &[slot(Some("arAlef"), Row(0.5), First)]),
    ("arabic", '\u{628}', &[slot(Some("arBar"), Column(0.5), Last), slot(None, Row(0.6), Last)]),
    ("arabic", '\u{646}', &[slot(None, Column(0.5), First), slot(None, Row(0.4), First)]),
    ("arabic", '\u{648}', &[slot(None, Column(0.5), Last), slot(None, Row(0.75), Last)]),
    ("han", '\u{6c38}', &[slot(None, Row(0.35), Middle), slot(None, Column(0.3), Last), slot(None, Row(0.2), Last), slot(None, Column(0.55), Last)]),
    (
        "han",
        '\u{56fd}',
        &[slot(None, Row(0.5), First), slot(None, Row(0.5), Last), slot(None, Column(0.3), Last), slot(None, Column(0.3), SecondLast)],
    ),
    ("greek", '\u{397}', &[slot(None, Row(0.25), First), slot(None, Between(0.5), Middle)]),
    ("greek", '\u{39f}', &[slot(None, Row(0.5), First), slot(None, Column(0.5), Last)]),
    ("greek", '\u{3bd}', &[slot(None, Row(0.6), First), slot(None, Row(0.6), Last)]),
    ("greek", '\u{3bf}', &[slot(None, Row(0.5), First), slot(None, Column(0.5), Last)]),
    ("greek", '\u{3c4}', &[slot(None, Row(0.3), First), slot(None, Column(0.15), Last)]),
    ("cyrillic", '\u{41d}', &[slot(None, Row(0.25), First), slot(None, Between(0.5), Middle)]),
    ("cyrillic", '\u{41e}', &[slot(None, Row(0.5), First), slot(None, Column(0.5), Last)]),
    ("cyrillic", '\u{43f}', &[slot(None, Row(0.3), First), slot(None, Column(0.5), Last)]),
    ("cyrillic", '\u{43e}', &[slot(None, Row(0.5), First), slot(None, Column(0.5), Last)]),
    ("cyrillic", '\u{442}', &[slot(None, Row(0.3), Middle), slot(None, Column(0.15), Last)]),
];

/// The fields of a letter for an upright and for a level stroke, for cuts a person adds.
const FIELDS: &[(char, Option<&str>, Option<&str>)] = &[
    ('H', Some("HV"), Some("HH")),
    ('O', Some("OV"), Some("OH")),
    ('n', Some("nV"), Some("nd")),
    ('o', Some("oV"), Some("oH")),
    ('t', None, Some("tH")),
    ('\u{627}', Some("arAlef"), None),
    ('\u{628}', None, Some("arBar")),
];

fn letter(c: u32, glyph: &Glyph) -> bool {
    glyph.unicodes.contains(&c)
}

fn first_slots(glyph: &Glyph) -> &'static [Slot] {
    FIRST.iter().find(|(_, c, _)| letter(u32::from(*c), glyph)).map(|(_, _, slots)| *slots).unwrap_or_default()
}

/// How far beside its line a first cut is looked for, in the order of trying.
const NEAR: [f64; 9] = [0.0, -0.05, 0.05, -0.1, 0.1, -0.15, 0.15, -0.2, 0.2];
/// How far to the side a stroke is measured again, and the most its two thicknesses differ there, as a share of the larger.
const STEP: f64 = 0.05;
const SAME: f64 = 0.25;
/// How thick a stroke is at least and at most, as a share of the stretch of ink on a line that crosses it at an angle.
const LEAST: f64 = 0.55;
const MOST: f64 = 1.25;

/// The first cut of `s` on a drawing that leans `lean` sideways for one unit up.
fn find(outline: &Outline, lean: f64, s: Slot) -> Option<Places> {
    let bounds = outline.upright_bounds(lean)?;
    let row = |share: f64| {
        let y = bounds.y0 + bounds.height() * share;
        (Point::new(bounds.x0 - 10.0 + lean * y, y), Vec2::new(1.0, 0.0))
    };
    let column = |x: f64| {
        let y = bounds.y0 - 10.0;
        (Point::new(x + lean * y, y), Vec2::new(lean, 1.0).normalize())
    };
    // The strokes on a level line, from left to right in the upright drawing.
    let strokes = |share: f64| {
        let (origin, dir) = row(share);
        outline.spans(origin, dir).into_iter().map(|(a, b)| (bounds.x0 - 10.0 + a, bounds.x0 - 10.0 + b)).collect::<Vec<_>>()
    };
    let cut = |(origin, dir): (Point, Vec2)| pick(outline, bounds.center(), lean, origin, dir, s.pick);
    match s.on {
        Row(share) => steady(|beside| cut(row(share + beside))),
        Column(share) => steady(|beside| cut(column(bounds.x0 + bounds.width() * (share + beside)))),
        Between(share) => {
            let (left, right) = NEAR.iter().find_map(|beside| match strokes(0.25 + beside).as_slice() {
                [left, right, ..] => Some((left.1, right.0)),
                _ => None,
            })?;
            steady(|beside| cut(column(left + (right - left) * (share + beside))))
        }
        Arm => {
            let (from, to) = *strokes(0.3).first()?;
            // The slanted top of a t with serifs is no crossbar.
            let level = |[a, b]: &Places| (b.x - a.x).abs() <= (*b - *a).hypot() * 0.2;
            let arm = |from: f64, to: f64| steady(|beside| cut(column(from + (to - from) * (0.5 + beside))).filter(level));
            arm(to, bounds.x1).or_else(|| arm(bounds.x0, from))
        }
    }
}

/// The first of the places `cut` finds near its line where the stroke is about as thick a little to the side: a tip, a joint or a
/// line that runs along the stroke has another thickness there. Where no place has that, as over a narrow counter, the first one.
fn steady(cut: impl Fn(f64) -> Option<Places>) -> Option<Places> {
    let even = NEAR.iter().find_map(|&beside| {
        let found = cut(beside)?;
        let same = |other: Places| {
            let (a, b) = (thickness(&found), thickness(&other));
            (a - b).abs() <= a.max(b) * SAME
        };
        [beside - STEP, beside + STEP].into_iter().any(|b| cut(b).is_some_and(same)).then_some(found)
    });
    even.or_else(|| NEAR.iter().find_map(|&beside| cut(beside)))
}

/// The cut through one stretch of ink on the line through `origin` along `dir`. `middle` is that of the drawing set upright.
fn pick(outline: &Outline, middle: Point, lean: f64, origin: Point, dir: Vec2, pick: Pick) -> Option<Places> {
    let spans = outline.spans(origin, dir);
    let span = match pick {
        First => spans.first(),
        Last => spans.last(),
        SecondLast => spans.len().checked_sub(2).and_then(|i| spans.get(i)),
        // The one nearest the middle of the drawing, along the line.
        Middle => {
            let middle = (Point::new(middle.x + lean * middle.y, middle.y) - origin).dot(dir);
            spans.iter().min_by(|a, b| ((a.0 + a.1) / 2.0 - middle).abs().total_cmp(&((b.0 + b.1) / 2.0 - middle).abs()))
        }
    }?;
    let cut = outline.cut_at(origin + dir * span.0, dir)?;
    // Another stretch than the line crosses is another stroke: past a joint, or beside a counter that the line misses.
    let share = thickness(&cut) / (span.1 - span.0);
    (LEAST..=MOST).contains(&share).then_some(cut)
}

fn outline_of(font: &Font, glyph: &Glyph, master: &str) -> Outline {
    glyph.layer(master).map(|layer| Outline::of(font, layer)).unwrap_or_default()
}

/// How far sideways `master` leans `glyph` for one unit up.
fn lean(font: &Font, glyph: &Glyph, master: &str) -> f64 {
    font.masters.iter().find(|m| m.id == master).map_or(0.0, |m| shown_metrics::glyph_slant(font, m, Some(glyph), None))
}

/// The places of a first cut on `master`, drawn as `outline`: found there, else carried over from a master where it is found.
fn first_places(font: &Font, glyph: &Glyph, outline: &Outline, s: Slot, master: &str) -> Option<Places> {
    let on = |o: &Outline, master: &str| find(o, lean(font, glyph, master), s);
    on(outline, master).or_else(|| {
        let mut others = font.masters.iter().filter(|m| m.id != master);
        others.find_map(|m| carried(font, glyph, &m.id, &on(&outline_of(font, glyph, &m.id), &m.id)?, master))
    })
}

/// The first cuts of `glyph` in every master; one that no master has the stroke of is left out.
fn first_cuts(font: &Font, glyph: &Glyph) -> Vec<Cut> {
    let slots = first_slots(glyph);
    if slots.is_empty() {
        return Vec::new();
    }
    let outlines: Vec<(&str, Outline)> = font.masters.iter().map(|m| (m.id.as_str(), outline_of(font, glyph, &m.id))).collect();
    let cut = |(i, s): (usize, &Slot)| {
        let places: Vec<(String, Places)> =
            outlines.iter().filter_map(|(m, o)| Some((m.to_string(), first_places(font, glyph, o, *s, m)?))).collect();
        let id = u32::try_from(i + 1).ok()?;
        (!places.is_empty()).then(|| Cut { id, key: s.key.map(str::to_string), places, targets: Vec::new() })
    };
    slots.iter().enumerate().filter_map(cut).collect()
}

/// The cuts of `glyph`: its own, else its first ones.
fn cuts(font: &Font, glyph: &Glyph) -> Vec<Cut> {
    cuts_of(glyph).unwrap_or_else(|| first_cuts(font, glyph))
}

/// The reference glyphs of `script`: the font's list, else the first letters it has a glyph for.
fn names(font: &Font, script: &str) -> Vec<String> {
    glyph_list(font, script).unwrap_or_else(|| {
        let first = FIRST.iter().filter(|(of, _, _)| *of == script);
        first.filter_map(|(_, c, _)| font.encoded_glyph(u32::from(*c)).map(|g| g.name.clone())).collect()
    })
}

/// Gives the font its own list of `script` with the cuts its glyphs show, before something of them changes.
fn keep(font: &mut Font, script: &str) -> Result<()> {
    if glyph_list(font, script).is_some() {
        return Ok(());
    }
    let list = names(font, script);
    for name in &list {
        let Some(glyph) = font.glyph(name).filter(|g| cuts_of(g).is_none()) else { continue };
        let found = first_cuts(font, glyph);
        if !found.is_empty() {
            set_cuts(&mut *font.glyph_mut(name)?, &found);
        }
    }
    set_glyph_list(font, script, &list);
    Ok(())
}

/// Two layers whose paths and components pair up node for node.
fn compatible(a: &Layer, b: &Layer) -> bool {
    a.shapes.len() == b.shapes.len()
        && a.shapes.iter().zip(&b.shapes).all(|pair| match pair {
            (Shape::Path(a), Shape::Path(b)) => {
                a.closed == b.closed && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind)
            }
            (Shape::Component(a), Shape::Component(b)) => a.glyph == b.glyph,
            (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
        })
}

/// The places of a cut on `master`, carried over from the drawing `from` of another master.
fn carried(font: &Font, glyph: &Glyph, from: &str, places: &Places, master: &str) -> Option<Places> {
    let (source, target) = (glyph.layer(from)?, glyph.layer(master)?);
    compatible(source, target).then(|| Outline::of(font, source).carry(places, &Outline::of(font, target)))?
}

/// What a cut measures in `master`: its places there and the thickness, or the last known places and why there is none.
fn measured(font: &Font, glyph: &Glyph, outline: &Outline, cut: &Cut, master: &str) -> (Option<Places>, Option<&'static str>) {
    let own = cut.places_of(master);
    if let Some(now) = own.and_then(|p| outline.measure(&p)) {
        return (Some(now), None);
    }
    // In the order of the masters, so that the same one is taken each time.
    let others = || font.masters.iter().filter_map(|m| Some((m.id.as_str(), cut.places_of(&m.id)?)));
    if own.is_none()
        && let Some(found) = others().find_map(|(from, p)| carried(font, glyph, from, &p, master))
    {
        return (Some(found), None);
    }
    let last = own.or_else(|| others().next().map(|(_, p)| p));
    let why = if outline.is_empty() {
        "notDrawn"
    } else if own.is_some() {
        "gone"
    } else {
        "doesNotFit"
    };
    (last, Some(why))
}

fn thickness(places: &Places) -> f64 {
    (places[0].distance(places[1]) * 100.0).round() / 100.0
}

/// The number the reference app's field `key` holds for `master`.
fn field(font: &Font, master: &str, key: &str) -> Option<f64> {
    font.info.user_data.get(KEY).and_then(PValue::as_dict)?.get(master).and_then(PValue::as_dict)?.get(key).and_then(read_number)
}

fn target(font: &Font, master: &str, cut: &Cut) -> Option<f64> {
    match &cut.key {
        Some(key) => field(font, master, key),
        None => cut.target_of(master),
    }
}

/// The script whose list a command is about: `script`, else that of `glyph`, else Latin.
fn script_of(p: &Params, font: &Font, data: &GlyphData) -> Result<String> {
    let script = match p.opt_str("script")? {
        Some(s) => s.to_lowercase(),
        None => p
            .opt_str("glyph")?
            .and_then(|name| font.glyph(name))
            .and_then(|g| shown_metrics::glyph_script(g, Some(data)))
            .unwrap_or_else(|| "latin".to_string()),
    };
    if script.is_empty() || script.chars().count() > 64 || script.chars().any(char::is_control) {
        return Err(p.bad("`script` must be a script name such as \"latin\""));
    }
    Ok(script)
}

/// What every command here reads first.
struct Asked<'a> {
    p: Params<'a>,
    script: String,
    master: String,
}

fn asked<'a>(s: &mut Session, command: &'static str, value: &'a Value) -> Result<Asked<'a>> {
    let p = Params::new(command, value)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    Ok(Asked { script: script_of(&p, font, &data)?, master: master_id(&p, font)?, p })
}

fn glyph<'f>(p: &Params, font: &'f Font) -> Result<&'f Glyph> {
    let name = p.str("glyph")?;
    font.glyph(name).map(|g| &**g).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))
}

fn cut_id(p: &Params) -> Result<u32> {
    let id = p.opt_int("cut", 0, i64::from(u32::MAX))?.ok_or_else(|| p.bad("`cut` is required"))?;
    u32::try_from(id).map_err(|_| p.bad("`cut` is out of range"))
}

fn no_cut(p: &Params, glyph: &str, id: u32) -> crate::EngineError {
    p.bad(format!("glyph `{glyph}` has no cut {id}"))
}

/// The cut a line from `from` to `to` makes through the stroke number `stroke` that it crosses, on `master`.
fn cut_from_line(p: &Params, font: &Font, glyph: &Glyph, master: &str) -> Result<Places> {
    let point = |key: &str| {
        let xy: Vec<f64> = p.array(key)?.iter().filter_map(Value::as_f64).filter(|v| v.abs() <= MAX_COORDINATE).collect();
        match xy.as_slice() {
            [x, y] => Ok(Point::new(*x, *y)),
            _ => Err(p.bad(format!("`{key}` must be [x, y] within ±{MAX_COORDINATE}"))),
        }
    };
    let (from, to) = (point("from")?, point("to")?);
    let length = from.distance(to);
    if length < 0.01 {
        return Err(p.bad("`from` and `to` are the same place"));
    }
    let dir = (to - from) / length;
    let outline = outline_of(font, glyph, master);
    let stroke = p.opt_int("stroke", 0, 1000)?.unwrap_or(0);
    let spans = outline.spans(from, dir);
    let span = spans.iter().filter(|(a, b)| *b > 0.0 && *a < length).nth(usize::try_from(stroke).unwrap_or(0));
    let span = span.ok_or_else(|| p.bad("the line crosses no such stroke"))?;
    outline.cut_at(from + dir * span.0, dir).ok_or_else(|| p.bad("draw the line across the stroke, from one edge to the other"))
}

/// The places of a new cut on `master` and every master whose drawing pairs up with it.
fn everywhere(font: &Font, glyph: &Glyph, master: &str, places: Places) -> Vec<(String, Places)> {
    let each = font.masters.iter().filter_map(|m| {
        let there = if m.id == master { Some(places) } else { carried(font, glyph, master, &places, &m.id) };
        Some((m.id.clone(), there?))
    });
    each.collect()
}

fn field_for(glyph: &Glyph, places: &Places) -> Option<&'static str> {
    let (_, upright, level) = FIELDS.iter().find(|(c, _, _)| letter(u32::from(*c), glyph))?;
    let across = places[1] - places[0];
    if across.x.abs() >= across.y.abs() { *upright } else { *level }
}

fn add_to_list(p: &Params, list: &mut Vec<String>, name: &str) -> Result<()> {
    if list.iter().any(|n| n == name) {
        return Ok(());
    }
    if list.len() >= MAX_GLYPHS {
        return Err(p.bad(format!("at most {MAX_GLYPHS} reference glyphs")));
    }
    list.push(name.to_string());
    Ok(())
}

fn add_cut(s: &mut Session, value: &Value) -> Result<Value> {
    let Asked { p, script, master } = asked(s, "dimensions.addCut", value)?;
    let (name, id, size) = s.edit("Add Dimension", |font| {
        keep(font, &script)?;
        let glyph = glyph(&p, font)?;
        let places = cut_from_line(&p, font, glyph, &master)?;
        let name = glyph.name.clone();
        let mut all = cuts(font, glyph);
        if all.len() >= MAX_CUTS {
            return Err(p.bad(format!("at most {MAX_CUTS} cuts in one glyph")));
        }
        let id = all.iter().map(|c| c.id).max().unwrap_or(0).saturating_add(1);
        let key = field_for(glyph, &places).filter(|k| !all.iter().any(|c| c.key.as_deref() == Some(k)));
        all.push(Cut { id, key: key.map(str::to_string), places: everywhere(font, glyph, &master, places), targets: Vec::new() });
        set_cuts(&mut *font.glyph_mut(&name)?, &all);
        let mut list = names(font, &script);
        add_to_list(&p, &mut list, &name)?;
        set_glyph_list(font, &script, &list);
        Ok((name, id, thickness(&places)))
    })?;
    Ok(json!({"script": script, "glyph": name, "cut": id, "thickness": size}))
}

fn move_cut(s: &mut Session, value: &Value) -> Result<Value> {
    let Asked { p, script, master } = asked(s, "dimensions.moveCut", value)?;
    let id = cut_id(&p)?;
    let size = s.edit("Move Dimension", |font| {
        keep(font, &script)?;
        let glyph = glyph(&p, font)?;
        let places = cut_from_line(&p, font, glyph, &master)?;
        let name = glyph.name.clone();
        let mut all = cuts(font, glyph);
        let cut = all.iter_mut().find(|c| c.id == id).ok_or_else(|| no_cut(&p, &name, id))?;
        cut.places = everywhere(font, glyph, &master, places);
        set_cuts(&mut *font.glyph_mut(&name)?, &all);
        Ok(thickness(&places))
    })?;
    Ok(json!({"cut": id, "thickness": size}))
}

fn delete_cut(s: &mut Session, value: &Value) -> Result<Value> {
    let Asked { p, script, .. } = asked(s, "dimensions.deleteCut", value)?;
    let id = cut_id(&p)?;
    s.edit("Delete Dimension", |font| {
        keep(font, &script)?;
        let glyph = glyph(&p, font)?;
        let name = glyph.name.clone();
        let mut all = cuts(font, glyph);
        let before = all.len();
        all.retain(|c| c.id != id);
        if all.len() == before {
            return Err(no_cut(&p, &name, id));
        }
        set_cuts(&mut *font.glyph_mut(&name)?, &all);
        Ok(())
    })?;
    Ok(json!({"cut": id}))
}

fn add_glyph(s: &mut Session, value: &Value) -> Result<Value> {
    let Asked { p, script, .. } = asked(s, "dimensions.addGlyph", value)?;
    let list = s.edit("Add Reference Glyph", |font| {
        keep(font, &script)?;
        let name = glyph(&p, font)?.name.clone();
        let mut list = names(font, &script);
        add_to_list(&p, &mut list, &name)?;
        set_glyph_list(font, &script, &list);
        Ok(list)
    })?;
    Ok(json!({"script": script, "glyphs": list}))
}

/// Takes `glyph` out of the list and, with `to`, puts it back at that place.
fn reorder(s: &mut Session, command: &'static str, label: &str, value: &Value, moving: bool) -> Result<Value> {
    let Asked { p, script, .. } = asked(s, command, value)?;
    let name = p.str("glyph")?;
    let to = if moving { Some(p.opt_int("index", 0, 1000)?.ok_or_else(|| p.bad("`index` is required"))?) } else { None };
    let list = s.edit(label, |font| {
        keep(font, &script)?;
        let mut list = names(font, &script);
        let at = list.iter().position(|n| n == name).ok_or_else(|| p.bad(format!("`{name}` is no reference glyph of {script}")))?;
        let taken = list.remove(at);
        match to {
            Some(to) => list.insert(usize::try_from(to).unwrap_or(0).min(list.len()), taken),
            // Added again it starts with its first cuts.
            None => {
                if let Ok(mut glyph) = font.glyph_mut(name) {
                    let data = &mut glyph.info.user_data.0;
                    let at = data.entries.iter().position(|(k, _)| k.as_str() == glyphcraft_engine_base::dimension_cuts::KEY);
                    if let Some(at) = at {
                        data.remove_at(at);
                    }
                }
            }
        }
        set_glyph_list(font, &script, &list);
        Ok(list)
    })?;
    Ok(json!({"script": script, "glyphs": list}))
}

fn remove_glyph(s: &mut Session, value: &Value) -> Result<Value> {
    reorder(s, "dimensions.removeGlyph", "Remove Reference Glyph", value, false)
}

fn move_glyph(s: &mut Session, value: &Value) -> Result<Value> {
    reorder(s, "dimensions.moveGlyph", "Move Reference Glyph", value, true)
}

/// Notes `value` as the target of `cut` in `master`: in the reference app's field when it has one.
fn note(p: &Params, font: &mut Font, master: &str, cut: &mut Cut, value: Option<f64>) -> Result<()> {
    match &cut.key {
        Some(key) => write_values(p, font, master, &[(key.as_str(), value)])?,
        None => {
            cut.targets.retain(|(m, _)| m != master);
            cut.targets.extend(value.map(|v| (master.to_string(), v)));
        }
    }
    Ok(())
}

fn set_target(s: &mut Session, value: &Value) -> Result<Value> {
    let Asked { p, script, master } = asked(s, "dimensions.setTarget", value)?;
    let id = cut_id(&p)?;
    let number = p.opt_f64("value")?;
    if number.is_some_and(|v| v.abs() > MAX_COORDINATE) {
        return Err(p.bad(format!("`value` must be within ±{MAX_COORDINATE}")));
    }
    s.edit("Set Target", |font| {
        keep(font, &script)?;
        let glyph = glyph(&p, font)?;
        let name = glyph.name.clone();
        let mut all = cuts(font, glyph);
        // A first cut whose stroke no master has still has its field.
        let slot = usize::try_from(id).ok().and_then(|i| i.checked_sub(1)).and_then(|i| first_slots(glyph).get(i)).and_then(|s| s.key);
        match all.iter_mut().find(|c| c.id == id) {
            Some(cut) => {
                note(&p, font, &master, cut, number)?;
                set_cuts(&mut *font.glyph_mut(&name)?, &all);
            }
            None => match slot {
                Some(key) => write_values(&p, font, &master, &[(key, number)])?,
                None => return Err(no_cut(&p, &name, id)),
            },
        }
        Ok(())
    })?;
    Ok(json!({"master": master, "cut": id, "value": number}))
}

/// Sets the targets of the chosen cuts to what they measure, or clears them.
fn targets(s: &mut Session, command: &'static str, label: &str, value: &Value, fill: bool) -> Result<Value> {
    let Asked { p, script, master } = asked(s, command, value)?;
    let only = if p.get("cut").is_some() { Some(cut_id(&p)?) } else { None };
    let count = s.edit(label, |font| {
        keep(font, &script)?;
        let list = match p.opt_str("glyph")? {
            Some(_) => vec![glyph(&p, font)?.name.clone()],
            None => names(font, &script),
        };
        let mut count = 0usize;
        for name in list {
            let Some(glyph) = font.glyph(&name).cloned() else { continue };
            let outline = outline_of(font, &glyph, &master);
            let mut all = cuts(font, &glyph);
            for cut in all.iter_mut().filter(|c| only.is_none_or(|id| c.id == id)) {
                let number = if fill {
                    let (Some(places), None) = measured(font, &glyph, &outline, cut, &master) else { continue };
                    Some(places[0].distance(places[1]).round())
                } else {
                    None
                };
                note(&p, font, &master, cut, number)?;
                count += 1;
            }
            if !all.is_empty() {
                set_cuts(&mut *font.glyph_mut(&name)?, &all);
            }
        }
        if count == 0 {
            return Err(p.bad("there is no such cut to measure on this master"));
        }
        Ok(count)
    })?;
    Ok(json!({"master": master, "cuts": count}))
}

fn fill_targets(s: &mut Session, value: &Value) -> Result<Value> {
    targets(s, "dimensions.fillTargets", "Fill Targets", value, true)
}

fn clear_targets(s: &mut Session, value: &Value) -> Result<Value> {
    targets(s, "dimensions.clearTargets", "Clear Targets", value, false)
}

fn get_cuts(s: &mut Session, value: &Value) -> Result<Value> {
    let Asked { script, master, .. } = asked(s, "dimensions.getCuts", value)?;
    let font = s.font()?;
    let xy = |p: Point| json!([(p.x * 1000.0).round() / 1000.0, (p.y * 1000.0).round() / 1000.0]);
    let mut glyphs = Vec::new();
    for name in names(font, &script).iter().take(MAX_GLYPHS) {
        let Some(glyph) = font.glyph(name) else { continue };
        let outline = outline_of(font, glyph, &master);
        let entry = |id: u32, key: Option<&str>, places: Option<Places>, why: Option<&str>, target: Option<f64>| {
            let mut e = json!({"id": id});
            if let Some(o) = e.as_object_mut() {
                if let Some(key) = key {
                    o.insert("key".into(), json!(key));
                }
                if let Some([a, b]) = places {
                    o.insert("from".into(), xy(a));
                    o.insert("to".into(), xy(b));
                }
                match (why, places) {
                    (Some(why), _) => {
                        o.insert("why".into(), json!(why));
                    }
                    (None, Some(places)) => {
                        o.insert("thickness".into(), json!(thickness(&places)));
                    }
                    (None, None) => {}
                }
                if let Some(t) = target {
                    o.insert("target".into(), json!(t));
                }
            }
            e
        };
        let list: Vec<Value> = match cuts_of(glyph) {
            Some(own) => own
                .iter()
                .map(|cut| {
                    let (places, why) = measured(font, glyph, &outline, cut, &master);
                    entry(cut.id, cut.key.as_deref(), places, why, self::target(font, &master, cut))
                })
                .collect(),
            // The first cuts, which the font keeps nothing of yet.
            None => first_slots(glyph)
                .iter()
                .zip(1u32..)
                .map(|(slot, id)| {
                    let places = first_places(font, glyph, &outline, *slot, &master);
                    let why = match places {
                        Some(_) => None,
                        None if outline.is_empty() => Some("notDrawn"),
                        None => Some("noStroke"),
                    };
                    entry(id, slot.key, places, why, slot.key.and_then(|k| field(font, &master, k)))
                })
                .collect(),
        };
        glyphs.push(json!({"glyph": glyph.name, "cuts": list}));
    }
    Ok(json!({"master": master, "script": script, "stored": glyph_list(font, &script).is_some(), "glyphs": glyphs}))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "dimensions.getCuts",
            "Get Dimension Cuts",
            [],
            None,
            "{master?: id (default: the first master), script?: string, glyph?: name (its script when `script` is not given; else latin)} the reference glyphs of a script in order, each with its cuts: the two ends in font units and the thickness, or why there is none (\"gone\", \"doesNotFit\", \"notDrawn\", \"noStroke\") with the last known ends, and the target → {master, script, stored: whether the font keeps a list of its own, glyphs: [{glyph, cuts: [{id, key?: the reference app's field, from?: [x, y], to?: [x, y], thickness?, why?, target?}]}]}",
            has_doc,
            get_cuts
        ),
        cmd!(
            "dimensions.addCut",
            "Add Dimension",
            [],
            None,
            "{glyph: name, from: [x, y], to: [x, y], stroke?: number (which stroke the line crosses, from `from`; default 0), master?: id, script?: string} cut through a stroke where a measure line crosses it; the glyph joins the reference glyphs → {script, glyph, cut: id, thickness}",
            has_doc,
            add_cut
        ),
        cmd!(
            "dimensions.moveCut",
            "Move Dimension",
            [],
            None,
            "{glyph: name, cut: id, from: [x, y], to: [x, y], stroke?: number, master?: id, script?: string} put a cut where a measure line crosses a stroke; its target stays → {cut, thickness}",
            has_doc,
            move_cut
        ),
        cmd!(
            "dimensions.deleteCut",
            "Delete Dimension",
            [],
            None,
            "{glyph: name, cut: id, script?: string} delete a cut; a number in the reference app's field stays → {cut}",
            has_doc,
            delete_cut
        ),
        cmd!(
            "dimensions.addGlyph",
            "Add Reference Glyph",
            [],
            None,
            "{glyph: name, script?: string} add a glyph to the reference glyphs of a script → {script, glyphs: [names]}",
            has_doc,
            add_glyph
        ),
        cmd!(
            "dimensions.removeGlyph",
            "Remove Reference Glyph",
            [],
            None,
            "{glyph: name, script?: string} take a glyph and its cuts out of the reference glyphs → {script, glyphs: [names]}",
            has_doc,
            remove_glyph
        ),
        cmd!(
            "dimensions.moveGlyph",
            "Move Reference Glyph",
            [],
            None,
            "{glyph: name, index: number (its new place, from 0), script?: string} change the order of the reference glyphs → {script, glyphs: [names]}",
            has_doc,
            move_glyph
        ),
        cmd!(
            "dimensions.setTarget",
            "Set Target",
            [],
            None,
            "{glyph: name, cut: id, value?: number (absent or null clears it), master?: id, script?: string} note the target thickness of a cut in a master → {master, cut, value}",
            has_doc,
            set_target
        ),
        cmd!(
            "dimensions.fillTargets",
            "Fill Targets from the Drawings",
            [],
            None,
            "{master?: id, script?: string, glyph?: name, cut?: id} set targets to what the cuts measure now: one cut, one glyph's, or all of the script → {master, cuts: how many}",
            has_doc,
            fill_targets
        ),
        cmd!(
            "dimensions.clearTargets",
            "Clear Targets",
            [],
            None,
            "{master?: id, script?: string, glyph?: name, cut?: id} clear the targets of one cut, one glyph's, or all of the script → {master, cuts: how many}",
            has_doc,
            clear_targets
        ),
    ]
}
