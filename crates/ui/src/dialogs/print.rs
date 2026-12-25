//! File › Print… (`file.print`): the active font's proof pages, sent to a printer or saved as a PDF file.
//!
//! The pages are `font.proof` with `document`, made in memory as a PDF by a job of the host, off the window's thread
//! (`glyphcraft_engine::cmd::proof::document_proof`). One job runs at a time; what changes meanwhile is made when it
//! lands. The dialog shows the pages one at a time (`glyphcraft_io_pdf::render_pdf_page`) and prints the very bytes it
//! shows. The printer, the copies, two-sided and
//! grayscale printing are the suite's print panel (`craft::print::ui`, decision 0008), and the job goes through the
//! app's [`PrintHost`](crate::app::print_host::PrintHost). The browser build has no printers and saves PDF only.
//!
//! | Control | Posts `file.print` with |
//! |---|---|
//! | Layout, Style, Paper | `{layout}`, `{master}` or `{instance}`, `{paper}` |
//! | Landscape, Page Titles | `{landscape}`, `{header}` |
//! | Color, when the font has colors | `{color}` |
//! | Selected Glyphs Only | `{glyphs: "selected"}` or `{glyphs: "all"}` |
//! | Text, Point Size | `{text}`, `{pointSize}` |
//! | Save as PDF… | `{saveAs: true}`: the window asks for the file |
//! | Done | `{close: true}` |
//!
//! Proof opens it with the page that shows there (`{layout: "placed", placed}`): lines, columns and styles are those of the
//! screen, so of the choices above the layout and Color remain. Another layout drops the page.
//!
//! Print sends the job and keeps the dialog open for the spooler's answer.

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use craft::ui::buttons::Button;
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _};
use craft::ui::dialog::{Dialog, DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::pickers::Select;
use craft::ui::primitives::TextureCache;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::text::{NumberField, TextField};
use egui::{Align, Color32, ColorImage, Layout, Pos2, Rect, Sense, TextureOptions, Ui, UiBuilder, Vec2};
use glyphcraft_engine::cmd::proof::{self, KeptBuild};
use glyphcraft_engine::color::layers::{GlyphColor, glyph_color};
use glyphcraft_engine::color_drawing::master_color;
use glyphcraft_engine::file_access::{self, Reader, Scope};
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use super::fonts::{self, Undo};
use super::late_text::LateText;
use super::windows;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};
use crate::panels::widgets::{self, labelled};
use crate::places::kit::way::{self, Way};
use crate::shell::commands::{Module, UiCommand};

craft::ui::words! {
    /// The words of the Print dialog.
    pub struct PrintWords {
        title: "glyphcraftPrint.title" = "Print";
        layout: "glyphcraftPrint.layout" = "Layout";
        font_chart: "glyphcraftPrint.fontChart" = "Font Chart";
        glyph_per_page: "glyphcraftPrint.glyphPerPage" = "One Glyph per Page";
        glyph_waterfall: "glyphcraftPrint.glyphWaterfall" = "Waterfall";
        sample_text: "glyphcraftPrint.sampleText" = "Sample Text";
        /// The page that shows in Proof.
        proof_page: "glyphcraftPrint.proofPage" = "Proof Page";
        style: "glyphcraftPrint.style" = "Style";
        paper: "glyphcraftPrint.paper" = "Paper";
        letter: "glyphcraftPrint.letter" = "US Letter";
        a4: "glyphcraftPrint.a4" = "A4";
        a3: "glyphcraftPrint.a3" = "A3";
        landscape: "glyphcraftPrint.landscape" = "Landscape";
        header: "glyphcraftPrint.header" = "Page Titles";
        color: "glyphcraftPrint.color" = "Color";
        selected_only: "glyphcraftPrint.selectedOnly" = "Selected Glyphs Only";
        text: "glyphcraftPrint.text" = "Text";
        point_size: "glyphcraftPrint.pointSize" = "Point Size";
        /// For a screen reader.
        preview: template "glyphcraftPrint.preview" = "Page preview: {font} {page}";
        preview_note: "glyphcraftPrint.previewNote" = "The preview leaves out the labels set in the printer's own font.";
        making: "glyphcraftPrint.making" = "Making the pages…";
        previous: "glyphcraftPrint.previous" = "Previous Page";
        next: "glyphcraftPrint.next" = "Next Page";
        page: template "glyphcraftPrint.page" = "Page {page} of {pages}";
        print: "glyphcraftPrint.print" = "Print";
        save: "glyphcraftPrint.save" = "Save as PDF…";
        done: "glyphcraftPrint.done" = "Done";
        no_printing: "glyphcraftPrint.noPrinting" = "Printing needs the desktop app. Save the pages as a PDF file here.";
        finding: "glyphcraftPrint.finding" = "Looking for printers…";
        no_printers: "glyphcraftPrint.noPrinters" = "No printer was found. Save the pages as a PDF file, or add a printer and press Refresh.";
        discovery_failed: "glyphcraftPrint.discoveryFailed" = "The list of printers could not be read.";
        sending: "glyphcraftPrint.sending" = "Sending the pages to the printer…";
        sent: template "glyphcraftPrint.sent" = "Sent to the printer: {receipt}";
        failed: template "glyphcraftPrint.failed" = "The pages were not printed: {error}";
        stopped: "glyphcraftPrint.stopped" = "The print job stopped without an answer.";
    }
}

pub const ID: &str = "file.print";
/// Longest text the dialog and the command take, in bytes.
const MAX_TEXT: usize = 16 << 10;
/// Most glyphs one job names.
const MAX_GLYPHS: usize = 65_535;
/// Most runs of a sample text, and most features of one: what `font.proof` takes.
const MAX_RUNS: usize = 256;
const MAX_RUN_FEATURES: usize = 64;
/// The point sizes the dialog and the command take.
const POINT_SIZES: std::ops::RangeInclusive<f64> = 4.0..=720.0;
/// The sizes of the waterfall, in points, largest first.
const LADDER: [f64; 15] = [72.0, 60.0, 48.0, 36.0, 30.0, 24.0, 18.0, 14.0, 12.0, 10.0, 9.0, 8.0, 7.0, 6.0, 4.0];
/// Rows of the text field.
const TEXT_LINES: usize = 4;
/// The preview's room, in points: a page fits inside it.
const PREVIEW: Vec2 = Vec2::new(300.0, 300.0);
/// The widths of the three columns of the dialog, the preview, what the pages show and the printer; the room between them;
/// and the height all have at least. The window takes its size from the body when it opens, before there are pages, so
/// the body has its room from the start.
const COLUMNS: [f32; 3] = [PREVIEW.x, 270.0, 340.0];
const BETWEEN: f32 = 16.0;
/// The least width of the last column.
const LEAST_COLUMN: f32 = 240.0;
const HEIGHT: f32 = 400.0;
/// Pixels per point of the preview's picture, against the size it is shown at.
const PREVIEW_DENSITY: f64 = 2.0;
/// Most pixels of the preview's picture.
const PREVIEW_PIXELS: u64 = 1 << 21;

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[UiCommand {
    id: ID,
    label: "Print…",
    menu: &["File"],
    shortcut: Some("Cmd+P"),
    params: "{layout?: \"fontChart\"|\"glyphPerPage\"|\"glyphWaterfall\"|\"sampleText\"|\"placed\" (default fontChart), glyphs?: [name]|\"selected\"|\"all\" (the Font View selection or every glyph; default every glyph for the chart and the sample text, else the selection), text?: string (the waterfall's and the sample's text; without it the glyphs' characters, else the proof's own sample), pointSize?: number (4 to 720, the sample text's size, default 24), runs?: [{text, size, features?: [tag, or -tag for off]}] (the sample text as runs of their own size, in place of text and pointSize; at most 256, dropped by a later layout or text), placed?: {styles, sheets} (with the layout placed: pages that are set already, as font.proof takes them; they have their own styles, so of the other choices only paper, landscape and color apply; dropped by a later layout), master?: id|name, instance?: name (default the default master), paper?: \"letter\"|\"a4\"|\"a3\", landscape?: bool, header?: bool (a title on each page, default true), color?: bool (letters with color layers in their colors, default true; one glyph per page stays an outline), output?: path, saveAs?: bool, close?: bool} opens the Print dialog on the active font's proof pages (font.proof with document), or changes the open dialog; what is left out stays as it was. output writes the pages as a PDF file instead; saveAs asks for that file in the window; close closes the dialog. The pages are made in the background: ui.inspect reports the dialog under `print`: {open, layout, glyphs, making (true until the pages are the ones asked for), pages, font, error}",
}];

