//! What is set in the part Outlines: the numbers of each drawing, the letters changed by hand, and how the glyphs go into the font.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_geom::{Affine, Point};
use glyphcraft_kit::engine::model::{OutlineNumbers, OutlineWork, OwnOutline, PageWork, Shape};
use glyphcraft_kit::engine::page_work;
use glyphcraft_scan::Kind;
use glyphcraft_scan::outline::{DEFAULT_CORNERS, Settings, TOLERANCE_SHARE};
use glyphcraft_scan::reading::TYPE_PER_X;
use glyphcraft_scan::tidy;

/// How far handwritten letters are brought to one height, one foot and one pen, in percent.
const TIDIED: f64 = 100.0 * tidy::DEFAULT_AMOUNT;

/// One drawing: the average of a letter, or an example of it, named so that it outlives repairs of the page.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub print: bool,
    pub name: String,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum What {
    Average,
    /// A page and a point of its scan in the box of the example.
    Example(u64, [u64; 2]),
}

impl What {
    pub fn example(sheet: u64, at: Point) -> What {
        What::Example(sheet, [at.x.to_bits(), at.y.to_bits()])
    }

    pub fn place(&self) -> Option<(u64, Point)> {
        match self {
            What::Average => None,
            What::Example(sheet, [x, y]) => Some((*sheet, Point::new(f64::from_bits(*x), f64::from_bits(*y)))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Tolerance,
    Corners,
    Offset,
    Upright,
    Level,
    Tidy,
}

/// In units of the font, but for the corners, which are degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    /// `None` goes by the height of the letters.
    pub tolerance: Option<f64>,
    pub corners: f64,
    pub offset: f64,
    /// `None` leaves the stems as they are.
    pub upright: Option<f64>,
    pub level: Option<f64>,
    /// Only for handwriting, in percent: 0 is as written, 100 all alike.
    pub tidy: f64,
}

impl Default for Numbers {
    fn default() -> Self {
        Numbers { tolerance: None, corners: DEFAULT_CORNERS, offset: 0.0, upright: None, level: None, tidy: TIDIED }
    }
}

impl Numbers {
    /// `None` is what the field stands on at the start.
    fn set(&mut self, field: Field, value: Option<f64>) {
        match field {
            Field::Tolerance => self.tolerance = value,
            Field::Corners => self.corners = value.unwrap_or(DEFAULT_CORNERS),
            Field::Offset => self.offset = value.unwrap_or(0.0),
            Field::Upright => self.upright = value,
            Field::Level => self.level = value,
            Field::Tidy => self.tidy = value.unwrap_or(TIDIED),
        }
    }

    pub fn tolerance_at(&self, x_height: f64) -> f64 {
        self.tolerance.unwrap_or_else(|| (TOLERANCE_SHARE * TYPE_PER_X * x_height).round().max(1.0))
    }

    pub fn settings(&self, x_height: f64) -> Settings {
        Settings {
            tolerance: Some(self.tolerance_at(x_height)),
            corners: self.corners,
            offset: self.offset,
            upright: self.upright,
            level: self.level,
            ..Settings::default()
        }
    }

    /// What the font keeps of them: those that are not as at the start.
    fn kept(&self) -> OutlineNumbers {
        let usual = Numbers::default();
        OutlineNumbers {
            tolerance: self.tolerance,
            corners: Some(self.corners).filter(|corners| *corners != usual.corners),
            offset: Some(self.offset).filter(|offset| *offset != usual.offset),
            upright: self.upright,
            level: self.level,
            tidy: Some(self.tidy).filter(|tidy| *tidy != usual.tidy),
        }
    }

    fn of_kept(kept: &OutlineNumbers) -> Numbers {
        let usual = Numbers::default();
        Numbers {
            tolerance: kept.tolerance,
            corners: kept.corners.unwrap_or(usual.corners),
            offset: kept.offset.unwrap_or(usual.offset),
            upright: kept.upright,
            level: kept.level,
            tidy: kept.tidy.unwrap_or(usual.tidy),
        }
    }

    /// What the outline is traced with; tidying comes before, in the picture.
    pub fn bits(&self) -> [u64; 5] {
        let bits = |number: Option<f64>| number.map_or(u64::MAX, f64::to_bits);
        [bits(self.tolerance), self.corners.to_bits(), self.offset.to_bits(), bits(self.upright), bits(self.level)]
    }
}

/// The shapes of a letter changed by hand, and the x-height they were drawn for.
#[derive(Clone)]
pub struct ByHand {
    pub shapes: Arc<Vec<Shape>>,
    pub x_height: f64,
}

impl ByHand {
    pub fn at(&self, x_height: f64) -> Arc<Vec<Shape>> {
        let by = x_height / self.x_height;
        if by == 1.0 || !by.is_finite() {
            return Arc::clone(&self.shapes);
        }
        let mut shapes = Vec::clone(&self.shapes);
        for shape in &mut shapes {
            if let Shape::Path(path) = shape {
                for node in &mut path.nodes {
                    node.map(Affine::scale(by));
                    (node.x, node.y) = (node.x.round(), node.y.round());
                }
            }
        }
        Arc::new(shapes)
    }
}

/// What becomes of a traced letter whose glyph is drawn already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Existing {
    #[default]
    Keep,
    Replace,
    Background,
}

impl Existing {
    pub const ALL: [(Existing, &str, &str); 3] =
        [(Existing::Keep, "Keep", "keep"), (Existing::Replace, "Replace", "replace"), (Existing::Background, "Background", "background")];

