#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::{Font, Path, Shape};

use super::{MAX_FACES, Member, merge, open};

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
    assert_eq!(
        (font.masters[0].location.in_order(&font.axes).into_owned(), font.masters[1].location.in_order(&font.axes).into_owned()),
        (vec![400.0], vec![700.0])
    );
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

#[test]
fn a_member_keeps_its_stems_zones_and_parameters_as_a_master() {
    use glyphcraft_model::{AlignmentZone, StemDef};
    let with = |style: &str, w: f64, stem: f64, zone: f64| {
        let mut f = face(style, w);
        f.stems = vec![StemDef { name: "vStem0".into(), ..Default::default() }].into();
        let m = std::sync::Arc::make_mut(&mut f.masters).first_mut().unwrap();
        m.stem_values = glyphcraft_model::Keyed::as_read(vec![stem]);
        m.zones = vec![AlignmentZone { pos: 700.0, size: zone }];
        f
    };
    let regular = with("Regular", 500.0, 80.0, 10.0);
    let bold = with("Bold", 560.0, 140.0, 14.0);
    let (font, warnings) = merge(vec![member(0, regular.clone(), 400, 5), member(1, bold.clone(), 700, 5)]).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!((font.masters[1].stem_values.in_order(&font.stems).into_owned(), font.masters[1].zones[0].size), (vec![140.0], 14.0));

    // Other stems cannot be lined up, so the loss is reported; so are other kerning groups, once there is kerning.
    let mut other = bold;
    other.stems.edit()[0].horizontal = true;
    other.glyph_mut("A").unwrap().kern_groups.right = Some("Alpha".into());
    std::sync::Arc::make_mut(&mut other.kerning).ltr.set("m01", "@MMK_L_Alpha", "A", -70.0);
    let (font, warnings) = merge(vec![member(0, regular, 400, 5), member(1, other, 700, 5)]).unwrap();
    assert!(font.masters[1].stem_values.is_empty());
    let id = &font.masters[1].id;
    assert_eq!(font.kerning.ltr.get(id, "A", "A"), Some(-70.0), "the kerning of a group the document lacks is that of its glyphs");
    assert_eq!(font.kerning.ltr.get(id, "@MMK_L_Alpha", "A"), None);
    assert!(
        warnings.iter().any(|w| w.contains("stem widths of member 1")) && warnings.iter().any(|w| w.contains("kerning groups of member 1")),
        "{warnings:?}"
    );
}

#[test]
fn a_wrong_number_of_faces_is_refused_before_anything_is_read() {
    let too_many: Vec<u32> = (0..=MAX_FACES as u32).collect();
    for faces in [&[][..], &[0], &too_many] {
        // There is no such file, so reading it first would give another message.
        let err = open(std::path::Path::new("no-such-collection.ttc"), faces).unwrap_err().to_string();
        assert!(err.contains("2 to 64"), "{} faces: {err}", faces.len());
    }
}
