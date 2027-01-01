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
use glyphcraft_engine_base::scan_view;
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

/// A page of blocks that lie turned by 4 degrees, and a drawing for the one in the middle of it.
fn scan(dir: &std::path::Path) -> Value {
    const MIDDLE: (f64, f64) = (210.0, 150.0);
    let (sin, cos) = 4.0_f64.to_radians().sin_cos();
    let inked = |x: f64, y: f64| {
        let (x, y) = (x - MIDDLE.0, y - MIDDLE.1);
        let (x, y) = (x * cos + y * sin, y * cos - x * sin);
        // The next letter begins 12 pixels beside it.
        y.abs() < 60.0 && (x.abs() < 40.0 || (52.0..130.0).contains(&x.abs()))
    };
    let at = |v: u32| f64::from(v) + 0.5;
    let pixels = (0..300)
        .flat_map(|y| (0..400).map(move |x| (x, y)))
        .flat_map(|(x, y)| if inked(at(x), at(y)) { [40, 40, 40, 255] } else { [230, 220, 200, 255] });
    std::fs::write(dir.join("page.png"), to_png(&Rgba8 { width: 400, height: 300, pixels: pixels.collect() }).unwrap()).unwrap();
    // Three units to the pixel; the anchor is the middle of the foot of the block.
    json!({
        "drawings": [{
            "name": "a",
            "outline": "M-120 0 L120 0 L120 360 L-120 360 Z",
            "scan": {
                "page": 0, "position": [-630, 180 - 450], "scale": 3, "pivot": [0, 180], "mask": "M-138 -18 L138 -18 L138 378 L-138 378 Z",
            },
        }],
        "pages": [{"file": dir.join("page.png"), "adjustments": [{"kind": "straighten", "angle": 4}, {"kind": "evenPaper"}]}],
    })
}

