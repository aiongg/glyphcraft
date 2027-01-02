//! The left of the window Proof: the sheets as small pages, what the chosen one can show, and the foot.

use std::rc::Rc;

use craft::theme::Variant;
use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::text::TextField;
use egui::{Align, Color32, FontId, Layout, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{button, icon_toggle, pick};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::menu::{menu_letter, menu_line, menu_words};
use glyphcraft_kit::{Cx, Look, Value, Way, all_own, gap, json, own, size, t, told, way};
use glyphcraft_widgets::fields::page_height;
use glyphcraft_widgets::print::Print;
use kurbo::Shape as _;

use super::{ALL, BESIDE, LINE, LINE_SIZE, LINE_SIZES, Made, PAPERS, Proof, SELECTED, SHEETS, SIZES, TEXT, choose, keep, save};

/// A small page and the cell around it.
const PAGE: egui::Vec2 = egui::vec2(54.0, 70.0);
const CELL: f32 = 114.0;
const EDGE: f32 = 12.0;
const BETWEEN: f32 = 4.0;
const FOOT: f32 = 52.0;
/// The most letters of the text field.
const MOST: usize = 10_000;

impl Proof {
    /// `ready` are the pages that can be saved and printed.
    pub(super) fn left(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, styles: &[Value], ready: Option<&Made>) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.pane);
        let way = Way::of(rect);
        ui.painter().vline(way.x(rect.right() - 0.5), rect.y_range(), look.rule());
        let low = (rect.bottom() - size::row(FOOT)).max(rect.top());
        let above = way.rect(Rect::from_min_max(rect.min, pos2(rect.right() - 1.0, low)));
        let mut scrolled = ui.new_child(UiBuilder::new().max_rect(above).id_salt("choices"));
        ScrollArea::vertical().auto_shrink(false).max_height(above.height()).show(&mut scrolled, |ui| {
            self.sheets(ui, cx);
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().hline(line.x_range(), line.center().y, look.rule());
            ui.add_space(14.0);
            ui.horizontal_top(|ui| {
                ui.add_space(gap::l());
                let width = rect.width() - 2.0 * gap::l();
                ui.with_layout(way::layout(Layout::top_down(Align::Min)), |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    self.options(ui, cx, styles, width);
                });
            });
            ui.add_space(gap::m());
        });

        ui.painter().hline(rect.x_range(), low, look.rule());
        let foot = Rect::from_min_max(pos2(rect.left() + gap::l(), low), pos2(rect.right() - gap::l(), rect.bottom()));
        let mut foot = ui.new_child(UiBuilder::new().max_rect(foot).id_salt("foot").layout(way::from_end(Align::Center)));
        foot.spacing_mut().item_spacing.x = 10.0;
        let can = ready.is_some();
        if Button::new(t("Print…").to_owned()).variant(Variant::PRIMARY).enabled(can).show(&mut foot).clicked()
            && let Some(made) = ready
        {
            let family = cx.font().map(|font| font.family_name.clone()).unwrap_or_default();
            self.print = Some(Print::new(format!("{family} Proof"), made.pdf.to_vec()));
        }
        if Button::new(t("Save PDF…").to_owned()).enabled(can).show(&mut foot).clicked()
            && let Some(made) = ready
        {
            save(cx, Rc::clone(&self.said), (*made.asked).clone(), None);
        }
        let line = self.want.as_ref().and_then(|(want, ..)| want.line.clone());
        if let Some(line) = line
            && Button::new(t("Save SVG…").to_owned()).enabled(can).show(&mut foot).clicked()
            && let Some(made) = ready
        {
            save(cx, Rc::clone(&self.said), (*made.asked).clone(), Some(line));
        }
    }

    fn sheets(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let look = Look::of(ui);
        let rows = SHEETS.len().div_ceil(4);
        let wide = (ui.available_width() - 2.0 * EDGE - 3.0 * BETWEEN) / 4.0;
        let name_of = |ui: &Ui, name: &'static str, color: Color32| {
            let mut job = egui::text::LayoutJob::simple(t(name).to_owned(), FontId::proportional(size::WORDS), color, wide - 2.0);
            job.halign = Align::Center;
            for section in &mut job.sections {
                section.format.line_height = Some(13.0);
            }
            ui.painter().layout_job(job)
        };
        // Two lines fit; a name can take more in another language.
        let names_high = SHEETS.iter().map(|(name, _)| name_of(ui, name, look.text).size().y).fold(0.0, f32::max);
        let high = CELL.max(7.0 + PAGE.y + 5.0 + names_high + 4.0);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), EDGE + rows as f32 * (high + BETWEEN) + 6.0), Sense::hover());
        let (chosen, way) = (self.sheet.unwrap_or(ALL), Way::of(area));
        self.thumbs.read(cx);
        for (at, (name, _)) in SHEETS.iter().enumerate() {
            let corner = area.min + vec2(EDGE + (at % 4) as f32 * (wide + BETWEEN), EDGE + (at / 4) as f32 * (high + BETWEEN));
            let cell = way.rect(Rect::from_min_size(corner, vec2(wide, high)));
            let why = self.unavailable(cx, at);
            let response = ui.interact(cell, ui.scope_id().with(("sheet", at)), if why.is_none() { Sense::click() } else { Sense::hover() });
            response.widget_info(|| WidgetInfo::selected(Role::RadioButton, why.is_none(), at == chosen, t(name)));
            if at == chosen {
                ui.painter().rect_filled(cell, 7.0, look.chosen);
            } else if why.is_none() && response.hovered() {
                ui.painter().rect_filled(cell, 7.0, look.hover);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(cell, 7.0, Stroke::new(2.0, look.hold), StrokeKind::Inside);
            }
            let page = Rect::from_min_size(pos2(cell.center().x - PAGE.x / 2.0, cell.top() + 7.0), PAGE);
            self.thumbs.paint(ui, cx, at, page);
            if why.is_some() {
                ui.painter().rect_filled(page.expand(1.0), 0.0, look.pane.gamma_multiply(0.65));
            }
            let color = if why.is_some() { look.pale } else { look.text };
            let galley = name_of(ui, name, color);
            ui.painter().galley(pos2(cell.center().x, page.bottom() + 5.0), galley, color);
            if let Some(why) = why {
                response.on_hover_text(told(why));
            } else if response.clicked() && at != chosen {
                self.sheet = Some(at);
                self.family &= at == TEXT;
                keep(cx, json!({ "sheet": name }));
            }
        }
    }

    fn options(&mut self, ui: &mut Ui, cx: &Cx<'_>, styles: &[Value], width: f32) {
        let sheet = self.sheet.unwrap_or(ALL);
        if sheet != BESIDE && sheet != LINE {
            self.style_menu(ui, cx, styles, width);
        }
        if sheet == LINE {
            let sizes: Vec<String> = LINE_SIZES.iter().map(|size| format!("{size} pt")).collect();
            if let Some(at) = pick(ui, "Size", self.line_size.unwrap_or(LINE_SIZE), &all_own(&sizes), width) {
                self.line_size = Some(at);
            }
        }
        if sheet == BESIDE {
            if button(ui, "Choose Font…") {
                choose(cx, Rc::clone(&self.other));
            }
            let name = self.other.borrow().as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned());
            if let Some(name) = name {
                ui.add(egui::Label::new(egui::RichText::new(name).size(size::WORDS).color(Look::of(ui).text)).truncate());
            }
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::xs();
            let field = width - 2.0 * (size::control() + gap::xs()) - gap::xs();
            if let Some(at) = pick(ui, "Paper", self.paper, &PAPERS.map(|one| one.0), field) {
                self.paper = at;
                if let Some(paper) = PAPERS.get(at) {
                    keep(cx, json!({ "paper": paper.1 }));
                }
            }
            ui.add_space(gap::xs());
            if icon_toggle(ui, "page-upright", "Upright", !self.landscape) {
                self.landscape = false;
            }
            if icon_toggle(ui, "page-across", "Across", self.landscape) {
                self.landscape = true;
            }
        });
        self.switches(ui, cx, sheet);
        if sheet == SIZES
            && let Some(sizes) = self.sizes.as_mut()
        {
            let field = TextField::new(t("Sizes").to_owned(), Bind::bound(sizes)).sizing(Sizing::FillWidth).limit(400).id_salt("proof sizes");
            ui.allocate_ui_with_layout(vec2(width, size::control()), way::from_start(Align::Min), |ui| {
                ui.set_width(width);
                let field = field.show(ui).response.id;
                glyphcraft_kit::controls::holds_nothing(ui, field);
            });
        }
        if let Some(text) = Proof::words_of(sheet).and_then(|(at, _)| self.texts.get_mut(at)?.as_mut()) {
            let field = TextField::new(t("Text").to_owned(), Bind::bound(text))
                .sizing(Sizing::FillWidth)
                .limit(MOST)
                .lines(3)
                .max_lines(6)
                .id_salt("proof text");
            ui.allocate_ui_with_layout(vec2(width, page_height(3)), way::from_start(Align::Min), |ui| {
                ui.set_width(width);
                let field = field.show(ui).response.id;
                glyphcraft_kit::controls::holds_nothing(ui, field);
            });
        }
        let said = self.said.borrow().clone();
        if !said.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(told(&said)).size(size::WORDS).color(Look::of(ui).warn)).wrap());
        }
    }

    /// The icons that switch parts of the chosen sheet.
    fn switches(&mut self, ui: &mut Ui, cx: &Cx<'_>, sheet: usize) {
        // On a sheet of letters color does nothing for a font without it.
        let color = sheet != BESIDE && (sheet == ALL || sheet == SELECTED || self.colored(cx));
        if !color && ![ALL, SELECTED, LINE].contains(&sheet) {
            return;
        }
        let on = self.color(cx);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::xs();
            if sheet == SELECTED {
                let parts = &mut self.parts;
                for (icon, tip, on) in [
                    ("fill", "Filled", &mut parts.filled),
                    ("handle", "Nodes", &mut parts.nodes),
                    ("anchor", "Anchors", &mut parts.anchors),
                    ("heights", "Metrics", &mut parts.metrics),
                    ("tool-type", "Names", &mut parts.names),
                ] {
                    if icon_toggle(ui, icon, tip, *on) {
                        *on = !*on;
                    }
                }
            }
            if sheet == LINE {
                let parts = &mut self.line_parts;
                for (icon, tip, on) in
                    [("fill", "Filled", &mut parts.filled), ("handle", "Nodes", &mut parts.nodes), ("guide", "Guides", &mut parts.guides)]
                {
                    if icon_toggle(ui, icon, tip, *on) {
                        *on = !*on;
                    }
                }
            }
            if sheet == ALL {
                if icon_toggle(ui, "tool-type", "Names", !self.nameless) {
                    self.nameless = !self.nameless;
                }
                if icon_toggle(ui, "numbers", "Code Points", self.codes) {
                    self.codes = !self.codes;
                }
                if icon_toggle(ui, "advance", "Widths", self.widths) {
                    self.widths = !self.widths;
                }
            }
            if color && icon_toggle(ui, "palette", "Color", on) {
                self.color = Some(!on);
            }
        });
    }

    /// The master or style, with the letter n as it looks there before each name.
    fn style_menu(&mut self, ui: &mut Ui, cx: &Cx<'_>, styles: &[Value], width: f32) {
        let (Some(font), Some(doc)) = (cx.font(), cx.doc()) else { return };
        let n = font.encoded_glyph(u32::from('n')).map(|glyph| glyph.name.to_string());
        let mut letters: Vec<Option<std::sync::Arc<BezPath>>> = Vec::new();
        for style in styles {
            let Some(n) = n.as_deref() else {
                letters.push(None);
                continue;
            };
            let instance = style.get("index").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok());
            letters.push(match instance {
                Some(at) => {
                    let key = at.to_string();
                    if let Some(instance) = font.instances.get(at) {
                        let location: serde_json::Map<String, Value> = font
                            .axes
                            .iter()
                            .map(|axis| axis.tag.clone())
                            .zip(instance.location.in_order(&font.axes).iter().map(|place| json!(place)))
                            .collect();
                        self.words.ask(ui, cx, font, &key, n, &Value::Object(location));
                    }
                    self.words.word(&key).and_then(|word| word.letters.first()).map(|letter| letter.1.clone())
                }
                None => style.get("id").and_then(Value::as_str).and_then(|id| cx.letters.outline(doc, n, id)),
            });
        }
        let now = self.style.unwrap_or(0);
        let label = |style: &Value| style.get("label").and_then(Value::as_str).unwrap_or_default().to_owned();
        let family = self.family && self.sheet == Some(TEXT);
        let shown = if family { t("All Instances").to_owned() } else { styles.get(now).map(label).unwrap_or_default() };
        // The masters are what is drawn, the instances what is exported: two parts.
        let parted = styles.iter().position(|style| style.get("kind").and_then(Value::as_str) == Some("instance"));
        let em = f32::from(font.units_per_em.max(1));
        let field = Rect::from_min_size(way::next(ui), vec2(width, size::control()));
        let mut taken = None;
        // The room before the name is for the letter; a name that is written from the left ends there in a window read from the right.
        let after = way::from_right() && !way::line_from_right(&shown);
        let words = if after { format!("{shown}      ") } else { format!("      {shown}") };
        let mut all = false;
        menu_words(ui, "Instance", own(words), width, |ui| {
            let head = |ui: &mut Ui, words: &'static str| {
                ui.label(egui::RichText::new(t(words)).color(Look::of(ui).quiet));
            };
            head(ui, "Masters");
            for (place, (style, letter)) in styles.iter().zip(&letters).enumerate() {
                if parted == Some(place) {
                    menu_line(ui);
                    head(ui, "Instances");
                }
                if menu_letter(ui, own(label(style)), place == now && !family, letter.clone(), em) {
                    taken = Some(place);
                }
            }
            if parted.is_some() && menu_letter(ui, "All Instances", family, None, em) {
                all = true;
            }
        });
        if let Some(Some(letter)) = letters.get(now).filter(|_| !family) {
            let (way, scale) = (Way::of(field), 19.0 / em);
            let start = way.x(field.left() + gap::s());
            let left = if way.turns() { start - letter.bounding_box().x1 as f32 * scale } else { start };
            let origin = pos2(left, field.top() + size::control() - 7.0);
            fill(ui.painter(), letter, origin, scale, Look::of(ui).text);
        }
        if let Some(taken) = taken {
            self.style = Some(taken);
            self.family = false;
        }
        if all {
            self.family = true;
            self.sheet = Some(TEXT);
        }
    }
}
