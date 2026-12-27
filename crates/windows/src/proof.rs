//! 22.2.6 Proof: sheets of the font as it is now, shown page by page and saved as PDF.

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine as _;
use egui::{Align, Color32, ColorImage, Layout, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button_if, check, icon_button, pick, text};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, gap, json, plain, size};
use glyphcraft_widgets::{Asked, form};

/// The sheets and the layout of the engine each one is.
const SHEETS: [(&str, &str); 6] = [
    ("All Glyphs", "palette"),
    ("Selected Glyphs", "outline"),
    ("Sizes", "waterfall"),
    ("Text", "text"),
    ("Features", "features"),
    ("Hints and Zones", "hints"),
];
const SELECTED: usize = 1;
const SIZES: usize = 2;
const TEXT: usize = 3;
/// The sizes of the sheet of sizes, in points.
const LADDER: [f64; 15] = [72.0, 60.0, 48.0, 36.0, 30.0, 24.0, 18.0, 14.0, 12.0, 10.0, 9.0, 8.0, 7.0, 6.0, 4.0];
const PAPERS: [(&str, [f64; 2]); 3] = [("US Letter", [612.0, 792.0]), ("A4", [595.276, 841.89]), ("A3", [841.89, 1190.551])];
/// The width of the choices at the left.
const CHOICES: f32 = 260.0;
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
    /// What the pages were asked for, and the revision of the font then.
    asked: Option<(Value, u64)>,
    told: Rc<RefCell<Told>>,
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
            *self = Proof { of: Some(doc.id), sheet: self.sheet, paper: self.paper, text: std::mem::take(&mut self.text), ..Proof::default() };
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
    }
}

impl Proof {
    /// The request for the pages, or why there is nothing to ask for.
    fn request(&self, cx: &Cx<'_>, styles: &[&Value]) -> Result<Value, &'static str> {
        let [short, long] = PAPERS.get(self.paper).map_or([612.0, 792.0], |paper| paper.1);
        let page = if self.landscape { [long, short] } else { [short, long] };
        let layout = SHEETS.get(self.sheet).map_or("palette", |sheet| sheet.1);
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

    fn choices(&mut self, ui: &mut Ui, cx: &Cx<'_>, styles: &[&Value]) {
        let sheets: Vec<String> = SHEETS.iter().map(|one| one.0.to_owned()).collect();
        form::row(ui, "Sheet", |ui| {
            if let Some(at) = pick(ui, "Sheet", self.sheet, &sheets, 160.0) {
                self.sheet = at;
                self.page = 0;
            }
        });
        let names: Vec<String> = styles.iter().filter_map(|one| one.get("label").and_then(Value::as_str).map(str::to_owned)).collect();
        form::row(ui, "Style", |ui| {
            if let Some(at) = pick(ui, "Style", self.style, &names, 160.0) {
                self.style = at;
            }
        });
        let papers: Vec<String> = PAPERS.iter().map(|one| one.0.to_owned()).collect();
        form::row(ui, "Paper", |ui| {
            if let Some(at) = pick(ui, "Paper", self.paper, &papers, 160.0) {
                self.paper = at;
            }
        });
        if self.sheet == SIZES || self.sheet == TEXT {
            form::row(ui, "Text", |ui| {
                if let Some(words) = text(ui, "Text", &self.text, true, 160.0) {
                    self.text = words;
                }
            });
        }
        form::row(ui, "", |ui| {
            if let Some(on) = check(ui, "Landscape", self.landscape) {
                self.landscape = on;
            }
        });
        form::row(ui, "", |ui| {
            if let Some(on) = check(ui, "Color", self.color.unwrap_or(true)) {
                self.color = Some(on);
            }
        });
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
        let room = vec2(ui.available_width(), ui.available_height() - size::CONTROL - gap::S);
        let of = (told.count, self.page);
        if self.drawn.as_ref().is_none_or(|(count, page, _)| (*count, *page) != of) {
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

fn make(cx: &Cx<'_>, told: Rc<RefCell<Told>>, request: Value) {
    told.borrow_mut().words.clear();
    cx.work(move |session, _, _| {
        let made = session.query("font.proof", &request).map_err(|e| plain(&e)).and_then(|reply| made(&reply));
        let mut told = told.borrow_mut();
        told.count = told.count.wrapping_add(1);
        told.made = Some(made);
        None
    });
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
