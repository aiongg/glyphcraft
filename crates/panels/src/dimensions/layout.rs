//! Where the letters, their cuts and the numbers stand. No drawing.

use egui::{Pos2, Rect, pos2};

use super::arrangement as a;

/// What a cut shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub id: u32,
    /// Its two ends in font units, where they are known.
    pub ends: Option<[(f64, f64); 2]>,
    /// The thickness; `None` while the stroke is gone or the letter not drawn.
    pub thickness: Option<f64>,
    pub target: Option<f64>,
}

/// A letter as the engine lists it.
#[derive(Clone, Debug)]
pub struct Letter {
    pub glyph: String,
    pub cuts: Vec<Cut>,
    /// The layer its drawing is taken from: that of the master, else that of the nearest master that draws it.
    pub layer: String,
    /// Whether that is the master's.
    pub drawn: bool,
    /// The box around the drawing, or an empty room of the advance, in font units with y upwards.
    pub bounds: [f64; 4],
}

/// A number with its leading line.
#[derive(Clone, Debug)]
pub struct Number {
    pub cut: Cut,
    pub above: bool,
    /// The middle of the number.
    pub at: Pos2,
    /// From the middle of the cut to the number.
    pub lead: Vec<Pos2>,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub letter: Letter,
    /// Where the origin of the glyph stands, and points for one font unit.
    pub origin: Pos2,
    pub scale: f32,
    /// All the letter takes with its numbers.
    pub room: Rect,
    pub numbers: Vec<Number>,
}

#[derive(Default)]
pub struct Layout {
    /// The letters in the order they are read.
    pub cells: Vec<Cell>,
    pub height: f32,
}

/// What the layout depends on beside the letters.
pub struct Of {
    pub width: f32,
    pub units_per_em: f64,
    /// The targets show below the numbers.
    pub targets: bool,
    pub from_right: bool,
    /// The glyph and cut whose target is typed.
    pub typing: Option<(String, u32)>,
}

/// Whether the number of a cut stands above the line of letters.
fn above(ends: [(f64, f64); 2], bounds: [f64; 4]) -> bool {
    let [(x0, y0), (x1, y1)] = ends;
    let height = ((y0 + y1) / 2.0 - bounds[1]) / (bounds[3] - bounds[1]).max(1.0);
    // A cut that runs upwards crosses a level stroke.
    if (y1 - y0).abs() > (x1 - x0).abs() { height >= a::ABOVE_LEVEL } else { height > a::BELOW_UPRIGHT }
}

/// Centers near the wanted ones that never touch.
fn spread(want: &[f32], wide: &[f32]) -> Vec<f32> {
    let mut order: Vec<usize> = (0..want.len()).collect();
    order.sort_by(|x, y| want.get(*x).unwrap_or(&0.0).total_cmp(want.get(*y).unwrap_or(&0.0)));
    // Numbers that touch move as one block, around the middle of where they want to be.
    let mut blocks: Vec<(Vec<usize>, f32, f32)> = Vec::new();
    for at in order {
        let width = wide.get(at).copied().unwrap_or(0.0);
        let mut block = (vec![at], want.get(at).copied().unwrap_or(0.0) - width / 2.0, width);
        while let Some(before) = blocks.pop() {
            if before.1 + before.2 + a::APART <= block.1 {
                blocks.push(before);
                break;
            }
            let mut items = before.0;
            items.extend(block.0);
            let width = before.2 + a::APART + block.2;
            let from = mean_start(&items, want, wide);
            block = (items, from, width);
        }
        blocks.push(block);
    }
    let mut out = vec![0.0; want.len()];
    for (items, mut from, _) in blocks {
        for item in items {
            let own = wide.get(item).copied().unwrap_or(0.0);
            if let Some(center) = out.get_mut(item) {
                *center = from + own / 2.0;
            }
            from += own + a::APART;
        }
    }
    out
}

/// Where a block of numbers starts, so that together they move as little as they can.
fn mean_start(items: &[usize], want: &[f32], wide: &[f32]) -> f32 {
    let (mut from, mut sum) = (0.0, 0.0);
    for item in items {
        let own = wide.get(*item).copied().unwrap_or(0.0);
        sum += want.get(*item).copied().unwrap_or(0.0) - own / 2.0 - from;
        from += own + a::APART;
    }
    sum / items.len().max(1) as f32
}

