//! The app's own filters: To Review, Unspaced, Changed, the glyphs that use a component and those not on a character list. Their rows in the sidebar, and what they and a kind of component
//! leave of the glyphs the engine answers.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_kit::controls::list_row;
use glyphcraft_kit::engine::model::Review;
use glyphcraft_kit::state::ListOf;
use glyphcraft_kit::tongue::{Label, own};
use glyphcraft_kit::{Cx, Overview, Ui, Value, fill, json, size};
use glyphcraft_widgets::shape_menu::all_users;
use glyphcraft_widgets::{Asked, is_changed};

use crate::parts;
use crate::sidebar::{name_and_count, number};

const UNSPACED: &str = "spacing.listUnspaced";

fn unspaced(ui: &Ui, cx: &Cx<'_>, asked: &Asked) -> Option<Rc<Value>> {
    asked.get(ui, cx, UNSPACED, &json!({ "masters": [cx.master()?] })).map(|answer| answer.value)
}

/// The character list and the exported glyphs that are not on it.
fn off_list(ui: &Ui, cx: &Cx<'_>, asked: &Asked, of: ListOf) -> Option<Rc<Value>> {
    let params = match of {
        ListOf::Font => json!({ "missing": true }),
        ListOf::Style(at) => json!({ "missing": true, "instance": at }),
    };
    asked.get(ui, cx, "font.characterList", &params).map(|answer| answer.value)
}

fn missing(answer: &Value) -> impl Iterator<Item = &str> {
    answer.get("missing").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

/// The glyphs in an answer of [`UNSPACED`] about one master.
fn names(answer: &Value) -> impl Iterator<Item = &str> {
    let list = answer.get("glyphs").and_then(Value::as_array);
    list.into_iter().flatten().filter_map(Value::as_str)
}

/// The glyphs changed since the last save.
#[derive(Default)]
struct Changed {
    /// The font, its state and the saved font they were looked for in.
    of: Option<(u64, u64, usize)>,
    names: Rc<HashSet<String>>,
}

impl Changed {
    fn read(&mut self, cx: &Cx<'_>) -> Rc<HashSet<String>> {
        if let Some(doc) = cx.doc() {
            let now = Some((doc.id, doc.revision, Arc::as_ptr(&doc.saved).addr()));
            if self.of != now {
                self.of = now;
                self.names = Rc::new(doc.font.glyphs.iter().filter(|glyph| is_changed(doc, glyph)).map(|glyph| glyph.name.to_string()).collect());
            }
        }
        self.names.clone()
    }
}

/// The glyphs that use a component.
#[derive(Default)]
struct Users {
    /// The font, its state and the component they were looked for in.
    of: Option<(u64, u64, String)>,
    names: Rc<HashSet<String>>,
}

impl Users {
    fn read(&mut self, cx: &Cx<'_>, name: &str) -> Rc<HashSet<String>> {
        if let Some(doc) = cx.doc() {
            let now = Some((doc.id, doc.revision, name.to_owned()));
            if self.of != now {
                self.of = now;
                self.names = Rc::new(all_users(&doc.font, name).into_iter().collect());
            }
        }
        self.names.clone()
    }
}

/// The rows at the top of the section Filters.
#[derive(Default)]
pub(crate) struct Rows {
    /// The font and its state, and how many glyphs are to review there.
    to_review: Option<((u64, u64), usize)>,
    unspaced: Asked,
    changed: Changed,
    users: Users,
    off_list: Asked,
}

impl Rows {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Some(answer) = unspaced(ui, cx, &self.unspaced) {
            row(ui, cx, "Unspaced", names(&answer).count(), |overview| &mut overview.unspaced);
        }
        if let Some(doc) = cx.doc() {
            let now = (doc.id, doc.revision);
            let count = match self.to_review {
                Some((of, count)) if of == now => count,
                _ => doc.font.glyphs.iter().filter(|glyph| glyph.info.review() == Some(Review::ToReview)).count(),
            };
            self.to_review = Some((now, count));
            row(ui, cx, "To Review", count, |overview| &mut overview.to_review);
        }
        let changed = self.changed.read(cx).len();
        row(ui, cx, "Changed", changed, |overview| &mut overview.changed);
        // It is there only while it is on: the bar over an open component turns it on, a click here off.
        if let Some(name) = &cx.stand.overview.uses {
            let count = self.users.read(cx, name).len();
            let (rect, response) = list_row(ui, ("own filter", "uses"), true, size::control());
            name_and_count(ui, rect, rect.left() + 14.0, &fill!("Uses {name}", name), &number(count as u64));
            if response.clicked() || cx.font().is_some_and(|font| font.glyph(name).is_none()) {
                cx.desk(|_, stand| stand.overview.uses = None);
            }
        }
        // As that one: Font Info turns it on.
        if let Some(of) = cx.stand.overview.off_list {
            let answer = off_list(ui, cx, &self.off_list, of);
            let list = answer.as_ref().and_then(|answer| answer.get("list")?.as_str());
            let count = answer.as_ref().map_or(0, |answer| missing(answer).count());
            let (rect, response) = list_row(ui, ("own filter", "character list"), true, size::control());
            let name = fill!("Not in {list}", list = list.map_or_else(|| Label::from("Character List"), own));
            name_and_count(ui, rect, rect.left() + 14.0, &name, &number(count as u64));
            // It goes with the list it is about.
            if response.clicked() || answer.is_some() && list.is_none() || self.off_list.refused().is_some() {
                cx.desk(|_, stand| stand.overview.off_list = None);
            }
        }
    }
}

