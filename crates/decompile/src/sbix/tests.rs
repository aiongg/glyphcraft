#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_color::layers::{ColorLayerKind, kind};
use glyphcraft_color::{AssetStore, MemoryAssets};
use glyphcraft_compile::{AssetsRef, Options, compile_ttf};
use glyphcraft_imagery::{Rgba8, to_png};
use glyphcraft_model::{Font, Image, Layer, Path, Shape, Transform};
use skrifa::raw::{FontRef, TableProvider};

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

fn options(assets: MemoryAssets) -> Options {
    Options { assets: AssetsRef(Some(Arc::new(assets))), ..Options::default() }
}

fn sbix_bytes(font: &[u8]) -> Vec<u8> {
    FontRef::new(font).unwrap().table_data(skrifa::raw::types::Tag::new(b"sbix")).unwrap().as_bytes().to_vec()
}

#[test]
fn two_iconlor_sizes_open_as_layers_and_export_the_same_table() {
    let mut f = Font::new("Bitmap Sans");
    let master = f.masters[0].id.clone();
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
    let mut assets = MemoryAssets::new();
    assets.insert("A 64.png", png(64, 64, 200));
    assets.insert("A 128.png", png(128, 96, 100));
    assets.insert("B 64.png", png(32, 32, 50));
    f.glyph_mut("A").unwrap().layers.push(icolor(&master, 64, "A 64.png", (50.0 * 15.625 / 15.625, -100.0)));
    f.glyph_mut("A").unwrap().layers.push(icolor(&master, 128, "A 128.png", (50.0, -100.0)));
    f.glyph_mut("B").unwrap().layers.push(icolor(&master, 64, "B 64.png", (0.0, 0.0)));
    let bytes = compile_ttf(&f, &options(assets)).unwrap().bytes;

    let d = crate::decompile(&bytes, None).unwrap();
    assert!(!d.warnings.iter().any(|w| w.contains("sbix")), "{:?}", d.warnings);
    d.font.check().unwrap();
    let a = d.font.glyph("A").unwrap();
    let mut layers: Vec<(u16, String)> = a
        .layers
        .iter()
        .filter_map(|l| match kind(l) {
            Some(ColorLayerKind::IColor(size)) => Some((size, l.info.image.as_ref().and_then(|i| i.path.clone()).unwrap())),
            _ => None,
        })
        .collect();
    layers.sort();
    let gid = d.font.glyphs.iter().position(|g| g.name == "A").unwrap();
    assert_eq!(layers, [(64, format!("Images/sbix-64-{gid}.png")), (128, format!("Images/sbix-128-{gid}.png"))]);
    assert_eq!(d.font.glyph("B").unwrap().layers.iter().filter(|l| kind(l).is_some()).count(), 1);
    assert_eq!(d.font.glyph("C").unwrap().layers.iter().filter(|l| kind(l).is_some()).count(), 0);
    let layer = a.layers.iter().find(|l| l.info.attrs.sbix_size == Some(64)).unwrap();
    assert_eq!(layer.width, a.layers[0].width, "an iColor layer has its master layer's width");
    let image = layer.info.image.as_ref().unwrap();
    let Transform::Decomposed { pos, scale, .. } = &image.transform else { panic!("decomposed") };
    assert_eq!((pos.0.round(), pos.1.round(), scale.0), (47.0, -94.0, 15.625), "3 and -6 pixels at 64 per 1000 units");
    assert_eq!(d.assets.read(image.path.as_deref().unwrap()).unwrap().as_ref(), png(64, 64, 200).as_slice(), "the image as stored");

    // Exported again, the table is the same.
    let again = compile_ttf(&d.font, &options(d.assets.clone())).unwrap().bytes;
    assert_eq!(sbix_bytes(&again), sbix_bytes(&bytes));
}

/// A glyph record of a strike: `(glyph, x, y, type, data)`.
type Record<'a> = (usize, i16, i16, &'a [u8; 4], Vec<u8>);

/// An `sbix` table: one strike per entry, each with its glyph records.
fn table(strikes: &[(u16, Vec<Record>)], num_glyphs: usize) -> Vec<u8> {
    let mut out = vec![0, 1, 0, 1];
    out.extend((strikes.len() as u32).to_be_bytes());
    let header = 8 + 4 * strikes.len();
    let mut body = Vec::new();
    for (ppem, records) in strikes {
        out.extend(((header + body.len()) as u32).to_be_bytes());
        let mut strike = Vec::new();
        strike.extend(ppem.to_be_bytes());
        strike.extend(72u16.to_be_bytes());
        let mut data = Vec::new();
        let start = 4 + 4 * (num_glyphs + 1);
        for gid in 0..=num_glyphs {
            strike.extend(((start + data.len()) as u32).to_be_bytes());
            if let Some((_, x, y, tag, bytes)) = records.iter().find(|r| r.0 == gid) {
                data.extend(x.to_be_bytes());
                data.extend(y.to_be_bytes());
                data.extend(*tag);
                data.extend(bytes);
            }
        }
        strike.extend(data);
        body.extend(strike);
    }
    out.extend(body);
    out
}

