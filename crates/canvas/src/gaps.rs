//! 6.1.1 and 6.2.1 With the Text tool: three numbers under a gap, the right side of the letter before it, the kerning, and the
//! left side of the letter after it. Each is dragged, or clicked and typed. They stand under the gap at the text cursor, or
//! under the one above the pointer while that is below the line. With several letters selected, the two outer sides.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align2, Color32, CursorIcon, Event, FontId, Id, Key, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::controls::{Face, font_as};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::link::with_linked_metrics;
use glyphcraft_kit::state::{Camera, Mode, Tab};
use glyphcraft_kit::{Caret, Cx, Label, Place, TWO_MASTERS, TabId, fill, gap, icons, json, scrub, size, spell, t, told};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Lock, Locks, Side as OfKerning, locked_pair, locks};
use glyphcraft_spacing::{Field, Scope, derives_metrics_with, effective_key, glyph_metric, in_sync_with, outline_sidebearings};
use glyphcraft_widgets::fields::{Cursor, Num, trimmed};
use glyphcraft_widgets::pair_context::PairContext;

use crate::change::{Live, OfLetter, OfPair, OfSeveral, Target, Way};
use crate::plan::{Flow, Letter, Plan, Row};
use crate::{NUMBERS, Page, behind};

/// The space between a row and the numbers under it, and below them to the next row.
const APART: f32 = 5.0;
/// Below the numbers under every letter, while those show.
const BELOW_NUMBERS: f32 = 41.0;
const HIGH: f32 = 24.0;
const ICON: f32 = 14.0;
/// The room of a name of a master.
const NAME: f32 = 16.0;
/// Beside the icon and the number of a cell.
const INSET: f32 = 7.0;
/// The room of the field in which a number is typed.
const FIELD: f32 = 56.0;
/// How far the pointer goes before a press is a drag and no click.
const STARTS: f32 = 3.0;
/// At most this share of the em is one point of the pointer's way.
const FINE: f64 = 1000.0;
/// The room beside a column that its numbers stand in, one over the other.
const BESIDE: f32 = 66.0;

/// What a cell is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// The side of the letter that is read before the gap.
    Before,
    Kerning,
    /// The side of the letter that is read after it.
    After,
}

#[derive(Clone, Debug, PartialEq)]
enum Hold {
    /// It is dragged and typed.
    Free(Target),
    /// Something else sets it. What the pointer over it tells, and whether a link waits for Update Metrics.
    Set(String, bool),
    /// There is nothing to change here, and why.
    Off(&'static str),
}

/// A number under a gap.
#[derive(Clone, Debug)]
struct Cell {
    part: Part,
    icon: &'static str,
    /// What sets it, before the number: `auto`, or a link.
    link: Option<String>,
    value: Option<f64>,
    hold: Hold,
    name: Label<'static>,
    /// The letter whose side it is.
    of: Option<Place>,
    /// The kerning field was emptied: the pair or the context to delete.
    empties: Option<(&'static str, glyphcraft_kit::Value)>,
}

/// The numbers of one gap.
#[derive(Clone, Debug)]
struct Pill {
    caret: Caret,
    cells: Vec<Cell>,
    right_to_left: bool,
    /// The middle along the line, and the edge across it that is nearest to the letters, on the screen: under a line the
    /// x of their middle and their top; beside a column the y of their middle and the x of their side.
    middle: f32,
    top: f32,
    /// The column they stand beside, and whether the next one is at its right. `None` under a line.
    beside: Option<bool>,
    /// The foot of the row they belong to, and its baseline.
    foot: f32,
    baseline: f32,
    /// The gap itself, on the screen.
    gap: [f32; 2],
    /// Of a selection of several letters: no numbers, only how far they were changed.
    several: bool,
}

/// What stands at the gaps in this frame.
#[derive(Default)]
pub(crate) struct Out {
    pills: Vec<Pill>,
    /// The rooms of the side in hand, and whether it is the held one: from the edge of the letter to its outline.
    rooms: Vec<Shape>,
}

impl Out {
    /// Whether the numbers of this gap show, or lie where its value would stand.
    pub fn covers(&self, caret: Option<Caret>, value: Rect) -> bool {
        let near = |pill: &Pill| match pill.beside {
            None => pill.top < value.bottom() && (pill.middle - value.center().x).abs() < 90.0,
            Some(_) => (pill.middle - value.center().y).abs() < 60.0 && (pill.top - value.center().x).abs() < 90.0,
        };
        self.pills.iter().any(|pill| Some(pill.caret) == caret || near(pill))
    }

