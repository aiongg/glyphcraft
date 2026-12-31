//! Glyphs built of components in places: Han characters, Korean syllables.
//!
//! Three questions, answered apart:
//! - What does a glyph consist of? A [`Source`] says so with a [`Recipe`]. Only sources know a script.
//! - Which drawing of each part? [`Builder`] takes the most specific form the font has for the place of the part, else a
//!   more general one, else the normal drawing.
//! - Where does it stand? As in a reviewed glyph of the same layout, else in the box the source proposes.
//!
//! The rules are in `docs/spec/09-reusing-shapes.md`, 2.7.

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{BezPath, Rect, Shape as _};
use glyphcraft_model::fc_keys::FORM_FOR;
use glyphcraft_model::plist::{Array, Dict, Number, Value};
use glyphcraft_model::shown_metrics::{param_number, script_param};
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, Master, Review, Shape, Transform, metric};

use crate::compose::path_to;

/// The share of a component's scale its strokes take, in percent, for a new component in a Han character or a Hangul
/// syllable.
pub const SCALE_STROKES: f64 = 30.0;
/// The face box in percent of the square, where the font states none.
const FACE: f64 = 92.0;
/// A drawing narrower or lower than this part of the em, such as a single stroke, keeps nearly its thickness.
const THIN: f64 = 0.13;
/// How deep parts may consist of parts.
const MAX_DEPTH: usize = 8;
/// The most parts of one glyph.
const MAX_PARTS: usize = 64;
/// The most places a glyph can state it is a form for.
const MAX_PLACES: usize = 1_000;
/// The smallest side of a box taken from a reviewed glyph, as a part of the em.
const LEAST: f64 = 0.01;

/// Whether a component added to a glyph of this script starts with [`SCALE_STROKES`].
pub fn thins_little(script: Option<&str>) -> bool {
    matches!(script, Some("han" | "hang" | "hangul"))
}

/// What a glyph consists of.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    /// What glyphs with their parts in the same places have in common. A reviewed one of them gives the others its places;
    /// `None` where none does.
    pub layout: Option<String>,
    /// The script whose parameters give the face box of the font.
    pub script: &'static str,
    /// The face box the boxes of the parts are measured in.
    pub face: Rect,
    pub parts: Vec<Part>,
}

/// One part of a glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// What it is, whatever drawing stands for it.
    pub letter: String,
    /// Letters of the same kin behave alike in a layout.
    pub kin: &'static str,
    /// Its place, from the general to the specific: `initial`, `initial/right`, `initial/right/final`.
    pub places: Vec<String>,
    /// Places that the parts of a [`Made::Shared`] glyph are in too, when it stands here.
    pub passed: Vec<String>,
    /// The proposed box.
    pub frame: Rect,
    /// The glyph that stands there where nothing is drawn: its name, and its code point when it is the normal drawing.
    pub blank: (String, Option<u32>),
    pub made: Made,
}

/// How a part without a drawing comes about.
#[derive(Clone, Debug, PartialEq)]
pub enum Made {
    /// It is drawn.
    Drawn,
    /// It is built as a glyph of its own, which every glyph with this part shares.
    Shared(Box<Recipe>),
    /// Its parts stand in the glyph themselves, in the boxes given here. Only a form for its place stands for all of
    /// it; its normal drawing is not used.
    Apart(Vec<Part>),
}

/// What the glyph of a part is for.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub letter: String,
    /// The places it is drawn for; none for the normal drawing.
    pub places: Vec<String>,
    /// For a glyph built of a form: that form. It serves no place the form doesn't serve.
    pub from: Option<String>,
    /// By master id, the box a form was begun with, in its own coordinates. A component is placed by this box, so what is
    /// drawn beyond it shows. A master without an entry (one added later, a form of another app) goes by the ink.
    pub boxes: Vec<(String, Rect)>,
}

/// A place a letter can have a form for, with what a source says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub place: String,
    pub name: String,
    /// The ending of a form's glyph name.
    pub ending: String,
    /// The many places of one kind, which a menu keeps together: the name of their submenu, else empty.
    pub group: &'static str,
    /// How many glyphs of the script have the letter there.
    pub count: usize,
}

