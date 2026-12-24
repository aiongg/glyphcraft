//! The Styles panel of Edit: the font's styles, the heights and stems of its drawings, and its axes, on three pages.
//!
//! | Module | Holds |
//! |---|---|
//! | [`list`] | every style: name, number, width, drawn or calculated, whether it becomes a file; adding one |
//! | [`heights`] | the heights with their overshoot, the slant, the usual stems and the zones of a drawing |
//! | [`axes`] | the axes: name, tag, hidden, order, and the map of drawings and styles |
//!
//! What a page is about is the held weight, wherever the row of weights stands on the other axes.

mod axes;
mod heights;
mod list;

use craft::ui::contract::Entry;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{ScrollArea, Ui, Vec2};
use serde_json::{Value, json};

use crate::places::kit::{self, text::lay};
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};

craft::ui::words! {
    /// The words over the pages of the Styles panel.
    pub struct StylesWords {
        page: "glyphcraftStyles.page" = "Page";
        list: "glyphcraftStyles.list" = "Styles";
        heights: "glyphcraftStyles.heights" = "Heights";
        axes: "glyphcraftStyles.axes" = "Axes";
    }
}

/// What the tags of the panel's own questions ([`PlaceCx::ask`]) begin with.
pub const TAG: &str = "styles.";

/// The pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    List,
    Heights,
    Axes,
}

impl Page {
    const ALL: [Page; 3] = [Page::List, Page::Heights, Page::Axes];

    /// The name it is kept and opened under.
    fn id(self) -> &'static str {
        match self {
            Page::List => "list",
            Page::Heights => "heights",
            Page::Axes => "axes",
        }
    }

    pub fn of(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.id() == id)
    }
}

/// What the panel keeps.
#[derive(Default)]
pub struct Styles {
    page: Page,
    list: list::List,
    heights: heights::Heights,
    axes: axes::Axes,
}

impl Styles {
    /// Shows `page` and opens the panel, wherever it stands.
    pub fn open(&mut self, page: Page, cx: &mut PlaceCx<'_>) {
        self.page = page;
        cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": "edit.styles", "show": true })));
    }

    /// Opens the page Heights with the field of the height `name` ready to type in.
    pub fn open_height(&mut self, name: &str, cx: &mut PlaceCx<'_>) {
        self.heights.ask(name);
        self.open(Page::Heights, cx);
    }

    /// The content of the panel.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<StylesWords>();
        let look = Look::of(ui);
        let named = |page: Page| match page {
            Page::List => words.list.as_str(),
            Page::Heights => words.heights.as_str(),
            Page::Axes => words.axes.as_str(),
        };
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.add_space(gap::S);
        inset(ui, gap::S, |ui| {
            let wide: f32 = Page::ALL.iter().map(|p| lay(ui.painter(), named(*p), font(size::TEXT), look.text).size().x + 2.0 * gap::M).sum();
            let picked = if wide + 4.0 <= ui.available_width() {
                kit::segments(ui, self.page, &Page::ALL.map(|page| (page, named(page), "")))
            } else {
                // Names too long for a narrow panel, or large words.
                let choices: Vec<Entry<usize>> = Page::ALL.iter().enumerate().map(|(i, page)| Entry::new(i, named(*page).to_string())).collect();
                let now = Page::ALL.iter().position(|page| *page == self.page).unwrap_or_default();
                kit::pick(ui, words.page.as_str(), &now, &choices, ui.available_width()).and_then(|i| Page::ALL.get(i).copied())
            };
            self.page = picked.unwrap_or(self.page);
        });
        ui.add_space(gap::S);
        ScrollArea::vertical().id_salt(cx.slot.with(("styles", self.page.id()))).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            match self.page {
                Page::List => self.list.show(ui, cx),
                Page::Heights => self.heights.show(ui, cx),
                Page::Axes => self.axes.show(ui, cx),
            }
            ui.add_space(gap::XL);
        });
    }

    /// The reply to a question of a page.
    pub fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        self.list.answer(tag, out, cx);
    }

    /// The window ended the change that was open: a drag of a page is over.
    pub fn settle(&mut self) {
        self.heights.settle();
        self.axes.settle();
    }

    pub fn save(&self) -> Value {
        json!({ "page": self.page.id() })
    }

    pub fn restore(&mut self, state: &Value) {
        self.page = state.get("page").and_then(Value::as_str).and_then(Page::of).unwrap_or(self.page);
    }
}

#[cfg(test)]
mod tests;