    /// The room of the side that is held, behind the letters.
    pub fn rooms(&self, ui: &Ui, page: &Page<'_>) {
        for room in &self.rooms {
            ui.painter().add(room.clone());
        }
    }
}

/// What stays where it is on the screen while a number is held.
#[derive(Clone, Copy, Debug)]
enum Stays {
    /// The edge of a letter where one reads out of it, or into it.
    Edge(Place, bool),
    /// The drawing of a letter, at this side.
    Drawing(Place, Field),
}

/// A number that is held, from the press to the release.
struct Drag {
    tab: TabId,
    caret: Caret,
    part: Part,
    /// The letter whose side it is.
    of: Option<Place>,
    target: Target,
    /// The number at the press.
    base: f64,
    from: Pos2,
    /// How much one point of the pointer's way to the right changes the number.
    by: f64,
    moved: bool,
    /// It was given up with Esc: the rest of the press does nothing.
    over: bool,
    sent: Option<(f64, bool)>,
    wide: bool,
    live: Rc<RefCell<Live>>,
    stays: Option<(Stays, Pos2)>,
}

/// A number that is typed.
struct Typing {
    tab: TabId,
    caret: Caret,
    part: Part,
    cursor: Cursor,
    /// The field, once it has the keys.
    field: Option<Id>,
}

#[derive(Default)]
pub(crate) struct Gaps {
    /// The gap the pointer chose, and the room of its numbers on the screen.
    chosen: Option<(TabId, Caret)>,
    room: Option<Rect>,
    /// Somebody types: the numbers are away until the pointer moves.
    away: bool,
    drag: Option<Drag>,
    typing: Option<Typing>,
}

/// How far below a row the numbers under its gaps begin.
fn begins(cx: &Cx<'_>) -> f32 {
    if cx.is_on(NUMBERS) { BELOW_NUMBERS } else { APART }
}

/// How far below a row the names of masters stand while one types: the numbers have their room above them.
pub(crate) fn below(cx: &Cx<'_>) -> f32 {
    begins(cx) + HIGH + 2.0
}

/// The room a row needs below it, on the screen, so that the numbers never lie on the next.
pub(crate) fn needs(cx: &Cx<'_>, tab: &Tab) -> f64 {
    let named = tab.lines().iter().any(|line| !line.own.is_empty());
    let deep = if tab.direction == glyphcraft_kit::Direction::TopToBottom { BESIDE } else { HIGH + if named { NAME } else { 0.0 } };
    f64::from(begins(cx) + deep + APART)
}

/// A side of a kerning pair as it is shown, with its color: a group, or a letter.
fn named(page: &Page<'_>, name: &str) -> (String, Color32) {
    if name.starts_with('@') { (name.to_owned(), page.look.hold) } else { (spell::written(page.cx.font(), name).trim().to_owned(), page.look.text) }
}

/// Where the pair of two letters is written to: as the locks say, and for the two letters alone.
pub(crate) fn pair_ways(index: &KernIndex, direction: Direction, master: &str, (first, second): (&str, &str)) -> Option<OfPair> {
    let now = locks(index, direction, master, first, second).ok()?;
    let way = |locks: Locks| {
        let names = locked_pair(index, direction, first, second, locks);
        let [one, other] = [names.0, names.1].map(|side| match side {
            OfKerning::Glyph(name) => name,
            OfKerning::Group(name) => format!("@{name}"),
        });
        let params = json!({ "left": one, "right": other, "master": master, "direction": direction.name() });
        Way { command: "kerning.setPair", params, names: [one, other] }
    };
    Some(OfPair { locks: way(now), alone: way(Locks { first: Lock::Open, second: Lock::Open }) })
}

/// The letter that is drawn at a place: of a ligature its first.
fn drawn<'a>(row: &'a Row, letter: &'a Letter) -> &'a Letter {
    letter.part_of.and_then(|first| row.letters.iter().find(|letter| letter.at.letter == first)).unwrap_or(letter)
}

/// The space before a letter and after it in units: its left and right side, or for one that stands in a column its top and
/// bottom. `None` for one without a drawing.
pub(crate) fn sides(cx: &Cx<'_>, doc: &DocState, letter: &Letter) -> Option<(f64, f64)> {
    let glyph = doc.font.glyph(&letter.glyph)?;
    let layer = glyph.layer(&letter.master)?;
    let path = cx.letters.outline(doc, &letter.glyph, &letter.master).filter(|path| !path.elements().is_empty())?;
    if letter.stands() {
        let value = |field| glyph_metric(&doc.font, glyph, &with_linked_metrics(&doc.font, glyph, layer), field).ok().flatten();
        return value(Field::Top).zip(value(Field::Bottom));
    }
    outline_sidebearings(&doc.font, glyph, layer, &path).ok().flatten()
}

/// The side of a letter where one reads out of it, or into it.
fn facing(letter: &Letter, out: bool) -> Field {
    match (letter.stands(), out) {
        (true, true) => Field::Bottom,
        (true, false) => Field::Top,
        _ if out == letter.right_to_left() => Field::Left,
        _ => Field::Right,
    }
}

/// The side at the start of a letter along its line, and the one at its end.
fn ends(letter: &Letter) -> [Field; 2] {
    if letter.stands() { [Field::Top, Field::Bottom] } else { [Field::Left, Field::Right] }
}

/// What sets a side other than a number: the words before the number, what to say about it, and whether it waits.
fn set_by(doc: &DocState, letter: &Letter, field: Field) -> Option<(Option<String>, String, bool)> {
    let glyph = doc.font.glyph(&letter.glyph)?;
    let layer = glyph.layer(&letter.master)?;
    let width = if letter.stands() { Field::VertWidth } else { Field::Width };
    // Components set the sides and the width of a line, not those of a column.
    if !letter.stands() && derives_metrics_with(&doc.font, behind::data(), glyph, layer) {
        return Some((Some(t("auto").to_owned()), "Its components set its sides".to_owned(), false));
    }
    let key = |field: Field| {
        effective_key(glyph, layer, field).map(|(scope, text)| {
            if scope == Scope::Local { format!("={}{text}", if text.starts_with('=') { "" } else { "=" }) } else { text.to_owned() }
        })
    };
    if let Some(key) = key(field) {
        let waits = behind::data().is_some_and(|data| in_sync_with(&doc.font, data, None, glyph, layer, field) == Some(false));
        let said = if waits { format!("Linked: {key}. It waits for Update Metrics") } else { format!("Linked: {key}") };
        return Some((Some(key), said, waits));
    }
    let key = key(width)?;
    let said = if letter.stands() { format!("Its height is linked: {key}") } else { format!("Its width is linked: {key}") };
    Some((None, said, false))
}

fn icon_of(field: Field) -> &'static str {
    match field {
        Field::Left => "side-left",
        Field::Top => "side-top",
        Field::Bottom => "side-bottom",
        _ => "side-right",
    }
}

fn name_of(field: Field) -> &'static str {
    match field {
        Field::Left => "Left Side",
        Field::Top => "Top Side",
        Field::Bottom => "Bottom Side",
        _ => "Right Side",
    }
}

fn of_several(field: Field) -> &'static str {
    match field {
        Field::Left => "Left Sides of the Selected Letters",
        Field::Top => "Top Sides of the Selected Letters",
        Field::Bottom => "Bottom Sides of the Selected Letters",
        _ => "Right Sides of the Selected Letters",
    }
}