    /// As the command names it.
    pub fn id(self) -> &'static str {
        Existing::ALL.iter().find(|(own, ..)| *own == self).map_or("keep", |(.., id)| id)
    }
}

/// All of it is a step of Undo; what did not change is shared.
#[derive(Clone)]
pub struct Outlines {
    /// For print and for handwriting.
    base: [Numbers; 2],
    own: Arc<BTreeMap<Key, Numbers>>,
    by_hand: Arc<BTreeMap<Key, ByHand>>,
    /// `None` is that of the master.
    pub x_height: Option<f64>,
    pub in_turn: bool,
    /// `None` is the master shown.
    pub master: Option<String>,
    pub existing: Existing,
}

impl Default for Outlines {
    fn default() -> Self {
        let (own, by_hand) = (Arc::default(), Arc::default());
        Outlines { base: [Numbers::default(); 2], own, by_hand, x_height: None, in_turn: true, master: None, existing: Existing::default() }
    }
}

impl Outlines {
    pub fn numbers(&self, key: &Key) -> Numbers {
        self.own.get(key).copied().unwrap_or_else(|| self.of_all(key.print))
    }

    pub fn of_all(&self, print: bool) -> Numbers {
        let [of_print, of_hand] = self.base;
        if print { of_print } else { of_hand }
    }

    pub fn by_hand(&self, key: &Key) -> Option<&ByHand> {
        self.by_hand.get(key)
    }

