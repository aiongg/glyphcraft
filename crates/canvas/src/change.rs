//! What a drag of a number under a gap writes: the sides of letters or the kerning of a pair, as one step of Undo that is
//! named by them.

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::beside::About;
use glyphcraft_kit::{Value, json, plain};
use glyphcraft_spacing::Field;

/// The letter whose side is held, or typed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OfLetter {
    pub glyph: String,
    pub master: String,
    pub field: Field,
    /// Both sides at the press: left and right, or top and bottom of a letter that stands in a column. `None` for one that
    /// a link sets.
    pub sides: [Option<f64>; 2],
}

/// The sides of several letters, each of which changes by the same amount.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OfSeveral {
    /// The glyphs by the master they are shown in.
    pub letters: Vec<(String, Vec<String>)>,
    pub field: Field,
    /// How many letters have a side that is linked. They are not among `letters`.
    pub linked: usize,
    /// Letters that stand in a column: the master, the glyph, and its top and bottom at the press.
    pub stand: Vec<(String, String, [f64; 2])>,
}

/// One way to write the kerning of a pair: a command without its value, and the names of what it is written to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Way {
    pub command: &'static str,
    pub params: Value,
    pub names: [String; 2],
}

/// The kerning of a pair: where the locks say, and for these two letters alone.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OfPair {
    pub locks: Way,
    pub alone: Way,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    Letter(OfLetter),
    Several(OfSeveral),
    Pair(OfPair),
}

/// A command, and the name of the step it makes.
struct Order {
    label: String,
    command: &'static str,
    params: Value,
    /// How many glyphs it is about.
    glyphs: usize,
}

const LEFT: &str = "spacing.setLeftSidebearing";
const RIGHT: &str = "spacing.setRightSidebearing";
const WIDER_LEFT: &str = "spacing.increaseLeftSidebearing";
const WIDER_RIGHT: &str = "spacing.increaseRightSidebearing";
const TOP: &str = "spacing.setTopSidebearing";
const BOTTOM: &str = "spacing.setBottomSidebearing";

/// Whether this is the side at the start of a letter along its line.
fn first(field: Field) -> bool {
    matches!(field, Field::Left | Field::Top)
}

fn side_name(field: Field) -> &'static str {
    match field {
        Field::Left => "Left Side",
        Field::Top => "Top Side",
        Field::Bottom => "Bottom Side",
        _ => "Right Side",
    }
}

