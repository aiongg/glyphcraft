//! Glyphs as a table: a row for each letter, columns one chooses with a right click on the head. A press on the head
//! sorts, a press on the cell one stands on writes in it. The grid lays the rows out; only those in view are drawn.
//!
//! The order a head gave stays while values change, so a row does not leave from under the cell one types in. Another
//! press on a head, or other letters in the font, sorts again.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::overlay::Anchor;
use craft::ui::contract::{Bind, Entry as Choice, Props as _, ShowContainer as _};
use craft::ui::menu::{Menu, entry_rows};
use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::clicks;
use egui::{Align2, Color32, Key, Painter, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_engine::cmd::status::{self, StatusDef};
use glyphcraft_model::{Font, Glyph, GlyphProps, PropsCache};
use glyphcraft_spacing::Field;
use serde_json::{Value, json};

use super::data::{Item, Section, sign};
use super::fields::{self, same};
use super::grid::{Hit, How, Style};
use super::menu::parts_of;
use super::pane::{DIRECTIONS, KindOf};
use super::{Glyphs, GlyphsWords, fill};
use crate::app::appearance::in_window;
use crate::app::carry::Names;
use crate::places::PlaceCx;
use crate::places::edit::missing;
use crate::places::kit::way::{self, Way as Reads};
use crate::places::kit::{self, Icon, KitWords, icon, number, press, say};
use crate::places::properties::p02_glyph::{facts::Taken, hex, shown_codes};
use crate::places::shared::cell::{Cell, pale, stand, stands};
use crate::places::shared::labels::{LABELS, LabelNames, Marked};
use crate::places::shared::line::Side;
use crate::places::shared::order::Order;
use crate::places::shared::store::WeightKey;
use crate::places::tokens::{Look, bold, font, gap, of_the_font, size};

/// The height of the head at the text size of Compact.
const HEAD: f32 = 26.0;
/// The height of a row at the text size of Compact, and the size of the glyphs in it, in points to the em.
const ROW: f32 = 36.0;
const GLYPH: f32 = 20.0;

/// A column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Col {
    /// The letter itself.
    Letter,
    Name,
    Code,
    Left,
    Width,
    Right,
    LeftGroup,
    RightGroup,
    Kind,
    Script,
    Tags,
    State,
    Files,
    Note,
    Parts,
    Changed,
    Direction,
    SortName,
    FileName,
    TopGroup,
    BottomGroup,
    /// The glyph's status, one of the font's own; a column only where the font has some.
    Own,
}

/// How a cell is written in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Text,
    Choice,
    Switch,
    No,
}

impl Col {
    /// Every column one can choose, in the order they stand.
    pub const ALL: [Col; 21] = [
        Col::Name,
        Col::Code,
        Col::Kind,
        Col::Script,
        Col::Width,
        Col::Left,
        Col::Right,
        Col::LeftGroup,
        Col::RightGroup,
        Col::Parts,
        Col::Tags,
        Col::State,
        Col::Own,
        Col::Files,
        Col::Note,
        Col::Changed,
        Col::Direction,
        Col::SortName,
        Col::FileName,
        Col::TopGroup,
        Col::BottomGroup,
    ];
    const FIRST: [Col; 10] =
        [Col::Name, Col::Code, Col::Kind, Col::Width, Col::Left, Col::Right, Col::LeftGroup, Col::RightGroup, Col::Parts, Col::Tags];

    /// The engine's name of the column.
    fn id(self) -> &'static str {
        match self {
            Col::Letter => "char",
            Col::Name => "name",
            Col::Code => "unicode",
            Col::Left => "lsb",
            Col::Width => "width",
            Col::Right => "rsb",
            Col::LeftGroup => "leftGroup",
            Col::RightGroup => "rightGroup",
            Col::Kind => "category",
            Col::Script => "script",
            Col::Tags => "tags",
            Col::State => "color",
            Col::Own => "status",
            Col::Files => "export",
            Col::Note => "note",
            Col::Parts => "components",
            Col::Changed => "lastChanged",
            Col::Direction => "direction",
            Col::SortName => "sortName",
            Col::FileName => "productionName",
            Col::TopGroup => "topGroup",
            Col::BottomGroup => "bottomGroup",
        }
    }

    fn parse(id: &str) -> Option<Col> {
        Col::ALL.into_iter().find(|c| c.id() == id)
    }

    fn words(self, words: &GlyphsWords) -> &str {
        match self {
            Col::Letter => words.letter.as_str(),
            Col::Name => words.name.as_str(),
            Col::Code => words.unicode.as_str(),
            Col::Left => words.left.as_str(),
            Col::Width => words.width.as_str(),
            Col::Right => words.right.as_str(),
            Col::LeftGroup => words.left_group.as_str(),
            Col::RightGroup => words.right_group.as_str(),
            Col::Kind => words.category.as_str(),
            Col::Script => words.script.as_str(),
            Col::Tags => words.tags.as_str(),
            Col::State => words.label_head.as_str(),
            Col::Own => words.state.as_str(),
            Col::Files => words.in_files.as_str(),
            Col::Note => words.note_head.as_str(),
            Col::Parts => words.built_from.as_str(),
            Col::Changed => words.changed.as_str(),
            Col::Direction => words.direction.as_str(),
            Col::SortName => words.sort_name.as_str(),
            Col::FileName => words.file_name.as_str(),
            Col::TopGroup => words.top_group.as_str(),
            Col::BottomGroup => words.bottom_group.as_str(),
        }
    }

    /// How wide the column is at the text size of Compact.
    fn width(self) -> f32 {
        match self {
            Col::Letter => 44.0,
            Col::Left | Col::Width | Col::Right => 52.0,
            Col::Code => 64.0,
            Col::Files | Col::Direction => 84.0,
            Col::LeftGroup | Col::RightGroup => 88.0,
            Col::Tags => 80.0,
            Col::Kind => 88.0,
            Col::Name | Col::Parts => 112.0,
            Col::FileName => 132.0,
            Col::Note => 160.0,
            Col::Changed => 148.0,
            _ => 108.0,
        }
    }

    /// Numbers stand at the right of their column ([`write_in`]).
    fn number(self) -> bool {
        matches!(self, Col::Left | Col::Width | Col::Right)
    }

    fn way(self) -> Way {
        match self {
            Col::Letter | Col::Changed => Way::No,
            Col::Kind | Col::State | Col::Own | Col::Direction => Way::Choice,
            Col::Files => Way::Switch,
            _ => Way::Text,
        }
    }

    /// Whether the cell is written for one letter at a time.
    fn alone(self) -> bool {
        matches!(self, Col::Name | Col::Code | Col::Parts)
    }
}