/// Says what glyphs of one kind consist of.
pub trait Source {
    /// What `glyph` consists of; `None` when that is not known or it is drawn.
    fn recipe(&self, glyph: &Glyph) -> Option<Recipe>;

    /// What a glyph is for that doesn't store it: by its code points, or as another app names forms.
    fn stands_for(&self, font: &Font, glyph: &Glyph) -> Vec<Form>;

    /// The places `letter` can have a form for, from the general to the specific.
    fn places_of(&self, _letter: &str) -> Vec<Offered> {
        Vec::new()
    }
}

/// The sources that come with the app.
pub fn sources(data: &glyphcraft_glyphdata::GlyphData) -> Vec<Box<dyn Source + '_>> {
    vec![Box::new(crate::han::Han::new()), Box::new(crate::hangul::Hangul::new(data))]
}

/// What the glyph stores about being a form.
pub fn stored_form(glyph: &Glyph) -> Option<Form> {
    let stored = glyph.info.user_data.get(FORM_FOR)?.as_dict()?;
    let letter = stored.get("letter")?.as_str()?.to_string();
    let places = stored.get("places").and_then(Value::as_array).into_iter().flat_map(|places| places.items.iter());
    let places = places.take(MAX_PLACES).filter_map(Value::as_str).map(str::to_string).collect();
    let entries = stored.get("boxes").and_then(Value::as_dict).into_iter().flat_map(|boxes| boxes.entries.iter());
    let boxes = entries.take(MAX_PLACES).filter_map(|(master, sides)| Some((master.as_str().to_string(), stored_box(sides)?))).collect();
    Some(Form { letter, places, from: stored.get("from").and_then(Value::as_str).map(str::to_string), boxes })
}

fn stored_box(sides: &Value) -> Option<Rect> {
    let side = |i: usize| match sides.as_array()?.items.get(i)? {
        Value::Number(n) => Some(n.value().as_f64()).filter(|v| v.is_finite()),
        _ => None,
    };
    let found = Rect::new(side(0)?, side(1)?, side(2)?, side(3)?);
    (found.width() > 0.0 && found.height() > 0.0).then_some(found)
}

/// The box `glyph` was begun with in a master, if it is a form that remembers one.
pub fn begun_box(font: &Font, glyph: &str, master: &str) -> Option<Rect> {
    stored_form(font.glyph(glyph)?)?.boxes.into_iter().find(|(id, _)| id == master).map(|(_, found)| found)
}

/// Stores on a glyph what it is a form for.
pub fn store_form(glyph: &mut Glyph, form: &Form) {
    let text = |words: &str| Value::String(words.into());
    let mut stored = Dict::new();
    stored.insert("letter", text(&form.letter));
    stored.insert("places", Value::Array(Array { items: form.places.iter().map(|place| text(place)).collect(), ..Array::default() }));
    if let Some(from) = &form.from {
        stored.insert("from", text(from));
    }
    if !form.boxes.is_empty() {
        let number =
            |v: f64| Value::Number(if v.fract() == 0.0 { Number::int(v as i64) } else { Number::float(v).unwrap_or_else(|| Number::int(0)) });
        let mut boxes = Dict::new();
        for (master, b) in &form.boxes {
            let items = [b.x0, b.y0, b.x1, b.y1].into_iter().map(number).collect();
            boxes.insert(master.as_str(), Value::Array(Array { items, ..Array::default() }));
        }
        stored.insert("boxes", Value::Dict(boxes));
    }
    glyph.info.user_data.0.insert(FORM_FOR, Value::Dict(stored));
}

/// One component of a glyph: which glyph, and where it is proposed to stand.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub glyph: String,
    /// The code point of the glyph, when the font lacks it.
    pub code_point: Option<u32>,
    pub letter: String,
    /// The places of the part it is for.
    pub places: Vec<String>,
    kin: &'static str,
    frame: Rect,
    /// What to build the glyph of, when nothing is drawn in it.
    pub build: Option<Recipe>,
    /// What to store on it when it is built: it is a form because a part of it has one.
    pub form: Option<Form>,
}

