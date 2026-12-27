//! 19.2.3 With the Text tool: the pair beside the cursor. Its kerning value and mode in the middle, at both sides the letter,
//! its group and its lock.

use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::state::Mode;
use glyphcraft_kit::{Cx, Part, Ui, Value, json};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Lock, Position, Side, facing, locked_pair, locks};
use glyphcraft_widgets::choose::{Row, choose};
use glyphcraft_widgets::fields::{Line, Num};

use crate::grid::{self, Column, Fit, Group, line};
use crate::letter::set;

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
/// The name of a letter and the kerning value.
const NAME: f32 = 93.0;
const VALUE: f32 = 88.0;
const LOCK: f32 = 24.0;

const MODES: [(Mode, &str); 4] =
    [(Mode::Both, "Kerning & Spacing"), (Mode::Kerning, "Kerning"), (Mode::Spacing, "Spacing"), (Mode::Context, "Context Kerning")];

/// The lines are laid out from left to right.
const DIRECTION: Direction = Direction::Ltr;

#[derive(Default)]
pub struct Pair {
    /// The kerning of the font, and the revision it was last compared with.
    index: Option<((u64, u64), KernIndex)>,
    more: bool,
}

/// The two letters, and what counts between them.
struct Found {
    left: Option<String>,
    right: Option<String>,
    master: Option<String>,
    groups: [Option<String>; 2],
    locks: [Lock; 2],
    value: Option<f64>,
    /// The pair whose value counts, and the one a typed value is for.
    counts: Option<(String, String)>,
    writes: Option<(String, String)>,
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
        let (mut left, mut right) = (None, None);
        if let Some(tab) = cx.tab() {
            let caret = tab.caret();
            let letters = tab.lines().get(caret.line).map(|line| line.letters.as_slice()).unwrap_or_default();
            left = caret.at.checked_sub(1).and_then(|at| letters.get(at)).cloned();
            right = letters.get(caret.at).cloned();
        }
        if let Some(doc) = cx.doc()
            && self.index.as_ref().is_none_or(|(of, _)| *of != (doc.id, doc.revision))
        {
            let index = self.index.take().map(|(_, index)| index).filter(|index| index.is_current(&doc.font));
            self.index = Some(((doc.id, doc.revision), index.unwrap_or_else(|| KernIndex::new(&doc.font))));
        }
        let master = cx.master().map(str::to_owned);
        let mut found = Found {
            of: format!("{left:?} {right:?} {master:?}"),
            left,
            right,
            master,
            groups: [None, None],
            locks: [Lock::Ungrouped, Lock::Ungrouped],
            value: None,
            counts: None,
            writes: None,
        };
        let Some((_, index)) = &self.index else { return found };
        let group = |letter: &Option<String>, at: Position| index.group(letter.as_deref()?, facing(DIRECTION, at)).map(str::to_owned);
        found.groups = [group(&found.left, Position::First), group(&found.right, Position::Second)];
        if let (Some(left), Some(right), Some(master)) = (&found.left, &found.right, &found.master)
            && let Ok(now) = locks(index, DIRECTION, master, left, right)
        {
            found.locks = [now.first, now.second];
            let (first, second) = locked_pair(index, DIRECTION, left, right, now);
            found.writes = Some((word(first), word(second)));
            if let Ok(Some(applied)) = index.lookup(DIRECTION, master, left, right) {
                found.value = Some(applied.value);
                found.counts = Some((applied.first.to_owned(), applied.second.to_owned()));
            }
        }
        found
    }
}

impl Part for Pair {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        line(ui);
        let found = self.found(cx);
        let mode = cx.tab().map_or(Mode::Both, |tab| tab.mode);
        grid::show(ui, &[COLUMNS], Fit::default(), &mut self.more, |ui, field| match field {
            Field::Name(end) => {
                let (name, letter) = match end {
                    End::Left => ("Left Letter", &found.left),
                    End::Right => ("Right Letter", &found.right),
                };
                let _ = Line::new(name, Some(letter.as_deref().unwrap_or(""))).enabled(false).tip(name).show(ui, NAME);
            }
            Field::Group(end) => found.group(ui, cx, end),
            Field::Kerning => found.kerning(ui, cx, mode),
            Field::Mode => {
                let rows = MODES.map(|(mode, name)| Row { name: name.to_owned(), gray: mode == Mode::Context, ..Row::default() });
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
    /// Runs a kerning command about a pair in this master.
    fn run(&self, cx: &Cx<'_>, command: &'static str, (left, right): (&str, &str), more: Value) {
        let mut params = json!({ "left": left, "right": right, "master": self.master, "direction": "ltr" });
        if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
            params.extend(more);
        }
        set(cx, command, params);
    }

    fn kerning(&self, ui: &mut Ui, cx: &Cx<'_>, mode: Mode) {
        ui.add_space((ui.available_width() - VALUE) / 2.0);
        let entered = Num::maybe("Kerning", self.value).icon("kerning").rest(1).enabled(self.writes.is_some() && mode != Mode::Spacing).of(&self.of);
        match (entered.entered(ui, VALUE), &self.writes, &self.counts) {
            (Some(Some(value)), Some((left, right)), _) => self.run(cx, "kerning.setPair", (left, right), json!({ "value": value })),
            (Some(None), _, Some((left, right))) => self.run(cx, "kerning.removePair", (left, right), json!({})),
            _ => {}
        }
    }

    fn group(&self, ui: &mut Ui, cx: &Cx<'_>, end: End) {
        let [first, second] = &self.groups;
        let [first_lock, second_lock] = self.locks;
        // The pair meets at the right side of the left letter.
        let (icon, letter, group, lock, name, command, side) = match end {
            End::Left => ("kern-group-right", &self.left, first, first_lock, "Right Group of the Left Letter", "kerning.setRightGroup", "left"),
            End::Right => ("kern-group-left", &self.right, second, second_lock, "Left Group of the Right Letter", "kerning.setLeftGroup", "right"),
        };
        let now = group.as_deref().unwrap_or("");
        let width = ui.available_width() - LOCK - 5.0;
        if let Some(new) =
            Line::new(name, Some(now)).icon(icon).enabled(letter.is_some()).of(&self.of).tip(name).show(ui, width).filter(|new| new.trim() != now)
        {
            set(cx, command, json!({ "glyphs": [letter], "group": new.trim() }));
        }
        ui.add_space(5.0);
        let (icon, tip, command) = match lock {
            Lock::Closed => ("lock", "The value counts for the whole group. Click for a value of this letter alone.", "kerning.addException"),
            Lock::Open => ("lock-open", "The value counts only for this letter. Click to use that of the group.", "kerning.removeException"),
            Lock::Ungrouped => return,
        };
        if icon_button(ui, icon, tip, self.writes.is_some())
            && let (Some(left), Some(right)) = (&self.left, &self.right)
        {
            self.run(cx, command, (left, right), json!({ "side": side }));
        }
    }
}
