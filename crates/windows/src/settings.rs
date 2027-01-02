//! 22.2.2 Settings: for the app on this computer. A choice counts as soon as it is made. The pages stand at the left, each
//! with its icon.

mod agents;
mod appearance;
mod colors;
mod files;
mod sample;
mod shortcuts;
mod themes;
mod updates;

use egui::{Align, Layout, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::words;
use glyphcraft_kit::part::take_all_keys;
use glyphcraft_kit::{Cx, Label, Look, Part, Room, Value, Way, gap, icons, json, plain, size, t, way};
use glyphcraft_widgets::{Asked, asked};

use crate::sample_texts::SampleTexts;

/// The pages by name and icon.
const PAGES: [(&str, &str); 8] = [
    ("Appearance", "display"),
    ("Themes", "color-layer"),
    ("Colors", "color-layer"),
    ("Shortcuts", "keyboard"),
    ("Sample Texts", "tool-type"),
    ("Files", "folder"),
    ("AI Agents", "code"),
    ("Updates", "refresh"),
];
/// Another part asks for a page by putting its name under this key of egui's memory before it opens the window.
const PAGE: &str = "22.2.2.page";
/// The list of pages, and one of its rows.
const NAV: f32 = 164.0;
const NAV_ROW: f32 = 30.0;
/// The distance of a page's content from its edges.
const ACROSS: f32 = 22.0;
const DOWN: f32 = 18.0;
/// The column of the names before the controls.
const NAMES: f32 = 124.0;

#[derive(Default)]
pub struct Settings {
    page: usize,
    values: Asked,
    colors: colors::Colors,
    shortcuts: shortcuts::Shortcuts,
    samples: SampleTexts,
    check: updates::Check,
}

impl Part for Settings {
    fn room(&self) -> Room {
        Room::Size([920.0, 580.0])
    }

    fn escape(&mut self) -> bool {
        self.shortcuts.escape() || self.samples.escape()
    }

    fn closed(&mut self, _cx: &Cx<'_>) {
        self.shortcuts.leave();
        self.samples.closed();
        self.check.leave();
        take_all_keys(false);
    }

    fn has_step(&self, back: bool, _cx: &Cx<'_>) -> bool {
        self.page == 4 && self.samples.has_step(back)
    }

    fn step(&mut self, back: bool, cx: &Cx<'_>) {
        self.samples.step(back, cx);
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Some(page) = ui.data_mut(|data| data.remove_temp::<String>(egui::Id::unique(PAGE)))
            && let Some(at) = PAGES.iter().position(|(name, _)| *name == page)
        {
            self.page = at;
        }
        let room = ui.available_rect_before_wrap();
        ui.allocate_exact_size(room.size(), Sense::hover());
        let all = room.expand(gap::m());
        let way = Way::of(all);
        let nav = way.rect(Rect::from_min_size(all.min, vec2(NAV, all.height())));
        let main = way.rect(Rect::from_min_max(pos2(all.left() + NAV, all.top()), all.max));
        self.nav(ui, nav);
        let inside = match self.page {
            4 => main,
            _ => main.shrink2(vec2(ACROSS, DOWN)),
        };
        let mut page = ui.new_child(UiBuilder::new().max_rect(inside).id_salt(("page", self.page)).layout(way::layout(Layout::top_down(Align::Min))));
        page.set_clip_rect(main.intersect(ui.clip_rect()));
        match self.page {
            0 => {
                if let Some(all) = self.all(&page, cx) {
                    self.colors.follow(&page);
                    appearance::show(&mut page, cx, &all, &mut self.colors);
                }
            }
            1 => themes::show(&mut page),
            2 => {
                if let Some(all) = self.all(&page, cx) {
                    self.colors.follow(&page);
                    self.colors.show(&mut page, cx, &all);
                }
            }
            3 => self.shortcuts.show(&mut page, cx),
            4 => self.samples.show(&mut page, cx),
            5 => {
                if let Some(all) = self.all(&page, cx) {
                    files::show(&mut page, cx, &all);
                }
            }
            6 => agents::show(&mut page, cx),
            _ => {
                if let Some(all) = self.all(&page, cx) {
                    updates::show(&mut page, cx, &all, &mut self.check);
                }
            }
        }
        self.shortcuts.ask(ui, cx);
        take_all_keys(self.shortcuts.recording());
    }
}

impl Settings {
    /// Every setting with its value.
    fn all(&self, ui: &Ui, cx: &Cx<'_>) -> Option<Vec<Value>> {
        let answer = self.values.get_of_app(ui, cx, "settings.schema", &json!({}))?;
        Some(answer.get("settings").and_then(Value::as_array)?.clone())
    }

    fn nav(&mut self, ui: &mut Ui, rect: Rect) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.band);
        let way = Way::of(rect);
        ui.painter().vline(way.x(rect.right() - 0.5), rect.y_range(), look.rule());
        let mut top = rect.top() + gap::m();
        for (at, (name, icon)) in PAGES.iter().enumerate() {
            let row = Rect::from_min_size(pos2(rect.left() + gap::s(), top), vec2(rect.width() - 2.0 * gap::s(), size::row(NAV_ROW)));
            top = row.bottom() + 2.0;
            let on = at == self.page;
            let response = ui.interact(row, ui.scope_id().with(("settings page", at)), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, t(name)));
            if on {
                ui.painter().rect_filled(row, size::RADIUS, look.chosen);
            } else if response.hovered() {
                ui.painter().rect_filled(row, size::RADIUS, look.hover);
            }
            let mark = pos2(row.left() + gap::s() + size::ICON / 2.0, row.center().y);
            icons::paint(ui.painter(), way.pos(mark), icon, size::ICON, if on { look.text } else { look.icon });
            let room = Rect::from_min_max(pos2(mark.x + size::ICON / 2.0 + gap::s(), row.top()), row.max);
            words(ui, way.rect(room), *name, look.text);
            if response.clicked() && !on {
                self.page = at;
                self.shortcuts.leave();
                self.samples.leave();
                self.check.leave();
                self.colors.leave();
            }
        }
    }
}

/// A row of a page: its name at the start, the controls after it.
fn row<'l, R>(ui: &mut Ui, name: impl Into<Label<'l>>, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let name = name.into();
    let row = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(row, way::from_start(Align::Center), |ui| {
        ui.set_min_height(height);
        let (rect, _) = ui.allocate_exact_size(vec2(NAMES, height), Sense::hover());
        if !name.is_empty() {
            words(ui, rect, name, Look::of(ui).text);
        }
        add(ui)
    })
    .inner
}

/// The setting `id` among all.
fn setting<'a>(all: &'a [Value], id: &str) -> Option<&'a Value> {
    all.iter().find(|one| text(one, "id") == id)
}

/// A line across a page.
fn line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), gap::s()), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Look::of(ui).rule());
}

/// A box to tick for a setting that is on or off.
fn switch<'l>(ui: &mut Ui, cx: &Cx<'_>, all: &[Value], label: impl Into<Label<'l>>, id: &'static str) {
    let on = setting(all, id).and_then(|one| one.get("value")).and_then(Value::as_bool).unwrap_or(false);
    if let Some(on) = glyphcraft_kit::controls::check(ui, label, on) {
        set(cx, id, json!(on));
    }
}

fn set(cx: &Cx<'_>, id: impl Into<String>, value: Value) {
    let id: String = id.into();
    cx.work(move |session, _, _| {
        let refused = session.execute("settings.set", &json!({ "id": id, "value": value })).err();
        asked::settings_changed();
        refused.map(|e| plain(&e))
    });
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}
