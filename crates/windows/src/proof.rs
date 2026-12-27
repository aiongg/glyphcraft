//! 22.2.6 Proof: sheets of the font as it is now, shown page by page and saved as PDF.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use egui::{Align, Color32, ColorImage, Layout, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button, button_if, check, icon_button, pick, text};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, gap, json, plain, size};
use glyphcraft_model::Font;
use glyphcraft_textlayout::layout::{LENGTH_RANGE, Options, layout};
use glyphcraft_textlayout::preview::base_is_rtl;
use glyphcraft_textlayout::{Direction, Item, MAX_PREVIEW_ITEMS, Text};
use glyphcraft_widgets::print::Print;
use glyphcraft_widgets::{Asked, form};

use crate::all_glyphs;

/// The sheets and the layout of the engine each one is.
const SHEETS: [(&str, &str); 8] = [
    ("All Glyphs", "palette"),
    ("Selected Glyphs", "outline"),
    ("Sizes", "waterfall"),
    ("Text", "text"),
    ("Features", "features"),
    ("Hints and Zones", "hints"),
    ("Fonts Side by Side", "compare"),
    ("Current Line", "placed"),
];
const ALL: usize = 0;
const SELECTED: usize = 1;
const SIZES: usize = 2;
const TEXT: usize = 3;
const BESIDE: usize = 6;
const LINE: usize = 7;
/// The sizes the current line is printed in, in points.
const LINE_SIZES: [f64; 6] = [18.0, 24.0, 36.0, 48.0, 72.0, 144.0];
const LINE_SIZE: usize = 4;
/// The room around the current line on its sheet, in points.
const MARGIN: f64 = 36.0;
/// The sizes of the sheet of sizes, in points.
const LADDER: [f64; 15] = [72.0, 60.0, 48.0, 36.0, 30.0, 24.0, 18.0, 14.0, 12.0, 10.0, 9.0, 8.0, 7.0, 6.0, 4.0];
const PAPERS: [(&str, [f64; 2]); 3] = [("US Letter", [612.0, 792.0]), ("A4", [595.276, 841.89]), ("A3", [841.89, 1190.551])];
/// What the pages of the current line were set from.
#[derive(PartialEq)]
struct Set {
    revision: u64,
    letters: Vec<String>,
    /// The letters shown in another master than `master`, by their places.
    own: BTreeMap<usize, String>,
    master: String,
    page: [f64; 2],
    size: f64,
    color: bool,
}

/// The width of the choices at the left.
const CHOICES: f32 = 270.0;
/// The width of each choice; with its name it fits in [`CHOICES`].
const FIELD: f32 = 150.0;
/// The most pixels of the picture of a page.
const PIXELS: u64 = 1 << 21;

#[derive(Default)]
struct Made {
    pdf: Vec<u8>,
    pages: usize,
}

#[derive(Default)]
struct Told {
    /// The pages, or why there are none.
    made: Option<Result<Made, String>>,
    /// Counts the pages that were made.
    count: u64,
    words: String,
}

#[derive(Default)]
pub struct Proof {
    of: Option<u64>,
    sheet: usize,
    paper: usize,
    landscape: bool,
    color: Option<bool>,
    style: usize,
    text: String,
    page: usize,
    styles: Asked,
    /// The font the other one is printed beside.
    other: Rc<RefCell<Option<PathBuf>>>,
    /// The chosen size of the current line, `None` for the usual one.
    line_size: Option<usize>,
    /// The request for the current line, and what it was set from.
    line: Option<(Set, Result<Value, &'static str>)>,
    /// The same for the sheet of all glyphs.
    all: Option<(all_glyphs::Sheet, Result<Value, &'static str>)>,
    /// What the pages were asked for, and the revision of the font then.
    asked: Option<(Value, u64)>,
    told: Rc<RefCell<Told>>,
    /// The print dialog while it is open.
    print: Option<Print>,
    /// The page that is drawn: of which pages, which page, its picture.
    drawn: Option<(u64, usize, Result<TextureHandle, String>)>,
}

impl Part for Proof {
    fn room(&self) -> Room {
        Room::Size([820.0, 640.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = Proof {
                of: Some(doc.id),
                sheet: self.sheet,
                paper: self.paper,
                text: std::mem::take(&mut self.text),
                line_size: self.line_size,
                ..Proof::default()
            };
        }
        let styles = self.styles.get(ui, cx, "font.proofStyles", &json!({}));
        let styles: Vec<&Value> = styles.as_ref().and_then(|answer| answer.get("styles")?.as_array()).into_iter().flatten().collect();
        let height = form::listing_room(ui, 0.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(CHOICES, height), Layout::top_down(Align::Min), |ui| {
                ui.set_width(CHOICES);
                self.choices(ui, cx, &styles);
            });
            ui.add_space(gap::L);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::top_down(Align::Min), |ui| self.pages(ui));
        });
        if let Some(print) = &mut self.print
            && !print.show(ui, cx)
        {
            self.print = None;
        }
    }
}

