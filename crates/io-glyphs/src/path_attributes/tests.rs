use glyphcraft_model::fc_keys::CONTOUR_NAME;
use glyphcraft_model::nib::{self, Nib, Tip};
use glyphcraft_model::{Background, Component, Dimension, Family, Font, Path, Shape, UserData};
use glyphcraft_plist::{Array, Dict, Value};

use super::{BACKGROUND_KEY, KEY};
use crate::{read_package_reporting, read_reporting, string, write, write_package};

/// A component between two paths, so that a path's place in the list is not its shape index, and
/// a background path.
fn font(version: u32) -> Font {
    let mut font = Font::new("Paths");
    font.source.glyphs_version = Some(version);
    {
        let mut a = font.glyph_mut("A").unwrap();
        let l = a.layers.get_mut(0).unwrap();
        let mut capped = Path::rect(0.0, 0.0, 100.0, 100.0);
        capped.info.attrs.line_cap_end = Some(4);
        capped.info.attrs.extra.insert(Family::Native, "lineCapAxis", string("y"));
        capped.extra.insert(Family::Native, CONTOUR_NAME, string("bowl"));
        let mut mask = Path::rect(50.0, 0.0, 150.0, 100.0);
        mask.info.attrs.mask = Some(2);
        if version < 4 {
            mask.info.attrs.extra.insert(Family::Native, "maskMode", string("intersect"));
        }
        let mut behind = Path::rect(0.0, 0.0, 10.0, 10.0);
        behind.extra.insert(Family::Native, CONTOUR_NAME, string("old"));
        l.shapes = vec![Shape::Path(capped), Shape::Component(Component::new("B", 0.0, 0.0)), Shape::Path(mask)];
        l.info.background = Some(Background { shapes: vec![Shape::Path(behind)], ..Default::default() });
    }
    font
}

/// Name, cap axis, mask mode and mask of a path.
type Said = (Option<String>, Option<String>, Option<u8>, bool);

/// What is said of the paths of `A`, then of its background.
fn said(font: &Font) -> Vec<Said> {
    let l = &font.glyph("A").unwrap().layers[0];
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string);
    l.shapes
        .iter()
        .chain(l.info.background.iter().flat_map(|b| b.shapes.iter()))
        .filter_map(|s| match s {
            Shape::Path(p) => Some((
                text(p.extra.get(Family::Native, CONTOUR_NAME)),
                text(p.info.attrs.extra.get(Family::Native, "lineCapAxis")),
                p.info.attrs.mask,
                p.info.attrs.extra.get(Family::Native, "maskMode").is_some(),
            )),
            _ => None,
        })
        .collect()
}

fn user_keys(font: &Font) -> Vec<String> {
    font.glyph("A").unwrap().layers[0].info.user_data.0.entries.iter().map(|(k, _)| k.as_str().to_string()).collect()
}

fn text(s: &str) -> Option<String> {
    Some(s.to_string())
}

#[test]
fn each_version_reads_back_what_it_keeps_and_writes_the_same_file() {
    let names = (text("bowl"), text("old"));
    for version in [2, 3, 4] {
        let written = write(&font(version)).unwrap();
        let (back, warnings) = read_reporting(&written).unwrap();
        assert!(warnings.is_empty(), "{version}: {warnings:?}");
        let expected = match version {
            // No path attributes at all.
            2 => vec![(names.0.clone(), None, None, false), (None, None, None, false), (names.1.clone(), None, None, false)],
            3 => vec![(names.0.clone(), text("y"), None, false), (None, None, Some(2), true), (names.1.clone(), None, None, false)],
            _ => vec![(names.0.clone(), text("y"), None, false), (None, None, Some(2), false), (names.1.clone(), None, None, false)],
        };
        assert_eq!(said(&back), expected, "{version}");
        assert!(user_keys(&back).is_empty(), "{version}: {:?}", user_keys(&back));
        assert_eq!(write(&back).unwrap(), written, "{version}");
    }
}

#[test]
fn a_package_keeps_them_too() {
    let files = write_package(&font(3)).unwrap();
    let (back, warnings) = read_package_reporting(&files).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(said(&back), said(&font(3)));
    assert!(user_keys(&back).is_empty());
}

#[test]
fn a_list_that_does_not_fit_stays_user_data_with_a_warning() {
    let empty = || Value::Dict(Dict::new());
    let mut unknown = Dict::new();
    unknown.insert("other", string("x"));
    // One path too many, an unknown key, not a list.
    for bad in [
        Value::Array(Array { items: vec![empty(), empty()], ..Default::default() }),
        Value::Array(Array { items: vec![Value::Dict(unknown)], ..Default::default() }),
        string("x"),
    ] {
        for key in [KEY, BACKGROUND_KEY] {
            let mut font = Font::new("Paths");
            font.source.glyphs_version = Some(3);
            {
                let mut a = font.glyph_mut("A").unwrap();
                let l = a.layers.get_mut(0).unwrap();
                l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0))];
                l.info.background = Some(Background { shapes: vec![Shape::Path(Path::rect(0.0, 0.0, 5.0, 5.0))], ..Default::default() });
                let mut u = Dict::new();
                u.insert(key, bad.clone());
                l.info.user_data = UserData(u);
            }
            let (back, warnings) = read_reporting(&write(&font).unwrap()).unwrap();
            assert_eq!(warnings.len(), 1, "{warnings:?}");
            assert!(warnings[0].contains(key) && warnings[0].contains("`A`"), "{warnings:?}");
            assert_eq!(user_keys(&back), [key]);
            assert_eq!(said(&back), said(&font));
        }
    }
}

#[test]
fn a_nib_comes_back_from_both_versions_and_one_without_it_writes_no_key() {
    for version in [3, 4] {
        for nib in [Nib { angle: -32.5, tip: Tip::Flat }, Nib { angle: 0.0, tip: Tip::Oval }, Nib::default()] {
            let mut font = font(version);
            if let Some(Shape::Path(path)) = font.glyph_mut("A").unwrap().layers[0].shapes.first_mut() {
                let attrs = &mut path.info.attrs;
                (attrs.stroke_width, attrs.stroke_height) = (Some(Dimension::Number(100.0)), Some(Dimension::Number(24.0)));
                nib::set(attrs, nib);
            }
            let written = write(&font).unwrap();
            let (back, warnings) = read_reporting(&written).unwrap();
            let Some(Shape::Path(path)) = back.glyph("A").unwrap().layers[0].shapes.first() else { panic!("no path") };
            assert_eq!((nib::stored(&path.info.attrs), warnings.len()), (nib, 0), "{version}: {warnings:?}");
            assert_eq!(written.contains("nibAngle") || written.contains("nibTip"), !nib.is_plain(), "{version}");
        }
    }
}
