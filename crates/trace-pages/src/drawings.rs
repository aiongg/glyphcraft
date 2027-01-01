//! The drawings that become glyphs: their pictures and outlines, made beside the window, the ones in sight first. They lie in a
//! font of the window's own, one glyph for each, where the tools change them; the font of the person has nothing of it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Context, Ui, ViewportId};
use glyphcraft_geom::{BezPath, Point, Vec2};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::guard::catch_panic_in;
use glyphcraft_kit::engine::model::{Font, Node, NodeKind, Path, Shape};
use glyphcraft_kit::letters::Letters;
use glyphcraft_pathops::contours_from_bez;
use glyphcraft_scan::Kind;
use glyphcraft_scan::drawn::{self, Choice, Drawn, Rooms};
use glyphcraft_scan::ends;
use glyphcraft_scan::outline::{self, Stem};
use glyphcraft_scan::reading::{Place, Reading};

use crate::numbers::{Key, Numbers, Outlines, What};
use crate::rows::{Rows, THREADS};
use crate::work::{State, beside};

/// Most degrees between the directions into and out of a node for it to be smooth: handles lie on whole units.
const SMOOTH: f64 = 3.0;
/// The pen is taken in steps of this share of the type height, so that one more example doesn't change every letter.
const PEN_STEPS: f64 = 500.0;
/// The height at which joined letters meet, in steps of this share of the x-height, for the same reason.
const MEET_STEPS: f64 = 50.0;

/// What all letters of a handwriting have in common; nothing for print.
#[derive(Clone, Copy, Default)]
struct Hand {
    pen: Option<f64>,
    /// Where joined letters meet, over the baseline in x-heights.
    meet: Option<f64>,
}

/// One glyph to come.
#[derive(Clone)]
pub struct Drawing {
    pub key: Key,
    /// Which of the pictures of its letter.
    nth: usize,
    /// Its glyph in the font of the window.
    pub glyph: String,
}

/// The picture an outline is made from, and the same as it was written.
#[derive(Clone)]
pub struct Pictures {
    pub drawn: Drawn,
    pub written: Drawn,
    /// The id of the page of the scan behind it: its number changes when another page is removed.
    pub sheet: Option<u64>,
}

#[derive(Default)]
struct Traced {
    stems: Vec<Stem>,
    shapes: Arc<Vec<Shape>>,
}

struct Letter {
    key: u64,
    choice: Choice,
    pictures: Option<(u64, Arc<Vec<Pictures>>)>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Task {
    Hand,
    Rooms,
    Pictures(String),
    Trace(Key),
}

enum Made {
    Hand(Hand),
    Rooms(Rooms),
    Pictures(Vec<Pictures>),
    Traced(Traced),
}

/// `None`: it could not be made, and isn't tried again. The sign to stop tells the run apart from an earlier one for the same,
/// which was stopped and has nothing.
type Ready = Arc<Mutex<Vec<(Task, u64, Arc<AtomicBool>, Option<Made>)>>>;

pub struct Drawings {
    pub session: Session,
    pub letters: Letters,
    pub master: String,
    pub list: Vec<Drawing>,
    /// The drawing shown at each place of the pages.
    pub shown: HashMap<Place, usize>,
    by_name: BTreeMap<String, Letter>,
    traced: HashMap<Key, (u64, Traced)>,
    /// What lies in the font of the window.
    written: HashMap<Key, Arc<Vec<Shape>>>,
    glyphs: HashMap<Key, String>,
    hand: Option<(u64, Hand)>,
    rooms: Option<(u64, Option<Rooms>)>,
    running: HashMap<Task, (u64, Arc<AtomicBool>)>,
    ready: Ready,
    /// What the list was made for: the state, what is taken, and the alternates in turn.
    made_for: Option<(u64, u64, bool)>,
}

impl Default for Drawings {
    fn default() -> Self {
        let mut session = Session::new();
        let font = Font::new("Trace Pages");
        let master = font.masters.first().map(|master| master.id.clone()).unwrap_or_default();
        session.push_document(font, None);
        Drawings {
            session,
            letters: Letters::default(),
            master,
            list: Vec::new(),
            shown: HashMap::new(),
            by_name: BTreeMap::new(),
            traced: HashMap::new(),
            written: HashMap::new(),
            glyphs: HashMap::new(),
            hand: None,
            rooms: None,
            running: HashMap::new(),
            ready: Ready::default(),
            made_for: None,
        }
    }
}

fn hash(of: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut hasher = DefaultHasher::new();
    of(&mut hasher);
    hasher.finish()
}

impl Drawings {
    pub fn stop(&mut self) {
        self.running.drain().for_each(|(_, (_, stop))| stop.store(true, Ordering::Relaxed));
    }

