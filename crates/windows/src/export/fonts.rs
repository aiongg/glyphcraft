//! The page Fonts: the static fonts and the variable ones, each with its files, its formats and its options.

use craft::theme::Variant;
use craft::ui::buttons::Button;
use craft::ui::contract::{Props as _, Show as _};
use egui::{Align, Layout, Sense, Ui, UiBuilder, vec2};
use glyphcraft_kit::controls::{Face, check, check_box, pick, words, words_as};
use glyphcraft_kit::engine::model::{Font, cid};
use glyphcraft_kit::{Cx, Label, Look, Value, Way, fill, gap, icons, json, own, size, t, way};
use glyphcraft_widgets::blocks::{OptionPicture, StyleRow, StyleRows, Tabs};
use glyphcraft_widgets::code_place::show_exports;
use glyphcraft_widgets::files_in::is_icon_set;

use super::Export;
use super::choices::COLOR_FORMATS;
use super::problems::Checked;
use super::styles::{Style, Variable};

/// The list at the start, and the distance to what stands beside it.
const LIST: f32 = 300.0;
const BESIDE: f32 = 28.0;
/// The columns of the formats, and the rows of the options with their pictures at the end.
const COLUMN: f32 = 90.0;
const OPTION: f32 = 32.0;
const OPTIONS: f32 = 270.0;
/// What a picture takes at the end of an option.
const PICTURE: f32 = 82.0;
/// The name before the choice of the curves.
const CURVES: f32 = 56.0;
/// The names before the choices of the color tables.
const NAMED: f32 = 96.0;
const ICON_NAMES: &str = "Icon Ligatures";

/// How many files an export leaves in the folder, and how many it makes: the fonts of a collection, and the files of a split font
/// that go into one, are made besides.
#[derive(Clone, Copy)]
pub(super) struct Count {
    pub files: usize,
    pub made: usize,
}

/// The name of a part with its box and how many fonts it has. Gives the new state of the box.
fn heading<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, count: usize, on: Option<bool>, end: impl FnOnce(&mut Ui)) -> Option<bool> {
    let name = name.into();
    let mut turned = None;
    super::place::ends(ui, end, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(gap::m());
        if let Some(on) = on {
            turned = check_box(ui, &name, on);
            ui.add_space(gap::s());
        }
        let look = Look::of(ui);
        let bold = glyphcraft_kit::controls::font_as(ui, Face::Bold, size::WORDS);
        let width = ui.painter().layout_no_wrap(name.shown().to_owned(), bold, look.text).size().x.ceil() + 1.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, size::control()), Sense::hover());
        words_as(ui, rect, &name, Face::Bold, look.text);
        ui.add_space(gap::s());
        let (rect, _) = ui.allocate_exact_size(vec2(size::CODE, size::control()), Sense::hover());
        words(ui, rect, own(count.to_string()), look.quiet);
    });
    ui.add_space(gap::s());
    turned
}

fn columns(ui: &mut Ui, on: bool, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        if !on {
            ui.disable();
        }
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        ui.allocate_ui_with_layout(vec2(LIST, 0.0), way::layout(Layout::top_down(Align::Min)), |ui| {
            ui.set_width(LIST);
            left(ui);
        });
        ui.add_space(BESIDE);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 0.0), way::layout(Layout::top_down(Align::Min)), right);
    });
}

/// A box of the formats: its name, and whether it can be ticked now.
type Format<'a> = Option<(&'a str, &'a mut bool, bool)>;

/// A row of formats behind the sign of what they are for.
fn formats(ui: &mut Ui, icon: &str, row: [Format<'_>; 2]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    let (look, way) = (Look::of(ui), Way::of(rect));
    icons::paint(ui.painter(), way.pos(rect.left_center() + vec2(size::ICON / 2.0, 0.0)), icon, size::ICON, look.quiet);
    let mut left = rect.left() + size::ICON + gap::m() + 2.0;
    for (name, on, free) in row.into_iter().flatten() {
        let place = rect.with_min_x(left).with_max_x(left + COLUMN);
        let mut cell = ui.new_child(UiBuilder::new().max_rect(way.rect(place)).id_salt((icon, name)).layout(way::from_start(Align::Center)));
        if free {
            if let Some(now) = check(&mut cell, own(name), *on) {
                *on = now;
            }
        } else {
            cell.disable();
            let _ = check(&mut cell, own(name), false);
        }
        left += COLUMN;
    }
    ui.add_space(gap::xs());
}

pub(super) fn option<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, on: &mut bool, picture: Option<OptionPicture>) {
    option_of(ui, name, on, "", picture);
}

