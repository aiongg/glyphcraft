//! What the rows of Layers stand for: one tree of the letter's shape sets, masters and drawings with what is in them.

use std::collections::HashMap;

use glyphcraft_kit::controls::Face;
use glyphcraft_kit::engine::cmd::layers_rows::{ColorEntry, LayerRow};
use glyphcraft_kit::engine::model::attach::{hint_origin, is_attachment, is_brush, is_cap, is_segment};
use glyphcraft_kit::engine::model::backgrounds::{BACKGROUND_NAME, KEPT, SHAPE_NAME};
use glyphcraft_kit::engine::model::corner::is_corner;
use glyphcraft_kit::engine::model::fc_keys::CONTOUR_NAME;
use glyphcraft_kit::engine::model::{Adjustment, AdjustmentKind, Family, Hint, Image, Layer, LayerSide, Path, Shape};
use glyphcraft_kit::{Label, fill, own};
use glyphcraft_widgets::adjustments;
use glyphcraft_widgets::fields::trimmed;

use glyphcraft_tools::ShapeId;

use super::Here;

/// The most shapes of one drawing that get a row: a traced letter can have thousands.
const MOST: usize = 500;

/// One side of a drawing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Place {
    /// The id of the layer.
    pub layer: String,
    pub background: bool,
    /// The mask of the picture there. No row lies in it.
    pub mask: bool,
}

impl Place {
    pub fn front(layer: &str) -> Place {
        Place { layer: layer.to_owned(), background: false, mask: false }
    }

    pub fn side(&self) -> LayerSide {
        let of = if self.background { LayerSide::Background } else { LayerSide::Foreground };
        if self.mask { of.of_mask() } else { of }
    }
}

/// Names a row for as long as the letter has what it stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    /// A shape of its own for some weights, by its range; the normal one has none.
    Set(String),
    /// A master, or a drawing: by its layer's id, which is the master's id for a master.
    Layer(String),
    Background(String),
    /// The versions of a master.
    Versions(String),
    Anchors(Place),
    Anchor(Place, String),
    /// A shape by its place in the drawing.
    Shape(Place, usize),
    /// A corner component, cap component, segment component or brush by its place among the hints.
    Attached(Place, usize),
    /// The picture placed in a drawing.
    Picture(Place),
    /// An adjustment of that picture, by its number on the page.
    Adjustment(Place, u32),
    /// An axis of a glyph that is used as a component.
    Axis(String),
}

/// What a drawing below a master is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sort {
    /// The drawing of a master in an alternate shape.
    Alternate,
    Between,
    Color,
    Axis,
    /// A background beyond the one a drawing holds itself.
    Background,
    Version,
}

#[derive(Clone)]
pub(super) enum What<'a> {
    Set(Vec<&'a Layer>),
    /// `None` where the letter has no drawing for the master.
    Master(&'a str, Option<&'a Layer>),
    Drawing(&'a Layer, Sort),
    Background(&'a Layer),
    Versions,
    Anchors,
    Anchor,
    Shape(&'a Shape),
    Attached(&'a Hint),
    Picture(&'a Image),
    /// With its place among the adjustments of the page, the first one applied first.
    Adjustment(Adjustment, usize),
    Axis,
}

pub(super) struct Line<'a> {
    pub key: Key,
    pub what: What<'a>,
    pub depth: u8,
    /// `None` for a row that has nothing inside.
    pub open: Option<bool>,
    /// Never in the exported font, like all that is in it.
    pub apart: bool,
    pub text: Label<'static>,
    pub face: Face,
    /// What stands small at the right: a number or a range.
    pub note: Label<'static>,
}

impl Line<'_> {
    /// The drawing the row stands for or lies in.
    pub fn place(&self) -> Option<Place> {
        match (&self.key, &self.what) {
            (Key::Layer(_), What::Master(_, None)) => None,
            (Key::Layer(layer), _) => Some(Place::front(layer)),
            (Key::Background(layer), _) => Some(Place { background: true, ..Place::front(layer) }),
            (Key::Anchors(place) | Key::Anchor(place, _) | Key::Shape(place, _) | Key::Attached(place, _), _) => Some(place.clone()),
            (Key::Picture(place) | Key::Adjustment(place, _), _) => Some(place.clone()),
            (Key::Set(_) | Key::Versions(_) | Key::Axis(_), _) => None,
        }
    }
}

/// What the panel lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Filter {
    pub shapes: bool,
    pub anchors: bool,
    pub apart: bool,
    pub this_master: bool,
    pub no_empty: bool,
}

impl Default for Filter {
    fn default() -> Filter {
        Filter { shapes: true, anchors: true, apart: true, this_master: false, no_empty: false }
    }
}

fn no_words() -> Label<'static> {
    own("")
}

/// The rows from the top.
pub(super) fn lines<'a>(here: &Here<'a>, touched: &HashMap<Key, bool>, filter: Filter) -> Vec<Line<'a>> {
    let mut tree = Tree { here, touched, filter, lines: Vec::new() };
    if let Some(others) = &here.alone {
        tree.isolated(others);
        return tree.lines;
    }
    tree.build();
    tree.axes();
    tree.for_all_masters();
    tree.lines
}

