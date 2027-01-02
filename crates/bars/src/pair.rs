//! 19.2.3 With the Text tool: the pair beside the cursor. Its kerning value and mode in the middle, at both sides the letter,
//! its group and its lock.

use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::message;
use glyphcraft_kit::state::Mode;
use glyphcraft_kit::{Cx, Part, Place, TWO_MASTERS, Ui, Value, json, t, way};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Lock, Position, Side, facing, locked_pair, locks};
use glyphcraft_widgets::choose::{Row, choose};
use glyphcraft_widgets::fields::{Line, Num};
use glyphcraft_widgets::pair_context::PairContext;

use crate::grid::{self, Column, Fit, Group, line};
use crate::letter::group_menu;

#[derive(Clone, Copy)]
enum Field {
    Name(End),
    Group(End),
    Kerning,
    Mode,
}

/// Which letter of the pair.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Left,
    Right,
}

const COLUMNS: &Group<Field> = &[
    Column::two(122.0, Field::Name(End::Left), Field::Group(End::Left)),
    Column::two(150.0, Field::Kerning, Field::Mode),
    Column::two(122.0, Field::Name(End::Right), Field::Group(End::Right)),
];
/// The same in a window that reads from the right: the left letter stays at the left.
const COLUMNS_FROM_RIGHT: &Group<Field> = &[
    Column::two(122.0, Field::Name(End::Right), Field::Group(End::Right)),
    Column::two(150.0, Field::Kerning, Field::Mode),
    Column::two(122.0, Field::Name(End::Left), Field::Group(End::Left)),
];
/// The name of a letter and the kerning value.
const NAME: f32 = 93.0;
const VALUE: f32 = 88.0;
const LOCK: f32 = 24.0;

const MODES: [(Mode, &str); 4] =
    [(Mode::Both, "Kerning & Spacing"), (Mode::Kerning, "Kerning"), (Mode::Spacing, "Spacing"), (Mode::Context, "Context Kerning")];

#[derive(Default)]
pub struct Pair {
    /// The kerning of the font, and the revision it was last compared with.
    index: Option<((u64, u64), KernIndex)>,
    more: bool,
}

/// The two letters, and what counts between them. The first is the one read first: in a line from right to left it stands
/// at the right.
struct Found {
    direction: Direction,
    /// The lines of the tab are columns.
    columns: bool,
    /// The two letters are shown in different masters.
    apart: bool,
    first: Option<String>,
    second: Option<String>,
    master: Option<String>,
    groups: [Option<String>; 2],
    locks: [Lock; 2],
    value: Option<f64>,
    /// The pair whose value counts, and the one a typed value is for.
    counts: Option<(String, String)>,
    writes: Option<(String, String)>,
    /// In the mode Context Kerning, what counts beside the letters around the pair.
    context: Option<PairContext>,
    of: String,
}

fn word(side: Side) -> String {
    match side {
        Side::Glyph(name) => name,
        Side::Group(name) => format!("@{name}"),
    }
}

