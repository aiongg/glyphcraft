//! The messages of the window (23.8), each in the place where it helps: [`at`] a letter or a spot of it, [`under`] a field,
//! [`Cx::say`] after a step, and [`strip`] in a panel, window or dialog. A message at a letter, at a field or in a window
//! remembers nothing: a part draws it as long as its reason is there, and it goes with it.
//!
//! The words are given in English, as they are kept and as the engine says them; the functions here look them up ([`told`]).

use egui::{Align, Color32, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use glyphcraft_engine::model::Font;
use serde_json::Value;

use crate::controls::button;
use crate::cx::{Cx, sentence};
use crate::icons;
use crate::look::{Look, gap, size};
use crate::tongue::{ours, told};
use crate::way::{self, Way};

/// What a message is about: its color and its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Something is wrong, or was refused.
    Bad,
    /// Something to look at that stops nothing.
    Warn,
    /// It is as it should be.
    Good,
    Plain,
}

impl Tone {
    pub fn color(self, look: &Look) -> Color32 {
        match self {
            Tone::Bad => look.bad,
            Tone::Warn => look.warn,
            Tone::Good => look.good,
            Tone::Plain => look.quiet,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tone::Bad => "error",
            Tone::Warn => "warning",
            Tone::Good => "check",
            Tone::Plain => "info",
        }
    }
}

/// What a row or a window has to explain: a small sign, with the words under the pointer. It takes the room of a control.
pub fn sign(ui: &mut Ui, words: &str) {
    let (place, response) = ui.allocate_exact_size(egui::Vec2::splat(size::control()), Sense::hover());
    sign_at(ui, place, response, words);
}

/// The same in a `place` that has room already.
pub fn sign_at(ui: &Ui, place: Rect, response: egui::Response, words: &str) {
    let (look, words) = (Look::of(ui), told(words));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
    let color = if response.hovered() { look.text } else { look.quiet };
    icons::paint(ui.painter(), place.center(), Tone::Plain.icon(), size::ICON, color);
    response.on_hover_text(words);
}

fn card_id(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique("a message shows").with(ctx.viewport_id())
}

fn card_shown(ctx: &egui::Context) {
    let (key, frame) = (card_id(ctx), ctx.cumulative_frame_nr());
    ctx.data_mut(|data| data.insert_temp(key, frame));
}

/// Whether a message stands at a letter or at a field. No hint comes over it.
pub fn shows(ctx: &egui::Context) -> bool {
    let key = card_id(ctx);
    let shown: Option<u64> = ctx.data(|data| data.get_temp(key));
    shown.is_some_and(|frame| ctx.cumulative_frame_nr().saturating_sub(frame) <= 1)
}

/// The widest a message at a letter is.
const CARD: f32 = 280.0;

fn words_of(ui: &Ui, words: &str, room: f32) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout(words.to_owned(), FontId::proportional(size::WORDS), Look::of(ui).text, room.max(80.0))
}

/// The width a button with this label takes.
fn button_width(ui: &Ui, label: &str) -> f32 {
    words_of(ui, ours(label).shown(), f32::INFINITY).size().x + 2.0 * gap::m()
}