/// What the pages show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageLayout {
    /// A chart of the glyphs.
    #[default]
    FontChart,
    /// One glyph per page, at page size.
    GlyphPerPage,
    /// A line at each size of a ladder.
    GlyphWaterfall,
    /// A text.
    SampleText,
    /// Pages that were set elsewhere: the page of Proof.
    Placed,
}

impl PageLayout {
    /// The layouts the dialog can turn to.
    const ALL: [PageLayout; 4] = [PageLayout::FontChart, PageLayout::GlyphPerPage, PageLayout::GlyphWaterfall, PageLayout::SampleText];

    /// Its name in the parameters.
    pub fn name(self) -> &'static str {
        match self {
            PageLayout::FontChart => "fontChart",
            PageLayout::GlyphPerPage => "glyphPerPage",
            PageLayout::GlyphWaterfall => "glyphWaterfall",
            PageLayout::SampleText => "sampleText",
            PageLayout::Placed => "placed",
        }
    }

    /// The layout of `font.proof` that draws it.
    fn proof(self) -> &'static str {
        match self {
            PageLayout::FontChart => "palette",
            PageLayout::GlyphPerPage => "outline",
            PageLayout::GlyphWaterfall => "waterfall",
            PageLayout::SampleText => "text",
            PageLayout::Placed => "placed",
        }
    }

    fn label(self, words: &PrintWords) -> &Label {
        match self {
            PageLayout::FontChart => &words.font_chart,
            PageLayout::GlyphPerPage => &words.glyph_per_page,
            PageLayout::GlyphWaterfall => &words.glyph_waterfall,
            PageLayout::SampleText => &words.sample_text,
            PageLayout::Placed => &words.proof_page,
        }
    }

    /// Whether the layout reads a text.
    fn has_text(self) -> bool {
        matches!(self, PageLayout::GlyphWaterfall | PageLayout::SampleText)
    }

    /// Whether the layout shows the Font View selection when nothing says which glyphs.
    fn prefers_selection(self) -> bool {
        matches!(self, PageLayout::GlyphPerPage | PageLayout::GlyphWaterfall)
    }
}

/// A paper size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Paper {
    #[default]
    Letter,
    A4,
    A3,
}

impl Paper {
    const ALL: [Paper; 3] = [Paper::Letter, Paper::A4, Paper::A3];

    pub fn name(self) -> &'static str {
        match self {
            Paper::Letter => "letter",
            Paper::A4 => "a4",
            Paper::A3 => "a3",
        }
    }

    /// Its width and height in points, upright.
    fn points(self) -> [f64; 2] {
        match self {
            Paper::Letter => [612.0, 792.0],
            Paper::A4 => [595.276, 841.89],
            Paper::A3 => [841.89, 1190.551],
        }
    }

    fn label(self, words: &PrintWords) -> &Label {
        match self {
            Paper::Letter => &words.letter,
            Paper::A4 => &words.a4,
            Paper::A3 => &words.a3,
        }
    }
}

/// The master or instance the pages show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// The default master.
    #[default]
    Default,
    /// The master with this id or name.
    Master(String),
    /// The static instance with this name (`#n` for an unnamed one).
    Instance(String),
}

/// What the dialog prints.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub layout: PageLayout,
    /// The glyphs shown; empty is every glyph.
    pub glyphs: Vec<String>,
    pub text: String,
    pub point_size: f64,
    /// The sample text as paragraphs of their own size and features, in place of `text` and `point_size`.
    pub runs: Vec<Run>,
    /// The pages of the layout [`PageLayout::Placed`], as `font.proof` takes them.
    pub placed: Option<Arc<Value>>,
    pub style: Style,
    pub paper: Paper,
    pub landscape: bool,
    pub header: bool,
    /// Letters with colors are printed in them.
    pub color: bool,
}

/// A part of the sample text, as `font.proof` takes it in `runs`.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    /// Points per em.
    pub size: f64,
    /// Tags switched on, or off with a leading `-`.
    pub features: Vec<String>,
}

impl Run {
    fn read(value: &Value) -> Result<Run, String> {
        let text = text_of(value, "text")?.ok_or("each of `runs` needs `text`")?.to_string();
        let size = given(value, "size").and_then(Value::as_f64).filter(|s| POINT_SIZES.contains(s));
        let size = size.ok_or("each of `runs` needs `size`, from 4 to 720")?;
        let features = match given(value, "features") {
            None => Vec::new(),
            Some(list) => {
                let names = list.as_array().map(|a| a.iter().filter_map(|f| f.as_str().map(str::to_string)).collect::<Vec<_>>());
                names.filter(|n| n.len() <= MAX_RUN_FEATURES).ok_or("`features` of a run holds at most 64 tags")?
            }
        };
        Ok(Run { text, size, features })
    }
}

impl Default for Setup {
    fn default() -> Self {
        Setup {
            layout: PageLayout::default(),
            glyphs: Vec::new(),
            text: String::new(),
            point_size: 24.0,
            runs: Vec::new(),
            placed: None,
            style: Style::default(),
            paper: Paper::default(),
            landscape: false,
            header: true,
            color: true,
        }
    }
}

fn given<'v>(params: &'v Value, key: &str) -> Option<&'v Value> {
    params.get(key).filter(|v| !v.is_null())
}

fn flag(params: &Value, key: &str) -> Result<Option<bool>, String> {
    given(params, key).map(|v| v.as_bool().ok_or_else(|| format!("`{key}` must be true or false"))).transpose()
}

fn text_of<'v>(params: &'v Value, key: &str) -> Result<Option<&'v str>, String> {
    given(params, key).map(|v| v.as_str().ok_or_else(|| format!("`{key}` must be text"))).transpose()
}