impl Proof {
    /// The request for the pages, or why there is nothing to ask for.
    fn request(&mut self, cx: &Cx<'_>, styles: &[&Value]) -> Result<Value, &'static str> {
        let [short, long] = PAPERS.get(self.paper).map_or([612.0, 792.0], |paper| paper.1);
        let page = if self.landscape { [long, short] } else { [short, long] };
        let layout = SHEETS.get(self.sheet).map_or("palette", |sheet| sheet.1);
        if self.sheet == BESIDE {
            let own = cx.doc().and_then(|doc| doc.path.clone()).ok_or("Save the font first.")?;
            let other = self.other.borrow().clone().ok_or("Choose the other font.")?;
            return Ok(json!({ "layout": layout, "format": "pdf", "pageSize": page, "fonts": [own, other] }));
        }
        if self.sheet == LINE {
            return self.line_request(cx, page);
        }
        if self.sheet == ALL {
            return self.all_request(cx, styles, page);
        }
        let mut asked = json!({ "document": true, "layout": layout, "format": "pdf", "pageSize": page, "color": self.color.unwrap_or(true) });
        let mut put = |key: &str, value: Value| {
            if let Some(map) = asked.as_object_mut() {
                map.insert(key.to_owned(), value);
            }
        };
        if let Some(style) = styles.get(self.style) {
            match style.get("kind").and_then(Value::as_str) {
                Some("instance") => put("instance", style.get("label").cloned().unwrap_or_default()),
                _ => put("master", style.get("id").cloned().unwrap_or_default()),
            }
        }
        let open = cx.tab().and_then(|tab| tab.open_letter()).map(str::to_owned);
        let selected: Vec<String> = if cx.stand.picked.is_empty() { open.into_iter().collect() } else { cx.stand.picked.iter().cloned().collect() };
        if self.sheet == SELECTED {
            if selected.is_empty() {
                return Err("No glyph is selected.");
            }
            put("glyphs", json!(selected));
        }
        let mut words = self.text.clone();
        if self.sheet == SIZES {
            put("sizes", json!(LADDER));
            if words.trim().is_empty() {
                let code = |name: &String| cx.font()?.glyph(name)?.unicodes.first().copied().and_then(char::from_u32).filter(|c| !c.is_control());
                words = selected.iter().take(200).filter_map(code).collect();
            }
        }
        if (self.sheet == SIZES || self.sheet == TEXT) && !words.trim().is_empty() {
            put("text", json!(words));
        }
        Ok(asked)
    }

    fn all_request(&mut self, cx: &Cx<'_>, styles: &[&Value], page: [f64; 2]) -> Result<Value, &'static str> {
        let font = cx.font().ok_or("No font is open.")?;
        let chosen = styles.get(self.style).ok_or("Making the pages…")?;
        let text = |key: &str| chosen.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let style = match chosen.get("index").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()) {
            Some(at) => all_glyphs::Style::Instance(at),
            None => all_glyphs::Style::Master(text("id")),
        };
        let sheet = all_glyphs::Sheet {
            revision: cx.doc().map_or(0, |doc| doc.revision),
            style,
            style_name: text("label"),
            page,
            color: self.color.unwrap_or(true),
        };
        match &self.all {
            Some((before, request)) if *before == sheet => request.clone(),
            _ => {
                let request = all_glyphs::request(cx, font, &sheet);
                self.all = Some((sheet, request.clone()));
                request
            }
        }
    }

    /// The current line of the tab as it is set on paper.
    fn line_request(&mut self, cx: &Cx<'_>, page: [f64; 2]) -> Result<Value, &'static str> {
        let tab = cx.tab().ok_or("No line is open.")?;
        let line = tab.lines().get(tab.line_now()).filter(|line| !line.letters.is_empty()).ok_or("The current line is empty.")?;
        let font = cx.font().ok_or("No font is open.")?;
        let master = line.master.clone().or_else(|| font.masters.first().map(|master| master.id.clone())).ok_or("The font has no master.")?;
        let set = Set {
            revision: cx.doc().map_or(0, |doc| doc.revision),
            letters: line.letters.iter().take(MAX_PREVIEW_ITEMS).cloned().collect(),
            own: line.own.iter().filter(|(_, id)| font.master(id).is_ok()).map(|(at, id)| (*at, id.clone())).collect(),
            master,
            page,
            size: LINE_SIZES.get(self.line_size.unwrap_or(LINE_SIZE)).copied().unwrap_or(72.0),
            color: self.color.unwrap_or(true),
        };
        match &self.line {
            Some((before, request)) if *before == set => request.clone(),
            _ => {
                let request = set_line(font, &set);
                self.line = Some((set, request.clone()));
                request
            }
        }
    }

    fn choices(&mut self, ui: &mut Ui, cx: &Cx<'_>, styles: &[&Value]) {
        let sheets: Vec<String> = SHEETS.iter().map(|one| one.0.to_owned()).collect();
        form::row(ui, "Sheet", |ui| {
            if let Some(at) = pick(ui, "Sheet", self.sheet, &sheets, FIELD) {
                self.sheet = at;
                self.page = 0;
            }
        });
        let names: Vec<String> = styles.iter().filter_map(|one| one.get("label").and_then(Value::as_str).map(str::to_owned)).collect();
        if self.sheet != BESIDE && self.sheet != LINE {
            form::row(ui, "Style", |ui| {
                if let Some(at) = pick(ui, "Style", self.style, &names, FIELD) {
                    self.style = at;
                }
            });
        }
        if self.sheet == LINE {
            let sizes: Vec<String> = LINE_SIZES.iter().map(|size| format!("{size} pt")).collect();
            form::row(ui, "Size", |ui| {
                if let Some(at) = pick(ui, "Size", self.line_size.unwrap_or(LINE_SIZE), &sizes, FIELD) {
                    self.line_size = Some(at);
                    self.page = 0;
                }
            });
        }
        if self.sheet == BESIDE {
            let name = self.other.borrow().as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned());
            form::row(ui, "Beside", |ui| {
                if button(ui, "Choose Font…") {
                    choose(cx, Rc::clone(&self.other));
                }
            });
            if let Some(name) = name {
                form::row(ui, "", |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(name).size(size::WORDS)).truncate());
                });
            }
        }
        let papers: Vec<String> = PAPERS.iter().map(|one| one.0.to_owned()).collect();
        form::row(ui, "Paper", |ui| {
            if let Some(at) = pick(ui, "Paper", self.paper, &papers, FIELD) {
                self.paper = at;
            }
        });
        if self.sheet == SIZES || self.sheet == TEXT {
            form::row(ui, "Text", |ui| {
                if let Some(words) = text(ui, "Text", &self.text, true, FIELD) {
                    self.text = words;
                }
            });
        }
        form::row(ui, "", |ui| {
            if let Some(on) = check(ui, "Landscape", self.landscape) {
                self.landscape = on;
            }
        });
        if self.sheet != BESIDE {
            form::row(ui, "", |ui| {
                if let Some(on) = check(ui, "Color", self.color.unwrap_or(true)) {
                    self.color = Some(on);
                }
            });
        }
        let request = self.request(cx, styles);
        let revision = cx.doc().map_or(0, |doc| doc.revision);
        match &request {
            Ok(request) => {
                if self.asked.as_ref().is_none_or(|(before, at)| before != request || *at != revision) {
                    self.asked = Some((request.clone(), revision));
                    make(cx, Rc::clone(&self.told), request.clone());
                }
            }
            Err(why) => {
                self.asked = None;
                self.told.borrow_mut().made = Some(Err((*why).to_owned()));
                self.drawn = None;
            }
        }
        ui.add_space(gap::M);
        let ready = matches!(self.told.borrow().made, Some(Ok(_)));
        form::row(ui, "", |ui| {
            if button_if(ui, "Save as PDF…", ready)
                && let Ok(request) = request
            {
                save(cx, Rc::clone(&self.told), request);
            }
        });
        form::row(ui, "", |ui| {
            if button_if(ui, "Print…", ready)
                && let Some(Ok(made)) = &self.told.borrow().made
            {
                let family = cx.font().map(|font| font.family_name.clone()).unwrap_or_default();
                self.print = Some(Print::new(format!("{family} Proof"), made.pdf.clone()));
            }
        });
        let words = self.told.borrow().words.clone();
        if !words.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(words).size(size::WORDS).color(Look::of(ui).warn)).wrap());
        }
    }

    fn pages(&mut self, ui: &mut Ui) {
        let look = Look::of(ui);
        let told = self.told.borrow();
        let made = match &told.made {
            Some(Ok(made)) => made,
            other => {
                let words = match other {
                    Some(Err(why)) => why.clone(),
                    _ => "Making the pages…".to_owned(),
                };
                ui.add(egui::Label::new(egui::RichText::new(words).size(size::WORDS).color(look.quiet)).wrap());
                return;
            }
        };
        self.page = self.page.min(made.pages.saturating_sub(1));
        let room = vec2(ui.available_width(), form::listing_room(ui, size::CONTROL + gap::S));
        let of = (told.count, self.page);
        if room.y >= 1.0 && self.drawn.as_ref().is_none_or(|(count, page, _)| (*count, *page) != of) {
            // Twice the room's height, so that the page is sharp on a dense screen.
            let density = f64::from(room.y) * 2.0 / 842.0;
            let picture = picture(&made.pdf, self.page, density).map(|image| ui.ctx().load_texture("proof", image, TextureOptions::LINEAR));
            self.drawn = Some((of.0, of.1, picture));
        }
        let (rect, response) = ui.allocate_exact_size(room, Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Page"));
        match self.drawn.as_ref().map(|drawn| &drawn.2) {
            Some(Ok(texture)) => {
                let [w, h] = texture.size().map(|side| side as f32);
                let scale = (rect.width() / w.max(1.0)).min(rect.height() / h.max(1.0));
                let page = Rect::from_center_size(rect.center(), vec2(w, h) * scale);
                // Paper is white in every appearance.
                ui.painter().rect_filled(page, 0.0, Color32::WHITE);
                ui.painter().image(texture.id(), page, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                if let Some((request, _)) = &self.asked {
                    labels(ui, request, self.page, page);
                }
            }
            Some(Err(why)) => {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, why, egui::FontId::proportional(size::WORDS), look.quiet);
            }
            None => {}
        }
        let count = made.pages;
        drop(told);
        ui.horizontal(|ui| {
            if icon_button(ui, "chevron-left", "Previous page", self.page > 0) {
                self.page = self.page.saturating_sub(1);
            }
            ui.label(egui::RichText::new(format!("Page {} of {count}", self.page.saturating_add(1))).size(size::WORDS).color(look.quiet));
            if icon_button(ui, "chevron-right", "Next page", self.page.saturating_add(1) < count) {
                self.page = self.page.saturating_add(1);
            }
        });
    }
}