fn side_cell(page: &Page<'_>, doc: &DocState, letter: &Letter, part: Part) -> Option<Cell> {
    let field = facing(letter, part == Part::Before);
    // The features put another glyph at that edge.
    if letter.more.iter().any(|more| !more.mark) {
        return None;
    }
    let (left, right) = sides(page.cx, doc, letter)?;
    let free = |of: Field| set_by(doc, letter, of).is_none();
    let [start, end] = ends(letter);
    let set = set_by(doc, letter, field);
    let (link, hold) = match set {
        Some((link, words, waits)) => (link, Hold::Set(words, waits)),
        None => {
            let sides = [Some(left).filter(|_| free(start)), Some(right).filter(|_| free(end))];
            (None, Hold::Free(Target::Letter(OfLetter { glyph: letter.glyph.clone(), master: letter.master.clone(), field, sides })))
        }
    };
    Some(Cell {
        part,
        icon: icon_of(field),
        link,
        value: Some(if field == start { left } else { right }),
        hold,
        name: fill!("{side} of {glyph}", side = Label::from(name_of(field)), glyph = letter.glyph),
        of: Some(letter.at),
        empties: None,
    })
}

fn kerning_cell(page: &Page<'_>, tab: &Tab, (before, after): (&Letter, &Letter), caret: Caret, right_to_left: bool) -> Option<Cell> {
    let index = page.kerning?;
    // Between a letter that stands and one that lies on its side no pair counts.
    if before.stands() != after.stands() {
        return None;
    }
    let mut cell = Cell {
        part: Part::Kerning,
        icon: if before.stands() { "kerning-vertical" } else { "kerning" },
        link: None,
        value: None,
        hold: Hold::Off(TWO_MASTERS),
        name: fill!("Kerning of {before} {after}", before = before.glyph, after = after.glyph),
        of: None,
        empties: None,
    };
    if before.master != after.master {
        return Some(cell);
    }
    let direction = match (before.stands(), right_to_left) {
        (true, _) => Direction::Vertical,
        (false, true) => Direction::Rtl,
        (false, false) => Direction::Ltr,
    };
    let (master, first, second) = (before.master.as_str(), before.glyph.as_str(), after.glyph.as_str());
    let ways = pair_ways(index, direction, master, (first, second))?;
    if tab.mode == Mode::Context {
        let found =
            if direction == Direction::Vertical { None } else { PairContext::at(index, direction, master, &tab.shown_line(caret.line), caret.at) };
        let Some(context) = found else {
            cell.hold = Hold::Off("Needs a pair with a letter beside it");
            return Some(cell);
        };
        cell.value = context.value;
        let params = context.set(None);
        let [first, second] = context.letters();
        let word = |key: &str| params.get(key).and_then(|word| word.as_str()).unwrap_or_default().to_owned();
        let locks = Way { command: "kerning.setContext", names: [word("first"), word("second")], params: params.clone() };
        let mut alone = Way { names: [first.to_owned(), second.to_owned()], ..locks.clone() };
        if let Some(params) = alone.params.as_object_mut() {
            params.insert("first".to_owned(), first.as_str().into());
            params.insert("second".to_owned(), second.as_str().into());
        }
        cell.hold = Hold::Free(Target::Pair(OfPair { locks, alone }));
        cell.empties = context.stored.then_some(("kerning.setContext", params));
        return Some(cell);
    }
    if let Ok(Some(applied)) = index.lookup(direction, master, first, second) {
        cell.value = Some(applied.value);
        // The pair that counts is the one the locks name.
        cell.empties = Some(("kerning.removePair", ways.locks.params.clone()));
    }
    cell.hold = Hold::Free(Target::Pair(ways));
    Some(cell)
}

impl Gaps {
    /// Whether the pointer or the keys belong to a number.
    pub fn busy(&self) -> bool {
        self.drag.is_some() || self.typing.is_some()
    }

    /// The gap that is held stays where it is on the screen, whatever changed before it in the line.
    pub fn stay(&self, cx: &Cx<'_>, plan: &Plan, camera: &mut Camera) {
        let (Some((stays, stood)), Some(doc)) = (self.drag.as_ref().and_then(|drag| drag.stays), cx.doc()) else { return };
        let Some((x, y)) = stays.at(plan, |letter| sides(cx, doc, letter)).filter(|_| camera.scale > 0.0) else { return };
        let (x, y) = plan.flow.to_canvas(x, y);
        camera.x = x - f64::from(stood.x) / camera.scale;
        camera.y = y - f64::from(stood.y) / camera.scale;
    }

    /// What stands under the gaps in this frame.
    pub fn find(&mut self, ui: &Ui, page: &Page<'_>) -> Out {
        let mut out = Out::default();
        let (Some(tab), Some(doc)) = (page.cx.tab(), page.cx.doc()) else { return out };
        if !page.cx.types_line() {
            return out;
        }
        self.typing = self.typing.take().filter(|typing| typing.tab == tab.id);
        if tab.text_selection().is_some() {
            self.chosen = None;
            out.pills = selected(page, doc, tab);
        } else {
            let caret = self.gap(ui, page, tab);
            if !self.away || self.busy() {
                out.pills = pill(page, doc, tab, caret).into_iter().collect();
            }
        }
        if let Some(drag) = self.drag.as_ref().filter(|drag| drag.moved && !drag.over) {
            out.rooms = rooms(page, doc, drag);
        }
        out
    }

