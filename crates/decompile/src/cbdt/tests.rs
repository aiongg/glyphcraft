#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_color::layers::{ColorLayerKind, kind};
use glyphcraft_color::{AssetStore, MemoryAssets};
use glyphcraft_compile::{AssetsRef, Options, compile_ttf};
use glyphcraft_imagery::{Rgba8, to_png};
use glyphcraft_model::{Font, Image, Layer, Path, Shape, Transform};
use skrifa::raw::FontRef;
use skrifa::raw::types::Tag;

fn png(width: u32, height: u32, value: u8) -> Vec<u8> {
    to_png(&Rgba8 { width, height, pixels: vec![value; (width * height * 4) as usize] }).unwrap()
}

fn icolor(master: &str, ppem: u16, path: &str, pos: (f64, f64)) -> Layer {
    let k = 1000.0 / f64::from(ppem);
    let mut l = Layer::new(master, 600.0);
    l.id = format!("{path} layer");
    l.info.attrs.sbix_size = Some(ppem);
    let transform = Transform::Decomposed { pos, scale: (k, k), angle: 0.0, slant: (0.0, 0.0) };
    l.info.image = Some(Image { path: Some(path.into()), transform, ..Image::default() });
    l
}

pub(crate) fn options(assets: MemoryAssets) -> Options {
    Options { assets: AssetsRef(Some(Arc::new(assets))), cbdt: true, ..Options::default() }
}

/// `font` with the tables named in `drop` removed and those in `add` set.
pub(crate) fn rebuilt(font: &[u8], drop: &[&[u8; 4]], add: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let source = FontRef::new(font).unwrap();
    let mut b = write_fonts::FontBuilder::new();
    for (tag, data) in add {
        b.add_raw(write_fonts::types::Tag::new(tag), data.clone());
    }
    for record in source.table_directory().table_records() {
        let tag = record.tag();
        let name = tag.to_be_bytes();
        if drop.iter().any(|t| **t == name) || add.iter().any(|(t, _)| **t == name) {
            continue;
        }
        b.add_raw(write_fonts::types::Tag::new(&name), source.table_data(tag).unwrap().as_bytes().to_vec());
    }
    b.build()
}

fn table(font: &[u8], tag: &[u8; 4]) -> Vec<u8> {
    FontRef::new(font).unwrap().table_data(Tag::new(tag)).unwrap().as_bytes().to_vec()
}

pub(crate) fn source() -> (Font, MemoryAssets) {
    let mut f = Font::new("Color Bitmap");
    let master = f.masters[0].id.clone();
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
    let mut assets = MemoryAssets::new();
    assets.insert("A 20.png", png(8, 12, 200));
    assets.insert("B 20.png", png(5, 5, 60));
    // Whole pixels at 20 per 1000 units: 50 units each.
    f.glyph_mut("A").unwrap().layers.push(icolor(&master, 20, "A 20.png", (100.0, -50.0)));
    f.glyph_mut("B").unwrap().layers.push(icolor(&master, 20, "B 20.png", (0.0, 0.0)));
    (f, assets)
}

#[test]
fn cbdt_strikes_open_as_icolor_layers_and_export_the_same_tables() {
    let (f, assets) = source();
    let both = compile_ttf(&f, &options(assets)).unwrap().bytes;
    let only = rebuilt(&both, &[b"sbix"], &[]);

    let d = crate::decompile(&only, None).unwrap();
    assert!(!d.warnings.iter().any(|w| w.contains("CBDT") || w.contains("CBLC")), "{:?}", d.warnings);
    d.font.check().unwrap();
    let layer = |name: &str| d.font.glyph(name).unwrap().layers.iter().find(|l| kind(l) == Some(ColorLayerKind::IColor(20))).cloned().unwrap();
    let a = layer("A");
    let image = a.info.image.as_ref().unwrap();
    let Transform::Decomposed { pos, scale, .. } = &image.transform else { panic!("decomposed") };
    assert_eq!((pos.0, pos.1, scale.0), (100.0, -50.0, 50.0));
    assert_eq!(d.assets.read(image.path.as_deref().unwrap()).unwrap().as_ref(), png(8, 12, 200).as_slice());
    assert_eq!(d.font.glyph("B").unwrap().layers.iter().filter(|l| kind(l).is_some()).count(), 1);

    // Exported again, the tables are the same.
    let again = compile_ttf(&d.font, &options(d.assets.clone())).unwrap().bytes;
    assert_eq!(table(&again, b"CBDT"), table(&only, b"CBDT"));
    assert_eq!(table(&again, b"CBLC"), table(&only, b"CBLC"));
}