/// The labels of a sheet of set lines, over its picture: the picture leaves out text in the fonts every PDF viewer has.
fn labels(ui: &Ui, request: &Value, at: usize, page: Rect) {
    let Some(wide) = request.pointer("/pageSize/0").and_then(Value::as_f64).filter(|wide| *wide > 0.0) else { return };
    let Some(all) = request.pointer(&format!("/placed/sheets/{at}/labels")).and_then(Value::as_array) else { return };
    let scale = f64::from(page.width()) / wide;
    for one in all {
        let number = |pointer: &str| one.pointer(pointer).and_then(Value::as_f64);
        let (Some(words), Some(high), Some(x), Some(y)) =
            (one.get("text").and_then(Value::as_str), number("/size"), number("/at/0"), number("/at/1"))
        else {
            continue;
        };
        let high = (high * scale) as f32;
        // While the window is measured the page has no size, and text of no size ends the app.
        if !(1.0..=200.0).contains(&high) {
            continue;
        }
        // The place is on the baseline, about a fifth of the size above the bottom of the words.
        let place = page.min + vec2((x * scale) as f32, (y * scale) as f32 + high * 0.2);
        let align = if one.get("middle").and_then(Value::as_bool) == Some(true) { egui::Align2::CENTER_BOTTOM } else { egui::Align2::LEFT_BOTTOM };
        ui.painter().text(place, align, words, egui::FontId::proportional(high), Color32::from_gray(100));
    }
}