/// Where the keyboard goes when typing in a cell ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// It is in the field.
    Here,
    Down,
    Next,
    Back,
    Away,
}

/// The cell that is written in.
#[derive(Clone, Debug)]
pub struct Writing {
    col: Col,
    /// The letter of the row, and all that get what is typed: a press on another letter chooses that one before the
    /// field gives its text.
    name: Arc<str>,
    names: Vec<Arc<str>>,
    /// The letter's name when the writing began, which the field is known by: another id would lose what is typed.
    begun: Arc<str>,
    /// The field does not have the keyboard yet.
    fresh: bool,
}

/// A choice in the menu of a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Put {
    Kind(KindOf),
    Mark(Option<usize>),
    /// By its code; none clears the stored one.
    Status(Option<i64>),
    /// By its place in [`DIRECTIONS`]; none for what the letter's data says.
    Direction(Option<usize>),
}

/// The rows of a menu that gives a label: none, each of them, and the color outside the labels that is there, which can't be
/// given again. `now` is what the glyphs have, `None` while they differ; `put` makes the value of a row.
pub fn label_choices<T>(labels: &LabelNames, now: Option<Marked>, put: impl Fn(Option<usize>) -> T) -> Vec<Choice<T>> {
    let mut list = vec![Choice::new(put(None), labels.none().to_string()).checked(now == Some(Marked::No))];
    list.extend((0..LABELS).map(|m| Choice::new(put(Some(m)), labels.label(m).to_string()).checked(now == Some(Marked::Label(m)))));
    if let Some(other @ Marked::Other(_)) = now {
        list.push(Choice::new(put(None), labels.text(other).to_string()).checked(true).enabled(false));
    }
    list
}

/// What the rows are drawn with, beside the font.
pub struct Extra<'a> {
    pub table: &'a Table,
    pub labels: &'a LabelNames,
    /// The letters with a side that no longer agrees with what it follows.
    pub stale: &'a HashSet<Arc<str>>,
    /// The letters whose masters don't match.
    pub unmatched: &'a HashSet<Arc<str>>,
}

/// The state of the table.
pub struct Table {
    cols: Vec<Col>,
    /// The column that sorts, and whether from small to large.
    sort: Option<(Col, bool)>,
    /// Where each letter stands in that order, and what it was made for.
    ranks: Rc<HashMap<Arc<str>, usize>>,
    ranked: Option<(Rc<Order>, WeightKey, Col, bool)>,
    /// Counts the orders made.
    pub turn: u64,
    /// The column of the cell one stands on; the row is the letter one holds.
    pub at: Col,
    writing: Option<Writing>,
    /// The Unicode value that was typed last, while another glyph has it: its cell shows it with a red edge.
    taken: Option<Taken>,
    /// The menu of a cell, and that of the head.
    choice: Option<(Col, Pos2)>,
    choosing: Option<Pos2>,
    props: Option<Arc<PropsCache>>,
    /// The font's own statuses.
    statuses: Rc<Vec<StatusDef>>,
}

impl Default for Table {
    fn default() -> Table {
        Table {
            cols: Col::FIRST.to_vec(),
            sort: None,
            ranks: Rc::default(),
            ranked: None,
            turn: 0,
            at: Col::Letter,
            writing: None,
            taken: None,
            choice: None,
            choosing: None,
            props: None,
            statuses: Rc::default(),
        }
    }
}

/// The height of a row for letters of `size`, and that of the head.
pub fn row_height() -> f32 {
    size::row(ROW)
}

pub fn head_height() -> f32 {
    size::row(HEAD)
}

/// How much larger words are than in Compact.
fn larger() -> f32 {
    font(size::TEXT).size / size::TEXT
}

fn text_of(value: Option<&String>) -> String {
    value.cloned().unwrap_or_default()
}

