//! What a command makes of the sides and widths of letters, before it runs: a line of letters as it is and as it will be,
//! and every change, the largest first.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, Color32, FontId, Rect, Sense, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::model::{Font, Glyph, Layer};
use glyphcraft_kit::engine::{DocState, Session};
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Cx, Look, Ui, Value, gap, plain, size};
use glyphcraft_spacing::{Field, glyph_metric};
use glyphcraft_widgets::fields::trimmed;
use glyphcraft_widgets::{Beside, form};

use crate::glyphs::{character, picture};

/// The height of a row of the list, and the width of a column with numbers.
const ROW: f32 = 30.0;
const COLUMN: f32 = 92.0;
/// The room of the name of a master, and of the word before a line of letters.
const MASTER: f32 = 136.0;
const WORD: f32 = 48.0;
/// The height of a line of letters, the part of it the em takes, and where the letters stand in it.
const LINE: f32 = 60.0;
const EM: f32 = 0.66;
const FOOT: f32 = 0.72;
/// The most letters a line has room for.
const MOST: usize = 120;

/// What is to be seen before.
#[derive(Clone)]
pub struct Wish {
    pub command: &'static str,
    pub params: Value,
    /// Letters that stand in the list even when they stay as they are, in these masters.
    pub listed: Vec<String>,
    pub masters: Vec<String>,
}

impl Wish {
    fn about(&self) -> String {
        format!("{} {}", self.command, self.params)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Metrics {
    /// None for a letter without a drawing.
    left: Option<f64>,
    right: Option<f64>,
    width: f64,
}

impl Metrics {
    fn of(font: &Font, glyph: &Glyph, layer: &Layer) -> Metrics {
        let side = |field| glyph_metric(font, glyph, layer, field).ok().flatten();
        Metrics { left: side(Field::Left), right: side(Field::Right), width: layer.width }
    }
}

/// One letter in one master.
struct Row {
    name: String,
    character: Option<char>,
    /// The place of the master.
    master: usize,
    was: Metrics,
    then: Metrics,
    /// Why it stays as it is.
    why: Option<String>,
}

impl Row {
    fn changes(&self) -> bool {
        self.was != self.then
    }

    /// The largest of its changes. Tenths, as the list shows: sums of sides are a little off, and letters with the same change
    /// stay in the order of the font.
    fn size(&self) -> f64 {
        let side = |was: Option<f64>, then: Option<f64>| was.zip(then).map_or(0.0, |(was, then)| (then - was).abs());
        let sides = side(self.was.left, self.then.left).max(side(self.was.right, self.then.right));
        (sides.max((self.then.width - self.was.width).abs()) * 10.0).round()
    }
}

/// What the command changed in a copy of the font.
#[derive(Default)]
pub struct Changes {
    /// The largest change first; those that stay as they are at the end.
    rows: Vec<Row>,
    /// The place of a row by letter and master.
    places: HashMap<(String, usize), usize>,
    /// How many letters change, and in how many masters.
    letters: usize,
    masters: usize,
    /// Why letters stay as they are, and how many.
    kept: Vec<(String, usize)>,
    stay: usize,
    /// What is said about a whole master.
    notes: Vec<String>,
}

impl Changes {
    fn row(&self, letter: &str, master: usize) -> Option<&Row> {
        self.rows.get(*self.places.get(&(letter.to_owned(), master))?)
    }

    /// The letters that change in this master, in the order of the font.
    pub fn letters_in<'a>(&'a self, font: &'a Font, master: usize) -> impl Iterator<Item = &'a str> {
        let names = font.glyphs.iter().map(|glyph| glyph.name.as_str());
        names.filter(move |name| self.row(name, master).is_some_and(Row::changes))
    }
}

fn changes(session: &mut Session, wish: &Wish) -> Result<Changes, String> {
    let before = session.font().map_err(|e| plain(&e))?.clone();
    let answer = session.execute(wish.command, &wish.params).map_err(|e| plain(&e))?;
    let after = session.font().map_err(|e| plain(&e))?;
    let mut reasons: HashMap<(&str, &str), &str> = HashMap::new();
    let mut made = Changes::default();
    for skipped in answer.get("skipped").and_then(Value::as_array).into_iter().flatten() {
        let word = |key: &str| skipped.get(key).and_then(Value::as_str);
        match (word("glyph"), word("reason")) {
            (Some(glyph), Some(reason)) => {
                reasons.insert((glyph, word("layer").unwrap_or("")), short(reason));
            }
            (None, Some(reason)) => made.notes.push(sentence(reason)),
            _ => {}
        }
    }
    let listed: HashSet<&str> = wish.listed.iter().map(String::as_str).collect();
    for (was, then) in before.glyphs.iter().zip(after.glyphs.iter()) {
        let shown = listed.contains(was.name.as_str());
        if was.name != then.name || (!shown && Arc::ptr_eq(was, then)) {
            continue;
        }
        for (at, master) in before.masters.iter().enumerate() {
            let Some((old, new)) = was.layer(&master.id).zip(then.layer(&master.id)) else { continue };
            let why = [&*master.id, ""].iter().find_map(|layer| reasons.get(&(was.name.as_str(), *layer)));
            let row = Row {
                name: was.name.to_string(),
                character: was.unicodes.first().copied().and_then(char::from_u32),
                master: at,
                was: Metrics::of(&before, was, old),
                then: Metrics::of(after, then, new),
                why: why.map(|why| (*why).to_owned()),
            };
            if row.changes() || (shown && wish.masters.contains(&master.id)) {
                made.rows.push(row);
            }
        }
    }
    made.rows.sort_by(|one, other| other.size().total_cmp(&one.size()));
    made.places = made.rows.iter().enumerate().map(|(at, row)| ((row.name.clone(), row.master), at)).collect();
    let changed: HashSet<&str> = made.rows.iter().filter(|row| row.changes()).map(|row| row.name.as_str()).collect();
    made.letters = changed.len();
    made.masters = made.rows.iter().filter(|row| row.changes()).map(|row| row.master).collect::<HashSet<_>>().len();
    // A letter built from components that follows its base changes all the same.
    let mut kept: HashMap<&str, HashSet<&str>> = HashMap::new();
    for ((glyph, _), reason) in reasons.iter().filter(|((glyph, _), _)| !changed.contains(glyph)) {
        kept.entry(reason).or_default().insert(glyph);
    }
    made.stay = kept.values().flatten().collect::<HashSet<_>>().len();
    made.kept = kept.into_iter().map(|(reason, glyphs)| ((*reason).to_owned(), glyphs.len())).collect();
    made.kept.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| one.0.cmp(&other.0)));
    Ok(made)
}