    /// Takes in what is made, and starts what is missing: the drawings `sight` before the others.
    pub fn go_on(&mut self, ui: &Ui, state: &State, rows: &Rows, outlines: &Outlines, x_height: f64, sight: &[Key]) {
        self.take_in();
        let now = (state.version, rows.turn(), outlines.in_turn);
        if self.made_for != Some(now) {
            self.made_for = Some(now);
            self.list_all(state, rows, outlines);
        }
        self.start_all(ui, state, outlines, x_height, sight);
        self.write(outlines, x_height);
    }

    fn take_in(&mut self) {
        let ready = std::mem::take(&mut *self.ready.lock().unwrap_or_else(PoisonError::into_inner));
        for (task, key, stop, made) in ready {
            if self.running.get(&task).is_none_or(|(_, running)| !Arc::ptr_eq(running, &stop)) {
                continue;
            }
            self.running.remove(&task);
            match (task, made) {
                (Task::Hand, made) => {
                    let hand = if let Some(Made::Hand(hand)) = made { hand } else { Hand::default() };
                    let pen = hand.pen.map(|pen| (pen * PEN_STEPS).round().max(1.0) / PEN_STEPS);
                    self.hand = Some((key, Hand { pen, meet: hand.meet.map(|height| (height * MEET_STEPS).round() / MEET_STEPS) }));
                }
                (Task::Rooms, made) => self.rooms = Some((key, if let Some(Made::Rooms(rooms)) = made { Some(rooms) } else { None })),
                (Task::Pictures(name), made) => {
                    if let Some(letter) = self.by_name.get_mut(&name) {
                        letter.pictures = Some((key, Arc::new(if let Some(Made::Pictures(all)) = made { all } else { Vec::new() })));
                    }
                }
                (Task::Trace(of), made) => {
                    self.traced.insert(of, (key, if let Some(Made::Traced(traced)) = made { traced } else { Traced::default() }));
                }
            }
        }
    }

    /// Which drawings there are, and which stands at each place of the pages.
    fn list_all(&mut self, state: &State, rows: &Rows, outlines: &Outlines) {
        let print = state.reading.kind() == Kind::Print;
        let mut known: HashMap<&str, Vec<&Key>> = HashMap::new();
        for key in outlines.keys().chain(self.list.iter().map(|drawing| &drawing.key)).filter(|key| key.print == print) {
            known.entry(&key.name).or_default().push(key);
        }
        let (mut list, mut shown, mut by_name) = (Vec::new(), HashMap::new(), BTreeMap::new());
        for (name, places) in state.examples.iter() {
            let (Some(row), Some(taken)) = (rows.row(name), rows.taken(name)) else { continue };
            let from = list.len();
            let mut choice = Choice { name: name.clone(), average: taken.average, examples: Vec::new() };
            let mut own: Vec<(Key, Option<Place>)> = Vec::new();
            if taken.average {
                own.push((Key { print, name: name.clone(), what: What::Average }, None));
            }
            for at in row.order.iter().zip(&taken.cells).filter(|(_, taken)| **taken).map(|(at, _)| *at) {
                let Some(place) = places.get(at).copied() else { continue };
                let (Some(sheet), Some(page), Some(letter)) = (state.sheets.get(place.0), state.reading.page(place.0), state.letter(place)) else {
                    continue;
                };
                let in_it = |key: &&&Key| {
                    key.what.place().is_some_and(|(of, point)| of == sheet.id && letter.bounds.contains(page.from_scan(point)))
                        && own.iter().all(|(other, _)| other != **key)
                };
                let key = known.get(name.as_str()).and_then(|known| known.iter().find(in_it)).map(|key| Key::clone(key));
                let what = || What::example(sheet.id, page.to_scan(letter.bounds.center()));
                own.push((key.unwrap_or_else(|| Key { print, name: name.clone(), what: what() }), Some(place)));
                choice.examples.push(place);
            }
            for (nth, (key, place)) in own.into_iter().enumerate() {
                let next = self.glyphs.len();
                let glyph = self.glyphs.entry(key.clone()).or_insert_with(|| format!("t{next}")).clone();
                if let Some(place) = place {
                    shown.insert(place, list.len());
                }
                list.push(Drawing { key, nth, glyph });
            }
            let count = list.len() - from;
            let (mut next, turns) = (0, !print && outlines.in_turn);
            for place in places.iter().filter(|_| count > 0) {
                shown.entry(*place).or_insert_with(|| {
                    let at = from + if turns { next % count.max(1) } else { 0 };
                    next += 1;
                    at
                });
            }
            let key = hash(|hasher| (row.key(), choice.average, &choice.examples).hash(hasher));
            let pictures = self.by_name.remove(name).and_then(|letter| letter.pictures);
            by_name.insert(name.clone(), Letter { key, choice, pictures });
        }
        drop(known);
        let all: HashSet<&Key> = list.iter().map(|drawing| &drawing.key).collect();
        self.traced.retain(|key, _| all.contains(key));
        (self.list, self.shown, self.by_name) = (list, shown, by_name);
    }

