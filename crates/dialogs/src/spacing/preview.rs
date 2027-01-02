//! What commands make of the sides and widths of letters, worked out on a copy of the font before they run.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_kit::cx::SlowThen;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Font, Glyph, Layer};
use glyphcraft_kit::{Cx, Label, Slow, Ui, Value, count, own, plain, told};
use glyphcraft_spacing::{Field, glyph_metric};
use glyphcraft_widgets::Beside;
use glyphcraft_widgets::blocks::{MetricRow, Stand};

/// What is to be seen before: commands that are one step of Undo.
#[derive(Clone)]
pub struct Wish {
    pub name: &'static str,
    pub steps: Vec<(&'static str, Value)>,
    pub masters: Vec<String>,
    /// Top, bottom and height are shown, in place of left, right and width.
    pub columns: bool,
}

impl Wish {
    fn about(&self) -> String {
        format!("{:?}", self.steps)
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
    /// In columns `left` is the top, `right` the bottom and `width` the height.
    fn of(font: &Font, glyph: &Glyph, layer: &Layer, columns: bool) -> Metrics {
        let side = |field| glyph_metric(font, glyph, layer, field).ok().flatten();
        if columns {
            let em = font.masters.iter().find(|m| m.id == layer.master).map(|m| font.column_em(m));
            let height = layer.info.vert_width.unwrap_or_else(|| em.map_or(f64::from(font.units_per_em), |(top, bottom)| top - bottom));
            return Metrics { left: side(Field::Top), right: side(Field::Bottom), width: height };
        }
        Metrics { left: side(Field::Left), right: side(Field::Right), width: layer.width }
    }

    /// The largest difference. Tenths, as the list shows: sums of sides are a little off, and letters with the same change stay
    /// in the order of the font.
    fn apart(&self, other: &Metrics) -> f64 {
        let side = |was: Option<f64>, then: Option<f64>| was.zip(then).map_or(0.0, |(was, then)| (then - was).abs());
        let sides = side(self.left, other.left).max(side(self.right, other.right));
        (sides.max((other.width - self.width).abs()) * 10.0).round()
    }
}

/// What the commands changed in a copy of the font.
#[derive(Default)]
pub struct Changes {
    /// The letters that change, the largest change first: left, right and width.
    pub rows: Vec<MetricRow>,
    /// How a letter will stand, by its name and master.
    stands: HashMap<(String, String), Stand>,
    /// How many letters change.
    pub letters: usize,
    /// The letters a command looked at, where it says so.
    pub taken: Vec<String>,
    /// How many letters stay as they are.
    stay: usize,
    /// What is said about them and about whole masters.
    pub said: Vec<Said>,
}

/// A line under the pointer on the yellow sign, as it was found.
#[derive(Clone, Debug)]
pub enum Said {
    /// A message in English.
    Message(String),
    /// What the engine says, in its words.
    Reason(String),
    /// Why so many letters or pairs are left out, in the words of the engine.
    Letters(usize, String),
    Pairs(usize, String),
}

impl Said {
    fn shown(&self) -> String {
        match self {
            Said::Message(words) => told(words),
            Said::Reason(why) => reason(why),
            Said::Letters(count, why) => count!(*count, "{n} letter: {why}", "{n} letters: {why}", why = told(why)).shown().to_owned(),
            Said::Pairs(count, why) => count!(*count, "{n} pair: {why}", "{n} pairs: {why}", why = reason(why)).shown().to_owned(),
        }
    }
}

/// All of it for the yellow sign, each a line of its own; `None` when there is nothing to say.
pub fn on_sign(said: &[Said]) -> Option<Label<'static>> {
    (!said.is_empty()).then(|| own(said.iter().map(Said::shown).collect::<Vec<_>>().join("\n")))
}

impl Changes {
    /// How a letter will stand in a master; `None` when it stays as it is.
    pub fn stand(&self, letter: &str, master: &str) -> Option<Stand> {
        self.stands.get(&(letter.to_owned(), master.to_owned())).copied()
    }
}

/// A letter that is built from others follows them, which needs no word.
const BUILT: [&str; 2] = ["it is built from components", "automatic alignment sets its metrics"];

fn changes(session: &mut Session, wish: &Wish) -> Result<Changes, String> {
    let before = session.font().map_err(|e| plain(&e))?.clone();
    let mut reasons: HashMap<String, String> = HashMap::new();
    let mut made = Changes::default();
    for (command, params) in &wish.steps {
        let answer = session.execute(command, params).map_err(|e| plain(&e))?;
        let taken = answer.get("taken").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        made.taken.extend(taken.map(str::to_owned));
        for skipped in answer.get("skipped").and_then(Value::as_array).into_iter().flatten() {
            let word = |key: &str| skipped.get(key).and_then(Value::as_str);
            match (word("glyph"), word("reason")) {
                (Some(glyph), Some(reason)) => {
                    reasons.insert(glyph.to_owned(), reason.to_owned());
                }
                (None, Some(reason)) => made.said.push(Said::Reason(reason.to_owned())),
                _ => {}
            }
        }
    }
    let after = session.font().map_err(|e| plain(&e))?;
    let mut rows: Vec<(f64, MetricRow)> = Vec::new();
    for (was, then) in before.glyphs.iter().zip(after.glyphs.iter()) {
        if was.name != then.name || Arc::ptr_eq(was, then) {
            continue;
        }
        for master in before.masters.iter() {
            let Some((old, new)) = was.layer(&master.id).zip(then.layer(&master.id)) else { continue };
            let (old, new) = (Metrics::of(&before, was, old, wish.columns), Metrics::of(after, then, new, wish.columns));
            if old == new {
                continue;
            }
            let moved = new.left.zip(old.left).map_or(0.0, |(new, old)| new - old);
            made.stands.insert((was.name.to_string(), master.id.clone()), Stand { moved, width: new.width });
            let row = MetricRow {
                name: was.name.to_string(),
                character: was.unicodes.first().copied().and_then(char::from_u32),
                master: master.id.clone(),
                note: if wish.masters.len() > 1 { master.name.clone() } else { String::new() },
                numbers: vec![old.left.zip(new.left), old.right.zip(new.right), Some((old.width, new.width))],
            };
            rows.push((old.apart(&new), row));
        }
    }
    rows.sort_by(|(one, _), (other, _)| other.total_cmp(one));
    made.rows = rows.into_iter().map(|(_, row)| row).collect();
    let changed: HashSet<&str> = made.rows.iter().map(|row| row.name.as_str()).collect();
    made.letters = changed.len();
    // A letter built from components that follows its base changes all the same.
    let mut kept: HashMap<&str, usize> = HashMap::new();
    for (_, reason) in reasons.iter().filter(|(glyph, _)| !changed.contains(glyph.as_str())) {
        made.stay += 1;
        if !BUILT.contains(&reason.as_str()) {
            *kept.entry(reason).or_default() += 1;
        }
    }
    let mut kept: Vec<(&str, usize)> = kept.into_iter().collect();
    kept.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| one.0.cmp(other.0)));
    made.said.extend(kept.into_iter().map(|(reason, count)| Said::Letters(count, reason.to_owned())));
    Ok(made)
}

