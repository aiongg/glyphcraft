//! 19.2.1 Fields of the letter: name and master, sides and width, the two kerning groups and the character. With several
//! letters selected, in the text or in the Glyphs view, they are those of all of them.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::rc::Rc;

use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::message::{self, Tone};
use glyphcraft_kit::{Cx, Part, Tool, Ui, Value, json, plain};
use glyphcraft_widgets::acting::{self, chosen};
use glyphcraft_widgets::choose::{Row, choose};
use glyphcraft_widgets::ending::ending_note;
use glyphcraft_widgets::fields::{Line, SEVERAL, SEVERAL_SHORT};
use glyphcraft_widgets::kern_pairs::open_groups;
use glyphcraft_widgets::{Answer, Asked, Entered, Keyed};

use crate::grid::{self, Column, Fit, Group};

#[derive(Clone, Copy)]
enum Field {
    Name,
    Master,
    Left,
    Width,
    Right,
    Origin,
    Nothing,
    LeftGroup,
    RightGroup,
    Unicode,
}
use Field::{LeftGroup, Master, Name, Right, RightGroup, Unicode, Width};

const COLUMNS: &Group<Field> = &[
    Column::two(150.0, Name, Master),
    Column::two(92.0, Field::Left, LeftGroup).grows(),
    Column::two(92.0, Width, Unicode).grows(),
    Column::two(92.0, Right, RightGroup).grows(),
];
/// In a column the fields go from top to bottom, and the vertical origin stands beside the character.
const IN_COLUMN: &Group<Field> = &[
    Column::two(150.0, Name, Master),
    Column::two(92.0, Field::Left, LeftGroup).grows(),
    Column::two(92.0, Width, Unicode).grows(),
    Column::two(92.0, Right, RightGroup).grows(),
    Column::two(92.0, Field::Origin, Field::Nothing),
];
/// From this width of the bar on the fields for sides have room for a long link.
const ROOMY: f32 = 1250.0;
const EXTRA: f32 = 20.0;

/// A side or the width: icon, name, its word in the engine, and the commands that set it and change it by a number.
type Metric = (&'static str, &'static str, &'static str, &'static str, &'static str);
const LEFT: Metric = ("side-left", "Left", "left", "spacing.setLeftSidebearing", "spacing.increaseLeftSidebearing");
const WIDTH: Metric = ("advance", "Width", "width", "spacing.setWidth", "spacing.increaseRightSidebearing");
const RIGHT: Metric = ("side-right", "Right", "right", "spacing.setRightSidebearing", "spacing.increaseRightSidebearing");
// Of a letter that stands in a column. No command adds to these: a step sets the number.
const TOP: Metric = ("side-top", "Top", "top", "spacing.setTopSidebearing", "");
const HEIGHT: Metric = ("advance-height", "Height", "vertWidth", "spacing.setVerticalWidth", "");
const BOTTOM: Metric = ("side-bottom", "Bottom", "bottom", "spacing.setBottomSidebearing", "");
/// Where the baseline of a column hangs, under the height.
const ORIGIN: Metric = ("advance-height", "Vertical Origin", "vertOrigin", "spacing.setVerticalOrigin", "");

#[derive(Default)]
pub struct Letter {
    asked: Asked,
    /// The question answered last, and a short text that stands for it.
    known: Option<(Rc<Value>, String)>,
    more: bool,
    /// The name last typed into the field of the name, and what there is to say about its ending.
    renamed: (String, Asked),
}

/// The letters the bar is about: those selected in the text or in the Glyphs view, else the one in hand.
fn letters(cx: &Cx<'_>, font: &Font) -> Rc<Vec<String>> {
    let names: Vec<String> = match cx.tab() {
        Some(tab) if cx.tool() == Tool::Text && tab.text_selection().is_some() => {
            let mut names: Vec<String> = Vec::new();
            for name in tab.selected_letters().iter().flatten().filter_map(|place| tab.letter(*place)) {
                if !names.iter().any(|known| known == name) {
                    names.push(name.to_owned());
                }
            }
            names
        }
        Some(_) => cx.letter().map(str::to_owned).into_iter().collect(),
        None => return chosen(cx),
    };
    Rc::new(names.into_iter().filter(|name| font.glyph(name).is_some()).collect())
}

impl Letter {
    /// What the engine says about these letters in the master in hand.
    fn answer(&self, ui: &Ui, cx: &Cx<'_>) -> Option<Answer> {
        let names = letters(cx, cx.font()?);
        let (first, layer) = (names.first()?, cx.layer()?);
        let these = match acting::about(cx).filter(|_| cx.tab().is_none()) {
            Some((_, _, selected)) => selected.to_string(),
            None => names.join(" "),
        };
        let about = format!("{layer} {these}");
        self.asked.get_about(ui, cx, "selection.describe", about, || json!({ "glyph": first, "layer": layer, "glyphs": *names }))
    }

    /// A short text for the letters and the master of an answer: the same for the same ones.
    fn of(&mut self, answer: Option<&Answer>) -> String {
        let Some(answer) = answer else { return String::new() };
        if let Some((asked, of)) = &self.known
            && Rc::ptr_eq(asked, &answer.asked)
        {
            return of.clone();
        }
        let mut hash = DefaultHasher::new();
        answer.asked.to_string().hash(&mut hash);
        let of = format!("{:x}", hash.finish());
        self.known = Some((Rc::clone(&answer.asked), of.clone()));
        of
    }
}

impl Part for Letter {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let answer = self.answer(ui, cx);
        let shown = Shown::of(cx, answer.as_ref(), self.of(answer.as_ref()));
        let fit = Fit { extra: if ui.available_width() < ROOMY { 0.0 } else { EXTRA } };
        let stands = cx.tab().is_some_and(|tab| tab.shown.stands);
        let [first, middle, last] = if stands { [TOP, HEIGHT, BOTTOM] } else { [LEFT, WIDTH, RIGHT] };
        let columns = if stands { IN_COLUMN } else { COLUMNS };
        grid::show(ui, &[columns], fit, &mut self.more, |ui, field| match field {
            Name => shown.name(ui, cx, &mut self.renamed),
            Master => master(ui, cx),
            Field::Left => shown.metric(ui, cx, first),
            Width => shown.metric(ui, cx, middle),
            Right => shown.metric(ui, cx, last),
            Field::Origin => shown.metric(ui, cx, ORIGIN),
            Field::Nothing => {}
            LeftGroup if stands => shown.group(ui, cx, "Top Group", "top", "kerning.setTopGroup"),
            RightGroup if stands => shown.group(ui, cx, "Bottom Group", "bottom", "kerning.setBottomGroup"),
            LeftGroup => shown.group(ui, cx, "Left Group", "left", "kerning.setLeftGroup"),
            RightGroup => shown.group(ui, cx, "Right Group", "right", "kerning.setRightGroup"),
            Unicode => shown.unicode(ui, cx),
        });
    }
}

