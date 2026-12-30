//! True outlines drawn into pictures and traced back.

use glyphcraft_geom::{BezPath, Point, Shape};

use super::*;

/// The picture of the paths at `px` pixels per unit, with 16 samples a pixel.
fn draw(paths: &[BezPath], w: u32, h: u32, px: f64) -> Picture {
    let mut ink = Vec::new();
    for row in 0..h {
        for x in 0..w {
            let mut n = 0u32;
            for k in 0..16 {
                let p = Point::new((f64::from(x) + (f64::from(k % 4) + 0.5) / 4.0) / px, (f64::from(h - row) - (f64::from(k / 4) + 0.5) / 4.0) / px);
                if paths.iter().map(|path| path.winding(p)).sum::<i32>() != 0 {
                    n += 1;
                }
            }
            ink.push((n * 255 / 16) as u8);
        }
    }
    Picture::new(w, h, ink).unwrap()
}

/// An `H` with stems of 90 and a bar of 70, and a ring beside it; cap height 700.
fn truth() -> Vec<BezPath> {
    let h = BezPath::from_svg("M100 0 L190 0 L190 310 L410 310 L410 0 L500 0 L500 700 L410 700 L410 380 L190 380 L190 700 L100 700 Z").unwrap();
    let ring = BezPath::from_svg(
        "M800 0 C938 0 1050 112 1050 250 C1050 388 938 500 800 500 C662 500 550 388 550 250 C550 112 662 0 800 0 Z M800 80 C706 80 630 156 630 250 C630 344 706 420 800 420 C894 420 970 344 970 250 C970 156 894 80 800 80 Z",
    )
    .unwrap();
    vec![h, ring]
}

fn scale() -> Scale {
    Scale { type_px: 140.0, type_units: 700.0, origin: Point::ZERO }
}

fn nodes(path: &BezPath) -> usize {
    path.segments().count()
}

#[test]
fn true_outlines_come_back_with_few_nodes_and_exact_stems() {
    let picture = draw(&truth(), 230, 160, 0.2);
    let out = trace(&picture, &scale(), &Settings::default(), &|| false).unwrap();
    assert_eq!(out.paths.len(), 3);
    let h = out.paths.iter().find(|p| p.bounding_box().x0 < 300.0).unwrap();
    assert_eq!(nodes(h), 12, "{}", h.to_svg());
    for ring in out.paths.iter().filter(|p| p.bounding_box().x0 > 500.0) {
        assert!((4..=8).contains(&nodes(ring)), "{}", ring.to_svg());
    }
    let upright: Vec<&Stem> = out.stems.iter().filter(|s| s.upright).collect();
    assert_eq!(upright.len(), 2);
    assert!(upright.iter().all(|s| (s.width - 90.0).abs() < 4.0), "{upright:?}");
    let area: f64 = out.paths.iter().map(|p| p.area()).sum();
    let want: f64 = truth().iter().map(|p| p.area()).sum();
    assert!((area.abs() - want.abs()).abs() < 0.02 * want.abs(), "{area} {want}");

    let set = trace(&picture, &scale(), &Settings { upright: Some(110.0), ..Settings::default() }, &|| false).unwrap();
    let wider: f64 = set.paths.iter().map(|p| p.area()).sum();
    assert!(wider.abs() > area.abs() + 2.0 * 15.0 * 600.0, "{wider} {area}");

    // Far more than a stroke is thick: stopped before anything breaks or goes.
    let thin = trace(&picture, &scale(), &Settings { offset: -200.0, ..Settings::default() }, &|| false).unwrap();
    assert_eq!(thin.paths.len(), 3);
    assert!(thin.offset > -36.0 && thin.offset < -20.0, "{}", thin.offset);
}

#[test]
fn damaged_and_huge_pictures_give_an_error() {
    assert_eq!(Picture::new(0, 4, Vec::new()), Err(Error::Empty));
    assert_eq!(Picture::new(4, 4, vec![0; 15]), Err(Error::BadPixels));
    assert_eq!(Picture::new(1 << 20, 1 << 20, Vec::new()), Err(Error::TooLarge));
    let dot = Picture::new(4, 4, vec![255; 16]).unwrap();
    let bad = Scale { type_px: f64::NAN, ..scale() };
    assert!(matches!(trace(&dot, &bad, &Settings::default(), &|| false), Err(Error::BadSetting(_))));
    let settings = Settings { offset: f64::INFINITY, ..Settings::default() };
    assert!(matches!(trace(&dot, &scale(), &settings, &|| false), Err(Error::BadSetting(_))));
    // Noise all over, and a single pixel wide picture: an outline or an error, never a crash.
    let noise: Vec<u8> = (0..400u32 * 300).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let noise = Picture::new(400, 300, noise).unwrap();
    let _ = trace(&noise, &scale(), &Settings { speck: Some(0.0), ..Settings::default() }, &|| false);
    let sliver = Picture::new(1, 500, vec![255; 500]).unwrap();
    let _ = trace(&sliver, &scale(), &Settings { offset: 500.0, ..Settings::default() }, &|| false);
    assert_eq!(trace(&noise, &scale(), &Settings::default(), &|| true).map(|o| o.paths.len()), Err(Error::Cancelled));
}
