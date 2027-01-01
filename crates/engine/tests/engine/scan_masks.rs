//! Scans behind letters: a mask is edited with the commands for outlines and never changes one, and a file that has no masks gets
//! the picture as it shows.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::model::{Image, Shape};
use glyphcraft_engine::{Session, command_specs};
use glyphcraft_imagery::{Rgba8, decode_rgba, to_png};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn folder(tag: &str) -> PathBuf {
    let dir = temp_dir("scan-masks").join(tag);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A page whose left half is 40 and whose right half is 200 of 255 bright.
fn page(dir: &Path, width: u32, height: u32) -> PathBuf {
    let pixel = |at: u32| if at % width < width / 2 { [40, 40, 40, 255] } else { [200, 200, 200, 255] };
    let file = dir.join("page.png");
    std::fs::write(&file, to_png(&Rgba8 { width, height, pixels: (0..width * height).flat_map(pixel).collect() }).unwrap()).unwrap();
    file
}

fn image(s: &Session, glyph: &str) -> Image {
    s.font().unwrap().glyph(glyph).unwrap().layers[0].info.image.clone().unwrap()
}

/// Everything of a glyph but its images, layer by layer.
fn letter(s: &Session, glyph: &str) -> Value {
    let mut glyph = s.font().unwrap().glyph(glyph).unwrap().clone();
    for layer in &mut glyph.layers {
        layer.images_mut().into_iter().for_each(|image| *image = Image::default());
    }
    serde_json::to_value(&glyph).unwrap()
}

/// Turns red when a command takes the mask for the outline, or writes the mask back into the outline: the letter changes while
/// one works on what of the scan shows.
#[test]
fn what_edits_a_mask_leaves_the_letter_as_it_is() {
    let dir = folder("edits");
    let scan = page(&dir, 1000, 1000);
    let takes_side = |id: &str| command_specs().iter().any(|spec| spec.id == id && spec.params.contains("side?"));
    // These work on both sides of a letter or in all masters.
    let other = |id: &str| ["Background", "AllMasters", "EveryMaster"].iter().any(|part| id.contains(part));
    let (mut wrong, mut edited) = (Vec::new(), 0);
    for (n, call) in super::undo_sweep::calls().iter().enumerate() {
        let (id, params) = &call.run;
        let Some(glyph) = params["glyph"].as_str().filter(|_| params.get("side").is_none() && params.get("glyphs").is_none()) else { continue };
        if !(id.starts_with("path.") || id.starts_with("node.") || id == "edit.delete") || other(id) || !takes_side(id) {
            continue;
        }
        if call.after.iter().any(|(_, params)| params.to_string().contains("$TMP")) {
            continue;
        }
        let mut s = Session::with_document();
        if call.after.iter().any(|(id, params)| s.execute(id, params).is_err()) {
            continue;
        }
        let has_image = s.font().unwrap().glyph(glyph).is_none_or(|glyph| glyph.layers.iter().any(|layer| layer.info.image.is_some()));
        if has_image {
            continue;
        }
        let layer = s.font().unwrap().glyph(glyph).unwrap().layers[0].id.clone();
        if params.get("layer").is_some_and(|other| *other != json!(layer)) {
            continue;
        }
        run(&mut s, "glyph.addImage", json!({ "files": [scan], "glyphs": [glyph] }));
        // The mask gets the paths of the letter, so that the call finds there what it names.
        let _ = s.edit("Mask", |font| {
            let layer = &mut font.glyphs.get_mut(glyph).unwrap().layers[0];
            let paths: Vec<Shape> = layer.shapes.iter().filter(|shape| matches!(shape, Shape::Path(_))).cloned().collect();
            layer.info.image.as_mut().unwrap().mask = Some(glyphcraft_engine::model::Mask::new(paths));
            Ok(())
        });
        let (before, was) = (letter(&s, glyph), s.font().unwrap().clone());
        let mut params = params.clone();
        params["side"] = json!("mask");
        let done = s.execute(id, &params).is_ok();
        if letter(&s, glyph) != before {
            wrong.push(format!("line {}, {id}", n + 1));
        }
        if done && *s.font().unwrap() != was {
            edited += 1;
            run(&mut s, "edit.undo", json!({}));
            if *s.font().unwrap() != was {
                wrong.push(format!("line {}, {id}: Undo does not give the mask back", n + 1));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(edited >= 20, "only {edited} calls changed a mask");
}

/// Turns red when a mask, its page's numbers or a glyph's own ones are lost in our own file, or when an edit of the mask ends up
/// in the letter on the way through the file.
#[test]
fn masks_and_adjustments_are_there_again_after_saving() {
    for format in ["glyphcraft", "glyphcraftfolder"] {
        let dir = folder(format);
        let scan = page(&dir, 400, 300);
        let mut s = Session::with_document();
        for glyph in ["a", "b"] {
            run(&mut s, "glyph.addImage", json!({ "files": [scan], "glyphs": [glyph] }));
        }
        run(&mut s, "image.addMask", json!({ "glyph": "a" }));
        run(
            &mut s,
            "path.addPath",
            json!({ "glyph": "a", "side": "mask", "nodes": [{ "x": 10, "y": 10 }, { "x": 90, "y": 15 }, { "x": 40, "y": 80 }] }),
        );
        let added = run(&mut s, "image.addAdjustment", json!({ "glyph": "a", "kind": "levels", "black": 20, "white": 70 }));
        run(&mut s, "image.addAdjustment", json!({ "glyph": "b", "kind": "straighten", "angle": 2.5, "tilt": [3, -4] }));
        run(&mut s, "image.setAdjustment", json!({ "glyph": "b", "adjustment": added["adjustment"], "black": 35, "onlyThis": true }));
        let described = |s: &mut Session| ["a", "b"].map(|glyph| run(s, "image.getInfo", json!({ "glyph": glyph }))["image"]["adjustments"].clone());
        let (numbers, letters, masks) = (described(&mut s), ["a", "b"].map(|g| letter(&s, g)), ["a", "b"].map(|g| image(&s, g).mask));
        assert_eq!((numbers[0][0]["black"].as_f64(), numbers[1][0]["black"].as_f64()), (Some(20.0), Some(35.0)), "{numbers:?}");
        assert_eq!(numbers[0].as_array().unwrap().len(), 2, "both lie on one page");

        let file = dir.join("Font.glyphcraft");
        run(&mut s, "file.saveAs", json!({ "path": file, "format": format }));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": file }));
        assert_eq!(described(&mut s), numbers, "{format}");
        assert_eq!(["a", "b"].map(|g| letter(&s, g)), letters, "{format}");
        assert_eq!(["a", "b"].map(|g| image(&s, g).mask), masks, "{format}");
    }
}

/// Turns red when a Glyphs file or a UFO shows the neighbors of a letter or the page as it was scanned, when the picture in it lies
/// elsewhere than the scan did, or when the open document loses its mask and its numbers to the save.
#[test]
fn a_file_without_masks_gets_the_picture_as_it_shows() {
    for (format, name) in [("glyphs", "Font.glyphs"), ("ufo", "Font.ufo")] {
        let dir = folder(format);
        let scan = page(&dir, 400, 300);
        let mut s = Session::with_document();
        run(&mut s, "glyph.addImage", json!({ "files": [scan], "glyphs": ["a"] }));
        // Over both halves of the page, and no rectangle.
        run(&mut s, "image.addMask", json!({ "glyph": "a" }));
        s.edit("Mask", |font| {
            let image = font.glyphs.get_mut("a").unwrap().layers[0].info.image.as_mut().unwrap().clone();
            let across = image.transform.affine() * glyphcraft_geom::Rect::new(100.0, 50.0, 300.0, 250.0).to_path(0.1);
            let corners: Vec<_> = across.elements().iter().filter_map(|el| el.end_point()).take(3).collect();
            let nodes = corners.iter().map(|p| glyphcraft_engine::model::Node::new(p.x, p.y, glyphcraft_engine::model::NodeKind::Line)).collect();
            let mask = glyphcraft_engine::model::Mask::new(vec![Shape::Path(glyphcraft_engine::model::Path::new(true, nodes))]);
            font.glyphs.get_mut("a").unwrap().layers[0].info.image.as_mut().unwrap().mask = Some(mask);
            Ok(())
        })
        .unwrap();
        run(&mut s, "image.addAdjustment", json!({ "glyph": "a", "kind": "levels", "black": 50, "white": 60 }));
        let (mask, scans) = (image(&s, "a").mask, s.font().unwrap().scans.clone());

        // In another folder than the scan is told from so far.
        run(&mut s, "file.saveAs", json!({ "path": dir.join("Own.glyphcraft") }));
        let file = dir.join("out").join(name);
        std::fs::create_dir_all(dir.join("out")).unwrap();
        run(&mut s, "file.saveAs", json!({ "path": file, "format": format }));
        let kept = image(&s, "a");
        assert_eq!((kept.mask, &s.font().unwrap().scans), (mask, &scans), "{format}: the open document goes on as it was");
        assert!(kept.path.unwrap().ends_with("page.png"), "{format}");

        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": file }));
        let image = image(&s, "a");
        assert!(image.mask.is_none() && image.crop.is_none() && s.font().unwrap().scans.is_empty(), "{format}");
        let info = run(&mut s, "image.getInfo", json!({ "glyph": "a" }));
        let picture = decode_rgba(&std::fs::read(info["image"]["file"].as_str().unwrap()).unwrap(), 1 << 20).unwrap();
        // The mask is half of the 200 × 200 pixels around it.
        assert_eq!((picture.width, picture.height), (200, 200), "{format}");
        let at = |x: u32, y: u32| <[u8; 4]>::try_from(&picture.pixels[((y * 200 + x) * 4) as usize..][..4]).unwrap();
        let seen: Vec<[u8; 4]> = [(80, 20), (80, 180), (120, 20), (120, 180)].map(|(x, y)| at(x, y)).into_iter().filter(|p| p[3] == 255).collect();
        assert!(seen.contains(&[0, 0, 0, 255]) && seen.contains(&[255, 255, 255, 255]), "{format}: dark became black, pale white: {seen:?}");
        assert!([(10, 10), (190, 10), (10, 190), (190, 190)].iter().any(|(x, y)| at(*x, *y)[3] == 0), "{format}: nothing was masked");
    }
}