pub fn text(value: f64) -> String {
    glyphcraft_widgets::fields::trimmed(value.round(), 0).replace('-', "−")
}

/// About how wide a number is.
fn wide(cut: &Cut, targets: bool) -> f32 {
    let long = |value: Option<f64>| value.map_or(1, |value| text(value).chars().count());
    let chars = long(cut.thickness).max(if targets { long(cut.target) } else { 1 });
    let digits = chars as f32 * a::NUMBER * 0.52;
    // The field of the target is as wide as that for any short number.
    if targets { digits.max(a::TARGET[0]) } else { digits }
}

/// A letter measured for one scale: its numbers and how far it reaches from the origin.
struct Measured {
    letter: Letter,
    /// The cut, whether above, the x of its middle and of its number, from the origin.
    numbers: Vec<(Cut, bool, f32, f32)>,
    left: f32,
    right: f32,
}

fn measured(letter: &Letter, scale: f32, targets: bool) -> Measured {
    let mut left = letter.bounds[0] as f32 * scale;
    let mut right = letter.bounds[2] as f32 * scale;
    let mut numbers = Vec::new();
    for up in [true, false] {
        let side: Vec<(&Cut, f32)> = (letter.cuts.iter())
            .filter_map(|cut| {
                let ends = cut.ends?;
                (above(ends, letter.bounds) == up).then(|| (cut, (ends[0].0 + ends[1].0) as f32 / 2.0 * scale))
            })
            .collect();
        let want: Vec<f32> = side.iter().map(|(_, x)| *x).collect();
        let widths: Vec<f32> = side.iter().map(|(cut, _)| wide(cut, targets)).collect();
        for (((cut, mid), at), width) in side.into_iter().zip(spread(&want, &widths)).zip(&widths) {
            left = left.min(at - width / 2.0);
            right = right.max(at + width / 2.0);
            numbers.push((cut.clone(), up, mid, at));
        }
    }
    // The order of Tab: from left to right.
    numbers.sort_by(|x, y| x.3.total_cmp(&y.3));
    Measured { letter: letter.clone(), numbers, left, right }
}

/// What a letter takes in every master, so that it keeps its place when the master changes.
struct Room {
    wide: f32,
    /// How far it reaches above and below the baseline.
    top: f32,
    bottom: f32,
    /// A number stands above the line of letters.
    above: bool,
}

impl Room {
    fn add(&mut self, one: &Measured, scale: f32) {
        self.wide = self.wide.max(one.right - one.left);
        self.top = self.top.max(one.letter.bounds[3] as f32 * scale);
        self.bottom = self.bottom.max(-one.letter.bounds[1] as f32 * scale);
        self.above |= one.numbers.iter().any(|number| number.1);
    }
}

/// Each letter as it is shown, with its room.
fn rooms(letters: &[Letter], others: &[Vec<Letter>], scale: f32, targets: bool) -> Vec<(Measured, Room)> {
    let room_of = |letter: &Letter| {
        let shown = measured(letter, scale, targets);
        let mut room = Room { wide: 0.0, top: 0.0, bottom: 0.0, above: false };
        room.add(&shown, scale);
        for other in others.iter().filter_map(|master| master.iter().find(|other| other.glyph == letter.glyph)) {
            room.add(&measured(other, scale, targets), scale);
        }
        (shown, room)
    };
    letters.iter().map(room_of).collect()
}

/// How many letters stand in each line of at most `width`.
fn broken(rooms: &[(Measured, Room)], width: f32) -> Vec<usize> {
    let mut lines: Vec<usize> = Vec::new();
    let mut taken = 0.0;
    for (_, room) in rooms {
        match lines.last_mut() {
            Some(count) if taken + GAP_MIN + room.wide <= width - 2.0 * a::PAD => {
                taken += GAP_MIN + room.wide;
                *count += 1;
            }
            _ => {
                taken = room.wide;
                lines.push(1);
            }
        }
    }
    lines
}

const GAP_MIN: f32 = *a::GAP.start();

