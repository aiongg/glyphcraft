//! 22.1 Font Info, and its dialogs (23.4): everything about the whole font. A file or a folder for each page.
//!
//! A value counts as soon as it is entered, and Undo takes it back; the window has no OK.
#![forbid(unsafe_code)]

mod add_instances;
mod axis_mappings;
mod entries;
mod exports;
mod filters;
mod font;
mod languages;
mod masters;
mod notes;
mod sheet;
mod sync_metrics;

use craft::ui::choice::Segmented;
use craft::ui::contract::{Bind, Entry, Props as _, Show as _};
use egui::{ScrollArea, Sense, vec2};
use glyphcraft_kit::controls::words;
use glyphcraft_kit::{Cx, Look, Part, PartDef, Ui, gap, list, size, skeleton};

use sheet::Hand;

/// The window and its dialogs, by their numbers. One that is missing here shows the names of its rows.
pub const PARTS: &[PartDef] = &[
    PartDef::new("22.1", || Box::new(FontInfo::new())),
    PartDef::new("23.4.1", || Box::<axis_mappings::AxisMappings>::default()),
    PartDef::new("23.4.2", || Box::<add_instances::AddInstances>::default()),
    PartDef::new("23.4.5", || Box::<sync_metrics::SyncMetrics>::default()),
];

/// The pages by their numbers.
const PAGES: &[&str] = &["22.1.1", "22.1.2", "22.1.3", "22.1.4", "22.1.5"];

struct FontInfo {
    /// The font the pages remember something of.
    of: Option<u64>,
    page: usize,
    hand: Hand,
    font: font::Font,
    masters: masters::Masters,
    exports: exports::Exports,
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
            notes: notes::Notes::default(),
        }
    }

    fn page(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        match self.page {
            0 => scrolled(ui, |ui| self.font.show(ui, cx, &self.hand)),
            1 => self.masters.show(ui, cx, &self.hand),
            2 => self.exports.show(ui, cx, &self.hand),
            4 => self.notes.show(ui, cx, &self.hand),
            at => {
                if let Some(entry) = PAGES.get(at).and_then(|id| list::entry(id)) {
                    scrolled(ui, |ui| skeleton::show(ui, entry));
                }
            }
        }
    }
}

impl Part for FontInfo {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = FontInfo { of: Some(doc.id), page: self.page, ..FontInfo::new() };
        }
        let pages: Vec<Entry<usize>> = PAGES.iter().enumerate().filter_map(|(at, id)| Some(Entry::new(at, list::entry(id)?.name.clone()))).collect();
        let mut chosen = None;
        ui.vertical_centered(|ui| {
            chosen = Segmented::new("Pages", Bind::given(self.page), &pages).id_salt("pages").show(ui).events.committed().copied();
        });
        ui.add_space(gap::S);
        let said = self.hand.said();
        let foot = if said.is_empty() { 0.0 } else { size::CONTROL + gap::XS };
        let height = (ui.available_height() - foot).max(0.0);
        // Fields of two fonts are never the same field.
        ui.push_id(doc.id, |ui| {
            ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                ui.set_min_height(height);
                ui.push_id(self.page, |ui| self.page(ui, cx));
            });
        });
        if !said.is_empty() {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
            words(ui, place, &said, Look::of(ui).bad);
        }
        if let Some(page) = chosen {
            self.page = page;
            self.hand.clear();
        }
    }
}

fn scrolled(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().auto_shrink(false).show(ui, add);
}