/// The usual reasons of the engine in a word or two, as they stand in the list.
fn short(reason: &str) -> &str {
    match reason {
        "it is built from components" | "automatic alignment sets its metrics" => "built from components",
        "its width has a metrics key" | "a sidebearing has a metrics key" | "both sidebearings have metrics keys" => "linked",
        "the glyph is locked" => "locked",
        other => other,
    }
}

/// A reason of the engine as a sentence of its own.
pub fn sentence(reason: &str) -> String {
    let words = reason.replace('`', "");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

pub fn counted(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

/// Letters in the line of the tab when one of them is in `about`: one looks at the change where one works.
pub fn line_with(cx: &Cx<'_>, about: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let tab = cx.tab()?;
    let letters = &tab.lines().get(tab.line_now())?.letters;
    letters.iter().any(|letter| about(letter)).then(|| letters.iter().take(MOST).cloned().collect())
}

type Seen = (u64, u64, String, Rc<Result<Changes, String>>);

#[derive(Default)]
pub struct Preview {
    worked: Beside<Changes>,
    /// What is seen, and the font, the state of it and the wish it was worked out for.
    seen: Option<Seen>,
}

impl Preview {
    /// What the command will change, when that is worked out for the font as it is.
    fn now(&self, cx: &Cx<'_>, wish: &Wish) -> Option<&Changes> {
        let doc = cx.doc()?;
        let (font, revision, about, worked) = self.seen.as_ref()?;
        let current = (*font, *revision) == (doc.id, doc.revision) && *about == wish.about();
        worked.as_ref().as_ref().ok().filter(|_| current)
    }

    /// Whether the command changes anything.
    pub fn ready(&self, cx: &Cx<'_>, wish: &Wish) -> bool {
        self.now(cx, wish).is_some_and(|changes| changes.letters > 0)
    }

    /// Runs the command and says how many letters stay as they are. `false` while there is nothing to change.
    pub fn make(&self, cx: &Cx<'_>, wish: Wish) -> bool {
        let Some(changes) = self.now(cx, &wish).filter(|changes| changes.letters > 0) else { return false };
        let words = match changes.stay {
            0 => None,
            1 => Some("1 letter was left out".to_owned()),
            many => Some(format!("{many} letters were left out")),
        };
        cx.work_then(
            move |session, _, _| session.execute(wish.command, &wish.params).err().map(|e| plain(&e)),
            move |cx, problem| {
                if let Some(words) = problem.or(words) {
                    cx.say(words);
                }
            },
        );
        true
    }

    /// `sample` gives the letters of the line, for the master in view.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, wish: &Wish, sample: impl Fn(&Changes, usize) -> Vec<String>) {
        let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
        let asked = wish.clone();
        if let Some(worked) = self.worked.get(ui, cx, &wish.about(), move |session| changes(session, &asked)) {
            if self.now(cx, wish).is_none() {
                // The buttons were drawn for the changes before.
                ui.ctx().request_repaint();
            }
            self.seen = Some((doc.id, doc.revision, wish.about(), worked));
        }
        let Some((.., worked)) = self.seen.as_ref().filter(|(font, ..)| *font == doc.id) else { return };
        let worked = Rc::clone(worked);
        let changes = match worked.as_ref() {
            Ok(changes) => changes,
            Err(problem) => {
                form::warn(ui, &sentence(problem));
                return;
            }
        };
        for note in &changes.notes {
            form::warn(ui, note);
        }
        let at = doc.font.masters.iter().position(|one| one.id == master).unwrap_or(0);
        let letters = sample(changes, at);
        if !letters.is_empty() {
            ui.add_space(gap::S);
            let look = Look::of(ui);
            let spacing = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
            line(ui, cx, doc, (at, master), &letters, None, ("Before", look.quiet));
            line(ui, cx, doc, (at, master), &letters, Some(changes), ("After", look.ink));
            ui.spacing_mut().item_spacing.y = spacing;
        }
        ui.add_space(gap::S);
        head(ui, changes);
        list(ui, cx, doc, changes, wish.masters.len() > 1);
    }
}

/// A line of letters, `with` the changes or as it is now.
fn line(
    ui: &mut Ui,
    cx: &Cx<'_>,
    doc: &DocState,
    (at, master): (usize, &str),
    letters: &[String],
    with: Option<&Changes>,
    (word, ink): (&str, Color32),
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::hover());
    let (name, page) = rect.split_left_right_at_x(rect.left() + WORD);
    words_in(ui, name, word, FontId::proportional(size::SMALL), Look::of(ui).quiet, Align2::LEFT_CENTER);
    let painter = ui.painter().with_clip_rect(page.intersect(ui.clip_rect()));
    let scale = LINE * EM / f32::from(doc.font.units_per_em.max(1));
    let foot = page.top() + LINE * FOOT;
    let mut x = page.left() + gap::XS;
    for letter in letters {
        if x > page.right() {
            break;
        }
        let Some(layer) = doc.font.glyph(letter).and_then(|glyph| glyph.layer(master)) else { continue };
        let row = with.and_then(|changes| changes.row(letter, at));
        let moved = row.and_then(|row| Some(row.then.left? - row.was.left?)).unwrap_or(0.0);
        let width = row.map_or(layer.width, |row| row.then.width);
        // `Letters::paint` puts a letter on whole pixels, which is as much as some of the changes.
        if let Some(path) = cx.letters.outline(doc, letter, master) {
            fill(&painter, &path, pos2(x + moved as f32 * scale, foot), scale, ink);
        }
        x += width as f32 * scale;
    }
}

