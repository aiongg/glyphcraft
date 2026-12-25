//! The way the window reads: from the left, or from the right in Arabic and Hebrew (docs/decisions/0011-interface-languages.md,
//! "From the right").
//!
//! A part that places things by hand counts from the left in every language and takes each rect, point and anchor through
//! [`Way`] where it draws it or lets it be pressed. The rects a part is given, and those it gives back, are always where
//! things stand on the screen. What must not turn (letters, the canvas, sidebearings, axes) does not use it.

use std::cell::Cell;

use craft::i18n::Direction;
use egui::{Align, Align2, Direction as Main, Key, Layout, Pos2, Rect, ScrollArea, Ui, UiBuilder, vec2};

thread_local! {
    /// Whether the window reads from the right, on its thread.
    static FROM_RIGHT: Cell<bool> = const { Cell::new(false) };
}

/// Draws for a window that reads in `direction` from now on. The app calls it before each pass.
pub fn set(direction: Direction) {
    FROM_RIGHT.set(direction == Direction::Rtl);
}

/// Whether the window reads from the right.
pub fn from_right() -> bool {
    FROM_RIGHT.get()
}

/// Puts the way back, also when what is drawn does not come to its end.
struct Back(bool);

impl Drop for Back {
    fn drop(&mut self) {
        FROM_RIGHT.set(self.0);
    }
}

/// Draws `add` from the left in every language: a part whose left and right are those of a letter or of code.
pub fn as_it_is<R>(add: impl FnOnce() -> R) -> R {
    let _back = Back(FROM_RIGHT.replace(false));
    add()
}

/// Draws `add` the other way around than the window reads: the mirror of a sign that points somewhere.
pub fn the_other_way<R>(add: impl FnOnce() -> R) -> R {
    let _back = Back(FROM_RIGHT.replace(!FROM_RIGHT.get()));
    add()
}

/// The way a room reads. Counted from the left, a place in it turns around the middle of the room when the window reads
/// from the right, and stays as it is otherwise. Turned twice it is where it was, so the same calls lead from the screen
/// back to what was counted: for the pointer, and for a rect another part gave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    /// The left and the right of the room added up, when it turns.
    ends: Option<f32>,
}

impl Way {
    /// The way of what stays as it is in every language.
    pub const STILL: Way = Way { ends: None };

    /// The way of `room`, or of the row or the part one counts in.
    pub fn of(room: Rect) -> Way {
        Way { ends: from_right().then(|| room.left() + room.right()) }
    }

    /// Whether it turns.
    pub fn turns(self) -> bool {
        self.ends.is_some()
    }

    pub fn x(self, x: f32) -> f32 {
        self.ends.map_or(x, |ends| ends - x)
    }

    pub fn pos(self, at: Pos2) -> Pos2 {
        Pos2::new(self.x(at.x), at.y)
    }

    pub fn rect(self, rect: Rect) -> Rect {
        match self.ends {
            Some(ends) => Rect::from_min_max(Pos2::new(ends - rect.right(), rect.top()), Pos2::new(ends - rect.left(), rect.bottom())),
            None => rect,
        }
    }

    /// The side of a text that stands at its place: its left end becomes its right one.
    pub fn anchor(self, anchor: Align2) -> Align2 {
        if self.turns() { Align2([opposite(anchor.x()), anchor.y()]) } else { anchor }
    }
}

fn opposite(align: Align) -> Align {
    match align {
        Align::Min => Align::Max,
        Align::Center => Align::Center,
        Align::Max => Align::Min,
    }
}

/// `layout`, which is written for a window that reads from the left, for this one.
pub fn layout(mut layout: Layout) -> Layout {
    if from_right() {
        match layout.main_dir {
            Main::LeftToRight => layout.main_dir = Main::RightToLeft,
            Main::RightToLeft => layout.main_dir = Main::LeftToRight,
            Main::TopDown | Main::BottomUp => layout.cross_align = opposite(layout.cross_align),
        }
    }
    layout
}

/// A row beside each other from where one begins to read, for `Ui::with_layout`. [`super::part`] turns its layout itself.
pub fn from_start(align: Align) -> Layout {
    layout(Layout::left_to_right(align))
}

/// The same from the other end.
pub fn from_end(align: Align) -> Layout {
    layout(Layout::right_to_left(align))
}

/// Draws `add`, things beside each other, over the room of `ui`, and scrolls along where they have no room. From the right it
/// begins at the right end. The row has the same ids both ways, so a field in it keeps the keyboard when the window turns.
pub fn scroll_row<R>(ui: &mut Ui, id: &'static str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let scroll = ScrollArea::horizontal().id_salt(id).auto_shrink([false, false]);
    let row_id = ui.scope_id().with((id, "row"));
    let row = UiBuilder::new().layout(from_start(Align::Center)).scope_id(row_id);
    if !from_right() {
        return scroll.show(ui, |ui| ui.scope_builder(row, add).inner).inner;
    }
    // The row gets the width it took in the last pass.
    let key = row_id.with("from the right");
    let room = ui.available_size();
    let (took, before) = ui.data(|d| d.get_temp::<(f32, f32)>(key)).unwrap_or((0.0, 0.0));
    let wide = took.max(room.x);
    let scroll = if (wide - before).abs() > 0.5 { scroll.horizontal_scroll_offset(wide - room.x) } else { scroll };
    let (out, takes) = scroll
        .show(ui, |ui| {
            // Counted from the left: egui scrolls to what goes over the right end only, and `ui` has the layout of the part.
            let all = ui.with_layout(Layout::left_to_right(Align::Min), |ui| ui.allocate_space(vec2(wide, room.y)).1).inner;
            let mut row = ui.new_child(row.max_rect(all));
            let out = add(&mut row);
            (out, row.min_rect().width().ceil())
        })
        .inner;
    if (takes - took).abs() > 0.5 {
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(key, (takes, wide)));
    out
}