/// The places of `letters`, those of the master shown. `others` are the same letters in the other masters.
pub fn layout(letters: &[Letter], others: &[Vec<Letter>], of: &Of) -> Layout {
    let factor = (of.width / a::WIDTH).max(0.1);
    let em = of.units_per_em.max(1.0) as f32;
    let scale = a::EM * factor / em;
    let all = rooms(letters, others, scale, of.targets);
    // A wider panel breaks the lines where the panel of the usual width does.
    let count = if factor > 1.0 { broken(&rooms(letters, others, a::EM / em, of.targets), a::WIDTH) } else { broken(&all, of.width) };
    let mut rest = all.into_iter();
    let mut out = Layout::default();
    let mut y = a::TOP;
    let below = if of.targets { 2.0 } else { 1.0 } * a::NUMBER_LINE;
    for count in count {
        let line: Vec<(Measured, Room)> = rest.by_ref().take(count).collect();
        let top = line.iter().map(|(_, room)| room.top).fold(0.0, f32::max);
        let bottom = line.iter().map(|(_, room)| room.bottom).fold(0.0, f32::max);
        let up = if line.iter().any(|(_, room)| room.above) { below + a::LEAD } else { 4.0 };
        let base = y + up + top;
        let under = base + bottom + a::LEAD;
        let total: f32 = line.iter().map(|(_, room)| room.wide).sum();
        let room = of.width - 2.0 * a::PAD - total;
        let gap = (room / (line.len().saturating_sub(1)).max(1) as f32).min(a::GAP.end() * factor.max(1.0)).max(2.0);
        let mut x = a::PAD;
        let typed_below = line.iter().any(|(cell, _)| {
            cell.numbers
                .iter()
                .any(|number| !number.1 && of.typing.as_ref().is_some_and(|(glyph, id)| *glyph == cell.letter.glyph && *id == number.0.id))
        });
        for (cell, place) in line {
            let start = if of.from_right { of.width - x - place.wide } else { x };
            x += place.wide + gap;
            // A letter narrower than its place stands in the middle of it.
            let left = start + (place.wide - (cell.right - cell.left)) / 2.0;
            let origin = pos2(left - cell.left, base);
            let numbers = (cell.numbers.into_iter())
                .filter_map(|(cut, above, mid, at)| {
                    let ends = cut.ends?;
                    let mid = pos2(origin.x + mid, base - (ends[0].1 + ends[1].1) as f32 / 2.0 * scale);
                    let x = origin.x + at;
                    // The measured number, then the target below it.
                    let (end, middle) = if above {
                        let end = y + below + 3.0;
                        (end, y + 0.5 * a::NUMBER_LINE + 1.0)
                    } else {
                        (under - 1.0, under + 0.5 * a::NUMBER_LINE + 1.0)
                    };
                    let bend = if above { end + a::BEND } else { end - a::BEND };
                    let lead = if (x - mid.x).abs() > 0.6 { vec![mid, pos2(mid.x, bend), pos2(x, end)] } else { vec![mid, pos2(mid.x, end)] };
                    Some(Number { cut, above, at: pos2(x, middle), lead })
                })
                .collect();
            let room = Rect::from_min_max(pos2(start - 4.0, y - 3.0), pos2(start + place.wide + 4.0, under + below + 4.0));
            out.cells.push(Cell { letter: cell.letter, origin, scale, room, numbers });
        }
        y = under + below + a::BETWEEN + if typed_below { 8.0 } else { 0.0 };
    }
    out.height = (y - a::BETWEEN + 6.0).max(0.0);
    out
}

/// A place in the drawing of a cell, from font units.
pub fn place(cell: &Cell, (x, y): (f64, f64)) -> Pos2 {
    pos2(cell.origin.x + x as f32 * cell.scale, cell.origin.y - y as f32 * cell.scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_never_touch() {
        for want in [vec![10.0, 10.0, 10.0], vec![0.0, 30.0, 31.0, 32.0, 90.0], vec![5.0, 3.0]] {
            let wide = vec![20.0; want.len()];
            let mut got = spread(&want, &wide);
            got.sort_by(f32::total_cmp);
            assert!(got.windows(2).all(|pair| matches!(pair, [a, b] if b - a >= 20.0 + a::APART - 0.01)), "{got:?}");
        }
    }
}
