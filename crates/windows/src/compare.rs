//! 22.2.4 Compare: what differs between two versions of a font, two masters or the fonts of a family. At the left the parts
//! of a font with their differences, at the top a menu for each font. Two fonts take values from each other.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::text::LayoutJob;
use egui::{Align, Rect, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, FilePick, Label, Look, Part, Room, Value, Way, gap, json, own, plain, size, t, told, way};

mod body;
mod data;
mod draw;
mod head;
mod report;

use data::{From, GLYPHS, GROUPS, MOST_COLUMNS, Made};

use crate::opened::{Opened, Spotted};

/// The width of the list at the left.
const LEFT: f32 = 172.0;
/// After how long a comparison that is being made shows the old one paler, in seconds.
const PALE_AFTER: f64 = 0.15;

/// An open font as the window sees it.
struct Doc {
    id: u64,
    revision: u64,
    title: String,
    path: Option<PathBuf>,
    font: Arc<Font>,
    /// It differs from its file.
    changed: bool,
}

/// One column: a font and the id of a master.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Side {
    from: From,
    master: String,
}

/// What a comparison is of: each column, and the state of its font.
type Key = Vec<(From, u64, String)>;

struct Pending {
    key: Key,
    since: f64,
    answer: Receiver<Result<Made, String>>,
}

/// The rows that are selected, and the one a click with ⇧ starts from.
#[derive(Default)]
struct Chosen {
    all: BTreeSet<String>,
    last: Option<String>,
}

impl Chosen {
    /// A click on `id`, one of `order` as they are seen.
    fn click(&mut self, id: &str, order: &[&str], keys: egui::Modifiers) {
        let place = |of: &str| order.iter().position(|one| *one == of);
        let range = self.last.as_deref().filter(|_| keys.shift).and_then(place).zip(place(id));
        if let Some((from, to)) = range {
            self.all = order.iter().skip(from.min(to)).take(from.abs_diff(to) + 1).map(|one| (*one).to_owned()).collect();
            return;
        }
        if keys.command {
            if !self.all.remove(id) {
                self.all.insert(id.to_owned());
            }
        } else {
            self.all = BTreeSet::from([id.to_owned()]);
        }
        self.last = Some(id.to_owned());
    }

    /// The row `id` alone, or all that are selected when it is one of them.
    fn with(&self, id: &str) -> BTreeSet<String> {
        if self.all.contains(id) { self.all.clone() } else { BTreeSet::from([id.to_owned()]) }
    }
}

/// The file each font was last compared with, by the font's own file, for as long as the app runs.
static LAST: Mutex<BTreeMap<PathBuf, PathBuf>> = Mutex::new(BTreeMap::new());

fn last_of(font: &PathBuf) -> Option<PathBuf> {
    LAST.lock().ok()?.get(font).cloned()
}

fn keep_last(font: &PathBuf, file: Option<&PathBuf>) {
    let Ok(mut last) = LAST.lock() else { return };
    match file {
        Some(file) => last.insert(font.clone(), file.clone()),
        None => last.remove(font),
    };
}

/// What the person did.
enum Deed {
    Section(usize),
    /// Another font or master in a column.
    Put(usize, Side),
    Add(Side),
    Remove(usize),
    Swap,
    /// Asks for a file for the column, or for a new one.
    Choose(Option<usize>),
    Turn(usize),
    /// Which value of the glyphs stands in the columns of a family.
    Value(usize),
    Show(usize),
    /// Takes what the rows have in one column over to the other.
    Take {
        from: usize,
        to: usize,
        rows: BTreeSet<String>,
    },
    Open(usize, String),
    /// Saves the list of all differences.
    Save,
}

