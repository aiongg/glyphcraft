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
    radios_but(ui, name, now, choices, &[])
}

/// [`radios`] where those at the places `gray` can't be taken now.
pub fn radios_but(ui: &mut Ui, name: &str, now: usize, choices: &[&str], gray: &[usize]) -> Option<usize> {
    let group = RadioGroup::new(name.to_owned(), Bind::given(now)).show(ui, |ui, _| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::M;
            for (at, choice) in choices.iter().enumerate() {
                Radio::new(at).label((*choice).to_owned()).id_salt((*choice).to_owned()).enabled(!gray.contains(&at)).show(ui);
            }
        });
    });
    group.output.value().copied().filter(|at| *at != now)
}

/// A menu of names that shows all of them for which there is room; gives the place of the one taken. For a small dialog, where
/// the menus of `controls::pick` show two or three.
pub fn menu(ui: &mut Ui, name: &str, now: usize, names: &[String], width: f32) -> Option<usize> {
    let entries: Vec<Entry<usize>> = names.iter().enumerate().map(|(at, name)| Entry::new(at, name.clone())).collect();
    let select = Select::new(name.to_owned(), Bind::given(now), &entries).lists_every_option().sizing(Sizing::FillWidth).id_salt(name.to_owned());
    room(ui, width, size::CONTROL, |ui| select.show(ui)).events.committed().copied()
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