/// The components of one glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub layout: Option<String>,
    script: &'static str,
    face: Rect,
    pub pieces: Vec<Piece>,
}

/// A reviewed glyph, which shows where the parts of its layout stand.
struct Model<'a> {
    glyph: &'a Glyph,
    plan: Plan,
}

/// Plans and places the components of glyphs of one font.
pub struct Builder<'a> {
    font: &'a Font,
    sources: Vec<Box<dyn Source + 'a>>,
    /// By letter and place.
    forms: HashMap<(String, String), Vec<&'a str>>,
    normal: HashMap<String, Vec<&'a str>>,
    letters: HashMap<&'a str, Vec<String>>,
    models: HashMap<String, Vec<Model<'a>>>,
}

fn drawn(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|l| l.is_master_layer() && !l.shapes.is_empty())
}

fn components(layer: &Layer) -> impl Iterator<Item = &Component> {
    layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c) } else { None })
}

impl<'a> Builder<'a> {
    pub fn new(font: &'a Font, sources: Vec<Box<dyn Source + 'a>>) -> Self {
        let mut out = Builder { font, sources, forms: HashMap::new(), normal: HashMap::new(), letters: HashMap::new(), models: HashMap::new() };
        let stored: HashMap<&str, Form> = font.glyphs.as_arcs().iter().filter_map(|g| Some((g.name.as_str(), stored_form(g)?))).collect();
        for glyph in font.glyphs.as_arcs() {
            let name = glyph.name.as_str();
            let known = match stored.get(name) {
                Some(form) => {
                    let mut form = form.clone();
                    if let Some(from) = &form.from {
                        let served = stored.get(from.as_str()).map(|from| from.places.as_slice()).unwrap_or_default();
                        form.places.retain(|place| served.contains(place));
                        // Without a place it would count as the normal drawing.
                        if form.places.is_empty() {
                            out.letters.entry(name).or_default().push(form.letter);
                            continue;
                        }
                    }
                    vec![form]
                }
                None => out.sources.iter().flat_map(|source| source.stands_for(font, glyph)).collect(),
            };
            for form in known {
                if form.places.is_empty() {
                    out.normal.entry(form.letter.clone()).or_default().push(name);
                }
                for place in form.places {
                    out.forms.entry((form.letter.clone(), place)).or_default().push(name);
                }
                out.letters.entry(name).or_default().push(form.letter);
            }
        }
        for glyph in font.glyphs.as_arcs().iter().filter(|g| g.info.review() == Some(Review::Reviewed)) {
            if let Some(plan) = out.plan(glyph)
                && let Some(layout) = plan.layout.clone()
            {
                out.models.entry(layout).or_default().push(Model { glyph, plan });
            }
        }
        out
    }

    /// Whether it is known what the glyph consists of.
    pub fn knows(&self, glyph: &Glyph) -> bool {
        self.recipe(glyph).is_some()
    }

    fn recipe(&self, glyph: &Glyph) -> Option<Recipe> {
        self.sources.iter().find_map(|source| source.recipe(glyph))
    }

    /// What `name` is a drawing of.
    pub fn letter_of(&self, name: &str) -> Option<&str> {
        self.letters.get(name)?.first().map(String::as_str)
    }

    /// The places a letter can have a form for.
    pub fn places_of(&self, letter: &str) -> Vec<Offered> {
        self.sources.iter().map(|source| source.places_of(letter)).find(|places| !places.is_empty()).unwrap_or_default()
    }

