//! Choices of which one counts: a menu, for the masters with their small letters or the modes of a field, and buttons side by
//! side.

use craft::ui::choice::{Radio, RadioGroup};
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::list::ThumbSize;
use craft::ui::pickers::Select;
use egui::{Painter, Rect, Sense, Ui};
use glyphcraft_kit::tongue::{Label, told};
use glyphcraft_kit::{Look, gap, icons, size, way};

use crate::fields::room;

/// One choice.
#[derive(Clone, Debug, Default)]
pub struct Row {
    /// As it shows, in the language of the window.
    pub name: String,
    /// What stands behind the name, pale: its key.
    pub key: String,
    /// It can't be taken now.
    pub gray: bool,
}

/// Radio buttons side by side; gives the place of the one taken. For dialogs: unlike a menu and segments they leave Return to
/// the strong button.
pub fn radios<'l, 'a>(ui: &mut Ui, name: impl Into<Label<'l>>, now: usize, choices: &[impl Clone + Into<Label<'a>>]) -> Option<usize> {
    radios_but(ui, name, now, choices, &[])
}

/// [`radios`] where those at the places `gray` can't be taken now.
pub fn radios_but<'l, 'a>(
    ui: &mut Ui,
    name: impl Into<Label<'l>>,
    now: usize,
    choices: &[impl Clone + Into<Label<'a>>],
    gray: &[usize],
) -> Option<usize> {
    group(ui, name, now, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::m();
            all_of(ui, choices, gray);
        });
    })
}

/// [`radios_below`] with the picture of a choice after its words; `""` for none.
pub fn radios_signed<'l, 'a>(
    ui: &mut Ui,
    name: impl Into<Label<'l>>,
    now: usize,
    choices: &[impl Clone + Into<Label<'a>>],
    signs: &[&str],
) -> Option<usize> {
    group(ui, name, now, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (at, choice) in choices.iter().enumerate() {
                let line = egui::vec2(ui.available_width(), size::control());
                ui.allocate_ui_with_layout(line, way::from_start(egui::Align::Center), |ui| {
                    ui.set_min_height(size::control());
                    radio(ui, at, choice, &[]);
                    symbol(ui, signs.get(at).copied().unwrap_or_default());
                });
            }
        });
    })
}

/// A picture beside the words of a choice; they say what it is, so it has no name of its own. Nothing for `""`.
pub fn symbol(ui: &mut Ui, icon: &str) {
    if icon.is_empty() {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size::ICON, size::control()), Sense::hover());
    icons::paint(ui.painter(), rect.center(), icon, size::ICON, Look::of(ui).quiet);
}

/// [`radios_but`] with each choice on a line of its own, [`size::control()`] high: for long names.
pub fn radios_below<'l, 'a>(
    ui: &mut Ui,
    name: impl Into<Label<'l>>,
    now: usize,
    choices: &[impl Clone + Into<Label<'a>>],
    gray: &[usize],
) -> Option<usize> {
    group(ui, name, now, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (at, choice) in choices.iter().enumerate() {
                let line = egui::vec2(ui.available_width(), size::control());
                ui.allocate_ui_with_layout(line, way::from_start(egui::Align::Center), |ui| {
                    ui.set_min_height(size::control());
                    radio(ui, at, choice, gray);
                });
            }
        });
    })
}

/// [`radios_below`] where the choice at `gray.0` can't be taken now, with why, in English, as its hint.
pub fn radios_gray<'l, 'a>(
    ui: &mut Ui,
    name: impl Into<Label<'l>>,
    now: usize,
    choices: &[impl Clone + Into<Label<'a>>],
    gray: Option<(usize, &str)>,
) -> Option<usize> {
    group(ui, name, now, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (at, choice) in choices.iter().enumerate() {
                let line = egui::vec2(ui.available_width(), size::control());
                ui.allocate_ui_with_layout(line, way::from_start(egui::Align::Center), |ui| {
                    ui.set_min_height(size::control());
                    let why = gray.filter(|(place, _)| *place == at);
                    let taken = why.iter().map(|(place, _)| *place).collect::<Vec<_>>();
                    let shown = ui.scope(|ui| radio(ui, at, choice, &taken)).response;
                    if let Some((_, why)) = why {
                        shown.interact(Sense::hover()).on_hover_text(told(why));
                    }
                });
            }
        });
    })
}