/// What the fields show. What is typed into them is about these letters, also when others were chosen since.
struct Shown {
    asked: Rc<Value>,
    /// The only letter, or the first.
    one: String,
    several: bool,
    locked: bool,
    glyph_box: Value,
    of: String,
}

impl Shown {
    fn of(cx: &Cx<'_>, answer: Option<&Answer>, of: String) -> Shown {
        let asked = answer.map(|answer| Rc::clone(&answer.asked)).unwrap_or_default();
        let several = asked.get("glyphs").and_then(Value::as_array).is_some_and(|names| names.len() > 1);
        let one = asked.get("glyph").and_then(Value::as_str).unwrap_or("").to_owned();
        Shown {
            locked: !several && cx.font().and_then(|font| font.glyph(&one)).is_some_and(|glyph| glyph.info.locked),
            glyph_box: answer.and_then(|answer| answer.get("glyphBox")).cloned().unwrap_or_default(),
            of,
            asked,
            several,
            one,
        }
    }

    /// The names of all of them.
    fn names(&self) -> Value {
        self.asked.get("glyphs").cloned().unwrap_or_default()
    }

    fn layer(&self) -> Value {
        self.asked.get("layer").cloned().unwrap_or_default()
    }

    fn any(&self) -> bool {
        !self.glyph_box.is_null()
    }

    fn name(&self, ui: &mut Ui, cx: &Cx<'_>, (renamed, ending): &mut (String, Asked)) {
        let width = ui.available_width();
        if self.several {
            let _ = Line::new("Name", Some("")).gray(SEVERAL).enabled(false).show(ui, width);
        } else if let Some(new) = Line::new("Name", Some(&self.one)).enabled(self.any() && !self.locked).of(&self.of).tip("Name").show(ui, width) {
            new.trim().clone_into(renamed);
            cx.enter(format!("name of {}", self.one), "glyph.rename", json!({ "glyph": self.one, "newName": new.trim() }));
        }
        message::refused_at(ui, cx, &format!("name of {}", self.one), ui.min_rect());
        // While the renamed letter is in hand.
        if !self.several && *renamed == self.one && self.one.contains('.') {
            let answer = ending.get(ui, cx, "glyph.nameAdvice", &json!({ "names": [self.one] }));
            if let Some(said) = answer.and_then(|answer| ending_note(&answer)) {
                message::card_under(ui, egui::Id::unique("name ending"), ui.min_rect(), Tone::Warn, &said);
            }
        }
    }

