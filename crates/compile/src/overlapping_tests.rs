use std::sync::Arc;
use std::time::Duration;

use glyphcraft_model::plist::{Number, Value};
use glyphcraft_model::{Component, Font, Param, Path, Shape, Transform};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::{CompositeGlyphFlags, Glyph as RawGlyph};
use skrifa::raw::types::GlyphId;
use skrifa::{FontRef, MetadataProvider};

use super::KEEP_OVERLAPPING_COMPONENTS;
use crate::components_opt::ComponentOptions;
use crate::{Compiled, Options, compile_ttf};

/// How `glyf` holds a glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// Contours, this many.
    Simple(i16),
    /// Components without the mark.
    Plain,
    /// Components with the mark on the first and no other.
    Marked,
}
use Held::{Marked, Plain, Simple};

fn at(base: &str, dx: f64, dy: f64) -> Shape {
    Shape::Component(Component::new(base, dx, dy))
}

fn placed(base: &str, matrix: [f64; 6]) -> Shape {
    Shape::Component(Component { transform: Transform::Matrix(matrix), ..Component::new(base, 0.0, 0.0) })
}

fn hole(x0: f64, y0: f64, x1: f64, y1: f64) -> Shape {
    let mut p = Path::rect(x0, y0, x1, y1);
    p.nodes.reverse();
    Shape::Path(p)
}

/// A square of 100 (`A`), a ring round a counter (`O`), a square that runs the other way (`B`), and composites of them.
fn font() -> Font {
    let square = |x0: f64, y0: f64, x1: f64, y1: f64| Shape::Path(Path::rect(x0, y0, x1, y1));
    let glyphs: [(&str, Vec<Shape>); 12] = [
        ("A", vec![square(0.0, 0.0, 100.0, 100.0)]),
        ("O", vec![square(0.0, 0.0, 300.0, 300.0), hole(80.0, 80.0, 220.0, 220.0)]),
        ("B", vec![hole(0.0, 0.0, 50.0, 50.0)]),
        // Overlapping, touching and apart.
        ("C", vec![at("A", 0.0, 0.0), at("A", 50.0, 50.0)]),
        ("D", vec![at("A", 0.0, 0.0), at("A", 100.0, 0.0)]),
        ("E", vec![at("A", 0.0, 0.0), at("A", 300.0, 0.0)]),
        // In the counter: the boxes meet, the outlines do not.
        ("F", vec![at("O", 0.0, 0.0), at("A", 100.0, 100.0)]),
        // A hole cut into the square, and a mirrored square over a plain one.
        ("G", vec![at("A", 0.0, 0.0), at("B", 25.0, 25.0)]),
        ("H", vec![at("A", 0.0, 0.0), placed("A", [-1.0, 0.0, 0.0, 1.0, 150.0, 0.0])]),
        // Composites of the overlapping C: alone, and with a square that overlaps it.
        ("I", vec![at("C", 10.0, 0.0)]),
        ("J", vec![at("I", 0.0, 0.0), at("A", 400.0, 0.0)]),
        ("K", vec![at("C", 0.0, 0.0), at("A", 100.0, 100.0)]),
    ];
    let mut f = Font::new("Overlap Sans");
    for (name, shapes) in glyphs {
        f.glyph_mut(name).unwrap().layers[0].shapes = shapes;
    }
    f
}

fn held(out: &Compiled, name: &str) -> Held {
    let font = FontRef::new(&out.bytes).unwrap();
    let gid = GlyphId::new(out.glyph_order.iter().position(|n| n == name).unwrap() as u32);
    match font.loca(None).unwrap().get_glyf(gid, &font.glyf().unwrap()).unwrap() {
        Some(RawGlyph::Simple(g)) => Simple(g.number_of_contours()),
        Some(RawGlyph::Composite(g)) => {
            let marks: Vec<bool> = g.components().map(|c| c.flags.contains(CompositeGlyphFlags::OVERLAP_COMPOUND)).collect();
            assert!(marks.iter().skip(1).all(|m| !m), "{name}: only the first component has the mark");
            if marks[0] { Marked } else { Plain }
        }
        None => panic!("{name} is empty"),
    }
}