    /// The gap whose numbers show: the one held or typed, the one above the pointer, or the cursor's.
    fn gap(&mut self, ui: &Ui, page: &Page<'_>, tab: &Tab) -> Caret {
        if let Some(held) = self.drag.as_ref().map(|drag| drag.caret).or(self.typing.as_ref().map(|typing| typing.caret)) {
            return held;
        }
        let (at, down) = ui.input(|input| (input.pointer.latest_pos(), input.pointer.any_down()));
        let own = self.chosen.filter(|(id, _)| *id == tab.id).map(|(_, caret)| caret);
        if down {
            return own.unwrap_or(tab.caret());
        }
        let begins = begins(page.cx);
        let deep = begins + HIGH + APART;
        let columns = page.plan.flow.columns();
        let deep = if columns { begins + BESIDE + APART } else { deep };
        let below = |at: &Pos2| {
            page.plan.rows.iter().find(|row| {
                let foot = page.screen(0.0, row.bottom);
                match page.plan.flow {
                    Flow::Lines => at.y >= foot.y && at.y < foot.y + deep && foot.y + begins + HIGH <= page.room.bottom(),
                    Flow::Columns { rightward } => {
                        let past = if rightward { at.x - foot.x } else { foot.x - at.x };
                        past >= 0.0 && past < deep
                    }
                }
            })
        };
        let chosen = at.filter(|at| ui.rect_contains_pointer(page.room) && page.room.contains(*at)).and_then(|at| {
            let row = below(&at)?;
            // On the way from the letters down to the numbers these stay, also where other gaps are nearer.
            let shown = own.unwrap_or(tab.caret());
            let along =
                |room: Rect| if columns { room.y_range().expand(gap::s()).contains(at.y) } else { room.x_range().expand(gap::s()).contains(at.x) };
            let near = self.room.is_some_and(along);
            if near && page.plan.caret(shown.line, shown.at).is_some_and(|(_, own)| std::ptr::eq(own, row)) {
                return Some(shown);
            }
            nearest(page, row, if columns { at.y } else { at.x })
        });
        self.chosen = chosen.map(|caret| (tab.id, caret));
        chosen.unwrap_or(tab.caret())
    }

    /// Draws the numbers and takes what the pointer does to them. `takes`: this pass reads the input.
    pub fn show(&mut self, ui: &mut Ui, page: &Page<'_>, out: &Out, takes: bool) {
        if takes {
            self.away(ui, page);
        }
        self.room = None;
        for (index, pill) in out.pills.iter().enumerate() {
            self.pill(ui, page, pill, (index, takes));
        }
        if takes {
            self.held(ui, page);
        }
        if self.drag.as_ref().is_some_and(|drag| drag.moved && !drag.over) {
            scrub::hide_pointer(ui);
        }
    }

    /// While one types the numbers are away, and the pointer brings them back.
    fn away(&mut self, ui: &Ui, page: &Page<'_>) {
        if !page.cx.types_line() || self.busy() || ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let (typed, moved) = ui.input(|input| {
            let types = |event: &Event| match event {
                Event::Text(_) | Event::Paste(_) => true,
                Event::Key { key, pressed: true, modifiers, .. } => {
                    let types =
                        [Key::Enter, Key::Backspace, Key::Delete, Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown, Key::Home, Key::End];
                    // With the others held the arrows change these numbers.
                    types.contains(key) && !modifiers.alt && !modifiers.ctrl && !modifiers.command
                }
                _ => false,
            };
            (input.events.iter().any(types), input.pointer.delta() != egui::Vec2::ZERO || input.pointer.any_pressed())
        });
        if typed || (moved && self.away) {
            self.away = typed;
            self.chosen = None;
            ui.ctx().request_repaint();
        }
    }

