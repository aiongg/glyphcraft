//! Bitmap strikes beside UFO sources (H9.strike.1): a UFO, UFOZ or designspace keeps them as
//! BDF files in its data folder and opens with the same strikes, and what another program did to
//! the files or glyphs is taken up or reported.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::io::{self, SaveFormat};
use glyphcraft_engine::model::strike::{BitmapReference, BitmapStrike, StrikeGlyph, StrikeProperty, StrikeValue};
use glyphcraft_engine::model::{Font, Glyph, Layer};

const DIR: &str = "data/com.glyphcraft.bitmapStrikes";

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ufo-strikes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A new font (which has `A`, coded) with `acute` (uncoded) and `Aacute` added, and with a black-and-white strike whose
/// `Aacute` is composite and states nothing BDF needs, and a grey one with everything stated.
fn font() -> Font {
    let mut font = Font::new("Strikes");
    let master = font.default_master().unwrap().id.clone();
    for (name, code) in [("acute", None), ("Aacute", Some(0xC1))] {
        let mut g = Glyph::new(name);
        g.unicodes.extend(code);
        g.layers.push(Layer::new(&master, 500.0));
        font.glyphs.push(g);
    }
    let bitmap = |name: &str, width: u16, data: Vec<u8>| {
        let mut g = StrikeGlyph::empty(name, 6);
        (g.width, g.height, g.data) = (width, u16::try_from(data.len()).unwrap(), data);
        g
    };
    let mut small = BitmapStrike::new(8, 1);
    small.ascent = 7;
    small.descent = 1;
    let mut composite = StrikeGlyph::empty("Aacute", 6);
    (composite.width, composite.height, composite.data) = (3, 3, vec![0, 0, 0]);
    composite.references = vec![BitmapReference { glyph: "A".into(), x: 0, y: 0 }, BitmapReference { glyph: "acute".into(), x: 1, y: 2 }];
    small.glyphs = vec![bitmap("A", 3, vec![0x40, 0xE0]), bitmap("acute", 2, vec![0x80]), composite];
    let mut grey = BitmapStrike::new(12, 4);
    grey.name = "-Test-Grey".into();
    grey.point_size = 9.0;
    grey.resolution = [96, 96];
    grey.properties = vec![StrikeProperty { name: "FOUNDRY".into(), value: StrikeValue::Text("Test".into()) }];
    let mut a = bitmap("A", 2, vec![0x5F, 0xA0]);
    (a.code, a.scalable_width, a.left, a.bottom) = (Some(65), Some(700), -1, -2);
    grey.glyphs = vec![a];
    font.bitmap_strikes = Arc::new(vec![small, grey]);
    font.check().unwrap();
    font
}

fn save(font: &Font, path: &Path, format: SaveFormat) {
    let saved = io::save(font, path, format).unwrap();
    assert!(!saved.losses.iter().any(|l| l.to_string().contains("bitmap strike")), "{:?}", saved.losses);
}

#[test]
fn a_ufo_a_ufoz_and_a_designspace_open_with_the_strikes_saved() {
    let dir = temp("round-trip");
    let font = font();
    for (file, format) in [("a.ufo", SaveFormat::Ufo), ("a.ufoz", SaveFormat::Ufoz), ("a.designspace", SaveFormat::Designspace)] {
        let path = dir.join(file);
        save(&font, &path, format);
        let (read, warnings) = io::open(&path, None).unwrap();
        assert_eq!(read.bitmap_strikes, font.bitmap_strikes, "{file}: {warnings:?}");
        assert!(!read.files.0.keys().any(|k| k.contains(DIR)), "{file}");
    }
    assert!(std::fs::read_to_string(dir.join("a.ufo").join(DIR).join("8.bdf")).unwrap().starts_with("STARTFONT 2.1"));
    assert!(dir.join("a.ufo").join(DIR).join("12@4.bdf").is_file());
}