#[test]
fn a_size_both_tables_hold_is_read_from_sbix_once() {
    let (f, assets) = source();
    let both = compile_ttf(&f, &options(assets)).unwrap().bytes;
    let d = crate::decompile(&both, None).unwrap();
    let count = |name: &str| d.font.glyph(name).unwrap().layers.iter().filter(|l| kind(l) == Some(ColorLayerKind::IColor(20))).count();
    assert_eq!((count("A"), count("B")), (1, 1));
    let text = d.warnings.join("\n");
    assert!(text.contains("the `CBDT` strike of 20 pixels per em is left out") && text.contains("`sbix` wins"), "{text}");
    assert!(d.assets.paths().all(|p| p.starts_with("Images/sbix-")), "{:?}", d.assets.paths().collect::<Vec<_>>());
}

/// `CBLC` and `CBDT` with one 20 pixel strike holding `glyph`'s image in format 18 (big metrics).
fn format_18(glyph: u16, image: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut record = vec![6u8, 4, 1, 8, 5, 0, 0, 0]; // height 6, width 4, bearing 1 and 8, advance 5
    record.extend((image.len() as u32).to_be_bytes());
    record.extend(image);
    let mut cbdt = vec![0, 3, 0, 0];
    cbdt.extend(&record);

    let mut cblc = vec![0, 3, 0, 0, 0, 0, 0, 1];
    cblc.extend(56u32.to_be_bytes()); // index subtable array offset
    cblc.extend(24u32.to_be_bytes()); // index tables size
    cblc.extend(1u32.to_be_bytes()); // number of index subtables
    cblc.extend(0u32.to_be_bytes()); // colour ref
    cblc.extend([0u8; 24]); // horizontal and vertical line metrics
    cblc.extend(glyph.to_be_bytes());
    cblc.extend(glyph.to_be_bytes());
    cblc.extend([20, 20, 32, 1]); // ppem x and y, bit depth, flags
    assert_eq!(cblc.len(), 56);
    cblc.extend(glyph.to_be_bytes()); // index subtable array: first and last glyph, offset
    cblc.extend(glyph.to_be_bytes());
    cblc.extend(8u32.to_be_bytes());
    cblc.extend(1u16.to_be_bytes()); // index format 1, image format 18, data offset in CBDT
    cblc.extend(18u16.to_be_bytes());
    cblc.extend(4u32.to_be_bytes());
    cblc.extend(0u32.to_be_bytes());
    cblc.extend((record.len() as u32).to_be_bytes());
    (cblc, cbdt)
}

fn base() -> (Vec<u8>, u16) {
    let mut f = Font::new("Plain");
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let a = crate::decompile(&bytes, None).unwrap().font.glyphs.iter().position(|g| g.name == "A").unwrap();
    (bytes, a as u16)
}

#[test]
fn format_18_images_are_read_and_a_cut_off_data_table_warns() {
    let (plain, a) = base();
    let image = png(4, 6, 90);
    let (cblc, cbdt) = format_18(a, &image);

    let font = rebuilt(&plain, &[], &[(b"CBLC", cblc.clone()), (b"CBDT", cbdt.clone())]);
    let d = crate::decompile(&font, None).unwrap();
    assert!(!d.warnings.iter().any(|w| w.contains("CBDT")), "{:?}", d.warnings);
    let layer = d.font.glyph("A").unwrap().layers.iter().find(|l| kind(l) == Some(ColorLayerKind::IColor(20))).cloned().unwrap();
    let Transform::Decomposed { pos, .. } = &layer.info.image.as_ref().unwrap().transform else { panic!("decomposed") };
    assert_eq!((pos.0, pos.1), (50.0, 100.0), "left 1 pixel; the top is 8 pixels up, so the bottom is 2");
    assert_eq!(d.assets.read(&format!("Images/cbdt-20-{a}.png")).unwrap().as_ref(), image.as_slice());

    let cut = rebuilt(&plain, &[], &[(b"CBLC", cblc), (b"CBDT", cbdt[..cbdt.len() - 10].to_vec())]);
    let d = crate::decompile(&cut, None).unwrap();
    let text = d.warnings.join("\n");
    assert!(text.contains("`CBDT` strike of 20 pixels per em: 1 glyph images could not be used"), "{text}");
    d.font.check().unwrap();
}