fn font_with(table: Vec<u8>) -> (Vec<u8>, usize) {
    let base = {
        let mut f = Font::new("Hand Made");
        f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        compile_ttf(&f, &Options::default()).unwrap().bytes
    };
    let a = crate::decompile(&base, None).unwrap().font.glyphs.iter().position(|g| g.name == "A").unwrap();
    let mut b = write_fonts::FontBuilder::new();
    b.add_raw(write_fonts::types::Tag::new(b"sbix"), table);
    b.copy_missing_tables(FontRef::new(&base).unwrap());
    (b.build(), a)
}

fn num_glyphs(base: &[u8]) -> usize {
    FontRef::new(base).unwrap().maxp().unwrap().num_glyphs() as usize
}

#[test]
fn dupe_records_share_an_image_and_other_graphic_types_are_reported() {
    let probe = font_with(table(&[], 0)).0;
    let n = num_glyphs(&probe);
    let a = font_with(table(&[], 0)).1;
    let (a, b, c) = (a, a + 1, a + 2);
    let image = png(8, 8, 9);
    let strike = vec![
        (a, 2, 3, b"png ", image.clone()),
        (b, -4, 5, b"dupe", (a as u16).to_be_bytes().to_vec()),
        (c, 0, 0, b"pdf ", b"%PDF-1.7".to_vec()),
        (c + 1, 0, 0, b"png ", b"not an image".to_vec()),
        (c + 2, 0, 0, b"dupe", 60000u16.to_be_bytes().to_vec()),
    ];
    let (bytes, _) = font_with(table(&[(32, strike)], n));
    let d = crate::decompile(&bytes, None).unwrap();
    let layer_of = |g: usize| {
        let name = &d.font.glyphs.as_arcs().get(g).unwrap().name;
        d.font.glyph(name).unwrap().layers.iter().find(|l| l.info.attrs.sbix_size == Some(32)).cloned()
    };
    let first = layer_of(a).unwrap();
    let second = layer_of(b).unwrap();
    let bytes_of = |l: &Layer| d.assets.read(l.info.image.as_ref().unwrap().path.as_deref().unwrap()).unwrap();
    assert_eq!(bytes_of(&first), bytes_of(&second), "the dupe takes the image of the glyph it names");
    let Transform::Decomposed { pos, .. } = &second.info.image.as_ref().unwrap().transform else { panic!() };
    assert_eq!((pos.0, pos.1), (-4.0 * 1000.0 / 32.0, 5.0 * 1000.0 / 32.0), "with its own origin offsets");
    assert!(layer_of(c).is_none() && layer_of(c + 1).is_none() && layer_of(c + 2).is_none());
    let text = d.warnings.join("\n");
    assert!(text.contains("`pdf` ×1"), "{text}");
    assert!(text.contains("2 glyph records could not be used"), "{text}");
}

#[test]
fn a_huge_strike_count_and_a_record_past_the_table_warn_and_do_not_panic() {
    // 65,535 strikes declared, offsets for none of them.
    let mut huge = vec![0, 1, 0, 1];
    huge.extend(65_535u32.to_be_bytes());
    let (bytes, _) = font_with(huge);
    let d = crate::decompile(&bytes, None).unwrap();
    let text = d.warnings.join("\n");
    assert!(text.contains("the `sbix` table has 65535 strikes; only the first 64 were read"), "{text}");
    assert!(text.contains("could not be read"), "{text}");

    // A glyph record whose offset lies past the end of the strike.
    let probe = font_with(table(&[], 0)).0;
    let n = num_glyphs(&probe);
    let mut t = table(&[(16, vec![(1, 0, 0, b"png ", png(4, 4, 1))])], n);
    let at = 8 + 4 + 4 + 4 * 2; // header, one offset, ppem and ppi, offsets of glyphs 0 and 1
    t[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    let (bytes, _) = font_with(t);
    let d = crate::decompile(&bytes, None).unwrap();
    assert!(d.warnings.iter().any(|w| w.contains("sbix") && w.contains("could not be")), "{:?}", d.warnings);
    d.font.check().unwrap();
}