impl Pair {
    fn found(&mut self, cx: &Cx<'_>) -> Found {
        let (mut first, mut second, mut direction) = (None, None, Direction::Ltr);
        // Several selected letters are no pair: the fields are gray then.
        if let Some(tab) = cx.tab().filter(|tab| tab.text_selection().is_none()) {
            let caret = tab.caret();
            let letter = |letter| tab.shown_letter(Place { line: caret.line, letter }).map(str::to_owned);
            first = caret.at.checked_sub(1).and_then(letter);
            second = letter(caret.at);
            direction = match tab.shown.pair_stands {
                [Some(true), Some(true) | None] | [None, Some(true)] => Direction::Vertical,
                [None, None] if tab.shown.columns => Direction::Vertical,
                _ if tab.shown.right_to_left => Direction::Rtl,
                _ => Direction::Ltr,
            };
            // An upright letter beside one on its side has no pair with it.
            if let [Some(one), Some(other)] = tab.shown.pair_stands
                && one != other
            {
                first = None;
                second = None;
            }
        }
        if let Some(doc) = cx.doc()
            && self.index.as_ref().is_none_or(|(of, _)| *of != (doc.id, doc.revision))
        {
            let index = self.index.take().map(|(_, index)| index).filter(|index| index.is_current(&doc.font));
            self.index = Some(((doc.id, doc.revision), index.unwrap_or_else(|| KernIndex::new(&doc.font))));
        }
        let shared = cx.tab().map_or_else(|| cx.master(), |tab| cx.master_beside(tab.caret()));
        let apart = cx.tab().is_some() && shared.is_none();
        let master = shared.map(str::to_owned);
        let mut found = Found {
            of: format!("{first:?} {second:?} {master:?} {direction:?}"),
            direction,
            columns: cx.tab().is_some_and(|tab| tab.shown.columns),
            apart,
            first,
            second,
            master,
            groups: [None, None],
            locks: [Lock::Ungrouped, Lock::Ungrouped],
            value: None,
            counts: None,
            writes: None,
            context: None,
        };
        let Some((_, index)) = &self.index else { return found };
        let group = |letter: &Option<String>, at: Position| index.group(letter.as_deref()?, facing(direction, at)).map(str::to_owned);
        found.groups = [group(&found.first, Position::First), group(&found.second, Position::Second)];
        if let (Some(left), Some(right), Some(master)) = (&found.first, &found.second, &found.master)
            && let Ok(now) = locks(index, direction, master, left, right)
        {
            found.locks = [now.first, now.second];
            let (first, second) = locked_pair(index, direction, left, right, now);
            found.writes = Some((word(first), word(second)));
            if let Ok(Some(applied)) = index.lookup(direction, master, left, right) {
                found.value = Some(applied.value);
                // A stored group has its side in its name, which the commands don't take.
                let name = |stored: &str, letter: &str, group: &Option<String>| match group {
                    Some(group) if stored != letter => format!("@{group}"),
                    _ => letter.to_owned(),
                };
                let [of_first, of_second] = &found.groups;
                found.counts = Some((name(applied.first, left, of_first), name(applied.second, right, of_second)));
            }
        }
        if let Some(tab) = cx.tab().filter(|tab| tab.mode == Mode::Context && direction != Direction::Vertical && tab.text_selection().is_none())
            && let Some(master) = &found.master
        {
            let caret = tab.caret();
            found.context = PairContext::at(index, direction, master, &tab.shown_line(caret.line), caret.at);
        }
        found
    }
}

impl Part for Pair {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        line(ui);
        let found = self.found(cx);
        let mode = cx.tab().map_or(Mode::Both, |tab| tab.mode);
        let columns = if way::from_right() && found.direction != Direction::Vertical { COLUMNS_FROM_RIGHT } else { COLUMNS };
        grid::show(ui, &[columns], Fit::default(), &mut self.more, |ui, field| match field {
            Field::Name(end) => {
                let name = match (end, found.direction == Direction::Vertical) {
                    (End::Left, false) => "Left Letter",
                    (End::Right, false) => "Right Letter",
                    (End::Left, true) => "Upper Letter",
                    (End::Right, true) => "Lower Letter",
                };
                let letter = if found.is_first(end) { &found.first } else { &found.second };
                let _ = Line::new(name, Some(letter.as_deref().unwrap_or(""))).enabled(false).tip(name).show(ui, NAME);
            }
            Field::Group(end) => found.group(ui, cx, end),
            Field::Kerning => found.kerning(ui, cx, mode),
            Field::Mode => {
                let rows = MODES.map(|(_, name)| Row { name: t(name).to_owned(), ..Row::default() });
                let now = MODES.iter().position(|(of, _)| *of == mode).unwrap_or(0);
                let width = ui.available_width();
                if let Some((mode, _)) = choose(ui, "Mode", now, &rows, true, width, None).and_then(|at| MODES.get(at)) {
                    cx.change_tab(|tab| tab.mode = *mode);
                }
            }
        });
    }
}

impl Found {
    fn is_first(&self, end: End) -> bool {
        (end == End::Left) == (self.direction != Direction::Rtl)
    }

    /// The name under which the kerning field is entered.
    fn kerning_field(&self) -> String {
        format!("kerning of {}", self.of)
    }

