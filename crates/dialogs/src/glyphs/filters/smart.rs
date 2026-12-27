//! 23.2.13 Smart Filter: rules that say which glyphs a filter has, and how many those are.

use glyphcraft_glyphquery::Filter;
use glyphcraft_kit::{Cx, Part, Room, Ui, gap};
use glyphcraft_widgets::rules::{Lines, Problem, Rules};

use super::{FOUND, Found, Named};

#[derive(Default)]
pub struct Smart {
    named: Named,
    rules: Rules,
    found: Found,
}

impl Part for Smart {
    fn room(&self) -> Room {
        Room::Size([600.0, 420.0])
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
        ui.add_space(gap::S);
        self.rules.show(ui, FOUND);
        self.found.show(ui, cx, &self.rules);
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Done" || self.named.ready() && *self.rules.problem() == Problem::None
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Done" {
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