impl Setup {
    /// Takes what `params` give; `selected` is the Font View selection.
    pub fn read(&mut self, params: &Value, selected: &[String]) -> Result<(), String> {
        let layout = text_of(params, "layout")?;
        if let Some(name) = layout {
            let found = PageLayout::ALL.into_iter().chain([PageLayout::Placed]).find(|l| l.name() == name);
            self.layout = found.ok_or("`layout` must be \"fontChart\", \"glyphPerPage\", \"glyphWaterfall\", \"sampleText\" or \"placed\"")?;
        }
        if let Some(placed) = given(params, "placed") {
            if self.layout != PageLayout::Placed {
                return Err("`placed` goes with the layout \"placed\"".into());
            }
            self.placed = Some(Arc::new(placed.clone()));
        } else if self.layout != PageLayout::Placed {
            self.placed = None;
        } else if self.placed.is_none() {
            return Err("the layout \"placed\" needs `placed`, the pages".into());
        }
        let preferred = |layout: PageLayout| if layout.prefers_selection() { selected.to_vec() } else { Vec::new() };
        match given(params, "glyphs") {
            None if layout.is_some() => self.glyphs = preferred(self.layout),
            None => {}
            Some(Value::String(word)) => {
                self.glyphs = match word.as_str() {
                    "all" => Vec::new(),
                    "selected" if selected.is_empty() => return Err("no glyph is selected".into()),
                    "selected" => selected.to_vec(),
                    _ => return Err("`glyphs` must be a list of names, \"selected\" or \"all\"".into()),
                };
            }
            Some(Value::Array(names)) => {
                let names: Option<Vec<String>> = names.iter().map(|n| n.as_str().map(str::to_string)).collect();
                self.glyphs = names.ok_or("`glyphs` holds glyph names")?;
            }
            Some(_) => return Err("`glyphs` must be a list of names, \"selected\" or \"all\"".into()),
        }
        if self.glyphs.len() > MAX_GLYPHS {
            return Err(format!("`glyphs` names at most {MAX_GLYPHS} glyphs"));
        }
        if let Some(text) = text_of(params, "text")? {
            if text.len() > MAX_TEXT {
                return Err(format!("`text` holds at most {MAX_TEXT} bytes"));
            }
            self.text = text.to_string();
        }
        if layout.is_some() || given(params, "text").is_some() {
            self.runs.clear();
        }
        if let Some(runs) = given(params, "runs") {
            let list = runs.as_array().filter(|l| l.len() <= MAX_RUNS).ok_or("`runs` holds at most 256 objects")?;
            let runs = list.iter().map(Run::read).collect::<Result<Vec<Run>, String>>()?;
            if runs.iter().map(|r| r.text.len()).fold(0usize, usize::saturating_add) > MAX_TEXT {
                return Err(format!("the texts of `runs` hold at most {MAX_TEXT} bytes together"));
            }
            self.runs = runs;
        }
        if let Some(size) = given(params, "pointSize") {
            self.point_size = size.as_f64().filter(|s| POINT_SIZES.contains(s)).ok_or("`pointSize` must be from 4 to 720")?;
        }
        match (text_of(params, "master")?, text_of(params, "instance")?) {
            (Some(_), Some(_)) => return Err("give `master` or `instance`, not both".into()),
            (Some(m), None) => self.style = Style::Master(m.to_string()),
            (None, Some(i)) => self.style = Style::Instance(i.to_string()),
            (None, None) => {}
        }
        if let Some(name) = text_of(params, "paper")? {
            let found = Paper::ALL.into_iter().find(|p| p.name() == name);
            self.paper = found.ok_or("`paper` must be \"letter\", \"a4\" or \"a3\"")?;
        }
        if let Some(on) = flag(params, "landscape")? {
            self.landscape = on;
        }
        if let Some(on) = flag(params, "header")? {
            self.header = on;
        }
        if let Some(on) = flag(params, "color")? {
            self.color = on;
        }
        Ok(())
    }

    /// The `font.proof` request for `font`'s pages, without an output.
    pub fn proof_params(&self, font: &Font) -> Map<String, Value> {
        let [short, long] = self.paper.points();
        let page = if self.landscape { [long, short] } else { [short, long] };
        let mut p = Map::new();
        p.insert("document".into(), json!(true));
        p.insert("layout".into(), json!(self.layout.proof()));
        p.insert("format".into(), json!("pdf"));
        p.insert("pageSize".into(), json!(page));
        p.insert("color".into(), json!(self.color));
        if let Some(placed) = self.placed.as_deref().filter(|_| self.layout == PageLayout::Placed) {
            p.insert("placed".into(), placed.clone());
            return p;
        }
        p.insert("header".into(), json!(self.header));
        match &self.style {
            Style::Default => {}
            Style::Master(m) => _ = p.insert("master".into(), json!(m)),
            Style::Instance(i) => _ = p.insert("instance".into(), json!(i)),
        }
        if !self.glyphs.is_empty() && self.layout != PageLayout::GlyphWaterfall {
            p.insert("glyphs".into(), json!(self.glyphs));
        }
        if self.layout == PageLayout::SampleText && !self.runs.is_empty() {
            let runs: Vec<Value> = self.runs.iter().map(|r| json!({"text": r.text, "size": r.size, "features": r.features})).collect();
            p.insert("runs".into(), json!(runs));
        } else if self.layout.has_text() {
            let text =
                if self.text.trim().is_empty() && self.layout == PageLayout::GlyphWaterfall { self.characters(font) } else { self.text.clone() };
            if !text.trim().is_empty() {
                p.insert("text".into(), json!(text));
            }
        }
        match self.layout {
            PageLayout::GlyphWaterfall => _ = p.insert("sizes".into(), json!(LADDER)),
            PageLayout::SampleText => _ = p.insert("size".into(), json!(self.point_size)),
            PageLayout::FontChart | PageLayout::GlyphPerPage | PageLayout::Placed => {}
        }
        p
    }

    /// The characters of the chosen glyphs, as many as the text takes.
    fn characters(&self, font: &Font) -> String {
        let mut text = String::new();
        for name in &self.glyphs {
            let encoded = font.glyph(name).and_then(|g| g.unicodes.first().copied()).and_then(char::from_u32).filter(|c| !c.is_control());
            if let Some(c) = encoded
                && text.len().saturating_add(c.len_utf8()) <= MAX_TEXT
            {
                text.push(c);
            }
        }
        text
    }
}

/// The pages the dialog shows and prints.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pages {
    pub pdf: Arc<Vec<u8>>,
    pub count: usize,
    /// The family and the master or instance.
    pub font: String,
}

/// The dialog's app state, in `GlyphCraftApp::printing`.
#[derive(Clone, Debug, Default)]
pub struct PrintState {
    pub open: bool,
    pub setup: Setup,
    pub pages: Option<Pages>,
    /// Why there are no pages.
    pub error: Option<String>,
    /// For whom `pages` were made, or `error` is.
    made_for: Reader,
    /// Moves whenever the pages are made again.
    generation: u64,
    /// The job that makes the pages.
    making: Option<Landing>,
    /// What the job makes is no longer what the dialog asks for.
    again: bool,
    /// For whom the pages are made: those that are made again later are for the same.
    scope: Scope,
    /// The font has something to print in color.
    colors: bool,
}

/// Where a job leaves the pages and the compiled font they show.
type Landing = Arc<Mutex<Option<(Result<Pages, String>, KeptBuild)>>>;

/// How often a frame looks for finished pages.
const POLL: std::time::Duration = std::time::Duration::from_millis(30);

/// Whether a letter of `font` has color layers, or its masters have colors to be layered in.
fn has_colors(font: &Font) -> bool {
    font.glyphs.iter().any(|glyph| glyph_color(glyph) != GlyphColor::None) || font.masters.iter().any(|m| master_color(m, false).is_some())
}

