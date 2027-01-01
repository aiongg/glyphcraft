//! Scans behind letters: a mask is edited with the commands for outlines and never changes one, and a file that has no masks gets
//! the picture as it shows.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::model::{Glyph, Image, Shape};
use glyphcraft_engine::save_beside::SaveRun;
use glyphcraft_engine::{Session, command_specs};
use glyphcraft_geom::Shape as _;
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
    let mut glyph = Glyph::clone(s.font().unwrap().glyph(glyph).unwrap());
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

/// A mask of three corners on the image of `glyph`, and Levels for its page.
fn masked(s: &mut Session, scan: &Path, glyph: &str, black: u32) {
    run(s, "glyph.addImage", json!({ "files": [scan], "glyphs": [glyph] }));
    run(s, "image.addMask", json!({ "glyph": glyph }));
    run(s, "path.addPath", json!({ "glyph": glyph, "side": "mask", "nodes": [{ "x": 10, "y": 10 }, { "x": 400, "y": 15 }, { "x": 40, "y": 500 }] }));
    run(s, "edit.delete", json!({ "glyph": glyph, "side": "mask", "shapes": [0] }));
    run(s, "image.addAdjustment", json!({ "glyph": glyph, "kind": "levels", "black": black, "white": 90 }));
}

/// Turns red when a save into a layer of a UFO takes the masks and the adjustments out of the open document, or writes the scan as it
/// is into that layer, or takes the picture the default layer names.
#[test]
fn a_save_into_a_layer_leaves_the_masks_of_the_document() {
    let dir = folder("layer");
    let scan = page(&dir, 400, 300);
    let file = dir.join("Font.ufo");
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({ "path": file, "format": "ufo" }));
    run(&mut s, "file.open", json!({ "path": file }));
    masked(&mut s, &scan, "a", 20);
    // The default layer has a finished picture of its own by then, which stays.
    run(&mut s, "file.save", json!({}));
    let id = run(&mut s, "image.getInfo", json!({ "glyph": "a" }))["image"]["adjustments"][0]["id"].clone();
    run(&mut s, "image.setAdjustment", json!({ "glyph": "a", "adjustment": id, "black": 60 }));
    let (was, scans) = (image(&s, "a"), s.font().unwrap().scans.clone());
    run(&mut s, "file.save", json!({ "layer": "drawn" }));
    assert_eq!((image(&s, "a").mask, &s.font().unwrap().scans), (was.mask, &scans));

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": file }));
    let font = s.font().unwrap();
    let path = |layer: &glyphcraft_engine::model::Layer| layer.info.image.as_ref().unwrap().path.clone().unwrap();
    let layers = &font.glyph("a").unwrap().layers;
    let (plain, drawn) = (path(&layers[0]), path(layers.iter().find(|layer| layer.id.ends_with("#drawn")).unwrap()));
    assert!(plain != drawn && !drawn.contains("page"), "the layer has a finished picture of its own, not {drawn}");
    for name in [plain, drawn] {
        assert!(file.join("images").join(&name).is_file(), "{name} is there");
    }
}

/// Turns red when a picture that is exported shows more than it did before its layer became one for pictures, or when a mask such a
/// layer cannot have is dropped without a word.
#[test]
fn a_mask_becomes_the_crop_of_an_exported_picture_or_is_refused() {
    let dir = folder("exported");
    let scan = page(&dir, 400, 300);
    let mut s = Session::with_document();
    run(&mut s, "glyph.addImage", json!({ "files": [scan], "glyphs": ["a"] }));
    run(&mut s, "image.setCrop", json!({ "glyph": "a", "rect": [100, 50, 200, 200] }));
    assert!(image(&s, "a").mask.is_some());
    let exported = |s: &mut Session, on: bool| {
        s.edit("Kind of Layer", |font| {
            font.glyphs.get_mut("a").unwrap().layers[0].info.attrs.svg = on;
            Ok(())
        })
    };
    exported(&mut s, true).unwrap();
    let now = image(&s, "a");
    assert_eq!((now.crop, now.mask), (Some([100.0, 50.0, 200.0, 200.0]), None));
    exported(&mut s, false).unwrap();
    let now = image(&s, "a");
    assert!(now.crop.is_none() && now.mask.is_some());

    run(&mut s, "path.addPath", json!({ "glyph": "a", "side": "mask", "nodes": [{ "x": 10, "y": 10 }, { "x": 90, "y": 15 }, { "x": 40, "y": 80 }] }));
    let was = s.font().unwrap().clone();
    assert!(exported(&mut s, true).is_err());
    assert_eq!(*s.font().unwrap(), was);
}

