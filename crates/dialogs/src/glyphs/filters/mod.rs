//! 23.2.12 List Filter and 23.2.13 Smart Filter: a new filter, or the one that is selected in the sidebar.
//!
//! A new one is kept in the font, so that it travels with it and Undo takes it back. One that is kept on this computer
//! stays there when it is changed.

pub mod list;
pub mod smart;

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_glyphquery::{Filter, Property, Rule, RuleValue, check_filter_name, filter_at};
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::cmd::font_view::{FONT_FILTERS, font_filters, stored_filters};
use glyphcraft_kit::{Cx, Ui, Value, gap, json};
use glyphcraft_widgets::blocks::{Drawn, GlyphStrip, Sign, grouped};
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::rules::{Line, Problem, Rules, What, sentence};
use glyphcraft_widgets::{Asked, asked, form};

use super::sign;

/// The section of the sidebar with the filters kept on this computer.
const COMPUTER: &str = "filters";
/// The most letters of a name.
const NAME: usize = 64;

/// Which filter a dialog is about, and its name.
#[derive(Default)]
struct Named {
    asked: bool,
    came: Rc<RefCell<Option<Start>>>,
    begun: bool,
    /// Its path in the sidebar; empty for a new one.
    path: Vec<String>,
    /// The names it can't have: those of the filters beside it.
    taken: Vec<String>,
    name: String,
    cursor: Cursor,
}

/// What a dialog starts with.
struct Start {
    path: Vec<String>,
    taken: Vec<String>,
    filter: Option<Filter>,
}

impl Start {
    /// The filter at `entry` of the sidebar, if it is of this `kind`; else a new one.
    fn read(session: &Session, entry: Option<&String>, kind: &str) -> Start {
        let path: Vec<String> = entry.map(|entry| entry.split('/').map(str::to_owned).collect()).unwrap_or_default();
        let kept = |section: &str| match section {
            FONT_FILTERS => session.font().map(font_filters).unwrap_or_default(),
            COMPUTER => stored_filters(session).unwrap_or_default(),
            _ => Vec::new(),
        };
        let found = path.split_first().and_then(|(section, inside)| {
            let all = kept(section);
            let filter = filter_at(&all, inside).ok().filter(|filter| filter.kind() == kind)?.clone();
            let beside = match inside.split_last().map(|(_, folder)| folder) {
                Some(folder) if !folder.is_empty() => match filter_at(&all, folder) {
                    Ok(Filter::Folder { children, .. }) => children.clone(),
                    _ => Vec::new(),
                },
                _ => all,
            };
            Some((filter, beside))
        });
        let names = |filters: &[Filter]| filters.iter().map(|filter| filter.name().to_owned()).collect::<Vec<_>>();
        match found {
            Some((filter, beside)) => {
                let taken = names(&beside).into_iter().filter(|name| name != filter.name()).collect();
                Start { path, taken, filter: Some(filter) }
            }
            None => Start { path: Vec::new(), taken: names(&kept(FONT_FILTERS)), filter: None },
        }
    }
}

impl Named {
    /// Finds out what the dialog is about. Gives the filter once, when it is known; `Some(None)` is a new one.
    fn begin(&mut self, ui: &Ui, cx: &Cx<'_>, kind: &'static str) -> Option<Option<Filter>> {
        if !self.asked {
            self.asked = true;
            let came = Rc::clone(&self.came);
            cx.work(move |session, _, stand| {
                *came.borrow_mut() = Some(Start::read(session, stand.overview.entries.first(), kind));
                None
            });
            ui.ctx().request_repaint();
        }
        let start = self.came.borrow_mut().take()?;
        self.begun = true;
        self.name = start.filter.as_ref().map(|filter| filter.name().to_owned()).unwrap_or_default();
        (self.path, self.taken) = (start.path, start.taken);
        Some(start.filter)
    }

    /// Why the filter can't have this name; an empty one needs no words.
    fn problem(&self) -> Option<String> {
        let name = self.name.trim();
        if name.is_empty() {
            None
        } else if name.contains('/') {
            Some("A name can’t have a /".to_owned())
        } else if self.taken.iter().any(|taken| taken == name) {
            Some("Another filter has this name".to_owned())
        } else {
            check_filter_name(name).err().map(|e| sentence(&e))
        }
    }

    fn ready(&self) -> bool {
        self.begun && !self.name.trim().is_empty() && self.problem().is_none()
    }