/// Makes the pages of the dialog's setup in the background, now or when those under way have landed. What they cannot
/// be made of is an error now.
fn make_pages(app: &mut GlyphCraftApp) -> Result<(), String> {
    let colors = app.session.font().is_ok_and(has_colors);
    app.printing.colors = colors;
    app.printing.scope = file_access::scope();
    if app.printing.making.is_some() {
        app.printing.again = true;
        return Ok(());
    }
    let params = app.printing.setup.proof_params(app.session.font().map_err(|e| e.to_string())?);
    let job = proof::document_proof(&mut app.session, Value::Object(params)).map_err(|e| e.to_string())?;
    let landing: Landing = Arc::default();
    let out = Arc::clone(&landing);
    let wake = app.window.clone();
    app.printing.making = Some(landing);
    let make = move || {
        let (made, build) = job.run();
        let pages = made.map_err(|e| e.to_string()).and_then(|r| pages_of(&r));
        if let Ok(mut slot) = out.lock() {
            *slot = Some((pages, build));
        }
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    };
    crate::jobs::spawn(&app.host, "print pages", make);
    land(app);
    Ok(())
}

/// Takes the pages that are made, and starts on newer ones when the dialog asks for other pages now.
fn land(app: &mut GlyphCraftApp) {
    let Some(landing) = app.printing.making.clone() else { return };
    // This copy and the state's; the job that has gone without an answer holds none.
    let gone = Arc::strong_count(&landing) <= 2;
    let landed = landing.lock().ok().and_then(|mut l| l.take());
    let made = match landed {
        Some((made, build)) => {
            proof::keep_build(&mut app.session, build);
            made
        }
        None if gone => Err("the pages could not be made".to_string()),
        None => return,
    };
    app.printing.making = None;
    if !app.printing.open {
        app.printing.again = false;
        return;
    }
    let made = if std::mem::take(&mut app.printing.again) {
        let scope = app.printing.scope.clone();
        match crate::control::within(app, &scope, |app| fonts::with(app, ID, make_pages).and_then(|made| made)) {
            Ok(()) => return,
            Err(e) => Err(e),
        }
    } else {
        made
    };
    show(app, made);
}

fn show(app: &mut GlyphCraftApp, made: Result<Pages, String>) {
    let st = &mut app.printing;
    st.generation = st.generation.wrapping_add(1);
    st.made_for = Reader::of(&st.scope);
    (st.pages, st.error) = match made {
        Ok(pages) => (Some(pages), None),
        Err(e) => (None, Some(e)),
    };
}

/// Has the state say that no dialog is open; pages under way for it are dropped as they land.
pub(super) fn put_away(app: &mut GlyphCraftApp) -> Undo {
    let blank = PrintState { setup: app.printing.setup.clone(), generation: app.printing.generation, ..PrintState::default() };
    let was = std::mem::replace(&mut app.printing, blank);
    Box::new(move |app| app.printing = was)
}

/// One frame's look at the pages under way.
pub fn logic(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    if app.printing.making.is_none() {
        return;
    }
    land(app);
    if app.printing.making.is_some() {
        ctx.request_repaint_after(POLL);
    }
}

/// The pages in an answer of `font.proof`.
fn pages_of(r: &Value) -> Result<Pages, String> {
    let proof = r.pointer("/proofs/0").ok_or("the proof made no pages")?;
    let data = proof.get("dataBase64").and_then(Value::as_str).ok_or("the proof kept no pages")?;
    let pdf = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("the pages cannot be read: {e}"))?;
    let count = proof.get("pages").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let font = proof.get("font").and_then(Value::as_str).unwrap_or_default().to_string();
    Ok(Pages { pdf: Arc::new(pdf), count, font })
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    if command.id != ID {
        return Err(format!("no print command `{}`", command.id));
    }
    let params = &command.params;
    if flag(params, "close")? == Some(true) {
        app.printing.open = false;
        app.printing.pages = None;
        app.printing.error = None;
        app.printing.again = false;
        return Ok(());
    }
    let selected: Vec<String> = app.view.tabs().selected().iter().take(MAX_GLYPHS).cloned().collect();
    let mut setup = app.printing.setup.clone();
    if !app.printing.open {
        // A new dialog shows the glyphs its layout prefers, of the document now active, in its default style and in color.
        setup.style = Style::default();
        setup.color = true;
        setup.runs.clear();
        // Pages that were set for an earlier dialog are of no use to this one.
        if setup.layout == PageLayout::Placed {
            setup.layout = PageLayout::default();
        }
        setup.glyphs = if setup.layout.prefers_selection() { selected.clone() } else { Vec::new() };
    }
    setup.read(params, &selected)?;
    if let Some(path) = text_of(params, "output")? {
        let mut proof = setup.proof_params(app.session.font().map_err(|e| e.to_string())?);
        proof.insert("output".into(), json!(path));
        app.run_command("font.proof", Value::Object(proof))?;
        app.status = format!("Saved {path}");
        return Ok(());
    }
    if flag(params, "saveAs")? == Some(true) {
        return Err("`saveAs` asks for a file in the window: give `output`".into());
    }
    let before = app.printing.clone();
    app.printing.setup = setup;
    if !app.printing.open {
        app.printing.open = true;
        app.printing.pages = None;
        app.printing.error = None;
        // No dialog opens on pages that cannot be made.
        return make_pages(app).inspect_err(|_| app.printing = before);
    }
    if let Err(e) = make_pages(app) {
        show(app, Err(e));
    }
    Ok(())
}

/// The `print` key of `ui.inspect`.
pub fn inspect(app: &GlyphCraftApp, state: &mut Map<String, Value>) {
    let st = &app.printing;
    let pages = st.pages.as_ref();
    let mut value = json!({
        "open": st.open,
        "layout": st.setup.layout.name(),
        "glyphs": st.setup.glyphs.len(),
    });
    // How somebody else's pages came out tells of the files the font includes: nothing is said of them.
    let own = |shown: bool, reader: &Reader| !shown || reader.tells_here();
    let told = !st.open || own(st.pages.is_some() || st.error.is_some(), &st.made_for) && Reader::of(&st.scope).tells_here();
    let made = if told {
        json!({
            "making": st.open && st.making.is_some(),
            "pages": pages.map_or(0, |p| p.count),
            "font": pages.map(|p| p.font.as_str()),
            "error": st.error,
        })
    } else {
        json!({"making": null, "pages": null, "font": null, "error": glyphcraft_engine::file_access::TO_THE_PERSON})
    };
    if let (Value::Object(value), Value::Object(made)) = (&mut value, made) {
        value.extend(made);
    }
    state.insert("print".into(), value);
}

/// What the dialog shows.
#[derive(Clone, Debug, Default)]
pub struct PrintModel {
    pub setup: Setup,
    /// Every master and static instance, by its place in the pop-up.
    pub styles: Vec<(Style, String)>,
    /// The default master's place among them.
    pub default_style: usize,
    /// How many glyphs the Font View has selected.
    pub selected: usize,
    pub pages: Option<Pages>,
    pub error: Option<String>,
    /// Pages are made that are not shown yet.
    pub making: bool,
    /// The font has something to print in color.
    pub colors: bool,
    generation: u64,
}