/// 23.8.1: a sentence at a letter or at a spot of it, with a button if the app can help; `true` when that was pressed. It
/// stands under `spot`, or over it where there is no room below, and inside `within`.
pub fn at(ui: &mut Ui, spot: Rect, within: Rect, tone: Tone, words: &str, help: Option<&str>) -> bool {
    let (look, said) = (Look::of(ui), told(words));
    let beside = size::ICON + gap::s();
    let galley = words_of(ui, &said, CARD.min(within.width() - 2.0 * gap::m()) - 2.0 * gap::s() - beside);
    let wide = help.map_or(0.0, |label| button_width(ui, label)).max(galley.size().x);
    let tall = galley.size().y.max(size::ICON) + help.map_or(0.0, |_| gap::s() + size::control());
    let own = vec2(wide + beside, tall) + egui::Vec2::splat(2.0 * gap::s());
    let below = spot.bottom() + gap::s();
    let top = if below + own.y <= within.bottom() { below } else { spot.top() - gap::s() - own.y };
    let left = (spot.center().x - own.x / 2.0).min(within.right() - own.x).max(within.left());
    let card = Rect::from_min_size(pos2(left, top.max(within.top())), own);
    card_shown(ui.ctx());
    // A press on the card isn't one on the letter behind it; without the drag the page would take it as the start of one.
    let id = ui.scope_id().with(("message", words));
    ui.interact(card, id, Sense::click_and_drag()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
    ui.painter().rect(card, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    let (inner, way) = (card.shrink(gap::s()), Way::of(card));
    icons::paint(ui.painter(), way.pos(inner.min + egui::Vec2::splat(size::ICON / 2.0)), tone.icon(), size::ICON, tone.color(&look));
    let words = way.rect(Rect::from_min_size(inner.min + vec2(beside, 0.0), galley.size()));
    ui.painter().galley(words.min, galley, look.text);
    let Some(label) = help else { return false };
    let place = Rect::from_min_max(pos2(inner.left() + beside, inner.bottom() - size::control()), inner.max);
    button(&mut ui.new_child(UiBuilder::new().max_rect(way.rect(place)).layout(way::from_start(Align::Center)).id_salt(id)), ours(label))
}

/// 23.8.2: a sentence under the field of the row above, `indent` from the start, where the field begins.
pub fn under(ui: &mut Ui, indent: f32, words: &str, color: Color32) {
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(indent);
        let room = (width - indent).max(80.0);
        ui.allocate_ui_with_layout(vec2(room, 0.0), way::layout(Layout::top_down(Align::Min)), |ui| {
            ui.set_width(room);
            ui.add(egui::Label::new(RichText::new(told(words)).size(size::SMALL).color(color)).wrap());
        });
    });
}

/// 23.8.2: why the font refused what was last entered in `field`, while that is so. `true` when it says something. The field
/// is entered with [`Cx::enter`] under the same name; it shows its old value again.
pub fn refused(ui: &mut Ui, cx: &Cx<'_>, field: &str, indent: f32) -> bool {
    let Some(refused) = cx.stand.refused.as_ref().filter(|refused| refused.field == field) else { return false };
    under(ui, indent, &refused.words, Look::of(ui).bad);
    true
}

/// The same at a field with nothing but other fields below it, as in the control bar: a card under `place`, over the page.
pub fn refused_at(ui: &Ui, cx: &Cx<'_>, field: &str, place: Rect) {
    let Some(refused) = cx.stand.refused.as_ref().filter(|refused| refused.field == field) else { return };
    card_under(ui, egui::Id::unique("refused").with(field), place, Tone::Bad, &refused.words);
}

