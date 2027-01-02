//! Traced letters in the font: one step of Undo, the picture of each exactly behind its outline after saving and opening,
//! and alternates that take turns in the exported font.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_engine::model::{Font, Shape};
use glyphcraft_engine::{Session, traced_letter};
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

pub(crate) fn run(s: &mut Session, id: &str, p: Value) -> Value {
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

/// What `image.getTracedPage` tells of the scan behind a glyph.
fn traced_page(s: &mut Session, glyph: &str) -> Value {
    let layers = s.font().unwrap().glyph(glyph).unwrap().layers.clone();
    let layer = layers.iter().find(|l| l.info.image.is_some()).unwrap().id.clone();
    s.query("image.getTracedPage", &json!({"glyph": glyph, "layer": layer})).unwrap()["page"].clone()
}

fn with_work(dir: &std::path::Path) -> (Value, Value) {
    let mut params = scan(dir);
    let work = json!({
        "kind": "print", "script": "latin", "angle": 4.0, "threshold": 0.4,
        "lines": [{"x": 0.5, "y": 0.7, "typed": "a \"b\" ü"}, {"x": 0.5, "y": 0.9, "read": "c d"}],
        "changes": [{"x": 0.1, "y": 0.2, "change": "split", "toX": 0.12, "toY": 0.2}, {"x": 0.3, "y": 0.2, "change": "leaveOut"}],
        "letters": [{"name": "a", "average": false, "examples": [{"x": 0.525, "y": 0.5}]}],
        "outlines": {"all": {"offset": 2.0}},
    });
    params["pages"][0]["work"] = work.clone();
    (params, work)
}

/// If this breaks, an evening of typing and correcting on a page is gone once the font was saved, or Undo leaves some of it behind. The
/// font is saved in a folder beside the scan, then again in one below that.
#[test]
fn the_work_on_a_page_is_there_after_saving_and_opening() {
    for file in ["Work.glyphcraft", "WorkFolder.glyphcraft", "Work.glyphs", "Work.ufo"] {
        let dir = temp_dir("traced-work").join(file.replace('.', "-"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("fonts/later")).unwrap();
        let (params, work) = with_work(&dir);
        let mut s = Session::with_document();
        let before = serde_json::to_value(s.font().unwrap()).unwrap();
        run(&mut s, "glyph.addTraced", params);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(serde_json::to_value(s.font().unwrap()).unwrap(), before, "{file}: one Undo takes everything back");
        run(&mut s, "edit.redo", json!({}));
        for folder in ["fonts", "fonts/later"] {
            let path = dir.join(folder).join(file);
            let mut save = json!({"path": path});
            if file.starts_with("WorkFolder") {
                save["format"] = json!("glyphcraftfolder");
            }
            run(&mut s, "file.saveAs", save);
            assert_eq!(traced_page(&mut s, "a")["work"], work, "{file}: in the document that goes on");
            s = Session::new();
            run(&mut s, "file.open", json!({"path": path}));
            let page = traced_page(&mut s, "a");
            assert_eq!(page["work"], work, "{file} in {folder}");
            assert_eq!((&page["exists"], &page["glyphs"]), (&json!(true), &json!(["a"])), "{file} in {folder}: {page}");
            let near = |key: &str, to: f64| (page["position"][key].as_f64().unwrap() - to).abs() < 1e-3;
            assert!(near("x", 0.525) && near("y", 0.5), "{file} in {folder}: {}", page["position"]);
        }
        // With its last letter the work on the page goes.
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["a"]}));
        let path = dir.join("fonts/later").join(file);
        run(&mut s, "file.save", json!({}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        let font = s.font().unwrap();
        assert!(font.scans.is_empty() && font.info.user_data.get(glyphcraft_engine_base::kept_pages::KEY).is_none(), "{file}");
    }
}

/// If this breaks, a letter that is traced again loses the drawing it had although one asked to keep it, lands beside its scan, or
/// Trace Pages shows it with other numbers than it was traced with.
#[test]
fn a_letter_traced_again_stays_on_its_scan_and_its_numbers_go_to_its_page() {
    let dir = temp_dir("traced-work").join("one-letter");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (params, work) = with_work(&dir);
    let mut s = Session::with_document();
    run(&mut s, "glyph.addTraced", params);
    let before = serde_json::to_value(s.font().unwrap()).unwrap();
    let was = outline(s.font().unwrap(), "a");
    let drawn = |s: &Session| {
        let glyph = s.font().unwrap().glyph("a").unwrap().clone();
        let front = glyph.layers.iter().find(|l| l.is_master_layer()).unwrap().shapes.len();
        (front, glyph.layers.iter().map(|l| l.shapes.len()).sum::<usize>())
    };
    assert_eq!(drawn(&s), (1, 1));
    for (existing, after) in [("replace", (1, 1)), ("add", (2, 2)), ("background", (1, 2))] {
        let params = json!({"glyphs": ["a"], "keptNumbers": true, "tolerance": 6, "existing": existing});
        let answer = run(&mut s, "glyph.autotraceImage", params);
        assert_eq!(answer["skipped"], json!([]), "{existing}");
        assert_eq!(drawn(&s), after, "{existing}");
        let now = outline(s.font().unwrap(), "a");
        // The page has an offset of 2 for all letters; a pixel is three units.
        let off = [now.x0 - was.x0, now.y0 - was.y0, now.x1 - was.x1, now.y1 - was.y1];
        assert!(off.iter().all(|by| by.abs() <= 8.0), "{existing}: {was:?} became {now:?}");
        let kept = traced_page(&mut s, "a")["work"].clone();
        if existing == "replace" {
            let own = &kept["outlines"]["own"][0];
            assert_eq!((&own["name"], &own["numbers"]), (&json!("a"), &json!({"tolerance": 6.0, "offset": 2.0})), "{kept}");
            assert_eq!(kept["lines"], work["lines"]);
        } else {
            assert_eq!(kept, work, "{existing}: the drawing Trace Pages made is still there");
        }
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(serde_json::to_value(s.font().unwrap()).unwrap(), before, "{existing}: one Undo takes everything back");
    }
}

/// If this breaks, tracing a letter again with nothing changed gives another outline than the one Trace Pages made: the average of other
/// prints, a neighbour's ink, or handwriting that is not tidied; or a scan that was replaced is traced as it was.
#[test]
fn a_letter_traced_again_with_nothing_changed_is_the_same() {
    let outlines = |s: &Session| -> Vec<(String, Vec<String>)> {
        let svg = |shape: &Shape| if let Shape::Path(path) = shape { Some(path.to_bez().ok()?.to_svg()) } else { None };
        let front = |glyph: &Arc<glyphcraft_engine::model::Glyph>| (glyph.name.clone(), glyph.layers[0].shapes.iter().filter_map(svg).collect());
        s.font().unwrap().glyphs.iter().map(front).filter(|(name, paths): &(String, Vec<String>)| name != ".notdef" && !paths.is_empty()).collect()
    };
    for kind in ["print", "handwriting"] {
        let dir = temp_dir("traced-work").join(format!("the-same-{kind}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = printed(&dir, 235);
        let mut s = Session::with_document();
        run(&mut s, "file.tracePages", json!({"files": [&file], "kind": kind, "text": "hund nud hun\nnudn hud dun", "drawings": 3}));
        let was = outlines(&s);
        assert!(was.len() >= 4, "{kind}: {was:?}");
        let glyphs: Vec<&String> = was.iter().map(|(name, _)| name).collect();
        let again = json!({"glyphs": glyphs, "keptNumbers": true, "existing": "replace"});
        s.doc_mut().unwrap().set_ext(traced_letter::Shared(Arc::default()));
        for from in ["the file", "what was read before"] {
            let answer = run(&mut s, "glyph.autotraceImage", again.clone());
            assert_eq!(answer["skipped"], json!([]), "{kind}, from {from}");
            assert_eq!(outlines(&s), was, "{kind}, from {from}");
        }
        // What was read before no longer counts when the file is another one.
        std::fs::write(&file, to_png(&Rgba8 { width: 20, height: 20, pixels: vec![255; 1600] }).unwrap()).unwrap();
        let blank = s.execute("glyph.autotraceImage", &again);
        assert!(blank.as_ref().map_or(true, |answer| answer["skipped"].as_array().unwrap().len() == was.len()), "{kind}: {blank:?}");
    }
}

/// Turns red when a text that somebody else wrote or that was cut short keeps a font from opening, or is dropped without a word.
#[test]
fn damaged_work_in_another_format_is_left_out_and_told() {
    use glyphcraft_engine_base::kept_pages::KEY;
    for text in ["[{\"file\":\"page.png\"", "{}", "[7]", "[{\"file\":\"p.png\",\"glyphs\":{},\"work\":{\"kind\":\"print\",\"script\":\"\"}}]"] {
        let mut font = Font::new("Damaged");
        let value = glyphcraft_engine::model::plist::Value::String(text.into());
        Arc::make_mut(&mut font.info).user_data.0.insert(KEY, value);
        let mut warnings = Vec::new();
        glyphcraft_engine_base::kept_pages::read_in(&mut font, &mut warnings);
        assert_eq!(warnings.len(), 1, "{text}");
        assert!(font.info.user_data.get(KEY).is_none(), "{text}");
    }
}

/// Turns red when letters that are added again leave the older work in the font, also where the font keeps all its glyphs.
#[test]
fn adding_again_keeps_the_later_work() {
    let dir = temp_dir("traced-work").join("again");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (mut params, _) = with_work(&dir);
    let mut s = Session::with_document();
    run(&mut s, "glyph.addTraced", params.clone());
    params["pages"][0]["work"]["lines"][0]["typed"] = json!("other");
    run(&mut s, "glyph.addTraced", params);
    assert_eq!(traced_page(&mut s, "a")["work"]["lines"][0]["typed"], "other");
    assert_eq!(s.font().unwrap().scans.len(), 1);
}

/// What was typed on the page behind a glyph.
fn typed(s: &mut Session, glyph: &str) -> Value {
    traced_page(s, glyph)["work"]["lines"][0]["typed"].clone()
}

/// If this breaks, corrections of a page that gets no new letter, or that is straightened anew, are gone after Add, or older letters go
/// on with the older work.
#[test]
fn the_later_work_of_every_page_is_kept_after_opening() {
    for file in ["Later.glyphcraft", "Later.glyphs", "Later.ufo"] {
        let dir = temp_dir("traced-work").join(format!("later-{}", file.replace('.', "-")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("second")).unwrap();
        // Two pages of one name in two folders, a letter on each.
        let (mut params, _) = with_work(&dir);
        let (second, _) = with_work(&dir.join("second"));
        let (mut page, mut letter) = (second["pages"][0].clone(), params["drawings"][0].clone());
        page["work"]["lines"][0]["typed"] = json!("second");
        letter["name"] = json!("b");
        letter["scan"]["page"] = json!(1);
        params["pages"].as_array_mut().unwrap().push(page);
        params["drawings"].as_array_mut().unwrap().push(letter);
        let mut s = Session::with_document();
        run(&mut s, "glyph.addTraced", params.clone());
        assert_eq!((typed(&mut s, "a"), typed(&mut s, "b")), (json!("a \"b\" ü"), json!("second")), "{file}");
        run(&mut s, "file.saveAs", json!({"path": dir.join(file)}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": dir.join(file)}));
        // Both are corrected, the first one is turned, and one letter of it is new.
        params["pages"][0]["work"]["lines"][0]["typed"] = json!("first, later");
        params["pages"][1]["work"]["lines"][0]["typed"] = json!("second, later");
        params["pages"][0]["adjustments"] = json!([{"kind": "straighten", "angle": 7.0}]);
        params["drawings"][0]["name"] = json!("c");
        params["drawings"].as_array_mut().unwrap().truncate(1);
        run(&mut s, "glyph.addTraced", params);
        run(&mut s, "file.save", json!({}));
        for opened in [false, true] {
            if opened {
                s = Session::new();
                run(&mut s, "file.open", json!({"path": dir.join(file)}));
            }
            let all = [typed(&mut s, "a"), typed(&mut s, "c"), typed(&mut s, "b")];
            assert_eq!(all, [json!("first, later"), json!("first, later"), json!("second, later")], "{file}, opened: {opened}");
        }
    }
}

/// Every file below `dir` with its bytes.
pub(crate) fn files_below(dir: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() { out.extend(files_below(&path)) } else { _ = out.insert(path.clone(), std::fs::read(&path).unwrap()) }
    }
    out
}

/// Turns red when a font with finished pictures is changed by opening and saving it alone, or when an adjustment made there later is put
/// into its pictures a second time by the next save.
#[test]
fn finished_pictures_stay_as_they_are_and_take_an_adjustment_once() {
    for file in ["Same.glyphs", "Same.ufo"] {
        let dir = temp_dir("traced-work").join(file.replace('.', "-"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (params, _) = with_work(&dir);
        let path = dir.join(file);
        let mut s = Session::with_document();
        run(&mut s, "glyph.addTraced", params);
        run(&mut s, "file.saveAs", json!({"path": path}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        assert!(!s.active().unwrap().modified(), "{file}: opening changes nothing");
        run(&mut s, "file.save", json!({}));
        let first = files_below(&dir);
        run(&mut s, "file.save", json!({"force": true}));
        assert!(files_below(&dir) == first, "{file}: a save without a change writes the same files");

        let layers = s.font().unwrap().glyph("a").unwrap().layers.clone();
        let layer = layers.iter().find(|l| l.info.image.is_some()).unwrap().id.clone();
        run(&mut s, "image.addAdjustment", json!({"glyph": "a", "layer": layer, "kind": "invert"}));
        assert_eq!(s.font().unwrap().scans.len(), 1, "{file}: it goes to the record of the page");
        run(&mut s, "file.save", json!({}));
        let pictures = |dir: &std::path::Path| {
            let all = files_below(dir).into_iter().filter(|(path, _)| path.extension().is_some_and(|kind| kind == "png"));
            all.collect::<std::collections::BTreeMap<_, _>>()
        };
        let inverted = pictures(&dir);
        assert!(!typed(&mut s, "a").is_null(), "{file}");
        run(&mut s, "file.save", json!({"force": true}));
        assert!(pictures(&dir) == inverted, "{file}: it is in the picture once");
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        assert!(s.font().unwrap().scans[0].adjustments.is_empty() && !typed(&mut s, "a").is_null(), "{file}");
    }
}

/// Two lines of letters of straight strokes, as a printed page.
fn printed(dir: &std::path::Path, paper: u8) -> std::path::PathBuf {
    printed_lines(dir, paper, ["hund nud hun", "nudn hud dun"])
}

fn printed_lines(dir: &std::path::Path, paper: u8, lines: [&str; 2]) -> std::path::PathBuf {
    let strokes = |c: char| -> Vec<[f64; 4]> {
        match c {
            'n' => vec![[0.0, 0.0, 1.0, 4.0], [3.0, 0.0, 4.0, 4.0], [0.0, 3.0, 4.0, 4.0]],
            'u' => vec![[0.0, 0.0, 1.0, 4.0], [3.0, 0.0, 4.0, 4.0], [0.0, 0.0, 4.0, 1.0]],
            'h' => vec![[0.0, 0.0, 1.0, 7.0], [3.0, 0.0, 4.0, 4.0], [0.0, 3.0, 4.0, 4.0]],
            'd' => vec![[3.0, 0.0, 4.0, 7.0], [0.0, 0.0, 1.0, 4.0], [0.0, 0.0, 4.0, 1.0], [0.0, 3.0, 4.0, 4.0]],
            'É' => vec![[0.0, 0.0, 1.0, 7.0], [0.0, 0.0, 4.0, 1.0], [0.0, 3.0, 3.0, 4.0], [0.0, 6.0, 4.0, 7.0], [1.5, 7.8, 2.8, 9.0]],
            '\'' => vec![[0.0, 5.0, 1.2, 7.0]],
            _ => Vec::new(),
        }
    };
    let mut boxes = Vec::new();
    for (row, line) in lines.iter().enumerate() {
        let (mut x, base) = (60.0, 110.0 + 100.0 * row as f64);
        for c in line.chars() {
            let own = strokes(c);
            x += if own.is_empty() { 21.0 } else { 0.0 };
            boxes.extend(own.iter().map(|b| [x + 7.0 * b[0], base - 7.0 * b[3], x + 7.0 * b[2], base - 7.0 * b[1]]));
            x += if own.is_empty() { 0.0 } else { 35.0 };
        }
    }
    let inked = |x: f64, y: f64| boxes.iter().any(|b| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y));
    let pixels = (0..280)
        .flat_map(|y| (0..560).map(move |x| (x, y)))
        .flat_map(|(x, y)| if inked(f64::from(x) + 0.5, f64::from(y) + 0.5) { [30, 30, 30, 255] } else { [paper, paper, paper, 255] });
    let file = dir.join("printed.png");
    std::fs::write(&file, to_png(&Rgba8 { width: 560, height: 280, pixels: pixels.collect() }).unwrap()).unwrap();
    file
}

/// If this breaks, an agent that traces a page again wipes out what a person typed and set on it.
#[test]
fn tracing_a_page_again_starts_from_what_was_done_on_it() {
    let dir = temp_dir("traced-work").join("again-by-command");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = printed(&dir, 235);
    let mut s = Session::with_document();
    let trace = |s: &mut Session, more: Value| {
        let mut params = json!({"files": [&file]});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        run(s, "file.tracePages", params)
    };
    let reply = trace(&mut s, json!({"text": "hund nud hun\nnudn hud dun", "corners": 52, "letters": [{"name": "n", "offset": 3}]}));
    assert!(reply["pages"][0].get("keptWork").is_none(), "{reply}");
    let was = traced_page(&mut s, "n")["work"].clone();
    assert_eq!((&was["lines"][1]["typed"], &was["outlines"]["all"]["corners"]), (&json!("nudn hud dun"), &json!(52.0)), "{was}");

    // Of another letter alone: nothing that was done on the page is lost.
    let reply = trace(&mut s, json!({"only": ["u"]}));
    assert_eq!(reply["pages"][0]["keptWork"], true, "{reply}");
    assert_eq!(traced_page(&mut s, "n")["work"], was);

    // What is given goes before what was kept.
    trace(&mut s, json!({"corners": 40}));
    let now = traced_page(&mut s, "n")["work"].clone();
    assert_eq!((&now["lines"], &now["outlines"]["all"]["corners"]), (&was["lines"], &json!(40.0)));

    let reply = trace(&mut s, json!({"fresh": true, "text": "hund nud hun\nnudn hud dun"}));
    assert!(reply["pages"][0].get("keptWork").is_none(), "{reply}");
    let fresh = traced_page(&mut s, "n")["work"].clone();
    assert_eq!(fresh["lines"], was["lines"]);
    assert!(fresh["outlines"].get("all").is_none_or(|all| all.get("corners").is_none()) && fresh["outlines"].get("own").is_none(), "{fresh}");
}

/// If this breaks, the next Add on a page from before deletes what was chosen and drawn for the letters of a line that had no text, or an
/// agent can't give that line its text without typing the whole page.
#[test]
fn what_was_done_in_a_line_without_text_stays_until_the_line_gets_one() {
    let dir = temp_dir("traced-work").join("line-without-text");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // High letters, too: their middles are far above the baseline.
    let (first, second) = ("hund nud hun", "Énd' hud Éu'");
    let file = printed_lines(&dir, 235, [first, second]);
    let mut s = Session::with_document();
    let e = s.execute("file.tracePages", &json!({"files": [&file]})).unwrap_err().to_string();
    assert!(e.contains("no line of the pages has a text") && e.contains("\"line\":2"), "{e}");
    run(&mut s, "file.tracePages", json!({"files": [&file], "text": format!("{first}\n{second}"), "drawings": 5}));
    let was = traced_page(&mut s, "n")["work"].clone();
    // As an earlier version left it: the second line has no text, and a letter in it has an outline of its own.
    let in_second = |at: &&Value| at["y"].as_f64().unwrap() > 0.55;
    let letters = was["letters"].as_array().unwrap();
    let places = letters.iter().flat_map(|one| one["examples"].as_array().unwrap().iter().filter(in_second).map(|at| (one["name"].clone(), at)));
    let (name, at) = places.min_by(|a, b| a.1["y"].as_f64().unwrap().total_cmp(&b.1["y"].as_f64().unwrap())).unwrap();
    assert!(!name.as_str().unwrap().contains(char::is_alphabetic), "the quote is the highest: {name}");
    assert!(letters.iter().any(|one| one["name"] == "É" && one["examples"].as_array().unwrap().iter().any(|at| in_second(&at))), "{was}");
    let mut old = was.clone();
    old["lines"].as_array_mut().unwrap().truncate(1);
    old["script"] = json!("latin");
    old["outlines"]["own"] = json!([{"name": name, "example": at, "numbers": {"offset": 5.0}}]);
    let drawing = json!({"name": "z", "outline": "M0 0L90 0L90 90Z"});
    run(&mut s, "glyph.addTraced", json!({"drawings": [drawing], "pages": [{"file": &file, "page": 1, "work": &old}]}));
    assert_eq!(traced_page(&mut s, "n")["work"], old);

    let reply = run(&mut s, "file.tracePages", json!({"files": [&file]}));
    assert_eq!(reply["pages"][0]["untyped"][0]["line"], 2, "{reply}");
    let now = traced_page(&mut s, "n")["work"].clone();
    assert_eq!((&now["letters"], &now["outlines"]["own"]), (&old["letters"], &old["outlines"]["own"]));

    let before = s.font().unwrap().clone();
    assert!(s.execute("file.tracePages", &json!({"files": [&file], "lines": [{"line": 3, "text": "nud"}]})).is_err());
    assert_eq!(s.font().unwrap(), &before);
    let reply = run(&mut s, "file.tracePages", json!({"files": [&file], "lines": [{"line": 2, "text": second}]}));
    assert!(reply["pages"][0].get("untyped").is_none(), "{reply}");
    let now = traced_page(&mut s, "n")["work"].clone();
    assert_eq!((&now["letters"], &now["outlines"]["own"]), (&was["letters"], &old["outlines"]["own"]));
    assert_eq!([0, 1].map(|line| &now["lines"][line]["typed"]), [first, second]);
}

/// If this breaks, tracing two pages again puts the alternates of a letter in the place of one another.
#[test]
fn examples_from_two_pages_keep_their_order_whichever_page_comes_first() {
    let dir = temp_dir("traced-work").join("order");
    let _ = std::fs::remove_dir_all(&dir);
    let files = [("first", 235), ("second", 230)].map(|(name, paper)| {
        std::fs::create_dir_all(dir.join(name)).unwrap();
        printed(&dir.join(name), paper)
    });
    let mut s = Session::with_document();
    let text = "hund nud hun\nnudn hud dun";
    run(&mut s, "file.tracePages", json!({"files": files, "text": [text, text], "drawings": 5}));
    let works = |s: &Session| {
        let mut all: Vec<_> = s.font().unwrap().scans.iter().map(|page| (page.file.clone(), page.work.clone().unwrap())).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    };
    let was = works(&s);
    assert_eq!(was.len(), 2);
    assert!(was.iter().any(|(_, work)| work.letters.iter().any(|one| !one.nth.is_empty())), "{was:?}");
    let [first, second] = files;
    run(&mut s, "file.tracePages", json!({"files": [second, first], "existing": "replace"}));
    assert_eq!(works(&s), was);
}

/// If this breaks, the work on a page that Git left with the marks of a conflict is deleted by the next save.
#[test]
fn a_file_of_work_that_cannot_be_read_is_still_there_after_a_save() {
    let dir = temp_dir("traced-work").join("conflict");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (params, _) = with_work(&dir);
    let mut s = Session::with_document();
    run(&mut s, "glyph.addTraced", params.clone());
    let path = dir.join("Conflict.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path, "format": "glyphcraftfolder"}));
    let files = || files_below(&path.join("scans"));
    let (file, text) = files().pop_first().unwrap();
    let damaged = [b"<<<<<<< HEAD\n".as_slice(), &text].concat();
    std::fs::write(&file, &damaged).unwrap();

    let mut s = Session::new();
    let reply = run(&mut s, "file.open", json!({"path": path}));
    let name = file.file_name().unwrap().to_str().unwrap();
    assert!(reply["warnings"].to_string().contains(name), "{reply}");
    run(&mut s, "glyph.addTraced", params);
    run(&mut s, "file.save", json!({}));
    let after = files();
    assert_eq!(after.get(&file), Some(&damaged));
    assert_eq!(after.len(), 2, "the new work has a file of its own: {:?}", after.keys());
}

/// If this breaks, a number too large in the work on a page keeps a whole font from opening.
#[test]
fn a_font_opens_whatever_stands_in_its_work() {
    let dir = temp_dir("traced-work").join("too-large");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (params, _) = with_work(&dir);
    let mut s = Session::with_document();
    run(&mut s, "glyph.addTraced", params);
    let path = dir.join("TooLarge.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path}));
    let text = std::fs::read_to_string(&path).unwrap();
    let at = text.find("\"threshold\"").unwrap();
    let (start, rest) = text.split_at(at);
    let end = rest.find([',', '}', '\n']).unwrap();
    std::fs::write(&path, format!("{start}\"threshold\": 1e999{}", &rest[end..])).unwrap();
    let mut s = Session::new();
    let reply = run(&mut s, "file.open", json!({"path": path}));
    assert!(s.font().unwrap().glyph("a").is_some());
    assert!(reply["warnings"].as_array().is_some_and(|warnings| !warnings.is_empty()), "{reply}");
}

/// If this breaks, a scan that a single file holds cannot be found again once the font was saved as `.glyphs` or UFO.
#[test]
fn a_scan_the_font_holds_lies_beside_the_file_of_another_format() {
    for file in ["Held.glyphs", "Held.ufo"] {
        let dir = temp_dir("traced-work").join(file.replace('.', "-"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("other")).unwrap();
        let (params, work) = with_work(&dir);
        let mut s = Session::with_document();
        run(&mut s, "glyph.addTraced", params);
        run(&mut s, "file.saveAs", json!({"path": dir.join("Held.glyphcraft")}));
        run(&mut s, "links.copyToFontFolder", json!({}));
        let scan = std::fs::read(dir.join("page.png")).unwrap();
        std::fs::remove_file(dir.join("page.png")).unwrap();
        let path = dir.join("other").join(file);
        run(&mut s, "file.saveAs", json!({"path": path}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        let page = traced_page(&mut s, "a");
        assert_eq!((&page["work"], &page["exists"]), (&work, &json!(true)), "{file}: {page}");
        let beside = files_below(&dir.join("other/Held images"));
        assert!(beside.values().any(|bytes| *bytes == scan), "{file}: {:?}", beside.keys());
    }
}

/// Two pages that were read together, with a letter on the first alone, and the work on the second.
fn together(dir: &std::path::Path) -> (Value, Value) {
    let (mut params, mut second) = with_work(dir);
    std::fs::copy(dir.join("page.png"), dir.join("second.png")).unwrap();
    second["lines"][0]["typed"] = json!("the second page");
    params["pages"].as_array_mut().unwrap().push(json!({"file": dir.join("second.png"), "work": second}));
    (params, second)
}

/// The work the font keeps on a page of the file whose path ends like this.
fn kept(s: &Session, file: &str) -> Option<Value> {
    let all = glyphcraft_engine_base::kept_pages::all(s.font().unwrap());
    all.into_iter().find(|(page, _)| page.file.ends_with(file)).map(|(page, _)| serde_json::to_value(&*page.work).unwrap())
}

/// If this breaks, everything that was typed and corrected on a page is gone when none of the examples chosen is on it, or Undo does not
/// bring it back after its last letter was deleted.
#[test]
fn the_work_on_a_page_without_a_letter_stays_with_the_pages_it_was_read_with() {
    for file in ["Rest.glyphcraft", "RestFolder.glyphcraft", "Rest.glyphs", "Rest.ufo"] {
        let dir = temp_dir("traced-work").join(file.replace('.', "-"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut params, second) = together(&dir);
        let mut s = Session::with_document();
        let reply = run(&mut s, "glyph.addTraced", params.clone());
        assert!(reply.get("workNotKept").is_none(), "{reply}");
        let format = if file.contains("Folder") { json!("glyphcraftfolder") } else { Value::Null };
        run(&mut s, "file.saveAs", json!({"path": dir.join(file), "format": format}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": dir.join(file)}));
        assert_eq!(kept(&s, "second.png").as_ref(), Some(&second), "{file}");

        // A letter on it comes and goes, then the last one of both pages.
        params["drawings"][0]["name"] = json!("b");
        params["drawings"][0]["scan"]["page"] = json!(1);
        run(&mut s, "glyph.addTraced", params);
        assert_eq!(traced_page(&mut s, "b")["work"], second, "{file}");
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["b"]}));
        assert_eq!(kept(&s, "second.png"), None, "{file}: it goes with its last letter");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(kept(&s, "second.png").as_ref(), Some(&second), "{file}: after Undo");
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["b"]}));
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["a"]}));
        assert!(s.font().unwrap().scans.is_empty(), "{file}");
    }
}

/// If this breaks, work on a page that the font cannot keep is lost without a word.
#[test]
fn work_that_no_letter_holds_is_told() {
    let dir = temp_dir("traced-work").join("told");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (mut params, _) = with_work(&dir);
    params["drawings"][0].as_object_mut().unwrap().remove("scan");
    let reply = run(&mut Session::with_document(), "glyph.addTraced", params);
    assert_eq!(reply["workNotKept"].as_array().map(Vec::len), Some(1), "{reply}");
}

/// If this breaks, work on a page that somebody else saved and that was accepted here is written over by the next save.
#[test]
fn accepted_work_of_another_program_stays_after_saving() {
    for file in ["Accepted.glyphs", "Accepted.ufo"] {
        let dir = temp_dir("traced-work").join(file.replace('.', "-"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut params, _) = together(&dir);
        let path = dir.join(file);
        let mut here = Session::with_document();
        run(&mut here, "glyph.addTraced", params.clone());
        run(&mut here, "file.saveAs", json!({"path": path}));

        let mut there = Session::new();
        run(&mut there, "file.open", json!({"path": path}));
        for page in 0..2 {
            params["pages"][page]["work"]["lines"][0]["typed"] = json!(format!("later {page}"));
        }
        params["drawings"][0]["name"] = json!("b");
        run(&mut there, "glyph.addTraced", params);
        run(&mut there, "file.save", json!({}));

        run(&mut here, "file.reviewExternalChanges", json!({"accept": "all"}));
        let all = |s: &mut Session| [typed(s, "a"), typed(s, "b"), kept(s, "second.png").unwrap()["lines"][0]["typed"].clone()];
        let later = [json!("later 0"), json!("later 0"), json!("later 1")];
        assert_eq!(all(&mut here), later, "{file}");
        run(&mut here, "file.save", json!({}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        assert_eq!(all(&mut s), later, "{file}, saved");
    }
}

/// If this breaks, a letter pasted from another font lies on the page of a letter that was there, or its scan is looked for in the wrong
/// folder.
#[test]
fn a_pasted_letter_keeps_its_own_page() {
    let dir = temp_dir("traced-work").join("pasted");
    let _ = std::fs::remove_dir_all(&dir);
    // Two scans of one name in two folders, each with a font beside it.
    let [mut here, mut there] = [("one", "a"), ("two", "b")].map(|(folder, name)| {
        let dir = dir.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut params, _) = with_work(&dir);
        params["drawings"][0]["name"] = json!(name);
        params["pages"][0]["work"]["lines"][0]["typed"] = json!(folder);
        let mut s = Session::with_document();
        let reply = run(&mut s, "glyph.addTraced", params);
        assert_eq!(reply["count"], 1, "{reply}");
        run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphs")}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": dir.join("Font.glyphs")}));
        s
    });
    let layer = |s: &Session, glyph: &str| {
        let font = s.font().unwrap();
        font.glyph(glyph).unwrap().layers.iter().find(|l| l.info.image.is_some()).map(|l| l.id.clone()).unwrap()
    };
    let from = layer(&there, "b");
    let copied = run(&mut there, "edit.copy", json!({"glyphs": ["b"]}))["json"].clone();
    let reply = run(&mut here, "edit.paste", json!({"json": copied}));
    let pasted = reply["glyphs"][0].as_str().unwrap();
    let of = |s: &mut Session, glyph: &str| {
        let page = traced_page(s, glyph);
        let file = std::fs::canonicalize(page["resolved"].as_str().unwrap()).unwrap();
        (page["work"]["lines"][0]["typed"].clone(), file)
    };
    let scan = |folder: &str| (json!(folder), std::fs::canonicalize(dir.join(folder).join("page.png")).unwrap());
    assert_eq!((of(&mut here, "a"), of(&mut here, pasted)), (scan("one"), scan("two")));

    let picture = run(&mut there, "edit.copy", json!({"glyph": "b", "layer": from, "image": true}))["json"].clone();
    let onto = layer(&here, "a");
    run(&mut here, "image.unlock", json!({"glyph": "a", "layer": onto}));
    run(&mut here, "edit.paste", json!({"glyph": "a", "layer": onto, "json": picture}));
    assert_eq!(of(&mut here, "a"), scan("two"), "the picture alone");
}

/// If this breaks, a page read as print loses what was chosen on it when it is read as handwriting with others.
#[test]
fn a_page_is_not_read_as_the_other_kind() {
    let dir = temp_dir("traced-work").join("kinds");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = printed(&dir, 235);
    let mut s = Session::with_document();
    run(&mut s, "file.tracePages", json!({"files": [file], "text": "hund nud hun\nnudn hud dun"}));
    let before = s.font().unwrap().clone();
    let e = s.execute("file.tracePages", &json!({"files": [file], "kind": "handwriting"})).unwrap_err();
    assert!(e.to_string().contains("printed.png was read as print: read it by itself"), "{e}");
    assert_eq!(s.font().unwrap(), &before);
}

/// If this breaks, tracing one of two pages again numbers its examples anew, and the next time both are open the alternates of a letter
/// change places.
#[test]
fn one_of_two_pages_keeps_the_numbers_of_its_examples() {
    let dir = temp_dir("traced-work").join("one-of-two");
    let _ = std::fs::remove_dir_all(&dir);
    let files = [("first", 235), ("second", 230)].map(|(name, paper)| {
        std::fs::create_dir_all(dir.join(name)).unwrap();
        printed(&dir.join(name), paper)
    });
    let mut s = Session::with_document();
    let text = "hund nud hun\nnudn hud dun";
    run(&mut s, "file.tracePages", json!({"files": files, "text": [text, text], "drawings": 5}));
    for (own, file) in files.iter().zip(["first/printed.png", "second/printed.png"]) {
        let was = kept(&s, file).unwrap();
        assert!(was["letters"].as_array().unwrap().iter().any(|one| one.get("nth").is_some()), "{was}");
        run(&mut s, "file.tracePages", json!({"files": [own], "existing": "replace"}));
        assert_eq!(kept(&s, file).unwrap()["letters"], was["letters"], "{file}");
    }
}