/// A filter with how many glyphs it leaves. A click shows them alone; with ⌘ the filter narrows what is shown, as a tag does.
fn row(ui: &mut Ui, cx: &Cx<'_>, label: &'static str, count: usize, of: fn(&mut Overview) -> &mut bool) {
    let chosen = *of(&mut cx.stand.overview.clone());
    let (rect, response) = list_row(ui, ("own filter", label), chosen, size::control());
    name_and_count(ui, rect, rect.left() + 14.0, &label.into(), &number(count as u64));
    if response.clicked() {
        let add = ui.input(|input| input.modifiers.command);
        cx.desk(move |_, stand| {
            if !add {
                stand.overview.show_all();
            }
            let on = of(&mut stand.overview);
            *on = !*on;
        });
    }
}

/// What the filters leave, and for a kind of component its order. Two are the same when they were read from the same answers.
#[derive(Default)]
pub(crate) struct Left {
    unspaced: Option<Rc<Value>>,
    changed: Option<Rc<HashSet<String>>>,
    users: Option<Rc<HashSet<String>>>,
    off_list: Option<Rc<Value>>,
    components: Option<(Rc<Value>, String)>,
}

impl PartialEq for Left {
    fn eq(&self, other: &Left) -> bool {
        fn same<T>(a: Option<&Rc<T>>, b: Option<&Rc<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        let kind = |left: &Left| left.components.as_ref().map(|(_, kind)| kind.clone());
        same(self.unspaced.as_ref(), other.unspaced.as_ref())
            && same(self.changed.as_ref(), other.changed.as_ref())
            && same(self.users.as_ref(), other.users.as_ref())
            && same(self.off_list.as_ref(), other.off_list.as_ref())
            && same(self.components.as_ref().map(|(answer, _)| answer), other.components.as_ref().map(|(answer, _)| answer))
            && kind(self) == kind(other)
    }
}

impl Left {
    /// Whether the filters put the glyphs in an order of their own, which no heading fits.
    pub fn orders(&self) -> bool {
        self.components.is_some()
    }

    /// `names` without the glyphs the filters leave out.
    pub fn of(&self, mut names: Vec<String>) -> Vec<String> {
        if let Some(answer) = &self.unspaced {
            let keep: HashSet<&str> = self::names(answer).collect();
            names.retain(|name| keep.contains(name.as_str()));
        }
        if let Some(answer) = &self.off_list {
            let keep: HashSet<&str> = missing(answer).collect();
            names.retain(|name| keep.contains(name.as_str()));
        }
        for kept in [&self.changed, &self.users].into_iter().flatten() {
            names.retain(|name| kept.contains(name));
        }
        if let Some((answer, kind)) = &self.components {
            let places: HashMap<&str, usize> = parts::names(answer, kind).enumerate().map(|(at, name)| (name, at)).collect();
            names.retain(|name| places.contains_key(name.as_str()));
            names.sort_by_key(|name| places.get(name.as_str()).copied());
        }
        names
    }
}

/// Asks for what the selected filters leave.
#[derive(Default)]
pub(crate) struct Filters {
    unspaced: Asked,
    components: Asked,
    changed: Changed,
    users: Users,
    off_list: Asked,
}

impl Filters {
    /// `None` until every answer is there; an error when the engine refuses one.
    pub fn read(&mut self, ui: &Ui, cx: &Cx<'_>) -> Result<Option<Left>, String> {
        let overview = &cx.stand.overview;
        let mut left = Left::default();
        if overview.unspaced {
            match (unspaced(ui, cx, &self.unspaced), self.unspaced.refused()) {
                (Some(answer), _) => left.unspaced = Some(answer),
                (None, Some(problem)) => return Err(problem),
                (None, None) => return Ok(None),
            }
        }
        if let Some(kind) = &overview.components {
            match (parts::ask(ui, cx, &self.components), self.components.refused()) {
                (Some(answer), _) => left.components = Some((answer, kind.clone())),
                (None, Some(problem)) => return Err(problem),
                (None, None) => return Ok(None),
            }
        }
        if overview.changed {
            left.changed = Some(self.changed.read(cx));
        }
        if let Some(name) = &overview.uses {
            left.users = Some(self.users.read(cx, name));
        }
        if let Some(of) = overview.off_list {
            match (off_list(ui, cx, &self.off_list, of), self.off_list.refused()) {
                (Some(answer), _) => left.off_list = Some(answer),
                (None, Some(problem)) => return Err(problem),
                (None, None) => return Ok(None),
            }
        }
        Ok(Some(left))
    }
}