/// The request that prints the line of `set`: the lines of the engine's text layout on as many sheets as they need.
fn set_line(font: &Font, set: &Set) -> Result<Value, &'static str> {
    const UNSET: &str = "The line cannot be set.";
    let upm = f64::from(font.units_per_em).max(1.0);
    let scale = set.size / upm;
    let [width, height] = set.page;
    let typed: String = set.letters.iter().filter_map(|name| font.glyph(name)?.unicodes.first().copied().and_then(char::from_u32)).collect();
    let rtl = base_is_rtl(&typed, None);
    let mut text = Text::with_limit(MAX_PREVIEW_ITEMS).map_err(|_| UNSET)?;
    text.insert(0, set.letters.iter().map(|name| Item::glyph(name)).collect()).map_err(|_| UNSET)?;
    let options = Options {
        direction: if rtl { Direction::Rtl } else { Direction::Ltr },
        // Figures and Latin words keep their order in a line from right to left, and letters join as on the page.
        bidi: true,
        cursive: true,
        line_width: ((width - 2.0 * MARGIN) / scale).clamp(*LENGTH_RANGE.start(), *LENGTH_RANGE.end()),
        break_opportunities: true,
        masters: Some(&set.own),
        ..Options::default()
    };
    let laid = layout(font, &set.master, &text, &options).map_err(|_| UNSET)?;
    let step = (laid.line_height * scale).max(1.0);
    let first = MARGIN + laid.ascender * scale;
    // At least one line on a sheet, however large it is.
    let room = ((height - MARGIN - first) / step).max(0.0) as usize + 1;
    let mut lines: Vec<Vec<(&str, f64, f64, f64, usize)>> = vec![Vec::new(); laid.lines.len()];
    // The masters in use; the line's own is the first.
    let mut styles: Vec<&str> = vec![&set.master];
    for own in set.own.values() {
        if !styles.contains(&own.as_str()) {
            styles.push(own);
        }
    }
    for (at, placed) in laid.placed.iter().enumerate() {
        let style = set.own.get(&at).and_then(|own| styles.iter().position(|style| style == own)).unwrap_or(0);
        let Some(line) = lines.get_mut(placed.line) else { continue };
        let base = placed.line as f64 * laid.line_height;
        if let Some(glyph) = &placed.glyph {
            line.push((glyph, placed.x, placed.y + base, placed.advance, style));
        }
    }
    let sheets: Vec<Value> = lines
        .chunks(room)
        .map(|sheet| {
            let lines: Vec<Value> = sheet
                .iter()
                .enumerate()
                .filter(|(_, line)| !line.is_empty())
                .flat_map(|(at, line)| {
                    let left = line.iter().map(|one| one.1).fold(f64::INFINITY, f64::min);
                    let right = line.iter().map(|one| one.1 + one.3).fold(f64::NEG_INFINITY, f64::max);
                    let x = if rtl { width - MARGIN - (right - left) * scale } else { MARGIN };
                    // The letters of each master are a line of their own, at the same place.
                    let of = |style: usize| {
                        let line = || line.iter().filter(move |one| one.4 == style);
                        line().next()?;
                        Some(json!({
                            "style": style,
                            "size": set.size,
                            "at": [x, first + at as f64 * step],
                            "glyphs": line().map(|one| one.0).collect::<Vec<_>>(),
                            "offsets": line().map(|one| one.1 - left).collect::<Vec<_>>(),
                            "raised": line().map(|one| one.2).collect::<Vec<_>>(),
                        }))
                    };
                    (0..styles.len()).filter_map(of).collect::<Vec<Value>>()
                })
                .collect();
            json!({ "lines": lines })
        })
        .collect();
    Ok(json!({
        "document": true,
        "layout": "placed",
        "format": "pdf",
        "pageSize": set.page,
        "color": set.color,
        "placed": { "styles": styles.iter().map(|master| json!({ "master": master })).collect::<Vec<_>>(), "sheets": sheets },
    }))
}

