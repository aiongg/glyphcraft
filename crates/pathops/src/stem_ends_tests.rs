//! Ends of stems, letter by letter: which corners are found, on which nodes, and why there are none.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::{Node, NodeKind};

/// A closed contour of lines.
fn poly(points: &[(f64, f64)]) -> Contour {
    Contour::new(true, points.iter().map(|&(x, y)| Node::new(Point::new(x, y), NodeKind::Line)).collect())
}

fn bar(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// A contour of lines and, with two more points before an end, curves.
fn drawn(parts: &[&[(f64, f64)]]) -> Contour {
    let mut nodes = Vec::new();
    for part in parts {
        let (end, handles) = part.split_last().unwrap();
        nodes.extend(handles.iter().map(|&(x, y)| Node::new(Point::new(x, y), NodeKind::OffCurve)));
        nodes.push(Node::new(Point::new(end.0, end.1), if handles.is_empty() { NodeKind::Line } else { NodeKind::Curve }));
    }
    Contour::new(true, nodes)
}

fn at(y: f64, head: bool) -> EndOptions {
    EndOptions { low: y - 10.0, high: y + 10.0, head, em: 1000.0, own: usize::MAX }
}

fn ends(contours: &[Contour], options: &EndOptions) -> Ends {
    stem_ends(contours, options, &mut { usize::MAX }).unwrap()
}

/// Each end as its left and right node, a node of the level edge as (contour, node), and whether it is whole.
type Told = (Option<(usize, usize)>, Option<(usize, usize)>, bool);

fn told(found: &Ends) -> Vec<Told> {
    let node = |c: Option<EndCorner>| c.map(|c| (c.contour, c.node));
    found.ends.iter().map(|e| (node(e.left), node(e.right), e.whole)).collect()
}

fn letter_n() -> Contour {
    drawn(&[
        &[(0.0, 0.0)],
        &[(80.0, 0.0)],
        &[(80.0, 380.0)],
        &[(100.0, 420.0), (160.0, 440.0), (240.0, 440.0)],
        &[(320.0, 440.0), (400.0, 420.0), (400.0, 380.0)],
        &[(400.0, 0.0)],
        &[(480.0, 0.0)],
        &[(480.0, 380.0)],
        &[(480.0, 470.0), (380.0, 520.0), (240.0, 520.0)],
        &[(160.0, 520.0), (100.0, 490.0), (80.0, 450.0)],
        &[(80.0, 500.0)],
        &[(0.0, 500.0)],
    ])
}

fn letter_e() -> Contour {
    poly(&[
        (0.0, 0.0),
        (400.0, 0.0),
        (400.0, 80.0),
        (80.0, 80.0),
        (80.0, 310.0),
        (350.0, 310.0),
        (350.0, 390.0),
        (80.0, 390.0),
        (80.0, 620.0),
        (400.0, 620.0),
        (400.0, 700.0),
        (0.0, 700.0),
    ])
}

/// The path runs the other way.
fn turned(mut c: Contour) -> Contour {
    c.nodes.reverse();
    c
}

#[test]
fn every_letter_has_the_ends_it_should() {
    let one = |l, r| (Some((0, l)), Some((0, r)), true);
    let v = poly(&[(200.0, 0.0), (300.0, 0.0), (500.0, 700.0), (400.0, 700.0), (250.0, 160.0), (100.0, 700.0), (0.0, 700.0)]);
    let slab = poly(&[(-50.0, 0.0), (130.0, 0.0), (130.0, 40.0), (80.0, 40.0), (80.0, 700.0), (0.0, 700.0), (0.0, 40.0), (-50.0, 40.0)]);
    // A bowl hangs on the stem, whose right side goes on for a little below it.
    let b = drawn(&[
        &[(0.0, 0.0)],
        &[(80.0, 0.0)],
        &[(80.0, 50.0)],
        &[(120.0, 10.0), (170.0, -10.0), (240.0, -10.0)],
        &[(380.0, -10.0), (460.0, 100.0), (460.0, 250.0)],
        &[(460.0, 400.0), (380.0, 510.0), (240.0, 510.0)],
        &[(170.0, 510.0), (120.0, 490.0), (80.0, 450.0)],
        &[(80.0, 706.0)],
        &[(0.0, 706.0)],
    ]);
    let leaning = poly(&[(0.0, 0.0), (80.0, 0.0), (230.0, 700.0), (150.0, 700.0)]);
    let i = [bar(0.0, 0.0, 80.0, 500.0), bar(0.0, 600.0, 80.0, 700.0)];
    // Heavy weights: the crossbar leaves sides shorter than the stem is wide, and an arm is nearly half as thick as it is long.
    let heavy_h = poly(&[
        (0.0, 0.0),
        (300.0, 0.0),
        (300.0, 290.0),
        (500.0, 290.0),
        (500.0, 0.0),
        (800.0, 0.0),
        (800.0, 700.0),
        (500.0, 700.0),
        (500.0, 410.0),
        (300.0, 410.0),
        (300.0, 700.0),
        (0.0, 700.0),
    ]);
    let heavy_e = poly(&[
        (0.0, 0.0),
        (400.0, 0.0),
        (400.0, 160.0),
        (160.0, 160.0),
        (160.0, 270.0),
        (400.0, 270.0),
        (400.0, 430.0),
        (160.0, 430.0),
        (160.0, 540.0),
        (400.0, 540.0),
        (400.0, 700.0),
        (0.0, 700.0),
    ]);
    // An i without its dot, with a flag and serifs, as in Newsreader 6pt ExtraBold.
    let heavy_i = poly(&[
        (46.0, 0.0),
        (406.0, 0.0),
        (406.0, 60.0),
        (345.0, 76.0),
        (345.0, 352.0),
        (358.0, 537.0),
        (300.0, 537.0),
        (30.0, 474.0),
        (30.0, 422.0),
        (107.0, 348.0),
        (107.0, 76.0),
        (46.0, 60.0),
    ]);
    type Case<'a> = (&'a str, &'a [Contour], f64, bool, Vec<Told>);
    // An A in part: a leaning stem on a serif that reaches far and is thin, as in Newsreader 6pt ExtraBold.
    let wide_serif = poly(&[(0.0, 0.0), (460.0, 0.0), (460.0, 55.0), (340.0, 80.0), (440.0, 700.0), (220.0, 700.0), (120.0, 80.0), (0.0, 55.0)]);
    // One that reaches a sixth of the em, as that of its one.
    let far_serif = poly(&[(-157.0, 0.0), (413.0, 0.0), (413.0, 70.0), (263.0, 102.0), (263.0, 700.0), (0.0, 700.0), (0.0, 102.0), (-157.0, 70.0)]);
    // From the stem straight to a point on the line.
    let wedge = poly(&[(-130.0, 0.0), (280.0, 0.0), (150.0, 90.0), (150.0, 700.0), (0.0, 700.0), (0.0, 90.0)]);
    let cases: [Case; 22] = [
        ("a serif like a wedge, foot", std::slice::from_ref(&wedge), 0.0, false, vec![one(0, 1)]),
        ("a thin serif that reaches farther still, foot", std::slice::from_ref(&far_serif), 0.0, false, vec![one(0, 1)]),
        ("a thin serif that reaches far, foot", std::slice::from_ref(&wide_serif), 0.0, false, vec![one(0, 1)]),
        ("a dot taller than wide is no stem", &[bar(0.0, 0.0, 60.0, 100.0)], 0.0, false, vec![]),
        ("a heavy H, feet", std::slice::from_ref(&heavy_h), 0.0, false, vec![one(0, 1), one(4, 5)]),
        ("a heavy E, foot", std::slice::from_ref(&heavy_e), 0.0, false, vec![(Some((0, 0)), None, false)]),
        ("a heavy dotless i with serifs, foot", std::slice::from_ref(&heavy_i), 0.0, false, vec![one(0, 1)]),
        ("n, feet", &[letter_n()], 0.0, false, vec![one(0, 1), one(9, 10)]),
        ("n, head", &[letter_n()], 500.0, true, vec![one(19, 18)]),
        ("I, foot", &[bar(0.0, 0.0, 80.0, 700.0)], 0.0, false, vec![one(0, 1)]),
        ("I, head", &[bar(0.0, 0.0, 80.0, 700.0)], 700.0, true, vec![one(3, 2)]),
        ("E, foot: the crossbar goes on", &[letter_e()], 0.0, false, vec![(Some((0, 0)), None, false)]),
        ("E, head", &[letter_e()], 700.0, true, vec![(Some((0, 11)), None, false)]),
        ("V, heads", std::slice::from_ref(&v), 700.0, true, vec![one(6, 5), one(3, 2)]),
        ("b, foot", std::slice::from_ref(&b), 0.0, false, vec![one(0, 1)]),
        ("b, head, 6 above the height", std::slice::from_ref(&b), 700.0, true, vec![one(16, 15)]),
        ("leaning, foot", std::slice::from_ref(&leaning), 0.0, false, vec![one(0, 1)]),
        ("leaning, head", std::slice::from_ref(&leaning), 700.0, true, vec![one(3, 2)]),
        ("i at the x-height", &i, 500.0, true, vec![one(3, 2)]),
        ("the dot of i is no stem", &i, 700.0, true, vec![]),
        ("a drawn serif, foot", std::slice::from_ref(&slab), 0.0, false, vec![one(0, 1)]),
        ("a drawn serif, head", std::slice::from_ref(&slab), 700.0, true, vec![one(5, 4)]),
    ];
    for (what, contours, y, head, wanted) in cases {
        let found = ends(contours, &at(y, head));
        assert_eq!(told(&found), wanted, "{what}: {found:?}");
        assert!(!found.ends.is_empty() || !found.missed.is_empty(), "{what}: no end and no reason");
    }
    // Where the serif leaves the stem, on both sides.
    let found = ends(&[slab], &at(0.0, false));
    let sides = [found.ends[0].left, found.ends[0].right].map(|c| c.unwrap().drawn);
    assert_eq!(sides, [Some(6), Some(3)]);
    assert!([ends(&[letter_n()], &at(0.0, false)).ends[0].left].iter().all(|c| c.unwrap().drawn.is_none()));
}

#[test]
fn an_end_that_is_none_has_its_reason() {
    let round = drawn(&[
        &[(0.0, 40.0)],
        &[(0.0, 20.0), (20.0, 0.0), (40.0, 0.0)],
        &[(60.0, 0.0), (80.0, 20.0), (80.0, 40.0)],
        &[(80.0, 700.0)],
        &[(0.0, 700.0)],
    ]);
    let v = poly(&[(200.0, 0.0), (300.0, 0.0), (500.0, 700.0), (400.0, 700.0), (250.0, 160.0), (100.0, 700.0), (0.0, 700.0)]);
    let t = poly(&[(120.0, 0.0), (300.0, 0.0), (300.0, 570.0), (420.0, 570.0), (420.0, 700.0), (0.0, 700.0), (0.0, 570.0), (120.0, 570.0)]);
    // Turned upside down, so that its bar lies at the height looked at.
    let t = Contour::new(true, t.nodes.iter().map(|n| Node::new(Point::new(420.0 - n.point.x, 700.0 - n.point.y), n.kind)).collect());
    let straight_o = drawn(&[
        &[(0.0, 180.0)],
        &[(0.0, 60.0), (60.0, 0.0), (160.0, 0.0)],
        &[(260.0, 0.0), (320.0, 60.0), (320.0, 180.0)],
        &[(320.0, 420.0)],
        &[(320.0, 540.0), (260.0, 600.0), (160.0, 600.0)],
        &[(60.0, 600.0), (0.0, 540.0), (0.0, 420.0)],
    ]);
    // In a heavy weight the straight parts outside end higher than those of the narrow counter.
    let heavy_o = drawn(&[
        &[(0.0, 260.0)],
        &[(0.0, 90.0), (60.0, 0.0), (240.0, 0.0)],
        &[(420.0, 0.0), (480.0, 90.0), (480.0, 260.0)],
        &[(480.0, 440.0)],
        &[(480.0, 610.0), (420.0, 700.0), (240.0, 700.0)],
        &[(60.0, 700.0), (0.0, 610.0), (0.0, 440.0)],
    ]);
    // Two T upside down: thick bars, whose last step to the line is short, and that leave the stem by a curve.
    let round_tips = |arm: f64| {
        let (left, right) = (-arm, 80.0 + arm);
        drawn(&[
            &[(right - 20.0, 0.0)],
            &[(right - 10.0, 0.0), (right, 10.0), (right, 20.0)],
            &[(right, 60.0)],
            &[(right, 70.0), (right - 10.0, 80.0), (right - 20.0, 80.0)],
            &[(80.0, 80.0)],
            &[(80.0, 700.0)],
            &[(0.0, 700.0)],
            &[(0.0, 80.0)],
            &[(left + 20.0, 80.0)],
            &[(left + 10.0, 80.0), (left, 70.0), (left, 60.0)],
            &[(left, 20.0)],
            &[(left, 10.0), (left + 10.0, 0.0), (left + 20.0, 0.0)],
        ])
    };
    let bracketed = drawn(&[
        &[(-250.0, 0.0)],
        &[(330.0, 0.0)],
        &[(330.0, 80.0)],
        &[(110.0, 80.0)],
        &[(93.0, 80.0), (80.0, 93.0), (80.0, 110.0)],
        &[(80.0, 700.0)],
        &[(0.0, 700.0)],
        &[(0.0, 110.0)],
        &[(0.0, 93.0), (-13.0, 80.0), (-30.0, 80.0)],
        &[(-250.0, 80.0)],
    ]);
    // Its end stands on the line, thick and far from the stem.
    let hook = drawn(&[
        &[(0.0, 0.0)],
        &[(60.0, 0.0)],
        &[(190.0, 0.0), (230.0, 60.0), (230.0, 185.0)],
        &[(230.0, 700.0)],
        &[(120.0, 700.0)],
        &[(120.0, 185.0)],
        &[(120.0, 100.0), (100.0, 80.0), (0.0, 80.0)],
    ]);
    // One of a light weight, thin and crossing the stem, and one of a heavy weight, that reaches no farther than a slab.
    let light_hook = drawn(&[
        &[(10.0, 0.0)],
        &[(38.0, 0.0)],
        &[(174.0, 0.0), (192.0, 58.0), (192.0, 190.0)],
        &[(192.0, 700.0)],
        &[(138.0, 700.0)],
        &[(138.0, 195.0)],
        &[(138.0, 66.0), (129.0, 43.0), (10.0, 43.0)],
    ]);
    let heavy_hook = drawn(&[
        &[(12.0, 0.0)],
        &[(98.0, 0.0)],
        &[(246.0, 0.0), (288.0, 66.0), (288.0, 198.0)],
        &[(288.0, 700.0)],
        &[(108.0, 700.0)],
        &[(108.0, 206.0)],
        &[(108.0, 136.0), (84.0, 124.0), (12.0, 124.0)],
    ]);
    let bowl_foot = drawn(&[
        &[(290.0, 0.0)],
        &[(290.0, 700.0)],
        &[(200.0, 700.0)],
        &[(200.0, 160.0)],
        &[(200.0, 110.0), (180.0, 80.0), (130.0, 80.0)],
        &[(110.0, 80.0), (90.0, 100.0), (90.0, 160.0)],
        &[(90.0, 500.0)],
        &[(0.0, 500.0)],
        &[(0.0, 120.0)],
        &[(0.0, 40.0), (40.0, 0.0), (100.0, 0.0)],
    ]);
    // The end of its bowl is cut level, above the line.
    let open_bowl = drawn(&[
        &[(330.0, 0.0), (376.0, 70.0), (376.0, 186.0)],
        &[(376.0, 208.0)],
        &[(272.0, 208.0)],
        &[(272.0, 174.0)],
        &[(272.0, 116.0), (262.0, 78.0), (212.0, 78.0)],
        &[(168.0, 78.0), (150.0, 108.0), (150.0, 178.0)],
        &[(150.0, 700.0)],
        &[(42.0, 700.0)],
        &[(42.0, 230.0)],
        &[(42.0, 80.0), (78.0, 0.0), (212.0, 0.0)],
    ]);
    // Clockwise, as a counter runs.
    let counter = drawn(&[
        &[(180.0, 535.0)],
        &[(180.0, 585.0), (200.0, 585.0), (240.0, 585.0)],
        &[(280.0, 585.0), (300.0, 585.0), (300.0, 535.0)],
        &[(300.0, 165.0)],
        &[(300.0, 115.0), (280.0, 115.0), (240.0, 115.0)],
        &[(200.0, 115.0), (180.0, 115.0), (180.0, 165.0)],
    ]);
    let sharp_v = poly(&[(250.0, 0.0), (500.0, 700.0), (410.0, 700.0), (250.0, 250.0), (90.0, 700.0), (0.0, 700.0)]);
    let z = poly(&[
        (0.0, 0.0),
        (500.0, 0.0),
        (500.0, 80.0),
        (140.0, 80.0),
        (500.0, 620.0),
        (500.0, 700.0),
        (0.0, 700.0),
        (0.0, 620.0),
        (360.0, 620.0),
        (0.0, 80.0),
    ]);
    // A contour of off-curve nodes alone.
    let blob: Vec<Node> = [(0.0, 0.0), (80.0, 0.0), (80.0, 700.0), (0.0, 700.0)].map(|(x, y)| Node::new(Point::new(x, y), NodeKind::OffCurve)).into();
    let cases: [(&str, Vec<Contour>, NoEnd); 22] = [
        ("the point of a sharp V", vec![sharp_v], NoEnd::Joined),
        ("the bar of Z is no serif of the diagonal", vec![z], NoEnd::Joined),
        ("off-curve nodes only", vec![Contour::new(true, blob)], NoEnd::Round),
        ("a narrow heavy T: its bar is no serif", vec![t], NoEnd::Joined),
        ("a bowl with straight sides", vec![straight_o, turned(bar(100.0, 150.0, 220.0, 450.0))], NoEnd::Round),
        ("the hook of J", vec![hook], NoEnd::Round),
        ("the hook of a light J", vec![light_hook], NoEnd::Round),
        ("the hook of a heavy J", vec![heavy_hook], NoEnd::Round),
        ("a flat foot that a bowl runs into, as in a", vec![bowl_foot], NoEnd::Joined),
        ("the open bowl of e", vec![open_bowl], NoEnd::Round),
        ("a narrow T whose bar has round tips", vec![round_tips(150.0)], NoEnd::Joined),
        ("one whose line begins near the stem", vec![round_tips(110.0)], NoEnd::Joined),
        ("a T whose bar is joined by a small curve", vec![bracketed], NoEnd::Joined),
        ("a heavy bowl with a narrow counter", vec![heavy_o, counter], NoEnd::Round),
        ("the stem of ? ends above the dot", vec![bar(0.0, 0.0, 80.0, 80.0), bar(0.0, 150.0, 80.0, 700.0)], NoEnd::NoStem),
        ("nothing there", vec![bar(0.0, 300.0, 80.0, 700.0)], NoEnd::Nothing),
        ("a round end", vec![round], NoEnd::Round),
        ("cut at an angle", vec![poly(&[(0.0, 0.0), (80.0, 30.0), (80.0, 700.0), (0.0, 700.0)])], NoEnd::Slanted),
        ("a point where two strokes meet", vec![v], NoEnd::Joined),
        ("a lying bar", vec![bar(0.0, 0.0, 400.0, 80.0)], NoEnd::NoStem),
        ("clockwise", vec![turned(bar(0.0, 0.0, 80.0, 700.0))], NoEnd::Direction),
        // The corners at the foot are where the bars cross the stem's sides.
        ("no node of its own", vec![bar(0.0, -40.0, 80.0, 700.0), turned(bar(-50.0, -60.0, 130.0, 0.0))], NoEnd::Overlap),
    ];
    for (what, contours, why) in cases {
        let found = ends(&contours, &at(0.0, false));
        assert_eq!((told(&found), found.missed.iter().max().copied()), (vec![], Some(why)), "{what}");
    }
}

/// A letter of overlapping shapes points back at its own nodes: the stem's, not the bar's, where both have the corner.
#[test]
fn overlapping_shapes_give_their_own_nodes() {
    let parts = [bar(0.0, 0.0, 400.0, 80.0), bar(0.0, 0.0, 80.0, 700.0), bar(0.0, 620.0, 400.0, 700.0), bar(0.0, 310.0, 350.0, 390.0)];
    assert_eq!(told(&ends(&parts, &at(0.0, false))), vec![(Some((1, 0)), None, false)]);
    assert_eq!(told(&ends(&parts, &at(700.0, true))), vec![(Some((1, 3)), None, false)]);
    // An H of three bars.
    let h = [bar(80.0, 300.0, 520.0, 360.0), bar(520.0, 0.0, 600.0, 700.0), bar(0.0, 0.0, 80.0, 700.0)];
    assert_eq!(told(&ends(&h, &at(0.0, false))), vec![(Some((2, 0)), Some((2, 1)), true), (Some((1, 0)), Some((1, 1)), true)]);
}

/// What a glyph draws with components counts as ink, and has no nodes for a shape.
#[test]
fn only_own_contours_have_corners() {
    let only = |own: usize, contours: &[Contour]| ends(contours, &EndOptions { own, ..at(0.0, false) });
    let parts = [bar(0.0, 0.0, 80.0, 700.0), bar(80.0, 0.0, 400.0, 80.0)];
    assert_eq!(told(&only(1, &parts)), vec![(Some((0, 0)), None, false)]);
    let found = only(1, &[bar(300.0, 0.0, 400.0, 80.0), bar(0.0, 0.0, 80.0, 700.0)]);
    assert_eq!((told(&found), found.missed.iter().max().copied()), (vec![], Some(NoEnd::Part)));
}

/// The same nodes on another master: at its own height, whatever that is, or no corner.
#[test]
fn a_seat_is_looked_at_on_the_other_master() {
    let corner = EndCorner { contour: 0, node: 1, leaves: false, drawn: None };
    let there = seat(&bar(20.0, 12.0, 220.0, 640.0), &corner, false).unwrap();
    assert_eq!(there, Seat { at: Point::new(220.0, 12.0), side: 628.0, edge: 200.0, next: 0, stem: Vec2::new(0.0, 1.0), toward: -1.0 });
    let slanted = poly(&[(0.0, 0.0), (80.0, 30.0), (80.0, 700.0), (0.0, 700.0)]);
    assert_eq!(seat(&slanted, &corner, false), Err(NoEnd::Slanted));
    assert_eq!(seat(&bar(20.0, 0.0, 220.0, 640.0), &corner, true), Err(NoEnd::NoStem));
    // A drawn serif: the corner is where the side of the stem would meet the level edge.
    let slab = poly(&[(-50.0, 0.0), (130.0, 0.0), (130.0, 40.0), (80.0, 40.0), (80.0, 700.0), (0.0, 700.0), (0.0, 40.0), (-50.0, 40.0)]);
    let left = EndCorner { contour: 0, node: 0, leaves: true, drawn: Some(6) };
    let there = seat(&slab, &left, false).unwrap();
    assert_eq!((there.at, there.side, there.edge), (Point::ZERO, 700.0, 130.0));
}

#[test]
fn hostile_drawings_and_a_small_budget_end_quietly() {
    let odd = [
        vec![],
        vec![Contour::new(true, vec![])],
        vec![poly(&[(0.0, 0.0)])],
        vec![poly(&[(0.0, 0.0), (0.0, 0.0), (0.0, 0.0)])],
        vec![poly(&[(0.0, 0.0), (80.0, 0.0)])],
        vec![Contour::new(false, bar(0.0, 0.0, 80.0, 700.0).nodes)],
        vec![bar(-1e6, 0.0, 1e6, 1e6)],
        vec![bar(0.0, 0.0, 80.0, 700.0), bar(0.0, 0.0, 80.0, 700.0)],
    ];
    for contours in odd {
        for head in [false, true] {
            let _ = stem_ends(&contours, &at(0.0, head), &mut { 1_000_000 });
        }
    }
    let nan = Contour::new(true, vec![Node::new(Point::new(f64::NAN, 0.0), NodeKind::Line)]);
    assert!(stem_ends(&[nan], &at(0.0, false), &mut { usize::MAX }).is_err());
    let bad = EndOptions { low: f64::NAN, ..at(0.0, false) };
    assert_eq!(ends(&[letter_n()], &bad).missed, vec![NoEnd::Nothing]);
    // The budget runs out: it is left at 0, which is how a caller tells.
    let mut work = 400;
    let _ = stem_ends(&[letter_n()], &at(0.0, false), &mut work);
    assert_eq!(work, 0);
}
