//! The options row of Draw: the tools, changing every weight together, and what the letter stands in.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::Entry;
use craft::ui::runtime::commands::{self, CommandRef};
use craft::ui::runtime::env::Env;
use egui::{Align, Key, Layout, Ui, vec2};
use serde_json::json;

use super::pane::choose_picture;
use super::word::{Around, reads};
use super::{Draw, DrawWords};
use crate::app::catalog::{SELECT_TOOL, TOOL_PREFIX};
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon};
use crate::places::shared::words::PICKER;
use crate::places::tokens::{Look, font, gap, size};
use crate::shell::view::ZOOM_RANGE;

/// The sizes of the letters on the slider, in points per em.
const SIZES: std::ops::RangeInclusive<f32> = 160.0..=1600.0;
/// The room of the word, and of choosing what stands around the letter.
const WORD: f32 = 124.0;
const AROUND: f32 = 104.0;

const SELECT: &str = "select";
/// The Select tool that moves the points of every weight.
const SELECT_EVERY: &str = "selectAllLayers";

/// A tool button: the tools it stands for, the first one unless one of the others is on.
struct Button {
    tools: &'static [&'static str],
    icon: Icon,
    key: Key,
    name: fn(&DrawWords) -> &str,
}

const BUTTONS: [Button; 7] = [
    Button { tools: &[SELECT, SELECT_EVERY, "lasso"], icon: Icon::Select, key: Key::V, name: |w| w.select.as_str() },
    Button { tools: &["draw"], icon: Icon::Pen, key: Key::P, name: |w| w.pen.as_str() },
    Button { tools: &["pencil"], icon: Icon::Pencil, key: Key::N, name: |w| w.pencil.as_str() },
    Button { tools: &["rectangle", "ellipse"], icon: Icon::Shapes, key: Key::O, name: |w| w.shapes.as_str() },
    Button { tools: &["measurement"], icon: Icon::Ruler, key: Key::R, name: |w| w.ruler.as_str() },
    Button { tools: &["text"], icon: Icon::Type, key: Key::T, name: |w| w.text.as_str() },
    Button { tools: &["hand"], icon: Icon::Hand, key: Key::H, name: |w| w.hand.as_str() },
];

/// Tools that have a key here and no button.
const MORE: [(Key, &[&str]); 2] = [(Key::E, &["erase", "knife"]), (Key::Z, &["zoom"])];

/// What one can have on the paper with the letter, each by a button and a key.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Peek {
    Stems,
    Related,
    Weights,
    Saved,
    Picture,
}

const PEEKS: [Peek; 5] = [Peek::Stems, Peek::Related, Peek::Weights, Peek::Saved, Peek::Picture];

impl Peek {
    fn icon(self) -> Icon {
        match self {
            Peek::Stems => Icon::Stems,
            Peek::Related => Icon::Behind,
            Peek::Weights => Icon::Weights,
            Peek::Saved => Icon::Opened,
            Peek::Picture => Icon::Picture,
        }
    }

    fn key(self) -> Key {
        match self {
            Peek::Stems => Key::M,
            Peek::Related => Key::B,
            Peek::Weights => Key::W,
            Peek::Saved => Key::U,
            Peek::Picture => Key::I,
        }
    }

    fn name(self, words: &DrawWords) -> &str {
        match self {
            Peek::Stems => words.stems.as_str(),
            Peek::Related => words.behind.as_str(),
            Peek::Weights => words.weights.as_str(),
            Peek::Saved => words.was_saved.as_str(),
            Peek::Picture => words.under.as_str(),
        }
    }
}

/// Whether `tool` selects.
pub fn selects(tool: &str) -> bool {
    BUTTONS.first().is_some_and(|b| b.tools.contains(&tool))
}

/// The Select tool to use while a change goes to every weight, or to one.
pub fn select_tool(every: bool) -> &'static str {
    if every { SELECT_EVERY } else { SELECT }
}

/// The tool the key or button of `tools` gives while `now` is on: the first one, then the next one at each press. The
/// Select tools do not take turns.
fn turn(tools: &'static [&'static str], now: &str, every: bool) -> &'static str {
    if tools.contains(&SELECT) {
        return select_tool(every);
    }
    let next = tools.iter().position(|t| *t == now).map_or(0, |i| (i + 1) % tools.len().max(1));
    tools.get(next).copied().unwrap_or(SELECT)
}