/// Turns red when a save deletes a picture that another font beside it names, or when Revert to Saved gives a letter the finished
/// picture in place of its scan, its mask and the numbers of its page.
#[test]
fn a_second_save_keeps_the_pictures_of_others_and_revert_the_masks() {
    let dir = folder("second");
    let scan = page(&dir, 400, 300);
    let mut s = Session::with_document();
    masked(&mut s, &scan, "a", 20);
    let (first, second) = (dir.join("Font.glyphs"), dir.join("Font.glyphspackage"));
    run(&mut s, "file.saveAs", json!({ "path": first, "format": "glyphs" }));
    run(&mut s, "file.saveAs", json!({ "path": second, "format": "glyphspackage" }));
    let id = run(&mut s, "image.getInfo", json!({ "glyph": "a" }))["image"]["adjustments"][0]["id"].clone();
    run(&mut s, "image.setAdjustment", json!({ "glyph": "a", "adjustment": id, "black": 50 }));
    run(&mut s, "file.save", json!({}));
    let (saved, scans) = (image(&s, "a"), s.font().unwrap().scans.clone());

    let mut other = Session::new();
    run(&mut other, "file.open", json!({ "path": first }));
    let info = run(&mut other, "image.getInfo", json!({ "glyph": "a" }));
    assert!(Path::new(info["image"]["file"].as_str().unwrap()).is_file(), "the picture of the first file is there");

    run(&mut s, "image.deleteMask", json!({ "glyph": "a" }));
    run(&mut s, "image.setAdjustment", json!({ "glyph": "a", "adjustment": id, "black": 60 }));
    run(&mut s, "file.revertToSaved", json!({}));
    assert_eq!((image(&s, "a"), &s.font().unwrap().scans), (saved, &scans));
}

/// Turns red when a letter that was the last one on its page comes back without the adjustments of the page, or cannot come back
/// because another page was adjusted since.
#[test]
fn a_letter_that_comes_back_brings_its_page() {
    let dir = folder("back");
    let scan = page(&dir, 400, 300);
    std::fs::create_dir_all(dir.join("other")).unwrap();
    let other = page(&dir.join("other"), 200, 100);
    let mut s = Session::with_document();
    masked(&mut s, &scan, "a", 20);
    masked(&mut s, &other, "b", 30);
    run(&mut s, "file.saveAs", json!({ "path": dir.join("Font.glyphcraft") }));
    let of = |s: &Session| {
        let (image, font) = (image(s, "a"), s.font().unwrap());
        let page = font.scan_of(&image).cloned().expect("the page is there");
        (image, page)
    };
    let was = of(&s);

    run(&mut s, "edit.delete", json!({ "glyph": "a", "image": true }));
    assert_eq!(s.font().unwrap().scans.len(), 1, "a page without letters is forgotten");
    run(&mut s, "file.revertGlyph", json!({ "glyphs": ["a"] }));
    assert_eq!(of(&s), was);

    run(&mut s, "edit.delete", json!({ "glyph": "a", "image": true }));
    run(&mut s, "image.addAdjustment", json!({ "glyph": "b", "kind": "invert" }));
    run(&mut s, "edit.undo", json!({ "glyph": "a" }));
    assert_eq!(of(&s), was);
    assert_eq!(s.font().unwrap().adjustments_of(&image(&s, "b")).len(), 2, "what was done to the other page stays");
    run(&mut s, "edit.redo", json!({ "glyph": "a" }));
    assert_eq!(s.font().unwrap().scans.len(), 1);
}