    fn row(&mut self, ui: &mut Ui) {
        form::row(ui, "Name", |ui| {
            let width = ui.available_width();
            fields::typing(ui, "Name", &mut self.name, "", NAME, Some(&self.cursor), width);
        });
        if let Some(problem) = self.problem() {
            form::warn(ui, &problem);
        }
    }

    /// Makes the filter, or changes it, with `what` it holds under `key`; the sidebar then has it selected.
    fn keep(&self, cx: &Cx<'_>, create: &'static str, key: &'static str, what: Value) {
        let mut params = json!({ "name": self.name.trim(), key: what });
        let new = self.path.is_empty();
        let on_computer = self.path.first().is_some_and(|section| section == COMPUTER);
        if let Some(params) = params.as_object_mut() {
            if new {
                params.insert("folder".into(), json!([FONT_FILTERS]));
            } else {
                params.insert("filter".into(), json!(self.path));
            }
        }
        cx.work(move |session, _, stand| {
            let answer = match session.execute(if new { create } else { "fontView.editFilter" }, &params) {
                Ok(answer) => answer,
                Err(e) => return Some(plain(&e)),
            };
            let path = answer.get("filter").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
            let path: Vec<&str> = on_computer.then_some(COMPUTER).into_iter().chain(path).collect();
            stand.overview.show_all();
            stand.overview.entries = vec![path.join("/")];
            asked::settings_changed();
            None
        });
    }
}

/// The glyphs of a filter as large letters.
fn signs<'a>(cx: &Cx<'_>, names: impl Iterator<Item = &'a str>) -> Vec<Sign> {
    cx.font().map(|font| names.map(|name| sign(font, name, String::new())).collect()).unwrap_or_default()
}

/// The height of the letters of [`Found`] with the distance to what stands above them.
pub fn found_height() -> f32 {
    gap::l() + GlyphStrip::height(1)
}

/// The glyphs that rules find, and how many those are.
#[derive(Default)]
pub struct Found {
    asked: Asked,
    /// The answer the letters were made of.
    of: Option<Rc<Value>>,
    pub signs: Vec<Sign>,
    /// How many there are; `None` while it isn't known.
    pub number: Option<u64>,
    /// `12 of 1,240`, or nothing while it isn't known.
    pub count: String,
}

impl Found {
    /// Asks for the glyphs of `rules`; gives what is wrong with these.
    pub fn find(&mut self, ui: &Ui, cx: &Cx<'_>, rules: &Rules) -> Option<String> {
        let mut wrong = None;
        match rules.problem() {
            Problem::Wrong(problem) => wrong = Some(problem.clone()),
            Problem::Waiting => {}
            Problem::None => {
                // Whether masters are compatible is found out for every glyph only when a rule asks for it.
                let asks = |line: &Line| match &line.what {
                    What::Rule(Rule { property: Property::Custom, value: RuleValue::Text(text), .. }) => text.contains("Compatible"),
                    What::Rule(rule) => rule.property == Property::MasterCompatible,
                    What::Group(_) => false,
                };
                let lines = &rules.lines().lines;
                let known = !lines.iter().any(asks);
                let mut params = json!({ "master": cx.master(), "knownCompatibility": known });
                if let Some(params) = params.as_object_mut().filter(|_| !lines.is_empty()) {
                    params.insert("rules".into(), rules.tree().to_json());
                }
                if let Some(answer) = self.asked.get(ui, cx, "fontView.queryGlyphs", &params) {
                    if !self.of.as_ref().is_some_and(|of| Rc::ptr_eq(of, &answer.value)) {
                        let number = |key: &str| answer.get(key).and_then(Value::as_u64).unwrap_or(0);
                        self.number = Some(number("count"));
                        self.count = format!("{} of {}", grouped(number("count")), grouped(number("total")));
                        let names = answer.get("glyphs").and_then(Value::as_array).into_iter().flatten();
                        self.signs = signs(cx, names.filter_map(Value::as_str));
                        self.of = Some(answer.value);
                    }
                } else {
                    wrong = self.asked.refused();
                }
            }
        }
        if wrong.is_some() {
            self.count.clear();
            self.number = None;
        }
        wrong
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, rules: &Rules) {
        let wrong = self.find(ui, cx, rules);
        ui.add_space(gap::s());
        match wrong {
            Some(problem) => form::refusal(ui, &problem),
            None => GlyphStrip::new(&self.signs).lines(1).show_large(ui, Drawn::of(cx)),
        }
    }
}