impl PrintModel {
    fn of(app: &GlyphCraftApp) -> Option<PrintModel> {
        let st = &app.printing;
        let font = app.session.font().ok().filter(|_| st.open)?;
        let masters = font.masters.iter().map(|m| (Style::Master(m.id.clone()), m.name.clone()));
        let instances = font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none()).map(|(n, i)| {
            let label = if i.name.is_empty() { format!("#{n}") } else { i.name.clone() };
            (Style::Instance(label.clone()), label)
        });
        Some(PrintModel {
            setup: st.setup.clone(),
            styles: masters.chain(instances).collect(),
            default_style: font.default_master().ok().and_then(|d| font.masters.iter().position(|m| m.id == d.id)).unwrap_or(0),
            selected: crate::shell::tabs::selected(app).len(),
            pages: st.pages.clone(),
            error: st.error.clone(),
            making: st.making.is_some(),
            colors: st.colors,
            generation: st.generation,
        })
    }

    /// The place of the shown style in the pop-up. A master may be named by its name as well as its id.
    fn style(&self) -> Option<usize> {
        match &self.setup.style {
            Style::Default => Some(self.default_style),
            Style::Master(m) => self.styles.iter().position(|(s, label)| matches!(s, Style::Master(id) if id == m || label == m)),
            Style::Instance(_) => self.styles.iter().position(|(s, _)| *s == self.setup.style),
        }
    }
}

/// A page drawn for the preview, or why it cannot be.
#[derive(Clone)]
struct Drawn {
    of: (u64, usize),
    picture: Result<Arc<ColorImage>, String>,
}

/// The preview: the page shown and its picture.
#[derive(Default)]
pub struct Preview {
    page: usize,
    drawn: Option<Drawn>,
}

impl Preview {
    /// The picture of the shown page, drawn when the pages or the page changed.
    fn picture(&mut self, pages: &Pages, generation: u64) -> Result<Arc<ColorImage>, String> {
        self.page = self.page.min(pages.count.saturating_sub(1));
        let of = (generation, self.page);
        match &self.drawn {
            Some(drawn) if drawn.of == of => drawn.picture.clone(),
            _ => {
                let picture = draw(&pages.pdf, self.page);
                self.drawn = Some(Drawn { of, picture: picture.clone() });
                picture
            }
        }
    }
}

fn draw(pdf: &[u8], page: usize) -> Result<Arc<ColorImage>, String> {
    // The density counts against the longest side a page has here, so every paper is drawn at about the same size.
    let density = PREVIEW_DENSITY * f64::from(PREVIEW.y) / 1190.551;
    let drawn = glyphcraft_io_pdf::render_pdf_page(pdf, page, density, PREVIEW_PIXELS).map_err(|e| format!("The page cannot be shown: {e}"))?;
    let size = [drawn.image.width as usize, drawn.image.height as usize];
    if size.iter().product::<usize>().checked_mul(4) != Some(drawn.image.pixels.len()) {
        return Err("The page cannot be shown: its picture is incomplete".into());
    }
    Ok(Arc::new(ColorImage::from_rgba_unmultiplied(size, &drawn.image.pixels)))
}

fn post(params: Value) -> Msg {
    Msg::Shell(CommandRef::with_params(ID, params))
}

/// The preview half: the page, its place among the pages, and the buttons to the pages beside it.
pub fn preview_view(ui: &mut Ui, m: &PrintModel, preview: &mut Preview) {
    let (words, t) = (Env::of(ui).words::<PrintWords>(), Tongue::of(ui));
    let Some(pages) = &m.pages else {
        let waiting = if m.making { words.making.clone() } else { Label::from(String::new()) };
        Text::new(m.error.as_ref().map_or(waiting, |error| Label::from(plain_text::refusal(&t, error, None)))).show(ui);
        return;
    };
    match preview.picture(pages, m.generation) {
        Ok(picture) => {
            let (rect, response) = ui.allocate_exact_size(PREVIEW, Sense::hover());
            let name = words.preview.fill(&[("font", &pages.font), ("page", &t.count(preview.page.saturating_add(1)))]);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name.clone()));
            if ui.is_rect_visible(rect) {
                let [w, h] = picture.size.map(|s| s as f32);
                let scale = (rect.width() / w.max(1.0)).min(rect.height() / h.max(1.0));
                let page = Rect::from_center_size(rect.center(), Vec2::new(w, h) * scale);
                // Paper is white in every theme.
                ui.painter().rect_filled(page, 0.0, Color32::WHITE);
                let key = ("glyphcraftPrintPreview", m.generation, preview.page);
                let texture = TextureCache::texture_with(ui.ctx(), key, TextureOptions::LINEAR, || picture.as_ref().clone());
                ui.painter().image(texture, page, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
        }
        Err(why) => _ = Text::new(plain_text::refusal(&t, &why, None)).show(ui),
    }
    if m.making {
        Text::new(words.making.clone()).shade(Shade::Muted).show(ui);
    }
    let last = pages.count.saturating_sub(1);
    let _ = Row::new().show(ui, |ui, _| {
        if Button::new(words.previous.clone()).enabled(preview.page > 0).show(ui).clicked() {
            preview.page = preview.page.saturating_sub(1);
        }
        let (page, count) = (t.count(preview.page.saturating_add(1)), t.count(pages.count));
        Text::new(words.page.fill(&[("page", page.as_str()), ("pages", count.as_str())])).show(ui);
        if Button::new(words.next.clone()).enabled(preview.page < last).show(ui).clicked() {
            preview.page = preview.page.saturating_add(1).min(last);
        }
    });
    Text::new(words.preview_note.clone()).shade(Shade::Muted).show(ui);
}