/// Turns red when Redo of a letter that left its page is refused, or takes the page from a letter that came onto it, because the page
/// was changed since.
#[test]
fn redo_of_a_letter_leaves_the_page_to_the_others() {
    let dir = folder("redo");
    let scan = page(&dir, 400, 300);
    let mut s = Session::with_document();
    masked(&mut s, &scan, "a", 20);
    run(&mut s, "edit.delete", json!({ "glyph": "a", "image": true }));
    run(&mut s, "edit.undo", json!({ "glyph": "a" }));
    run(&mut s, "glyph.addImage", json!({ "files": [scan], "glyphs": ["b"] }));
    let id = run(&mut s, "image.getInfo", json!({ "glyph": "b" }))["image"]["adjustments"][0]["id"].clone();
    run(&mut s, "image.setAdjustment", json!({ "glyph": "b", "adjustment": id, "black": 60 }));
    run(&mut s, "edit.redo", json!({ "glyph": "a" }));
    assert!(s.font().unwrap().glyph("a").unwrap().layers[0].info.image.is_none());
    let info = run(&mut s, "image.getInfo", json!({ "glyph": "b" }));
    assert_eq!(info["image"]["adjustments"][0]["black"].as_f64(), Some(60.0), "{info}");
}

/// Turns red when a second save takes a scan that cannot be decoded for the finished picture of the save before.
#[test]
fn a_scan_that_cannot_be_drawn_stays_the_scan() {
    for (format, name) in [("glyphs", "Font.glyphs"), ("ufo", "Font.ufo")] {
        let dir = folder(&format!("broken-{format}"));
        let scan = page(&dir, 400, 300);
        let mut s = Session::with_document();
        masked(&mut s, &scan, "a", 20);
        // The head is whole, the pixels are not there.
        let bytes = std::fs::read(&scan).unwrap();
        std::fs::write(&scan, &bytes[..60]).unwrap();
        let file = dir.join(name);
        run(&mut s, "file.saveAs", json!({ "path": file, "format": format }));
        run(&mut s, "path.addPath", json!({ "glyph": "a", "nodes": [{ "x": 10, "y": 10 }, { "x": 400, "y": 15 }, { "x": 40, "y": 500 }] }));
        let saved = run(&mut s, "file.save", json!({}));
        assert!(!saved["losses"].to_string().contains("last save"), "{format}: {}", saved["losses"]);
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": file }));
        let path = image(&s, "a").path.unwrap();
        assert!(path.ends_with("page.png"), "{format}: {path}");
    }
}

/// Turns red when a save names the bare scan, which is not there, where the save before made a good picture.
#[test]
fn a_save_without_the_scan_keeps_the_finished_picture() {
    for (format, name) in [("glyphs", "Font.glyphs"), ("ufo", "Font.ufo")] {
        let dir = folder(&format!("gone-{format}"));
        let scan = page(&dir, 400, 300);
        let file = dir.join("out").join(name);
        std::fs::create_dir_all(dir.join("out")).unwrap();
        let mut s = Session::with_document();
        masked(&mut s, &scan, "a", 20);
        run(&mut s, "file.saveAs", json!({ "path": file, "format": format }));
        let picture = || {
            let mut s = Session::new();
            run(&mut s, "file.open", json!({ "path": file }));
            let info = run(&mut s, "image.getInfo", json!({ "glyph": "a" }));
            let bytes = std::fs::read(info["image"]["file"].as_str().unwrap()).unwrap();
            (bytes, image(&s, "a").transform)
        };
        let (was, mask) = (picture(), image(&s, "a").mask);
        std::fs::rename(&scan, dir.join("moved.png")).unwrap();
        run(&mut s, "path.addPath", json!({ "glyph": "a", "nodes": [{ "x": 10, "y": 10 }, { "x": 400, "y": 15 }, { "x": 40, "y": 500 }] }));
        let saved = run(&mut s, "file.save", json!({}));
        assert!(saved["losses"].to_string().contains("missing"), "{format}: {}", saved["losses"]);
        assert!(picture() == was, "{format}: the picture of the first save");
        assert_eq!(image(&s, "a").mask, mask, "{format}");
    }
}