/// The text of a cell that the letter itself has, without its room.
fn text(col: Col, glyph: &Glyph, props: Option<&GlyphProps>, words: &GlyphsWords, labels: &LabelNames) -> String {
    let info = &glyph.info;
    match col {
        Col::Name => glyph.name.clone(),
        Col::Code => hex(&shown_codes(&glyph.unicodes)),
        Col::LeftGroup => text_of(glyph.kern_groups.left.as_ref()),
        Col::RightGroup => text_of(glyph.kern_groups.right.as_ref()),
        Col::TopGroup => text_of(glyph.kern_groups.top.as_ref()),
        Col::BottomGroup => text_of(glyph.kern_groups.bottom.as_ref()),
        Col::Kind => props.map(|p| KindOf::read(p.category.value.as_deref(), p.case.value.as_deref()).words(words).to_string()).unwrap_or_default(),
        Col::Script => props.map(|p| text_of(p.script.value.as_ref())).unwrap_or_default(),
        Col::Direction => props.map(|p| text_of(p.direction.value.as_ref())).unwrap_or_default(),
        Col::SortName => props.map(|p| text_of(p.sort_name.value.as_ref())).unwrap_or_default(),
        Col::FileName => props.map(|p| text_of(p.production_name.value.as_ref())).unwrap_or_default(),
        Col::Tags => info.tags.join(", "),
        Col::State => labels.text(Marked::of(info.color.as_ref())).to_string(),
        Col::Note => info.note.replace(['\n', '\r'], " "),
        Col::Parts => parts_of(glyph).join(" "),
        // To the minute.
        Col::Changed => info.last_change.as_ref().and_then(|t| t.get(..16)).unwrap_or_default().to_string(),
        Col::Letter | Col::Left | Col::Width | Col::Right | Col::Files | Col::Own => String::new(),
    }
}

impl Table {
    /// The letter and its name stand still when the others are pushed to the side.
    fn pinned(&self) -> usize {
        if self.cols.first() == Some(&Col::Name) { 2 } else { 1 }
    }

    fn all(&self) -> impl Iterator<Item = Col> {
        let cols = self.cols.iter().filter(move |col| self.offers(**col));
        std::iter::once(Col::Letter).chain(cols.map(move |col| self.stands(*col)))
    }

    /// Whether the font has what the column is about.
    fn offers(&self, col: Col) -> bool {
        col != Col::Own || !self.statuses.is_empty()
    }

    /// The status column's text: the name of the status `glyph` is in.
    fn status_name(&self, glyph: &Glyph) -> String {
        status::status_of(&self.statuses, glyph).map(|def| def.name.clone()).unwrap_or_default()
    }

    /// The column that stands at the place of `col`. From the right the two sides of a glyph change places, so that the left
    /// one is still at the left of the other.
    fn stands(&self, col: Col) -> Col {
        let other = match col {
            Col::Left => Col::Right,
            Col::Right => Col::Left,
            Col::LeftGroup => Col::RightGroup,
            Col::RightGroup => Col::LeftGroup,
            _ => return col,
        };
        if way::from_right() && self.cols.contains(&other) { other } else { col }
    }

    pub fn width(&self) -> f32 {
        self.all().map(|c| c.width() * larger()).sum()
    }

    /// The columns with where they stand in a row that begins at `left`, while `pushed` of it is out of view: first
    /// those that move, then the pinned ones over them.
    fn places(&self, left: f32, pushed: f32) -> Vec<(Col, f32, f32, bool)> {
        let mut x = left;
        let mut out = Vec::new();
        for (i, col) in self.all().enumerate() {
            let wide = col.width() * larger();
            let pinned = i < self.pinned();
            let from = if pinned { x + pushed } else { x };
            out.push((col, from, from + wide, pinned));
            x += wide;
        }
        out.sort_by_key(|(.., pinned)| *pinned);
        out
    }

    /// The letters' properties, as the rows read them.
    pub fn learn(&mut self, cx: &mut PlaceCx<'_>) {
        self.props = cx.old_window().session.effective_props().ok();
        self.statuses = Rc::new(status::definitions(&cx.view.doc.font));
    }

    /// Whether the rows have the order of a head.
    fn sorted(&self) -> bool {
        self.sort.is_some_and(|(col, _)| self.offers(col))
    }