/// How many letters change and how many don't, over the columns.
fn head(ui: &mut Ui, changes: &Changes) {
    let look = Look::of(ui);
    let small = FontId::proportional(size::SMALL);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
    let (words, columns) = rect.split_left_right_at_x(rect.right() - COLUMN * 3.0);
    let mut count = match changes.letters {
        0 => "Nothing changes".to_owned(),
        letters if changes.masters > 1 => format!("{} in {}", counted(letters, "letter"), counted(changes.masters, "master")),
        letters => counted(letters, "letter"),
    };
    if changes.stay > 0 {
        count.push_str(&format!(", {} left out", changes.stay));
    }
    words_in(ui, words, &count, small.clone(), look.text, Align2::LEFT_CENTER);
    for (at, name) in ["Left", "Right", "Width"].into_iter().enumerate() {
        words_in(ui, column(columns, at), name, small.clone(), look.quiet, Align2::RIGHT_CENTER);
    }
    if changes.stay > 0 {
        response.on_hover_ui(|ui| {
            for (why, count) in &changes.kept {
                ui.label(format!("{count}: {why}"));
            }
        });
    }
}

fn column(columns: Rect, at: usize) -> Rect {
    Rect::from_min_size(pos2(columns.left() + at as f32 * COLUMN, columns.top()), vec2(COLUMN, columns.height()))
}