    /// The drawings something is kept for.
    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.own.keys().chain(self.by_hand.keys())
    }

    /// Sets a number of the drawings `of`, or of all while there are none. What was changed by hand stays as it is.
    pub fn set(&mut self, print: bool, of: &[Key], field: Field, value: Option<f64>) {
        let own = Arc::make_mut(&mut self.own);
        if of.is_empty() {
            if let Some(base) = self.base.get_mut(usize::from(!print)) {
                base.set(field, value);
            }
            own.iter_mut().filter(|(key, _)| key.print == print).for_each(|(_, numbers)| numbers.set(field, value));
            return;
        }
        let [of_print, of_hand] = self.base;
        for key in of.iter().filter(|key| !self.by_hand.contains_key(key)) {
            own.entry(key.clone()).or_insert(if key.print { of_print } else { of_hand }).set(field, value);
        }
    }

    pub fn draw_by_hand(&mut self, key: Key, shapes: Arc<Vec<Shape>>, x_height: f64) {
        Arc::make_mut(&mut self.by_hand).insert(key, ByHand { shapes, x_height });
    }

    /// What the font keeps of them with the page `sheet`, whose scan has `size` pixels: of averages those of the letters `here` on it, of
    /// examples those on it.
    pub fn kept(&self, print: bool, sheet: u64, size: (u32, u32), here: impl Fn(&str) -> bool) -> OutlineWork {
        let keys: BTreeSet<&Key> = self.keys().filter(|key| key.print == print && here(&key.name)).collect();
        let own = keys.into_iter().filter_map(|key| {
            let example = match key.what.place() {
                Some((of, at)) => Some(page_work::kept(at, size)).filter(|_| of == sheet).map(Some)?,
                None => None,
            };
            let by_hand = self.by_hand.get(key);
            Some(OwnOutline {
                name: key.name.clone(),
                example,
                numbers: self.own.get(key).map(Numbers::kept),
                shapes: by_hand.map(|own| Vec::clone(&own.shapes)).unwrap_or_default(),
                x_height: by_hand.map(|own| own.x_height),
            })
        });
        OutlineWork { all: self.of_all(print).kept(), own: own.collect(), x_height: self.x_height, not_in_turn: !print && !self.in_turn }
    }

    /// Takes in what was set with a page when its letters were added the last time. `first`: what counts for all drawings too.
    pub fn bring(&mut self, work: &PageWork, sheet: u64, size: (u32, u32), first: bool) {
        let print = page_work::kind_of(work) == Kind::Print;
        let kept = &work.outlines;
        if first {
            if let Some(base) = self.base.get_mut(usize::from(!print)) {
                *base = Numbers::of_kept(&kept.all);
            }
            (self.x_height, self.in_turn) = (kept.x_height.filter(|height| *height >= 1.0), !kept.not_in_turn);
        }
        for one in &kept.own {
            let what = one.example.map_or(What::Average, |at| What::example(sheet, page_work::place(at, size)));
            let key = Key { print, name: one.name.clone(), what };
            if let Some(numbers) = &one.numbers {
                Arc::make_mut(&mut self.own).insert(key.clone(), Numbers::of_kept(numbers));
            }
            if let Some(x_height) = one.x_height.filter(|height| *height >= 1.0 && !one.shapes.is_empty()) {
                self.draw_by_hand(key, Arc::new(one.shapes.clone()), x_height);
            }
        }
    }

    pub fn trace_again(&mut self, of: &[Key]) {
        let by_hand = Arc::make_mut(&mut self.by_hand);
        of.iter().for_each(|key| _ = by_hand.remove(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_kit::engine::model::{Node, NodeKind, Path};

    fn key(name: &str) -> Key {
        Key { print: true, name: name.to_owned(), what: What::Average }
    }

    /// A number for all leaves the letter changed by hand alone, and a copy kept for Undo still has what was there.
    #[test]
    fn a_letter_changed_by_hand_is_left_alone() {
        let mut outlines = Outlines::default();
        let path = Path::new(true, vec![Node::new(10.0, 20.0, NodeKind::Line), Node::new(30.0, 20.0, NodeKind::Line)]);
        outlines.draw_by_hand(key("a"), Arc::new(vec![Shape::Path(path)]), 500.0);
        let before = outlines.clone();
        outlines.set(true, &[key("a"), key("b")], Field::Offset, Some(4.0));
        assert_eq!((outlines.numbers(&key("a")).offset, outlines.numbers(&key("b")).offset), (0.0, 4.0));
        outlines.set(true, &[], Field::Offset, Some(-2.0));
        assert_eq!((outlines.numbers(&key("b")).offset, outlines.numbers(&key("c")).offset), (-2.0, -2.0));
        assert!(outlines.by_hand(&key("a")).is_some());
        outlines.trace_again(&[key("a")]);
        assert!(outlines.by_hand(&key("a")).is_none());
        assert_eq!(before.numbers(&key("b")).offset, 0.0);
        let half = before.by_hand(&key("a")).map(|own| own.at(250.0)).unwrap();
        let Some(Shape::Path(path)) = half.first() else { panic!("a path") };
        assert_eq!(path.nodes.first().map(|node| (node.x, node.y)), Some((5.0, 10.0)));
    }
}