struct Tree<'t, 'a> {
    here: &'t Here<'a>,
    touched: &'t HashMap<Key, bool>,
    filter: Filter,
    lines: Vec<Line<'a>>,
}

impl<'a> Tree<'_, 'a> {
    fn build(&mut self) {
        let mut sets: Vec<(String, Vec<&'a Layer>)> = Vec::new();
        for layer in self.here.glyph.layers.iter().filter(|layer| !layer.is_master_layer()) {
            let range = range_of(self.here, layer);
            if range.is_empty() {
                continue;
            }
            match sets.iter_mut().find(|(own, _)| *own == range) {
                Some((_, layers)) => layers.push(layer),
                None => sets.push((range, vec![layer])),
            }
        }
        if sets.is_empty() {
            return self.normal(0);
        }
        let normal: Vec<&Layer> = self.here.glyph.layers.iter().filter(|layer| range_of(self.here, layer).is_empty()).collect();
        // The normal shape holds all that has no range, the versions too.
        let within = normal.iter().any(|layer| layer.id == self.here.open && !layer.is_for_all_masters());
        let name = shape_name(normal.iter().filter(|layer| layer.is_master_layer())).unwrap_or_else(|| "A".to_owned());
        if self.head(Key::Set(String::new()), What::Set(normal), 0, within, own(name), no_words()) {
            self.normal(1);
        }
        for (at, (range, layers)) in sets.into_iter().enumerate() {
            let within = layers.iter().any(|layer| layer.id == self.here.open);
            let name = shape_name(layers.iter()).unwrap_or_else(|| letter(at.saturating_add(1)));
            let note = layers.first().map_or_else(no_words, |layer| range_shown(self.here, layer));
            if self.head(Key::Set(range), What::Set(layers.clone()), 0, within, own(name), note) {
                self.alternate(&layers);
            }
        }
    }

    /// Only what is inside the path that is open alone: the path, what sits on it, and what was drawn since.
    fn isolated(&mut self, others: &std::collections::HashSet<ShapeId>) {
        let here = self.here;
        let Some(layer) = here.layer(here.open) else { return };
        self.side(layer, here.background, 0, here.background || layer.is_background_layer(), true);
        let mut kept = false;
        self.lines.retain(|line| {
            match &line.what {
                What::Shape(shape) => kept = !others.contains(&shape.id()),
                What::Attached(_) => {}
                _ => kept = false,
            }
            kept
        });
    }

    /// The axes of a glyph that is used as a component, each with its range.
    fn axes(&mut self) {
        for part in &self.here.glyph.info.parts {
            let (key, note) = (Key::Axis(part.name.clone()), own(format!("{} – {}", part.bottom_value, part.top_value)));
            let text = own(part.name.clone());
            self.lines.push(Line { key, what: What::Axis, depth: 0, open: None, apart: false, text, face: Face::Plain, note });
        }
    }

    /// The backgrounds of all masters, the topmost first.
    fn for_all_masters(&mut self) {
        let here = self.here;
        for layer in here.drawings(Sort::Background).filter(|layer| layer.is_for_all_masters()) {
            if (self.filter.apart || layer.id == self.here.open) && !self.hides(layer) {
                self.drawing(layer, Sort::Background, here.name_of(layer), 0, true);
            }
        }
    }

    /// Puts the row of an alternate shape in and tells whether it is open.
    fn head(&mut self, key: Key, what: What<'a>, depth: u8, within: bool, text: Label<'static>, note: Label<'static>) -> bool {
        let open = self.is_open(&key, within);
        self.lines.push(Line { key, what, depth, open: Some(open), apart: false, text, face: Face::Plain, note });
        open
    }

    fn is_open(&self, key: &Key, at_first: bool) -> bool {
        self.touched.get(key).copied().unwrap_or(at_first)
    }

    fn shows_master(&self, id: &str) -> bool {
        !self.filter.this_master || id == self.here.master
    }

    /// Whether *Hide Empty Layers* leaves the drawing out. The one that is worked on stays.
    fn hides(&self, layer: &Layer) -> bool {
        self.filter.no_empty && layer.id != self.here.open && layer.shapes.is_empty() && layer.info.image.is_none()
    }

    /// The masters in the order of the font, with the drawings between them in their places.
    fn normal(&mut self, depth: u8) {
        let font = self.here.font;
        let between: Vec<&'a Layer> = self.here.drawings(Sort::Between).filter(|layer| range_of(self.here, layer).is_empty()).collect();
        for master in font.masters.iter() {
            if !self.shows_master(&master.id) {
                continue;
            }
            self.between(&between, &master.id, false, depth);
            let layer = self.here.layer(&master.id);
            if master.id == self.here.master || layer.is_none_or(|layer| !self.hides(layer)) {
                self.master(&master.id, &master.name, layer, depth);
            }
            self.between(&between, &master.id, true, depth);
        }
    }

    fn alternate(&mut self, layers: &[&'a Layer]) {
        let font = self.here.font;
        let placed = |layer: &&&'a Layer| !layer.info.attrs.coordinates.is_empty();
        let between: Vec<&'a Layer> = layers.iter().filter(placed).copied().collect();
        for master in font.masters.iter() {
            if !self.shows_master(&master.id) {
                continue;
            }
            self.between(&between, &master.id, false, 1);
            for layer in layers.iter().filter(|layer| layer.master == master.id && !placed(layer)) {
                if !self.hides(layer) {
                    self.drawing(layer, Sort::Alternate, own(master.name.clone()), 1, false);
                }
            }
            self.between(&between, &master.id, true, 1);
        }
    }

    /// Those of `layers` that stand before or after the row of `master`.
    fn between(&mut self, layers: &[&'a Layer], master: &str, after: bool, depth: u8) {
        for layer in layers.iter().filter(|layer| layer.master == master) {
            if self.stands_after(layer) == after && !self.hides(layer) {
                self.drawing(layer, Sort::Between, place_shown(self.here, layer), depth, false);
            }
        }
    }

    /// Whether a drawing between masters stands after its own master: on the side of the neighbor it lies towards.
    fn stands_after(&self, layer: &Layer) -> bool {
        let font = self.here.font;
        let Some(at) = font.masters.iter().position(|master| master.id == layer.master) else { return true };
        let coordinates = layer.info.attrs.coordinates.in_order(&font.axes);
        let of = |at: Option<usize>| at.and_then(|at| font.masters.get(at)).map(|master| master.location.in_order(&font.axes));
        let (own, next, before) = (of(Some(at)), of(at.checked_add(1)), of(at.checked_sub(1)));
        for (axis, value) in coordinates.iter().enumerate() {
            let on = |place: &Option<std::borrow::Cow<'_, [f64]>>| place.as_ref().and_then(|place| place.get(axis).copied());
            let (Some(value), Some(own)) = (*value, on(&own)) else { continue };
            let towards = |other: Option<f64>| other.is_some_and(|other| (other - own) * (value - own) > 0.0);
            if towards(on(&next)) {
                return true;
            }
            if towards(on(&before)) {
                return false;
            }
        }
        true
    }

    fn master(&mut self, id: &'a str, name: &str, layer: Option<&'a Layer>, depth: u8) {
        let key = Key::Layer(id.to_owned());
        let at_first = self.here.master == id && layer.is_some_and(|_| self.here.set_is_normal());
        let is_open = self.is_open(&key, at_first);
        let note = layer.map_or_else(no_words, |layer| range_shown(self.here, layer));
        let head = self.lines.len();
        let text = own(name.to_owned());
        let line = Line { key, what: What::Master(id, layer), depth, open: Some(is_open), apart: false, text, face: Face::Bold, note };
        self.lines.push(line);
        let Some(layer) = layer else { return self.close(head, false) };
        let inside = depth.saturating_add(1);
        let has = self.side(layer, false, inside, false, is_open);
        let mut more = false;
        for sort in [Sort::Color, Sort::Axis] {
            let here = self.here;
            for other in here.drawings(sort).filter(|other| other.master == id) {
                more = true;
                if is_open {
                    let text = if sort == Sort::Axis { own(self.here.end_of(other).unwrap_or_default()) } else { self.here.name_of(other) };
                    self.drawing(other, sort, text, inside, false);
                }
            }
        }
        {
            // The row that is edited shows whatever the filter says.
            if self.lists_background(layer) {
                more |= self.background(layer, inside, is_open);
            }
            let here = self.here;
            let apart = self.filter.apart;
            for other in here.drawings(Sort::Background).filter(|other| other.master == id && !other.is_for_all_masters()) {
                if (apart || other.id == here.open) && !self.hides(other) {
                    more = true;
                    if is_open {
                        self.drawing(other, Sort::Background, here.name_of(other), inside, true);
                    }
                }
            }
            let listed = |other: &&Layer| other.master == id && (apart || other.id == here.open);
            let mut versions: Vec<&'a Layer> = here.drawings(Sort::Version).filter(listed).collect();
            // The newest comes last in the font.
            versions.reverse();
            if !versions.is_empty() {
                more = true;
                if is_open {
                    let key = Key::Versions(id.to_owned());
                    let open = self.is_open(&key, versions.iter().any(|version| version.id == self.here.open));
                    let (text, note) = (Label::from("Versions"), own(versions.len().to_string()));
                    self.lines.push(Line { key, what: What::Versions, depth: inside, open: Some(open), apart: true, text, face: Face::Italic, note });
                    for version in versions.into_iter().filter(|_| open) {
                        self.drawing(version, Sort::Version, self.here.name_of(version), inside.saturating_add(1), true);
                    }
                }
            }
        }
        self.close(head, has || more);
    }

    /// Takes the arrow away from the row `head` when there is nothing in it.
    fn close(&mut self, head: usize, has: bool) {
        if let Some(line) = self.lines.get_mut(head).filter(|_| !has) {
            line.open = None;
        }
    }

    fn drawing(&mut self, layer: &'a Layer, sort: Sort, text: Label<'static>, depth: u8, apart: bool) {
        let key = Key::Layer(layer.id.clone());
        let is_open = self.is_open(&key, layer.id == self.here.open);
        let face = match sort {
            Sort::Alternate => Face::Bold,
            _ if apart => Face::Italic,
            _ => Face::Plain,
        };
        let note = (sort == Sort::Version).then(|| day(layer, true)).flatten().unwrap_or_else(no_words);
        let head = self.lines.len();
        self.lines.push(Line { key, what: What::Drawing(layer, sort), depth, open: Some(is_open), apart, text, face, note });
        let inside = depth.saturating_add(1);
        let has = self.side(layer, false, inside, apart, is_open);
        let behind = self.lists_background(layer) && self.background(layer, inside, is_open);
        self.close(head, has || behind);
    }

    fn lists_background(&self, layer: &Layer) -> bool {
        self.filter.apart || (self.here.background && self.here.open == layer.id)
    }

    /// The background of a drawing, if there is one or it is worked on. Tells whether there is.
    fn background(&mut self, layer: &'a Layer, depth: u8, wanted: bool) -> bool {
        let here = self.here;
        let current = here.background && here.open == layer.id;
        let held = layer.info.background.as_ref().is_some_and(|held| !held.shapes.is_empty() || !held.anchors.is_empty() || held.image.is_some());
        if !held && !current {
            return false;
        }
        if wanted {
            let key = Key::Background(layer.id.clone());
            let is_open = self.is_open(&key, current);
            let head = self.lines.len();
            let text = layer.own_text(BACKGROUND_NAME).map_or_else(|| Label::from(BACKGROUND), |name| own(name.to_owned()));
            self.lines.push(Line {
                key,
                what: What::Background(layer),
                depth,
                open: Some(is_open),
                apart: true,
                text,
                face: Face::Italic,
                note: no_words(),
            });
            let has = self.side(layer, true, depth.saturating_add(1), true, is_open);
            self.close(head, has);
        }
        true
    }

    /// The shapes of one side of a drawing, the front one on top, and its anchors. Tells whether there are any.
    fn side(&mut self, layer: &'a Layer, background: bool, depth: u8, apart: bool, wanted: bool) -> bool {
        let here = self.here;
        let place = Place { background, ..Place::front(&layer.id) };
        let parts = layer.parts(place.side());
        let (hints, image): (&'a [Hint], Option<&'a Image>) = match layer.info.background.as_ref() {
            Some(held) if background => (&held.hints, held.image.as_ref()),
            None if background => (&[], None),
            _ => (&layer.info.hints, layer.info.image.as_ref()),
        };
        let shapes = self.filter.shapes && !parts.shapes.is_empty();
        let picture = image.filter(|_| self.filter.shapes);
        let anchors = self.filter.anchors && !parts.anchors.is_empty();
        if !wanted {
            return shapes || picture.is_some() || anchors;
        }
        let face = if apart { Face::Italic } else { Face::Plain };
        let line =
            |key: Key, what: What<'a>, depth: u8, text: Label<'static>| Line { key, what, depth, open: None, apart, text, face, note: no_words() };
        if shapes {
            // By the path each of them sits on.
            let mut attached: HashMap<usize, Vec<usize>> = HashMap::new();
            for (at, hint) in hints.iter().enumerate().filter(|(_, hint)| is_corner(hint) || is_attachment(hint)).take(MOST) {
                attached.entry(hint_origin(hint).map_or(usize::MAX, |(_, _, shape, _)| shape)).or_default().push(at);
            }
            for (at, shape) in parts.shapes.iter().enumerate().rev().take(MOST) {
                let key = Key::Shape(place.clone(), at);
                let on_it = attached.remove(&at).unwrap_or_default();
                let open = (!on_it.is_empty()).then(|| self.is_open(&key, false));
                self.lines.push(Line { open, ..line(key, What::Shape(shape), depth, shape_shown(at, shape)) });
                for at in on_it.into_iter().filter(|_| open == Some(true)) {
                    let Some(hint) = hints.get(at) else { continue };
                    self.lines.push(line(Key::Attached(place.clone(), at), What::Attached(hint), depth.saturating_add(1), attached_shown(hint)));
                }
            }
            // Those whose path is missing still are in the drawing.
            for at in attached.into_values().flatten() {
                let Some(hint) = hints.get(at) else { continue };
                self.lines.push(line(Key::Attached(place.clone(), at), What::Attached(hint), depth, attached_shown(hint)));
            }
        }
        if let Some(image) = picture {
            let steps = here.font.adjustments_of(image);
            let key = Key::Picture(place.clone());
            let open = (!steps.is_empty()).then(|| self.is_open(&key, true));
            // It is never in the font, but what one looks at while drawing: its name stands as that of a shape.
            let of = |key: Key, what: What<'a>, depth: u8, text: Label<'static>| Line {
                apart: apart || !layer.exports_image(),
                face: Face::Plain,
                ..line(key, what, depth, text)
            };
            let text = file_of(image).map_or_else(|| Label::from(PICTURE), |file| own(stem(file).to_owned()));
            self.lines.push(Line { open, ..of(key, What::Picture(image), depth, text) });
            // The last one applied lies on top.
            for (at, one) in steps.into_iter().enumerate().rev().filter(|_| open == Some(true)) {
                let (key, note) = (Key::Adjustment(place.clone(), one.id), own(note_of(&one.kind)));
                let text = Label::from(adjustments::sign(&one.kind).0);
                self.lines.push(Line { note, ..of(key, What::Adjustment(one, at), depth.saturating_add(1), text) });
            }
        }
        if anchors {
            let key = Key::Anchors(place.clone());
            let open = self.is_open(&key, false);
            let note = own(parts.anchors.len().to_string());
            self.lines.push(Line { open: Some(open), note, ..line(key, What::Anchors, depth, Label::from("Anchors")) });
            for anchor in parts.anchors.iter().take(MOST).filter(|_| open) {
                let key = Key::Anchor(place.clone(), anchor.name.to_string());
                self.lines.push(line(key, What::Anchor, depth.saturating_add(1), own(anchor.name.to_string())));
            }
        }
        shapes || picture.is_some() || anchors
    }
}

/// The letter of the shape `at`: A to Z, then numbers.
pub(super) fn letter(at: usize) -> String {
    u8::try_from(at).ok().filter(|at| *at < 26).map_or_else(|| at.saturating_add(1).to_string(), |at| char::from(b'A'.saturating_add(at)).to_string())
}

/// The name a person gave the shape that `layers` draw.
fn shape_name<'l>(layers: impl Iterator<Item = &'l &'l Layer>) -> Option<String> {
    let mut layers = layers;
    layers.find_map(|layer| layer.own_text(SHAPE_NAME)).map(str::to_owned)
}

/// What the app calls a background and a picture without a name.
const BACKGROUND: &str = "Background";
const PICTURE: &str = "Picture";

/// The name of the background a drawing holds itself, in English where it is the app's.
pub(super) fn background_name(layer: &Layer) -> &str {
    layer.own_text(BACKGROUND_NAME).unwrap_or(BACKGROUND)
}

/// The name a person gave a path.
pub(super) fn path_name(path: &Path) -> Option<&str> {
    path.extra.get(Family::Native, CONTOUR_NAME).and_then(|name| name.as_str()).filter(|name| !name.trim().is_empty())
}

/// The day a version was kept, whose date reads `2026-10-08 12:00:00 +0000`: `8 Oct 2026`, or `8 Oct` without the year.
pub(super) fn day(layer: &Layer, with_year: bool) -> Option<Label<'static>> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = layer.own_text(KEPT)?.split(' ').next()?.split('-');
    let (year, month, day) = (parts.next()?.parse::<u16>().ok()?, parts.next()?.parse::<usize>().ok()?, parts.next()?.parse::<u8>().ok()?);
    let month = Label::from(*MONTHS.get(month.checked_sub(1)?)?);
    let (day, year) = (day.to_string(), year.to_string());
    Some(if with_year { fill!("{day} {month} {year}", day, month, year) } else { fill!("{day} {month}", day, month) })
}