/// The signed area `name` draws, which is negative for TrueType's outer contours; overlaps count twice.
fn area(out: &Compiled, name: &str) -> f64 {
    #[derive(Default)]
    struct Area {
        start: (f64, f64),
        last: (f64, f64),
        twice: f64,
    }
    impl OutlinePen for Area {
        fn move_to(&mut self, x: f32, y: f32) {
            self.start = (x.into(), y.into());
            self.last = self.start;
        }
        fn line_to(&mut self, x: f32, y: f32) {
            let p = (f64::from(x), f64::from(y));
            self.twice += self.last.0 * p.1 - p.0 * self.last.1;
            self.last = p;
        }
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
            panic!("squares only");
        }
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
            panic!("squares only");
        }
        fn close(&mut self) {
            let (x, y) = self.start;
            self.twice += self.last.0 * y - x * self.last.1;
        }
    }
    let font = FontRef::new(&out.bytes).unwrap();
    let gid = GlyphId::new(out.glyph_order.iter().position(|n| n == name).unwrap() as u32);
    let mut pen = Area::default();
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).unwrap();
    pen.twice / 2.0
}

fn keep(params: &mut glyphcraft_model::Params, on: i64) {
    params.0.push(Param::new(KEEP_OVERLAPPING_COMPONENTS, Value::Number(Number::int(on))));
}

const COMPOSITES: [&str; 9] = ["C", "D", "E", "F", "G", "H", "I", "J", "K"];
const KEPT: [Held; 9] = [Marked, Plain, Plain, Plain, Marked, Marked, Marked, Marked, Marked];

fn all(out: &Compiled) -> [Held; 9] {
    COMPOSITES.map(|name| held(out, name))
}

#[test]
fn remove_overlap_joins_overlapping_components_and_no_others() {
    let out = compile_ttf(&font(), &Options::default()).unwrap();
    // I and J only use the joined C, so they stay composites, and nothing in them overlaps.
    assert_eq!(all(&out), [Simple(1), Plain, Plain, Plain, Simple(2), Simple(1), Plain, Plain, Simple(1)]);
    // Two squares that share a quarter; a square with a hole; two squares that share a half; C and a square that shares a quarter with it.
    for (name, expected) in [("C", 17_500.0), ("G", 7_500.0), ("H", 15_000.0), ("K", 25_000.0), ("I", 17_500.0)] {
        assert_eq!(area(&out, name).abs(), expected, "{name}");
    }
    assert!(!out.warnings.iter().any(|w| w.contains("components")), "{:?}", out.warnings);
}

#[test]
fn overlapping_components_that_are_kept_are_marked() {
    let off = compile_ttf(&font(), &Options { remove_overlap: false, ..Default::default() }).unwrap();
    assert_eq!(all(&off), KEPT);
    let mut f = font();
    keep(&mut Arc::make_mut(&mut f.info).params, 1);
    assert_eq!(all(&compile_ttf(&f, &Options::default()).unwrap()), KEPT, "the parameter on the font");
    let mut f = font();
    keep(&mut Arc::make_mut(&mut f.info).params, 0);
    assert_eq!(held(&compile_ttf(&f, &Options::default()).unwrap(), "C"), Simple(1), "the parameter switched off");
    let leave = Options { components: ComponentOptions { leave_overlapping: true, ..Default::default() }, ..Default::default() };
    assert_eq!(all(&compile_ttf(&font(), &leave).unwrap()), [Plain; 9]);
}

/// A zero limit runs out of time whatever the input is.
#[test]
fn a_composite_that_cannot_be_tested_in_time_keeps_its_components_marked_with_a_warning() {
    let options = Options { overlap_time_limit: Duration::ZERO, ..Default::default() };
    let out = compile_ttf(&font(), &options).unwrap();
    assert_eq!([held(&out, "C"), held(&out, "E"), held(&out, "I")], [Marked, Plain, Marked]);
    assert!(out.warnings.iter().any(|w| w.contains("`C` keeps its overlapping components")), "{:?}", out.warnings);
    assert!(!out.warnings.iter().any(|w| w.contains("`E`")), "{:?}", out.warnings);
}

/// The contours of a mixed glyph that were split off would be left unused if the glyph was joined.
#[test]
fn a_glyph_split_from_its_contours_stays_a_composite() {
    let mut f = font();
    f.glyph_mut("D").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(50.0, 50.0, 150.0, 150.0)), at("A", 0.0, 0.0)];
    let split = Options { components: ComponentOptions { split_mixed: true, ..Default::default() }, ..Default::default() };
    let out = compile_ttf(&f, &split).unwrap();
    assert_eq!([held(&out, "D"), held(&out, "D.0"), held(&out, "C")], [Marked, Simple(1), Simple(1)]);
    assert_eq!(held(&compile_ttf(&f, &Options::default()).unwrap(), "D"), Simple(1));
}