    fn hand_key(&self, print: bool) -> u64 {
        hash(|hasher| {
            print.hash(hasher);
            if !print {
                self.by_name.values().for_each(|letter| letter.key.hash(hasher));
            }
        })
    }

    fn start_all(&mut self, ui: &Ui, state: &State, outlines: &Outlines, x_height: f64, sight: &[Key]) {
        let print = state.reading.kind() == Kind::Print;
        let mut next: Vec<(Task, u64, Work)> = Vec::new();
        let hand_key = self.hand_key(print);
        if print {
            self.hand = Some((hand_key, Hand::default()));
        } else if self.hand.as_ref().is_none_or(|(key, _)| *key != hand_key) && !self.by_name.is_empty() {
            next.push((Task::Hand, hand_key, Work::Hand(self.by_name.values().map(|letter| letter.choice.clone()).collect())));
        }
        let hand = self.hand.filter(|(key, _)| *key == hand_key).map(|(_, hand)| hand);
        // How far each drawing of a letter is tidied, in the order of its pictures.
        let mut tidied: HashMap<&str, Vec<f64>> = HashMap::new();
        for drawing in &self.list {
            tidied.entry(&drawing.key.name).or_default().push(outlines.numbers(&drawing.key).tidy / 100.0);
        }
        let mut asked: HashSet<&str> = HashSet::new();
        let mut lost = Vec::new();
        let mut in_order: Vec<&Drawing> = Vec::with_capacity(self.list.len());
        in_order.extend(self.list.iter().filter(|drawing| sight.contains(&drawing.key)));
        in_order.extend(self.list.iter().filter(|drawing| !sight.contains(&drawing.key)));
        for drawing in in_order {
            let Some(letter) = self.by_name.get(&drawing.key.name) else { continue };
            let tidied = tidied.get(&*drawing.key.name).map(Vec::as_slice).unwrap_or_default();
            let made_of = |tidied: &[f64]| {
                hand.map(|hand| {
                    let tidied: Vec<u64> = if print { Vec::new() } else { tidied.iter().map(|amount| amount.to_bits()).collect() };
                    hash(|hasher| (letter.key, hand.pen.map(f64::to_bits), hand.meet.map(f64::to_bits), tidied).hash(hasher))
                })
            };
            let picture_key = made_of(tidied);
            if let Some(key) = picture_key
                && letter.pictures.as_ref().is_none_or(|(made, _)| *made != key)
            {
                if asked.insert(&drawing.key.name) {
                    next.push((
                        Task::Pictures(drawing.key.name.clone()),
                        key,
                        Work::Pictures(letter.choice.clone(), hand.unwrap_or_default(), tidied.to_vec()),
                    ));
                }
                continue;
            }
            let (Some((_, pictures)), Some(own)) = (&letter.pictures, made_of(tidied.get(drawing.nth..=drawing.nth).unwrap_or_default())) else {
                continue;
            };
            let numbers = outlines.numbers(&drawing.key);
            let key = trace_key(own, drawing.nth, &numbers, x_height);
            // What was changed by hand is traced again only when it is asked for.
            if outlines.by_hand(&drawing.key).is_some() || self.traced.get(&drawing.key).is_some_and(|(traced, _)| *traced == key) {
                continue;
            }
            let Some(picture) = pictures.get(drawing.nth) else {
                lost.push((drawing.key.clone(), (key, Traced::default())));
                continue;
            };
            next.push((Task::Trace(drawing.key.clone()), key, Work::Trace(picture.drawn.clone(), numbers, x_height)));
        }
        self.traced.extend(lost);
        if self.rooms.as_ref().is_none_or(|(version, _)| *version != state.version) && !self.list.is_empty() {
            next.push((Task::Rooms, state.version, Work::Rooms));
        }
        let wanted: HashMap<&Task, u64> = next.iter().map(|(task, key, _)| (task, *key)).collect();
        self.running.retain(|task, (key, stop)| {
            let stays = wanted.get(task) == Some(key);
            if !stays {
                stop.store(true, Ordering::Relaxed);
            }
            stays
        });
        for (task, key, work) in next {
            if self.running.len() >= THREADS {
                break;
            }
            if self.running.contains_key(&task) {
                continue;
            }
            let stop = Arc::new(AtomicBool::new(false));
            self.running.insert(task.clone(), (key, Arc::clone(&stop)));
            let read = (Arc::clone(&state.reading), state.sheets.iter().map(|sheet| sheet.id).collect());
            start(ui.ctx().clone(), ui.ctx().viewport_id(), read, (task, key, work), stop, Arc::clone(&self.ready));
        }
    }