    fn pill(&mut self, ui: &mut Ui, page: &Page<'_>, pill: &Pill, (index, takes): (usize, bool)) {
        let look = &page.look;
        let tab = page.cx.tab().map(|tab| tab.id);
        let held = self.drag.as_ref().filter(|drag| Some(drag.tab) == tab && drag.caret == pill.caret && !drag.over && drag.moved);
        let held = held.map(|drag| (drag.part, drag.base, drag.sent.map_or(0.0, |(to, _)| to - drag.base)));
        let typed = self.typing.as_ref().filter(|typing| Some(typing.tab) == tab && typing.caret == pill.caret).map(|typing| typing.part);
        // How wide each is.
        let (words, small) = (FontId::proportional(size::WORDS), FontId::proportional(size::SMALL));
        let strong = font_as(ui, Face::Bold, size::WORDS);
        let wide = |text: &str, font: &FontId| ui.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font.clone(), Color32::BLACK)).size().x;
        struct Drawn {
            text: String,
            more: String,
            width: f32,
        }
        let drawn: Vec<Drawn> = pill
            .cells
            .iter()
            .map(|cell| {
                let holds = held.filter(|(part, ..)| *part == cell.part);
                let signed = |by: f64| if by > 0.0 { format!("+{}", trimmed(by, 1)) } else { trimmed(by, 1) };
                let number = cell.value.map(|value| trimmed(value, 1)).unwrap_or_default();
                let mut more = String::new();
                let text = match (pill.several, holds) {
                    (true, holds) => holds.map(|(_, _, by)| signed(by)).unwrap_or_default(),
                    (false, holds) => {
                        // What the font holds, not what the pointer asks for.
                        let by = holds.map_or(0.0, |(_, base, _)| cell.value.unwrap_or(0.0) - base);
                        if by != 0.0 {
                            more = signed(by);
                        }
                        cell.link.as_ref().map_or_else(|| number.clone(), |link| format!("{link} {number}"))
                    }
                };
                let icon = if matches!(cell.hold, Hold::Set(..)) { 0.0 } else { ICON };
                let mut width = 2.0 * INSET + icon;
                if typed == Some(cell.part) {
                    width += gap::xs() + FIELD - INSET / 2.0;
                } else if !text.is_empty() {
                    width += wide(&text, if holds.is_some() { &strong } else { &words }) + if icon > 0.0 { 3.0 } else { 0.0 };
                }
                if !more.is_empty() {
                    width += INSET + wide(&more, &small);
                }
                Drawn { text, more, width: width.ceil() }
            })
            .collect();
        // Under a line side by side; beside a column one over the other, all as wide as the widest.
        let widest = drawn.iter().map(|drawn| drawn.width).fold(0.0, f32::max);
        let high = HIGH * pill.cells.len() as f32;
        let rect = match pill.beside {
            None => {
                let whole: f32 = drawn.iter().map(|drawn| drawn.width).sum();
                // Inside the page, and beside the master and the size of the line below, which stand over it at the left.
                let heading = crate::letters::heading_end(ui, page, pill.foot, pill.top + HIGH).unwrap_or(page.room.left());
                let least = heading.min(page.room.right() - whole - gap::xs()) + gap::xs();
                let left = (pill.middle - whole / 2.0).min(page.room.right() - whole - gap::xs()).max(least).round();
                Rect::from_min_size(pos2(left, pill.top.round()), vec2(whole, HIGH))
            }
            Some(rightward) => {
                let left = if rightward { pill.top } else { pill.top - widest };
                let left = left.min(page.room.right() - widest - gap::xs()).max(page.room.left() + gap::xs()).round();
                let top = (pill.middle - high / 2.0).min(page.room.bottom() - high - gap::xs()).max(page.room.top() + gap::xs()).round();
                Rect::from_min_size(pos2(left, top), vec2(widest, high))
            }
        };
        self.room = Some(self.room.map_or(rect, |room| room.union(rect)));
        // Between the cells the press is not one on the line below.
        let id = ui.scope_id().with(("gap", index));
        ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::Default);
        ui.painter().rect(rect, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Outside);
        let mut next = rect.min;
        for (at, (cell, drawn)) in pill.cells.iter().zip(&drawn).enumerate() {
            let place = Rect::from_min_size(next, vec2(if pill.beside.is_some() { widest } else { drawn.width }, HIGH));
            next = if pill.beside.is_some() { place.left_bottom() } else { place.right_top() };
            if at > 0 && pill.beside.is_some() {
                ui.painter().hline(rect.left() + APART..=rect.right() - APART, place.top(), Stroke::new(1.0, look.line));
            } else if at > 0 {
                ui.painter().vline(place.left(), rect.top() + APART..=rect.bottom() - APART, Stroke::new(1.0, look.line));
            }
            let is_held = held.is_some_and(|(part, ..)| part == cell.part);
            let free = matches!(cell.hold, Hold::Free(_));
            let response = ui.interact(place, id.with(cell.part), Sense::click_and_drag());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, free, cell.name.shown()));
            let resize = if pill.beside.is_some() { CursorIcon::ResizeVertical } else { CursorIcon::ResizeHorizontal };
            let response = response.on_hover_cursor(if free { resize } else { CursorIcon::Default });
            let response = match &cell.hold {
                Hold::Set(words, _) => response.on_hover_text(told(words)),
                Hold::Off(words) => response.on_hover_text(told(words)),
                Hold::Free(_) => response,
            };
            if typed == Some(cell.part) {
                self.field(ui, page, cell, place, takes);
                continue;
            }
            let given_up = self.drag.as_ref().is_some_and(|drag| drag.over && drag.caret == pill.caret && drag.part == cell.part);
            let over = held.is_none() && free && (response.hovered() || response.is_pointer_button_down_on() || given_up);
            let inner = place.shrink(1.5);
            if is_held || over {
                ui.painter().rect_filled(inner, size::RADIUS - 1.5, if is_held { look.fill } else { look.soft });
            }
            let ink = match (&cell.hold, held.is_some()) {
                _ if is_held => look.on_hold,
                (_, true) | (Hold::Off(_), _) => look.pale,
                (Hold::Set(_, true), _) => look.warn,
                (Hold::Set(..), _) => look.quiet,
                _ => look.text,
            };
            let mut from = place.left() + INSET;
            if !matches!(cell.hold, Hold::Set(..)) {
                let color = if over {
                    look.hold
                } else if ink == look.text {
                    look.icon
                } else {
                    ink
                };
                icons::paint(ui.painter(), pos2(from + ICON / 2.0, place.center().y), cell.icon, ICON, color);
                from += ICON + 3.0;
            }
            if !drawn.text.is_empty() {
                let font = if is_held { strong.clone() } else { words.clone() };
                let written = ui.painter().text(pos2(from, place.center().y), Align2::LEFT_CENTER, &drawn.text, font, ink);
                let after = pos2(written.right() + INSET, place.center().y);
                ui.painter().text(after, Align2::LEFT_CENTER, &drawn.more, small.clone(), look.on_hold.gamma_multiply(0.75));
            }
            let pressed = takes && response.is_pointer_button_down_on() && ui.input(|input| input.pointer.primary_pressed());
            // A press and its release can come in one frame.
            let pressed = pressed || takes && self.drag.is_none() && response.clicked_by(egui::PointerButton::Primary);
            if pressed {
                self.press(ui, page, pill, cell);
            }
        }
        if let Some((Part::Kerning, ..)) = held {
            self.names(ui, page, pill, rect);
        }
    }

    /// The names of what the kerning is written to, at both sides of the gap: groups in the accent, letters in black.
    fn names(&self, ui: &Ui, page: &Page<'_>, pill: &Pill, numbers: Rect) {
        let Some(drag) = &self.drag else { return };
        let Target::Pair(pair) = &drag.target else { return };
        let mut names = if drag.wide { &pair.alone } else { &pair.locks }.names.clone();
        if pill.right_to_left {
            names.reverse();
        }
        let font = font_as(ui, Face::Bold, size::WORDS);
        let [left, right] = pill.gap;
        // At the foot of the row where the letters leave room, else beside the numbers.
        if pill.beside.is_some() {
            let at = [numbers.center_top() - vec2(0.0, gap::xs()), numbers.center_bottom() + vec2(0.0, gap::xs())];
            for ((name, at), align) in names.iter().zip(at).zip([Align2::CENTER_BOTTOM, Align2::CENTER_TOP]) {
                let (words, color) = named(page, name);
                ui.painter().text(at, align, words, font.clone(), color);
            }
            return;
        }
        let at = if pill.foot - pill.baseline >= 24.0 && pill.top > pill.foot {
            [pos2(left - gap::s(), pill.foot - gap::m()), pos2(right + gap::s(), pill.foot - gap::m())]
        } else {
            [pos2(numbers.left() - gap::s(), numbers.center().y), pos2(numbers.right() + gap::s(), numbers.center().y)]
        };
        for ((name, at), align) in names.iter().zip(at).zip([Align2::RIGHT_CENTER, Align2::LEFT_CENTER]) {
            let (words, color) = named(page, name);
            ui.painter().text(at, align, words, font.clone(), color);
        }
    }

    /// The cursor goes into the gap, so that the keys and the control bar are about the same pair, and the number is held.
    fn press(&mut self, ui: &Ui, page: &Page<'_>, pill: &Pill, cell: &Cell) {
        let (Some(tab), Some(from)) = (page.cx.tab(), ui.input(|input| input.pointer.press_origin().or(input.pointer.latest_pos()))) else { return };
        let (caret, of) = (pill.caret, cell.of);
        if tab.text_selection().is_none() {
            page.cx.change_tab(move |tab| {
                tab.set_caret(caret);
                tab.leave_text();
                // Undo is about the open letter: the one whose side is held.
                if let Some(of) = of {
                    tab.open_at(of);
                }
            });
        }
        let target = match &cell.hold {
            Hold::Free(target) => target.clone(),
            Hold::Off(words) => return page.cx.say((*words).to_owned()),
            Hold::Set(..) => return,
        };
        let Some((_, row)) = page.plan.caret(caret.line, caret.at) else { return };
        let em = page.cx.font().map_or(1000.0, |font| f64::from(font.units_per_em));
        let scale = row.scale * page.camera.scale;
        if !(scale > 0.0 && scale.is_finite()) {
            return;
        }
        let by = (em / FINE).min(1.0 / scale) * if pill.right_to_left { -1.0 } else { 1.0 };
        let stays = Stays::of(page.plan, row, caret, cell.part).and_then(|stays| {
            let doc = page.cx.doc()?;
            let (x, y) = stays.at(page.plan, |letter| sides(page.cx, doc, letter))?;
            Some((stays, page.screen(x, y) - page.room.min.to_vec2()))
        });
        self.drag = Some(Drag {
            tab: tab.id,
            caret,
            part: cell.part,
            of,
            target,
            base: if pill.several { 0.0 } else { cell.value.unwrap_or(0.0) },
            from,
            by,
            moved: false,
            over: false,
            sent: None,
            wide: false,
            live: Rc::default(),
            stays,
        });
        ui.ctx().request_repaint();
    }

    /// The number that is held follows the pointer until it is let go.
    fn held(&mut self, ui: &Ui, page: &Page<'_>) {
        let Some(drag) = &mut self.drag else { return };
        let here = page.cx.types_line() && page.cx.tab().is_some_and(|tab| tab.id == drag.tab);
        let (at, down, keys) = ui.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down(), input.modifiers));
        // Asked in each frame: Esc is for the drag then, and the Text tool stays.
        if scrub::row_drag_given_up(ui) && !drag.over {
            drag.over = true;
            let live = Rc::clone(&drag.live);
            page.cx.hand(move |session, _, _| live.borrow_mut().take_back(session));
        }
        if let Some(at) = at.filter(|_| here && !drag.over) {
            // Along the line: to the right, or down a column.
            let way = f64::from(if page.plan.flow.columns() { at.y - drag.from.y } else { at.x - drag.from.x });
            drag.moved |= way.abs() >= f64::from(STARTS);
            drag.wide = keys.alt;
            let to = value(drag.base, way * drag.by, keys.shift);
            let sent = (to, keys.alt && to != drag.base);
            if drag.moved && to.is_finite() && drag.sent.unwrap_or((drag.base, false)) != sent {
                drag.sent = Some(sent);
                let (live, target, base) = (Rc::clone(&drag.live), drag.target.clone(), drag.base);
                page.cx.hand(move |session, _, _| live.borrow_mut().show(session, &target, (base, to), sent.1));
            }
        }
        if drag.live.borrow().refused {
            drag.over = true;
        }
        if down && here {
            ui.ctx().request_repaint();
            return;
        }
        let Some(drag) = self.drag.take() else { return };
        if drag.moved && !drag.over {
            page.cx.hand(move |session, _, _| drag.live.borrow_mut().keep(session, &drag.target));
        } else if !drag.moved && !drag.over && here && !matches!(drag.target, Target::Several(_)) {
            self.typing = Some(Typing { tab: drag.tab, caret: drag.caret, part: drag.part, cursor: Cursor::default(), field: None });
        }
        ui.ctx().request_repaint();
    }

    /// The field in which a number is typed, in the place of the number.
    fn field(&mut self, ui: &mut Ui, page: &Page<'_>, cell: &Cell, place: Rect, takes: bool) {
        let Some(typing) = &mut self.typing else { return };
        let Hold::Free(target) = &cell.hold else {
            self.typing = None;
            return;
        };
        icons::paint(ui.painter(), pos2(place.left() + INSET + ICON / 2.0, place.center().y), cell.icon, ICON, page.look.icon);
        let room = Rect::from_min_size(pos2(place.left() + INSET + ICON + gap::xs(), place.top()), vec2(FIELD, HIGH));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(room).id_salt("gap number"));
        let name = cell.name.clone();
        let field = Num::maybe(&name, cell.value).plain().rest(1).of(name.english()).cursor(Some(typing.cursor.clone())).hands_back();
        let entered = field.entered(&mut inner, FIELD);
        let focused = ui.ctx().memory(|memory| memory.focused());
        if typing.cursor.granted() && typing.field.is_none() {
            typing.field = focused;
        }
        let left = typing.field.is_some() && focused != typing.field;
        match entered {
            Some(Some(to)) if to.is_finite() => {
                let (target, base) = (target.clone(), cell.value.unwrap_or(0.0));
                page.cx.typed(target.about(), move |session, _, _| {
                    let mut live = Live::default();
                    live.show(session, &target, (base, to), false).or_else(|| live.keep(session, &target))
                });
            }
            Some(None) => {
                if let Some((command, params)) = &cell.empties {
                    page.cx.run(command, params.clone());
                }
            }
            _ => {}
        }
        if takes && (left || entered.is_some()) {
            self.typing = None;
            ui.ctx().request_repaint();
        }
    }
}