fn choose(cx: &Cx<'_>, other: Rc<RefCell<Option<PathBuf>>>) {
    let kinds = vec![("Fonts".to_owned(), vec!["glyphcraft", "glyphs", "ufo", "designspace", "ttf", "otf"])];
    let pick = FilePick { saves: false, title: "Choose Font".to_owned(), kinds, name: None };
    cx.pick(pick, move |_, path| {
        *other.borrow_mut() = Some(path.to_path_buf());
        None
    });
}

fn make(cx: &Cx<'_>, told: Rc<RefCell<Told>>, request: Value) {
    told.borrow_mut().words.clear();
    cx.work(move |session, _, _| {
        let made = match request.get("fonts") {
            Some(_) => beside(session, request.clone()),
            None => session.query("font.proof", &request).map_err(|e| plain(&e)).and_then(|reply| made(&reply)),
        };
        let mut told = told.borrow_mut();
        told.count = told.count.wrapping_add(1);
        told.made = Some(made);
        None
    });
}

/// The pages of several fonts. The engine writes them beside the fonts unless it gets a file, so they go through one of
/// their own, which is removed again.
fn beside(session: &mut Session, mut request: Value) -> Result<Made, String> {
    static MADE: AtomicU64 = AtomicU64::new(0);
    if cfg!(target_arch = "wasm32") {
        return Err("Fonts side by side cannot be shown in the browser.".to_owned());
    }
    let at = MADE.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("glyphcraft-proof-{}-{at}.pdf", std::process::id()));
    if let Some(map) = request.as_object_mut() {
        map.insert("output".to_owned(), json!(path));
    }
    let reply = session.query("font.proof", &request).map_err(|e| plain(&e));
    let pdf = std::fs::read(&path);
    let _ = std::fs::remove_file(&path);
    let reply = reply?;
    let pdf = pdf.map_err(|e| format!("The pages cannot be read: {e}"))?;
    let pages = reply.pointer("/proofs/0/pages").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    Ok(Made { pdf, pages })
}