/// The corner the next thing in the flow of `ui` begins at, counted as in a window that reads from the left: the left of
/// the room the flow has left. egui's own cursor has no left end in a line from the right.
pub fn next(ui: &Ui) -> Pos2 {
    ui.available_rect_before_wrap().min
}

/// `key` in a list or a row of choices whose next one stands to the right in English: Left and Right change places where the
/// next one stands to the left.
pub fn key(key: Key) -> Key {
    match key {
        Key::ArrowLeft if from_right() => Key::ArrowRight,
        Key::ArrowRight if from_right() => Key::ArrowLeft,
        key => key,
    }
}

/// Whether a line of `text` is set from the right: the window reads that way and the text has words that do. A name out of the
/// font, a number or code keeps its signs where they are written.
pub fn line_from_right(text: &str) -> bool {
    from_right() && text.chars().any(|c| reads_from_right(c) && !c.is_numeric())
}

/// Whether `c` belongs to a script that is written from the right: the blocks Unicode keeps for them.
fn reads_from_right(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

#[cfg(test)]
mod tests {
    use egui::{pos2, vec2};

    use super::*;

    #[test]
    fn a_room_turns_around_its_middle_and_twice_is_as_before() {
        let room = Rect::from_min_size(pos2(100.0, 10.0), vec2(200.0, 30.0));
        let sign = Rect::from_min_size(pos2(108.0, 12.0), vec2(16.0, 16.0));
        assert_eq!((Way::of(room).rect(sign), Way::of(room).anchor(Align2::LEFT_CENTER)), (sign, Align2::LEFT_CENTER));
        set(Direction::Rtl);
        let way = Way::of(room);
        let turned = way.rect(sign);
        assert_eq!(turned, Rect::from_min_size(pos2(276.0, 12.0), vec2(16.0, 16.0)));
        assert_eq!(way.rect(turned), sign);
        assert_eq!(way.pos(way.pos(pos2(130.0, 3.0))), pos2(130.0, 3.0));
        assert_eq!((way.anchor(Align2::LEFT_CENTER), way.anchor(Align2::CENTER_TOP)), (Align2::RIGHT_CENTER, Align2::CENTER_TOP));
        assert_eq!((key(Key::ArrowLeft), key(Key::ArrowUp)), (Key::ArrowRight, Key::ArrowUp));
        assert!(as_it_is(|| !Way::of(room).turns() && key(Key::ArrowLeft) == Key::ArrowLeft));
        assert!(Way::of(room).turns());
        assert!(
            line_from_right("حرف A") && !line_from_right("\u{2212}12") && !line_from_right("A.alt") && !line_from_right("\u{2212}\u{661}\u{662}")
        );
        set(Direction::Ltr);
        assert!(!line_from_right("حرف"));
    }

    /// Things of `sizes` in a row in a room 200 wide, after some frames: where each stands in the last pass, and whether that
    /// is where it stood in the frame before.
    fn row(direction: Direction, sizes: &[f32]) -> (Vec<Rect>, bool) {
        let mut frames = craft::ui::testing::Frames::new();
        frames.window(vec2(200.0, 60.0));
        let (mut now, mut before) = (Vec::new(), Vec::new());
        for _ in 0..6 {
            before = std::mem::take(&mut now);
            frames.frame(Vec::new(), |ui| {
                set(direction);
                now = scroll_row(ui, "row", |ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
                    sizes.iter().map(|wide| ui.allocate_space(vec2(*wide, 20.0)).1).collect()
                });
            });
        }
        set(Direction::Ltr);
        (now.clone(), now == before)
    }

    #[test]
    fn a_row_without_room_begins_at_its_right_end_and_rests_there() {
        for sizes in [&[50.0, 60.0][..], &[90.0, 90.0, 90.0]] {
            let (from_left, _) = row(Direction::Ltr, sizes);
            let (from_right, rests) = row(Direction::Rtl, sizes);
            assert!(rests, "{sizes:?}");
            let mirrored: Vec<Rect> =
                from_left.iter().map(|at| Rect::from_min_max(pos2(200.0 - at.right(), at.top()), pos2(200.0 - at.left(), at.bottom()))).collect();
            for (at, wanted) in from_right.iter().zip(&mirrored) {
                assert!((at.min - wanted.min).length() < 1.0 && (at.max - wanted.max).length() < 1.0, "{from_right:?} and not {mirrored:?}");
            }
        }
    }
}