/// If this breaks, the linked scan lies beside the outline, or shows the next letter, in a font that was saved and opened again.
#[test]
fn a_linked_scan_shows_its_letter_behind_the_outline_after_saving_and_opening() {
    for file in ["Linked.glyphcraft", "Linked.glyphs", "Linked.ufo"] {
        let dir = temp_dir("traced").join(file.replace('.', "-"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let params = scan(&dir);
        let mut s = Session::with_document();
        let before = serde_json::to_value(s.font().unwrap()).unwrap();
        run(&mut s, "glyph.addTraced", params);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(serde_json::to_value(s.font().unwrap()).unwrap(), before, "one Undo takes everything back");
        run(&mut s, "edit.redo", json!({}));
        run(&mut s, "file.saveAs", json!({"path": dir.join(file)}));

        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": dir.join(file)}));
        let font = s.font().unwrap();
        let layer = font.glyph("a").unwrap().layers.iter().find(|l| l.is_background_layer()).unwrap();
        let image = layer.info.image.as_ref().unwrap();
        let folder = if file.ends_with("ufo") { dir.join(file).join("images") } else { dir.clone() };
        let opened = scan_view::opened(&std::fs::read(folder.join(image.path.as_ref().unwrap())).unwrap(), 1).unwrap();
        let (shown, place) = scan_view::finished(font, image, &opened, 1e7).unwrap();
        let inked = (0..shown.width * shown.height).filter(|i| {
            let pixel = &shown.pixels[*i as usize * 4..][..4];
            pixel[0] < 128 && pixel[3] > 128
        });
        let place = place.affine();
        let pixels = inked.map(|i| (f64::from(i % shown.width), f64::from(shown.height - 1 - i / shown.width)));
        let ink =
            pixels.map(|(x, y)| Rect::from_points(place * Point::new(x, y), place * Point::new(x + 1.0, y + 1.0))).reduce(|a, b| a.union(b)).unwrap();
        let drawn = outline(font, "a");
        let off = [ink.x0 - drawn.x0, ink.y0 - drawn.y0, ink.x1 - drawn.x1, ink.y1 - drawn.y1];
        // A pixel is three units.
        assert!(off.iter().all(|by| by.abs() <= 3.5), "{file}: the ink lies at {ink:?}, the outline at {drawn:?}");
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

/// Turns red when outlines go into the font with another scan behind them than the one they were made from, with a page that is
/// not there, or with a path that asks for more memory than there is.
#[test]
fn what_cannot_lie_behind_its_outline_is_refused_and_changes_nothing() {
    let dir = temp_dir("traced").join("refused");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let good = scan(&dir);
    let read = std::fs::read(dir.join("page.png")).unwrap();
    std::fs::write(dir.join("page.svg"), "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><path d='M0 0H9V9Z'/></svg>").unwrap();
    let with = |change: &dyn Fn(&mut Value)| {
        let mut params = good.clone();
        change(&mut params);
        params
    };
    let sum = glyphcraft_engine_base::links::sum_of(&read);
    let huge = "M0 0 A1e75 1e75 0 0 1 1e75 0 Z";
    let refused = [
        ("changed since", with(&|p| p["pages"][0]["sum"] = json!("00"))),
        ("one page only", with(&|p| p["pages"][0]["page"] = json!(2))),
        ("PNG, JPEG", with(&|p| p["pages"][0]["file"] = json!(dir.join("page.svg")))),
        ("outline", with(&|p| p["drawings"][0]["outline"] = json!(huge))),
        ("mask", with(&|p| p["drawings"][0]["scan"]["mask"] = json!(huge))),
    ];
    let mut s = Session::with_document();
    let before = serde_json::to_value(s.font().unwrap()).unwrap();
    for (why, params) in refused {
        let error = s.execute("glyph.addTraced", &params).unwrap_err().to_string();
        assert!(error.contains(why), "{why}: {error}");
        assert_eq!(serde_json::to_value(s.font().unwrap()).unwrap(), before, "{why}");
    }
    run(&mut s, "glyph.addTraced", with(&|p| p["pages"][0]["sum"] = json!(sum)));
}

/// Turns red when a page that was opened twice, or is added from again, is cleaned up twice: a change of one would leave half of its
/// letters as they were. What the person changed in between would be lost.
#[test]
fn a_page_given_twice_has_one_record() {
    let dir = temp_dir("traced").join("twice");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut params = scan(&dir);
    let (mut other, page) = (params["drawings"][0].clone(), params["pages"][0].clone());
    other["name"] = json!("b");
    other["scan"]["page"] = json!(1);
    params["drawings"].as_array_mut().unwrap().push(other);
    params["pages"].as_array_mut().unwrap().push(page);
    // As a photo, too: its lean and its height are two more numbers that have to be equal.
    for photo in [None, Some(json!([0.01, 1.1]))] {
        let mut params = params.clone();
        for page in params["pages"].as_array_mut().unwrap() {
            if let Some(photo) = &photo {
                page["adjustments"][0]["tilt"] = json!([2, 1]);
                page["adjustments"][0]["photo"] = photo.clone();
            }
        }
        let mut s = Session::with_document();
        run(&mut s, "glyph.addTraced", params.clone());
        let of = |s: &Session, glyph: &str| {
            let font = s.font().unwrap();
            assert_eq!(font.scans.len(), 1, "{photo:?} {glyph}");
            let layers = &font.glyph(glyph).unwrap().layers;
            layers.iter().find_map(|l| Some((l.id.clone(), l.info.image.as_ref()?.scan.clone().unwrap()))).unwrap()
        };
        let (layer, page) = of(&s, "a");
        assert_eq!(of(&s, "b").1, page);

        // Its even paper is hidden, then another letter is added from it.
        run(&mut s, "image.setAdjustment", json!({"glyph": "a", "layer": layer, "adjustment": 2, "hidden": true}));
        let changed = s.font().unwrap().scans.clone();
        params["drawings"] = json!([params["drawings"][0]]);
        params["drawings"][0]["name"] = json!("c");
        run(&mut s, "glyph.addTraced", params);
        assert_eq!(of(&s, "c").1, page);
        assert!(s.font().unwrap().scans[0].adjustments[1].hidden);
        assert_eq!(s.font().unwrap().scans, changed);
    }
}