fn group<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, now: usize, mut add: impl FnMut(&mut Ui)) -> Option<usize> {
    let group = RadioGroup::new(name.into().shown().to_owned(), Bind::given(now)).show(ui, |ui, _| add(ui));
    group.output.value().copied().filter(|at| *at != now)
}

fn all_of<'a>(ui: &mut Ui, choices: &[impl Clone + Into<Label<'a>>], gray: &[usize]) {
    for (at, choice) in choices.iter().enumerate() {
        radio(ui, at, choice, gray);
    }
}

fn radio<'a>(ui: &mut Ui, at: usize, choice: &(impl Clone + Into<Label<'a>>), gray: &[usize]) {
    let choice = choice.clone().into();
    Radio::new(at).label(choice.shown().to_owned()).id_salt(choice.english().to_owned()).enabled(!gray.contains(&at)).show(ui);
}

/// A menu of names that shows all of them for which there is room; gives the place of the one taken. For a small dialog, where
/// the menus of `controls::pick` show two or three. Return on the closed menu is the dialog's.
pub fn menu<'l, 'a>(ui: &mut Ui, name: impl Into<Label<'l>>, now: usize, names: &[impl Clone + Into<Label<'a>>], width: f32) -> Option<usize> {
    let name = name.into();
    let entries: Vec<Entry<usize>> = names.iter().enumerate().map(|(at, name)| Entry::new(at, name.clone().into().shown().to_owned())).collect();
    let select = Select::new(name.shown().to_owned(), Bind::given(now), &entries)
        .lists_every_option()
        .enter_submits(true)
        .sizing(Sizing::FillWidth)
        .id_salt(name.english().to_owned());
    room(ui, width, size::control(), |ui| select.show(ui)).events.committed().copied()
}

/// The field with its menu; gives the place of the one taken. `paint` draws the picture before the name of a row.
pub fn choose<'l>(
    ui: &mut Ui,
    name: impl Into<Label<'l>>,
    now: usize,
    rows: &[Row],
    enabled: bool,
    width: f32,
    paint: Option<&dyn Fn(&Painter, usize, Rect)>,
) -> Option<usize> {
    field(ui, &name.into(), now, rows, enabled, width, paint, true)
}

/// [`choose`] for color labels: `paint` draws a row's circle, which has no box around it.
pub fn choose_label<'l>(
    ui: &mut Ui,
    name: impl Into<Label<'l>>,
    now: usize,
    rows: &[Row],
    width: f32,
    paint: &dyn Fn(&Painter, usize, Rect),
) -> Option<usize> {
    field(ui, &name.into(), now, rows, true, width, Some(paint), false)
}

#[allow(clippy::too_many_arguments)]
fn field(
    ui: &mut Ui,
    name: &Label<'_>,
    now: usize,
    rows: &[Row],
    enabled: bool,
    width: f32,
    paint: Option<&dyn Fn(&Painter, usize, Rect)>,
    framed: bool,
) -> Option<usize> {
    let entries: Vec<Entry<usize>> = rows.iter().enumerate().map(|(at, row)| Entry::new(at, row.name.clone()).enabled(!row.gray)).collect();
    let mut select = Select::new(name.shown().to_owned(), Bind::given(now), &entries)
        .enabled(enabled)
        .enter_submits(true)
        .sizing(Sizing::FillWidth)
        .tooltip(name.shown().to_owned())
        .id_salt(name.english().to_owned())
        .decorate(move |at: &usize, line| {
            let line = match paint.filter(|_| !framed) {
                Some(paint) => {
                    let at = *at;
                    line.thumb_inked(ThumbSize::Small, move |cx, rect, _| {
                        paint(&cx.painter, at, rect);
                        false
                    })
                }
                None => line,
            };
            match rows.get(*at).filter(|row| !row.key.is_empty()) {
                Some(row) => line.detail(row.key.clone()).detail_after(),
                None => line,
            }
        });
    if rows.len() <= glyphcraft_kit::controls::SHORT {
        select = select.lists_every_option();
    }
    if let Some(paint) = paint {
        select = select.picture(move |at: &usize, cx, rect| paint(&cx.painter, *at, rect));
    }
    room(ui, width, size::control(), |ui| select.show(ui)).events.committed().copied()
}