/// [`option`] with what it is about in gray after its name.
fn option_of<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, on: &mut bool, about: &str, picture: Option<OptionPicture>) {
    let (name, room) = (name.into(), ui.available_width());
    let (rect, _) = ui.allocate_exact_size(vec2(OPTIONS.min(room), size::row(OPTION)), Sense::hover());
    let way = Way::of(rect);
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(name.english()).layout(way::from_start(Align::Center)));
    if let Some(now) = check(&mut row, &name, *on) {
        *on = now;
    }
    let used = way.rect(row.min_rect()).right();
    // A name too long for its room moves the picture on.
    let right = if picture.is_some() { rect.right().max((used + PICTURE).min(rect.left() + room)) } else { rect.right() };
    if !about.is_empty() {
        let left = used + gap::m();
        let end = if picture.is_some() { right - PICTURE } else { right };
        words(ui, way.rect(rect.with_min_x(left).with_max_x(end.max(left))), own(about), Look::of(ui).quiet);
    }
    if let Some(picture) = picture {
        let place = way.rect(rect.with_max_x(right));
        let mut end = ui.new_child(UiBuilder::new().max_rect(place).id_salt((name.english(), "picture")).layout(way::from_end(Align::Center)));
        picture.show(&mut end);
    }
}

/// The color tables of the static fonts: which are written, and the palette the SVG table holds.
fn color_tables(ui: &mut Ui, palettes: usize, format: &mut usize, palette: &mut usize) {
    let names = super::place::column(ui, NAMED, &["Tables", "SVG Colors"]);
    let mut row = |name: &'static str, now: usize, choices: &[Label<'static>]| {
        let (rect, _) = ui.allocate_exact_size(vec2(OPTIONS.min(ui.available_width()), size::row(OPTION)), Sense::hover());
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(name).layout(way::from_start(Align::Center)));
        row.spacing_mut().item_spacing.x = 0.0;
        let (place, _) = row.allocate_exact_size(vec2(names, size::control()), Sense::hover());
        let text = Look::of(&row).text;
        words(&row, place, name, text);
        let width = row.available_width();
        pick(&mut row, name, now, choices, width)
    };
    let formats = COLOR_FORMATS.map(|one| Label::from(one.0));
    if let Some(at) = row("Tables", *format, &formats) {
        *format = at;
    }
    // COLR alone holds every palette.
    if palettes > 1 && COLOR_FORMATS.get(*format).is_some_and(|one| one.1 != "colr") {
        let names: Vec<Label<'static>> = (1..=palettes).map(|at| fill!("Palette {at}", at)).collect();
        if let Some(at) = row("SVG Colors", (*palette).min(palettes - 1), &names) {
            *palette = at;
        }
    }
}

/// The options that are needed seldom, closed at first.
fn more(ui: &mut Ui, open: &mut bool, options: impl FnOnce(&mut Ui)) {
    let (rect, response) = ui.allocate_exact_size(vec2(OPTIONS.min(ui.available_width()), size::row(OPTION)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *open, t("More")));
    let (look, way) = (Look::of(ui), Way::of(rect));
    let icon = if *open { "chevron-down" } else { "chevron-right" };
    icons::paint(ui.painter(), way.pos(rect.left_center() + vec2(size::ICON / 2.0, 0.0)), icon, size::ICON, look.quiet);
    words(ui, way.rect(rect.with_min_x(rect.left() + size::ICON + gap::s())), "More", look.text);
    if response.clicked() {
        *open = !*open;
    }
    if *open {
        ui.horizontal_top(|ui| {
            ui.add_space(size::ICON + gap::s());
            ui.with_layout(way::layout(Layout::top_down(Align::Min)), options);
        });
    }
}

impl Export {
    /// Whether the static fonts take part: always where there is nothing else.
    fn fixed(&self, variable: &[Variable]) -> bool {
        self.choices.fixed || variable.is_empty()
    }

