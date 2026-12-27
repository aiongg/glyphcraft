//! Choices of which one counts: a menu, for the masters with their small letters or the modes of a field, and buttons side by
//! side.

use craft::ui::choice::{Radio, RadioGroup};
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::pickers::Select;
use egui::{Painter, Rect, Ui};
use glyphcraft_kit::{gap, size};

use crate::fields::room;

/// One choice.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub name: String,
    /// What stands behind the name, pale: its key.
    pub key: String,
    /// It can't be taken now.
    pub gray: bool,
}

/// Radio buttons side by side; gives the place of the one taken. For dialogs: unlike a menu and segments they leave Return to
/// the strong button.
pub fn radios(ui: &mut Ui, name: &str, now: usize, choices: &[&str]) -> Option<usize> {
    let group = RadioGroup::new(name.to_owned(), Bind::given(now)).show(ui, |ui, _| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::M;
            for (at, choice) in choices.iter().enumerate() {
                Radio::new(at).label((*choice).to_owned()).id_salt((*choice).to_owned()).show(ui);
            }
        });
    });
    group.output.value().copied().filter(|at| *at != now)
}

/// The field with its menu; gives the place of the one taken. `paint` draws the picture before the name of a row.
pub fn choose(
    ui: &mut Ui,
    name: &str,
    now: usize,
    rows: &[Row],
    enabled: bool,
    width: f32,
    paint: Option<&dyn Fn(&Painter, usize, Rect)>,
) -> Option<usize> {
    let entries: Vec<Entry<usize>> = rows.iter().enumerate().map(|(at, row)| Entry::new(at, row.name.clone()).enabled(!row.gray)).collect();
    let mut select = Select::new(name.to_owned(), Bind::given(now), &entries)
        .enabled(enabled)
        .sizing(Sizing::FillWidth)
        .tooltip(name.to_owned())
        .id_salt(name.to_owned())
        .decorate(|at: &usize, line| match rows.get(*at).filter(|row| !row.key.is_empty()) {
            Some(row) => line.detail(row.key.clone()).detail_after(),
            None => line,
        });
    if let Some(paint) = paint {
        select = select.picture(move |at: &usize, cx, rect| paint(&cx.painter, *at, rect));
    }
    room(ui, width, size::CONTROL, |ui| select.show(ui)).events.committed().copied()
}
