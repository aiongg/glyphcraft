//! Cards of letters laid over each other, each card with a box to tick, a name and its letters. The letters lie in the half
//! of the card where they stand in a pair, and the edge that meets the neighbor is dark. Pointing at a letter shows it in
//! blue; a click leaves it out. With the keys: the arrows take a card, Space ticks it, and typing one of its letters leaves
//! that out.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{Align2, Color32, Event, FontId, Id, Key, Mesh, Rangef, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_geom::{Affine, Shape as _};
use glyphcraft_kit::controls::{fresh, words_in};
use glyphcraft_kit::fill::nonzero;
use glyphcraft_kit::letters::flatten;
use glyphcraft_kit::{Look, gap, size};

use super::pick_list::{BOX, tick};
use super::{Drawn, Paper};
use crate::form::room_for;

/// How high the picture is in ems, where the letters stand in it, the width of a half and the distance from the middle.
const HIGH: f32 = 1.02;
const FOOT: f32 = 0.76 / HIGH;
const HALF: f32 = 0.62;
const APART: f32 = 0.03;
/// Where a letter begins to fade and where it is gone, as parts of a half from the middle.
const FADE: [f32; 2] = [0.25, 0.8];
/// The most letters laid over each other in one card: more add nothing that is seen.
const LAID: usize = 24;
/// The most shapes kept.
const KEPT: usize = 2_000;

pub struct OverlayCard {
    pub name: String,
    pub letters: Vec<String>,
    /// The letters lie in the left half: they are for the left glyph of a pair.
    pub left: bool,
    pub on: bool,
    /// Which of the letters are left out, by their places.
    pub out: Vec<bool>,
}

