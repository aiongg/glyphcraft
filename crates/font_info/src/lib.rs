//! 22.1 Font Info, and its dialogs (23.4): everything about the whole font. A file or a folder for each page.
//!
//! A value counts as soon as it is entered, and Undo takes it back; the window has no OK.
#![forbid(unsafe_code)]

mod add_instances;
mod axis_mappings;
mod carry;
mod code;
mod colors;
mod dimensions;
mod entries;
mod exports;
mod features;
mod filters;
mod find;
mod font;
mod forms;
mod generate;
mod languages;
mod masters;
mod names;
mod notes;
mod other_glyphs;
mod palettes;
mod peek;
mod regional;
mod scale;
mod sheet;
mod sift;
mod sync_metrics;
mod take_in;
mod values;

use egui::{Align2, FontId, ScrollArea, Sense, vec2};
use glyphcraft_kit::{Cx, Look, Part, PartDef, Ui, gap, list, size};
use glyphcraft_widgets::code_place::{take_code_place, take_letter, take_master};

use sheet::Hand;

/// The window and its dialogs, by their numbers. One that is missing here shows the names of its rows.
pub const PARTS: &[PartDef] = &[
    PartDef::new("22.1", || Box::new(FontInfo::new())),
    PartDef::new("23.4.1", || Box::<axis_mappings::AxisMappings>::default()),
    PartDef::new("23.4.2", || Box::<add_instances::AddInstances>::default()),
    PartDef::new("23.4.3", || Box::<other_glyphs::OtherGlyphs>::default()),
    PartDef::new("23.4.4", || Box::<scale::Scale>::default()),
    PartDef::new("23.4.5", || Box::<sync_metrics::SyncMetrics>::default()),
    PartDef::new("23.4.6", || Box::<take_in::AlreadyThere>::default()),
    PartDef::new("23.4.8", || Box::<take_in::InCode>::default()),
    PartDef::new("23.5.2", || Box::<generate::Generate>::default()),
    PartDef::new("23.4.7", || Box::<features::ReplaceCode>::default()),
];

/// The pages by their numbers.
const PAGES: &[&str] = &["22.1.1", "22.1.2", "22.1.3", "22.1.4", "22.1.5"];
const MASTERS: usize = 1;
const FEATURES: usize = 3;

struct FontInfo {
    /// The font the pages remember something of.
    of: Option<u64>,
    page: usize,
    hand: Hand,
    font: font::Font,
    masters: masters::Masters,
    exports: exports::Exports,
    features: features::Features,
    notes: notes::Notes,
}

impl FontInfo {
    fn new() -> FontInfo {
        FontInfo {
            of: None,
            page: 0,
            hand: Hand::default(),
            font: font::Font::new(),
            masters: masters::Masters::new(),
            exports: exports::Exports::new(),
            features: features::Features::new(),
            notes: notes::Notes::default(),
        }
    }

    fn page(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        match self.page {
            0 => scrolled(ui, |ui| self.font.show(ui, cx, &self.hand)),
            1 => self.masters.show(ui, cx, &self.hand),
            2 => self.exports.show(ui, cx, &self.hand),
            FEATURES => self.features.show(ui, cx, &self.hand),
            _ => self.notes.show(ui, cx, &self.hand),
        }
    }
}

/// The room for what is said at the foot; more of it scrolls.
const MOST_SAID: f32 = 80.0;

impl Part for FontInfo {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = FontInfo { of: Some(doc.id), page: self.page, ..FontInfo::new() };
        }
        if let Some(place) = take_code_place(ui, doc.id) {
            self.features.save(cx, &self.hand);
            self.features.go_to(&doc.font.features, &place);
            self.page = FEATURES;
        }
        if let Some(letter) = take_letter(ui, doc.id) {
            self.features.save(cx, &self.hand);
            self.features.show_languages(letter);
            self.page = FEATURES;
        }
        if let Some(master) = take_master(ui, doc.id) {
            self.features.save(cx, &self.hand);
            self.masters.choose(master);
            self.page = MASTERS;
        }
        let chosen = tabs(ui, self.page);
        ui.add_space(gap::S);
        let said = self.hand.said();
        let ink = if said.done { Look::of(ui).warn } else { Look::of(ui).bad };
        let foot = egui::WidgetText::from(egui::RichText::new(&said.words).size(size::WORDS).color(ink));
        let foot =
            (!said.words.is_empty()).then(|| foot.into_galley(ui, Some(egui::TextWrapMode::Wrap), ui.available_width(), egui::TextStyle::Body));
        let below = foot.as_ref().map_or(0.0, |foot| foot.size().y.min(MOST_SAID) + gap::S);
        let height = (ui.available_height() - below).max(0.0);
        // Fields of two fonts are never the same field.
        ui.push_id(doc.id, |ui| {
            ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                ui.set_min_height(height);
                ui.push_id(self.page, |ui| self.page(ui, cx));
            });
        });
        if let Some(foot) = foot {
            ScrollArea::vertical().id_salt("said").max_height(MOST_SAID).show(ui, |ui| ui.label(foot));
        }
        if let Some(page) = chosen {
            self.features.save(cx, &self.hand);
            self.page = page;
            self.hand.clear();
        }
    }
}

/// The names of the pages in the middle of the row, the chosen one pale blue. Gives the page that is pressed.
fn tabs(ui: &mut Ui, now: usize) -> Option<usize> {
    let look = Look::of(ui);
    let font = FontId::proportional(size::WORDS);
    let names: Vec<&str> = PAGES.iter().filter_map(|id| Some(list::entry(id)?.name.as_str())).collect();
    let widths: Vec<f32> =
        names.iter().map(|name| ui.painter().layout_no_wrap((*name).to_owned(), font.clone(), look.text).size().x.ceil() + 2.0 * gap::M).collect();
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
    let all = widths.iter().sum::<f32>() + gap::XS * widths.len().saturating_sub(1) as f32;
    let mut left = (row.center().x - all / 2.0).round();
    let mut pressed = None;
    for (at, (name, width)) in names.iter().zip(widths).enumerate() {
        let place = egui::Rect::from_min_size(egui::pos2(left, row.top()), vec2(width, size::CONTROL));
        left += width + gap::XS;
        let tab = ui.interact(place, ui.scope_id().with(("page", at)), Sense::click());
        tab.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, at == now, *name));
        let (ground, ink) = match at == now {
            true => (look.soft, look.hold),
            false if tab.hovered() || tab.has_focus() => (look.hover, look.text),
            false => (egui::Color32::TRANSPARENT, look.text),
        };
        ui.painter().rect_filled(place, size::RADIUS, ground);
        ui.painter().text(place.center(), Align2::CENTER_CENTER, *name, font.clone(), ink);
        if tab.clicked() {
            pressed = Some(at);
        }
    }
    pressed
}

fn scrolled(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().auto_shrink(false).show(ui, add);
}
