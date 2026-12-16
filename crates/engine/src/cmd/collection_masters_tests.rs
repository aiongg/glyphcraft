#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::{Font, Path, Shape};

use super::{Member, merge};

/// A one-master font whose `A` is a rectangle `w` wide, named like a decompiled member.
fn face(style: &str, w: f64) -> Font {
    let mut f = Font::new("Fam");
    f.masters = std::sync::Arc::new(vec![glyphcraft_model::Master { id: "m01".into(), name: style.into(), ..Default::default() }]);
    // A new font already has an empty, encoded `A`.
    f.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(50.0, 0.0, w, 700.0))];
    f
}

fn member(face_no: u32, font: Font, weight: u16, width: u16) -> Member {
    Member { face: face_no, font, weight, width }
}

#[test]
fn two_faces_become_two_masters_on_a_weight_axis() {
    let (font, _) = merge(vec![member(0, face("Regular", 500.0), 400, 5), member(1, face("Bold", 560.0), 700, 5)]).unwrap();
    assert_eq!(font.masters.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect::<Vec<_>>(), [("m01", "Regular"), ("m02", "Bold")]);
    assert_eq!(font.axes.iter().map(|a| a.tag.as_str()).collect::<Vec<_>>(), ["wght"]);
    assert_eq!((font.masters[0].location.clone(), font.masters[1].location.clone()), (vec![400.0], vec![700.0]));
    let a = font.glyph("A").unwrap();
    assert!(a.layer("m01").is_some() && a.layer("m02").is_some());
}

#[test]
fn faces_that_cannot_interpolate_or_share_a_place_are_refused() {
    let mut other = face("Bold", 560.0);
    other.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes.clear();
    let err = merge(vec![member(0, face("Regular", 500.0), 400, 5), member(1, other, 700, 5)]).unwrap_err().to_string();
    assert!(err.contains("different outlines"), "{err}");
    let err = merge(vec![member(0, face("Regular", 500.0), 400, 5), member(1, face("Bold", 560.0), 400, 5)]).unwrap_err().to_string();
    assert!(err.contains("share a place"), "{err}");
}
