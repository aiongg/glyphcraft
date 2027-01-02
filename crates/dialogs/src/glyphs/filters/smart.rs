//! 23.2.13 Smart Filter: rules that say which glyphs a filter has, and how many those are.

use glyphcraft_glyphquery::Filter;
use glyphcraft_kit::{Cx, Part, Room, Ui, gap};
use glyphcraft_widgets::blocks::{grouped, headline_quiet};
use glyphcraft_widgets::rules::{Lines, Problem, Rules};

use super::{Found, Named, found_height};

pub struct Smart {
    named: Named,
    rules: Rules,
    found: Found,
}

impl Default for Smart {
    fn default() -> Smart {
        Smart { named: Named::default(), rules: Rules::matching(), found: Found::default() }
    }
}

impl Part for Smart {
    fn room(&self) -> Room {
        Room::Size([560.0, 460.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Some(filter) = self.named.begin(ui, cx, "smart") {
            let kept = filter.and_then(|filter| if let Filter::Smart { rules, .. } = filter { Some(Lines::of(&rules)) } else { None });
            self.rules.begin(cx, kept);
        }
        if !self.named.begun {
            return;
        }
        self.named.row(ui);
        ui.add_space(gap::s());
        self.rules.show(ui, found_height());
        self.found.show(ui, cx, &self.rules);
    }

    /// How many glyphs the rules find.
    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        if let Some((found, all)) = self.found.count {
            headline_quiet(ui, glyphcraft_kit::fill!("{found} of {all}", found = grouped(found), all = grouped(all)));
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Save" || self.named.ready() && *self.rules.problem() == Problem::None
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Save" {
            return true;
        }
        self.rules.check();
        if !self.ready(button, cx) {
            return false;
        }
        self.named.keep(cx, "fontView.addSmartFilter", "rules", self.rules.tree().to_json());
        true
    }
}