    /// Brings the order in line with the head and the letters there are.
    pub fn rank(&mut self, cx: &mut PlaceCx<'_>) {
        let Some((col, up)) = self.sort.filter(|(col, _)| self.offers(*col)) else {
            if self.ranked.take().is_some() {
                self.turn += 1;
            }
            return;
        };
        let order = Rc::clone(&cx.view.doc.order);
        let weight = cx.view.key();
        if self.ranked.as_ref().is_some_and(|(o, w, c, u)| Rc::ptr_eq(o, &order) && *w == weight && (*c, *u) == (col, up)) {
            return;
        }
        let master = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string);
        let asked = json!({ "sort": { "column": col.id(), "ascending": up }, "master": master });
        let listed = match cx.query("fontView.visibleGlyphs", &asked) {
            Ok(listed) => listed,
            Err(error) => {
                log::warn!("{error}");
                Value::Null
            }
        };
        let names = listed.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        self.ranks = Rc::new(names.enumerate().map(|(i, n)| (Arc::from(n), i)).collect());
        self.ranked = Some((order, weight, col, up));
        self.turn += 1;
    }

    /// `sections` as one list in the order of the head; as they are without one. What the font lacks comes last.
    pub fn arrange(&self, sections: Vec<Section>) -> Vec<Section> {
        if !self.sorted() {
            return sections;
        }
        let mut items: Vec<Item> = sections.into_iter().flat_map(|s| s.items).collect();
        items.sort_by_key(|i| match i {
            Item::Has(name) => self.ranks.get(name).copied().unwrap_or(usize::MAX - 1),
            Item::Lacks(_) => usize::MAX,
        });
        vec![Section::new("", items)]
    }

    /// The column beside the one one stands on.
    pub fn go(&mut self, key: Key) {
        let all: Vec<Col> = self.all().collect();
        let now = all.iter().position(|c| *c == self.at).unwrap_or(0);
        let to = if way::key(key) == Key::ArrowLeft { now.saturating_sub(1) } else { now + 1 };
        self.at = all.get(to).copied().unwrap_or(self.at);
    }

    /// The next cell of the row one can type in, or the one before it.
    fn beside(&self, forward: bool, many: bool) -> Option<Col> {
        let stops: Vec<Col> = self.all().filter(|c| c.way() == Way::Text && !(many && c.alone())).collect();
        let now = stops.iter().position(|c| *c == self.at)?;
        stops.get(if forward { now.checked_add(1)? } else { now.checked_sub(1)? }).copied()
    }

    pub fn stop(&mut self) {
        self.writing = None;
        self.taken = None;
        self.choice = None;
    }

    /// Forgets a value that was not taken once the other glyph no longer has it.
    pub fn tend(&mut self, font: &Font) {
        self.taken.take_if(|taken| !taken.stands(font));
    }

    /// A cell that is written in stays with its letters, and what is typed in it stays.
    pub(super) fn carry(&mut self, names: &Names<'_>) {
        if let Some(writing) = &mut self.writing {
            std::iter::once(&mut writing.name).chain(&mut writing.names).for_each(|name| names.shared(name));
        }
    }

    /// The letter `from` is called `to` now: a cell of it that is written in goes along.
    pub fn renamed(&mut self, from: &str, to: &str) {
        if let Some(writing) = self.writing.as_mut().filter(|w| *w.name == *from) {
            writing.name = to.into();
            writing.begun = Arc::clone(&writing.name);
            writing.names = vec![Arc::clone(&writing.name)];
            writing.fresh = true;
        }
    }

    /// Where the column one stands on begins and ends in a row, and how much of the row the pinned ones cover; `None`
    /// for one of these.
    pub fn span(&self) -> Option<(f32, f32, f32)> {
        let covered: f32 = self.all().take(self.pinned()).map(|c| c.width() * larger()).sum();
        let here = |(col, _, _, pinned): &(Col, f32, f32, bool)| *col == self.at && !pinned;
        self.places(0.0, 0.0).into_iter().find(here).map(|(_, from, to, _)| (from, to, covered))
    }

    /// The head, over the rows: `rect` is what one sees of it, `left` where the first column begins, counted from the left
    /// and turned by `reads`.
    pub fn head(&self, ui: &mut Ui, (rect, left, reads): (Rect, f32, Reads), words: &GlyphsWords, hits: &mut Vec<Hit>) {
        let look = Look::of(ui);
        let whole = ui.interact(rect, ui.scope_id().with("table head"), Sense::click());
        ui.painter().rect_filled(rect, 0.0, look.pane);
        for (col, from, to, _) in self.places(left, reads.rect(rect).left() - left) {
            let cell = reads.rect(Rect::from_min_max(pos2(from, rect.top()), pos2(to, rect.bottom())));
            if !cell.intersects(rect) {
                continue;
            }
            let title = col.words(words);
            let response = press(ui, cell, ui.scope_id().with(("table head", col)), &words.sort_by.fill(&[("column", title)]), true);
            ui.painter().rect_filled(cell, 0.0, if response.hovered() { look.hover } else { look.pane });
            let arrow = match self.sort {
                Some((c, up)) if c == col => Some(if up { "↑" } else { "↓" }),
                _ => None,
            };
            let shown = if col == Col::Letter { "" } else { title };
            let shown = arrow.map_or_else(|| shown.to_string(), |a| format!("{shown} {a}"));
            let face = if arrow.is_some() { bold(size::SMALL) } else { font(size::SMALL) };
            let colour = if arrow.is_some() { look.text } else { look.quiet };
            write_in(ui, cell, &shown, face, colour, col.number());
            if response.clicked() {
                hits.push(Hit::Sort(col));
            }
            if response.secondary_clicked() {
                hits.push(Hit::Columns(response.interact_pointer_pos().unwrap_or(cell.center())));
            }
        }
        if whole.secondary_clicked() {
            hits.push(Hit::Columns(whole.interact_pointer_pos().unwrap_or(rect.center())));
        }
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
    }

    /// The row of letter `i`. `rect` is what one sees of it, `left` where the first column begins, counted from the left and
    /// turned by `reads`.
    #[allow(clippy::too_many_arguments)]
    pub fn row(
        &self,
        ui: &mut Ui,
        cx: &PlaceCx<'_>,
        (rect, left, reads): (Rect, f32, Reads),
        i: usize,
        item: &Item,
        style: &Style,
        (on, lead): (bool, bool),
        extra: &Extra<'_>,
        words: &GlyphsWords,
        hits: &mut Vec<Hit>,
    ) {
        let look = Look::of(ui);
        if on {
            ui.painter().rect_filled(rect, 0.0, look.soft);
        }
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
        let told = Env::of(ui).words::<KitWords>();
        let font_now = Arc::clone(&cx.view.doc.font);
        let glyph = match item {
            Item::Has(name) => font_now.glyph(name),
            Item::Lacks(_) => None,
        };
        let props = glyph.and_then(|g| self.props.as_ref().and_then(|p| p.get(g)));
        for (col, from, to, pinned) in self.places(left, reads.rect(rect).left() - left) {
            let cell = reads.rect(Rect::from_min_max(pos2(from, rect.top()), pos2(to, rect.bottom() - 1.0)));
            if !cell.intersects(rect) {
                continue;
            }
            if pinned {
                ui.painter().rect_filled(cell, 0.0, look.paper);
                if on {
                    ui.painter().rect_filled(cell, 0.0, look.soft);
                }
            }
            let taken = self.taken.as_ref().filter(|taken| col == Col::Code && taken.glyph == *item.name());
            if let Some(writing) = self.writing.as_ref().filter(|w| w.col == col && w.name == *item.name()) {
                let shown = match col {
                    Col::Left | Col::Width | Col::Right => room(cx, item, col),
                    Col::Code if let Some(taken) = taken => hex(&taken.codes),
                    Col::Own => glyph.map(|g| self.status_name(g)).unwrap_or_default(),
                    _ => glyph.map(|g| text(col, g, props.map(|p| &**p), words, extra.labels)).unwrap_or_default(),
                };
                self.write(ui, cx, cell, i, writing, &shown, words, hits);
                continue;
            }
            let shown = match (col, glyph) {
                (Col::Letter, _) => String::new(),
                (Col::Code, _) if let Some(taken) = taken => hex(&taken.codes),
                (Col::Name, None) => item.name().to_string(),
                (Col::Own, Some(glyph)) => self.status_name(glyph),
                (Col::Left | Col::Width | Col::Right, Some(_)) => room(cx, item, col),
                (Col::Changed, Some(glyph)) => kit::date(&cx.app.host, &text(col, glyph, None, words, extra.labels)),
                (_, Some(glyph)) => text(col, glyph, props.map(|p| &**p), words, extra.labels),
                (_, None) => String::new(),
            };
            let response = ui.interact(cell, ui.scope_id().with(("cell", i, col)), Sense::click());
            let exports = glyph.is_none_or(|g| g.export);
            response.widget_info(|| {
                let name = item.name();
                let label = match col {
                    Col::Letter if glyph.is_none() => told.told.fill(&[("name", &**name), ("value", words.lacks.as_str())]),
                    Col::Letter => name.to_string(),
                    Col::Files => format!("{name} {}", col.words(words)),
                    _ => told.named.fill(&[("name", format!("{name} {}", col.words(words)).as_str()), ("value", shown.as_str())]),
                };
                WidgetInfo::selected(Role::Button, true, if col == Col::Files { exports } else { on }, label)
            });
            if response.hovered() && !on {
                ui.painter().rect_filled(cell, 0.0, look.band);
            }
            match col {
                Col::Letter => picture(ui, cx, cell, item, style, exports),
                Col::Files if glyph.is_some() => {
                    if exports {
                        icon::paint(ui.painter(), cell, Icon::Check, size::icon(), look.quiet);
                    }
                }
                Col::Own => {
                    let reads = Reads::of(cell);
                    let now = glyph.and_then(|g| status::status_of(&self.statuses, g));
                    let mut rest = cell;
                    if let Some(def) = now {
                        ui.painter().circle_filled(reads.pos(pos2(cell.left() + gap::S + 4.0, cell.center().y)), 4.0, of_the_font(def.color));
                        rest.min.x += gap::M;
                    }
                    write_in(ui, reads.rect(rest), &shown, font(size::TEXT), look.text, false);
                }
                Col::State => {
                    let reads = Reads::of(cell);
                    let mark = glyph.and_then(|g| Marked::of(g.info.color.as_ref()).color(look));
                    let mut rest = cell;
                    if let Some(mark) = mark {
                        ui.painter().circle_filled(reads.pos(pos2(cell.left() + gap::S + 4.0, cell.center().y)), 4.0, mark);
                        rest.min.x += gap::M;
                    }
                    if extra.stale.contains(item.name()) {
                        let side = size::icon();
                        let at = Rect::from_center_size(pos2(cell.right() - side, cell.center().y), vec2(side, side));
                        icon::paint(ui.painter(), reads.rect(at), Icon::Chain, side, look.warn);
                        rest.max.x = at.left();
                    }
                    if extra.unmatched.contains(item.name()) {
                        let side = size::icon();
                        let at = Rect::from_center_size(pos2(rest.right() - side, cell.center().y), vec2(side, side));
                        icon::paint(ui.painter(), reads.rect(at), Icon::Warning, side, look.warn);
                        let sign = ui.interact(reads.rect(at), ui.scope_id().with(("unmatched", i)), Sense::hover());
                        let _ = missing::tell(ui, sign, &cx.view.doc.font, item.name());
                        rest.max.x = at.left();
                    }
                    write_in(ui, reads.rect(rest), &shown, font(size::TEXT), look.text, false);
                }
                _ => {
                    let colour = match (glyph.is_some(), col) {
                        (false, _) => look.pale,
                        (true, Col::Name) if on => look.hold,
                        _ => look.text,
                    };
                    // A group is named after a glyph: that glyph stands for the name, in the font one edits.
                    if matches!(col, Col::LeftGroup | Col::RightGroup) && font_now.glyph(&shown).is_some() && stands(&cx.view, &shown) {
                        let inside = ui.painter().with_clip_rect(ui.clip_rect().intersect(cell));
                        let place = Rect::from_min_size(pos2(cell.left() + gap::XS, cell.top()), vec2(GLYPH, cell.height()));
                        small(&inside, cx, &shown, Reads::of(cell).rect(place), look, look.ink);
                        response.clone().on_hover_text(&shown);
                    } else {
                        write_in(ui, cell, &shown, font(size::TEXT), colour, col.number());
                    }
                }
            }
            if lead && col == self.at && col != Col::Letter {
                ui.painter().rect_stroke(cell, 2.0, Stroke::new(1.5, look.hold), StrokeKind::Inside);
            }
            pressed(ui, &response, i, col, hits);
            if let Some(taken) = taken {
                ui.painter().rect_stroke(cell, 2.0, Stroke::new(1.5, look.bad), StrokeKind::Inside);
                response.on_hover_text(fill(words.code_taken.as_str(), "letter", &taken.by));
            }
        }
    }

    /// The field over a cell.
    #[allow(clippy::too_many_arguments)]
    fn write(&self, ui: &mut Ui, cx: &PlaceCx<'_>, cell: Rect, i: usize, writing: &Writing, shown: &str, words: &GlyphsWords, hits: &mut Vec<Hit>) {
        if writing.col.way() == Way::Choice {
            hits.push(Hit::Choices(writing.col, Reads::of(cell).pos(cell.left_bottom())));
            return;
        }
        let enter = ui.input(|input| input.key_pressed(Key::Enter));
        let name = format!("{} {}", writing.name, writing.col.words(words));
        let id = cx.slot.with(("table cell", writing.col, &writing.begun));
        let typed = kit::typed(ui, cell.shrink2(vec2(1.0, 0.0)), id, &name, shown, "", writing.fresh);
        let to = match (writing.fresh, typed.has_focus) {
            (true, false) => return,
            (true, true) => To::Here,
            (false, _) if enter => To::Down,
            // A press elsewhere enters the text while the field still has the keyboard.
            (false, true) if typed.entered.is_some() => To::Away,
            (false, true) => return,
            // The framework takes Tab for itself: the field alone says that it was pressed.
            (false, false) => match typed.left_by_tab {
                Some(true) => To::Next,
                Some(false) => To::Back,
                None => To::Away,
            },
        };
        hits.push(Hit::Wrote(i, typed.entered, to));
    }
}

