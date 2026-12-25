use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use glyphcraft_geom::Affine;
use glyphcraft_model::plist::{Number, Value};
use glyphcraft_model::{Component, Font, Instance, Param, Path, PerAxis, ResolvedComponent, ResolvedGlyph, Shape, Transform};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::{CompositeGlyphFlags, Glyph as RawGlyph};
use skrifa::raw::types::GlyphId;
use skrifa::{FontRef, MetadataProvider};

use super::{Components, KEEP_OVERLAPPING_COMPONENTS};
use crate::components_opt::ComponentOptions;
use crate::{Compiled, Flavour, Options, Target, compile_ttf};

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
    // One warning for all of them; F's boxes meet, so it could not be told apart either.
    let kept: Vec<&String> = out.warnings.iter().filter(|w| w.contains("were not joined but kept")).collect();
    assert_eq!(kept.len(), 1, "{:?}", out.warnings);
    assert!(["`C`", "`F`", "`G`"].iter().all(|n| kept[0].contains(n)), "{kept:?}");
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

/// A TrueType program numbers the components of its composite, so the glyph keeps them; the glyph that uses it is marked too.
#[test]
fn a_composite_with_a_program_of_its_own_stays_a_composite() {
    let mut f = font();
    glyphcraft_hinting::imported::set_imported_program(&mut f.glyph_mut("C").unwrap().layers[0], "SVTCA[0]".into());
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!([held(&out, "C"), held(&out, "I"), held(&out, "H")], [Marked, Marked, Simple(1)]);
    assert!(!out.warnings.iter().any(|w| w.contains("`C`")), "{:?}", out.warnings);
    let strip = Options { hinting: crate::HintingOptions { strip: true, ..Default::default() }, ..Default::default() };
    assert_eq!(held(&compile_ttf(&f, &strip).unwrap(), "C"), Simple(1), "without its program");
    // A program that needs a font program the font does not get is not written, so it holds nothing back.
    glyphcraft_hinting::imported::set_imported_program(&mut f.glyph_mut("C").unwrap().layers[0], "PUSHB[ ] 0\nCALL[ ]".into());
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!(held(&out, "C"), Simple(1));
    assert!(out.warnings.iter().any(|w| w.contains("C (its components are written as contours")), "{:?}", out.warnings);
}

/// A joined glyph has none of the programs its components had.
#[test]
fn joined_glyphs_that_lose_the_instructions_of_their_components_are_named() {
    let mut f = font();
    glyphcraft_hinting::imported::set_imported_program(&mut f.glyph_mut("B").unwrap().layers[0], "SVTCA[0]".into());
    let lost = |out: &Compiled| out.warnings.iter().filter(|w| w.contains("has no TrueType instructions, though")).cloned().collect::<Vec<_>>();
    let out = compile_ttf(&f, &Options::default()).unwrap();
    let named = lost(&out);
    assert_eq!(named.len(), 1, "{:?}", out.warnings);
    // G is joined from A and B; C is joined from A alone, which has no program.
    assert!(named[0].contains("`G`") && !named[0].contains("`C`"), "{named:?}");
    // D is contours without B's program whatever becomes of K, which draws it over A.
    f.glyph_mut("D").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(300.0, 0.0, 400.0, 100.0)), at("B", 0.0, 0.0)];
    f.glyph_mut("K").unwrap().layers[0].shapes = vec![at("D", 0.0, 0.0), at("A", 350.0, 50.0)];
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert!(matches!(held(&out, "K"), Simple(_)));
    let named = lost(&out);
    assert!(named.len() == 1 && named[0].contains("`G`") && !named[0].contains("`K`"), "{:?}", out.warnings);
    keep(&mut Arc::make_mut(&mut f.info).params, 1);
    assert!(lost(&compile_ttf(&f, &Options::default()).unwrap()).is_empty());
}

