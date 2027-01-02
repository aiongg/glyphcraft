//! 22.1 Font Info, and its dialogs (23.4): everything about the whole font. A file or a folder for each page.
//!
//! A value counts as soon as it is entered, and Undo takes it back; the window has no OK.
#![forbid(unsafe_code)]

mod add_instances;
mod axes;
mod axis_mappings;
mod carry;
mod character_list;
mod code;
mod colors;
mod entries;
mod examples;
mod exports;
mod features;
mod filters;
mod find;
mod font;
mod forms;
mod generate;
mod languages;
mod master_parts;
mod masters;
mod name_particles;
mod names;
mod notes;
mod other_glyphs;
mod page;
mod palettes;
mod parameters;
mod peek;
mod regional;
mod scale;
mod sheet;
mod sift;
mod square_part;
mod style_letters;
mod style_page;
mod suggest;
mod sync_metrics;
mod take_in;
mod values;
mod variable_page;

use egui::{Align, Id, Layout, Rect, ScrollArea, UiBuilder, pos2, vec2};
use glyphcraft_kit::{Cx, Look, Part, PartDef, Ui, Way, gap, list, size, told, way};
use glyphcraft_widgets::blocks::PageMenu;
use glyphcraft_widgets::code_place::{take_code_place, take_exports, take_letter, take_master, take_metrics, take_name, take_names};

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
    PartDef::new("23.4.9", || Box::<name_particles::NameParticles>::default()),
    PartDef::new("23.4.10", || Box::<axes::RemoveLast>::default()),
    PartDef::new("23.5.2", || Box::<generate::Generate>::default()),
    PartDef::new("23.4.7", || Box::<features::ReplaceCode>::default()),
];

/// The pages by their numbers, with the icon of each in the menu.
const PAGES: &[(&str, &str)] = &[
    ("22.1.1", "tool-type"),
    ("22.1.6", "axis"),
    ("22.1.7", "settings"),
    ("22.1.2", "weights"),
    ("22.1.3", "export"),
    ("22.1.4", "ligature"),
    ("22.1.5", "tool-note"),
];
const FONT: usize = 0;
const AXES: usize = 1;
const PARAMETERS: usize = 2;
const MASTERS: usize = 3;
const EXPORTS: usize = 4;
const FEATURES: usize = 5;

/// The menu of pages, wide and with icons only, and the window width under which it has only those.
const MENU: f32 = 146.0;
const MENU_ICONS: f32 = 46.0;
const NARROW: f32 = 760.0;

struct FontInfo {
    /// The font the pages remember something of.
    of: Option<u64>,
    page: usize,
    /// The page chosen in the menu, which shows from the next frame.
    going: Option<usize>,
    hand: Hand,
    /// What stands at the foot, and the font as it was when it came: it goes with the next change.
    told: (String, u64),
    font: font::Font,
    parameters: parameters::Parameters,
    masters: masters::Masters,
    exports: exports::Exports,
    features: features::Features,
    notes: notes::Notes,
}

/// Where the page that was used last is kept, for when the window opens again.
fn used() -> Id {
    Id::unique("glyphcraft.fontInfoPage")
}

impl FontInfo {
    fn new() -> FontInfo {
        FontInfo {
            of: None,
            page: FONT,
            going: None,
            hand: Hand::default(),
            told: (String::new(), 0),
            font: font::Font::new(),
            parameters: parameters::Parameters::new(),
            masters: masters::Masters::new(),
            exports: exports::Exports::new(),
            features: features::Features::new(),
            notes: notes::Notes::default(),
        }
    }

    /// Gives the font what the pages still hold.
    fn save(&mut self, cx: &Cx<'_>) {
        self.features.save(cx, &self.hand);
        self.notes.save(cx, &self.hand);
    }

    fn page(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        match self.page {
            FONT => scrolled(ui, |ui| self.font.show(ui, cx, &self.hand)),
            AXES => scrolled(ui, |ui| axes::show(ui, cx, &self.hand)),
            PARAMETERS => scrolled(ui, |ui| self.parameters.show(ui, cx, &self.hand)),
            MASTERS => self.masters.show(ui, cx, &self.hand),
            EXPORTS => self.exports.show(ui, cx, &self.hand),
            FEATURES => self.features.show(ui, cx, &self.hand),
            _ => self.notes.show(ui, cx, &self.hand),
        }
    }

