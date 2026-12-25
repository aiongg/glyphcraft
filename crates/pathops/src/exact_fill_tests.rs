//! Results of the boolean operations that must fill what their input fills, checked against a fill of
//! the input that does not use the engine: every curve of a result, not only its nodes, is where the
//! input drew it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_geom::{BezPath, Point, Shape};

use crate::boolean::{BoolOp, binary};

/// Two closed shapes that share a side: the same curve, drawn once in each direction.
const SHARED_SIDE: [&str; 2] = [
    "M162,342 C220,164 235,77 419,94 C603,110 581,467 527,547 C474,627 105,520 162,342 Z",
    "M491,588 C438,668 69,561 126,383 L162,342 C105,520 474,627 527,547 L491,588 Z",
];
/// The section sign of Newsreader 6pt ExtraBold (OFL).
const SECTION: [&str; 2] = [
    "M701,-247 C1220,-247 1379,-107 1379,123 C1379,674 527,383 527,613 C527,698 613,721 763,730 L531,769 C219,768 90,674 90,449 C90,24 929,234 929,40 C929,-7 889,-32 740,-32 C474,-32 387,106 358,106 C263,106 198,43 198,-48 C198,-173 289,-247 701,-247 Z",
    "M1030,584 C1030,499 944,476 794,467 L1026,428 C1338,429 1467,523 1467,748 C1467,1173 628,963 628,1157 C628,1204 668,1229 817,1229 C1083,1229 1170,1091 1199,1091 C1294,1091 1359,1154 1359,1245 C1359,1370 1268,1444 856,1444 C337,1444 178,1304 178,1074 C178,523 1030,814 1030,584 Z",
];
/// The lining eight of the same font.
const EIGHT: [&str; 1] = [
    "M802,1444 C312,1444 143,1266 143,990 C143,353 1018,679 1018,394 C1018,310 971,258 759,258 C538,258 474,305 474,410 C474,509 507,574 755,601 L627,632 C235,631 92,521 92,310 C92,82 259,-30 742,-30 C1256,-30 1436,158 1436,462 C1436,1104 540,823 540,1067 C540,1140 583,1182 760,1182 C967,1182 1010,1140 1010,1065 C1010,994 980,954 819,917 L969,871 C1262,871 1380,983 1380,1143 C1380,1317 1268,1444 802,1444 Z",
];

fn paths(svg: &[&str]) -> Vec<BezPath> {
    svg.iter().map(|s| BezPath::from_svg(s).unwrap()).collect()
}

/// Places, `step` units apart, where the union of `input` and `result` differ together with all
/// eight places around them.
fn differing(input: &[BezPath], result: &[BezPath], step: f64) -> Vec<(f64, f64)> {
    let mut all = BezPath::new();
    input.iter().for_each(|p| all.extend(p.elements().iter().copied()));
    let mut out = BezPath::new();
    result.iter().for_each(|p| out.extend(p.elements().iter().copied()));
    let area = all.bounding_box().union(out.bounding_box()).inflate(step, step);
    let (w, h) = ((area.width() / step) as usize + 1, (area.height() / step) as usize + 1);
    let at = |x: usize, y: usize| Point::new(area.x0 + (x as f64 + 0.37) * step, area.y0 + (y as f64 + 0.41) * step);
    let wrong: Vec<bool> = (0..w * h).map(|i| at(i % w, i / w)).map(|p| (all.winding(p) != 0) != (out.winding(p) != 0)).collect();
    (0..w * h)
        .filter(|i| {
            let (x, y) = (i % w, i / w);
            (1..w - 1).contains(&x) && (1..h - 1).contains(&y) && (0..9).all(|k| wrong[(y + k / 3 - 1) * w + x + k % 3 - 1])
        })
        .map(|i| at(i % w, i / w))
        .map(|p| (p.x, p.y))
        .collect()
}

fn union_fills_the_same(svg: &[&str]) {
    let input = paths(svg);
    let result = binary(&input, &[], BoolOp::Union).unwrap();
    let wrong = differing(&input, &result, 3.0);
    let drawn: Vec<String> = result.iter().map(BezPath::to_svg).collect();
    assert!(wrong.is_empty(), "{} places differ, first {:?}\n{}", wrong.len(), wrong.first(), drawn.join("\n"));
}

#[test]
fn a_side_drawn_twice_keeps_its_whole_curve() {
    union_fills_the_same(&SHARED_SIDE);
}

#[test]
fn curves_beside_a_crossing_keep_their_shape_in_section() {
    union_fills_the_same(&SECTION);
}

#[test]
fn curves_beside_a_crossing_keep_their_shape_in_eight() {
    union_fills_the_same(&EIGHT);
}