impl OverlayCard {
    fn is_out(&self, at: usize) -> bool {
        self.out.get(at) == Some(&true)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlaid {
    Card(usize),
    /// A letter of a card, by their places.
    Letter(usize, usize),
}

pub struct LetterOverlay<'a> {
    cards: &'a [OverlayCard],
    empty: &'a str,
}

#[derive(Default)]
struct Shapes {
    /// The font, its state, the master and the density of the screen the shapes are for.
    stamp: (u64, u64, String, u32),
    meshes: HashMap<(String, bool), Option<Arc<Mesh>>>,
}

#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Shapes>>);

/// The rectangles of a fill, cut where the fading begins and ends, each corner as strong as `share` says.
fn faded(mesh: &Mesh, cuts: [f32; 2], share: impl Fn(f32) -> f32) -> Mesh {
    let mut out = Mesh::default();
    for quad in mesh.vertices.chunks_exact(4) {
        let &[from, _, to, _] = quad else { continue };
        let (left, right) = (from.pos.x, to.pos.x.max(from.pos.x));
        let mut at = [left, cuts[0].clamp(left, right), cuts[1].clamp(left, right), right];
        at.sort_by(f32::total_cmp);
        for pair in at.windows(2) {
            let &[one, other] = pair else { continue };
            let (a, b) = (share(one), share(other));
            if other <= one || (a <= 0.0 && b <= 0.0) {
                continue;
            }
            let Ok(base) = u32::try_from(out.vertices.len()) else { return out };
            for (x, y, share) in [(one, from.pos.y, a), (other, from.pos.y, b), (other, to.pos.y, b), (one, to.pos.y, a)] {
                out.colored_vertex(pos2(x, y), from.color.gamma_multiply(share));
            }
            out.add_triangle(base, base + 1, base + 2);
            out.add_triangle(base, base + 2, base + 3);
        }
    }
    out
}

/// The shape of a letter in its half, around the middle of the line it stands on.
fn shape(drawn: Drawn<'_>, name: &str, left: bool, em: f32, pixels: f32) -> Option<Mesh> {
    let path = drawn.letters.outline(drawn.doc, name, drawn.master).filter(|path| !path.elements().is_empty())?;
    let bounds = path.bounding_box();
    let scale = f64::from(em / f32::from(drawn.doc.font.units_per_em.max(1)));
    let apart = f64::from(APART * em);
    let x = if left { -apart - bounds.x1 * scale } else { apart - bounds.x0 * scale };
    let clip = Rect::from_center_size(egui::Pos2::ZERO, vec2(8.0 * em, 8.0 * em));
    let mesh = nonzero(&flatten(&path, Affine::new([scale, 0.0, 0.0, -scale, x, 0.0])), clip, Color32::WHITE, pixels)?;
    let sign = if left { -1.0 } else { 1.0 };
    let [full, gone] = FADE.map(|part| part * HALF * em);
    Some(faded(&mesh, [sign * full, sign * gone], |x| ((gone - sign * x) / (gone - full)).clamp(0.0, 1.0)))
}

/// Where the letters of a card stand under its name, each as wide as it is drawn: the place of each from the left and the
/// line it is in, with its width.
fn chips(card: &OverlayCard, wide: f32, drawn: Option<Drawn<'_>>) -> Vec<(f32, usize, f32)> {
    let room = wide - 2.0 * gap::S;
    let (mut x, mut line) = (0.0, 0);
    let place = |letter: &String| {
        let ink = drawn.map_or(0.0, |drawn| drawn.letters.drawn_width(drawn.doc, letter, drawn.master, size::LETTER_LARGE));
        let own = (ink + gap::XS).max(size::CHIP);
        if x + own > room && x > 0.0 {
            (x, line) = (0.0, line + 1);
        }
        let at = (x, line, own);
        x += own;
        at
    };
    card.letters.iter().map(place).collect()
}

/// From one line of letters to the next.
const CHIP_LINE: f32 = size::CONTROL + gap::XS;

/// The height of a card.
fn height_of(card: &OverlayCard, wide: f32, drawn: Option<Drawn<'_>>) -> f32 {
    let lines = chips(card, wide, drawn).last().map_or(1, |(_, line, _)| line + 1);
    gap::S + size::OVERLAY + size::CONTROL + gap::XS + lines as f32 * CHIP_LINE + gap::S
}

impl<'a> LetterOverlay<'a> {
    pub fn new(cards: &'a [OverlayCard]) -> LetterOverlay<'a> {
        LetterOverlay { cards, empty: "" }
    }

    /// What stands in the place of the cards while there are none.
    pub fn empty(self, words: &'a str) -> LetterOverlay<'a> {
        LetterOverlay { empty: words, ..self }
    }

    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) -> Option<Overlaid> {
        if self.cards.is_empty() {
            if !self.empty.is_empty() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::OVERLAY), Sense::hover());
                words_in(ui, rect, self.empty, FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::CENTER_CENTER);
            }
            return None;
        }
        let room = ui.available_width() - 2.0;
        let columns = (((room + gap::S) / (size::CARD + gap::S)).floor() as usize).max(1);
        let wide = ((room - (columns - 1) as f32 * gap::S) / columns as f32).floor();
        // The top of each line of cards, and behind the last one the end of all.
        let mut tops = vec![0.0];
        let mut total = 0.0;
        for line in self.cards.chunks(columns) {
            total += line.iter().map(|card| height_of(card, wide, drawn)).fold(0.0, f32::max) + gap::S;
            tops.push(total);
        }
        total -= gap::S;
        let height = room_for(ui, total + 2.0);
        let mut paper = Paper { name: "cards", height, total, bare: true, ..Paper::default() };
        let id = paper.stop(ui);
        let kept = id.with("in hand");
        let count = self.cards.len();
        let has = ui.memory(|memory| memory.has_focus(id));
        let mut hand = ui.data(|data| data.get_temp::<usize>(kept)).unwrap_or(0).min(count - 1);
        let mut said = None;
        if has && fresh(ui) {
            let before = hand;
            let (space, typed) = ui.input(|input| {
                let pressed = |key: Key| input.num_presses(key);
                hand = hand.saturating_add(pressed(Key::ArrowRight) + columns * pressed(Key::ArrowDown));
                hand = hand.saturating_sub(pressed(Key::ArrowLeft) + columns * pressed(Key::ArrowUp)).min(count - 1);
                let typed = input.events.iter().find_map(|event| match event {
                    Event::Text(text) if text != " " => text.chars().next(),
                    _ => None,
                });
                (input.key_pressed(Key::Space), typed)
            });
            if hand != before {
                let line = hand / columns;
                if let (Some(top), Some(end)) = (tops.get(line), tops.get(line + 1)) {
                    paper.reveal = Some(Rangef::new(*top, *end - gap::S));
                }
            }
            said = space.then_some(Overlaid::Card(hand));
            if let Some(((typed, card), drawn)) = typed.zip(self.cards.get(hand)).zip(drawn) {
                let is = |name: &String| {
                    let code = drawn.doc.font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied());
                    code.and_then(char::from_u32) == Some(typed)
                };
                said = card.letters.iter().position(is).map(|at| Overlaid::Letter(hand, at)).or(said);
            }
        }
        let shapes = ui.data_mut(|data| data.get_temp_mut_or_default::<Kept>(id.with("shapes")).clone());
        let keys = paper.show(ui, |ui, all, seen| {
            for (line, cards) in self.cards.chunks(columns).enumerate() {
                let (Some(&top), Some(&end)) = (tops.get(line), tops.get(line + 1)) else { continue };
                if end < seen.min || top > seen.max {
                    continue;
                }
                for (column, card) in cards.iter().enumerate() {
                    let at = line * columns + column;
                    let min = pos2(all.left() + column as f32 * (wide + gap::S), all.top() + top);
                    let card = Card { place: Rect::from_min_size(min, vec2(wide, end - top - gap::S)), id: id.with(at), at, card };
                    if let Some(turned) = card.draw(ui, has && at == hand, drawn, &shapes) {
                        hand = at;
                        said = Some(turned);
                    }
                }
            }
        });
        if said.is_some() && !has {
            keys.take(ui, false);
        }
        if fresh(ui) {
            ui.data_mut(|data| data.insert_temp(kept, hand));
        }
        if said.is_some() {
            ui.ctx().request_repaint();
        }
        said
    }
}