/// The number after `by` was added: whole, with ⇧ the nearest ten. One that isn't whole stays until it changes by a unit.
fn value(base: f64, by: f64, tens: bool) -> f64 {
    if by.round() == 0.0 {
        base
    } else if tens {
        ((base + by) / 10.0).round() * 10.0
    } else {
        (base + by.round()).round()
    }
}

impl Stays {
    /// What stays while this number of a gap is held: the end of the letter before it, or the drawing of that letter while its
    /// own side is.
    fn of(plan: &Plan, row: &Row, caret: Caret, part: Part) -> Option<Stays> {
        let before = caret.at.checked_sub(1).map(|letter| Place { line: caret.line, letter });
        let after = Place { line: caret.line, letter: caret.at };
        if part == Part::Before {
            let (row, letter) = plan.letter(before?)?;
            let letter = drawn(row, letter);
            return Some(Stays::Drawing(letter.at, facing(letter, true)));
        }
        match before.filter(|before| row.letters.iter().any(|letter| letter.at == *before)) {
            Some(before) => Some(Stays::Edge(before, true)),
            None => Some(Stays::Edge(after, false)),
        }
    }

    /// Where that is on the canvas.
    fn at(self, plan: &Plan, sides: impl Fn(&Letter) -> Option<(f64, f64)>) -> Option<(f64, f64)> {
        match self {
            Stays::Edge(place, out) => {
                let (row, letter) = plan.letter(place)?;
                let [from, to] = letter.edges;
                Some((if out { to } else { from }, row.baseline))
            }
            Stays::Drawing(place, field) => {
                let (row, letter) = plan.letter(place)?;
                let (left, right) = sides(letter)?;
                let x = if field == ends(letter)[0] { letter.x + left * row.scale } else { letter.x + letter.advance - right * row.scale };
                Some((x, row.baseline))
            }
        }
    }
}