/// The page half: what the pages show. Edits are posted as `file.print` with what changed.
pub fn setup_view(ui: &mut Ui, m: &PrintModel, text: &mut LateText, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<PrintWords>();
    let setup = &m.setup;
    let placed = (setup.layout == PageLayout::Placed).then_some(PageLayout::Placed);
    let layouts: Vec<Entry<PageLayout>> = placed.into_iter().chain(PageLayout::ALL).map(|l| Entry::new(l, l.label(&words).clone())).collect();
    let picked =
        labelled(ui, &words.layout, |ui| Select::new(words.layout.clone(), Bind::given(setup.layout), &layouts).show(ui).events.committed().copied());
    if let Some(layout) = picked.flatten().filter(|l| *l != setup.layout) {
        sent.push(post(json!({"layout": layout.name()})));
    }
    // An outline page shows how a letter is drawn, not its colors.
    let color = (m.colors && setup.layout != PageLayout::GlyphPerPage).then_some((&words.color, setup.color, "color"));
    // The styles, the paper and the glyphs of a page that is set already are chosen where it was set.
    if placed.is_some() {
        switches(ui, color, sent);
        return;
    }
    let styles: Vec<Entry<usize>> = m.styles.iter().enumerate().map(|(i, (_, label))| Entry::new(i, label.clone())).collect();
    if let Some(now) = m.style() {
        let picked =
            labelled(ui, &words.style, |ui| Select::new(words.style.clone(), Bind::given(now), &styles).show(ui).events.committed().copied());
        match picked.flatten().filter(|at| *at != now).and_then(|at| m.styles.get(at)) {
            Some((Style::Master(id), _)) => sent.push(post(json!({"master": id}))),
            Some((Style::Instance(name), _)) => sent.push(post(json!({"instance": name}))),
            Some((Style::Default, _)) | None => {}
        }
    }
    let papers: Vec<Entry<Paper>> = Paper::ALL.into_iter().map(|p| Entry::new(p, p.label(&words).clone())).collect();
    let picked =
        labelled(ui, &words.paper, |ui| Select::new(words.paper.clone(), Bind::given(setup.paper), &papers).show(ui).events.committed().copied());
    if let Some(paper) = picked.flatten().filter(|p| *p != setup.paper) {
        sent.push(post(json!({"paper": paper.name()})));
    }
    let page = [(&words.landscape, setup.landscape, "landscape"), (&words.header, setup.header, "header")];
    switches(ui, page.into_iter().chain(color), sent);
    let only = !setup.glyphs.is_empty();
    let out = Checkbox::new(Bind::given(only)).label(words.selected_only.clone()).enabled(only || m.selected > 0).show(ui);
    if let Some(next) = out.events.committed().copied().filter(|next| *next != only) {
        sent.push(post(json!({"glyphs": if next { "selected" } else { "all" }})));
    }
    // A page made of runs is written where it came from.
    let runs = setup.layout == PageLayout::SampleText && !setup.runs.is_empty();
    if setup.layout.has_text() && !runs {
        let typed = labelled(ui, &words.text, |ui| {
            let mut typed = text.over(&setup.text);
            let _ = TextField::new(words.text.clone(), Bind::bound(&mut typed)).lines(TEXT_LINES).limit(MAX_TEXT).escape_keeps().show(ui);
            text.typed(typed)
        });
        if let Some(text) = typed.flatten() {
            sent.push(post(json!({"text": text})));
        }
    }
    if setup.layout == PageLayout::SampleText && !runs {
        let typed = labelled(ui, &words.point_size, |ui| {
            let field = NumberField::new(words.point_size.clone(), Bind::given(Some(setup.point_size)));
            widgets::clearable(ui, field.range(POINT_SIZES), Some(setup.point_size))
        });
        if let Some(Some(widgets::NumberEdit::Set(size))) = typed
            && POINT_SIZES.contains(&size)
        {
            sent.push(post(json!({"pointSize": size})));
        }
    }
}

/// Check boxes by their label, whether they are on, and the parameter each sets.
fn switches<'w>(ui: &mut Ui, boxes: impl IntoIterator<Item = (&'w Label, bool, &'static str)>, sent: &mut Vec<Msg>) {
    for (label, on, key) in boxes {
        let out = Checkbox::new(Bind::given(on)).label(label.clone()).id_salt(("glyphcraftPrint", key)).show(ui);
        if let Some(next) = out.events.committed().copied().filter(|next| *next != on) {
            let mut p = Map::new();
            p.insert(key.into(), json!(next));
            sent.push(post(Value::Object(p)));
        }
    }
}

/// The printer half of the dialog: the suite's print panel over the app's print service.
#[cfg(not(target_arch = "wasm32"))]
mod printer {
    use std::sync::Arc;

    use craft::print::ui::{Discover, Feedback, State};
    use craft::ui::contract::Show as _;
    use craft::ui::display::Text;
    use craft::ui::runtime::env::{Env, Label};
    use egui::Ui;

    use super::PrintWords;
    use crate::app::GlyphCraftApp;
    use crate::app::plain_text;
    use crate::app::print_host::PrintHost;
    use crate::app::tongue::Tongue;

    pub struct PrinterHalf {
        state: State,
        service: Option<Arc<dyn PrintHost>>,
    }

    impl PrinterHalf {
        pub fn new(service: Option<Arc<dyn PrintHost>>) -> Self {
            PrinterHalf { state: State::default(), service }
        }

        pub fn of(app: &GlyphCraftApp) -> Self {
            PrinterHalf::new(app.print_host.clone())
        }

        /// Shows the panel and the latest feedback; whether a job can start.
        pub fn show(&mut self, ui: &mut Ui) -> bool {
            let words = Env::of(ui).words::<PrintWords>();
            let Some(service) = self.service.clone() else {
                Text::new(words.no_printing.clone()).show(ui);
                return false;
            };
            let discover: Discover = Box::new(move || service.printers());
            let _ = self.state.run(ui, &discover);
            if let Some(message) = &self.state.message {
                Text::new(feedback(&words, &Tongue::of(ui), message)).show(ui);
            }
            self.state.ready()
        }

        /// Sends `pdf`; nothing happens while a job runs.
        pub fn print(&mut self, pdf: Vec<u8>) {
            let Some(service) = self.service.clone().filter(|_| self.state.ready()) else { return };
            let job = service.print(pdf, self.state.settings.clone());
            // `ready` is false while a job runs, so the receiver is always taken.
            let _ = self.state.begin(job);
        }
    }

    fn feedback(words: &PrintWords, t: &Tongue, message: &Feedback) -> Label {
        match message {
            Feedback::FindingPrinters => words.finding.clone(),
            Feedback::NoPrinters => words.no_printers.clone(),
            Feedback::DiscoveryFailed => words.discovery_failed.clone(),
            Feedback::Submitting => words.sending.clone(),
            Feedback::Submitted(receipt) => words.sent.fill(&[("receipt", receipt.as_str())]).into(),
            Feedback::Failed(error) => words.failed.fill(&[("error", &plain_text::reason(t, error.as_str(), None))]).into(),
            Feedback::WorkerStopped => words.stopped.clone(),
            _ => Label::from(String::new()),
        }
    }
}

/// The browser build prints nothing.
#[cfg(target_arch = "wasm32")]
mod printer {
    use craft::ui::contract::Show as _;
    use craft::ui::display::Text;
    use craft::ui::runtime::env::Env;
    use egui::Ui;

    pub struct PrinterHalf;

    impl PrinterHalf {
        pub fn of(_: &crate::app::GlyphCraftApp) -> Self {
            PrinterHalf
        }

        pub fn show(&mut self, ui: &mut Ui) -> bool {
            let words = Env::of(ui).words::<super::PrintWords>();
            Text::new(words.no_printing.clone()).show(ui);
            false
        }

        pub fn print(&mut self, _: Vec<u8>) {}
    }
}

pub use printer::PrinterHalf;