    fn icon(&self) -> &'static str {
        // Where there is no pair, the way of the lines counts.
        let pair = self.first.is_some() && self.second.is_some();
        if self.direction == Direction::Vertical || self.columns && !pair { "kerning-vertical" } else { "kerning" }
    }

    /// Runs a kerning command about a pair in this master.
    fn run(&self, cx: &Cx<'_>, command: &'static str, (left, right): (&str, &str), more: Value) {
        let mut params = json!({ "left": left, "right": right, "master": self.master, "direction": self.direction.name() });
        if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
            params.extend(more);
        }
        cx.enter(self.kerning_field(), command, params);
    }

    fn kerning(&self, ui: &mut Ui, cx: &Cx<'_>, mode: Mode) {
        ui.add_space((ui.available_width() - VALUE) / 2.0);
        if mode == Mode::Context {
            let context = self.context.as_ref();
            let tip = match context {
                Some(context) if context.stored => "Kerning beside these letters. Empty the field to delete it.",
                Some(_) => "Kerning that counts only with the letters that follow. Now the ordinary kerning counts here.",
                None if self.apart => TWO_MASTERS,
                None => "Needs a pair with a letter beside it",
            };
            let field = Num::maybe("Kerning", context.and_then(|context| context.value)).icon(self.icon()).from_empty(0.0).rest(1);
            let entered = field.enabled(context.is_some()).tip(tip).of(&self.of).entered(ui, VALUE);
            if let (Some(value), Some(context)) = (entered, context)
                && (value.is_some() || context.stored)
            {
                cx.enter(self.kerning_field(), "kerning.setContext", context.set(value));
            }
            message::refused_at(ui, cx, &self.kerning_field(), ui.min_rect());
            return;
        }
        let entered = Num::maybe("Kerning", self.value)
            .icon(self.icon())
            .from_empty(0.0)
            .rest(1)
            .enabled(self.writes.is_some() && mode != Mode::Spacing)
            .of(&self.of);
        let entered = if self.apart { entered.tip(TWO_MASTERS) } else { entered };
        match (entered.entered(ui, VALUE), &self.writes, &self.counts) {
            (Some(Some(value)), Some((left, right)), _) => self.run(cx, "kerning.setPair", (left, right), json!({ "value": value })),
            (Some(None), _, Some((left, right))) => self.run(cx, "kerning.removePair", (left, right), json!({})),
            _ => {}
        }
        message::refused_at(ui, cx, &self.kerning_field(), ui.min_rect());
    }

    fn group(&self, ui: &mut Ui, cx: &Cx<'_>, end: End) {
        let ([first, second], [first_lock, second_lock]) = (&self.groups, self.locks);
        let (letter, group, lock, side) =
            if self.is_first(end) { (&self.first, first, first_lock, "left") } else { (&self.second, second, second_lock, "right") };
        // The pair meets at the right side of the left letter.
        let upright = self.direction == Direction::Vertical;
        let (name, command) = match (end, upright) {
            (End::Left, false) => ("Right Group of the Left Letter", "kerning.setRightGroup"),
            (End::Right, false) => ("Left Group of the Right Letter", "kerning.setLeftGroup"),
            (End::Left, true) => ("Bottom Group of the Upper Letter", "kerning.setBottomGroup"),
            (End::Right, true) => ("Top Group of the Lower Letter", "kerning.setTopGroup"),
        };
        let now = group.as_deref().unwrap_or("");
        let width = ui.available_width() - LOCK - 5.0;
        let (entered, field) = Line::new(name, Some(now)).group().own_menu().enabled(letter.is_some()).of(&self.of).tip(name).shown(ui, width);
        let facing = match end {
            End::Left => "right",
            End::Right => "left",
        };
        if !upright {
            group_menu(ui, cx, &field, facing, group.as_deref());
        }
        if let Some(new) = entered.filter(|new| new.trim() != now) {
            cx.enter(format!("{name} of {}", self.of), command, json!({ "glyphs": [letter], "group": new.trim() }));
        }
        message::refused_at(ui, cx, &format!("{name} of {}", self.of), ui.min_rect());
        ui.add_space(5.0);
        let (icon, tip, command) = match lock {
            Lock::Closed => ("lock", "The value counts for the whole group. Click for a value of this letter alone.", "kerning.addException"),
            Lock::Open => ("lock-open", "The value counts only for this letter. Click to use that of the group.", "kerning.removeException"),
            Lock::Ungrouped => return,
        };
        if icon_button(ui, icon, tip, self.writes.is_some())
            && let (Some(left), Some(right)) = (&self.first, &self.second)
        {
            self.run(cx, command, (left, right), json!({ "side": side }));
        }
    }
}