/// The gap of a row nearest to a place on the screen. Inside a ligature is none.
fn nearest(page: &Page<'_>, row: &Row, place: f32) -> Option<Caret> {
    let open = |at: &usize| row.letters.get(*at).is_none_or(|letter| letter.part_of.is_none());
    let moved = |at: usize| if page.plan.flow.columns() { 0.0 } else { page.tilt_at(row, row.first.saturating_add(at)).at(row.bottom) };
    let away = |at: usize| (along(page, row.gap(at) + moved(at)) - place).abs();
    // Of several at one place the last, as for the cursor.
    let at = (0..=row.letters.len()).rev().filter(open).min_by(|a, b| away(*a).total_cmp(&away(*b)))?;
    Some(Caret { line: row.line, at: row.first.saturating_add(at) })
}

/// Where `x` along the lines is on the screen: its x, or in columns its y.
fn along(page: &Page<'_>, x: f64) -> f32 {
    let at = page.screen(x, 0.0);
    if page.plan.flow.columns() { at.y } else { at.x }
}

/// The letters beside a gap that are drawn; one of them can stand in another row where a line wraps.
fn beside<'a>(page: &'a Page<'_>, caret: Caret) -> [Option<&'a Letter>; 2] {
    let letter = |at: Option<usize>| page.plan.letter(Place { line: caret.line, letter: at? }).map(|(row, letter)| drawn(row, letter));
    [letter(caret.at.checked_sub(1)), letter(Some(caret.at))]
}

/// Where the numbers of a gap stand; `None` out of sight.
fn placed(page: &Page<'_>, caret: Caret, cells: Vec<Cell>, several: bool) -> Option<Pill> {
    let (x, row) = page.plan.caret(caret.line, caret.at)?;
    let kerned = row.letters.iter().find(|letter| letter.at.letter == caret.at && letter.kern != 0.0);
    // The bar of the kerning, else the gap.
    let from = kerned.map_or(x, |letter| letter.edges[0] - if letter.right_to_left() { -letter.kern } else { letter.kern });
    let to = kerned.map_or(x, |letter| letter.edges[0]);
    // Under a line the numbers follow the slant of the cursor down to where they stand.
    let moved = if page.plan.flow.columns() { 0.0 } else { page.tilt_at(row, caret.at).at(row.bottom) };
    let [from, to] = [from, to].map(|x| along(page, x + moved));
    let room = page.room;
    let middle = (from + to) / 2.0;
    let right_to_left = page.plan.reads_left(caret.line, caret.at);
    let mut cells = cells;
    if right_to_left {
        cells.reverse();
    }
    let (head, foot, baseline) = (page.screen(0.0, row.top), page.screen(0.0, row.bottom), page.screen(0.0, row.baseline));
    let gap = [from.min(to), from.max(to)];
    let pill = match page.plan.flow {
        Flow::Lines => {
            if !room.x_range().contains(middle) || foot.y < room.top() || head.y > room.bottom() - HIGH {
                return None;
            }
            // Under a line that is higher than the page they stand at its foot.
            let top = (foot.y + begins(page.cx)).min(room.bottom() - HIGH - gap::xs());
            Pill { caret, cells, right_to_left, middle, top, beside: None, foot: foot.y, baseline: baseline.y, gap, several }
        }
        Flow::Columns { rightward } => {
            let out = !page.band(row.head, row.deep).intersects(room);
            if !room.y_range().contains(middle) || out {
                return None;
            }
            let top = foot.x + if rightward { begins(page.cx) } else { -begins(page.cx) };
            Pill { caret, cells, right_to_left, middle, top, beside: Some(rightward), foot: foot.x, baseline: baseline.x, gap, several }
        }
    };
    (!pill.cells.is_empty()).then_some(pill)
}

