//! The section Spacing: the sides and the width of one glyph or of several, each a number one drags or types, or a formula
//! such as `= n + 10`; under a side what it follows. Under them the [`tall`] row.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui};
use glyphcraft_model::Font;
use glyphcraft_spacing::Field;

use super::GlyphFormWords;
use super::tall::{self, Tall};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::space::links::{self, Links};
use crate::places::glyphs::GlyphsWords;
use crate::places::glyphs::fields::{self, Start, same};
use crate::places::kit::Icon;
use crate::places::kit::panel::{Number, Section, Turn, follow, linked, three};
use crate::places::kit::way::as_it_is;
use crate::places::shared::line::Side;
use crate::places::shared::store::WeightKey;
use crate::places::shared::weights::Weight;

/// What the fields show for `names`.
struct Shown {
    font: Arc<Font>,
    names: Vec<Arc<str>>,
    weight: WeightKey,
    /// The language of the notes, as [`Tongue::generation`] has it.
    language: Option<u64>,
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
    links: Option<(Arc<Font>, Option<String>, Rc<Links>)>,
    /// What a drag began from, and the glyphs it is for.
    drag: Option<(Start, Vec<Arc<str>>)>,
    tall: Tall,
}

/// The glyphs that the left and the right side of `name` come from: it is made of parts that are aligned by themselves,
/// at the held weight.
fn bases_of(cx: &PlaceCx<'_>, name: &str) -> Option<[Arc<str>; 2]> {
    links::bases(&cx.view.doc.font, cx.view.doc.data.as_deref(), cx.view.weight()?, name).map(|bases| bases.map(Arc::from))
}

impl Spacing {
    /// What every side follows. While a change is under way it stays as it was.
    fn links(&mut self, cx: &PlaceCx<'_>) -> Rc<Links> {
        let font = &cx.view.doc.font;
        let master = cx.view.weight().and_then(Weight::nearest);
        if let Some((of, at, links)) = &self.links
            && ((Arc::ptr_eq(of, font) && at.as_deref() == master) || cx.changing())
        {
            return Rc::clone(links);
        }
        let links = Rc::new(Links::read_at(font, cx.view.doc.data.as_deref(), master));
        self.links = Some((Arc::clone(font), master.map(str::to_string), Rc::clone(&links)));
        links
    }

    /// What `side` of `names` follows, as its key says; empty where it follows nothing or they differ.
    fn follows(&mut self, cx: &PlaceCx<'_>, names: &[Arc<str>], bases: &[Option<[Arc<str>; 2]>], side: Side) -> String {
        let links = self.links(cx);
        let one = |(name, base): (&Arc<str>, &Option<[Arc<str>; 2]>)| match base {
            Some([left, right]) => cx.view.doc.show(if side == Side::Left { left } else { right }),
            None => links.of(name, side).map(|link| link.key.trim_start_matches('=').trim().to_string()).unwrap_or_default(),
        };
        same(names.iter().zip(bases).map(one)).unwrap_or_default()
    }

    /// What the fields show for `names`, worked out when they, the font, the weight or the language
    /// change: there may be thousands.
    fn shown(&mut self, cx: &PlaceCx<'_>, names: &[Arc<str>], (words, language): (&GlyphsWords, Option<u64>)) -> Rc<Shown> {
        let (font, weight) = (&cx.view.doc.font, cx.view.key());
        if let Some(shown) = &self.shown
            && Arc::ptr_eq(&shown.font, font)
            && shown.weight == weight
            && shown.language == language
            && shown.names == names
        {
            return Rc::clone(shown);
        }
        let bases: Vec<Option<[Arc<str>; 2]>> = names.iter().map(|name| bases_of(cx, name)).collect();
        let shown = Rc::new(Shown {
            font: Arc::clone(font),
            names: names.to_vec(),
            weight,
            language,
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
        let form = Env::of(ui).words::<GlyphFormWords>();
        Section::new("glyph.spacing", form.spacing.as_str()).show(ui, cx, |ui, cx| {
            let shown = self.shown(cx, names, (&Env::of(ui).words::<GlyphsWords>(), Tongue::of(ui).generation()));
            let ([left, width, right], fixed) = (shown.room, shown.fixed);
            // A drawing with nothing in it has no sides.
            let no_sides = fixed || shown.empty;
            // The left side stays at the left in every language: it is that of the glyph.
            let [at_left, at_width, at_right] = as_it_is(|| three(ui));
            // The field, its name and icon, the value, the room, whether it is off and what to know of it.
            let [left_note, width_note, right_note] = &shown.notes;
            type SideRow<'a> = (Field, &'a str, Icon, Option<f64>, Rect, bool, &'a str);
            let rows: [SideRow<'_>; 3] = [
                (Field::Left, form.left.as_str(), Icon::SideLeft, left, at_left, no_sides, left_note),
                (Field::Width, form.width.as_str(), Icon::Advance, width, at_width, fixed, width_note),
                (Field::Right, form.right.as_str(), Icon::SideRight, right, at_right, no_sides, right_note),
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
                    self.turned(cx, field, turn, (names, to));
                }
            }
            let [left, right] = &shown.follows;
            let said: Vec<(Rect, &str)> =
                [(at_left, left.as_str()), (at_right, right.as_str())].into_iter().filter(|(_, from)| !from.is_empty()).collect();
            if !said.is_empty() {
                linked(ui, &said);
            }
            if let Some((field, text)) = self.tall.row(ui, cx, names, to) {
                let all = self.links(cx);
                tall::typed(cx, to, field, &text, &all, &Env::of(ui).words::<GlyphsWords>());
            }
        });
    }

    fn turned(&mut self, cx: &mut PlaceCx<'_>, field: Field, turn: Turn<f64>, (names, to): (&[Arc<str>], &[Arc<str>])) {
        let (from, on) = match (turn, self.drag.take()) {
            (Turn::Begin, _) => (Start::of(names, cx), names.to_vec()),
            // Enter, a press elsewhere, or an arrow.
            (Turn::Put(_), _) => (Start::of(to, cx), to.to_vec()),
            (_, Some(drag)) => drag,
            (_, None) => return,
        };
        let label = fields::label_of(&on, &cx.view.doc, &GlyphsWords::english());
        follow(cx, &label, turn, |value| from.put(&on, field, value, &label));
        if matches!(turn, Turn::Begin | Turn::To(_)) {
            self.drag = Some((from, on));
        }
    }
}