    /// The menu at the start, on the ground of the window's frame and out to its edges; gives the rest of the window.
    fn menu(&mut self, ui: &mut Ui) -> Rect {
        let all = ui.available_rect_before_wrap();
        let whole = all.expand(gap::m());
        let width = if whole.width() < NARROW { MENU_ICONS } else { MENU };
        let menu = Rect::from_min_size(whole.min, vec2(width, whole.height()));
        let way = Way::of(whole);
        let look = Look::of(ui);
        ui.painter().rect_filled(way.rect(menu), 0.0, look.frame);
        ui.painter().vline(way.x(menu.right() - 0.5), menu.y_range(), look.rule());
        let names: Vec<(&str, &str)> = PAGES.iter().filter_map(|(id, icon)| Some((list::entry(id)?.name.as_str(), *icon))).collect();
        let inside = menu.shrink2(vec2(gap::s(), gap::m()));
        let mut side = ui.new_child(UiBuilder::new().id_salt("menu").max_rect(way.rect(inside)));
        side.spacing_mut().item_spacing.y = 0.0;
        if let Some(page) = (PageMenu { pages: &names }).show(&mut side, self.page) {
            // Next frame: the fields of the page that goes are drawn once more, without the keys.
            self.going = Some(page);
            ui.ctx().request_repaint();
        }
        way.rect(Rect::from_min_max(pos2(menu.right(), all.top()), all.max))
    }
}

/// The room for what is said at the foot; more of it scrolls.
const MOST_SAID: f32 = 80.0;

impl Part for FontInfo {
    fn held_texts(&self) -> Vec<String> {
        let held =
            [(self.features.is_typing(), "feature code"), (self.notes.is_typing(), "the note"), (self.exports.is_typing(), "a field in Exports")];
        held.into_iter().filter(|(typing, _)| *typing).map(|(_, name)| name.to_owned()).collect()
    }

    fn closed(&mut self, cx: &Cx<'_>) {
        self.save(cx);
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            let page = ui.data(|data| data.get_temp::<usize>(used())).unwrap_or(self.page);
            *self = FontInfo { of: Some(doc.id), page, ..FontInfo::new() };
        }
        if let Some(place) = take_code_place(ui, doc.id) {
            self.features.save(cx, &self.hand);
            self.features.go_to(&doc.font.features, &place);
            self.page = FEATURES;
        }
        if let Some(letter) = take_letter(doc.id) {
            self.features.save(cx, &self.hand);
            self.features.show_languages(letter);
            self.page = FEATURES;
        }
        if let Some(master) = take_master(ui, doc.id) {
            self.features.save(cx, &self.hand);
            self.masters.choose(master);
            self.page = MASTERS;
        }
        if let Some(master) = take_metrics(ui, doc.id) {
            self.features.save(cx, &self.hand);
            if let Some(master) = master {
                self.masters.choose(master);
            }
            self.masters.show_metrics();
            self.page = MASTERS;
        }
        if take_names(ui, doc.id) {
            self.features.save(cx, &self.hand);
            self.page = FONT;
        }
        if let Some(key) = take_name(ui, doc.id) {
            self.font.want(key);
        }
        if take_exports(ui, doc.id) {
            self.features.save(cx, &self.hand);
            self.page = EXPORTS;
        }
        if let Some(page) = self.going.take() {
            self.save(cx);
            self.page = page;
            self.hand.clear();
        }
        let rest = self.menu(ui);
        ui.data_mut(|data| data.insert_temp(used(), self.page));
        // The new pages have more room around them than those with a list of their own.
        let around = if self.page <= PARAMETERS { vec2(page::AROUND - gap::m(), page::AROUND - gap::m()) } else { vec2(0.0, 0.0) };
        let content = Rect::from_min_max(rest.min + vec2(gap::m(), 0.0) + around, rest.max - around);
        let page = UiBuilder::new().id_salt("content").max_rect(Way::of(rest).rect(content)).layout(way::layout(Layout::top_down(Align::Min)));
        let mut ui = ui.new_child(page);
        let ui = &mut ui;
        let mut said = self.hand.said();
        if said.words != self.told.0 {
            self.told = (said.words.clone(), doc.revision);
        } else if !said.words.is_empty() && self.told.1 != doc.revision {
            self.hand.clear();
            said = self.hand.said();
        }
        let ink = if said.done { Look::of(ui).warn } else { Look::of(ui).bad };
        let foot = (!said.words.is_empty()).then(|| egui::RichText::new(told(&said.words)).size(size::WORDS).color(ink));
        let below = foot.clone().map_or(0.0, |foot| {
            let lines = egui::WidgetText::from(foot).into_galley(ui, Some(egui::TextWrapMode::Wrap), ui.available_width(), egui::TextStyle::Body);
            lines.size().y.min(MOST_SAID) + gap::s()
        });
        let height = (ui.available_height() - below).max(0.0);
        // Fields of two fonts are never the same field.
        ui.push_id(doc.id, |ui| {
            ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                ui.set_min_height(height);
                ui.push_id(self.page, |ui| self.page(ui, cx));
            });
        });
        if let Some(foot) = foot {
            ScrollArea::vertical().id_salt("said").max_height(MOST_SAID).show(ui, |ui| ui.add(egui::Label::new(foot).wrap()));
        }
    }
}

fn scrolled(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().auto_shrink(false).show(ui, add);
}
