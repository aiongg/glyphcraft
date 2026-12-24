//! Rows of craft's list as this panel uses them: a small picture, a name, an eye, a lock, a dot of color, drag and rename.

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Affine;
use craft::behavior::{ColumnKey, ColumnWidth, DisplayOrder, EditEvent, GesturePhase, ItemSource, Selection};
use craft::theme::Srgba;
use craft::ui::contract::{Bind, CollectionEvent, ColumnSpec, Props as _, ReorderMove, ReorderRule, ShowCollection as _, ToggleColumn};
use craft::ui::list::{List, ListRow, RowInk, ThumbSize, ToggleCell, TrailingFace, TrailingPart};
use craft::ui::primitives::IconSpec;
use craft::ui::runtime::env::Label;
use egui::{Color32, Pos2, Rect, Response, Ui, pos2};

use crate::canvas::color::{ColorArt, paint, swatch};
use crate::icons;
use crate::places::shared::ink::Ink;
use crate::places::shared::store::Drawn;

const EYE: ColumnKey = ColumnKey::new("eye");
const LOCK: ColumnKey = ColumnKey::new("lock");
const NAME: ColumnKey = ColumnKey::new("name");
const SWATCH: TrailingPart = TrailingPart::new(1);

/// The picture of a row: an outline, and the em it was drawn in.
#[derive(Clone)]
pub struct Picture {
    pub drawn: Rc<Drawn>,
    pub em: f64,
    /// `None` for the list's own ink.
    pub color: Option<Color32>,
}

/// The picture of a row that has colors of its own, in place of its outline.
#[derive(Clone)]
pub struct Colored {
    pub art: Arc<ColorArt>,
    pub width: f64,
    pub em: f64,
}

#[derive(Clone, Default)]
pub struct Row {
    pub key: String,
    pub name: String,
    /// The quiet word at the end.
    pub note: String,
    pub picture: Option<Picture>,
    pub colored: Option<Colored>,
    /// `None` for a row without an eye.
    pub eye: Option<bool>,
    pub lock: Option<bool>,
    pub dot: Option<Color32>,
    /// What a press on the dot is called; the row's name when empty.
    pub dot_name: String,
    pub renames: bool,
}

/// What was done to a row.
pub enum Act {
    Press(String),
    Eye(String, bool),
    /// One row of a list has a lock at most.
    Lock(bool),
    Dot(String),
    Rename(String, String),
    Move(ReorderMove<String>),
}

struct Rows<'a>(&'a [Row]);

impl DisplayOrder<String> for Rows<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> String {
        self.0.get(at).map(|r| r.key.clone()).unwrap_or_default()
    }

    fn index_of(&self, key: &String) -> Option<usize> {
        self.0.iter().position(|r| r.key == *key)
    }

    fn depth(&self, _: usize) -> usize {
        0
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.get(at).map(|r| Cow::Borrowed(r.name.as_str()))
    }
}

impl ItemSource<String> for Rows<'_> {
    fn toggled(&self, at: usize, column: &ColumnKey) -> bool {
        let Some(row) = self.0.get(at) else { return false };
        let value = if *column == LOCK { row.lock } else { row.eye };
        value == Some(true)
    }
}

fn done<T>(event: &EditEvent<T>) -> Option<&T> {
    match event.phase() {
        Some(GesturePhase::Commit) | None => event.value(),
        _ => None,
    }
}

fn srgba(c: Color32) -> Srgba {
    let [r, g, b, a] = c.to_array();
    Srgba::new(f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0)
}

/// Where the origin of a letter stands in its picture, and the points per font unit there.
fn placed(rect: Rect, width: f64, em: f64) -> (Pos2, f32) {
    let scale = rect.height() / (em.max(1.0) as f32 * 1.25);
    (pos2(rect.center().x - width as f32 * scale / 2.0, rect.top() + rect.height() * 0.74), scale)
}

/// What a list gave in a pass.
pub struct Shown {
    pub acts: Vec<Act>,
    /// The dots that show, for what opens at one.
    pub dots: Vec<(String, Response)>,
    /// The list itself, for the menu of a row ([`craft::ui::menu::Menu::context`]).
    pub list: Response,
    /// The row whose menu is open, by a right click or the menu key.
    pub menu: Option<String>,
}

/// A list of `rows`, called `name`; `id` tells it from the other lists of the panel.
pub fn list(ui: &mut Ui, ink: &Ink, id: &str, name: &str, rows: &[Row], current: Option<&str>, drags: bool) -> Vec<Act> {
    show(ui, ink, id, name, rows, current, drags).acts
}

/// [`list`], and the dots that show, for what opens at one.
pub fn with_dots(
    ui: &mut Ui,
    ink: &Ink,
    id: &str,
    name: &str,
    rows: &[Row],
    current: Option<&str>,
    drags: bool,
) -> (Vec<Act>, Vec<(String, Response)>) {
    let shown = show(ui, ink, id, name, rows, current, drags);
    (shown.acts, shown.dots)
}