    fn wanted(&self, drawing: &Drawing, outlines: &Outlines, x_height: f64) -> Option<Arc<Vec<Shape>>> {
        match outlines.by_hand(&drawing.key) {
            Some(own) => Some(own.at(x_height)),
            None => self.traced.get(&drawing.key).map(|(_, traced)| Arc::clone(&traced.shapes)),
        }
    }

    /// Puts what changed into the font of the window.
    fn write(&mut self, outlines: &Outlines, x_height: f64) {
        let mut changed = Vec::new();
        for drawing in &self.list {
            let Some(shapes) = self.wanted(drawing, outlines, x_height) else { continue };
            let same = |own: &Arc<Vec<Shape>>| Arc::ptr_eq(own, &shapes) || **own == *shapes;
            if !self.written.get(&drawing.key).is_some_and(same) {
                changed.push((drawing.key.clone(), drawing.glyph.clone(), shapes));
            }
        }
        if changed.is_empty() {
            return;
        }
        let put = self.session.edit("Trace", |font| {
            for (_, name, shapes) in &changed {
                if font.glyph(name).is_none() {
                    font.add_glyph(name, Vec::new(), 0.0)?;
                }
                if let Some(layer) = font.glyph_mut(name)?.layers.first_mut() {
                    layer.shapes = Vec::clone(shapes);
                }
            }
            Ok(())
        });
        if let Err(e) = put {
            log::warn!("traced letters: {e}");
        }
        self.written.extend(changed.into_iter().map(|(key, _, shapes)| (key, shapes)));
    }

    /// The shapes of a drawing, when a tool has changed them.
    pub fn changed(&self, drawing: &Drawing) -> Option<Arc<Vec<Shape>>> {
        let shapes = &self.session.font().ok()?.glyph(&drawing.glyph)?.layers.first()?.shapes;
        let before = self.written.get(&drawing.key)?;
        (*shapes != **before).then(|| Arc::new(shapes.clone()))
    }

    /// The tools have changed it, and that is kept: it isn't written again.
    pub fn keep(&mut self, key: &Key, shapes: Arc<Vec<Shape>>) {
        self.written.insert(key.clone(), shapes);
    }

