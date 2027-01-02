//! The search behind a **+**: a field with the cursor in it, the names that fit under it, and beside them what the chosen one
//! does. Return, a double click or *Add* takes it.

use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::popover::Popover;
use craft::ui::text::TextField;
use egui::{Align, Key, Layout, Pos2, Rect, ScrollArea, Ui, vec2};
use glyphcraft_kit::controls::{fresh, list_row, words};
use glyphcraft_kit::tongue::{Label, own, t};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Look, gap, size};

use crate::fields::{Cursor, grant};

/// The widths of the list and of the text beside it, and the height of both.
type Extent = [f32; 3];
const POPOVER: Extent = [230.0, 270.0, 300.0];
const WITHIN: Extent = [200.0, 250.0, 260.0];

/// One thing that can be added.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// What is given back.
    pub key: String,
    /// As it shows, in the language of the window.
    pub name: String,
    /// Other words it is found by.
    pub also: String,
    /// What it does, as it shows.
    pub what: String,
}

/// The search, while it is open.
#[derive(Default)]
pub struct Finder {
    open: Option<Pos2>,
    query: String,
    chosen: usize,
    /// In a dialog the cursor stays where it was unless the field asks for it.
    cursor: Cursor,
}

impl Finder {
    /// Opens it at the pointer.
    pub fn open(&mut self, ui: &Ui) {
        let at = ui.input(|input| input.pointer.latest_pos()).unwrap_or_else(|| ui.max_rect().center());
        *self = Finder { open: Some(at), query: String::new(), chosen: 0, cursor: Cursor::default() };
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// What is typed into it.
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    /// Shows it in the place it is called from, for a dialog: a popover would be cut off at the dialog's edge. The dialog's own
    /// button must not be ready meanwhile, as Return presses it, and its `Part::escape` closes the search.
    pub fn within<'l>(&mut self, ui: &mut Ui, title: impl Into<Label<'l>>, choices: &[Choice]) -> Option<String> {
        self.open?;
        let taken = body(ui, &title.into(), choices, WITHIN, &mut self.query, &mut self.chosen, Some(&self.cursor));
        if taken.is_some() {
            self.open = None;
        }
        taken
    }

    /// Shows it while it is open; gives the key of what was taken.
    pub fn show<'l>(&mut self, ui: &mut Ui, title: impl Into<Label<'l>>, choices: &[Choice]) -> Option<String> {
        let (at, title) = (self.open?, title.into());
        let mut open = true;
        let mut taken = None;
        let Finder { query, chosen, .. } = self;
        let popover = Popover::new(title.shown().to_owned(), Bind::bound(&mut open)).at_point(at).id_salt(title.english().to_owned());
        let _ = popover.show(ui, |ui, _| {
            taken = body(ui, &title, choices, POPOVER, query, chosen, None);
        });
        if taken.is_some() || !open {
            self.open = None;
        }
        taken
    }
}

/// The choices that fit `query`: the one with that name, those whose name begins with it, those whose name has it, then those it is said of.
pub(crate) fn found<'a>(choices: &'a [Choice], query: &str) -> Vec<&'a Choice> {
    let typed = query.trim();
    let query = typed.to_lowercase();
    let rank = |choice: &Choice| {
        let name = choice.name.to_lowercase();
        if name.starts_with(&query) {
            Some(glyphcraft_glyphquery::closeness(&choice.name, typed))
        } else if name.contains(&query) || choice.also.to_lowercase().contains(&query) {
            Some(3)
        } else if choice.what.to_lowercase().contains(&query) {
            Some(4)
        } else {
            None
        }
    };
    let mut found: Vec<(u8, &Choice)> = choices.iter().filter_map(|choice| Some((rank(choice)?, choice))).collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, choice)| choice).collect()
}

fn body(
    ui: &mut Ui,
    title: &Label<'_>,
    choices: &[Choice],
    [list, text, height]: Extent,
    query: &mut String,
    chosen: &mut usize,
    cursor: Option<&Cursor>,
) -> Option<String> {
    ui.set_width(list + gap::m() + text);
    let before = query.clone();
    let field = TextField::search(title.shown().to_owned(), Bind::bound(&mut *query))
        .placeholder(t("Search").to_owned())
        .sizing(Sizing::FillWidth)
        .limit(256)
        .id_salt(title.english().to_owned())
        .default_stop()
        .show(ui);
    glyphcraft_kit::controls::holds_nothing(ui, field.response.id);
    if let Some(cursor) = cursor {
        grant(ui, cursor, &field.response);
    }
    if *query != before {
        *chosen = 0;
    }
    let found = found(choices, query);
    let mut taken = None;
    let mut moved = false;
    if fresh(ui) {
        let (down, up) = ui.input(|input| (input.key_pressed(Key::ArrowDown), input.key_pressed(Key::ArrowUp)));
        if down {
            *chosen = chosen.saturating_add(1);
        }
        if up {
            *chosen = chosen.saturating_sub(1);
        }
        moved = down || up;
    }
    *chosen = (*chosen).min(found.len().saturating_sub(1));
    if field.submitted {
        taken = found.get(*chosen).map(|choice| choice.key.clone());
    }
    ui.add_space(gap::s());
    let (area, _) = ui.allocate_exact_size(vec2(list + gap::m() + text, height), egui::Sense::hover());
    let (left, right) =
        (Rect::from_min_size(area.min, vec2(list, height)), Rect::from_min_size(area.min + vec2(list + gap::m(), 0.0), vec2(text, height)));
    let (look, way) = (Look::of(ui), Way::of(area));
    let mut names = ui.new_child(egui::UiBuilder::new().id_salt("list").max_rect(way.rect(left)).layout(way::layout(Layout::top_down(Align::Min))));
    ScrollArea::vertical().auto_shrink(false).show(&mut names, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if found.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), egui::Sense::hover());
            words(ui, rect, "Nothing found", look.quiet);
        }
        for (at, choice) in found.iter().enumerate() {
            let (rect, response) = list_row(ui, &choice.key, at == *chosen, size::control());
            words(ui, rect, own(&choice.name), look.text);
            if response.clicked() {
                *chosen = at;
            }
            if response.double_clicked() {
                taken = Some(choice.key.clone());
            }
            if moved && at == *chosen {
                response.scroll_to_me(None);
            }
        }
    });
    let mut side = ui.new_child(egui::UiBuilder::new().id_salt("text").max_rect(way.rect(right)).layout(way::layout(Layout::top_down(Align::Min))));
    if let Some(choice) = found.get(*chosen) {
        side.add(egui::Label::new(egui::RichText::new(&choice.name).size(size::WORDS).strong().color(look.text)).wrap());
        side.add_space(gap::xs());
        side.add(egui::Label::new(egui::RichText::new(&choice.what).size(size::WORDS).color(look.quiet)).wrap());
        side.add_space(gap::m());
        if Button::new(t("Add")).show(&mut side).clicked() {
            taken = Some(choice.key.clone());
        }
    }
    taken
}