fn batch(label: String, mut steps: Vec<(&'static str, Value)>, glyphs: usize) -> Option<Order> {
    if steps.len() == 1 {
        let (command, params) = steps.pop()?;
        return Some(Order { label, command, params, glyphs });
    }
    let steps: Vec<Value> = steps.into_iter().map(|(command, params)| json!({ "command": command, "params": params })).collect();
    (!steps.is_empty()).then(|| Order { params: json!({ "label": label, "steps": steps }), label, command: "command.batch", glyphs })
}

impl Target {
    /// What makes `base` the value `to`. `wide`: with ⌥, so for both sides of a letter, or for the two letters of a pair alone.
    fn order(&self, base: f64, to: f64, wide: bool) -> Option<Order> {
        match self {
            Target::Letter(OfLetter { glyph, master, field, sides: [left, right] }) => {
                let set = |command: &'static str, value: f64| (command, json!({ "glyphs": [glyph], "layer": master, "value": value }));
                let by = to - base;
                let is_first = first(*field);
                let [start, end] = if matches!(field, Field::Top | Field::Bottom) { [TOP, BOTTOM] } else { [LEFT, RIGHT] };
                let mut steps = Vec::new();
                if let Some(value) = left.filter(|_| is_first || wide) {
                    steps.push(set(start, if is_first { to } else { value + by }));
                }
                if let Some(value) = right.filter(|_| !is_first || wide) {
                    steps.push(set(end, if is_first { value + by } else { to }));
                }
                let side = if wide { "Sides" } else { side_name(*field) };
                batch(format!("{side} of {glyph}"), steps, 1)
            }
            Target::Several(OfSeveral { letters, field, stand, .. }) => {
                let is_first = first(*field);
                let mut steps = Vec::new();
                for (master, glyph, [top, bottom]) in stand {
                    for (command, value, on) in [(TOP, top, is_first || wide), (BOTTOM, bottom, !is_first || wide)] {
                        if on {
                            steps.push((command, json!({ "glyphs": [glyph], "layer": master, "value": value + to - base })));
                        }
                    }
                }
                for (master, glyphs) in letters.iter().filter(|_| stand.is_empty()) {
                    for (command, on) in [(WIDER_LEFT, is_first || wide), (WIDER_RIGHT, !is_first || wide)] {
                        if on {
                            steps.push((command, json!({ "glyphs": glyphs, "layer": master, "amount": to - base })));
                        }
                    }
                }
                let count = letters.iter().map(|(_, glyphs)| glyphs.len()).sum();
                let side = if wide { "Sides".to_owned() } else { format!("{}s", side_name(*field)) };
                batch(format!("{side} of {count} Letters"), steps, count)
            }
            Target::Pair(OfPair { locks, alone }) => {
                let way = if wide { alone } else { locks };
                let mut params = way.params.clone();
                params.as_object_mut()?.insert("value".to_owned(), json!(to));
                let [first, second] = &way.names;
                Some(Order { label: format!("Kerning {first} {second}"), command: way.command, params, glyphs: 0 })
            }
        }
    }

    /// What a number for it replaces.
    pub(crate) fn about(&self) -> About {
        match self {
            Target::Letter(of) => About::glyphs([of.glyph.as_str()]),
            Target::Several(of) => {
                let (letters, stand) = (of.letters.iter().flat_map(|(_, glyphs)| glyphs), of.stand.iter().map(|(_, glyph, _)| glyph));
                About::glyphs(letters.chain(stand).map(String::as_str))
            }
            Target::Pair(of) => About::of("", &of.locks.params),
        }
    }

    /// Why nothing changed.
    fn refusal(&self) -> String {
        match self {
            Target::Letter(OfLetter { glyph, .. }) => format!("{glyph} is locked and keeps its sides"),
            Target::Several(_) | Target::Pair(_) => "These letters keep their sides: they are locked, or their components set them".to_owned(),
        }
    }
}

/// The glyphs a reply says were left as they are.
fn skipped(reply: &Value) -> usize {
    let one = |reply: &Value| reply.get("skipped").and_then(Value::as_array).map_or(0, Vec::len);
    match reply.get("results").and_then(Value::as_array) {
        // Left and right of the same glyphs, or the glyphs of several masters: the most of one step says enough.
        Some(results) => results.iter().map(one).max().unwrap_or(0),
        None => one(reply),
    }
}

/// The change that is shown while a number is held.
#[derive(Default)]
pub(crate) struct Live {
    /// The name of the step it will be, while one is shown.
    label: Option<String>,
    skipped: usize,
    /// It can't be done: the rest of the press changes nothing.
    pub refused: bool,
}

impl Live {
    /// Shows the change from `base` to `to`, in place of the one shown before. It returns what the window says, if anything.
    pub fn show(&mut self, session: &mut Session, target: &Target, (base, to): (f64, f64), wide: bool) -> Option<String> {
        if self.refused {
            return None;
        }
        if to == base {
            return self.take_back(session);
        }
        let order = target.order(base, to, wide)?;
        // With ⌥ the step has another name, and a step gets its name when it begins.
        if self.label.as_ref() != Some(&order.label) {
            if let Some(words) = self.take_back(session) {
                return Some(words);
            }
            if let Err(e) = session.begin(&order.label) {
                self.refused = true;
                return Some(plain(&e));
            }
        }
        let first = self.label.replace(order.label).is_none();
        match session.preview(order.command, &order.params) {
            Ok(reply) => {
                self.skipped = skipped(&reply);
                if order.glyphs > 0 && self.skipped >= order.glyphs {
                    self.refused = true;
                    return self.take_back(session).or_else(|| Some(target.refusal()));
                }
                None
            }
            // What was shown before stays, as at the end of what is possible.
            Err(e) => {
                if first {
                    self.refused = true;
                    self.take_back(session);
                }
                Some(plain(&e))
            }
        }
    }

    /// Everything is as it was before the press.
    pub fn take_back(&mut self, session: &mut Session) -> Option<String> {
        self.label.take()?;
        session.cancel().err().map(|e| plain(&e))
    }

    /// What is shown stays, as one step of Undo.
    pub fn keep(&mut self, session: &mut Session, target: &Target) -> Option<String> {
        self.label.take()?;
        if let Err(e) = session.commit() {
            return Some(plain(&e));
        }
        let linked = if let Target::Several(several) = target { several.linked } else { 0 };
        let left = |count: usize, one: &str, many: &str| match count {
            0 => None,
            1 => Some(format!("1 letter was left out: {one}")),
            count => Some(format!("{count} letters were left out: {many}")),
        };
        let said = [
            left(linked, "its spacing is linked to another letter", "their spacing is linked to other letters"),
            left(self.skipped, "it is locked, or its components set its spacing", "they are locked, or their components set their spacing"),
        ];
        let said: Vec<String> = said.into_iter().flatten().collect();
        (!said.is_empty()).then(|| said.join(". "))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_kit::engine::model::{Font, Glyph, GlyphTable, Layer, Path, Shape};
    use glyphcraft_spacing::kerning::{Direction, KernIndex};

    use super::*;
    use crate::gaps::pair_ways;

    fn session() -> (Session, String) {
        let mut font = Font::new("Test");
        font.glyphs = GlyphTable::default();
        let master = font.masters.first().map(|master| master.id.clone()).unwrap();
        for name in ["T", "o", "odieresis"] {
            let mut glyph = Glyph::new(name);
            let mut layer = Layer::new(&master, 600.0);
            layer.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 550.0, 500.0)));
            glyph.layers.push(layer);
            font.glyphs.push(glyph);
        }
        let mut session = Session::new();
        session.add_document(font, None).unwrap();
        session.execute("kerning.setRightGroup", &json!({ "glyphs": ["T"], "group": "T" })).unwrap();
        session.execute("kerning.setLeftGroup", &json!({ "glyphs": ["o", "odieresis"], "group": "o" })).unwrap();
        session.execute("kerning.setPair", &json!({ "left": "@T", "right": "@o", "value": -232, "master": master })).unwrap();
        (session, master)
    }

    fn kerning(session: &Session, master: &str, second: &str) -> f64 {
        let index = KernIndex::new(&session.doc().unwrap().font);
        index.lookup(Direction::Ltr, master, "T", second).unwrap().map_or(0.0, |pair| pair.value)
    }

    /// With the locks closed the value is that of the groups, with ⌥ that of the two letters, and one Undo takes it back.
    #[test]
    fn a_drag_kerns_the_groups_and_with_option_the_two_letters_alone() {
        let (mut session, master) = session();
        let both = |session: &Session| (kerning(session, &master, "odieresis"), kerning(session, &master, "o"));
        let ways = pair_ways(&KernIndex::new(&session.doc().unwrap().font), Direction::Ltr, &master, ("T", "odieresis")).unwrap();
        let target = Target::Pair(ways);

        let mut live = Live::default();
        assert_eq!(live.show(&mut session, &target, (-232.0, -200.0), false), None);
        assert_eq!(live.show(&mut session, &target, (-232.0, -172.0), false), None);
        assert_eq!(live.keep(&mut session, &target), None);
        assert_eq!(both(&session), (-172.0, -172.0));
        session.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(both(&session), (-232.0, -232.0));

        // ⌥ is held in the middle of the drag: the groups get their value back.
        let mut live = Live::default();
        live.show(&mut session, &target, (-232.0, -200.0), false);
        live.show(&mut session, &target, (-232.0, -172.0), true);
        live.keep(&mut session, &target);
        assert_eq!(both(&session), (-172.0, -232.0));
        session.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(both(&session), (-232.0, -232.0));
    }

    /// Esc, a drag back to where it began and a locked letter leave the font untouched and make no step.
    #[test]
    fn a_drag_that_is_given_up_leaves_the_font_as_it_was() {
        let (mut session, master) = session();
        let before = std::sync::Arc::clone(&session.doc().unwrap().font);
        let steps = |session: &Session| session.doc().unwrap().history.undo.len();
        let count = steps(&session);
        let side = Target::Letter(OfLetter { glyph: "o".to_owned(), master: master.clone(), field: Field::Left, sides: [Some(50.0), Some(50.0)] });

        let mut live = Live::default();
        live.show(&mut session, &side, (50.0, 80.0), true);
        assert!(session.doc().unwrap().font != before, "the drag shows");
        live.take_back(&mut session);
        assert!(session.doc().unwrap().font == before);

        let mut live = Live::default();
        live.show(&mut session, &side, (50.0, 80.0), false);
        live.show(&mut session, &side, (50.0, 50.0), false);
        live.keep(&mut session, &side);
        assert!(session.doc().unwrap().font == before);
        assert_eq!(steps(&session), count);

        session.execute("glyph.toggleLocked", &json!({ "glyphs": ["o"], "locked": true })).unwrap();
        let (before, count) = (std::sync::Arc::clone(&session.doc().unwrap().font), steps(&session));
        let mut live = Live::default();
        assert!(live.show(&mut session, &side, (50.0, 80.0), false).is_some_and(|words| words.contains("locked")));
        live.show(&mut session, &side, (50.0, 90.0), false);
        live.keep(&mut session, &side);
        assert!(session.doc().unwrap().font == before);
        assert_eq!(steps(&session), count);
    }
}