fn take(cx: &mut PlaceCx<'_>, tools: &'static [&'static str]) {
    let view = &cx.old_window().view;
    let tool = turn(tools, view.tool, view.display.match_when_editing);
    cx.run(SELECT_TOOL, json!({ "tool": tool }));
}

/// The layer the canvas edits, and whether it has a picture.
fn edited(cx: &mut PlaceCx<'_>) -> Option<(String, bool)> {
    let glyph = cx.old_window().models.canvas.glyph.as_ref()?;
    Some((glyph.layer.id.clone(), glyph.layer.info.image.is_some()))
}

/// Whether more than one weight is drawn, so that a change can go to all of them.
fn several(cx: &PlaceCx<'_>) -> bool {
    cx.view.doc.weights.iter().filter(|w| w.drawn.is_some()).count() > 1
}

/// Changes go to every weight together, or to the one that is held.
fn change_every(cx: &mut PlaceCx<'_>) {
    let view = &cx.old_window().view;
    let (every, tool) = (!view.display.match_when_editing, view.tool);
    cx.run("edit.toggleMatchWhenEditing", json!({ "on": every }));
    if selects(tool) {
        cx.run(SELECT_TOOL, json!({ "tool": select_tool(every) }));
    }
}

impl Draw {
    /// Whether `peek` is on. The picture is on while the letter has one and it shows.
    fn shows(&self, peek: Peek, cx: &mut PlaceCx<'_>) -> bool {
        match peek {
            Peek::Stems => self.stems,
            Peek::Related => self.behind.letter.is_some(),
            Peek::Weights => self.behind.weights,
            Peek::Saved => self.behind.saved,
            Peek::Picture => self.behind.picture && edited(cx).is_some_and(|(_, image)| image),
        }
    }

    /// Turns `peek` on or off, or says why there is nothing to show.
    fn peek(&mut self, peek: Peek, cx: &mut PlaceCx<'_>, words: &DrawWords) {
        match peek {
            Peek::Stems => self.stems = !self.stems,
            Peek::Related => {
                self.behind.letter = if self.behind.letter.is_some() { None } else { Self::kin(cx).first().cloned() };
                if self.behind.letter.is_none() && Self::kin(cx).is_empty() {
                    cx.say(words.no_related.as_str());
                }
            }
            Peek::Weights => self.behind.weights = !self.behind.weights,
            Peek::Saved => {
                let held = Arc::clone(&cx.focus.glyph);
                let now = cx.view.doc.font.glyph(&held).cloned();
                let was = cx.old_window().session.active().and_then(|d| d.saved.glyph(&held).cloned());
                let differs = now.zip(was).is_some_and(|(now, was)| !Arc::ptr_eq(&now, &was));
                self.behind.saved = differs && !self.behind.saved;
                self.behind.version = None;
                if !differs {
                    cx.say(words.same_as_saved.as_str());
                }
            }
            Peek::Picture => match edited(cx) {
                Some((_, true)) => self.behind.picture = !self.behind.picture,
                Some((layer, false)) => choose_picture(cx, &layer),
                None => {}
            },
        }
    }

    /// The keys of the row. `true` when `key` is one of them.
    pub(super) fn bar_key(&mut self, ui: &Ui, key: Key, cx: &mut PlaceCx<'_>) -> bool {
        let button = BUTTONS.iter().find(|b| b.key == key).map(|b| b.tools);
        if let Some(tools) = button.or_else(|| MORE.iter().find(|(k, _)| *k == key).map(|(_, tools)| *tools)) {
            take(cx, tools);
            return true;
        }
        if let Some(peek) = PEEKS.into_iter().find(|p| p.key() == key) {
            self.peek(peek, cx, &Env::of(ui).words::<DrawWords>());
            return true;
        }
        if key == Key::A && several(cx) {
            change_every(cx);
            return true;
        }
        false
    }

    pub(super) fn bar(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<DrawWords>();
        let look = Look::of(ui);
        let tool = cx.old_window().view.tool;
        ui.spacing_mut().item_spacing.x = 2.0;
        for button in &BUTTONS {
            let on = button.tools.contains(&tool);
            if kit::icon_button(ui, button.icon, (button.name)(&words), button.key.name(), Some(on), true).clicked() {
                take(cx, button.tools);
            }
        }
        if !BUTTONS.iter().any(|b| b.tools.contains(&tool)) {
            // A tool that came from its key or from Search has no button: its name says that it is on.
            let label = commands::resolve(ui.ctx(), CommandRef::new(format!("{TOOL_PREFIX}{tool}"))).label.to_string();
            ui.add_space(gap::S);
            let galley = kit::lay(ui.painter(), &label, font(size::TEXT), look.hold);
            let rect = ui.allocate_space(galley.size()).1;
            ui.painter().galley(rect.min, galley, look.hold);
        }
        parting(ui, look);
        self.peeks(ui, cx);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::M;
            self.sizes(ui, cx, &words);
            if self.word.around == Around::Word {
                self.choose_word(ui, cx, &words);
                if ui.available_width() > PICKER + AROUND && self.word.lists.picker(ui, cx) {
                    self.typing = None;
                    self.word.list_changed();
                }
            }
            let choices =
                [Entry::new(Around::Word, words.in_word.as_str().to_string()), Entry::new(Around::Nothing, words.alone.as_str().to_string())];
            if ui.available_width() > AROUND
                && let Some(around) = kit::pick(ui, words.around.as_str(), &self.word.around, &choices, AROUND)
            {
                self.typing = None;
                self.word.stand_in(around);
            }
        });
    }

    /// What one can have on the paper with the letter, and changing every weight together.
    pub fn peeks(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<DrawWords>();
        for peek in PEEKS {
            let on = self.shows(peek, cx);
            if kit::icon_button(ui, peek.icon(), peek.name(&words), peek.key().name(), Some(on), true).clicked() {
                self.peek(peek, cx, &words);
            }
        }
        if several(cx) {
            parting(ui, Look::of(ui));
            let every = cx.old_window().view.display.match_when_editing;
            if kit::icon_button(ui, Icon::Chain, words.every.as_str(), "A", Some(every), true).clicked() {
                change_every(cx);
            }
        }
    }

    /// The size of the letters: how far the canvas is zoomed.
    fn sizes(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &DrawWords) {
        let em = cx.view.em();
        let track = if ui.available_width() < 420.0 { 72.0 } else { 120.0 };
        let view = &mut cx.old_window().view.canvas;
        let mut value = (view.zoom * em) as f32;
        if kit::size_slider(ui, words.size.as_str(), &mut value, SIZES, track) && value.is_finite() {
            view.zoom = (f64::from(value) / em).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        }
    }

    /// The word around the letter: the one the canvas shows, others with the letter, and one of the person's own.
    fn choose_word(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &DrawWords) {
        /// What a row of the list stands for beside a sample, which has its number.
        const NOW: usize = usize::MAX;
        const OWN: usize = usize::MAX - 1;

        if ui.available_width() < WORD {
            return;
        }
        let doc = Rc::clone(&cx.view.doc);
        let held = Arc::clone(&cx.focus.glyph);
        let now = reads(cx.old_window(), &doc);
        if let Some(fresh) = self.typing {
            let rect = ui.allocate_space(vec2(WORD, size::control())).1;
            let typed = kit::typed(ui, rect, cx.slot.with("word"), words.word.as_str(), &now, words.type_word.as_str(), fresh);
            if fresh {
                self.typing = Some(!typed.has_focus);
            } else if !typed.has_focus {
                self.typing = None;
            }
            if let Some(text) = typed.entered {
                self.typing = None;
                let letters = doc.letters(&text);
                match letters.first() {
                    None => cx.say(words.no_letters.as_str()),
                    Some(first) => {
                        if !letters.contains(&held) {
                            cx.hold(first);
                        }
                        self.word.write(text);
                    }
                }
            }
            return;
        }
        let samples = self.word.samples(cx, &held);
        let mut choices = Vec::with_capacity(samples.len() + 3);
        if !samples.iter().any(|s| s.reads == now) {
            choices.push(Entry::new(NOW, now.clone()));
        }
        choices.extend(samples.iter().enumerate().map(|(i, s)| Entry::new(i, s.reads.clone())));
        choices.push(Entry::separator());
        choices.push(Entry::new(OWN, words.type_word.as_str().to_string()));
        let at = samples.iter().position(|s| s.reads == now).unwrap_or(NOW);
        match kit::pick(ui, words.word.as_str(), &at, &choices, WORD) {
            Some(OWN) => self.typing = Some(true),
            Some(i) => {
                if let Some(sample) = samples.get(i) {
                    self.word.pick(sample.letters.clone());
                }
            }
            None => {}
        }
    }
}

/// The line between two groups of buttons.
fn parting(ui: &mut Ui, look: &Look) {
    let rect = ui.allocate_space(vec2(2.0 * gap::M + 1.0, size::control())).1;
    ui.painter().vline(rect.center().x, rect.y_range(), look.rule());
}