/// The pages in an answer of `font.proof`.
fn made(reply: &Value) -> Result<Made, String> {
    let proof = reply.pointer("/proofs/0").ok_or("No page was made.")?;
    let data = proof.get("dataBase64").and_then(Value::as_str).ok_or("No page was made.")?;
    let pdf = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("The pages cannot be read: {e}"))?;
    let pages = proof.get("pages").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    Ok(Made { pdf, pages })
}

fn picture(pdf: &[u8], page: usize, density: f64) -> Result<ColorImage, String> {
    let drawn = glyphcraft_io_pdf::render_pdf_page(pdf, page, density, PIXELS).map_err(|e| format!("The page cannot be shown: {e}"))?;
    let side = [drawn.image.width as usize, drawn.image.height as usize];
    if side.iter().product::<usize>().checked_mul(4) != Some(drawn.image.pixels.len()) {
        return Err("The page cannot be shown: its picture is incomplete.".to_owned());
    }
    Ok(ColorImage::from_rgba_unmultiplied(side, &drawn.image.pixels))
}

fn save(cx: &Cx<'_>, told: Rc<RefCell<Told>>, mut request: Value) {
    let pick =
        FilePick { saves: true, title: "Save Proof".to_owned(), kinds: vec![("PDF".to_owned(), vec!["pdf"])], name: Some("proof.pdf".to_owned()) };
    cx.pick(pick, move |session, path| {
        if let Some(map) = request.as_object_mut() {
            map.insert("output".to_owned(), json!(path));
        }
        let reply = session.query("font.proof", &request);
        told.borrow_mut().words = reply.err().map(|e| plain(&e)).unwrap_or_default();
        None
    });
}
