//! The path below the tabs: what one sees of the tab, and the open letter. Each word is a button; the one seen is bold.

use craft::ui::contract::{Entry, Trigger};
use craft::ui::menu::Menu;
use egui::{FontId, Id, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::engine::cmd::layers_rows::rows;
use glyphcraft_kit::{Cx, Look, gap, icons, size};
use glyphcraft_state::{Drawing, Place, Tab, View};

use crate::tabs::written;

pub fn show(ui: &mut Ui, rect: Rect, cx: &Cx<'_>) {
    let look = Look::of(ui);
    ui.painter().rect_filled(rect, 0.0, look.pane);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
    let Some(tab) = cx.tab() else { return };
    let mut x = rect.left() + gap::M;
    let view = tab.view();
    if word(ui, rect, &mut x, "All Lines", view == View::AllLines) {
        cx.change_tab(|tab| tab.go(View::AllLines));
    }
    let now = tab.line_now();
    let of_line = |line: &glyphcraft_state::Line| -> String {
        let letters: String = line.letters.iter().take(24).map(|letter| written(cx.font(), letter)).collect();
        if letters.is_empty() { "Empty Line".to_owned() } else { letters }
    };
    let Some(line) = tab.lines().get(now) else { return };
    chevron(ui, rect, &mut x);
    if word(ui, rect, &mut x, &of_line(line), view == View::Line) {
        cx.change_tab(|tab| tab.go(View::Line));
    }
    let arrow = Rect::from_center_size(pos2(x + 4.0, rect.center().y), vec2(18.0, 20.0));
    let response = ui.interact(arrow, Id::unique("path.lines"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "List of Lines"));
    icons::paint(ui.painter(), arrow.center(), "chevron-down", 12.0, if response.hovered() { look.text } else { look.quiet });
    let lines: Vec<Entry<usize>> = tab.lines().iter().enumerate().map(|(at, line)| Entry::new(at, of_line(line))).collect();
    let picked = Menu::new("List of Lines").opened_by(&response, Trigger::Click).pick(ui, &lines).picked;
    if let Some(line) = picked {
        cx.change_tab(move |tab| {
            tab.set_caret(glyphcraft_state::Caret { line, at: 0 });
            tab.open_at(Place { line, letter: 0 });
        });
    }
    x = arrow.right() + gap::XS;
    if let Some(letter) = tab.outer_letter() {
        chevron(ui, rect, &mut x);
        let drawing = drawing(cx);
        let inside = tab.inside();
        if word(ui, rect, &mut x, written(cx.font(), letter).trim(), view == View::Letter && drawing.is_none() && inside.is_empty()) {
            cx.change_tab(move |tab| back(tab, 0));
        }
        for (at, part) in inside.iter().enumerate() {
            chevron(ui, rect, &mut x);
            let last = at + 1 == inside.len();
            let uses = tab.shown.uses.as_ref().filter(|(name, _)| last && *name == part.glyph);
            let words = match uses {
                Some((name, 1)) => format!("{name}, in 1 glyph"),
                Some((name, many)) => format!("{name}, in {many} glyphs"),
                None => part.glyph.clone(),
            };
            if word(ui, rect, &mut x, &words, last && drawing.is_none()) {
                cx.change_tab(move |tab| back(tab, at + 1));
            }
        }
        if let Some(name) = drawing {
            chevron(ui, rect, &mut x);
            word(ui, rect, &mut x, &name, true);
        }
    }
}

/// To the letter, or to the component `steps` deep in it: first out of what is open in that, then to the front of its drawing.
fn back(tab: &mut Tab, steps: usize) {
    if tab.view() != View::Letter {
        tab.go(View::Letter);
    } else if !tab.go_outside(steps) {
        tab.open_drawing(Drawing::default());
    }
}

/// What of the letter is worked on when it is not the front of the master's drawing: a version or another drawing by its
/// name, or the background. A click on the letter before it goes back.
fn drawing(cx: &Cx<'_>) -> Option<String> {
    let (font, tab) = (cx.font()?, cx.tab()?);
    let layer = cx.layer().filter(|layer| cx.master() != Some(layer));
    let name = layer.and_then(|id| {
        let row = rows(font, tab.open_letter()?).into_iter().find(|row| row.id == id)?;
        row.brace.or(row.bracket).or(Some(row.name)).filter(|name| !name.is_empty())
    });
    match (name, cx.in_background()) {
        (Some(name), true) => Some(format!("{name}, Background")),
        (None, true) => Some("Background".to_owned()),
        (name, false) => name,
    }
}

fn chevron(ui: &Ui, rect: Rect, x: &mut f32) {
    icons::paint(ui.painter(), pos2(*x + 4.0, rect.center().y), "chevron-right", 10.0, Look::of(ui).quiet);
    *x += 16.0;
}

/// One word of the path at `x`, which moves behind it.
fn word(ui: &Ui, rect: Rect, x: &mut f32, words: &str, seen: bool) -> bool {
    let look = Look::of(ui);
    let mut text = egui::RichText::new(words).font(FontId::proportional(size::WORDS)).color(if seen { look.text } else { look.hold });
    if seen {
        text = text.strong();
    }
    let galley = egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Truncate), 220.0, egui::TextStyle::Body);
    let own = Rect::from_min_size(pos2(*x, rect.top()), vec2(galley.size().x, rect.height()));
    let response = ui.interact(own, Id::unique(("path", words.to_owned(), *x as i64)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, seen, words));
    ui.painter().galley(pos2(*x, rect.center().y - galley.size().y / 2.0), galley, look.text);
    *x = own.right() + gap::S;
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