/// [`list`] with all it gave.
pub fn show(ui: &mut Ui, ink: &Ink, id: &str, name: &str, rows: &[Row], current: Option<&str>, drags: bool) -> Shown {
    let source = Rows(rows);
    let mut columns = Vec::new();
    if rows.iter().any(|r| r.eye.is_some()) {
        columns.push(ColumnSpec::toggle(EYE, Label::Empty, ToggleColumn::sweepable()).icon(icons::id("eye")));
    }
    columns.push(ColumnSpec::new(NAME, Label::Empty, ColumnWidth::fill(1.0)));
    if rows.iter().any(|r| r.lock.is_some()) {
        columns.push(ColumnSpec::toggle(LOCK, Label::Empty, ToggleColumn::sweepable()).icon(icons::id("lock")));
    }
    let current = current.map(str::to_string);
    let selection = Selection::new(current.iter().cloned().collect(), current.clone(), current.clone());
    let mut list = List::<String>::new(Label::from(name.to_string()))
        .header(false)
        .natural_height(true)
        .id_salt(("glyphcraftCanvasLayers", id))
        .columns(columns)
        .rename(true)
        .rename_column(NAME)
        .can_rename(|key: &String| rows.iter().any(|r| r.key == *key && r.renames))
        .current(current)
        .selection(Bind::given(selection));
    if drags {
        list = list.reorder(ReorderRule::new());
    }
    let mut dots = Vec::new();
    let out = list.show_items(ui, &source, &mut |key, icx| {
        let Some(row) = rows.iter().find(|r| r.key == *key) else { return ListRow::new(Label::Empty) };
        let mut item = ListRow::new(row.name.clone()).cells(icx.cells()).state(icx.row.clone());
        if let Some(on) = row.eye {
            item = item.toggle(ToggleCell::eye(EYE, on));
            if !on {
                item = item.ink(RowInk::Dimmed);
            }
        }
        if let Some(on) = row.lock {
            item = item.toggle(ToggleCell::lock(LOCK, on));
        }
        if !row.note.is_empty() {
            item = item.trailing(row.note.clone());
        }
        if let Some(color) = row.dot {
            let name = if row.dot_name.is_empty() { &row.name } else { &row.dot_name };
            item = item.trailing_part(SWATCH, TrailingFace::Icon(IconSpec::swatch(srgba(color))), name.clone());
            dots.push((row.key.clone(), icx.part_opener(SWATCH.part())));
        }
        if let Some(colored) = row.colored.clone() {
            item = item.thumb(ThumbSize::Medium, move |cx, rect| {
                let (origin, scale) = placed(rect, colored.width, colored.em);
                let (x, y, scale) = (f64::from(origin.x), f64::from(origin.y), f64::from(scale));
                let to_screen = Affine::new([scale, 0.0, 0.0, -scale, x, y]);
                paint::draw(&cx.painter.with_clip_rect(rect), &colored.art, to_screen, swatch::text(cx.ink()));
            });
        } else if let Some(picture) = row.picture.clone() {
            item = item.thumb(ThumbSize::Medium, move |cx, rect| {
                let (origin, scale) = placed(rect, picture.drawn.width, picture.em);
                let color = picture.color.unwrap_or_else(|| cx.ink());
                ink.letter(&cx.painter.with_clip_rect(rect), &picture.drawn, origin, scale, color);
            });
        }
        item
    });
    let mut acts = Vec::new();
    for event in &out.events {
        match event {
            CollectionEvent::Selection { change, .. } => {
                if let craft::behavior::SelectionChange::Set(keys) = change
                    && let Some(key) = keys.last()
                {
                    acts.push(Act::Press(key.clone()));
                }
            }
            CollectionEvent::Toggle(edit) => {
                if let Some(cell) = done(edit) {
                    acts.push(if cell.column == LOCK { Act::Lock(cell.on) } else { Act::Eye(cell.key.clone(), cell.on) });
                }
            }
            CollectionEvent::Rename(edit) => {
                if let Some(rename) = done(edit) {
                    let new = rename.name.trim();
                    if !new.is_empty() {
                        acts.push(Act::Rename(rename.key.clone(), new.to_string()));
                    }
                }
            }
            CollectionEvent::Reorder(edit) => {
                if let Some(moved) = done(edit) {
                    acts.push(Act::Move(moved.clone()));
                }
            }
            _ => {}
        }
    }
    let mut shown: Vec<(String, Response)> = Vec::new();
    // The list may build a row more than once in a pass, and each time its dot: one press is one act.
    for (key, opener) in dots {
        if shown.iter().any(|(seen, _)| *seen == key) {
            continue;
        }
        let Some(dot) = out.opener(opener) else { continue };
        if dot.clicked() {
            acts.push(Act::Dot(key.clone()));
        }
        shown.push((key, dot.clone()));
    }
    Shown { acts, dots: shown, list: out.response.clone(), menu: out.menu.as_ref().map(|request| request.key.clone()) }
}

/// `keys` after `moved`.
pub fn moved(keys: &[String], moved: &ReorderMove<String>) -> Vec<String> {
    let mut rest: Vec<String> = keys.iter().filter(|k| !moved.keys.contains(k)).cloned().collect();
    let tail = rest.split_off(moved.to.min(rest.len()));
    rest.extend(moved.keys.iter().cloned());
    rest.extend(tail);
    rest
}
