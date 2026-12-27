//! 22.1 Font Info, and its dialogs (23.4): everything about the whole font. A file or a folder for each page.
//!
//! A value counts as soon as it is entered, and Undo takes it back; the window has no OK.
#![forbid(unsafe_code)]

mod add_instances;
mod axis_mappings;
mod carry;
mod code;
mod entries;
mod exports;
mod features;
mod filters;
mod find;
mod font;
mod languages;
mod masters;
mod notes;
mod other_glyphs;
mod scale;
mod sheet;
mod sync_metrics;
mod take_in;

use craft::ui::choice::Segmented;
use craft::ui::contract::{Bind, Entry, Props as _, Show as _};
use egui::{ScrollArea, vec2};
use glyphcraft_kit::{Cx, Look, Part, PartDef, Ui, gap, list, size};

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
    PartDef::new("23.4.7", || Box::<features::ReplaceCode>::default()),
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
            3 => self.features.show(ui, cx, &self.hand),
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
        let pages: Vec<Entry<usize>> = PAGES.iter().enumerate().filter_map(|(at, id)| Some(Entry::new(at, list::entry(id)?.name.clone()))).collect();
        let mut chosen = None;
        ui.vertical_centered(|ui| {
            chosen = Segmented::new("Pages", Bind::given(self.page), &pages).id_salt("pages").show(ui).events.committed().copied();
        });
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

fn scrolled(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().auto_shrink(false).show(ui, add);
}