/// The dialog's body: the preview, what the pages show, the printer, Print and Save as PDF….
pub fn view(ui: &mut Ui, m: &PrintModel, preview: &mut Preview, text: &mut LateText, printer: &mut PrinterHalf, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<PrintWords>();
    // A window too small for the dialog takes it from the last column, whose texts wrap.
    let lacks = if ui.is_sizing_pass() { 0.0 } else { (COLUMNS.iter().sum::<f32>() + 2.0 * BETWEEN - ui.available_width()).max(0.0) };
    let [first, second, third] = COLUMNS;
    let third = (third - lacks).max(LEAST_COLUMN);
    let wide = first + second + third + 2.0 * BETWEEN;
    let (room, _) = ui.allocate_exact_size(Vec2::new(wide, HEIGHT), Sense::hover());
    let mut low = room.bottom();
    let mut column = |ui: &mut Ui, left: f32, wide: f32, name: &str, add: &mut dyn FnMut(&mut Ui)| {
        let rect = Rect::from_min_size(room.min + Vec2::new(left, 0.0), Vec2::new(wide, HEIGHT));
        let layout = way::layout(Layout::top_down(Align::Min));
        let mut child = ui.new_child(UiBuilder::new().max_rect(Way::of(room).rect(rect)).layout(layout).id_salt(name));
        let _ = Stack::new().show(&mut child, |ui, _| add(ui));
        low = low.max(child.min_rect().bottom());
    };
    column(ui, 0.0, first, "preview", &mut |ui| preview_view(ui, m, preview));
    column(ui, first + BETWEEN, second, "setup", &mut |ui| setup_view(ui, m, text, sent));
    column(ui, first + second + 2.0 * BETWEEN, third, "printer", &mut |ui| {
        let ready = printer.show(ui);
        let _ = Row::new().show(ui, |ui, _| {
            let can_print = ready && m.pages.is_some() && !m.making;
            if Button::new(words.print.clone()).enabled(can_print).show(ui).clicked()
                && can_print
                && let Some(pages) = &m.pages
            {
                printer.print(pages.pdf.as_ref().clone());
            }
            if Button::new(words.save.clone()).enabled(m.pages.is_some()).show(ui).clicked() {
                sent.push(post(json!({"saveAs": true})));
            }
        });
    });
    // A column that needs more, as with a long text in another language, makes the body higher.
    if low > room.bottom() {
        ui.allocate_space(Vec2::new(wide, low - room.bottom()));
    }
}

/// The Print dialog on the window's host.
pub struct PrintDialog {
    pub model: PrintModel,
    preview: Preview,
    /// The text field, as it is typed.
    text: LateText,
    printer: PrinterHalf,
    /// What the person did, until the dialog module takes it.
    outbox: Vec<Msg>,
    closing: bool,
    open: bool,
}

impl StackDialog for PrintDialog {
    type Result = ();