    /// How far a node stands from the next one, in units: the middle value of all.
    pub fn node_distance(&self, drawing: &Drawing) -> f64 {
        let mut all = Vec::new();
        for shape in self.written.get(&drawing.key).into_iter().flat_map(|shapes| shapes.iter()) {
            let Shape::Path(path) = shape else { continue };
            let nodes: Vec<Point> = path.nodes.iter().filter(|node| node.on_curve()).map(Node::point).collect();
            all.extend(nodes.iter().zip(nodes.iter().cycle().skip(1)).map(|(from, to)| from.distance(*to)));
        }
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied().unwrap_or_default()
    }

    pub fn pictures(&self, drawing: &Drawing) -> Option<(u64, &Pictures)> {
        let (key, pictures) = self.by_name.get(&drawing.key.name)?.pictures.as_ref()?;
        Some((hash(|hasher| (key, drawing.nth).hash(hasher)), pictures.get(drawing.nth)?))
    }

    /// What is taken of each letter.
    pub fn choices(&self) -> impl Iterator<Item = &Choice> {
        self.by_name.values().map(|letter| &letter.choice)
    }

    /// The widths of the stems, as measured before one was given to them.
    pub fn stems(&self, key: &Key, upright: bool) -> impl Iterator<Item = f64> {
        let stems = self.traced.get(key).map(|(_, traced)| traced.stems.as_slice()).unwrap_or_default();
        stems.iter().filter(move |stem| stem.upright == upright).map(|stem| stem.width)
    }

    pub fn rooms(&self, state: &State) -> Option<&Rooms> {
        self.rooms.as_ref().filter(|(version, _)| *version == state.version)?.1.as_ref()
    }

    /// How many of the drawings are as they should be; all of them, and `is_ready`, once nothing is left to do.
    pub fn done(&self, outlines: &Outlines) -> usize {
        let busy = |key: &Key| self.running.contains_key(&Task::Trace(key.clone())) || self.running.contains_key(&Task::Pictures(key.name.clone()));
        self.list
            .iter()
            .filter(|drawing| !busy(&drawing.key) && (outlines.by_hand(&drawing.key).is_some() || self.traced.contains_key(&drawing.key)))
            .count()
    }