/// The name of a shape.
pub(crate) fn shape_shown(at: usize, shape: &Shape) -> Label<'static> {
    match shape {
        Shape::Path(path) => {
            let number = at.saturating_add(1).to_string();
            path_name(path).map_or_else(|| fill!("Path {number}", number), |name| own(name.to_owned()))
        }
        Shape::Component(part) => own(part.glyph.to_string()),
        Shape::Image(image) => file_of(image).map_or_else(|| Label::from(PICTURE), |file| own(file.to_owned())),
        Shape::Raw(_) => Label::from("Other Shape"),
    }
}

/// The name of the picture's file.
fn file_of(image: &Image) -> Option<&str> {
    image.path.as_deref().and_then(|path| path.rsplit(['/', '\\']).next()).filter(|name| !name.is_empty())
}

/// A file name without its ending.
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map(|(stem, _)| stem).filter(|stem| !stem.is_empty()).unwrap_or(name)
}

/// The numbers of an adjustment.
fn note_of(kind: &AdjustmentKind) -> String {
    match kind {
        AdjustmentKind::Levels { black, white } => format!("{} – {} %", trimmed(black * 100.0, 1), trimmed(white * 100.0, 1)),
        AdjustmentKind::Straighten { angle, .. } => format!("{}°", trimmed(*angle, 2)),
        AdjustmentKind::Invert | AdjustmentKind::EvenPaper => String::new(),
    }
}