/// A sentence in a card under the field at `place`, over the page.
pub fn card_under(ui: &Ui, id: egui::Id, place: Rect, tone: Tone, said: &str) {
    let (look, said, way) = (Look::of(ui), told(said), Way::of(place));
    card_shown(ui.ctx());
    // Over the tip of the field, which comes at the same place.
    egui::Area::new(id)
        .order(egui::Order::Debug)
        .interactable(false)
        .fixed_pos(way.pos(place.left_bottom()) + vec2(0.0, gap::xs()))
        .pivot(way.anchor(egui::Align2::LEFT_TOP))
        .show(ui.ctx(), |ui| {
            let words = words_of(ui, &said, CARD);
            let beside = size::ICON + gap::s();
            let (card, response) = ui.allocate_exact_size(words.size() + vec2(beside, 0.0) + egui::Vec2::splat(2.0 * gap::s()), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
            ui.painter().rect(card, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
            let (inner, way) = (card.shrink(gap::s()), Way::of(card));
            icons::paint(ui.painter(), way.pos(inner.min + egui::Vec2::splat(size::ICON / 2.0)), tone.icon(), size::ICON, tone.color(&look));
            let place = way.rect(Rect::from_min_size(inner.min + vec2(beside, 0.0), words.size()));
            ui.painter().galley(place.min, words, look.text);
        });
}

/// The most names and the most sentences after a step.
const NAMES: usize = 4;
const SENTENCES: usize = 3;

/// `a, b, c and 5 more`.
pub fn some_of(names: &[impl AsRef<str>]) -> String {
    let shown = names.iter().take(NAMES).map(AsRef::as_ref).collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(NAMES) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// 23.8.3: what one can't see after a command, from its answer: what it left as it was and why, whose components no longer
/// align by themselves, where the masters no longer match, and its warnings. `None` when it did all of what was asked for.
pub fn after(answer: &Value, font: Option<&Font>) -> Option<String> {
    let list = |key: &str| answer.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let steps = list("results").iter().filter_map(|step| step.get("skipped")?.as_array()).flatten();
    let did_some = !list("glyphs").is_empty();
    // Those left out for the same reason in the same master, together.
    let mut left: Vec<((&str, &str), Vec<&str>)> = Vec::new();
    for one in list("skipped").iter().chain(steps) {
        let text = |key: &str| one.get(key).and_then(Value::as_str);
        let Some(name) = one.as_str().or_else(|| text("glyph")) else { continue };
        let reason = text("reason").unwrap_or_default();
        // Among several letters, one without the thing the command is about is nothing to tell.
        if did_some && reason.contains(" has no ") {
            continue;
        }
        let master = text("layer").and_then(|layer| font?.masters.iter().find(|master| master.id == layer));
        let place = (reason, master.map_or("", |master| master.name.as_str()));
        match left.iter_mut().find(|(other, _)| *other == place) {
            Some((_, names)) if names.contains(&name) => {}
            Some((_, names)) => names.push(name),
            None => left.push((place, vec![name])),
        }
    }
    let mut said: Vec<String> = Vec::new();
    for ((reason, master), names) in &left {
        let place = if master.is_empty() { String::new() } else { format!(" in {master}") };
        let why = if reason.is_empty() { String::new() } else { format!(": {}", crate::cx::quoted(reason)) };
        said.push(format!("Not changed{place}: {}{why}", some_of(names)));
    }
    let named = |key: &str| -> Vec<&str> { list(key).iter().filter_map(|one| one.as_str().or_else(|| one.get("glyph")?.as_str())).collect() };
    let (mut freed, unlike) = (named("freed"), named("incompatible"));
    freed.dedup();
    if !freed.is_empty() {
        said.push(format!("Automatic alignment is off now: {}", some_of(&freed)));
    }
    if !unlike.is_empty() {
        said.push(format!("The masters no longer match: {}", some_of(&unlike)));
    }
    said.extend(list("warnings").iter().filter_map(Value::as_str).map(sentence));
    let more = said.len().saturating_sub(SENTENCES);
    said.truncate(SENTENCES);
    if more > 0 {
        said.push(format!("… and {more} more"));
    }
    (!said.is_empty()).then(|| said.join("\n"))
}

/// 23.8.4: a band across a panel, window or dialog that stays until its reason is gone, with a button if the app can help;
/// `true` when that was pressed.
pub fn strip(ui: &mut Ui, tone: Tone, words: &str, help: Option<&str>) -> bool {
    let (look, said) = (Look::of(ui), told(words));
    let color = tone.color(&look);
    let beside = size::ICON + gap::s();
    let end = help.map_or(0.0, |label| button_width(ui, label) + gap::s());
    let width = ui.available_width();
    let galley = words_of(ui, &said, width - 2.0 * gap::s() - beside - end);
    let row = galley.size().y.max(if help.is_some() { size::control() } else { size::ICON });
    let (rect, response) = ui.allocate_exact_size(vec2(width, row + 2.0 * gap::xs()), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
    ui.painter().rect_filled(rect, size::RADIUS, color.gamma_multiply(0.12));
    let (inner, way) = (rect.shrink2(vec2(gap::s(), gap::xs())), Way::of(rect));
    let first = inner.top() + (row - galley.size().y) / 2.0;
    let line = galley.rows.first().map_or(size::ICON, |row| row.height());
    icons::paint(ui.painter(), way.pos(pos2(inner.left() + size::ICON / 2.0, first + line / 2.0)), tone.icon(), size::ICON, color);
    let place = way.rect(Rect::from_min_size(pos2(inner.left() + beside, first), galley.size()));
    ui.painter().galley(place.min, galley, look.text);
    let Some(label) = help else { return false };
    let place = Rect::from_min_max(pos2(inner.right() - end, inner.top()), inner.max);
    button(&mut ui.new_child(UiBuilder::new().max_rect(way.rect(place)).layout(way::from_end(Align::Center)).id_salt(("strip", words))), ours(label))
}