/// The room of a letter at the held weight, as a cell writes it.
fn room(cx: &PlaceCx<'_>, item: &Item, col: Col) -> String {
    let drawn = cx.view.get(item.name());
    let value = match col {
        Col::Left | Col::Right if drawn.bounds.is_none() => return String::new(),
        Col::Left => drawn.left(),
        Col::Right => drawn.right(),
        _ => drawn.width,
    };
    number(value.round())
}

/// Words in a cell, cut where they have no room. Those `at_end` are numbers: they end at the right in every language, so that
/// their units stand under each other.
fn write_in(ui: &Ui, cell: Rect, words: &str, face: egui::FontId, colour: egui::Color32, at_end: bool) {
    if words.is_empty() {
        return;
    }
    let inner = cell.shrink2(vec2(gap::S, 0.0));
    let galley = kit::text::lay_in(ui.painter(), words, face, colour, inner.width());
    let reads = Reads::of(inner);
    let start = (reads.anchor(Align2::LEFT_CENTER), reads.pos(inner.left_center()));
    let (anchor, at) = if at_end { (Align2::RIGHT_CENTER, inner.right_center()) } else { start };
    let text = anchor.anchor_size(at, galley.size());
    kit::tell_cut(ui, text, &galley, words);
    ui.painter().galley(text.min, galley, colour);
}