/// Turns red when a font changed while it is saved takes the masks it has by then, or none, for those of the saved font, or goes by
/// the pictures of a file that is not its own.
#[test]
fn a_save_beside_a_change_goes_by_the_font_that_was_written() {
    let dir = folder("beside");
    let scan = page(&dir, 400, 300);
    let mut s = Session::with_document();
    masked(&mut s, &scan, "a", 20);
    run(&mut s, "file.saveAs", json!({ "path": dir.join("Font.glyphs"), "format": "glyphs" }));
    let id = run(&mut s, "image.getInfo", json!({ "glyph": "a" }))["image"]["adjustments"][0]["id"].clone();
    let whole = |s: &Session| {
        let whole = s.active().unwrap().saved_whole();
        (whole.glyph("a").unwrap().layers[0].info.image.clone().unwrap(), whole.scans.clone())
    };
    let beside = |s: &mut Session, command: &str, params: Value, black: u32| {
        run(s, "image.setAdjustment", json!({ "glyph": "a", "adjustment": id, "black": black }));
        let written = (image(s, "a"), s.font().unwrap().scans.clone());
        let job = s.begin_save(command, &params).unwrap();
        run(s, "image.deleteMask", json!({ "glyph": "a" }));
        let SaveRun::Ended(ended) = std::thread::spawn(move || job.run()).join().unwrap() else { panic!("nothing is asked") };
        (written, s.end_save(*ended))
    };

    let (written, saved) = beside(&mut s, "file.save", json!({}), 50);
    saved.unwrap();
    assert!(written.0.mask.is_some() && image(&s, "a").mask.is_none());
    assert_eq!(whole(&s), written, "its own file");

    run(&mut s, "edit.undo", json!({}));
    for (file, format) in [("Other.glyphs", "glyphs"), ("Other.glyphcraft", "glyphcraft")] {
        let (_, refused) = beside(&mut s, "file.saveAs", json!({ "path": dir.join(file), "format": format }), 60);
        assert!(refused.is_err(), "{file}: the font was changed meanwhile");
        assert_eq!(whole(&s), written, "{file}");
        run(&mut s, "edit.undo", json!({ "steps": 2 }));
    }
}

/// Turns red when Save asks again about finished pictures the file has already, or says nothing of a letter that gets its first.
#[test]
fn save_asks_about_finished_pictures_once() {
    let dir = folder("asks");
    let scan = page(&dir, 400, 300);
    let mut s = Session::with_document();
    masked(&mut s, &scan, "a", 20);
    let asked = |s: &mut Session| {
        let asked = s.query("file.questions", &json!({ "command": "file.save", "params": {} })).unwrap();
        asked["questions"].as_array().unwrap().iter().flat_map(|q| q["losses"].as_array().unwrap().clone()).collect::<Vec<_>>()
    };
    for (file, format) in [("Font.glyphs", "glyphs"), ("Font.ufo", "ufo")] {
        run(&mut s, "file.saveAs", json!({ "path": dir.join(file), "format": format }));
        run(&mut s, "path.addPath", json!({ "glyph": "a", "nodes": [{ "x": 0, "y": 0 }, { "x": 90, "y": 0 }, { "x": 0, "y": 90 }] }));
        assert_eq!(asked(&mut s), Vec::<Value>::new(), "{file}: as in the file");
        masked(&mut s, &scan, "b", 30);
        assert_eq!(asked(&mut s).len(), 1, "{file}: another letter");
        run(&mut s, "edit.undo", json!({ "steps": 5 }));
    }
}
