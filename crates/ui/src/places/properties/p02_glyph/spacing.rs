//! The section Spacing: the sides and the width of one glyph or of several, each a number one drags or types, or a formula
//! such as `= n + 10`; under a side what it follows.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Rect, Ui};
use glyphcraft_model::{Font, Shape};
use glyphcraft_spacing::{Field, derives_metrics};

use crate::places::PlaceCx;
use crate::places::edit::space::links::Links;
use crate::places::glyphs::GlyphsWords;
use crate::places::glyphs::fields::{self, Start, same};
use crate::places::kit::Icon;
use crate::places::kit::panel::{Number, Section, Turn, follow, linked, three};
use crate::places::shared::line::Side;

/// What the fields show for `names`.
struct Shown {
    font: Arc<Font>,
    names: Vec<Arc<str>>,
    /// The place of the weight.
    weight: usize,
    /// The left side, the width and the right side.
    room: [Option<f64>; 3],
    /// What to know of each of them.
    notes: [String; 3],
    /// The parts give the room of every one of them.
    fixed: bool,
    /// Nothing is drawn in any of them.
    empty: bool,
    /// What the left and the right side follow.
    follows: [String; 2],
}

/// What the section keeps from pass to pass.
#[derive(Default)]
pub(crate) struct Spacing {
    shown: Option<Rc<Shown>>,
    links: Option<(Arc<Font>, Rc<Links>)>,
    /// What a drag began from, and the glyphs it is for.
    drag: Option<(Start, Vec<Arc<str>>)>,
}

/// The glyph that the sides of `name` come from: it is made of parts that are aligned by themselves, at the held weight.
fn base_of(cx: &PlaceCx<'_>, name: &str) -> Option<Arc<str>> {
    let font = &cx.view.doc.font;
    let glyph = font.glyph(name)?;
    let layer = cx.view.weight()?.sources().find_map(|master| glyph.layer(master))?;
    let first = layer.shapes.iter().find_map(|shape| match shape {
        Shape::Component(part) => Some(Arc::from(part.glyph.as_str())),
        _ => None,
    });
    first.filter(|_| derives_metrics(font, layer))
}

impl Spacing {
    /// What every side follows. While a change is under way it stays as it was.
    fn links(&mut self, cx: &PlaceCx<'_>) -> Rc<Links> {
        let font = &cx.view.doc.font;
        if let Some((of, links)) = &self.links
            && (Arc::ptr_eq(of, font) || cx.changing())
        {
            return Rc::clone(links);
        }
        let links = Rc::new(Links::read(font));
        self.links = Some((Arc::clone(font), Rc::clone(&links)));
        links
    }

    /// What `side` of `names` follows, as its key says; empty where it follows nothing or they differ.
    fn follows(&mut self, cx: &PlaceCx<'_>, names: &[Arc<str>], bases: &[Option<Arc<str>>], side: Side) -> String {
        let links = self.links(cx);
        let one = |(name, base): (&Arc<str>, &Option<Arc<str>>)| match base {
            Some(base) => cx.view.doc.show(base),
            None => links.of(name, side).map(|link| link.key.trim_start_matches('=').trim().to_string()).unwrap_or_default(),
        };
        same(names.iter().zip(bases).map(one)).unwrap_or_default()
    }

    /// What the fields show for `names`, worked out when they, the font or the weight change: there may be thousands.
    fn shown(&mut self, cx: &PlaceCx<'_>, names: &[Arc<str>], words: &GlyphsWords) -> Rc<Shown> {
        let (font, weight) = (&cx.view.doc.font, cx.view.weight);
        if let Some(shown) = &self.shown
            && Arc::ptr_eq(&shown.font, font)
            && shown.weight == weight
            && shown.names == names
        {
            return Rc::clone(shown);
        }
        let bases: Vec<Option<Arc<str>>> = names.iter().map(|name| base_of(cx, name)).collect();
        let shown = Rc::new(Shown {
            font: Arc::clone(font),
            names: names.to_vec(),
            weight,
            room: fields::room_of(names, cx),
            notes: fields::notes_of(names, &cx.view, words),
            fixed: bases.iter().all(Option::is_some),
            empty: names.iter().all(|name| cx.view.get(name).bounds.is_none()),
            follows: [Side::Left, Side::Right].map(|side| self.follows(cx, names, &bases, side)),
        });
        // Between two drawings, and for another form at a drawing, the outlines come a pass later.
        let drawn = cx.view.weight().is_some_and(|weight| weight.drawn.is_some());
        let stays = !cx.changing() && drawn && names.iter().all(|name| cx.view.ready(name));
        self.shown = stays.then(|| Rc::clone(&shown));
        shown
    }

    /// The section for `names`. What is typed goes to `to`.
    pub fn section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Arc<str>], to: &[Arc<str>]) {
        Section::new("glyph.spacing", "Spacing").show(ui, cx, |ui, cx| {
            let shown = self.shown(cx, names, &Env::of(ui).words::<GlyphsWords>());
            let ([left, width, right], fixed) = (shown.room, shown.fixed);
            // A drawing with nothing in it has no sides.
            let no_sides = fixed || shown.empty;
            let [at_left, at_width, at_right] = three(ui);
            // The field, its name and icon, the value, the room, whether it is off and what to know of it.
            let [left_note, width_note, right_note] = &shown.notes;
            type SideRow<'a> = (Field, &'a str, Icon, Option<f64>, Rect, bool, &'a str);
            let rows: [SideRow<'_>; 3] = [
                (Field::Left, "Left sidebearing", Icon::SideLeft, left, at_left, no_sides, left_note),
                (Field::Width, "Advance width", Icon::Advance, width, at_width, fixed, width_note),
                (Field::Right, "Right sidebearing", Icon::SideRight, right, at_right, no_sides, right_note),
            ];
            for (field, name, icon, value, rect, off, note) in rows {
                let number = Number::new(name, value).icon(icon).off(off).note(note);
                let number = if field == Field::Width { number.range(0.0..=f64::INFINITY) } else { number };
                let (turn, text) = number.show_text(ui, rect);
                if let Some(text) = text {
                    let words = Env::of(ui).words::<GlyphsWords>();
                    fields::set_room(to, field, &text, cx, &words);
                }
                if let Some(turn) = turn {
                    self.turned(ui, cx, field, turn, (names, to));
                }
            }
            let [left, right] = &shown.follows;
            let said: Vec<(Rect, &str)> =
                [(at_left, left.as_str()), (at_right, right.as_str())].into_iter().filter(|(_, from)| !from.is_empty()).collect();
            if !said.is_empty() {
                linked(ui, &said);
            }
        });
    }

    fn turned(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, field: Field, turn: Turn<f64>, (names, to): (&[Arc<str>], &[Arc<str>])) {
        let (from, on) = match (turn, self.drag.take()) {
            (Turn::Begin, _) => (Start::of(names, cx), names.to_vec()),
            // Enter, a press elsewhere, or an arrow.
            (Turn::Put(_), _) => (Start::of(to, cx), to.to_vec()),
            (_, Some(drag)) => drag,
            (_, None) => return,
        };
        let label = fields::label_of(&on, &cx.view.doc, &Env::of(ui).words::<GlyphsWords>());
        follow(cx, &label, turn, |value| from.put(&on, field, value, &label));
        if matches!(turn, Turn::Begin | Turn::To(_)) {
            self.drag = Some((from, on));
        }
    }
}