/// The glyph `name` in the middle of `cell`, at the size of the table; pale where another weight stands in.
fn small(painter: &Painter, cx: &PlaceCx<'_>, name: &str, cell: Rect, look: &Look, colour: Color32) {
    let (drawn, instead) = cx.view.shown(name);
    let colour = if instead.is_some() { look.pale } else { colour };
    let scale = GLYPH / (cx.view.em() as f32).max(1.0);
    let base = cell.center().y + GLYPH * 0.35;
    let (at, scale) = stand(&drawn, Cell { room: cell, base, scale }, 1.0);
    cx.ink.letter(painter, &drawn, at, scale, colour);
}

/// The letter in its cell.
fn picture(ui: &Ui, cx: &PlaceCx<'_>, cell: Rect, item: &Item, style: &Style, exports: bool) {
    let look = Look::of(ui);
    let letter = GLYPH;
    let code = match item {
        Item::Has(name) => {
            let inside = ui.painter().with_clip_rect(ui.clip_rect().intersect(cell));
            if stands(&cx.view, name) {
                let room = cell.shrink2(vec2(gap::S / 2.0, 1.0));
                small(&inside, cx, name, room, look, if exports { look.ink } else { look.between });
            } else {
                pale(&inside, look, &cx.view, name, cell.shrink(2.0));
            }
            return;
        }
        Item::Lacks(wish) => wish.code,
    };
    if let Some(sign) = sign(code) {
        let face = font(letter.min(style.size));
        say(ui, cell.center(), Align2::CENTER_CENTER, &sign, face, look.pale);
    }
}

fn pressed(ui: &Ui, response: &Response, i: usize, col: Col, hits: &mut Vec<Hit>) {
    if col == Col::Letter && clicks::twice(response) {
        hits.push(Hit::Open(i));
    } else if response.clicked() {
        hits.push(Hit::Cell(i, col, How::of(ui)));
    }
    if response.secondary_clicked() {
        hits.push(Hit::Menu(i, response.interact_pointer_pos().unwrap_or(response.rect.center())));
    }
}