/// A reason of the engine as a sentence of its own.
pub fn sentence(reason: &str) -> String {
    let words = reason.replace('`', "");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// The same in the language of the window. The catalogs know a reason by the backticks around its names.
pub fn reason(reason: &str) -> String {
    let shown = told(reason);
    if shown == reason { sentence(reason) } else { shown }
}

type Seen = (u64, u64, String, Rc<Result<Changes, String>>);

#[derive(Default)]
pub struct Preview {
    worked: Beside<Changes>,
    /// What is seen, and the font, the state of it and the wish it was worked out for.
    seen: Option<Seen>,
}

impl Preview {
    /// What the commands will change, when that is worked out for the font as it is.
    pub fn now(&self, cx: &Cx<'_>, wish: &Wish) -> Option<&Changes> {
        let doc = cx.doc()?;
        let (font, revision, about, worked) = self.seen.as_ref()?;
        let current = (*font, *revision) == (doc.id, doc.revision) && *about == wish.about();
        worked.as_ref().as_ref().ok().filter(|_| current)
    }

    /// Whether the commands change anything.
    pub fn ready(&self, cx: &Cx<'_>, wish: &Wish) -> bool {
        self.now(cx, wish).is_some_and(|changes| changes.letters > 0)
    }

    /// Runs the commands and says how many letters stay as they are. `false` while there is nothing to change.
    pub fn make(&self, cx: &Cx<'_>, wish: Wish) -> bool {
        let Some(changes) = self.now(cx, &wish).filter(|changes| changes.letters > 0) else { return false };
        let words = match changes.stay {
            0 => None,
            1 => Some("1 letter was left out".to_owned()),
            many => Some(format!("{many} letters were left out")),
        };
        let Some((command, _)) = wish.steps.first() else { return false };
        let Wish { name, steps, .. } = wish.clone();
        cx.slow(Slow {
            name: name.to_owned(),
            command: *command,
            several: true,
            counted: 1.0,
            run: Box::new(move |session| {
                for (command, params) in &steps {
                    session.execute(command, params)?;
                }
                Ok(Value::Null)
            }),
            then: SlowThen::Say(Box::new(move |done, _, _| done.err().map(|e| plain(&e)).or(words))),
        });
        true
    }

    /// Works out what `wish` changes. What was found before stays until then; `None` while nothing was.
    pub fn work(&mut self, ui: &Ui, cx: &Cx<'_>, wish: &Wish) -> Option<Rc<Result<Changes, String>>> {
        let doc = cx.doc()?;
        let asked = wish.clone();
        if let Some(worked) = self.worked.get(ui, cx, &wish.about(), move |session| changes(session, &asked)) {
            let (font, revision, about) = (doc.id, doc.revision, wish.about());
            if self.seen.as_ref().is_none_or(|(one, other, seen, _)| (*one, *other, seen) != (font, revision, &about)) {
                // The buttons were drawn for the changes before.
                ui.ctx().request_repaint();
            }
            self.seen = Some((font, revision, about, worked));
        }
        self.seen.as_ref().filter(|(font, ..)| *font == doc.id).map(|(.., worked)| Rc::clone(worked))
    }
}
