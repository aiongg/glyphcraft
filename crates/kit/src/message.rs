//! The messages of the window (23.8), each in the place where it helps: [`at`] a letter or a spot of it, [`under`] a field,
//! [`Cx::say`] after a step, and [`strip`] in a panel, window or dialog. A message at a letter, at a field or in a window
//! remembers nothing: a part draws it as long as its reason is there, and it goes with it.

use serde_json::Value;

use egui::{Align, Color32, FontId, Label, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use crate::controls::button;
use crate::cx::Cx;
use crate::icons;
use crate::look::{Look, gap, size};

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

/// What a person should know after a command that worked, from its reply: the masters it left alone because the letter is
/// drawn differently there, else the letters whose masters no longer match.
pub fn after(reply: &Value) -> Option<String> {
    /// The most that are named.
    const NAMED: usize = 4;
    let steps = reply.get("results").and_then(Value::as_array).into_iter().flatten();
    let all = |key: &str| {
        let lists = std::iter::once(reply).chain(steps.clone()).filter_map(|reply| reply.get(key)?.as_array());
        lists.flatten().take(1000).collect::<Vec<_>>()
    };
    let named = |found: Vec<&str>, between: &str| {
        let mut own: Vec<&str> = Vec::new();
        for one in found {
            if !own.contains(&one) {
                own.push(one);
            }
        }
        let more = own.len().saturating_sub(NAMED);
        own.truncate(NAMED);
        let more = if more > 0 { format!("{between}{more} more") } else { String::new() };
        (!own.is_empty()).then(|| format!("{}{more}", own.join(between)))
    };
    let left = all("skipped").into_iter().filter(|one| one.get("layer").is_some()).filter_map(|one| one.get("reason")?.as_str());
    if let Some(left) = named(left.collect(), "; ") {
        return Some(format!("Layers left alone: {left}"));
    }
    let apart = all("incompatible").into_iter().filter_map(|one| one.as_str().or_else(|| one.get("glyph")?.as_str()));
    named(apart.collect(), ", ").map(|names| format!("The masters no longer match: {names}"))
}

/// The widest a message at a letter is.
const CARD: f32 = 280.0;

fn words_of(ui: &Ui, words: &str, room: f32) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout(words.to_owned(), FontId::proportional(size::WORDS), Look::of(ui).text, room.max(80.0))
}

/// The width a button with this label takes.
fn button_width(ui: &Ui, label: &str) -> f32 {
    words_of(ui, label, f32::INFINITY).size().x + 2.0 * gap::M
}

/// 23.8.1: a sentence at a letter or at a spot of it, with a button if the app can help; `true` when that was pressed. It
/// stands under `spot`, or over it where there is no room below, and inside `within`.
pub fn at(ui: &mut Ui, spot: Rect, within: Rect, tone: Tone, words: &str, help: Option<&str>) -> bool {
    let look = Look::of(ui);
    let beside = size::ICON + gap::S;
    let galley = words_of(ui, words, CARD.min(within.width() - 2.0 * gap::M) - 2.0 * gap::S - beside);
    let wide = help.map_or(0.0, |label| button_width(ui, label)).max(galley.size().x);
    let tall = galley.size().y.max(size::ICON) + help.map_or(0.0, |_| gap::S + size::CONTROL);
    let own = vec2(wide + beside, tall) + egui::Vec2::splat(2.0 * gap::S);
    let below = spot.bottom() + gap::S;
    let top = if below + own.y <= within.bottom() { below } else { spot.top() - gap::S - own.y };
    let left = (spot.center().x - own.x / 2.0).min(within.right() - own.x).max(within.left());
    let card = Rect::from_min_size(pos2(left, top.max(within.top())), own);
    // A click on the card isn't one on the letter behind it.
    let id = ui.scope_id().with(("message", words));
    ui.interact(card, id, Sense::click()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words));
    ui.painter().rect(card, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    let inner = card.shrink(gap::S);
    icons::paint(ui.painter(), inner.min + egui::Vec2::splat(size::ICON / 2.0), tone.icon(), size::ICON, tone.color(&look));
    ui.painter().galley(inner.min + vec2(beside, 0.0), galley, look.text);
    let Some(label) = help else { return false };
    let place = Rect::from_min_max(pos2(inner.left() + beside, inner.bottom() - size::CONTROL), inner.max);
    button(&mut ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::left_to_right(Align::Center)).id_salt(id)), label)
}

/// 23.8.2: a sentence under the field of the row above, `indent` from the left, where the field begins.
pub fn under(ui: &mut Ui, indent: f32, words: &str, color: Color32) {
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(indent);
        let room = (width - indent).max(80.0);
        ui.allocate_ui_with_layout(vec2(room, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(room);
            ui.add(Label::new(RichText::new(crate::cx::quoted(words)).size(size::SMALL).color(color)).wrap());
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

/// 23.8.4: a band across a panel, window or dialog that stays until its reason is gone, with a button if the app can help;
/// `true` when that was pressed.
pub fn strip(ui: &mut Ui, tone: Tone, words: &str, help: Option<&str>) -> bool {
    let look = Look::of(ui);
    let color = tone.color(&look);
    let beside = size::ICON + gap::S;
    let end = help.map_or(0.0, |label| button_width(ui, label) + gap::S);
    let width = ui.available_width();
    let galley = words_of(ui, words, width - 2.0 * gap::S - beside - end);
    let row = galley.size().y.max(if help.is_some() { size::CONTROL } else { size::ICON });
    let (rect, response) = ui.allocate_exact_size(vec2(width, row + 2.0 * gap::XS), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words));
    ui.painter().rect_filled(rect, size::RADIUS, color.gamma_multiply(0.12));
    let inner = rect.shrink2(vec2(gap::S, gap::XS));
    let first = inner.top() + (row - galley.size().y) / 2.0;
    let line = galley.rows.first().map_or(size::ICON, |row| row.height());
    icons::paint(ui.painter(), pos2(inner.left() + size::ICON / 2.0, first + line / 2.0), tone.icon(), size::ICON, color);
    ui.painter().galley(pos2(inner.left() + beside, first), galley, look.text);
    let Some(label) = help else { return false };
    let place = Rect::from_min_max(pos2(inner.right() - end, inner.top()), inner.max);
    button(&mut ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::right_to_left(Align::Center)).id_salt(("strip", words))), label)
}
