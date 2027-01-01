//! What an option of the export does to a letter: before, an arrow, after.

use egui::{Color32, Pos2, Sense, Shape, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::{Look, size};

/// The grid the pictures are drawn on, which is also their size.
const WIDE: f32 = 74.0;
const HIGH: f32 = 26.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionPicture {
    /// Two shapes that lie over each other become one.
    Overlap,
    /// Stems that lie between the pixels move onto them.
    Hint,
    /// A character becomes its number in a list.
    Number,
}

impl OptionPicture {
    pub fn show(self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(WIDE, HIGH.max(size::control())), Sense::hover());
        let look = Look::of(ui);
        let at = |x: f32, y: f32| pos2(rect.left() + x, rect.center().y - HIGH / 2.0 + y);
        let line = Stroke::new(1.2, look.icon);
        let outline = |points: &[(f32, f32)]| Shape::closed_line(points.iter().map(|(x, y)| at(*x, *y)).collect(), line);
        let painter = ui.painter();
        let arrow = Stroke::new(1.2, look.quiet);
        painter.line_segment([at(31.0, 13.0), at(40.0, 13.0)], arrow);
        painter.add(Shape::line(vec![at(37.0, 10.0), at(40.0, 13.0), at(37.0, 16.0)], arrow));
        match self {
            OptionPicture::Overlap => {
                painter.add(outline(&[(3.0, 4.0), (11.0, 4.0), (11.0, 23.0), (3.0, 23.0)]));
                painter.add(outline(&[(1.0, 10.0), (23.0, 10.0), (23.0, 16.0), (1.0, 16.0)]));
                painter.add(outline(&[
                    (50.0, 4.0),
                    (58.0, 4.0),
                    (58.0, 10.0),
                    (70.0, 10.0),
                    (70.0, 16.0),
                    (58.0, 16.0),
                    (58.0, 23.0),
                    (50.0, 23.0),
                    (50.0, 16.0),
                    (48.0, 16.0),
                    (48.0, 10.0),
                    (50.0, 10.0),
                ]));
            }
            OptionPicture::Hint => {
                for left in [1.0, 47.0] {
                    grid(ui, |x, y| at(left + x, y), look.level);
                }
                let bar = |x: f32, y: f32, right: f32, low: f32| {
                    painter.rect_filled(egui::Rect::from_min_max(at(x, y), at(right, low)), 0.0, look.icon);
                };
                bar(6.0, 4.0, 9.5, 23.0);
                bar(16.5, 4.0, 20.0, 23.0);
                bar(9.5, 11.5, 16.5, 14.5);
                bar(49.0, 3.0, 54.0, 23.0);
                bar(64.0, 3.0, 69.0, 23.0);
                bar(54.0, 8.0, 64.0, 13.0);
            }
            OptionPicture::Number => {
                let strokes: [[(f32, f32); 2]; 8] = [
                    [(3.0, 9.0), (21.0, 9.0)],
                    [(12.0, 3.0), (12.0, 23.0)],
                    [(11.5, 9.5), (3.5, 18.0)],
                    [(12.5, 9.5), (20.5, 18.0)],
                    [(57.5, 6.5), (55.0, 20.0)],
                    [(63.0, 6.5), (60.5, 20.0)],
                    [(53.5, 11.0), (65.0, 11.0)],
                    [(52.5, 15.5), (64.0, 15.5)],
                ];
                for [(x, y), (to_x, to_y)] in strokes {
                    painter.line_segment([at(x, y), at(to_x, to_y)], Stroke::new(1.5, look.icon));
                }
            }
        }
    }
}

/// Five lines each way, 5 units apart.
fn grid(ui: &Ui, at: impl Fn(f32, f32) -> Pos2, color: Color32) {
    let line = Stroke::new(0.7, color);
    for step in 0..5 {
        let along = 2.0 + 5.0 * step as f32;
        ui.painter().line_segment([at(0.0, along + 1.0), at(24.0, along + 1.0)], line);
        ui.painter().line_segment([at(along, 1.0), at(along, 25.0)], line);
    }
}