    pub fn is_ready(&self, state: &State, rows: &Rows, outlines: &Outlines) -> bool {
        self.running.is_empty()
            && self.made_for == Some((state.version, rows.turn(), outlines.in_turn))
            && self.list.len() == rows.count()
            && self.done(outlines) == self.list.len()
    }
}

fn trace_key(picture: u64, nth: usize, numbers: &Numbers, x_height: f64) -> u64 {
    hash(|hasher| (picture, nth, numbers.bits(), x_height.to_bits()).hash(hasher))
}

enum Work {
    Hand(Vec<Choice>),
    Rooms,
    /// With how far each of its pictures is tidied, from 0 to 1.
    Pictures(Choice, Hand, Vec<f64>),
    Trace(Drawn, Numbers, f64),
}

/// A reading, and the ids of its pages.
type Read = (Arc<Reading>, Vec<u64>);

fn start(ctx: Context, viewport: ViewportId, read: Read, (task, key, work): (Task, u64, Work), stop: Arc<AtomicBool>, ready: Ready) {
    beside("trace pages outlines", move || {
        let made = catch_panic_in("trace pages outlines", || run(&read, work, &|| stop.load(Ordering::Relaxed))).ok().flatten();
        ready.lock().unwrap_or_else(PoisonError::into_inner).push((task, key, stop, made));
        ctx.request_repaint_of(viewport);
    });
}

fn run((reading, sheets): &Read, work: Work, stop: &dyn Fn() -> bool) -> Option<Made> {
    match work {
        Work::Hand(choices) => {
            let pen = drawn::pen(reading, &choices, stop).ok()?;
            let meet = if drawn::joined(reading) { ends::height(reading, &choices, stop).ok()? } else { None };
            Some(Made::Hand(Hand { pen, meet }))
        }
        Work::Rooms => Some(Made::Rooms(drawn::rooms(reading))),
        Work::Pictures(choice, hand, tidied) => {
            let draw = |tidied: &[f64]| -> Option<Vec<Drawn>> {
                let all = drawn::draw(reading, &choice, hand.pen, tidied, stop).ok()?;
                let Some(height) = hand.meet else { return Some(all) };
                all.into_iter().map(|drawn| ends::meet(drawn, height).ok()).collect()
            };
            let all = draw(&tidied)?;
            let sheet = |drawn: &Drawn| drawn.behind.as_ref().and_then(|behind| sheets.get(behind.scan)).copied();
            let written = if reading.kind() == Kind::Print { all.clone() } else { draw(&[0.0])? };
            Some(Made::Pictures(all.into_iter().zip(written).map(|(drawn, written)| Pictures { sheet: sheet(&drawn), drawn, written }).collect()))
        }
        Work::Trace(drawn, numbers, x_height) => {
            let outline = outline::trace(&drawn.picture, &drawn.scale(x_height), &numbers.settings(x_height), stop).ok()?;
            Some(Made::Traced(Traced { stems: outline.stems, shapes: Arc::new(outline.paths.iter().flat_map(shapes).collect()) }))
        }
    }
}

/// The contours of an outline as paths with nodes on whole units.
fn shapes(outline: &BezPath) -> Vec<Shape> {
    let path = |contour: glyphcraft_pathops::Contour| {
        let mut nodes: Vec<Node> = Vec::with_capacity(contour.nodes.len());
        for node in &contour.nodes {
            let kind = match node.kind {
                glyphcraft_pathops::NodeKind::Line => NodeKind::Line,
                glyphcraft_pathops::NodeKind::Curve => NodeKind::Curve,
                glyphcraft_pathops::NodeKind::QCurve => NodeKind::QCurve,
                glyphcraft_pathops::NodeKind::OffCurve => NodeKind::OffCurve,
            };
            let node = Node::new(node.point.x.round(), node.point.y.round(), kind);
            let again = kind == NodeKind::Line && nodes.last().is_some_and(|last| last.on_curve() && last.point() == node.point());
            if !again {
                nodes.push(node);
            }
        }
        mark_smooth(&mut nodes);
        (nodes.len() > 2).then(|| Shape::Path(Path::new(contour.closed, nodes)))
    };
    contours_from_bez(outline).into_iter().filter_map(path).collect()
}

/// A node is smooth where a handle leaves it the way the path arrives.
fn mark_smooth(nodes: &mut [Node]) {
    let count = nodes.len();
    let points: Vec<(Point, bool)> = nodes.iter().map(|node| (node.point(), node.on_curve())).collect();
    for (at, node) in nodes.iter_mut().enumerate().filter(|(_, node)| node.on_curve()) {
        let (Some((before, before_on)), Some((after, after_on))) = (points.get((at + count - 1) % count), points.get((at + 1) % count)) else {
            continue;
        };
        let (into, out): (Vec2, Vec2) = (node.point() - *before, *after - node.point());
        if (*before_on && *after_on) || into.hypot() <= 0.0 || out.hypot() <= 0.0 {
            continue;
        }
        node.smooth = into.cross(out).atan2(into.dot(out)).abs().to_degrees() <= SMOOTH;
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_scan::Picture;

    use super::*;

    /// A page with four lines of `text`: letters of straight strokes, 7 pixels wide, each given as boxes from the foot up.
    fn page(text: &str) -> Picture {
        let (w, h) = (700_usize, 440_usize);
        let mut boxes = Vec::new();
        for row in 0..4 {
            let (mut x, base) = (40.0, 90.0 + 90.0 * f64::from(row));
            for c in text.chars() {
                boxes.extend(strokes(c).iter().map(|b| [x + 7.0 * b[0], base - 7.0 * b[3], x + 7.0 * b[2], base - 7.0 * b[1]]));
                x += if c == ' ' { 21.0 } else { 35.0 };
            }
        }
        let inked = |x: f64, y: f64| boxes.iter().any(|b| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y));
        let ink = (0..w * h).map(|at| if inked((at % w) as f64, (at / w) as f64) { 230 } else { 10 }).collect();
        Picture::new(w as u32, h as u32, ink).unwrap()
    }

    fn strokes(c: char) -> &'static [[f64; 4]] {
        match c {
            'n' => &[[0.0, 0.0, 1.0, 4.0], [3.0, 0.0, 4.0, 4.0], [0.0, 3.0, 4.0, 4.0]],
            'o' => &[[0.0, 0.0, 1.0, 4.0], [3.0, 0.0, 4.0, 4.0], [0.0, 0.0, 4.0, 1.0], [0.0, 3.0, 4.0, 4.0]],
            'h' => &[[0.0, 0.0, 1.0, 7.0], [3.0, 0.0, 4.0, 4.0], [0.0, 3.0, 4.0, 4.0]],
            'd' => &[[3.0, 0.0, 4.0, 7.0], [0.0, 0.0, 1.0, 4.0], [0.0, 0.0, 4.0, 1.0], [0.0, 3.0, 4.0, 4.0]],
            'p' => &[[0.0, -3.0, 1.0, 4.0], [3.0, 0.0, 4.0, 4.0], [0.0, 0.0, 4.0, 1.0], [0.0, 3.0, 4.0, 4.0]],
            _ => &[],
        }
    }

