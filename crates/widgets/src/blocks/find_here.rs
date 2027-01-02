//! The search behind a **+** that opens under it: a field and the names that fit, each with a line on what it does and a
//! picture of it where there is one. A click or Return takes one.

use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::popover::Popover;
use craft::ui::text::TextField;
use egui::text::{LayoutJob, TextWrapping};
use egui::{FontId, Key, Pos2, Rect, ScrollArea, Ui, vec2};
use glyphcraft_kit::controls::{fresh, list_row, words};
use glyphcraft_kit::{Look, gap, size, unsorted};

use crate::finder::{Choice, found};

const WIDTH: f32 = 360.0;
const HEIGHT: f32 = 380.0;
const ROW: f32 = 36.0;
const PICTURE: f32 = 56.0;

/// Draws the picture of the choice with this key.
pub type Picture<'a> = &'a dyn Fn(&Ui, &str, Rect);

/// The search, while it is open.
#[derive(Default)]
pub struct FindHere {
    open: Option<Pos2>,
    query: String,
    chosen: usize,
}

impl FindHere {
    /// Opens it with its right edge under `button`.
    pub fn open(&mut self, button: Rect) {
        *self = FindHere { open: Some(button.right_bottom() - vec2(WIDTH + gap::m(), 0.0)), query: String::new(), chosen: 0 };
    }

    pub fn show(&mut self, ui: &mut Ui, title: &str, choices: &[Choice], picture: Picture<'_>) -> Option<String> {
        let at = self.open?;
        let mut open = true;
        let mut taken = None;
        let FindHere { query, chosen, .. } = self;
        let _ = Popover::new(title.to_owned(), Bind::bound(&mut open)).at_point(at).id_salt(title.to_owned()).show(ui, |ui, _| {
            ui.set_width(WIDTH);
            let before = query.clone();
            let field = TextField::search(title.to_owned(), Bind::bound(&mut *query))
                .placeholder("Search".to_owned())
                .sizing(Sizing::FillWidth)
                .limit(256)
                .default_stop()
                .show(ui);
            glyphcraft_kit::controls::holds_nothing(ui, field.response.id);
            if *query != before {
                *chosen = 0;
            }
            let mut fit = found(choices, query);
            // Where a name has what was typed, those found only by their other words or their description are left out.
            let typed = query.trim().to_lowercase();
            let named = |choice: &&Choice| choice.name.to_lowercase().contains(&typed);
            if fit.iter().any(named) {
                fit.retain(named);
            }
            let mut moved = false;
            if fresh(ui) {
                let (down, up) = ui.input(|input| (input.key_pressed(Key::ArrowDown), input.key_pressed(Key::ArrowUp)));
                *chosen = if down { chosen.saturating_add(1) } else { chosen.saturating_sub(usize::from(up)) };
                moved = down || up;
            }
            *chosen = (*chosen).min(fit.len().saturating_sub(1));
            if field.submitted {
                taken = fit.get(*chosen).map(|choice| choice.key.clone());
            }
            ui.add_space(gap::xs());
            let look = Look::of(ui);
            ScrollArea::vertical().max_height(HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if fit.is_empty() {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), egui::Sense::hover());
                    words(ui, rect, "Nothing found", look.quiet);
                }
                for (at, choice) in fit.iter().enumerate() {
                    // At most two lines on what it does, under the name.
                    let mut job = LayoutJob::simple_singleline(sentence(&choice.what), FontId::proportional(size::SMALL), look.quiet);
                    job.wrap = TextWrapping { max_width: (ui.available_width() - 2.0 * gap::s()).max(1.0), max_rows: 2, ..Default::default() };
                    let about = (!choice.what.is_empty()).then(|| ui.fonts_mut(|fonts| fonts.layout_job(job)));
                    let height = about.as_ref().map_or(size::row(ROW), |about| size::row(ROW).max(size::control() + about.size().y + gap::xs()));
                    let (rect, response) = list_row(ui, &choice.key, at == *chosen, height);
                    // The sample stands beside the name, clear of the sentence below.
                    let name = rect.with_max_x(rect.right() - PICTURE);
                    let beside = if about.is_some() { rect.with_max_y(rect.top() + size::control()) } else { rect };
                    match about {
                        Some(about) => {
                            words(ui, name.with_max_y(rect.top() + size::control()), unsorted(&choice.name), look.text);
                            ui.painter().galley(egui::pos2(rect.left(), rect.top() + size::control() - gap::xs()), about, look.quiet);
                        }
                        None => words(ui, name, unsorted(&choice.name), look.text),
                    }
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &choice.name));
                    picture(ui, &choice.key, beside.with_min_x(rect.right() - PICTURE));
                    if response.clicked() {
                        taken = Some(choice.key.clone());
                    }
                    if moved && at == *chosen {
                        response.scroll_to_me(None);
                    }
                    if !choice.what.is_empty() {
                        response.on_hover_text(&choice.what);
                    }
                }
            });
        });
        if taken.is_some() || !open {
            self.open = None;
        }
        taken
    }
}

/// The first sentence of an explanation, without the marks around names in code.
fn sentence(what: &str) -> String {
    let what = what.replace('`', "");
    match what.split_once(". ") {
        Some((first, _)) => format!("{first}."),
        None => what,
    }
}