fn pill(page: &Page<'_>, doc: &DocState, tab: &Tab, caret: Caret) -> Option<Pill> {
    // Inside a ligature is no gap.
    let after = page.plan.letter(Place { line: caret.line, letter: caret.at });
    if after.is_some_and(|(_, letter)| letter.part_of.is_some()) {
        return None;
    }
    let [before, after] = beside(page, caret);
    let mut cells = Vec::new();
    if tab.mode != Mode::Kerning {
        cells.extend(before.and_then(|letter| side_cell(page, doc, letter, Part::Before)));
    }
    if tab.mode != Mode::Spacing
        && let (Some(before), Some(after)) = (before, after)
    {
        cells.extend(kerning_cell(page, tab, (before, after), caret, page.plan.reads_left(caret.line, caret.at)));
    }
    if tab.mode != Mode::Kerning {
        cells.extend(after.and_then(|letter| side_cell(page, doc, letter, Part::After)));
    }
    placed(page, caret, cells, false)
}

/// Under several selected letters: the outer side of the first and of the last. Every selected letter changes by the same.
fn selected(page: &Page<'_>, doc: &DocState, tab: &Tab) -> Vec<Pill> {
    if tab.mode == Mode::Kerning {
        return Vec::new();
    }
    let letters: Vec<&Letter> = tab
        .selected_letters()
        .into_iter()
        .flatten()
        .filter_map(|place| page.plan.letter(place).map(|(_, letter)| letter))
        .filter(|letter| letter.part_of.is_none())
        .collect();
    let (Some(first), Some(last)) = (letters.first(), letters.last()) else { return Vec::new() };
    // The end of the last letter, also where the selection goes on over the end of its line.
    let from = Caret { line: first.at.line, at: first.at.letter };
    let to = Caret { line: last.at.line, at: last.at.letter + 1 };
    let end = |letter: &Letter, part: Part| -> Option<Cell> {
        if letters.len() == 1 {
            return side_cell(page, doc, letter, part);
        }
        let field = facing(letter, part == Part::Before);
        let (mut by_master, mut linked): (Vec<(String, Vec<String>)>, Vec<&str>) = (Vec::new(), Vec::new());
        let standing = letter.stands();
        for letter in letters.iter().filter(|letter| letter.stands() == standing && sides(page.cx, doc, letter).is_some()) {
            // One that its components set is left out by the engine, which says so.
            if set_by(doc, letter, field).is_some_and(|(link, ..)| link.as_deref() != Some("auto")) {
                if !linked.contains(&letter.glyph.as_str()) {
                    linked.push(&letter.glyph);
                }
                continue;
            }
            let at = by_master.iter().position(|(master, _)| *master == letter.master);
            match at.and_then(|at| by_master.get_mut(at)) {
                Some((_, glyphs)) if glyphs.contains(&letter.glyph) => {}
                Some((_, glyphs)) => glyphs.push(letter.glyph.clone()),
                None => by_master.push((letter.master.clone(), vec![letter.glyph.clone()])),
            }
        }
        // The commands that add to a side are those of a line: in a column each letter gets its own number.
        let mut stand: Vec<(String, String, [f64; 2])> = Vec::new();
        if standing {
            for (master, glyphs) in &by_master {
                for name in glyphs {
                    let of = letters.iter().find(|letter| &letter.glyph == name && &letter.master == master);
                    if let Some((top, bottom)) = of.and_then(|letter| sides(page.cx, doc, letter)) {
                        stand.push((master.clone(), name.clone(), [top, bottom]));
                    }
                }
            }
        }
        let several = OfSeveral { letters: by_master, field, linked: linked.len(), stand };
        (!several.letters.is_empty()).then(|| Cell {
            part,
            icon: icon_of(field),
            link: None,
            value: None,
            hold: Hold::Free(Target::Several(several)),
            name: of_several(field).into(),
            of: None,
            empties: None,
        })
    };
    let several = letters.len() > 1;
    let mut pills: Vec<Pill> = [(from, end(first, Part::After)), (to, end(last, Part::Before))]
        .into_iter()
        .filter_map(|(caret, cell)| placed(page, caret, cell.into_iter().collect(), several))
        .collect();
    // In small text the two would lie on each other.
    if let [one, other] = pills.as_mut_slice() {
        let least = if one.beside.is_some() {
            HIGH + 4.0
        } else if several {
            60.0
        } else {
            76.0
        };
        let (left, right) = if one.middle <= other.middle { (one, other) } else { (other, one) };
        let missing = least - (right.middle - left.middle);
        if left.top == right.top && missing > 0.0 {
            left.middle -= missing / 2.0;
            right.middle += missing / 2.0;
        }
    }
    pills
}

/// The rooms of the side in hand at every letter that changes with it.
fn rooms(page: &Page<'_>, doc: &DocState, drag: &Drag) -> Vec<Shape> {
    // Under several selected letters the selection says which change.
    let Target::Letter(of) = &drag.target else { return Vec::new() };
    let field = of.field;
    let changes = |letter: &Letter| of.glyph == letter.glyph && of.master == letter.master;
    let mut rooms = Vec::new();
    for row in &page.plan.rows {
        if !page.band(row.top, row.bottom).intersects(page.room) {
            continue;
        }
        for letter in row.letters.iter().filter(|letter| letter.part_of.is_none() && changes(letter)) {
            let Some((left, right)) = sides(page.cx, doc, letter) else { continue };
            let end = letter.x + letter.advance;
            let [start, _] = ends(letter);
            let at_start = (field == start || drag.wide).then_some((letter.x, letter.x + left * row.scale));
            let at_end = (field != start || drag.wide).then_some((end - right * row.scale, end));
            for (from, to) in [at_start, at_end].into_iter().flatten() {
                let color = if drag.of == Some(letter.at) { page.look.side } else { page.look.side.gamma_multiply(0.45) };
                rooms.push(page.leaning(page.tilt(row, letter), (from, to), (row.top, row.bottom), color));
            }
        }
    }
    rooms
}