/// The name of what is attached to a path.
pub(crate) fn attached_shown(hint: &Hint) -> Label<'static> {
    let part = hint.value.as_dict().and_then(|entries| entries.get("name")).and_then(|name| name.as_str()).filter(|name| !name.is_empty());
    let kind = if is_corner(hint) {
        "Corner Component"
    } else if is_cap(hint) {
        "Cap Component"
    } else if is_brush(hint) {
        "Brush"
    } else if is_segment(hint) {
        "Segment Component"
    } else {
        "Component"
    };
    part.map_or_else(|| Label::from(kind), |name| own(name.to_owned()))
}

/// Where a drawing is used, such as `Weight 700+`; empty for one without a range. In English: rows are known by it.
pub(super) fn range_of(here: &Here<'_>, layer: &Layer) -> String {
    range_in(here, layer, |words| words.english().to_owned())
}

fn range_shown(here: &Here<'_>, layer: &Layer) -> Label<'static> {
    own(range_in(here, layer, |words| words.shown().to_owned()))
}

/// The name of an axis, by its place. A font can have lost one that a drawing still has a number for.
fn axis_in(here: &Here<'_>, at: usize, read: impl Fn(&Label<'_>) -> String) -> String {
    here.font.axes.get(at).map_or_else(|| read(&Label::from("Axis")), |axis| axis.name.to_string())
}