/// A variable font draws a composite as contours for other reasons, and joins none.
#[test]
fn a_variable_font_has_no_joined_glyphs_to_name() {
    let mut f = font();
    glyphcraft_hinting::imported::set_imported_program(&mut f.glyph_mut("A").unwrap().layers[0], "SVTCA[0]".into());
    f.axes.edit().push(glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
    let mut bold = f.masters[0].clone();
    (bold.id, bold.name, bold.location) = ("m02".into(), "Bold".into(), PerAxis::as_read(vec![1000.0]));
    let masters = Arc::make_mut(&mut f.masters);
    masters[0].location = PerAxis::as_read(vec![400.0]);
    masters.push(bold);
    let names: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
    for name in names {
        let mut g = f.glyph_mut(&name).unwrap();
        let mut l = g.layers[0].clone();
        (l.id, l.master) = ("m02".into(), "m02".into());
        g.layers.push(l);
    }
    // One component of another size in the second master.
    f.glyph_mut("E").unwrap().layers[1].shapes[1] = placed("A", [0.5, 0.0, 0.0, 0.5, 300.0, 0.0]);
    let out = crate::var::compile_variable(&f, None, &Options::default(), &crate::var::VariableOptions::default()).unwrap().compiled;
    assert!(matches!(held(&out, "E"), Simple(_)));
    let built = FontRef::new(&out.bytes).unwrap();
    let a = GlyphId::new(out.glyph_order.iter().position(|n| n == "A").unwrap() as u32);
    let Some(RawGlyph::Simple(a)) = built.loca(None).unwrap().get_glyf(a, &built.glyf().unwrap()).unwrap() else { panic!("A is a square") };
    assert!(!a.instructions().is_empty(), "A keeps its program");
    assert!(!out.warnings.iter().any(|w| w.contains("were joined into one outline")), "{:?}", out.warnings);
}

/// Squares that do not overlap, more of them than two components of one glyph may draw for the test.
#[test]
fn components_too_large_to_be_tested_stay_marked_and_those_apart_plain() {
    let mut f = font();
    let squares = (0..1_100).map(|i| (f64::from(i % 34) * 20.0, f64::from(i / 34) * 20.0));
    f.glyph_mut("A").unwrap().layers[0].shapes = squares.map(|(x, y)| Shape::Path(Path::rect(x, y, x + 10.0, y + 10.0))).collect();
    f.glyph_mut("C").unwrap().layers[0].shapes = vec![at("A", 0.0, 0.0), at("A", 5.0, 5.0)];
    f.glyph_mut("E").unwrap().layers[0].shapes = vec![at("A", 0.0, 0.0), at("A", 1_000.0, 0.0)];
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!([held(&out, "C"), held(&out, "E"), held(&out, "I")], [Marked, Plain, Marked]);
    let untested: Vec<&String> = out.warnings.iter().filter(|w| w.contains("too large together")).collect();
    assert_eq!(untested.len(), 1, "{:?}", out.warnings);
    assert!(untested[0].contains("`C`") && !untested[0].contains("`E`"), "{untested:?}");
}

#[test]
fn a_joined_outline_that_cannot_be_stored_leaves_the_components() {
    let mut f = font();
    // The offsets fit; the right edge of the squares does not.
    f.glyph_mut("C").unwrap().layers[0].shapes = vec![at("A", 16_300.0, 0.0), at("A", 16_350.0, 50.0)];
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!([held(&out, "C"), held(&out, "H")], [Marked, Simple(1)]);
    assert!(out.warnings.iter().any(|w| w.contains("not joined but kept") && w.contains("`C`") && w.contains("16383 units")), "{:?}", out.warnings);
}

#[test]
fn glyphs_joined_without_their_open_paths_share_one_warning() {
    let mut f = font();
    let mut open = Path::rect(0.0, 0.0, 40.0, 40.0);
    open.closed = false;
    f.glyph_mut("B").unwrap().layers[0].shapes = vec![Shape::Path(open)];
    for name in ["G", "H"] {
        f.glyph_mut(name).unwrap().layers[0].shapes = vec![at("A", 0.0, 0.0), at("A", 50.0, 0.0), at("B", 300.0, 0.0)];
    }
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!([held(&out, "G"), held(&out, "H")], [Simple(1), Simple(1)]);
    let told: Vec<&String> = out.warnings.iter().filter(|w| w.contains("overlapping components of these glyphs were joined")).collect();
    assert_eq!(told.len(), 1, "{:?}", out.warnings);
    assert!(told[0].contains("`G`") && told[0].contains("`H`"), "{told:?}");
}

/// Sizes and boxes are found before anything is drawn, and what is drawn stays within the budget.
#[test]
fn only_components_that_are_close_draw_on_the_budget() {
    let square = Path::rect(0.0, 0.0, 100.0, 100.0).to_contour().unwrap_or_default();
    let glyph = |name: &str, bases: &[(&str, f64)]| {
        let mut g = ResolvedGlyph::new(name, 500.0);
        g.components = bases
            .iter()
            .map(|(base, dx)| ResolvedComponent { base: (*base).into(), transform: Affine::translate((*dx, 0.0)), reversed: false })
            .collect();
        g
    };
    let mut a = glyph("A", &[]);
    a.contours = vec![square];
    // Reached twice, and one that reaches itself.
    let glyphs = [
        a,
        glyph("near", &[("A", 0.0), ("A", 50.0)]),
        glyph("apart", &[("A", 0.0), ("near", 300.0)]),
        glyph("loop", &[("loop", 0.0), ("loop", 1.0)]),
    ];
    let index: HashMap<&str, usize> = glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    let decompose = [false; 4];
    let meet = |limit: usize| {
        let mut parts = Components::new(&glyphs, &index, &decompose, limit);
        [1, 2, 3].map(|i| parts.meet(&glyphs[i]))
    };
    assert_eq!(meet(1_000), [Some(true), Some(false), None]);
    assert_eq!(meet(3), [None, Some(false), None]);
}

#[test]
fn the_parameter_of_one_instance_counts_for_that_instance() {
    let mut f = font();
    let mut kept = Instance { name: "Kept".into(), ..Default::default() };
    keep(&mut kept.params, 1);
    f.instances = Arc::new(vec![Instance { name: "Joined".into(), ..Default::default() }, kept]);
    let built = |i: usize| crate::compile(&f, &Target::Instance(i), Flavour::TrueType, &Options::default()).unwrap();
    assert_eq!([held(&built(0), "C"), held(&built(1), "C")], [Simple(1), Marked]);
}

#[test]
fn postscript_outlines_are_the_same_whatever_the_parameter_says() {
    let mut f = font();
    let bytes = |f: &Font| crate::compile(f, &Target::Master(f.masters[0].id.clone()), Flavour::Cff, &Options::default()).unwrap().bytes;
    let without = bytes(&f);
    keep(&mut Arc::make_mut(&mut f.info).params, 1);
    assert!(without == bytes(&f));
}