#[test]
fn a_strike_removed_from_the_font_leaves_the_ufo() {
    let dir = temp("removed");
    let path = dir.join("a.ufo");
    let mut font = font();
    save(&font, &path, SaveFormat::Ufo);
    Arc::make_mut(&mut font.bitmap_strikes).pop();
    save(&font, &path, SaveFormat::Ufo);
    assert!(!path.join(DIR).join("12@4.bdf").exists() && !path.join(DIR).join("12@4.json").exists());
    assert_eq!(io::open(&path, None).unwrap().0.bitmap_strikes, font.bitmap_strikes);
}

#[test]
fn what_another_program_changed_is_taken_up_or_reported() {
    let dir = temp("other-program");
    let path = dir.join("a.ufo");
    save(&font(), &path, SaveFormat::Ufo);
    // A redrawn bitmap, a removed file and a bitmap for no glyph of the font.
    let bdf = path.join(DIR).join("8.bdf");
    let text = std::fs::read_to_string(&bdf).unwrap().replace("\n40\nE0\n", "\nA0\nE0\n").replace("STARTCHAR acute", "STARTCHAR grave");
    std::fs::write(&bdf, text).unwrap();
    std::fs::remove_file(path.join(DIR).join("12@4.bdf")).unwrap();

    let (read, warnings) = io::open(&path, None).unwrap();
    let [strike] = read.bitmap_strikes.as_slice() else { panic!("{warnings:?}") };
    assert_eq!(strike.glyph("A").unwrap().data, [0xA0, 0xE0]);
    assert!(strike.glyph("acute").is_none() && strike.glyph("Aacute").unwrap().references.is_empty());
    for said in ["composite bitmaps are now plain", "matches no glyph", "was removed"] {
        assert!(warnings.iter().any(|w| w.contains(said)), "{said}: {warnings:?}");
    }
}

#[test]
fn bitmaps_of_a_glyph_removed_from_the_ufo_are_dropped() {
    let dir = temp("glyph-removed");
    let path = dir.join("a.ufo");
    save(&font(), &path, SaveFormat::Ufo);
    let contents = path.join("glyphs").join("contents.plist");
    let text = std::fs::read_to_string(&contents).unwrap().replace("<key>acute</key>", "<key>grave</key>");
    std::fs::write(&contents, text).unwrap();
    let glif = path.join("glyphs").join("acute.glif");
    let text = std::fs::read_to_string(&glif).unwrap().replace("name=\"acute\"", "name=\"grave\"");
    std::fs::write(&glif, text).unwrap();

    let (read, warnings) = io::open(&path, None).unwrap();
    let small = &read.bitmap_strikes[0];
    assert!(small.glyph("acute").is_none());
    assert_eq!(small.glyph("Aacute").unwrap().references.len(), 1);
    assert!(warnings.iter().any(|w| w.contains("no longer has")), "{warnings:?}");
}

#[test]
fn a_file_that_is_no_bdf_is_reported_and_saved_back() {
    let dir = temp("unreadable");
    let path = dir.join("a.ufo");
    let mut font = font();
    font.bitmap_strikes = Arc::default();
    save(&font, &path, SaveFormat::Ufo);
    std::fs::create_dir_all(path.join(DIR)).unwrap();
    std::fs::write(path.join(DIR).join("9.bdf"), b"not a font").unwrap();
    let (read, warnings) = io::open(&path, None).unwrap();
    assert!(read.bitmap_strikes.is_empty() && warnings.iter().any(|w| w.contains("9")), "{warnings:?}");
    save(&read, &path, SaveFormat::Ufo);
    assert_eq!(std::fs::read(path.join(DIR).join("9.bdf")).unwrap(), b"not a font");
}

#[test]
fn a_record_that_does_not_read_is_reported_and_the_bdf_opens() {
    let dir = temp("bad-record");
    let path = dir.join("a.ufo");
    save(&font(), &path, SaveFormat::Ufo);
    std::fs::write(path.join(DIR).join("8.json"), b"{").unwrap();
    let (read, warnings) = io::open(&path, None).unwrap();
    assert_eq!(read.bitmap_strikes.len(), 2, "{warnings:?}");
    assert!(read.bitmap_strikes[0].glyph("Aacute").unwrap().references.is_empty());
    assert!(warnings.iter().any(|w| w.contains("8.json") && w.contains("composite bitmaps are plain")), "{warnings:?}");
}