/// [`range_of`] in the language that `read` takes of a text.
fn range_in(here: &Here<'_>, layer: &Layer, read: impl Fn(&Label<'_>) -> String) -> String {
    let rules = layer.info.attrs.axis_rules.in_order(&here.font.axes);
    let ranges = rules.iter().enumerate().filter_map(|(at, rule)| {
        let axis = axis_in(here, at, &read);
        match (rule.min, rule.max) {
            (Some(from), Some(to)) => Some(format!("{axis} {from}–{to}")),
            (Some(from), None) => Some(format!("{axis} {from}+")),
            (None, Some(to)) => Some(read(&fill!("{axis} up to {to}", axis, to))),
            (None, None) => None,
        }
    });
    let ranges = ranges.collect::<Vec<_>>().join(", ");
    // A drawing with an open range everywhere still belongs to a shape of its own.
    if ranges.is_empty() && !rules.is_empty() && !layer.is_master_layer() { read(&Label::from("Everywhere")) } else { ranges }
}

/// The place of a drawing between masters, such as `Weight 600`: the axes on which it differs from its master.
/// In English.
pub(super) fn place_of(here: &Here<'_>, layer: &Layer) -> String {
    place_in(here, layer, |words| words.english().to_owned())
}

fn place_shown(here: &Here<'_>, layer: &Layer) -> Label<'static> {
    own(place_in(here, layer, |words| words.shown().to_owned()))
}

/// [`place_of`] in the language that `read` takes of a text.
fn place_in(here: &Here<'_>, layer: &Layer, read: impl Fn(&Label<'_>) -> String) -> String {
    let own = here.font.masters.iter().find(|master| master.id == layer.master).map(|master| master.location.in_order(&here.font.axes));
    let coordinates = layer.info.attrs.coordinates.in_order(&here.font.axes);
    let on = |every: bool| {
        let places = coordinates.iter().enumerate().filter_map(|(at, value)| {
            let value = (*value)?;
            let same = own.as_ref().and_then(|own| own.get(at)).is_some_and(|own| (own - value).abs() < 1e-6);
            (every || !same).then(|| format!("{} {value}", axis_in(here, at, &read)))
        });
        places.collect::<Vec<_>>().join(", ")
    };
    Some(on(false)).filter(|places| !places.is_empty()).unwrap_or_else(|| on(true))
}

/// What a color drawing or a version is called.
pub(super) fn drawing_name(row: Option<&LayerRow>, layer: &Layer) -> Label<'static> {
    match row.and_then(|row| row.color.as_ref()) {
        Some(ColorEntry::Full { .. }) => Label::from("Color"),
        Some(ColorEntry::Svg { .. }) => own("SVG"),
        Some(ColorEntry::Palette { current: Some(number), .. }) => fill!("Color {number}", number = number.to_string()),
        // The color of the text.
        Some(ColorEntry::Palette { current: None, .. }) => Label::from("Color *"),
        Some(ColorEntry::IColor { label, .. }) => own(label.clone()),
        None => layer.info.name.clone().filter(|name| !name.trim().is_empty()).map_or_else(|| Label::from("No Name"), own),
    }
}