    /// The drawn form of a letter for a place.
    pub fn form_at(&self, letter: &str, place: &str) -> Option<&'a str> {
        self.first_drawn(self.forms.get(&(letter.to_string(), place.to_string())))
    }

    /// The normal drawing of a letter.
    pub fn normal_of(&self, letter: &str) -> Option<&'a str> {
        self.normal.get(letter).and_then(|names| names.first()).copied()
    }

    /// The components of `glyph`; `None` where they are not known.
    pub fn plan(&self, glyph: &Glyph) -> Option<Plan> {
        self.planned(&self.recipe(glyph)?)
    }

    /// The components of a glyph with this recipe.
    pub fn planned(&self, recipe: &Recipe) -> Option<Plan> {
        let mut pieces = Vec::new();
        for part in &recipe.parts {
            self.choose(part, 0, &mut pieces)?;
        }
        Some(Plan { layout: recipe.layout.clone(), script: recipe.script, face: recipe.face, pieces })
    }

    fn first_drawn(&self, names: Option<&Vec<&'a str>>) -> Option<&'a str> {
        names?.iter().copied().find(|name| self.font.glyph(name).is_some_and(|g| drawn(g)))
    }

    /// Adds the drawing that stands for `part`, or those of its parts. `None` when there are too many.
    fn choose(&self, part: &Part, depth: usize, out: &mut Vec<Piece>) -> Option<()> {
        if depth > MAX_DEPTH || out.len() >= MAX_PARTS {
            return None;
        }
        let form = part.places.iter().rev().find_map(|place| self.first_drawn(self.forms.get(&(part.letter.clone(), place.clone()))));
        let normal = self.normal.get(&part.letter);
        let found = form.or_else(|| if matches!(part.made, Made::Apart(_)) { None } else { self.first_drawn(normal) });
        let piece = |glyph: String, code_point: Option<u32>, build: Option<Recipe>| Piece {
            glyph,
            code_point,
            letter: part.letter.clone(),
            places: part.places.clone(),
            kin: part.kin,
            frame: part.frame,
            build,
            form: None,
        };
        if form.is_none()
            && let Some((name, recipe, of)) = self.derived(part)
        {
            let there = self.font.glyph(&name).is_some_and(|g| drawn(g));
            out.push(Piece { form: Some(of), ..piece(name, None, (!there).then_some(recipe)) });
            return Some(());
        }
        match (found, &part.made) {
            (Some(name), _) => out.push(piece(name.to_string(), None, None)),
            (None, Made::Apart(parts)) => {
                for part in parts {
                    self.choose(part, depth.saturating_add(1), out)?;
                }
            }
            (None, made) => {
                let (name, code_point) = &part.blank;
                let there = normal.filter(|_| code_point.is_some()).and_then(|names| names.first());
                let build = if let Made::Shared(recipe) = made { Some(Recipe::clone(recipe)) } else { None };
                out.push(piece(there.map_or_else(|| name.clone(), |name| (*name).to_string()), *code_point, build));
            }
        }
        Some(())
    }

    /// The glyph to build where a part of a shared glyph has a form for a place the glyph itself stands in: its name, what
    /// it is built of, and what it is a form for.
    fn derived(&self, part: &Part) -> Option<(String, Recipe, Form)> {
        let Made::Shared(recipe) = &part.made else { return None };
        let (place, from) =
            part.passed.iter().rev().find_map(|place| recipe.parts.iter().find_map(|inner| Some((place, self.form_at(&inner.letter, place)?))))?;
        let mut recipe = Recipe::clone(recipe);
        for inner in &mut recipe.parts {
            inner.places.extend(part.passed.iter().cloned());
        }
        let base = self.normal_of(&part.letter).unwrap_or(&part.blank.0);
        let ending = from.split_once('.').map_or("form", |(_, ending)| ending);
        let of = Form { letter: part.letter.clone(), places: vec![place.clone()], from: Some(from.to_string()), boxes: Vec::new() };
        // A drawn glyph of that name that is not this form keeps it.
        let free = std::iter::once(String::new()).chain((2..100).map(|n| format!("_{n}")));
        let ours = |name: &String| self.font.glyph(name).is_none_or(|g| !drawn(g) || stored_form(g).is_some_and(|f| f.from.as_deref() == Some(from)));
        let name = free.map(|n| format!("{base}.{ending}{n}")).find(ours)?;
        Some((name, recipe, of))
    }

    /// The glyphs among the components of `plan` that have to be built first, each before those that hold it.
    pub fn first(&self, plan: &Plan) -> Vec<(Piece, Plan)> {
        let mut out = Vec::new();
        self.collect(plan, 0, &mut HashSet::new(), &mut out);
        out
    }

    fn collect(&self, plan: &Plan, depth: usize, seen: &mut HashSet<String>, out: &mut Vec<(Piece, Plan)>) {
        if depth > MAX_DEPTH {
            return;
        }
        for piece in &plan.pieces {
            let Some(inner) = piece.build.as_ref().filter(|_| !seen.contains(&piece.glyph)).and_then(|recipe| self.planned(recipe)) else { continue };
            seen.insert(piece.glyph.clone());
            self.collect(&inner, depth.saturating_add(1), seen, out);
            out.push((piece.clone(), inner));
        }
    }

    /// The first component of `plan` that holds `name` itself, so that the glyph can't be built of it.
    pub fn cycle(&self, name: &str, plan: &Plan) -> Option<String> {
        plan.pieces.iter().find(|p| p.glyph == name || path_to(self.font, &p.glyph, name).is_some()).map(|p| p.glyph.clone())
    }

    /// The reviewed glyph of the same layout whose letters are the most like those of `plan`.
    fn model(&self, plan: &Plan) -> Option<&Model<'a>> {
        let models = self.models.get(plan.layout.as_ref()?)?;
        let like = |model: &Model<'_>| -> usize {
            let pairs = model.plan.pieces.iter().zip(&plan.pieces);
            pairs.map(|(a, b)| if a.letter == b.letter { 3 } else { 2 * usize::from(!a.kin.is_empty() && a.kin == b.kin) }).sum()
        };
        let mut best: Option<(usize, &Model<'a>)> = None;
        for model in models.iter().filter(|model| model.plan.pieces.len() == plan.pieces.len()) {
            let of = like(model);
            // The first of those that are alike.
            if best.is_none_or(|(most, _)| of > most) {
                best = Some((of, model));
            }
        }
        best.map(|(_, model)| model)
    }

    /// For each piece of `plan` the component of `layer`, by its place among the shapes, that shows a drawing of the
    /// piece's letter and stands nearest to the box proposed for the piece. So two pieces of one letter each find their own,
    /// in whatever order the shapes are.
    pub fn pair(&self, font: &Font, inks: &mut Inks, plan: &Plan, layer: &Layer) -> Vec<Option<usize>> {
        let mut out = vec![None; plan.pieces.len()];
        let Some(master) = font.masters.iter().find(|m| m.id == layer.master).or_else(|| font.masters.first()) else { return out };
        let face = face_box(font, master, layer.width, plan.script);
        let proposed: Vec<_> = plan.pieces.iter().map(|piece| brought(piece.frame, plan.face, face).center()).collect();
        let mut near: Vec<(f64, usize, usize)> = Vec::new();
        for (at, shape) in layer.shapes.iter().enumerate() {
            let Shape::Component(component) = shape else { continue };
            let letters = self.letters.get(component.glyph.as_str());
            let fits = |piece: &Piece| component.glyph == piece.glyph || letters.is_some_and(|letters| letters.contains(&piece.letter));
            let mut center = None;
            for (i, (_, goal)) in plan.pieces.iter().zip(&proposed).enumerate().filter(|(_, (piece, _))| fits(piece)) {
                let center = *center.get_or_insert_with(|| {
                    let ink = inks.of(font, &component.glyph, &master.id).unwrap_or(face);
                    component.affine().transform_rect_bbox(ink).center()
                });
                near.push(((center - *goal).hypot2(), i, at));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut taken = HashSet::new();
        for (_, i, at) in near {
            if let Some(slot) = out.get_mut(i)
                && slot.is_none()
                && taken.insert(at)
            {
                *slot = Some(at);
            }
        }
        out
    }

    /// The components of a layer of `model`, in the order of its pieces.
    fn stood<'l>(&self, font: &Font, inks: &mut Inks, model: &Model<'_>, layer: &'l Layer) -> Option<Vec<&'l Component>> {
        if components(layer).count() != model.plan.pieces.len() {
            return None;
        }
        let at = self.pair(font, inks, &model.plan, layer);
        at.into_iter().map(|at| if let Shape::Component(c) = layer.shapes.get(at?)? { Some(c) } else { None }).collect()
    }

    /// Where the pieces of `plan` stand in a master, in a glyph of this width. A piece stands as the one in its place in the
    /// model does. Where the two letters are proposed in different boxes, that difference stays.
    fn placed(&self, font: &Font, inks: &mut Inks, plan: &Plan, model: Option<&Model<'a>>, master: &Master, width: f64) -> Vec<Transform> {
        let em = f64::from(font.units_per_em);
        let face = face_box(font, master, width, plan.script);
        // A component without a drawing is placed as one drawn to fill the face box.
        let drawings: Vec<Rect> = plan.pieces.iter().map(|piece| inks.of(font, &piece.glyph, &master.id).unwrap_or(face)).collect();
        let proposed = plan.pieces.iter().zip(&drawings).map(|(piece, ink)| fit(*ink, brought(piece.frame, plan.face, face), em));
        let mut placed: Vec<Transform> = proposed.collect();
        let Some((model, layer)) = model.and_then(|model| Some((model, model.glyph.layers.iter().find(|l| l.id == master.id)?))) else {
            return placed;
        };
        let Some(stood) = self.stood(font, inks, model, layer) else { return placed };
        let its_face = face_box(font, master, layer.width, model.plan.script);
        for (((place, ink), piece), component) in placed.iter_mut().zip(&drawings).zip(&model.plan.pieces).zip(stood) {
            let Some(its_ink) = inks.of(font, &component.glyph, &master.id) else { continue };
            let here = place.affine().transform_rect_bbox(*ink);
            let stands = component.affine().transform_rect_bbox(its_ink);
            let was = fit(its_ink, brought(piece.frame, model.plan.face, its_face), em).affine().transform_rect_bbox(its_ink);
            let moved = Rect {
                x0: here.x0 + stands.x0 - was.x0,
                y0: here.y0 + stands.y0 - was.y0,
                x1: here.x1 + stands.x1 - was.x1,
                y1: here.y1 + stands.y1 - was.y1,
            };
            if moved.is_finite() && moved.width() >= LEAST * em && moved.height() >= LEAST * em {
                *place = into(*ink, moved);
            }
        }
        placed
    }

    /// Puts the pieces of `plan` in place of every shape of every master layer of `glyph`, a glyph of `font`, which holds
    /// them all. A layer that had nothing is as wide as the em.
    pub fn compose(&self, font: &Font, inks: &mut Inks, glyph: &mut Glyph, plan: &Plan) {
        let em = f64::from(font.units_per_em);
        let blank = !drawn(glyph);
        let model = self.model(plan);
        for master in font.masters.iter() {
            let at = glyph.layers.iter().position(|l| l.id == master.id);
            let kept = at.and_then(|i| glyph.layers.get(i)).map(|l| l.width);
            let width = kept.filter(|w| !blank && w.is_finite() && *w > 0.0).unwrap_or(em);
            let placed = self.placed(font, inks, plan, model, master, width);
            let shapes = plan
                .pieces
                .iter()
                .zip(placed)
                .map(|(piece, transform)| {
                    let mut component = Component::new(piece.glyph.as_str(), 0.0, 0.0);
                    component.transform = transform;
                    // Nothing moves it behind the designer's back.
                    component.info.alignment = Alignment::Disabled;
                    component.state_scale_strokes(SCALE_STROKES);
                    Shape::Component(component)
                })
                .collect();
            match at.and_then(|i| glyph.layers.get_mut(i)) {
                Some(layer) => {
                    layer.shapes = shapes;
                    layer.width = width;
                }
                None => {
                    let mut layer = Layer::new(master.id.as_str(), width);
                    layer.shapes = shapes;
                    glyph.layers.push(layer);
                }
            }
        }
    }
}

/// The face box of the font in a master, in font units, for a glyph of this width.
fn face_box(font: &Font, master: &Master, width: f64, script: &str) -> Rect {
    let em = f64::from(font.units_per_em);
    let text = |name: &str| script_param(font, master, name, Some(script), true);
    let number = |name: &str| text(name).as_deref().and_then(param_number);
    let ascender = font.metric_pos(master, metric::ASCENDER, 0.88 * em);
    let descender = font.metric_pos(master, metric::DESCENDER, -0.12 * em);
    let wide = number("CJK Square Width").filter(|n| *n >= 1.0).unwrap_or(width);
    let high = number("CJK Square Height").filter(|n| *n >= 1.0).unwrap_or(ascender - descender);
    let center = (width / 2.0, (ascender + descender) / 2.0);
    let inset = number("CJK Guide").filter(|n| (0.0..50.0).contains(n));
    let guide = text("Square Guide").and_then(|sides| sides.split(',').next().and_then(param_number)).filter(|side| *side > 0.0);
    let (wide, high) = match (inset, guide) {
        (Some(inset), _) => (wide * (100.0 - 2.0 * inset) / 100.0, high * (100.0 - 2.0 * inset) / 100.0),
        (None, Some(side)) => (side / 100.0 * em, side / 100.0 * em),
        (None, None) => (wide * FACE / 100.0, high * FACE / 100.0),
    };
    Rect::new(center.0 - wide / 2.0, center.1 - high / 2.0, center.0 + wide / 2.0, center.1 + high / 2.0)
}

/// The box of `frame`, measured in the face box `from`, in the face box `to`.
fn brought(frame: Rect, from: Rect, to: Rect) -> Rect {
    let x = |v: f64| to.x0 + (v - from.x0) / from.width().max(1.0) * to.width();
    let y = |v: f64| to.y0 + (v - from.y0) / from.height().max(1.0) * to.height();
    Rect::new(x(frame.x0), y(frame.y0), x(frame.x1), y(frame.y1))
}

/// The scale and the move that bring the drawing `ink` into `target`; a thin drawing keeps nearly its thickness and stands in
/// the middle of it.
fn fit(ink: Rect, target: Rect, em: f64) -> Transform {
    let scale = |have: f64, want: f64| if have < THIN * em { share(have, want).clamp(0.8, 1.0) } else { share(have, want) };
    scaled(ink, target, (scale(ink.width(), target.width()), scale(ink.height(), target.height())))
}

/// The scale and the move that make `target` the box of the drawing `ink`.
fn into(ink: Rect, target: Rect) -> Transform {
    scaled(ink, target, (share(ink.width(), target.width()), share(ink.height(), target.height())))
}

fn share(have: f64, want: f64) -> f64 {
    (want / have.max(1.0)).clamp(0.05, 20.0)
}

/// `ink` in this scale, in the middle of `target`.
fn scaled(ink: Rect, target: Rect, (x, y): (f64, f64)) -> Transform {
    let (from, to) = (ink.center(), target.center());
    let dx = (to.x - x * from.x).round();
    let dy = (to.y - y * from.y).round();
    let round = |v: f64| (v * 10_000.0).round() / 10_000.0;
    Transform::Decomposed { pos: (dx, dy), scale: (round(x), round(y)), angle: 0.0, slant: (0.0, 0.0) }
}

/// The boxes of the drawings of the components, read once each.
#[derive(Default)]
pub struct Inks(HashMap<(String, String), Option<Rect>>);

impl Inks {
    fn of(&mut self, font: &Font, glyph: &str, master: &str) -> Option<Rect> {
        *self.0.entry((glyph.to_string(), master.to_string())).or_insert_with(|| {
            let outline: BezPath = font.outline(glyph, master).ok()?;
            let ink = (!outline.elements().is_empty()).then(|| outline.bounding_box())?;
            let ink = [ink.x0, ink.y0, ink.x1, ink.y1].iter().all(|v| v.is_finite()).then_some(ink)?;
            Some(begun_box(font, glyph, master).unwrap_or(ink))
        })
    }
}
