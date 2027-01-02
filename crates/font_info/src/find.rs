//! Find and Replace in the feature code: a bar over the code, for the entry on show or for all of them.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::focus::FocusRequest;
use craft::ui::text::TextField;
use egui::{FontId, Sense, Ui, vec2};
use glyphcraft_kit::controls::{button_if, icon_button, longer, pick, words_in};
use glyphcraft_kit::menu::{menu_button, menu_check};
use glyphcraft_kit::{Cx, Label, Look, Value, fill, gap, json, own, size, t, told_as};
use glyphcraft_widgets::Asked;

use crate::code::{Code, byte_of};
use crate::features::Key;
use crate::sheet::{Hand, with};

const FIELD: f32 = 170.0;
const SCOPE: f32 = 120.0;

type Hit = (Key, Range<usize>);

#[derive(Default)]
pub struct Find {
    open: bool,
    /// The cursor goes into the field.
    focus: bool,
    query: String,
    replacement: String,
    case: bool,
    word: bool,
    pattern: bool,
    /// In all entries.
    all: bool,
    answer: Asked,
    hits: Vec<Hit>,
    /// Where a replacement left off: the match after it.
    next: Rc<RefCell<Option<Hit>>>,
}

impl Find {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) {
        (self.open, self.focus) = (!self.open, !self.open);
        self.hits.clear();
    }

    /// Opens the bar with the cursor in it.
    pub fn open(&mut self) {
        (self.open, self.focus) = (true, true);
    }

    /// The matches in the entry `key`, whose code they were found in.
    pub fn found(&self, key: &Key) -> Vec<Range<usize>> {
        self.hits.iter().filter(|(of, _)| of == key).map(|(_, range)| range.clone()).collect()
    }

    fn asks(&self) -> Value {
        json!({"query": self.query, "matchCase": self.case, "wholeWord": self.word, "regex": self.pattern})
    }

    /// Shows the bar while it is open. Gives the match to go to.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, key: &Key, code: &str, editor: &mut Code) -> Option<Hit> {
        if !self.open {
            return None;
        }
        self.hits.clear();
        if !self.query.is_empty() {
            let scope = if self.all {
                self.asks()
            } else {
                with(&self.asks(), &[("kind", json!(key.kind.id())), ("name", json!(key.name)), ("index", json!(key.index))])
            };
            if let Some(answer) = self.answer.get(ui, cx, "font.features.find", &scope).filter(|answer| *answer.asked == scope) {
                self.hits = read_hits(&answer);
            }
        }
        let at = editor.selection().map(|range| byte_of(code, range.start)..byte_of(code, range.end));
        let here = at.as_ref().and_then(|at| self.hits.iter().position(|(of, range)| of == key && range == at));
        let mut go = self.next.borrow_mut().take();
        let mut step = |forward: bool| go = neighbor(&self.hits, key, at.as_ref(), forward).cloned();
        let look = Look::of(ui);
        ui.horizontal(|ui| {
            let (typed, submitted) = field(ui, "Find", &mut self.query, std::mem::take(&mut self.focus));
            glyphcraft_kit::controls::keep_return(ui.ctx());
            if typed {
                ui.ctx().request_repaint();
            }
            if icon_button(ui, "chevron-up", "Find Previous", !self.hits.is_empty()) {
                step(false);
            }
            if icon_button(ui, "chevron-down", "Find Next", !self.hits.is_empty()) || submitted {
                step(true);
            }
            menu_button(ui, "settings", "Options", true, |ui| {
                for (name, on) in [("Match Case", &mut self.case), ("Whole Word", &mut self.word), ("Regular Expression", &mut self.pattern)] {
                    if menu_check(ui, name, Some(*on)) {
                        *on = !*on;
                    }
                }
            });
            let scopes = [Label::from("This Entry"), Label::from("All Entries")];
            let wide = SCOPE + longer(ui, &scopes);
            if let Some(scope) = pick(ui, "Find in", usize::from(self.all), &scopes, wide) {
                self.all = scope == 1;
            }
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
            let refused = self.answer.refused().filter(|_| !self.query.is_empty());
            let count = match (self.query.is_empty(), here, self.hits.len()) {
                (true, ..) => own(""),
                (_, _, 0) => Label::from("Not found"),
                (_, Some(at), all) => fill!("{at} of {all}", at = at.saturating_add(1), all),
                (_, None, all) => own(all.to_string()),
            };
            let ink = if refused.is_some() { look.bad } else { look.quiet };
            let said = refused.as_deref().map_or(count, told_as);
            words_in(ui, place, said, FontId::proportional(size::SMALL), ink, egui::Align2::LEFT_CENTER);
        });
        ui.horizontal(|ui| {
            field(ui, "Replace with", &mut self.replacement, false);
            if button_if(ui, "Replace", here.is_some())
                && let Some(at) = &at
            {
                editor.save(cx, hand);
                self.replace_one(cx, hand, key, at.start);
            }
            if button_if(ui, "Replace All", !self.hits.is_empty()) {
                editor.save(cx, hand);
                let all = with(&self.asks(), &[("replacement", json!(self.replacement)), ("all", json!(true))]);
                let all = if self.all {
                    all
                } else {
                    with(&all, &[("kind", json!(key.kind.id())), ("name", json!(key.name)), ("index", json!(key.index))])
                };
                hand.run(cx, "font.features.replace", all);
            }
        });
        ui.add_space(gap::xs());
        go
    }

    /// Replaces the match that begins at byte `start` and goes on to the next one.
    fn replace_one(&self, cx: &Cx<'_>, hand: &Hand, key: &Key, start: usize) {
        let asks = self.asks();
        let place = key.with(&[]);
        let one = with(&with(&asks, &pairs(&place)), &[("replacement", json!(self.replacement)), ("start", json!(start))]);
        let again = if self.all { asks } else { with(&asks, &pairs(&place)) };
        let (next, key) = (Rc::clone(&self.next), key.clone());
        hand.work(cx, move |session| {
            let done = session.execute("font.features.replace", &one).map_err(|e| glyphcraft_kit::plain(&e))?;
            let caret = done.get("caret").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()).unwrap_or(start);
            let hits = session.query("font.features.find", &again).map(|answer| read_hits(&answer)).unwrap_or_default();
            // From the end of the new words on, so that they are not found again.
            let from = caret.saturating_sub(1)..caret;
            *next.borrow_mut() = neighbor(&hits, &key, Some(&from), true).cloned();
            Ok(())
        });
    }
}