pub struct Compare {
    docs: Rc<RefCell<Vec<Doc>>>,
    sides: Vec<Side>,
    /// The fonts of the files that are not open.
    files: Rc<RefCell<HashMap<PathBuf, Arc<Font>>>>,
    /// A file that was chosen, for a column or for a new one.
    picked: Rc<RefCell<Option<(Option<usize>, PathBuf)>>>,
    made: Option<(Key, Rc<Made>)>,
    pending: Option<Pending>,
    section: usize,
    on: [bool; 6],
    value: usize,
    show: usize,
    find: String,
    chosen: Chosen,
    words: Rc<RefCell<String>>,
    opened: Opened,
    /// The file of the font in front, and whether its last file was asked for.
    front: Option<PathBuf>,
    recalled: bool,
    /// The last file was there to compare with.
    last: bool,
    /// The saved file of the one open font, while it stands in the second column by itself.
    saved: Option<PathBuf>,
    /// What taking from each of the first two columns is called, made for each frame.
    tips: [Label<'static>; 2],
}

impl Default for Compare {
    fn default() -> Compare {
        Compare {
            docs: Rc::default(),
            sides: Vec::new(),
            files: Rc::default(),
            picked: Rc::default(),
            made: None,
            pending: None,
            section: GLYPHS,
            on: [true; 6],
            value: 0,
            show: 0,
            find: String::new(),
            chosen: Chosen::default(),
            words: Rc::default(),
            opened: Opened::default(),
            front: None,
            recalled: false,
            last: false,
            saved: None,
            tips: [own(""), own("")],
        }
    }
}

/// The master of `font` with the name `wanted`, else its first one.
fn master_like(font: &Font, wanted: &str) -> String {
    let named = font.masters.iter().find(|master| master.name == wanted);
    named.or_else(|| font.masters.first()).map(|master| master.id.to_string()).unwrap_or_default()
}

/// The columns at the start: all fonts of the family in front when more than two are open, else the font in front and the
/// next one, else the one font alone.
fn at_start(docs: &[Doc], front: u64) -> Vec<Side> {
    let Some(at) = docs.iter().position(|doc| doc.id == front) else { return Vec::new() };
    let Some(here) = docs.get(at) else { return Vec::new() };
    let name = here.font.masters.first().map(|master| master.name.to_string()).unwrap_or_default();
    let side = |doc: &Doc| Side { from: From::Open(doc.id), master: master_like(&doc.font, &name) };
    let family: Vec<Side> = docs.iter().filter(|doc| doc.font.family_name == here.font.family_name).map(side).take(MOST_COLUMNS).collect();
    if family.len() > 2 {
        return family;
    }
    match docs.iter().cycle().skip(at + 1).take(docs.len().saturating_sub(1)).next() {
        Some(next) => vec![side(here), side(next)],
        None => vec![side(here)],
    }
}

impl Part for Compare {
    fn room(&self) -> Room {
        Room::Size([640.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(front) = cx.doc().map(|doc| doc.id) else { return };
        self.watch(ui, cx);
        if !self.settle(front) {
            return;
        }
        self.recall(ui, cx, front);
        self.saved_file(ui, cx);
        self.compare(ui);

        let all = ui.available_rect_before_wrap().expand(gap::m());
        let way = Way::of(all);
        let left = way.rect(Rect::from_min_size(all.min, vec2(LEFT, all.height())));
        let main = way.rect(Rect::from_min_max(pos2(all.left() + LEFT, all.top()), all.max));
        let mut deeds = Vec::new();
        self.tips = head::take_words(self);
        let made = self.made.as_ref().map(|(_, made)| Rc::clone(made));
        head::list(ui, left, self, made.as_deref(), &mut deeds);
        let under = head::fonts(ui, main, self, &mut deeds);
        let rest = self.said(ui, main.with_min_y(under));
        // Until the comparison of other columns is there, the old one is not of the menus above.
        if let Some(made) = made.filter(|made| made.columns.len() == self.sides.len()) {
            let now = ui.input(|input| input.time);
            let pale = self.pending.as_ref().is_some_and(|pending| now - pending.since > PALE_AFTER);
            let mut inner = ui.new_child(UiBuilder::new().max_rect(rest).id_salt("body"));
            if pale {
                inner.multiply_opacity(0.55);
            }
            body::show(&mut inner, rest, self, &made, &mut deeds);
        }
        for deed in deeds {
            self.act(cx, deed);
            ui.ctx().request_repaint();
        }
    }
}

impl Compare {
    /// Looks after each frame whether a font was opened, closed or changed, as this may happen in another window.
    fn watch(&self, ui: &Ui, cx: &Cx<'_>) {
        let docs = Rc::clone(&self.docs);
        let (ctx, viewport) = (ui.ctx().clone(), ui.ctx().viewport_id());
        cx.work(move |session, _, _| {
            let open = session.documents();
            let same = docs.borrow().iter().map(|doc| (doc.id, doc.revision)).eq(open.iter().map(|doc| (doc.id, doc.revision)));
            if !same {
                *docs.borrow_mut() = open
                    .iter()
                    .map(|doc| Doc {
                        id: doc.id,
                        revision: doc.revision,
                        title: doc.title.clone(),
                        path: doc.path.clone(),
                        font: Arc::clone(&doc.font),
                        changed: doc.modified(),
                    })
                    .collect();
                ctx.request_repaint_of(viewport);
            }
            None
        });
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }

    /// Brings the columns in line with what is open. `false` while nothing is known yet.
    fn settle(&mut self, front: u64) -> bool {
        let docs = self.docs.borrow();
        if docs.is_empty() {
            return false;
        }
        let files = self.files.borrow();
        if !self.sides.is_empty()
            && let Some((column, path)) = self.picked.borrow_mut().take()
            && let Some(font) = files.get(&path)
        {
            let first = self.sides.first().and_then(|side| docs.iter().find(|doc| side.from == From::Open(doc.id)));
            let name = first.and_then(|doc| doc.font.masters.first()).map(|master| master.name.to_string()).unwrap_or_default();
            if let Some(own) = self.front.as_ref().filter(|own| **own != path) {
                keep_last(own, Some(&path));
            }
            let side = Side { master: master_like(font, &name), from: From::File(path) };
            let at = column.filter(|at| *at < self.sides.len());
            if let Some(slot) = at.and_then(|at| self.sides.get_mut(at)) {
                *slot = side;
            } else if self.sides.len() < MOST_COLUMNS {
                self.sides.push(side);
            }
        }
        self.sides.retain_mut(|side| {
            let font = match &side.from {
                From::Open(id) => docs.iter().find(|doc| doc.id == *id).map(|doc| &doc.font),
                From::File(path) => files.get(path),
            };
            let Some(font) = font else { return false };
            if !font.masters.iter().any(|master| *master.id == *side.master) {
                side.master = master_like(font, "");
            }
            true
        });
        // Saved again, the file holds what the font does: it leaves the column, and is read anew after the next change.
        if let Some(saved) = self.saved.clone()
            && !docs.iter().any(|doc| doc.changed && doc.path.as_ref() == Some(&saved))
        {
            self.sides.retain(|side| side.from != From::File(saved.clone()));
            self.saved = None;
            drop(files);
            self.files.borrow_mut().remove(&saved);
        }
        if self.sides.len() < 2 {
            self.sides = at_start(&docs, front);
        }
        !self.sides.is_empty()
    }

    /// Beside the one open font, once it has changes, stands the file it was saved in.
    fn saved_file(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if self.last || self.saved.is_some() || self.sides.len() != 1 {
            return;
        }
        let path = self
            .docs
            .borrow()
            .iter()
            .find(|doc| self.sides.first().is_some_and(|side| side.from == From::Open(doc.id)) && doc.changed)
            .and_then(|doc| doc.path.clone());
        let Some(path) = path else { return };
        self.saved = Some(path.clone());
        self.files.borrow_mut().remove(&path);
        self.read(ui, cx, None, path);
    }

    /// Puts the file this font was last compared with in the second column, once.
    fn recall(&mut self, ui: &Ui, cx: &Cx<'_>, front: u64) {
        if std::mem::replace(&mut self.recalled, true) {
            return;
        }
        self.front = self.docs.borrow().iter().find(|doc| doc.id == front).and_then(|doc| doc.path.clone());
        if let Some(path) = self.front.as_ref().and_then(last_of) {
            self.last = true;
            self.read(ui, cx, Some(1), path);
        }
    }

    /// Reads a file for a column.
    fn read(&self, ui: &Ui, cx: &Cx<'_>, column: Option<usize>, path: PathBuf) {
        let (files, picked, words) = (Rc::clone(&self.files), Rc::clone(&self.picked), Rc::clone(&self.words));
        let (ctx, viewport) = (ui.ctx().clone(), ui.ctx().viewport_id());
        cx.work(move |session, _, _| {
            read_into(session, column, &path, &files, &picked, &words);
            ctx.request_repaint_of(viewport);
            None
        });
    }

    /// Takes a finished comparison, and starts one when the columns or their fonts are not those of the last.
    fn compare(&mut self, ui: &Ui) {
        if let Some(pending) = self.pending.take() {
            match pending.answer.try_recv() {
                Ok(Ok(made)) => {
                    // A family starts with the first kind of difference there is.
                    let differs = |kind: usize| made.glyphs.iter().any(|glyph| glyph.differs(kind));
                    if made.columns.len() > 2 && !differs(self.value) {
                        self.value = (0..data::KINDS.len()).find(|kind| differs(*kind)).unwrap_or(self.value);
                    }
                    self.made = Some((pending.key, Rc::new(made)));
                }
                Ok(Err(words)) => {
                    // Kept with its key, so that the same isn't asked again and again.
                    *self.words.borrow_mut() = words;
                    self.made = Some((pending.key, Rc::new(Made::default())));
                }
                Err(TryRecvError::Empty) => self.pending = Some(pending),
                Err(TryRecvError::Disconnected) => {
                    *self.words.borrow_mut() = "The fonts could not be compared.".to_owned();
                    self.made = Some((pending.key, Rc::new(Made::default())));
                }
            }
        }
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            return;
        }
        if self.sides.len() < 2 {
            self.made = None;
            return;
        }
        let docs = self.docs.borrow();
        let files = self.files.borrow();
        let mut key = Key::new();
        let mut columns = Vec::new();
        for side in &self.sides {
            let found = match &side.from {
                From::Open(id) => docs.iter().find(|doc| doc.id == *id).map(|doc| (&doc.font, doc.revision)),
                From::File(path) => files.get(path).map(|font| (font, 0)),
            };
            let Some((font, revision)) = found else { return };
            key.push((side.from.clone(), revision, side.master.clone()));
            columns.push(data::Column { from: side.from.clone(), font: Arc::clone(font), master: side.master.clone() });
        }
        if self.made.as_ref().is_some_and(|(made, _)| *made == key) {
            return;
        }
        let (send, answer) = channel();
        let (ctx, viewport) = (ui.ctx().clone(), ui.ctx().viewport_id());
        make(columns, move |made| {
            // The window may be gone by now.
            let _ = send.send(made);
            ctx.request_repaint_of(viewport);
        });
        self.pending = Some(Pending { key, since: ui.input(|input| input.time), answer });
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }

    /// What the engine refused or left out, at the foot of `rect`; gives what is left of it.
    fn said(&self, ui: &Ui, rect: Rect) -> Rect {
        let words = self.words.borrow().clone();
        if words.is_empty() {
            return rect;
        }
        let look = Look::of(ui);
        let font = egui::FontId::proportional(size::WORDS);
        let mut job = LayoutJob::simple(told(&words), font, look.warn, (rect.width() - 2.0 * gap::l()).max(1.0));
        job.halign = if way::from_right() { Align::Max } else { Align::Min };
        let galley = ui.painter().layout_job(job);
        let top = rect.bottom() - galley.size().y.min(rect.height() / 2.0) - gap::m();
        ui.painter().with_clip_rect(rect).galley(Way::of(rect).pos(pos2(rect.left() + gap::l(), top)), galley, look.warn);
        rect.with_max_y(top - gap::s())
    }

    fn act(&mut self, cx: &Cx<'_>, deed: Deed) {
        match deed {
            Deed::Section(at) => {
                self.section = at;
                self.chosen = Chosen::default();
            }
            Deed::Put(at, side) => {
                if let Some(slot) = self.sides.get_mut(at) {
                    if let (From::File(_), From::Open(_), Some(own)) = (&slot.from, &side.from, &self.front) {
                        keep_last(own, None);
                    }
                    *slot = side;
                    self.fresh();
                }
            }
            Deed::Add(side) => {
                if self.sides.len() < MOST_COLUMNS {
                    self.sides.push(side);
                    self.fresh();
                }
            }
            Deed::Remove(at) => {
                if at < self.sides.len() && self.sides.len() > 2 {
                    self.sides.remove(at);
                    self.fresh();
                }
            }
            Deed::Swap => {
                self.sides.reverse();
                self.fresh();
            }
            Deed::Choose(column) => self.choose_file(cx, column),
            Deed::Turn(at) => {
                if let Some(on) = self.on.get_mut(at) {
                    *on = !*on;
                }
            }
            Deed::Value(at) => self.value = at,
            Deed::Show(at) => self.show = at,
            Deed::Take { from, to, rows } => self.take(cx, from, to, &rows),
            Deed::Open(at, glyph) => self.open(cx, at, glyph),
            Deed::Save => self.save(cx),
        }
    }

    /// Other columns: what was selected and said was about the old ones.
    fn fresh(&mut self) {
        self.chosen = Chosen::default();
        self.words.borrow_mut().clear();
    }

    fn choose_file(&self, cx: &Cx<'_>, column: Option<usize>) {
        let pick = FilePick {
            saves: false,
            title: t("Choose File").to_owned(),
            kinds: vec![(t("Fonts").to_owned(), vec!["glyphcraft", "glyphs", "glyphspackage", "ufo", "designspace", "sfd", "ttf", "otf"])],
            name: None,
        };
        let (files, picked, words) = (Rc::clone(&self.files), Rc::clone(&self.picked), Rc::clone(&self.words));
        cx.pick(pick, move |session, path| {
            read_into(session, column, path, &files, &picked, &words);
            None
        });
    }

    /// Writes what the rows have in the column `from` into the font of the column `to`, as one step of Undo there.
    fn take(&mut self, cx: &Cx<'_>, from: usize, to: usize, ids: &BTreeSet<String>) {
        let Some((_, made)) = &self.made else { return };
        let mut rows: Vec<Value> = Vec::new();
        if self.section == GLYPHS {
            for glyph in made.glyphs.iter().filter(|glyph| ids.contains(&glyph.name) && glyph.has.get(from) == Some(&true)) {
                rows.push(json!({ "category": "glyph", "key": glyph.name }));
                if self.on.get(GROUPS) == Some(&true) && glyph.differs(GROUPS) {
                    rows.push(json!({ "category": "kerningGroup", "key": glyph.name }));
                }
            }
        } else if let Some(section) = made.rows.get(self.section) {
            for row in section.iter().filter(|row| ids.contains(&row.id) && row.gives(from)) {
                rows.extend(row.takes.iter().cloned());
            }
        }
        let (Some(giver), Some(taker), Some(first), Some(second)) =
            (made.columns.get(from), made.columns.get(to), made.columns.first(), made.columns.get(1))
        else {
            return;
        };
        let From::Open(into) = taker.from else { return };
        if rows.is_empty() {
            return;
        }
        // The engine's useLeft writes the left value into the right font.
        let command = if to == 1 { "compareFonts.useLeft" } else { "compareFonts.useRight" };
        let sides = [(first.from.clone(), first.master.clone()), (second.from.clone(), second.master.clone())];
        let file = match &giver.from {
            From::File(path) => Some(path.clone()),
            From::Open(_) => None,
        };
        let words = Rc::clone(&self.words);
        // The switches name the engine's kinds in their order.
        const PARTS: [&str; 6] = ["outline", "width", "sidebearings", "components", "anchors", "groups"];
        let kinds: Vec<&str> = PARTS.into_iter().zip(self.on).filter_map(|(kind, on)| on.then_some(kind)).collect();
        let kinds = (self.section == GLYPHS).then_some(kinds);
        cx.work(move |session, _, _| {
            let mut asked = json!({ "rows": rows });
            if let (Some(kinds), Some(map)) = (kinds, asked.as_object_mut()) {
                map.insert("kinds".to_owned(), json!(kinds));
            }
            let said = write(session, command, sides, file, asked, into);
            *words.borrow_mut() = said.unwrap_or_else(|words| words);
            None
        });
    }

    fn save(&self, cx: &Cx<'_>) {
        let Some((_, made)) = &self.made else { return };
        let made = Rc::clone(made);
        let names: Vec<String> = self
            .sides
            .iter()
            .map(|side| {
                let (name, version, master) = head::names(self, side);
                format!("{name} {} · {master}", version.english())
            })
            .collect();
        // As the window shows them.
        let on = self.on;
        let pick = FilePick {
            saves: true,
            title: t("Save Report").to_owned(),
            kinds: vec![(t("Report").to_owned(), vec!["html", "md", "txt"])],
            name: Some("differences.html".to_owned()),
        };
        let words = Rc::clone(&self.words);
        cx.pick(pick, move |_, path| {
            let text = report::text(path, &made, &names, on);
            let wrote = glyphcraft_format::write_atomic(path, text.as_bytes());
            *words.borrow_mut() = wrote.err().map(|e| format!("The report was not saved: {e}")).unwrap_or_default();
            None
        });
    }

    fn open(&self, cx: &Cx<'_>, at: usize, glyph: String) {
        let Some(side) = self.sides.get(at) else { return };
        let From::Open(id) = side.from else { return };
        if cx.doc().is_some_and(|doc| doc.id == id) {
            let master = Some(side.master.clone());
            self.opened.spot(cx, Spotted { glyph, master, ..Spotted::default() });
            return;
        }
        crate::opened::in_font(cx, id, glyph, side.master.clone());
        // Its window comes to the front.
        cx.work(move |session, _, _| {
            let index = session.position_of(id)?;
            session.execute("document.activate", &json!({ "index": index })).err().map(|e| plain(&e))
        });
    }
}

fn read_into(
    session: &Session,
    column: Option<usize>,
    path: &std::path::Path,
    files: &RefCell<HashMap<PathBuf, Arc<Font>>>,
    picked: &RefCell<Option<(Option<usize>, PathBuf)>>,
    words: &RefCell<String>,
) {
    match glyphcraft_kit::engine::project::read_font_as_opened(session, path) {
        Ok(font) => {
            files.borrow_mut().insert(path.to_path_buf(), Arc::new(font));
            *picked.borrow_mut() = Some((column, path.to_path_buf()));
            words.borrow_mut().clear();
        }
        Err(e) => *words.borrow_mut() = plain(&e),
    }
}

/// Takes rows over from one side; gives what there is to say about it.
fn write(
    session: &mut Session,
    command: &str,
    sides: [(From, String); 2],
    file: Option<PathBuf>,
    mut asked: Value,
    into: u64,
) -> Result<String, String> {
    let closed = || "That font was closed.".to_owned();
    session.position_of(into).ok_or_else(closed)?;
    for (key, (from, master)) in ["left", "right"].into_iter().zip(sides) {
        let side = match from {
            From::Open(id) => json!({ "document": session.position_of(id).ok_or_else(closed)?, "master": master }),
            From::File(_) => json!({ "master": master }),
        };
        if let Some(map) = asked.as_object_mut() {
            map.insert(key.to_owned(), side);
        }
    }
    if let (Some(file), Some(map)) = (file, asked.as_object_mut()) {
        map.insert("file".to_owned(), json!(file));
    }
    let reply = session.execute(command, &asked).map_err(|e| plain(&e))?;
    let list = |key: &str| reply.get(key).and_then(Value::as_array).into_iter().flatten();
    let skipped = list("skipped").filter_map(|one| one.get("reason")?.as_str());
    let mut said: Vec<String> = skipped.map(|why| format!("Left out: {why}")).collect();
    said.extend(list("warnings").filter_map(Value::as_str).map(str::to_owned));
    said.dedup();
    let more = said.len().saturating_sub(4);
    said.truncate(4);
    if more > 0 {
        let message = format!("And {more} more.");
        said.push(message);
    }
    Ok(said.iter().map(|words| glyphcraft_kit::sentence(words)).collect::<Vec<_>>().join("\n"))
}

/// Compares beside the window, so that a large font doesn't hold it up.
#[cfg(not(target_arch = "wasm32"))]
fn make(columns: Vec<data::Column>, done: impl FnOnce(Result<Made, String>) + Send + 'static) {
    // Without a thread nothing is compared, and the window says so: the sender goes with the closure.
    if let Err(e) = std::thread::Builder::new().name("compare".to_owned()).spawn(move || done(data::make(columns))) {
        log::warn!("no thread to compare on: {e}");
    }
}

#[cfg(target_arch = "wasm32")]
fn make(columns: Vec<data::Column>, done: impl FnOnce(Result<Made, String>)) {
    done(data::make(columns));
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// An accent that stands elsewhere than its anchors would put it is what opening adjusts.
    #[test]
    fn a_font_and_its_own_file_show_no_difference() -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("glyphcraft-compare-{}.ufo", std::process::id()));
        let plist = |body: &str| format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>{body}</dict></plist>\n");
        let glif = |name: &str, body: &str| {
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"{name}\" format=\"2\"><advance width=\"600\"/>{body}</glyph>\n")
        };
        let square = "<contour><point x=\"0\" y=\"0\" type=\"line\"/><point x=\"100\" y=\"0\" type=\"line\"/><point x=\"100\" y=\"100\" type=\"line\"/></contour>";
        std::fs::create_dir_all(folder.join("glyphs"))?;
        let files = [
            ("metainfo.plist", plist("<key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer>")),
            ("fontinfo.plist", plist("<key>familyName</key><string>Test</string><key>unitsPerEm</key><integer>1000</integer>")),
            (
                "glyphs/contents.plist",
                plist(
                    "<key>A</key><string>A_.glif</string><key>acutecomb</key><string>acutecomb.glif</string><key>Aacute</key><string>A_acute.glif</string>",
                ),
            ),
            ("glyphs/A_.glif", glif("A", &format!("<anchor x=\"300\" y=\"700\" name=\"top\"/><outline>{square}</outline>"))),
            ("glyphs/acutecomb.glif", glif("acutecomb", &format!("<anchor x=\"50\" y=\"600\" name=\"_top\"/><outline>{square}</outline>"))),
            (
                "glyphs/A_acute.glif",
                glif("Aacute", "<outline><component base=\"A\"/><component base=\"acutecomb\" xOffset=\"17\" yOffset=\"31\"/></outline>"),
            ),
        ];
        for (name, text) in files {
            std::fs::write(folder.join(name), text)?;
        }
        let mut session = Session::new();
        session.execute("file.open", &json!({ "path": folder }))?;
        let open = session.documents().first().map(|doc| Arc::clone(&doc.font)).ok_or("nothing opened")?;
        let read = Arc::new(glyphcraft_kit::engine::project::read_font_as_opened(&session, &folder)?);
        std::fs::remove_dir_all(&folder)?;
        let column = |font: Arc<Font>, from: From| data::Column { from, master: master_like(&font, ""), font };
        let made = data::make(vec![column(open, From::Open(1)), column(read, From::File(folder.clone()))])?;
        let listed: Vec<&str> = made.glyphs.iter().filter(|glyph| glyph.listed([true; 6])).map(|glyph| glyph.name.as_str()).collect();
        assert!(listed.is_empty(), "{listed:?}");
        Ok(())
    }
}