impl Glyphs {
    /// A press on a cell: it chooses the letter. On the cell one stands on, it writes in it. In a row that is chosen with
    /// others they stay chosen, so that what is written goes to all; the letter itself chooses one.
    pub(super) fn press_cell(&mut self, i: usize, col: Col, how: How, cx: &mut PlaceCx<'_>) {
        let Some(name) = self.grid.item(i).map(|t| Arc::clone(t.name())) else { return };
        self.table.choice = None;
        let plain = how == How::Alone && col != Col::Letter && self.on.contains(&name);
        let again = plain && self.table.at == col && self.lead == name;
        self.table.at = col;
        if again {
            self.write_cell(cx);
        } else if plain && self.picked.len() > 1 {
            self.choose(self.picked.clone(), &name, cx);
        } else {
            self.press(i, how, cx);
        }
    }

    /// Begins to write in the cell one stands on. `false` where there is nothing to write.
    pub(super) fn write_cell(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let col = self.table.at;
        let names = self.real(cx);
        if names.is_empty() || (col.alone() && names.len() > 1) || cx.view.doc.font.glyph(&self.lead).is_none() {
            return false;
        }
        match col.way() {
            Way::No => return false,
            Way::Switch => {
                let font = Arc::clone(&cx.view.doc.font);
                let on = names.iter().all(|n| font.glyph(n).is_some_and(|g| g.export));
                self.set_export(!on, cx);
            }
            Way::Text | Way::Choice => {
                let name = Arc::clone(&self.lead);
                self.table.writing = Some(Writing { col, begun: Arc::clone(&name), name, names, fresh: true });
            }
        }
        true
    }

    /// What was typed in a cell goes to every letter it was begun for, and the keyboard to the next cell: Enter goes down
    /// a row while one letter is chosen, Tab goes along the row.
    pub(super) fn wrote(&mut self, i: usize, text: Option<String>, to: To, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        if to == To::Here {
            if let Some(writing) = &mut self.table.writing {
                writing.fresh = false;
            }
            return;
        }
        let Some(Writing { col, names, .. }) = self.table.writing.take() else { return };
        self.table.taken = None;
        if let Some(text) = text {
            self.enter_cell(&names, col, &text, to, cx, words);
        }
        if self.table.taken.is_some() {
            // One stays on the cell until its value is another one.
            return;
        }
        match to {
            To::Next | To::Back => {
                if let Some(col) = self.table.beside(to == To::Next, names.len() > 1) {
                    self.table.at = col;
                    self.grid.reveal_column = true;
                    self.write_cell(cx);
                }
            }
            To::Down if names.len() == 1 => {
                if let Some(next) = self.grid.step(i, Key::ArrowDown).filter(|next| *next != i) {
                    self.press(next, How::Alone, cx);
                    self.grid.reveal = Some(Arc::clone(&self.lead));
                    self.write_cell(cx);
                }
            }
            To::Down | To::Away | To::Here => {}
        }
    }

    fn enter_cell(&mut self, names: &[Arc<str>], col: Col, text: &str, to: To, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        match (col, names) {
            (Col::Name, [name]) if !text.trim().is_empty() => {
                let params = json!({ "glyph": &**name, "newName": text.trim() });
                // After Tab the answer has the next cell of the row find its letter.
                cx.ask(if matches!(to, To::Next | To::Back) { "renamed" } else { "named" }, "glyph.rename", params);
            }
            (Col::Name, _) => cx.say(words.no_name.as_str()),
            (Col::Code, [name]) => self.table.taken = Self::recode(name, text, cx, words),
            (Col::Left, _) => fields::set_room(names, Field::Left, text, cx, words),
            (Col::Right, _) => fields::set_room(names, Field::Right, text, cx, words),
            (Col::Width, _) => fields::set_room(names, Field::Width, text, cx, words),
            (Col::LeftGroup, _) => fields::set_group(names, Side::Left, text, cx),
            (Col::RightGroup, _) => fields::set_group(names, Side::Right, text, cx),
            (Col::Script, _) => fields::set_script(names, text, cx),
            _ => fields::set_cell(names, col.id(), text, cx),
        }
    }

    pub(super) fn open_choices(&mut self, col: Col, at: Pos2) {
        self.table.writing = None;
        self.table.choice = Some((col, at));
    }

    pub(super) fn sort_by(&mut self, col: Col) {
        self.table.sort = match self.table.sort {
            Some((now, true)) if now == col => Some((col, false)),
            Some((now, false)) if now == col => None,
            _ => Some((col, true)),
        };
        // The same head pressed again sorts what changed meanwhile.
        self.table.ranked = self.table.ranked.take().filter(|_| self.table.sort.is_none());
        self.grid.reveal = Some(Arc::clone(&self.lead));
    }

    pub(super) fn choose_columns(&mut self, at: Pos2) {
        self.table.choosing = Some(at);
    }