    fn metric(&self, ui: &mut Ui, cx: &Cx<'_>, (icon, name, word, to, by): Metric) {
        let open = self.any() && !self.locked && self.glyph_box.get("linked").is_none_or(Value::is_null);
        let width = ui.available_width();
        // A height and a vertical origin that the layer doesn't store are the master's.
        let layer = self.layer();
        let own = cx.font().and_then(|font| font.glyph(&self.one)).and_then(|glyph| layer.as_str().and_then(|layer| glyph.layer(layer)));
        let standard = !self.several
            && own.is_some_and(|layer| match word {
                "vertWidth" => layer.info.vert_width.is_none(),
                "vertOrigin" => layer.info.vert_origin.is_none(),
                _ => false,
            });
        match Keyed::of(&self.glyph_box, word).icon(icon).gray(standard).show(ui, name, &self.of, open, width) {
            Some(Entered::Set(value)) => {
                cx.enter(format!("{name} of {}", self.of), to, json!({ "glyphs": self.names(), "layer": self.layer(), "value": value }));
            }
            Some(Entered::By(amount)) if by.is_empty() => add(cx, (word, to), self.names(), self.layer(), amount),
            Some(Entered::By(amount)) => step(cx, (word, by), self.names(), self.layer(), amount),
            None => {}
        }
        message::refused_at(ui, cx, &format!("{name} of {}", self.of), ui.min_rect());
    }

    fn group(&self, ui: &mut Ui, cx: &Cx<'_>, name: &str, side: &'static str, command: &'static str) {
        let group = self.glyph_box.get("groups").and_then(|groups| groups.get(side)).and_then(Value::as_str).unwrap_or("");
        let mixed = self.glyph_box.get("mixedGroups").and_then(Value::as_array).is_some_and(|sides| sides.iter().any(|name| name == side));
        let mut line = Line::new(name, Some(group)).group().own_menu().indented().enabled(self.any()).of(&self.of).tip(name);
        if mixed {
            line = line.gray(SEVERAL_SHORT);
        }
        let width = ui.available_width();
        let (entered, field) = line.shown(ui, width);
        // The window Kerning Groups has the sides of a line.
        if matches!(side, "left" | "right") {
            group_menu(ui, cx, &field, side, (!group.is_empty() && !mixed).then_some(group));
        }
        if let Some(new) = entered.filter(|new| new.trim() != group) {
            cx.enter(format!("{name} of {}", self.of), command, json!({ "glyphs": self.names(), "group": new.trim() }));
        }
        message::refused_at(ui, cx, &format!("{name} of {}", self.of), ui.min_rect());
    }

    fn unicode(&self, ui: &mut Ui, cx: &Cx<'_>) {
        let codes = cx.font().and_then(|font| font.glyph(&self.one)).map_or(&[][..], |glyph| glyph.unicodes.as_slice());
        let codes: Vec<String> = codes.iter().map(|code| format!("{code:04X}")).collect();
        let shown = if self.several { String::new() } else { codes.join(" ") };
        let tip = if codes.len() > 1 && !self.several { format!("Unicode: {shown}") } else { "Unicode".to_owned() };
        let line =
            Line::new("Unicode", Some(&shown)).sign("U+").indented().enabled(self.any() && !self.several && !self.locked).of(&self.of).tip(&tip);
        let line = if self.several { line.gray(SEVERAL_SHORT) } else { line };
        let width = ui.available_width();
        if let Some(new) = line.show(ui, width).filter(|new| *new != shown) {
            let codes: Vec<&str> = new.split([' ', ',']).filter(|code| !code.is_empty()).collect();
            cx.enter(format!("unicode of {}", self.one), "glyph.setUnicodes", json!({ "glyphs": [self.one], "unicodes": codes }));
        }
        message::refused_at(ui, cx, &format!("unicode of {}", self.one), ui.min_rect());
    }
}

/// The menu of a group field: the window Kerning Groups at that side of the letters, with the group in view.
pub(crate) fn group_menu(ui: &mut Ui, cx: &Cx<'_>, field: &egui::Response, side: &'static str, group: Option<&str>) {
    context_menu(ui, field, "Group field", |ui| {
        if menu_row(ui, "Kerning Groups…", true) {
            open_groups(cx, side, group.map(str::to_owned));
        }
    });
}

