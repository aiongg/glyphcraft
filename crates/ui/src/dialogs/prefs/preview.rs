//! A piece of a line as the canvas draws it, in one look: the letter being edited with its nodes, the letters beside it,
//! the lines of the heights, a guide, the background and another layer. The letters are drawn here, so the preview needs
//! no font.

use egui::{Color32, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_geom::{Affine, BezPath, Point};

use super::model::Model;
use super::table::Item;
use crate::canvas::paint::{fill, flatten};
use crate::canvas::tokens::HANDLE_SIZES;
use crate::places::tokens::Look;

/// A node: the handles of the segment that ends at it (`None` for a straight one), where it is, and whether it is
/// smooth. The handles of the first node are those of the segment that closes the contour.
type Node = (Option<[[i16; 2]; 2]>, [i16; 2], bool);

/// The letter "n", in font units.
const N: [Node; 22] = [
    (None, [60, 0], false),
    (None, [480, 0], false),
    (None, [480, 44], false),
    (Some([[380, 56], [350, 80]]), [350, 180], true),
    (None, [350, 660], false),
    (Some([[420, 730], [490, 765]]), [565, 765], true),
    (Some([[690, 765], [730, 690]]), [730, 540], true),
    (None, [730, 180], true),
    (Some([[730, 80], [700, 56]]), [600, 44], false),
    (None, [600, 0], false),
    (None, [1040, 0], false),
    (None, [1040, 44], false),
    (Some([[940, 56], [910, 80]]), [910, 180], true),
    (None, [910, 560], true),
    (Some([[910, 760], [820, 875]]), [650, 875], true),
    (Some([[520, 875], [420, 815]]), [350, 730], false),
    (None, [350, 860], false),
    (Some([[260, 830], [160, 815]]), [70, 810], false),
    (None, [70, 766], false),
    (Some([[160, 755], [180, 720]]), [180, 620], true),
    (None, [180, 180], true),
    (Some([[180, 80], [160, 56]]), [60, 44], false),
];
/// The nodes of [`N`] at the top of its stem, which "h" has as much higher as its ascender.
const STEM_TOP: std::ops::RangeInclusive<usize> = 16..=19;
const ASCENDER: i16 = 620;

/// The letter "o": outside one way round, the counter the other.
const O: [[Node; 4]; 2] = [
    [
        (Some([[773, -14], [970, 183]]), [970, 426], true),
        (Some([[970, 669], [773, 866]]), [530, 866], true),
        (Some([[287, 866], [90, 669]]), [90, 426], true),
        (Some([[90, 183], [287, -14]]), [530, -14], true),
    ],
    [
        (Some([[668, 796], [780, 630]]), [780, 426], true),
        (Some([[780, 222], [668, 56]]), [530, 56], true),
        (Some([[392, 56], [280, 222]]), [280, 426], true),
        (Some([[280, 630], [392, 796]]), [530, 796], true),
    ],
];

/// The letter "l".
const L: [Node; 11] = [
    (None, [70, 0], false),
    (None, [450, 0], false),
    (None, [450, 44], false),
    (Some([[375, 56], [345, 80]]), [345, 180], true),
    (None, [345, 1480], false),
    (Some([[270, 1450], [170, 1432]]), [70, 1425], false),
    (None, [70, 1381], false),
    (Some([[160, 1370], [175, 1335]]), [175, 1235], true),
    (None, [175, 180], true),
    (Some([[175, 80], [155, 56]]), [70, 44], false),
    (None, [70, 0], false),
];

/// Where "o" and "l" stand after "n", and the guide between them.
const O_AT: f64 = 1120.0;
const L_AT: f64 = 2080.0;
const GUIDE_AT: f64 = 2120.0;
/// How much wider than [`N`] the other layer is, about the middle of the letter.
const WIDER: f64 = 1.16;
const MIDDLE_OF_N: f64 = 550.0;
/// The room of font units a drawing holds: its width about [`MIDDLE`], and from [`TOP`] down.
const UNITS: [f64; 2] = [2700.0, 2200.0];
const MIDDLE: f64 = 1300.0;
const TOP: f64 = 1560.0;
/// Ascender, x-height, baseline, descender.
const HEIGHTS: [f64; 4] = [1470.0, 852.0, 0.0, -530.0];
/// The sides of a corner node and the radius of a smooth one, in font units, at the regular size.
const CORNER: f32 = 50.0;
const SMOOTH: f32 = 27.0;

/// The closed path of `contours`; `at` places the point of the node of a number.
fn path(contours: &[&[Node]], at: impl Fn(usize, [i16; 2]) -> Point) -> BezPath {
    let mut path = BezPath::new();
    for contour in contours {
        let Some(&(closing, first, _)) = contour.first() else { continue };
        path.move_to(at(0, first));
        for (nth, &(handles, on, _)) in contour.iter().enumerate().skip(1) {
            match handles {
                Some([a, b]) => path.curve_to(at(nth, a), at(nth, b), at(nth, on)),
                None => path.line_to(at(nth, on)),
            }
        }
        if let Some([a, b]) = closing {
            path.curve_to(at(0, a), at(0, b), at(0, first));
        }
        path.close_path();
    }
    path
}

fn plain(_: usize, [x, y]: [i16; 2]) -> Point {
    Point::new(f64::from(x), f64::from(y))
}

fn beside(dx: f64) -> impl Fn(usize, [i16; 2]) -> Point {
    move |nth, p| {
        let at = plain(nth, p);
        Point::new(at.x + dx, at.y)
    }
}

/// The letters: the edited "n", the "h" behind it, the wider "n" of another layer, and "o" and "l" after it.
fn letters() -> [BezPath; 5] {
    let [outer, counter] = &O;
    [
        path(&[&N], plain),
        path(&[&N], |nth, [x, y]| plain(nth, [x, if STEM_TOP.contains(&nth) { y.saturating_add(ASCENDER) } else { y }])),
        path(&[&N], |nth, p| {
            let at = plain(nth, p);
            Point::new((at.x - MIDDLE_OF_N) * WIDER + MIDDLE_OF_N, at.y)
        }),
        path(&[outer, counter], beside(O_AT)),
        path(&[&L], beside(L_AT)),
    ]
}

/// Draws the piece of a line into `at`, in the dark look when `dark`.
pub fn drawing(ui: &Ui, model: &Model, at: Rect, dark: bool) {
    let here = &Look::of(ui);
    let look = if dark { &model.looks[1] } else { &model.looks[0] };
    let color = |item: &str| {
        let [r, g, b, a] = model.colors.get(item, dark).unwrap_or([128, 128, 128, 255]);
        Color32::from_rgba_unmultiplied(r, g, b, a)
    };
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(at));
    painter.rect_filled(at, here.radius, color("canvas"));
    #[allow(clippy::cast_possible_truncation)]
    let unit = (f64::from(at.width()) / UNITS[0]).min(f64::from(at.height()) / UNITS[1]) as f32;
    let scale = f64::from(unit);
    let left = f64::from(at.center().x) - MIDDLE * scale;
    let top = f64::from(at.center().y) - UNITS[1] / 2.0 * scale + TOP * scale;
    let affine = Affine::new([scale, 0.0, 0.0, -scale, left, top]);
    #[allow(clippy::cast_possible_truncation)]
    let screen = |x: f64, y: f64| {
        let p = affine * Point::new(x, y);
        pos2(p.x as f32, p.y as f32)
    };
    for y in HEIGHTS {
        painter.hline(at.x_range(), screen(0.0, y).y, Stroke::new(1.0, color("metricLines")));
    }
    let opacity = Item::Guides.value(&model.state).as_f64().unwrap_or(100.0).clamp(0.0, 100.0);
    #[allow(clippy::cast_possible_truncation)]
    let guide = look.hold.gamma_multiply(0.6 * (opacity / 100.0) as f32);
    painter.vline(screen(GUIDE_AT, 0.0).x, at.y_range(), Stroke::new(1.0, guide));
    let [edited, background, layer, o, l] = letters();
    let filled = |path: &BezPath, colour: Color32| {
        if let Some(mesh) = fill::nonzero(&flatten(path, affine), at, colour, painter.pixels_per_point()) {
            painter.add(Shape::mesh(mesh));
        }
    };
    let stroked = |path: &BezPath, colour: Color32| {
        for contour in flatten(path, affine) {
            painter.add(Shape::line(contour, Stroke::new(1.0, colour)));
        }
    };
    filled(&o, look.ink);
    filled(&l, look.ink);
    stroked(&background, color("backgroundStroke"));
    stroked(&layer, color("otherLayersStroke"));
    filled(&edited, look.pale.gamma_multiply(0.5));
    stroked(&edited, color("foregroundStroke"));
    let chosen = Item::NodeSize.value(&model.state);
    let size = HANDLE_SIZES.iter().find(|(name, _)| chosen.as_str() == Some(*name)).map_or(1.0, |(_, s)| *s) * unit;
    for &(_, [x, y], smooth) in &N {
        let centre = screen(f64::from(x), f64::from(y));
        if smooth {
            painter.circle(centre, SMOOTH * size, color("canvas"), Stroke::new(1.0, color("smoothNodes")));
        } else {
            let square = Rect::from_center_size(centre, vec2(CORNER * size, CORNER * size));
            painter.rect(square, 0.0, color("canvas"), Stroke::new(1.0, color("cornerNodes")), StrokeKind::Middle);
        }
    }
    painter.rect_stroke(at, here.radius, Stroke::new(1.0, here.edge), StrokeKind::Inside);
}