    /// Turns red when a letter drawn before a page was removed gets the scan of another page, or none.
    #[test]
    fn each_letter_keeps_its_page_when_another_is_removed_and_comes_back() {
        let go_on = || false;
        let mut all = Reading::new(Kind::Print);
        let letters = ['n', 'o', 'h', 'd', 'p'].map(|c| {
            let paths = strokes(c).iter().map(|b| glyphcraft_geom::Shape::to_path(&glyphcraft_geom::Rect::new(b[0], b[1], b[2], b[3]), 0.1));
            (c.to_string(), paths.collect::<Vec<_>>())
        });
        all.compare_with(0, 4.0, letters.iter().map(|(name, paths)| (name.as_str(), paths.clone())));
        // Each page has one letter that the others lack.
        for text in ["no hon noh", "no don nod", "no pon nop"] {
            all.add(page(text), Default::default(), Default::default(), &go_on).unwrap();
        }
        let ids = vec![7, 8, 9];
        let (mut less, mut ids_left) = (all.clone(), ids.clone());
        less.remove(0);
        ids_left.remove(0);
        let read: Read = (Arc::new(all), ids.clone());
        for (name, own) in [("d", 8), ("p", 9)] {
            let choice = Choice { name: name.to_owned(), average: true, examples: Vec::new() };
            let Some(Made::Pictures(made)) = run(&read, Work::Pictures(choice, Hand::default(), vec![1.0]), &go_on) else { panic!("{name}") };
            let sheet = made[0].sheet.unwrap();
            assert_eq!(sheet, own, "{name}");
            let lies = |reading: &Reading, ids: &[u64]| {
                let place = ids.iter().position(|id| *id == sheet).unwrap();
                let lying = made[0].drawn.lying(reading, place, 1.0, 500.0).unwrap();
                (lying.scan, lying.position)
            };
            // With all pages, as before the removal and after its Undo; and with the first page gone.
            let (with, without) = (lies(&read.0, &ids), lies(&less, &ids_left));
            assert_eq!((with.0, without.0), (own as usize - 7, own as usize - 8), "{name}");
            assert_eq!(with.1, without.1, "{name}");
        }
    }

    /// The way to the nodes of the font and back leaves the outline as it was traced.
    #[test]
    fn nodes_keep_the_outline() {
        let mut outline = BezPath::new();
        outline.move_to((0.0, 0.0));
        outline.line_to((100.0, 0.0));
        outline.curve_to((150.0, 0.0), (200.0, 50.0), (200.0, 100.0));
        outline.curve_to((200.0, 180.0), (0.0, 180.0), (0.0, 0.0));
        outline.close_path();
        let made = shapes(&outline);
        let Some(Shape::Path(path)) = made.first() else { panic!("a path") };
        assert_eq!((made.len(), path.nodes.iter().filter(|node| node.on_curve()).count()), (1, 3));
        let smooth: Vec<bool> = path.nodes.iter().filter(|node| node.on_curve()).map(|node| node.smooth).collect();
        assert_eq!(smooth, [false, true, true]);
        let area = |path: &BezPath| glyphcraft_geom::Shape::area(path);
        assert!((area(&path.to_bez().unwrap()) - area(&outline)).abs() < 1e-6);
    }
}