    /// The menus of the table: the values of a cell, and the columns.
    pub(super) fn table_menus(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        if let Some((col, at)) = self.table.choice {
            let names = self.real(cx);
            let font = Arc::clone(&cx.view.doc.font);
            let glyphs = || names.iter().filter_map(|n| font.glyph(n));
            let props = || glyphs().map(|g| self.table.props.as_ref().and_then(|p| p.get(g)));
            let list: Vec<Choice<Put>> = match col {
                Col::Kind => {
                    let now = same(props().map(|p| p.map(|p| KindOf::read(p.category.value.as_deref(), p.case.value.as_deref())))).flatten();
                    KindOf::ALL.into_iter().map(|k| Choice::new(Put::Kind(k), k.words(words).to_string()).checked(now == Some(k))).collect()
                }
                Col::Direction => {
                    let now = same(props().map(|p| p.and_then(|p| p.direction.value.clone()))).flatten();
                    let one = |(i, d): (usize, &&str)| Choice::new(Put::Direction(Some(i)), (*d).to_string()).checked(now.as_deref() == Some(*d));
                    let by_name = Choice::new(Put::Direction(None), words.by_code.as_str().to_string());
                    DIRECTIONS.iter().enumerate().map(one).chain([by_name]).collect()
                }
                Col::Own => {
                    let defs = &self.table.statuses;
                    let now = same(glyphs().map(|g| status::status_of(defs, g).map(|def| def.code)));
                    // Without a default one a glyph can be in none.
                    let none = (!defs.iter().any(|def| def.is_default))
                        .then(|| Choice::new(Put::Status(None), words.no_status.as_str().to_string()).checked(now == Some(None)));
                    let one = |def: &StatusDef| Choice::new(Put::Status(Some(def.code)), def.name.clone()).checked(now == Some(Some(def.code)));
                    none.into_iter().chain(defs.iter().map(one)).collect()
                }
                _ => {
                    let now = same(glyphs().map(|g| Marked::of(g.info.color.as_ref())));
                    label_choices(&cx.app.labels, now, Put::Mark)
                }
            };
            let (picked, open) = menu(ui, canvas, "table.cell", col.words(words), at, &list);
            match picked {
                Some(Put::Kind(kind)) => fields::set_kind(&names, kind, cx),
                Some(Put::Mark(mark)) => self.set_mark(mark, cx),
                Some(Put::Status(code)) if !names.is_empty() => {
                    let glyphs: Vec<&str> = names.iter().map(|name| &**name).collect();
                    cx.run("glyph.setStatus", json!({ "glyphs": glyphs, "status": code }));
                }
                Some(Put::Status(_)) => {}
                Some(Put::Direction(at)) => {
                    let text = at.and_then(|i| DIRECTIONS.get(i)).copied().unwrap_or_default();
                    fields::set_cell(&names, Col::Direction.id(), text, cx);
                }
                None => {}
            }
            if !open {
                self.table.choice = None;
            }
        }
        if let Some(at) = self.table.choosing {
            let shown = |c: Col| self.table.cols.contains(&c);
            let offered = Col::ALL.into_iter().filter(|c| self.table.offers(*c));
            let list: Vec<Choice<Col>> = offered.map(|c| Choice::new(c, c.words(words).to_string()).checked(shown(c))).collect();
            let (picked, open) = menu(ui, canvas, "table.columns", words.columns.as_str(), at, &list);
            if let Some(col) = picked {
                self.table.turn_column(col);
            }
            if !open {
                self.table.choosing = None;
            }
        }
    }
}

/// A menu at `at`: what was picked, and whether it stays open.
fn menu<T: Copy + PartialEq + Send + Sync + 'static>(
    ui: &mut Ui,
    canvas: &Response,
    id: &'static str,
    name: &str,
    at: Pos2,
    list: &[Choice<T>],
) -> (Option<T>, bool) {
    let mut open = true;
    let menu = Menu::context(name.to_string(), canvas).id_salt(id).anchor(Anchor::Point(at)).open(Bind::bound(&mut open));
    let shown = in_window(ui, canvas.id.with(id), |ui| {
        menu.show(ui, |ui, _| entry_rows(ui, list).and_then(|i| list.get(i)).and_then(Choice::value).copied())
    });
    let picked = shown.inner.flatten();
    let stays = picked.is_none() && shown.output.closed.is_none();
    (picked, stays && open)
}

impl Table {
    /// Shows a column, or takes it away. They stand in the order of [`Col::ALL`].
    fn turn_column(&mut self, col: Col) {
        if self.cols.contains(&col) {
            self.cols.retain(|c| *c != col);
            if self.at == col {
                self.at = Col::Letter;
            }
        } else {
            self.cols.push(col);
            self.cols.sort_by_key(|c| Col::ALL.iter().position(|a| a == c));
        }
    }

    pub fn save(&self) -> Value {
        let ids: Vec<&str> = self.cols.iter().map(|c| c.id()).collect();
        json!({ "columns": ids, "sort": self.sort.map(|(c, _)| c.id()), "up": self.sort.is_none_or(|(_, up)| up) })
    }

    pub fn restore(&mut self, state: &Value) {
        if let Some(ids) = state.get("columns").and_then(Value::as_array) {
            let kept: Vec<Col> = ids.iter().filter_map(Value::as_str).filter_map(Col::parse).collect();
            self.cols = Col::ALL.into_iter().filter(|c| kept.contains(c)).collect();
        }
        let up = state.get("up").and_then(Value::as_bool).unwrap_or(true);
        self.sort = state.get("sort").and_then(Value::as_str).and_then(Col::parse).map(|c| (c, up));
    }
}

#[cfg(test)]
mod tests {
    use super::{Col, Table};

    #[test]
    fn a_column_comes_and_goes_at_its_place_and_is_kept() {
        let mut table = Table::default();
        table.turn_column(Col::Script);
        table.turn_column(Col::Code);
        let at = |t: &Table, c: Col| t.cols.iter().position(|x| *x == c);
        assert_eq!((at(&table, Col::Code), at(&table, Col::Name)), (None, Some(0)));
        assert!(at(&table, Col::Kind) < at(&table, Col::Script) && at(&table, Col::Script) < at(&table, Col::Tags));
        table.sort = Some((Col::Width, false));
        let mut again = Table::default();
        again.restore(&table.save());
        assert_eq!((again.cols, again.sort), (table.cols, table.sort));
    }
}