fn pairs(of: &Value) -> Vec<(&str, Value)> {
    of.as_object().into_iter().flatten().map(|(name, value)| (name.as_str(), value.clone())).collect()
}

/// A field that fits the bar: whether its words changed, and whether Return was pressed.
fn field(ui: &mut Ui, name: &'static str, words: &mut String, focus: bool) -> (bool, bool) {
    let before = words.clone();
    let mut field = if name == "Find" {
        TextField::search(t(name).to_owned(), Bind::bound(&mut *words))
    } else {
        TextField::new(t(name).to_owned(), Bind::bound(&mut *words))
    };
    field = field.placeholder(t(name).to_owned()).sizing(Sizing::FillWidth).limit(1000).id_salt(name);
    if focus {
        field = field.request_focus(FocusRequest::Take);
    }
    let out = ui.allocate_ui(vec2(FIELD, size::control()), |ui| field.show(ui)).inner;
    glyphcraft_kit::controls::holds_nothing(ui, out.response.id);
    (*words != before, out.submitted)
}

fn read_hits(answer: &Value) -> Vec<Hit> {
    let number = |hit: &Value, name: &str| hit.get(name).and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok());
    let list = answer.get("matches").and_then(Value::as_array).into_iter().flatten();
    list.filter_map(|hit| Some((Key::read(hit)?, number(hit, "start")?..number(hit, "end")?))).collect()
}

/// The match after (or before) the place `at` of the entry `key`, going round. They stand in the order of the list.
fn neighbor<'a>(hits: &'a [Hit], key: &Key, at: Option<&Range<usize>>, forward: bool) -> Option<&'a Hit> {
    let place = |key: &Key| (key.kind.place(), key.index);
    let now = (place(key), at.map_or(0, |at| at.start));
    let of = |hit: &Hit| (place(&hit.0), hit.1.start);
    if forward {
        // Without a selection the first match counts too.
        let after = |hit: &&Hit| if at.is_some() { of(hit) > now } else { of(hit) >= now };
        hits.iter().find(after).or(hits.first())
    } else {
        hits.iter().rev().find(|hit| of(hit) < now).or(hits.last())
    }
}