struct Card<'a> {
    place: Rect,
    id: Id,
    at: usize,
    card: &'a OverlayCard,
}

impl Card<'_> {
    /// One card; what a click in it turned.
    fn draw(&self, ui: &mut Ui, in_hand: bool, drawn: Option<Drawn<'_>>, shapes: &Kept) -> Option<Overlaid> {
        let Card { place, id, at, card } = *self;
        let look = Look::of(ui);
        let mut said = None;
        let whole = ui.interact(place, id, Sense::CLICK);
        whole.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, card.on, format!("@{} {}", card.name, card.letters.join(" "))));
        ui.painter().rect_filled(place, size::RADIUS_MENU, look.paper);
        let edge = if in_hand { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, look.edge) };
        ui.painter().rect_stroke(place, size::RADIUS_MENU, edge, StrokeKind::Inside);
        let inner = place.shrink(gap::S);
        let picture = Rect::from_min_size(inner.min, vec2(inner.width(), size::OVERLAY));
        let named = Rect::from_min_size(picture.left_bottom(), vec2(inner.width(), size::CONTROL));
        tick(ui, Rect::from_center_size(pos2(named.left() + BOX / 2.0, named.center().y), vec2(BOX, BOX)), card.on, false);
        let name = named.with_min_x(named.left() + BOX + gap::S);
        words_in(ui, name, &format!("@{}", card.name), FontId::proportional(size::WORDS), look.hold, Align2::LEFT_CENTER);
        let strength = if card.on { 1.0 } else { 0.3 };
        let mut pointed = None;
        let places = chips(card, place.width(), drawn);
        for (nth, (letter, (x, line, own))) in card.letters.iter().zip(places).enumerate() {
            let min = pos2(inner.left() + x, named.bottom() + gap::XS + line as f32 * CHIP_LINE);
            let chip = Rect::from_min_size(min, vec2(own, CHIP_LINE));
            let response = ui.interact(chip, id.with(("letter", nth)), Sense::CLICK);
            let out = card.is_out(nth);
            response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, !out, letter.clone()));
            if response.hovered() {
                pointed = Some(letter.as_str());
                ui.painter().rect_filled(chip, size::RADIUS, look.soft);
            }
            if let Some(drawn) = drawn {
                let ink = if out { look.pale.gamma_multiply(0.6) } else { look.ink.gamma_multiply(strength) };
                // Room above and below, so that tall letters stay on the line of the others.
                let room = chip.expand2(vec2(0.0, gap::XS));
                drawn.letters.paint_middle(ui.painter(), drawn.doc, letter, drawn.master, room, size::LETTER_LARGE, ink);
            }
            if out {
                ui.painter().hline(chip.shrink(gap::XS).x_range(), chip.center().y, Stroke::new(1.0, look.quiet));
            }
            if response.clicked() && fresh(ui) {
                said = Some(Overlaid::Letter(at, nth));
            }
            response.on_hover_text(letter.as_str());
        }
        if let Some(drawn) = drawn {
            let em = size::OVERLAY / HIGH;
            let pixels = ui.ctx().pixels_per_point();
            let painter = ui.painter().with_clip_rect(picture.intersect(ui.clip_rect()));
            let on_grid = |at: f32| (at * pixels).round() / pixels;
            let middle = vec2(on_grid(picture.center().x), on_grid(picture.top() + picture.height() * FOOT));
            let paint = |name: &str, ink: Color32, share: f32| {
                let Ok(mut shapes) = shapes.0.lock() else { return };
                let stamp = (drawn.doc.id, drawn.doc.revision, drawn.master.to_owned(), pixels.to_bits());
                if shapes.stamp != stamp || shapes.meshes.len() > KEPT {
                    shapes.meshes.clear();
                    shapes.stamp = stamp;
                }
                let made = || shape(drawn, name, card.left, em, pixels).map(Arc::new);
                let Some(mesh) = shapes.meshes.entry((name.to_owned(), card.left)).or_insert_with(made) else { return };
                let mut mesh = Mesh::clone(mesh);
                mesh.translate(middle);
                for vertex in &mut mesh.vertices {
                    vertex.color = ink.gamma_multiply(share * f32::from(vertex.color.a()) / 255.0);
                }
                painter.add(mesh);
            };
            let kept = card.letters.iter().enumerate().filter(|(nth, _)| !card.is_out(*nth)).map(|(_, name)| name.as_str());
            let kept: Vec<&str> = kept.take(LAID).collect();
            let share = (0.62 / (kept.len().max(1) as f32).powf(0.6)).max(0.14);
            for name in kept {
                paint(name, look.ink, share * strength);
            }
            if let Some(name) = pointed {
                paint(name, look.hold, 0.75);
            }
        }
        if said.is_none() && whole.clicked() && fresh(ui) {
            said = Some(Overlaid::Card(at));
        }
        said
    }
}