    fn ticked<'s>(&self, styles: &'s [Style]) -> Vec<&'s Style> {
        styles.iter().filter(|one| one.name.is_empty() || !self.choices.left_out.contains(&one.name)).collect()
    }

    /// The character lists the ticked styles are numbered by, such as `Japan1-7`.
    fn character_lists(&self, font: &Font, styles: &[Style]) -> String {
        let mut all: Vec<String> = Vec::new();
        for style in self.ticked(styles) {
            let own = style.at.and_then(|at| font.instances.get(at)).map(|one| &one.params);
            let Some(ros) = cid::chosen_ros(font, own) else { continue };
            let name = if ros.is_identity() { ros.ordering } else { format!("{}-{}", ros.ordering, ros.supplement) };
            if !all.contains(&name) {
                all.push(name);
            }
        }
        all.join(", ")
    }

    /// Whether the static fonts go into one file for each format.
    pub(super) fn collects(&self, styles: &[Style], variable: &[Variable]) -> bool {
        let [_, _, woff2, woff] = self.choices.formats;
        let can = cfg!(not(target_arch = "wasm32")) && !woff2 && !woff && self.ticked(styles).len() > 1;
        can && self.choices.collection && self.fixed(variable) && !self.install
    }

    /// Whether the files of a split font can go into one: files for the web can't.
    pub(super) fn can_pack_split(&self, styles: &[Style], variable: &[Variable]) -> bool {
        let runs: Vec<Value> = self.static_runs(styles, variable).into_iter().chain(self.variable_run(variable)).collect();
        let plain = runs.iter().all(|run| run.get("containers") == Some(&json!(["plain"])));
        cfg!(not(target_arch = "wasm32")) && self.files.count > 1 && !self.install && !runs.is_empty() && plain
    }

    pub(super) fn packs_split(&self, styles: &[Style], variable: &[Variable]) -> bool {
        self.choices.split_collection && self.can_pack_split(styles, variable)
    }

    /// The runs of the static fonts: one for each kind of curves, the files for the web with TrueType if that is made.
    pub(super) fn static_runs(&self, styles: &[Style], variable: &[Variable]) -> Vec<Value> {
        let ticked = self.ticked(styles);
        if !self.fixed(variable) || ticked.is_empty() {
            return Vec::new();
        }
        let [otf, ttf, woff2, woff] = self.choices.formats;
        let (woff2, woff) = (woff2 && !self.install, woff && !self.install);
        let web_with = if ttf || !otf { "truetype" } else { "cff" };
        let mut runs = Vec::new();
        for (on, outlines) in [(otf, "cff"), (ttf, "truetype")] {
            let webbed = (woff2 || woff) && outlines == web_with;
            if !on && !webbed {
                continue;
            }
            let mut params = json!({
                "outlines": outlines,
                "containers": containers(on, webbed && woff2, webbed && woff),
                "removeOverlap": self.choices.remove_overlap,
                "autohint": self.choices.autohint,
            });
            if ticked.len() < styles.len() {
                super::set(&mut params, "instances", json!(ticked.iter().map(|one| &one.name).collect::<Vec<_>>()));
            }
            if outlines == "cff" && !self.choices.cid_keys {
                super::set(&mut params, "cidKeys", json!(false));
            }
            self.shared(&mut params, self.choices.color, self.choices.each_palette);
            if self.choices.color {
                let format = COLOR_FORMATS.get(self.choices.color_format).map_or("auto", |one| one.1);
                if format != "auto" {
                    super::set(&mut params, "colorFormat", json!(format));
                }
                if self.choices.svg_palette > 0 {
                    super::set(&mut params, "svgPalette", json!(self.choices.svg_palette));
                }
            }
            runs.push(params);
        }
        runs
    }

    pub(super) fn variable_run(&self, variable: &[Variable]) -> Option<Value> {
        let ticked: Vec<&str> = variable.iter().filter(|one| !self.choices.variable_out.contains(&one.name)).map(|one| one.name.as_str()).collect();
        let [ttf, woff2, woff] = self.choices.variable_formats;
        let (woff2, woff) = (woff2 && !self.install, woff && !self.install);
        if !self.choices.variable || ticked.is_empty() || !(ttf || woff2 || woff) {
            return None;
        }
        let mut params = json!({
            "outlines": if self.choices.truetype { "truetype" } else { "cff2" },
            "containers": containers(ttf, woff2, woff),
            "autohint": self.choices.truetype && self.choices.variable_autohint,
        });
        if ticked.len() < variable.len() {
            super::set(&mut params, "settings", json!(ticked));
        }
        self.shared(&mut params, self.choices.variable_color, self.choices.variable_each_palette);
        Some(params)
    }

    /// Which glyphs the fonts hold, and in which files.
    pub(super) fn holds(&self, params: &mut Value) {
        if !self.without.is_empty() {
            super::set(params, "removeGlyphs", json!(self.without));
        }
        if self.choices.icon_names {
            super::set(params, "iconNames", json!(true));
        }
        if !self.choices.split.is_empty() {
            super::set(params, "split", json!({ "files": self.choices.split }));
        }
    }

    fn shared(&self, params: &mut Value, color: bool, each_palette: bool) {
        self.holds(params);
        if !color {
            super::set(params, "color", json!(false));
        } else if each_palette {
            // The export writes nothing more for a font with one palette.
            super::set(params, "eachPalette", json!(true));
        }
    }

    /// How many files there will be, for the button: the fonts of the check, a collection in place of the single ones, and what is
    /// made besides.
    pub(super) fn count(&self, checked: &Checked, styles: &[Style], variable: &[Variable]) -> Option<Count> {
        let ticks = |on: &[bool]| on.iter().filter(|on| **on).count();
        // A font for every palette comes besides the one with all of them.
        let each = |on: bool| if on && checked.palettes > 1 { checked.palettes + 1 } else { 1 };
        let (each_static, each_variable) =
            (each(self.choices.color && self.choices.each_palette), each(self.choices.variable_color && self.choices.variable_each_palette));
        let files = self.files.count.max(1);
        // Until the check of what was chosen last is there: a file for each style and format.
        let fonts = checked.files.unwrap_or_else(|| {
            let [otf, ttf, woff2, woff] = self.choices.formats;
            let web = !self.install;
            let fixed =
                if self.fixed(variable) { self.ticked(styles).len() * ticks(&[otf, ttf, woff2 && web, woff && web]) * each_static } else { 0 };
            let [plain, woff2, woff] = self.choices.variable_formats;
            let kinds = ticks(&[plain, woff2 && web, woff && web]);
            let kept = variable.iter().filter(|one| !self.choices.variable_out.contains(&one.name)).count() * kinds;
            (fixed + if self.choices.variable { kept * each_variable } else { 0 }) * files
        });
        if self.install {
            return Some(Count { files: fonts, made: fonts });
        }
        let fixed = !self.static_runs(styles, variable).is_empty();
        let collects = self.collects(styles, variable);
        let plain = self.choices.formats.iter().take(2).filter(|on| **on).count();
        // A collection holds the fonts of every palette too.
        let packed = if collects { self.ticked(styles).len() * plain * each_static * files } else { 0 };
        // The files of each split font in one.
        let packs = self.packs_split(styles, variable);
        let single = fonts.saturating_sub(packed) / if packs { files } else { 1 };
        let collections = if collects { plain } else { 0 };
        let page =
            !packs && ((fixed && self.choices.web_page && !collects) || (self.choices.variable_web_page && self.variable_run(variable).is_some()));
        let besides = usize::from(page) + usize::from(fixed && self.choices.name_list);
        Some(Count { files: single + collections + besides, made: fonts + besides })
    }

    pub(super) fn fonts_page(&mut self, ui: &mut Ui, cx: &Cx<'_>, checked: &Checked, styles: &[Style], variable: &[Variable]) {
        let several = !variable.is_empty();
        let on = self.fixed(variable);
        let edit = |ui: &mut Ui| {
            if Button::new(t("Edit…")).variant(Variant::GHOST).show(ui).clicked() {
                show_exports(ui, cx);
            }
        };
        if let Some(on) = heading(ui, "Static", styles.len(), several.then_some(on), edit) {
            self.choices.fixed = on;
        }
        ui.push_id("static", |ui| self.fixed_part(ui, cx, on, checked, styles));
        if !several {
            return;
        }
        ui.add_space(gap::l());
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(line.x_range(), line.center().y, Look::of(ui).rule());
        ui.add_space(gap::l());
        let on = self.choices.variable;
        if let Some(on) = heading(ui, "Variable", variable.len(), Some(on), |_| {}) {
            self.choices.variable = on;
        }
        ui.push_id("variable", |ui| self.variable_part(ui, cx, on, checked, styles, variable));
    }

    fn fixed_part(&mut self, ui: &mut Ui, cx: &Cx<'_>, on: bool, checked: &Checked, styles: &[Style]) {
        let web = !self.install;
        let icons = cx.font().is_some_and(is_icon_set);
        let together = self.ticked(styles).len() > 1 && !self.choices.formats[2] && !self.choices.formats[3];
        let lists = cx.font().map(|font| self.character_lists(font, styles)).unwrap_or_default();
        let mut clicked = None;
        let (words, choices, open) = (&self.words, &mut self.choices, &mut self.more[0]);
        let rows: Vec<StyleRow<'_>> = styles
            .iter()
            .map(|one| StyleRow {
                name: own(&one.full),
                word: words.word(&one.key),
                on: (!one.name.is_empty()).then(|| !choices.left_out.contains(&one.name)),
                ends: Vec::new(),
            })
            .collect();
        columns(
            ui,
            on,
            |ui| clicked = StyleRows::new("styles", &rows).show(ui),
            |ui| {
                let [otf, ttf, woff2, woff] = &mut choices.formats;
                formats(ui, "screen", [Some(("OTF", otf, true)), Some(("TTF", ttf, true))]);
                formats(ui, "language", [Some(("WOFF2", woff2, web)), Some(("WOFF", woff, web))]);
                ui.add_space(gap::s());
                option(ui, "Remove Overlap", &mut choices.remove_overlap, Some(OptionPicture::Overlap));
                option(ui, "Autohint", &mut choices.autohint, Some(OptionPicture::Hint));
                if choices.formats[0] && !lists.is_empty() {
                    option_of(ui, "Use CID Keys", &mut choices.cid_keys, &lists, Some(OptionPicture::Number));
                }
                more(ui, open, |ui| {
                    option(ui, "Web Page", &mut choices.web_page, None);
                    option(ui, "List of Names and Codes", &mut choices.name_list, None);
                    if icons {
                        option(ui, ICON_NAMES, &mut choices.icon_names, None);
                    }
                    if together {
                        option(ui, "Font Collection", &mut choices.collection, None);
                    }
                    if checked.color {
                        option(ui, "Color", &mut choices.color, None);
                        if choices.color {
                            color_tables(ui, checked.palettes, &mut choices.color_format, &mut choices.svg_palette);
                        }
                        if checked.palettes > 1 && choices.color {
                            option(ui, "One Font for Each Palette", &mut choices.each_palette, None);
                        }
                    }
                });
            },
        );
        if let Some(one) = clicked.and_then(|at| styles.get(at))
            && !self.choices.left_out.remove(&one.name)
        {
            self.choices.left_out.insert(one.name.clone());
        }
    }

    fn variable_part(&mut self, ui: &mut Ui, cx: &Cx<'_>, on: bool, checked: &Checked, styles: &[Style], variable: &[Variable]) {
        let web = !self.install;
        let icons = cx.font().is_some_and(is_icon_set);
        let mut clicked = None;
        let letters = self.words.letters(styles);
        let (drawn, choices, open) = (&self.words, &mut self.choices, &mut self.more[1]);
        let rows: Vec<StyleRow<'_>> = variable
            .iter()
            .map(|one| StyleRow {
                name: own(&one.stem),
                word: drawn.word(&one.key),
                on: (variable.len() > 1).then(|| !choices.variable_out.contains(&one.name)),
                ends: Vec::new(),
            })
            .collect();
        columns(
            ui,
            on,
            |ui| clicked = StyleRows::new("variable fonts", &rows).seen(4).letters(&letters).show(ui),
            |ui| {
                let [ttf, woff2, woff] = &mut choices.variable_formats;
                let plain = if choices.truetype { "TTF" } else { "OTF" };
                formats(ui, "screen", [Some((plain, ttf, true)), None]);
                formats(ui, "language", [Some(("WOFF2", woff2, web)), Some(("WOFF", woff, web))]);
                ui.add_space(gap::s());
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
                let mut row = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("curves").layout(way::from_start(Align::Center)));
                {
                    let ui = &mut row;
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let name = super::place::column(ui, CURVES, &["Curves"]);
                    let (rect, _) = ui.allocate_exact_size(vec2(name, size::control()), Sense::hover());
                    words(ui, rect, "Curves", Look::of(ui).text);
                    if let Some(at) = Tabs::new("Curves", &["TrueType", "PostScript"], usize::from(!choices.truetype)).fitted().show(ui) {
                        choices.truetype = at == 0;
                    }
                }
                more(ui, open, |ui| {
                    if choices.truetype {
                        option(ui, "Autohint", &mut choices.variable_autohint, None);
                    }
                    option(ui, "Web Page", &mut choices.variable_web_page, None);
                    if icons {
                        option(ui, ICON_NAMES, &mut choices.icon_names, None);
                    }
                    if checked.color {
                        option(ui, "Color", &mut choices.variable_color, None);
                        if checked.palettes > 1 && choices.variable_color {
                            option(ui, "One Font for Each Palette", &mut choices.variable_each_palette, None);
                        }
                    }
                });
            },
        );
        if let Some(one) = clicked.and_then(|at| variable.get(at)).filter(|_| variable.len() > 1)
            && !self.choices.variable_out.remove(&one.name)
        {
            self.choices.variable_out.insert(one.name.clone());
        }
    }
}

fn containers(plain: bool, woff2: bool, woff: bool) -> Vec<&'static str> {
    [(plain, "plain"), (woff2, "woff2"), (woff, "woff")].into_iter().filter_map(|(on, name)| on.then_some(name)).collect()
}