    fn id(&self) -> DialogId {
        dialog_id("glyphcraftPrint")
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<()>> {
        if self.closing {
            return Some(DialogResult::Cancel);
        }
        let words = Env::of(ui).words::<PrintWords>();
        let PrintDialog { model, preview, text, printer, outbox, open, .. } = self;
        let dialog = Dialog::new(words.title.clone()).opened(Bind::bound(open)).buttons([FooterButton::new(words.done.clone(), DialogRole::Accept)]);
        let shown = windows::dialog(ui, "print", dialog).show(ui, |ui, _| view(ui, model, preview, text, printer, outbox));
        shown.output.closed.map(|_| DialogResult::Ok(()))
    }
}

/// Opens, refreshes or closes the dialog to match [`PrintState`], and posts what the person did.
pub fn run_dialog(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if host.take::<PrintDialog>().is_some() && app.printing.open {
        app.sent.push(post(json!({"close": true})));
        app.printing.open = false;
    }
    let model = PrintModel::of(app);
    match (host.get_mut::<PrintDialog>(), model) {
        (Some(dialog), model) => {
            app.sent.append(&mut dialog.outbox);
            match model {
                Some(model) => dialog.model = model,
                // Closed by a command, or the document is gone.
                None => {
                    app.printing.open = false;
                    dialog.closing = true;
                }
            }
        }
        (None, Some(model)) => {
            let printer = PrinterHalf::of(app);
            host.open(PrintDialog {
                model,
                preview: Preview::default(),
                text: LateText::default(),
                printer,
                outbox: Vec::new(),
                closing: false,
                open: true,
            });
        }
        (None, None) => {}
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, channel};

    use craft::host::Host;
    use craft::print::ui::{Destination, Printer, Settings, Submission};
    use craft::ui::testing::Fixture;
    use glyphcraft_engine::Session;

    use super::*;
    use crate::app::APP;
    use crate::app::print_host::PrintHost;
    use crate::control;

    /// A print service with one printer that keeps the jobs it is sent.
    #[derive(Default)]
    struct Fake {
        jobs: Mutex<Vec<(Vec<u8>, Settings)>>,
    }

    impl PrintHost for Fake {
        fn printers(&self) -> Receiver<Vec<Printer>> {
            let (sent, got) = channel();
            sent.send(vec![Printer::new("Office").is_default(true)]).unwrap();
            got
        }

        fn print(&self, pdf: Vec<u8>, settings: Settings) -> Submission {
            self.jobs.lock().unwrap().push((pdf, settings));
            let (sent, got) = channel();
            sent.send(Ok("request id is Office-1".into())).unwrap();
            got
        }
    }

    fn app() -> GlyphCraftApp {
        let mut session = Session::with_document();
        let rect = json!([{"x": 60.0, "y": 0.0}, {"x": 540.0, "y": 0.0}, {"x": 540.0, "y": 700.0}, {"x": 60.0, "y": 700.0}]);
        session.execute("path.addPath", &json!({"glyph": "A", "nodes": rect})).unwrap();
        // Inline jobs: the pages are there when the command returns.
        GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).jobs(Arc::new(craft::host::InlineJobs)).build()))
    }

    /// The app with the dialog open on two pages.
    fn app_with_pages() -> GlyphCraftApp {
        let mut app = app();
        execute(&mut app, json!({"layout": "glyphPerPage", "glyphs": ["A", "B"]})).unwrap();
        app
    }

    fn execute(app: &mut GlyphCraftApp, params: Value) -> Result<Value, String> {
        control::dispatch(app, "engine.execute", &json!({"command": ID, "params": params}))
    }

    /// Pages that are set already come with the layout for them, keep their place, and go with another layout.
    #[test]
    fn placed_pages_print_as_they_stand_until_another_layout_is_picked() {
        let mut app = app();
        assert!(execute(&mut app, json!({"layout": "placed"})).is_err(), "no pages");
        let line = json!({"size": 20, "at": [50, 60], "glyphs": ["A"], "offsets": [0]});
        let placed = json!({"styles": [{"master": app.session.font().unwrap().masters[0].id}], "sheets": [{"lines": [line]}, {}]});
        assert!(execute(&mut app, json!({"placed": placed})).is_err(), "pages without their layout");
        execute(&mut app, json!({"layout": "placed", "placed": placed, "paper": "a4"})).unwrap();
        assert_eq!(app.printing.pages.as_ref().unwrap().count, 2);
        execute(&mut app, json!({"color": false})).unwrap();
        assert_eq!((app.printing.setup.layout, app.printing.pages.as_ref().unwrap().count), (PageLayout::Placed, 2));
        execute(&mut app, json!({"layout": "fontChart"})).unwrap();
        assert_eq!((app.printing.setup.placed.is_some(), &app.printing.error), (false, &None));
    }

    /// The command opens the dialog on the font's pages, changes them, and writes them as a PDF file.
    #[test]
    fn file_print_makes_the_pages_the_dialog_shows() {
        let mut app = app();
        execute(&mut app, json!({})).unwrap();
        let shown = control::dispatch(&mut app, "ui.inspect", &json!({})).unwrap()["print"].clone();
        assert_eq!((&shown["open"], &shown["layout"], &shown["error"]), (&json!(true), &json!("fontChart"), &Value::Null));
        assert!(shown["pages"].as_u64().unwrap() >= 1, "{shown}");

        execute(&mut app, json!({"layout": "glyphPerPage", "glyphs": ["A", "B"], "paper": "a4", "landscape": true})).unwrap();
        let pages = app.printing.pages.clone().unwrap();
        assert_eq!(pages.count, 2);
        let drawn = draw(&pages.pdf, 1).unwrap();
        assert!(drawn.size[0] > drawn.size[1], "the second page is drawn, and lies: {:?}", drawn.size);
        assert!(draw(&pages.pdf, 2).is_err(), "there is no third page");

        // What cannot be made shows why and keeps the dialog.
        execute(&mut app, json!({"master": "No such master"})).unwrap();
        assert!(app.printing.error.as_deref().unwrap().contains("No such master"));
        for bad in [json!({"layout": "poster"}), json!({"pointSize": 1e9}), json!({"glyphs": "odd"}), json!({"paper": "b0"})] {
            let before = app.printing.setup.clone();
            assert!(execute(&mut app, bad).is_err());
            assert_eq!(app.printing.setup, before, "a refused change leaves the dialog as it was");
        }

        let out = std::env::temp_dir().join(format!("glyphcraft-print-{}.pdf", std::process::id()));
        let _ = std::fs::remove_file(&out);
        execute(&mut app, json!({"layout": "sampleText", "text": "AB", "master": "Regular", "output": out})).unwrap();
        assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF-"));
        let _ = std::fs::remove_file(&out);
        execute(&mut app, json!({"close": true})).unwrap();
        assert!(!app.printing.open && app.printing.pages.is_none());
        assert!(execute(&mut app, json!({"instance": "Nope"})).is_err(), "no dialog opens on pages that cannot be made");
        assert!(!app.printing.open);
    }

    /// The pages are made off the window's thread; what changes while they are made is made after them, once.
    #[test]
    fn pages_are_made_in_the_background_and_the_last_ones_asked_for_are_shown() {
        let jobs = Arc::new(craft::host::ManualJobs::default());
        let host = Host::builder(APP).jobs(jobs.clone()).build();
        let mut app = GlyphCraftApp::with_edit_tab(app().session, Arc::new(host));
        execute(&mut app, json!({})).unwrap();
        let making = |app: &mut GlyphCraftApp| control::dispatch(app, "ui.inspect", &json!({})).unwrap()["print"]["making"] == true;
        assert!(app.printing.pages.is_none() && making(&mut app));
        execute(&mut app, json!({"layout": "glyphPerPage", "glyphs": ["A"]})).unwrap();
        execute(&mut app, json!({"glyphs": ["A", "B"]})).unwrap();
        assert_eq!(jobs.waiting(), 1, "one job at a time");
        jobs.run_next();
        land(&mut app);
        assert!(app.printing.pages.is_none() && making(&mut app), "the first pages are not the ones asked for");
        jobs.run_next();
        land(&mut app);
        assert_eq!(app.printing.pages.as_ref().unwrap().count, 2);
        assert!(!making(&mut app) && jobs.waiting() == 0);

        // Closed while the pages are made: they are dropped.
        execute(&mut app, json!({"paper": "a4"})).unwrap();
        execute(&mut app, json!({"close": true})).unwrap();
        jobs.run_next();
        land(&mut app);
        assert!(!app.printing.open && app.printing.pages.is_none() && app.printing.making.is_none());
    }

    /// How the pages came out is for whom they were made: a request is told the same of the person's whether there are some or
    /// not.
    #[test]
    fn how_the_persons_pages_came_out_is_not_told_to_a_request() {
        let request = Scope::request(file_access::AutomationRoots::new(Some(&std::env::temp_dir()), None).unwrap());
        let mut app = app_with_pages();
        let shown = |app: &GlyphCraftApp| {
            let mut state = Map::new();
            request.run(|| inspect(app, &mut state));
            state["print"].clone()
        };
        let good = shown(&app);
        execute(&mut app, json!({"master": "No such master"})).unwrap();
        assert_eq!(shown(&app), good);
        assert_eq!((&good["open"], &good["pages"], &good["making"]), (&json!(true), &Value::Null, &Value::Null), "{good}");
        for (whose, hidden) in [(Scope::PERSON, true), (request.clone(), false)] {
            whose.run(|| execute(&mut app, json!({"master": "No such master"}))).unwrap();
            let told = |asks: &Scope| {
                let mut state = Map::new();
                asks.run(|| inspect(&app, &mut state));
                state["print"]["error"].as_str().unwrap().to_string()
            };
            assert!(told(&Scope::PERSON).contains("No such master"));
            let text = told(&request);
            assert_eq!((text.contains("No such master"), text == control::TO_THE_PERSON), (!hidden, hidden), "{text}");
        }
    }

    /// The window takes its size from the body as it opens, while the pages are made: the body has its room already, and
    /// every control stands within it.
    #[test]
    fn the_body_has_its_room_before_the_pages_are_there() {
        let app = app_with_pages();
        let ready = PrintModel::of(&app).unwrap();
        let mut waiting = PrintModel::of(&app).unwrap();
        (waiting.pages, waiting.making) = (None, true);
        let size = |model: PrintModel| {
            let mut printer = PrinterHalf::new(Some(Arc::new(Fake::default())));
            let mut preview = Preview::default();
            let took = Rc::new(RefCell::new(Rect::NOTHING));
            let seen = Rc::clone(&took);
            let mut f = Fixture::new(move |ui| {
                let shown = ui.scope(|ui| view(ui, &model, &mut preview, &mut LateText::default(), &mut printer, &mut Vec::new()));
                *seen.borrow_mut() = shown.response.rect;
            });
            f.room(Vec2::new(1600.0, 1200.0)).settle();
            let room = *took.borrow();
            for name in ["Refresh", "Save as PDF…"] {
                let at = f.by_label(name).unwrap().rect;
                assert!(room.contains_rect(at), "{name}: {at:?} in {room:?}");
            }
            room.size()
        };
        assert_eq!(size(waiting), size(ready));
    }

    /// Print hands the shown pages and the panel's settings to the print service, and its receipt is shown.
    #[test]
    fn print_sends_the_shown_pages_to_the_print_service() {
        let app = app_with_pages();
        let model = PrintModel::of(&app).unwrap();
        let pdf = model.pages.clone().unwrap().pdf;
        let fake = Arc::new(Fake::default());
        let mut printer = PrinterHalf::new(Some(fake.clone()));
        let mut preview = Preview::default();
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let mut f = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            view(ui, &model, &mut preview, &mut LateText::default(), &mut printer, &mut sent);
            seen.borrow_mut().extend(sent);
        });
        f.room(Vec2::new(1600.0, 1200.0)).settle();
        let shows = |f: &Fixture, text: &str| f.texts().iter().any(|t| t.text.contains(text));
        assert!(shows(&f, "Page 1 of 2"), "the preview's place");
        let next = f.by_label("Next Page").expect("the next page");
        f.click(&next).settle();
        assert!(shows(&f, "Page 2 of 2"));

        let print = f.by_label("Print").expect("the Print button");
        f.click(&print).settle();
        let jobs = fake.jobs.lock().unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].0, *pdf, "the pages shown are the pages printed");
        assert_eq!((&jobs[0].1.destination, jobs[0].1.copies), (&Destination::Printer("Office".into()), 1));
        drop(jobs);
        f.settle();
        assert!(shows(&f, "Sent to the printer"), "the receipt shows");

        let save = f.by_label("Save as PDF…").expect("the Save as PDF button");
        f.click(&save).settle();
        assert_eq!(posted.borrow().last(), Some(&post(json!({"saveAs": true}))));
    }
}
