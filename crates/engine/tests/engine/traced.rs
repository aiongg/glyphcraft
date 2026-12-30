//! Traced letters in the font: one step of Undo, the picture of each exactly behind its outline after saving and opening,
//! and alternates that take turns in the exported font.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Shape};
use glyphcraft_geom::{Point, Rect, Shape as _};
use glyphcraft_imagery::{MAX_PIXELS, Rgba8, decode_rgba, to_png};
use glyphcraft_shaping::{ShapeRequest, ShapingFont, shape};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

/// Pixels of the pictures, the paper left of and under the ink, and units to the pixel.
const SIZE: (u32, u32) = (60, 70);
const PAPER: (u32, u32) = (7, 5);
const UNITS: f64 = 10.0;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A block of ink of `wide` × `high` pixels, its picture and its outline. The anchor is the middle of its foot.
fn drawing(name: &str, wide: u32, high: u32) -> Value {
    let inked = |x: u32, y: u32| (PAPER.0..PAPER.0 + wide).contains(&x) && (PAPER.1..PAPER.1 + high).contains(&(SIZE.1 - 1 - y));
    let pixels =
        (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))).flat_map(|(x, y)| if inked(x, y) { [0, 0, 0, 255] } else { [255; 4] }).collect();
    let png = to_png(&Rgba8 { width: SIZE.0, height: SIZE.1, pixels }).unwrap();
    let (half, top) = (f64::from(wide) * UNITS / 2.0, f64::from(high) * UNITS);
    json!({
        "name": name,
        "outline": format!("M{} 0 L{half} 0 L{half} {top} L{} {top} Z", -half, -half),
        "left": 40, "right": 30,
        "picture": {
            "png": base64::engine::general_purpose::STANDARD.encode(png),
            "anchor": [f64::from(PAPER.0) + f64::from(wide) / 2.0, PAPER.1],
            "unitsPerPixel": UNITS,
        },
    })
}

/// The outline of a glyph.
fn outline(font: &Font, glyph: &str) -> Rect {
    let paths = font.glyph(glyph).unwrap().layers[0].shapes.iter().filter_map(|s| if let Shape::Path(p) = s { p.to_bez().ok() } else { None });
    paths.map(|p| p.bounding_box()).reduce(|a, b| a.union(b)).unwrap()
}

/// If this breaks, a designer corrects a letter against a picture that lies beside it or belongs to another letter, or finds
/// no picture after opening the font again.
#[test]
fn each_picture_lies_behind_its_outline_after_saving_and_opening() {
    for file in ["Traced.glyphcraft", "Traced.glyphs", "Traced.ufo"] {
        let dir = temp_dir("traced").join(file.replace('.', "-"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::with_document();
        let before = serde_json::to_value(s.font().unwrap()).unwrap();
        let drawings = [drawing("a", 20, 40), drawing("a", 26, 38), drawing("A", 30, 55), drawing("fi", 44, 60)];
        run(&mut s, "glyph.addTraced", json!({"drawings": drawings, "alternatesInTurn": true}));
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(serde_json::to_value(s.font().unwrap()).unwrap(), before, "one Undo takes everything back");
        run(&mut s, "edit.redo", json!({}));
        run(&mut s, "file.saveAs", json!({"path": dir.join(file)}));

        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": dir.join(file)}));
        let font = s.font().unwrap();
        for (glyph, wide, high) in [("a", 20, 40), ("a.ss01", 26, 38), ("A", 30, 55), ("fi", 44, 60)] {
            let drawn = outline(font, glyph);
            assert_eq!((drawn.width(), drawn.height()), (f64::from(wide) * UNITS, f64::from(high) * UNITS), "{file} {glyph}");
            let layer = font.glyph(glyph).unwrap().layers.iter().find(|l| l.is_background_layer()).unwrap();
            let image = layer.info.image.as_ref().unwrap();
            let folder = if file.ends_with("ufo") { dir.join(file).join("images") } else { dir.clone() };
            let picture = decode_rgba(&std::fs::read(folder.join(image.path.as_ref().unwrap())).unwrap(), MAX_PIXELS).unwrap();
            let black: Vec<(u32, u32)> =
                (0..SIZE.0 * SIZE.1).filter(|i| picture.pixels[*i as usize * 4] < 128).map(|i| (i % SIZE.0, SIZE.1 - 1 - i / SIZE.0)).collect();
            let least = |of: fn(&(u32, u32)) -> u32| f64::from(black.iter().map(of).min().unwrap());
            let most = |of: fn(&(u32, u32)) -> u32| f64::from(black.iter().map(of).max().unwrap() + 1);
            let place = image.transform.affine();
            let ink = Rect::from_points(place * Point::new(least(|p| p.0), least(|p| p.1)), place * Point::new(most(|p| p.0), most(|p| p.1)));
            let off = [ink.x0 - drawn.x0, ink.y0 - drawn.y0, ink.x1 - drawn.x1, ink.y1 - drawn.y1];
            assert!(off.iter().all(|by| by.abs() < 0.01), "{file} {glyph}: the ink lies at {ink:?}, the outline at {drawn:?}");
        }
    }
}

/// If this breaks, handwriting shows the same drawing twice side by side in every text set with the exported font.
#[test]
fn in_the_exported_font_no_drawing_comes_again_before_another_of_its_letter() {
    let counts: HashMap<char, u32> = HashMap::from([('t', 3), ('e', 5), ('h', 2), ('l', 4), ('o', 1), ('r', 2)]);
    let mut letters: Vec<_> = counts.iter().collect();
    letters.sort_unstable();
    let drawings: Vec<Value> =
        letters.iter().flat_map(|(c, n)| (0..**n).map(|k| drawing(&c.to_string(), 10 + 2 * k, 40)).collect::<Vec<_>>()).collect();
    let mut s = Session::with_document();
    run(&mut s, "glyph.addTraced", json!({"drawings": drawings, "alternatesInTurn": true}));
    let built = compile_ttf(s.font().unwrap(), &Options::default()).unwrap();
    let shaper = ShapingFont::new(Arc::from(built.bytes.as_slice()), &[]).unwrap();
    let mut seen = std::collections::HashSet::new();
    for text in ["tttttttt", "eeee eeee e e", "the three letter tree", "hello her other teeth", "o oo rot roller tell the lot", "h h h hh h"] {
        let glyphs = shape(&shaper, &ShapeRequest::new(text)).unwrap();
        assert_eq!(glyphs.len(), text.chars().count());
        let mut last: HashMap<char, String> = HashMap::new();
        for (c, glyph) in text.chars().zip(&glyphs).filter(|(c, _)| *c != ' ') {
            let name = built.glyph_order[usize::from(glyph.glyph)].clone();
            assert_eq!(name.split('.').next(), Some(c.to_string().as_str()), "another letter in {text:?}");
            seen.insert(name.clone());
            let before = last.insert(c, name.clone());
            assert!(counts[&c] == 1 || before.as_ref() != Some(&name), "{name} comes again in {text:?}");
        }
    }
    assert_eq!(seen.len(), counts.values().sum::<u32>() as usize, "every drawing is used");
}