fn list(ui: &mut Ui, cx: &Cx<'_>, doc: &DocState, changes: &Changes, masters: bool) {
    let look = Look::of(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    let (words, small) = (FontId::proportional(size::WORDS), FontId::proportional(size::SMALL));
    let (scroll, height) = form::listing(ui, ROW, changes.rows.len());
    scroll.show_rows(ui, height, changes.rows.len(), |ui, shown| {
        for row in changes.rows.get(shown).unwrap_or_default() {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let (rest, columns) = rect.split_left_right_at_x(rect.right() - COLUMN * 3.0);
            let (place, rest) = rest.split_left_right_at_x(rest.left() + ROW);
            let master = doc.font.masters.get(row.master);
            if let Some(master) = master {
                picture(ui, place, cx.letters, doc, &row.name, &master.id, row.character);
            }
            let mut name = rest.with_min_x(rest.left() + gap::S);
            // What stands behind the name: the master, or why the letter stays as it is.
            let why = row.why.as_deref().filter(|_| !row.changes());
            let behind = why.or_else(|| master.map(|master| master.name.as_str()).filter(|_| masters));
            if let Some(behind) = behind {
                let (left, right) = name.split_left_right_at_x((name.right() - MASTER).max(name.left()));
                words_in(ui, right, behind, small.clone(), look.quiet, Align2::LEFT_CENTER);
                name = left.with_max_x(left.right() - gap::S);
            }
            words_in(ui, name, &row.name, words.clone(), look.text, Align2::LEFT_CENTER);
            let (was, then) = (row.was, row.then);
            let numbers = [(was.left, then.left), (was.right, then.right), (Some(was.width), Some(then.width))];
            for (at, (was, then)) in numbers.into_iter().enumerate() {
                let Some((was, then)) = was.zip(then) else { continue };
                let (now, new) = (trimmed(was, 1), trimmed(then, 1));
                let (text, color) = if now == new { (now, look.quiet) } else { (format!("{now} → {new}"), look.text) };
                words_in(ui, column(columns, at), &text, words.clone(), color, Align2::RIGHT_CENTER);
            }
            if let Some(why) = why {
                response.on_hover_text(sentence(why));
            }
        }
    });
}

/// Whether a letter is a capital or a figure, which follow H and not n.
fn is_tall(font: &Font, letter: &str) -> bool {
    character(font, letter).is_some_and(|character| character.is_uppercase() || character.is_numeric())
}

/// The letters with one that is spaced already between each two, so that every side is seen beside a known one.
pub fn between(font: &Font, letters: impl Iterator<Item = impl AsRef<str>>) -> Vec<String> {
    let mut line: Vec<String> = Vec::new();
    for letter in letters.take(MOST / 2) {
        let known = if is_tall(font, letter.as_ref()) { "H" } else { "n" };
        if line.last().is_none_or(|last| last != known) {
            line.push(known.to_owned());
        }
        line.extend([letter.as_ref().to_owned(), known.to_owned()]);
    }
    line
}