/// The master of the line, or of the Glyphs view, each with its small n.
fn master(ui: &mut Ui, cx: &Cx<'_>) {
    let Some(doc) = cx.doc() else { return };
    let masters = &doc.font.masters;
    let now = cx.master().and_then(|now| masters.iter().position(|master| master.id == now)).unwrap_or(0);
    let key = |at: usize| if at < 9 { glyphcraft_kit::menu::key_here(&format!("⌘{}", at.saturating_add(1))) } else { String::new() };
    let rows: Vec<Row> = masters.iter().enumerate().map(|(at, master)| Row { name: master.name.clone(), key: key(at), gray: false }).collect();
    let ink = glyphcraft_kit::Look::of(ui).text;
    let paint = |painter: &egui::Painter, at: usize, rect: egui::Rect| {
        if let Some(master) = masters.get(at) {
            cx.letters.paint_in(painter, doc, "n", &master.id, rect, ink);
        }
    };
    let width = ui.available_width();
    if let Some(master) = choose(ui, "Master", now, &rows, !rows.is_empty(), width, Some(&paint)).and_then(|at| masters.get(at)) {
        let id = master.id.clone();
        cx.desk(move |desk, stand| desk.show_master(stand, &id));
    }
}

/// Adds `amount` to a side or the width of each letter. A letter whose number follows a link, or whose width does, keeps it: a
/// link goes away when a number is typed, not by a step.
fn step(cx: &Cx<'_>, (word, command): (&'static str, &'static str), names: Value, layer: Value, amount: f64) {
    cx.work(move |session, _, _| {
        let linked = |name: &Value| {
            let answer = session.query("selection.describe", &json!({ "glyph": name, "layer": layer, "glyphs": [name] })).unwrap_or_default();
            let fields = answer.get("glyphBox").and_then(|glyph_box| glyph_box.get("fields"));
            [word, if word == "width" { "right" } else { "width" }]
                .iter()
                .any(|field| fields.and_then(|fields| fields.get(field)).and_then(|read| read.get("key")).is_some_and(Value::is_string))
        };
        let (left, free): (Vec<Value>, Vec<Value>) = names.as_array().cloned().unwrap_or_default().into_iter().partition(linked);
        let skipped = if free.is_empty() {
            0
        } else {
            match session.execute(command, &json!({ "glyphs": free, "layer": layer, "amount": amount })) {
                Ok(reply) => reply.get("skipped").and_then(Value::as_array).map_or(0, Vec::len),
                Err(e) => return Some(plain(&e)),
            }
        };
        let follow = match left.len() {
            0 => return left_out(skipped),
            1 => "1 letter was left out: its spacing is linked to another letter".to_owned(),
            many => format!("{many} letters were left out: their spacing is linked to other letters"),
        };
        Some(left_out(skipped).map_or(follow.clone(), |words| format!("{follow}. {words}")))
    });
}

/// Adds `amount` to a number that only has a command that sets it: each letter is set to its own number plus that, as one
/// step. A letter whose number follows a link keeps it.
fn add(cx: &Cx<'_>, (word, command): (&'static str, &'static str), names: Value, layer: Value, amount: f64) {
    cx.work(move |session, _, _| {
        let names = names.as_array().cloned().unwrap_or_default();
        let mut read = |name: &Value| {
            let answer = session.query("selection.describe", &json!({ "glyph": name, "layer": layer, "glyphs": [name] })).ok()?;
            let read = answer.get("glyphBox")?.get("fields")?.get(word)?;
            let value = read.get("value").and_then(Value::as_f64)?;
            read.get("key").is_none_or(Value::is_null).then_some(value)
        };
        let steps: Vec<Value> = names
            .iter()
            .filter_map(|name| Some((name, read(name)?)))
            .map(|(name, value)| json!({ "command": command, "params": { "glyphs": [name], "layer": layer, "value": value + amount } }))
            .collect();
        if steps.is_empty() {
            return Some("Nothing to change: the number is linked, or the glyph has no drawing".to_owned());
        }
        let label =
            format!("{} of {} {}", command.trim_start_matches("spacing.set"), steps.len(), if steps.len() == 1 { "Letter" } else { "Letters" });
        session.execute("command.batch", &json!({ "label": label, "steps": steps })).err().map(|e| plain(&e))
    });
}

fn left_out(skipped: usize) -> Option<String> {
    match skipped {
        0 => None,
        1 => Some("1 letter was left out: it is locked, or its components set its spacing".to_owned()),
        many => Some(format!("{many} letters were left out: they are locked, or their components set their spacing")),
    }
}
