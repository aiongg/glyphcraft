//! Import Outlines (`dialog.importOutlines`): what files chosen with File › Import › Outlines… become, before anything is
//! added. At the left stand the settings for all files, at the right each file as it will stand in the font, between the
//! baseline, the cap height and the descender, with its name and its code.
//!
//! | In the window | Does |
//! |---|---|
//! | Import as, Size, Width, Unicode from | change every picture at once |
//! | the name below a picture | renames the glyph |
//! | the list below a name that is taken | puts the drawing into that glyph, adds a glyph beside it, or leaves the file out |
//! | Names in Use, with two or more such names | sets all these lists at once |
//! | Import | runs `file.importOutlines` with `as`, one undo step; the new glyphs are chosen in Glyphs |
//!
//! One file, while a letter that is not locked is open, can also become a part of that letter, which is the first choice of
//! Import as. The picture then shows the letter's drawing pale and the new one black over it, and the new paths are selected
//! on the canvas after the import. Size and Width start as they were last chosen for this ([`PartChoice`]).
//!
//! What the settings mean, the names and the codes are the engine's (`cmd::import_drawings`).

use std::sync::Arc;

use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align, Color32, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::cmd::import_drawings::{Drawings, Existing, Item, Kind, MAX_IMPORT_FILES, Part, Plan, Settings, Size, Width, room_in};
use glyphcraft_engine::cmd::stroke::shown_layer_outline;
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Font, Layer, LayerSide, Metrics};
use glyphcraft_engine::params::codepoint;
use serde_json::Value;

use crate::app::notices::counted;
use crate::app::plain_text;
use crate::app::targets::no_drawing;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};
use crate::canvas::tokens::metric_line;
use crate::canvas::tools;
use crate::places::glyphs::dialog;
use crate::places::kit::panel::{self, Button, Choice, DialogPress, List, Number, Segment, Text, Turn};
use crate::places::kit::{self, Icon, Way, way};
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Stage;
use crate::places::shared::store::Drawn;
use crate::places::tokens::{Look, font, part, size};
use crate::shell::commands::{Module, UiCommand};
use crate::shell::every_weight;
use crate::shell::params::{flag, strings};

craft::ui::words! {
    /// The words of Import Outlines.
    pub struct ImportOutlinesWords {
        title: "glyphcraftImportOutlines.title" = "Import Outlines";
        kind: "glyphcraftImportOutlines.kind" = "Import as";
        icons: "glyphcraftImportOutlines.icons" = "Icons";
        glyphs: "glyphcraftImportOutlines.glyphs" = "Glyphs";
        /// The open letter, such as `g`.
        part: template "glyphcraftImportOutlines.part" = "Part of {name}";
        size: "glyphcraftImportOutlines.size" = "Size";
        artboard_to_em: "glyphcraftImportOutlines.artboardToEm" = "Artboard to Em";
        to_cap_height: "glyphcraftImportOutlines.toCapHeight" = "Drawing to Cap Height";
        to_x_height: "glyphcraftImportOutlines.toXHeight" = "Drawing to x-Height";
        original: "glyphcraftImportOutlines.original" = "Original Units";
        width: "glyphcraftImportOutlines.width" = "Width";
        artboard: "glyphcraftImportOutlines.artboard" = "Artboard";
        keep: "glyphcraftImportOutlines.keep" = "Keep Width";
        with_sidebearings: "glyphcraftImportOutlines.withSidebearings" = "Drawing plus Sidebearings";
        sidebearings: "glyphcraftImportOutlines.sidebearings" = "Sidebearings";
        unicode: "glyphcraftImportOutlines.unicode" = "Unicode from";
        none: "glyphcraftImportOutlines.none" = "None";
        name: "glyphcraftImportOutlines.name" = "Name";
        taken: "glyphcraftImportOutlines.taken" = "The font has this name";
        replace: "glyphcraftImportOutlines.replace" = "Replace";
        /// A name that is free, such as `ring.1`.
        add_as: template "glyphcraftImportOutlines.addAs" = "Add as {name}";
        leave_out: "glyphcraftImportOutlines.leaveOut" = "Leave Out";
        names_in_use: "glyphcraftImportOutlines.namesInUse" = "Names in Use";
        add_beside: "glyphcraftImportOutlines.addBeside" = "Add Beside";
        cancel: "glyphcraftImportOutlines.cancel" = "Cancel";
        import: count "glyphcraftImportOutlines.import" = "Import {n} Glyph" | "Import {n} Glyphs";
        /// The open letter, such as `g`.
        import_into: template "glyphcraftImportOutlines.importInto" = "Import into {name}";
    }
}

pub const ID: &str = "dialog.importOutlines";
/// The command the window runs.
const IMPORT: &str = "file.importOutlines";

/// The width of the window, and of the settings in it.
const WIDE: f32 = 640.0;
const SETTINGS: f32 = 272.0;
/// The least width of a file, the height of its picture, the room over and under the letter field in it, the room between
/// two files, and how many rows of them show at once.
const CELL: f32 = 88.0;
const PICTURE: f32 = 76.0;
/// The height of the one picture of a drawing that becomes a part of a letter.
const PART_PICTURE: f32 = 220.0;
const MARGIN: f32 = 8.0;
const GAP: f32 = 12.0;
const ROWS: usize = 3;
/// Most characters of a name.
const MAX_NAME: usize = 255;

pub const MODULE: Module = Module { commands: COMMANDS, run: open };

const COMMANDS: &[UiCommand] = &[UiCommand {
    id: ID,
    label: "Import Outlines…",
    menu: &[],
    shortcut: None,
    params: "{files: [paths] (SVG, PDF or EPS), open?: bool (default true; false closes the window)} shows the files as they would stand in the font, with the size, the width, the names and the codes to choose before file.importOutlines imports them as glyphs of their own, or one file as a part of the glyph that is open (its `as`); file.importPlan gives the same without the window",
}];

/// The files the window is open for.
pub struct Importing {
    files: Arc<Drawings>,
    /// The id of the font they are for.
    pub doc: u64,
}

/// The size and the width last chosen for a part of a letter, as long as the app runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PartChoice {
    size: Option<Size>,
    width: Option<Width>,
    sidebearings: Option<f64>,
}

impl PartChoice {
    /// Takes over what `next` changes of `now`.
    fn note(&mut self, now: &Settings, next: &Settings) {
        self.size = if next.size == now.size { self.size } else { Some(next.size) };
        self.width = if next.width == now.width { self.width } else { Some(next.width) };
        self.sidebearings = if next.sidebearings == now.sidebearings { self.sidebearings } else { Some(next.sidebearings) };
    }

    fn put(self, settings: &mut Settings) {
        settings.size = self.size.unwrap_or(settings.size);
        settings.width = self.width.unwrap_or(settings.width);
        settings.sidebearings = self.sidebearings.unwrap_or(settings.sidebearings);
    }
}

/// The letter that is open to draw in, on the layer and the side in use; `None` while it is locked, and where none is
/// open, as between two masters.
pub(crate) fn open_part(app: &GlyphCraftApp) -> Option<Part> {
    if app.between().is_some() || !app.targets_chosen() || app.font_view_shows() || !crate::places::frame::letter_open(app) {
        return None;
    }
    let target = tools::target(&app.session, &app.view)?;
    let locked = app.session.font().ok()?.glyph(&target.glyph)?.info.locked;
    let part = Part { glyph: target.glyph, layer: target.layer, side: target.side, all_masters: every_weight::on(app) };
    (!locked).then_some(part)
}

/// The letter that is held in Edit but has no drawing open that a file could go into, and why.
fn shut_part(app: &GlyphCraftApp) -> Option<(String, String)> {
    if app.font_view_shows() || !crate::places::frame::letter_open(app) {
        return None;
    }
    let glyph = app.session.font().ok()?.glyph(app.view.tab().glyph.as_deref()?)?;
    let why = match app.between() {
        Some(weight) => no_drawing(&weight),
        None if glyph.info.locked => "the glyph is locked: unlock it first".to_string(),
        None => return None,
    };
    Some((glyph.name.to_string(), why))
}

fn open(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let p = &command.params;
    if flag(p, "open")? == Some(false) {
        app.importing = None;
        return Ok(());
    }
    let files = strings(p, "files", MAX_IMPORT_FILES)?.filter(|files| !files.is_empty()).ok_or("`files` is required: the paths of the drawings")?;
    let doc = app.session.active().ok_or("no font is open")?.id;
    app.importing = Some(Importing { files: Arc::new(Drawings::read(files.iter().map(String::as_str))), doc });
    Ok(())
}

/// The font the files are for, as it is now.
struct Stand {
    font: Arc<Font>,
    data: Arc<GlyphData>,
    /// Of the master that shows.
    metrics: Metrics,
    step: f64,
    /// The color of the lines of the heights in a light window and in a dark one.
    lines: [Color32; 2],
    /// The open letter, when there is one file for it.
    part: Option<Part>,
    /// The held letter one file can't go into now, and why ([`shut_part`]).
    shut: Option<(String, String)>,
}

impl Stand {
    fn of(app: &GlyphCraftApp, importing: &Importing) -> Option<Stand> {
        let doc = importing.doc;
        let font = Arc::clone(&app.session.active().filter(|front| front.id == doc)?.font);
        let data = app.session.glyph_data().ok()?;
        let (metrics, step) = room_in(&font, crate::shell::masters::current_master(&font, app.view.tab())?);
        let part = if importing.files.files.len() == 1 { open_part(app) } else { None };
        let shut = if importing.files.files.len() == 1 && part.is_none() { shut_part(app) } else { None };
        let lines = [false, true].map(|dark| metric_line(app.session.settings(), app.view.look(dark)));
        Some(Stand { font, data, metrics, step, lines, part, shut })
    }

    /// What the open letter has on the layer and the side in use.
    fn present(&self) -> Option<Drawn> {
        let part = self.part.as_ref()?;
        let (glyph, layer) = (self.font.glyph(&part.glyph)?, part.layer_in(&self.font)?);
        let outline = match part.side {
            LayerSide::Foreground => shown_layer_outline(&self.font, glyph, layer),
            LayerSide::Background => {
                let shapes = layer.parts(part.side).shapes.to_vec();
                shown_layer_outline(&self.font, glyph, &Layer { shapes, ..Layer::new(layer.master.as_str(), layer.width) })
            }
        };
        Some(Drawn::new(outline.unwrap_or_default(), layer.width))
    }
}

/// What the window shows and what was chosen in it.
struct Work {
    files: Arc<Drawings>,
    /// The pictures of the files, in their own units.
    drawn: Vec<Option<Drawn>>,
    ink: Ink,
    stand: Stand,
    settings: Settings,
    /// The settings for the other way: for glyphs of their own while a part is chosen, for the part while it is not.
    /// `None` while there is no letter the file could become a part of.
    other: Option<Settings>,
    /// What was chosen for a part.
    chosen: PartChoice,
    /// The drawing the open letter has.
    present: Option<Drawn>,
    plan: Plan,
    /// What the plan and the drawing of the open letter were made for.
    planned: Option<(Arc<Font>, Settings, Option<Part>)>,
    /// The names and the first code as they are typed.
    names: Vec<String>,
    code: String,
    /// The word for no code, as the field had it last.
    none: String,
    first_code: String,
    /// The sidebearings before they are dragged.
    room: f64,
}

/// What the hand did in a pass.
#[derive(Default)]
struct Done {
    settings: Option<Settings>,
    /// The name of this file was typed.
    named: Option<usize>,
    existing: Option<(usize, Existing)>,
    /// What all files do whose names are taken.
    every: Option<Existing>,
    press: Option<DialogPress>,
}

impl Work {
    fn new(files: Arc<Drawings>, stand: Stand, chosen: PartChoice) -> Work {
        let settings = files.usual(&stand.font);
        let drawn = files.files.iter().map(|one| one.outline.as_ref().ok().map(|outline| Drawn::new(outline.curves(), 0.0))).collect();
        let first_code = settings.unicode_from.map_or_else(String::new, |code| format!("{code:04X}"));
        let (code, room) = (first_code.clone(), settings.sidebearings);
        let mut work = Work {
            files,
            drawn,
            ink: Ink::default(),
            stand,
            settings,
            other: None,
            chosen,
            present: None,
            plan: Plan::default(),
            planned: None,
            names: Vec::new(),
            code,
            none: String::new(),
            first_code,
            room,
        };
        work.plan_again();
        work.names = work.plan.items.iter().map(|item| item.name.clone()).collect();
        work.follow_letter();
        if work.other.is_some() {
            work.choose(Kind::Part);
        }
        work.plan_again();
        work
    }

    /// Keeps the settings for a part with the letter that is open now. Without one the file becomes a glyph of its own.
    fn follow_letter(&mut self) {
        let is_part = self.settings.kind == Kind::Part;
        match self.stand.part.clone() {
            Some(part) => {
                let there = if is_part { Some(&mut self.settings) } else { self.other.as_mut() };
                if let Some(settings) = there {
                    settings.part = Some(part);
                } else {
                    let mut settings = self.files.usual_for(&self.stand.font, part);
                    self.chosen.put(&mut settings);
                    self.other = Some(settings);
                }
            }
            None => {
                if is_part {
                    self.settings = self.other.take().unwrap_or_else(|| self.files.usual(&self.stand.font));
                }
                self.other = None;
            }
        }
    }

    /// Makes `kind` what the files are. A part has a size and a width of its own.
    fn choose(&mut self, kind: Kind) {
        if (kind == Kind::Part) != (self.settings.kind == Kind::Part)
            && let Some(other) = &mut self.other
        {
            std::mem::swap(other, &mut self.settings);
        }
        self.settings.kind = kind;
    }

    /// Makes the plan for the font, the open letter and the settings as they are now.
    fn plan_again(&mut self) {
        let same = self
            .planned
            .as_ref()
            .is_some_and(|(font, settings, part)| Arc::ptr_eq(font, &self.stand.font) && *settings == self.settings && *part == self.stand.part);
        if !same {
            self.plan = self.files.plan(&self.stand.font, &self.stand.data, &self.settings);
            self.present = self.stand.present();
            self.planned = Some((Arc::clone(&self.stand.font), self.settings.clone(), self.stand.part.clone()));
        }
    }

    /// Takes over what the hand did.
    fn take(&mut self, done: &mut Done) {
        if let Some(settings) = done.settings.take() {
            let kind = settings.kind;
            if self.settings.kind == Kind::Part {
                self.chosen.note(&self.settings, &settings);
            }
            self.settings = Settings { kind: self.settings.kind, ..settings };
            self.choose(kind);
        }
        if let Some((at, name)) = done.named.take().and_then(|at| Some((at, self.names.get(at)?))) {
            self.settings.names.insert(at, name.clone());
        }
        if let Some((at, existing)) = done.existing.take() {
            self.settings.existing.insert(at, existing);
        }
        if let Some(every) = done.every.take() {
            self.settings.existing.extend(self.plan.for_all(every));
        }
        self.plan_again();
    }
}

/// The code typed as `text`: none for an empty field and for the word `none`, as it shows or in English, `Err` for what is
/// no code.
fn code_of(text: &str, none: &str) -> Result<Option<u32>, ()> {
    let text = text.trim();
    let is_none = [none, ImportOutlinesWords::english().none.as_str()].iter().any(|word| text.to_lowercase() == word.to_lowercase());
    if text.is_empty() || is_none {
        return Ok(None);
    }
    codepoint(&Value::String(text.to_string())).map(Some).ok_or(())
}

fn view(ui: &mut Ui, work: &mut Work, words: &ImportOutlinesWords) -> Done {
    let mut done = Done::default();
    work.ink.begin();
    panel::dialog(ui, "importOutlines", |ui| {
        let left = SETTINGS.min(ui.available_width() / 2.0);
        ui.spacing_mut().item_spacing.x = part::DIALOG_SIDE;
        ui.horizontal_top(|ui| {
            let column = way::layout(Layout::top_down(Align::Min));
            ui.with_layout(column, |ui| {
                ui.set_width(left);
                form(ui, work, words, &mut done);
            });
            ui.with_layout(column, |ui| pictures(ui, work, words, &mut done));
        });
    });
    let count = work.plan.count();
    let main = match &work.settings {
        Settings { kind: Kind::Part, part: Some(part), .. } => words.import_into.fill(&[("name", &part.glyph)]),
        _ => counted(&Tongue::of(ui), &words.import, count),
    };
    let no_code = work.settings.kind == Kind::Icons && code_of(&work.code, words.none.as_str()).is_err();
    done.press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(&main).off(count == 0 || no_code));
    done
}

/// The settings for all files.
fn form(ui: &mut Ui, work: &mut Work, words: &ImportOutlinesWords, done: &mut Done) {
    let mut next = work.settings.clone();
    let is_part = work.settings.kind == Kind::Part;
    let rect = panel::row(ui, words.kind.as_str());
    let part = |name: &str| Choice::new(Kind::Part, words.part.fill(&[("name", name)]));
    let part = match (&work.stand.part, &work.stand.shut) {
        (Some(open), _) => Some(part(&open.glyph)),
        (None, Some((name, why))) => Some(part(name).off_for(plain_text::refusal(&Tongue::of(ui), why, None))),
        (None, None) => None,
    };
    let kind = if let Some(part) = part {
        // The name of a letter can be too long for a third of the row.
        let kinds = [part, Choice::new(Kind::Icons, words.icons.as_str()), Choice::new(Kind::Glyphs, words.glyphs.as_str())];
        List::new(words.kind.as_str(), Some(&work.settings.kind), &kinds).show(ui, rect)
    } else {
        let kinds = [Segment::words(Kind::Icons, words.icons.as_str()), Segment::words(Kind::Glyphs, words.glyphs.as_str())];
        panel::segments(ui, rect, Some(next.kind), &kinds)
    };
    if let Some(kind) = kind {
        next.kind = kind;
    }
    let rect = panel::row(ui, words.size.as_str());
    let sizes = [
        Choice::new(Size::Artboard, words.artboard_to_em.as_str()),
        Choice::new(Size::CapHeight, words.to_cap_height.as_str()),
        Choice::new(Size::XHeight, words.to_x_height.as_str()),
        Choice::new(Size::Original, words.original.as_str()),
    ];
    if let Some(size) = List::new(words.size.as_str(), Some(&work.settings.size), &sizes).show(ui, rect) {
        next.size = size;
    }
    let rect = panel::row(ui, words.width.as_str());
    let mut widths = vec![Choice::new(Width::Artboard, words.artboard.as_str()), Choice::new(Width::Sidebearings, words.with_sidebearings.as_str())];
    if is_part {
        widths.insert(0, Choice::new(Width::Keep, words.keep.as_str()));
    }
    let width = work.settings.width_in_use();
    // A background has no width to choose.
    let fixed = is_part && work.stand.part.as_ref().is_some_and(|part| part.side == LayerSide::Background);
    if let Some(width) = List::new(words.width.as_str(), Some(&width), &widths).off(fixed).show(ui, rect) {
        next.width = width;
    }
    if width == Width::Sidebearings {
        let rect = panel::row(ui, words.sidebearings.as_str());
        let most = f64::from(work.stand.font.units_per_em);
        match Number::new(words.sidebearings.as_str(), Some(next.sidebearings)).range(0.0..=most).show(ui, rect) {
            Some(Turn::Begin) => work.room = next.sidebearings,
            Some(Turn::To(room) | Turn::Done(room) | Turn::Put(room)) => next.sidebearings = room,
            Some(Turn::Back) => next.sidebearings = work.room,
            None => {}
        }
    }
    let rect = panel::row(ui, words.unicode.as_str());
    let none = words.none.as_str();
    // The word chosen in another language is that word in this one.
    if work.none != none {
        if !work.none.is_empty() && work.code == work.none {
            work.code = none.to_string();
        }
        work.none = none.to_string();
    }
    let choices: Vec<&str> = [work.first_code.as_str(), none].into_iter().filter(|choice| !choice.is_empty()).collect();
    let field = Text::new(words.unicode.as_str(), None).placeholder(none).choices(&choices).off(work.settings.kind != Kind::Icons);
    field.bad(code_of(&work.code, none).is_err()).live(ui, rect, &mut work.code);
    if let Ok(code) = code_of(&work.code, none) {
        next.unicode_from = code;
    }
    if work.plan.taken().nth(1).is_some() {
        let rect = panel::row(ui, words.names_in_use.as_str());
        let choices = [
            Choice::new(Existing::Replace, words.replace.as_str()).off(!work.plan.can_replace()),
            Choice::new(Existing::Add, words.add_beside.as_str()),
            Choice::new(Existing::Skip, words.leave_out.as_str()),
        ];
        done.every = List::new(words.names_in_use.as_str(), work.plan.done_by_all().as_ref(), &choices).show(ui, rect);
    }
    done.settings = (next != work.settings).then_some(next);
}

/// The files, side by side, or the open letter with the one that becomes a part of it.
fn pictures(ui: &mut Ui, work: &mut Work, words: &ImportOutlinesWords, done: &mut Done) {
    if work.settings.kind == Kind::Part {
        let rect = ui.allocate_space(vec2(ui.available_width(), PART_PICTURE + part::XS + part::field())).1;
        return whole_letter(ui, rect, work);
    }
    let (wide, count) = (ui.available_width(), work.plan.items.len());
    let columns = (((wide + GAP) / (CELL + GAP)).floor() as usize).max(1);
    let cell = ((wide - GAP * (columns as f32 - 1.0)) / columns as f32).max(0.0);
    let high = PICTURE + 2.0 * (part::XS + part::field()) + GAP;
    let lines = count.div_ceil(columns);
    let shown = lines.clamp(1, ROWS) as f32 * high;
    kit::bare_scroll(ui);
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let area = ScrollArea::vertical().id_salt(kit::scroll_id(ui, "importOutlines.files")).max_height(shown).auto_shrink([false, true]);
    area.show_rows(ui, high, lines, |ui, seen| {
        for line in seen {
            let row = ui.allocate_space(vec2(ui.available_width(), high)).1;
            for nth in 0..columns {
                let at = line * columns + nth;
                if at >= count {
                    break;
                }
                let rect = Rect::from_min_size(pos2(row.left() + nth as f32 * (cell + GAP), row.top()), vec2(cell, high - GAP));
                let rect = Way::of(row).rect(rect);
                panel::salted(ui, ("importOutlines.file", at), |ui| file(ui, rect, at, work, words, done));
            }
        }
    });
}

/// The open letter as it will be, and below it its code, or why the file can't become a part of it.
fn whole_letter(ui: &Ui, rect: Rect, work: &Work) {
    let look = Look::of(ui);
    let Some(item) = work.plan.items.first() else { return };
    let frame = Rect::from_min_size(rect.min, vec2(rect.width(), PART_PICTURE));
    let edge = Stroke::new(1.0, if item.problem.is_some() { look.bad } else { look.edge });
    ui.painter().rect(frame, look.radius_chip, look.paper, edge, StrokeKind::Inside);
    paint(ui, frame.shrink(1.0), 0, item, work);
    left_out(ui, frame, 0, work);
    let line = Rect::from_min_max(pos2(rect.left(), frame.bottom() + part::XS), rect.max);
    match &item.problem {
        Some(why) => {
            kit::lay_line(ui, line.left_center(), &plain_text::refusal(&Tongue::of(ui), why, None), font(part::TEXT), look.bad, line.width())
        }
        None => kit::lay_line(ui, line.left_center(), &code_words(item), font(part::TEXT), look.quiet, line.width()),
    }
}

fn code_words(item: &Item) -> String {
    item.unicode.map_or_else(|| "–".to_string(), |code| format!("U+{code:04X}"))
}

/// The file at the place `at`: its picture, its name, and its code, or what to do about the name, or why it can't be imported.
fn file(ui: &mut Ui, rect: Rect, at: usize, work: &mut Work, words: &ImportOutlinesWords, done: &mut Done) {
    let look = Look::of(ui);
    let Some(item) = work.plan.items.get(at) else { return };
    let wrong = item.taken || item.problem.is_some();
    let frame = Rect::from_min_size(rect.min, vec2(rect.width(), PICTURE));
    let edge = Stroke::new(1.0, if wrong { look.bad } else { look.edge });
    ui.painter().rect(frame, look.radius_chip, look.paper, edge, StrokeKind::Inside);
    paint(ui, frame.shrink(1.0), at, item, work);
    left_out(ui, frame, at, work);

    let below = |top: f32| Rect::from_min_size(pos2(rect.left(), top + part::XS), vec2(rect.width(), part::field()));
    let name = below(frame.bottom());
    let line = below(name.bottom());
    let unread = work.files.files.get(at).is_none_or(|one| one.outline.is_err());
    if let Some(typed) = work.names.get_mut(at)
        && Text::new(words.name.as_str(), None).limit(MAX_NAME).bad(wrong).off(unread).live(ui, name, typed).entered.is_some()
    {
        done.named = Some(at);
    }
    let code = code_words(item);
    if let Some(why) = &item.problem {
        kit::lay_line(ui, line.left_center(), &plain_text::refusal(&Tongue::of(ui), why, None), font(part::TEXT), look.bad, line.width());
    } else if item.taken {
        // The list stands where the code does otherwise.
        kit::lay_line(ui, frame.left_top() + vec2(part::S, part::L), &code, font(part::OVER_LIST), look.quiet, frame.width() - 2.0 * part::S);
        let choices = [
            Choice::new(Existing::Replace, words.replace.as_str()).off(!item.can_replace),
            Choice::new(Existing::Add, words.add_as.fill(&[("name", &item.add_as)])),
            Choice::new(Existing::Skip, words.leave_out.as_str()),
        ];
        if let Some(existing) = List::new(words.taken.as_str(), Some(&item.existing), &choices).show(ui, line) {
            done.existing = Some((at, existing));
        }
    } else {
        kit::lay_line(ui, line.left_center(), &code, font(part::TEXT), look.quiet, line.width());
    }
}

/// The sign on the picture of a file with something that a glyph can't have, as a text or a photo; its tip says what.
fn left_out(ui: &Ui, frame: Rect, at: usize, work: &Work) {
    let notes = work.files.files.get(at).and_then(|one| one.outline.as_ref().ok()).and_then(|outline| outline.notes());
    let Some(notes) = notes else { return };
    let t = Tongue::of(ui);
    let notes = plain_text::refusal(&t, notes, None);
    let side = size::icon();
    let sign = Rect::from_min_size(pos2(frame.right() - side - part::S, frame.top() + part::S), Vec2::splat(side));
    let sign = Way::of(frame).rect(sign);
    kit::icon::paint(ui.painter(), sign, Icon::Warning, side, Look::of(ui).warn);
    let response = ui.interact(sign, ui.scope_id().with(("importOutlines.leftOut", at)), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &notes));
    response.on_hover_text(notes);
}

/// The drawing in `room` as it will stand in the font: the letter field fills the height. What the letter has already that
/// the drawing becomes a part of is pale behind it.
fn paint(ui: &Ui, room: Rect, at: usize, item: &Item, work: &Work) {
    let (look, metrics) = (Look::of(ui), &work.stand.metrics);
    let scale = (room.height() - 2.0 * MARGIN) / (metrics.ascender - metrics.descender) as f32;
    if !(scale.is_finite() && scale > 0.0) {
        return;
    }
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
    // The baseline lies on a whole pixel, and everything is measured from there.
    let pixels = painter.pixels_per_point();
    let base = ((room.top() + MARGIN + metrics.ascender as f32 * scale) * pixels).round() / pixels;
    let high = |y: f64| base - y as f32 * scale;
    let [light, dark] = work.stand.lines;
    let color = if look.dark { dark } else { light };
    let stage = Stage { origin: pos2(room.left(), high(0.0)), scale };
    for y in [metrics.cap_height, 0.0, metrics.descender] {
        let (y, thick) = stage.height_line(y, painter.pixels_per_point());
        painter.hline(room.x_range(), y, Stroke::new(thick, color));
    }
    let outline = work.files.files.get(at).and_then(|one| one.outline.as_ref().ok());
    let fit = outline.and_then(|outline| outline.fit(&work.settings, metrics, work.stand.step).ok());
    let present = work.present.as_ref().filter(|_| work.settings.kind == Kind::Part);
    let advance = fit.and_then(|fit| fit.advance).or(present.map(|letter| letter.width)).unwrap_or_default();
    let across = |x: f64| room.center().x + (x - advance / 2.0) as f32 * scale;
    if let Some(letter) = present {
        work.ink.letter(&painter, letter, pos2(across(0.0), high(0.0)), scale, look.pale);
    }
    let (Some(outline), Some(fit), Some(Some(drawn))) = (outline, fit, work.drawn.get(at)) else { return };
    let origin = pos2(across(fit.dx), high(fit.dy));
    let ink = if item.glyph.is_some() { look.ink } else { look.pale };
    let scale = fit.scale as f32 * scale;
    if outline.is_filled() {
        work.ink.letter(&painter, drawn, origin, scale, ink);
    } else {
        // Lines alone fill nothing; they show where they are.
        work.ink.outline(&painter, drawn, origin, scale, Stroke::new(1.0, ink));
    }
}

/// The window on the dialog host.
pub struct ImportOutlinesDialog {
    work: Work,
    closing: bool,
}

impl StackDialog for ImportOutlinesDialog {
    /// The import to run.
    type Result = Msg;

    fn id(&self) -> DialogId {
        dialog_id("glyphcraftImportOutlines")
    }

    fn show(&mut self, ui: &mut Ui, stack: &DialogStack) -> Option<DialogResult<Msg>> {
        if self.closing {
            return Some(DialogResult::Cancel);
        }
        let words = Env::of(ui).words::<ImportOutlinesWords>();
        let top = stack.is_top(self.id());
        let work = &mut self.work;
        work.plan_again();
        let wide = WIDE.min(ui.ctx().content_rect().width() - 2.0 * part::DIALOG_SIDE);
        let title = words.title.as_str();
        let (done, closed) = dialog::show_stacked(ui, "importOutlines", title, wide, top, |ui| view(ui, work, &words));
        let mut done = done.unwrap_or_default();
        work.take(&mut done);
        if closed || done.press == Some(DialogPress::Cancel) {
            return Some(DialogResult::Cancel);
        }
        let imports = done.press == Some(DialogPress::Main) && work.plan.count() > 0;
        imports.then(|| DialogResult::Ok(Msg::run(IMPORT, work.settings.params(&work.plan))))
    }
}

/// Opens the window while files wait for it, keeps it in step with the font, and runs the import that was pressed. It
/// closes when another font comes to the front.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if let Some(dialog) = host.get_mut::<ImportOutlinesDialog>() {
        app.import_part = dialog.work.chosen;
    }
    if let Some(result) = host.take::<ImportOutlinesDialog>() {
        app.importing = None;
        if let DialogResult::Ok(import) = result {
            app.sent.push(import);
        }
    }
    let now = app.importing.as_ref().and_then(|importing| Some((Arc::clone(&importing.files), Stand::of(app, importing)?)));
    match (host.get_mut::<ImportOutlinesDialog>(), now) {
        (Some(dialog), Some((files, stand))) => {
            if Arc::ptr_eq(&dialog.work.files, &files) {
                dialog.work.stand = stand;
                dialog.work.follow_letter();
            } else {
                dialog.work = Work::new(files, stand, app.import_part);
            }
        }
        (Some(dialog), None) => {
            app.importing = None;
            dialog.closing = true;
        }
        (None, Some((files, stand))) => {
            let _ = host.open(ImportOutlinesDialog { work: Work::new(files, stand, app.import_part), closing: false });
        }
        (None, None) => app.importing = None,
    }
}

/// After a person's import of files as glyphs of their own, which are chosen then, Glyphs shows them.
pub fn after_run(app: &mut GlyphCraftApp, command: &str, result: &Value) {
    let names = |key: &str| result.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let made: Vec<&str> = names("added").chain(names("replaced")).collect();
    if command == IMPORT && result.get("replaced").is_some() && !made.is_empty() {
        crate::places::frame::show_letters(app, &made);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::model::Shape;
    use serde_json::{Value, json};

    use super::{ID, code_of};
    use crate::app::Msg;
    use crate::places::testing::{choose, found, go, press, started, steps, window};
    use crate::testing::TestApp;

    /// The window shows the files before anything is added. A file whose name the font has is left out with one choice, and
    /// after the import Glyphs shows with the new glyphs chosen.
    #[test]
    fn icons_are_looked_at_and_then_imported() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-icons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = ["home.svg", "n.svg", "ring.svg"].map(|name| dir.join(name));
        for file in &files {
            std::fs::write(file, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 2H22V22H2Z"/></svg>"#).unwrap();
        }
        let mut t = window();
        let before = steps(&t);
        t.app.sent.push(Msg::Shell(CommandRef::with_params(ID, json!({ "files": files }))));
        t.frames(4);
        assert_eq!(steps(&t), before, "nothing is added yet: {}", t.app.status);
        let drawn = |t: &crate::testing::TestApp| t.app.session.font().unwrap().glyph("n").unwrap().layers.clone();
        let n = drawn(&t);

        // The font has a drawing in n: the file would become n.1.
        choose(&mut t, "The font has this name", "Leave Out");
        press(&mut t, "Import 2 Glyphs");
        t.frames(6);
        assert!(t.app.importing.is_none());
        assert_eq!(steps(&t), before + 1, "{}", t.app.status);
        let font = t.app.session.font().unwrap();
        for (name, code) in [("home", 0xE001), ("ring", 0xE002)] {
            let glyph = font.glyph(name).unwrap();
            assert_eq!((glyph.unicodes.as_slice(), glyph.info.category.as_deref()), ([code].as_slice(), Some("Symbol")), "{name}");
            assert!(font.masters.iter().all(|master| glyph.layer(&master.id).is_some_and(|layer| layer.shapes.len() == 1)), "{name}");
        }
        assert!(font.glyph("n.1").is_none() && drawn(&t) == n);
        assert_eq!(t.app.places.as_ref().unwrap().active().place, crate::places::glyphs::DEF.id);
        assert_eq!(t.app.view.tabs().selected(), ["home", "ring"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With n held where no drawing of it is open to a file, the choice of a part of n is there and off with the reason.
    #[test]
    fn a_part_of_a_letter_that_is_not_open_is_off_with_its_reason() {
        for (locked, why) in [(false, "no drawing is open at Medium"), (true, "the glyph is locked")] {
            let mut t = editing();
            if locked {
                let lock = |font: &mut glyphcraft_engine::model::Font| {
                    font.glyph_mut("n")?.info.locked = true;
                    Ok(())
                };
                t.app.session.edit("lock", lock).unwrap();
            } else {
                go(&mut t, json!({"place": "edit", "glyph": "n", "weight": 1}));
            }
            t.frames(4);
            assert!(super::open_part(&t.app).is_none());
            let (name, said) = super::shut_part(&t.app).unwrap();
            assert!(name == "n" && said.contains(why), "{name}: {said}");
            let dir = show(&mut t, "shut", &["home.svg"]);
            let all = t.ok("ui.elements", json!({"limit": 2000}));
            let list = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Import as").unwrap()["id"].clone();
            t.ok("ui.click", json!({ "element": list }));
            t.frames(4);
            let all = t.ok("ui.elements", json!({"limit": 2000}));
            let row = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Part of n").cloned();
            assert!(row.as_ref().is_some_and(|row| row["enabled"] == false), "{row:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// What a glyph can't have of a file is said at its picture, before the import.
    #[test]
    fn what_is_left_out_of_a_file_is_said_before_the_import() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-left-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("tag.svg");
        let body = r#"<path d="M2 2H22V22H2Z"/><text x="4" y="12">A</text>"#;
        std::fs::write(&file, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#)).unwrap();
        let mut t = window();
        t.app.sent.push(Msg::Shell(CommandRef::with_params(ID, json!({ "files": [file] }))));
        t.frames(4);
        assert!(found(&mut t, "Only outlines were read; left out: elements text").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Opens the window for icons of these names.
    fn show(t: &mut TestApp, dir: &str, names: &[&str]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-{dir}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files: Vec<_> = names.iter().map(|name| dir.join(name)).collect();
        for file in &files {
            std::fs::write(file, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M0 0H24V24H0Z"/></svg>"#).unwrap();
        }
        t.app.sent.push(Msg::Shell(CommandRef::with_params(ID, json!({ "files": files }))));
        t.frames(4);
        dir
    }

    /// Picks `what` in the list `name` that stands at `now`: the window behind has lists of the same names.
    fn pick(t: &mut TestApp, name: &str, now: &str, what: &str) {
        let find = |t: &mut TestApp, fits: &dyn Fn(&Value) -> bool| {
            let all = t.ok("ui.elements", json!({"limit": 2000}));
            let found = all["elements"].as_array().unwrap().iter().find(|e| fits(e)).map(|e| e["id"].clone());
            found.unwrap_or_else(|| panic!("no `{name}` at `{now}` with `{what}` in {all}"))
        };
        let list = find(t, &|e| e["label"] == name && e["value"] == now);
        t.ok("ui.click", json!({ "element": list }));
        t.frames(4);
        let row = find(t, &|e| e["label"] == what && e["role"].as_str().is_some_and(|role| role.starts_with("menuItem")));
        t.ok("ui.click", json!({ "element": row }));
        t.frames(4);
    }

    /// n open in Edit.
    fn editing() -> TestApp {
        let mut t = started();
        go(&mut t, json!({"place": "edit", "glyph": "n"}));
        t
    }

    /// The number of shapes n has in each master, and its widths there.
    fn n(t: &TestApp) -> Vec<(usize, f64)> {
        let font = t.app.session.font().unwrap();
        let n = font.glyph("n").unwrap();
        font.masters.iter().map(|master| n.layer(&master.id).map_or((0, 0.0), |layer| (layer.shapes.len(), layer.width))).collect()
    }

    /// The height of the last path of n in the first master.
    fn height(t: &TestApp) -> f64 {
        let font = t.app.session.font().unwrap();
        let layer = font.glyph("n").unwrap().layer(&font.masters[0].id).unwrap();
        let Some(Shape::Path(path)) = layer.shapes.last() else { panic!("no path") };
        let ys = || path.nodes.iter().map(|node| node.y);
        ys().fold(f64::MIN, f64::max) - ys().fold(f64::MAX, f64::min)
    }

    /// One file with n open starts as a part of n. It goes on the master in use and keeps the width of n, its paths are
    /// selected, and Edit stays. The size chosen for it is there the next time, and not for icons.
    #[test]
    fn one_file_becomes_a_part_of_the_open_letter() {
        let mut t = editing();
        let (done, before) = (steps(&t), n(&t));
        let dir = show(&mut t, "part", &["home.svg"]);
        assert_eq!((steps(&t), n(&t)), (done, before.clone()), "nothing is added yet: {}", t.app.status);
        press(&mut t, "Import into n");
        t.frames(4);
        let (count, width) = before[0];
        assert_eq!((steps(&t), n(&t)), (done + 1, vec![(count + 1, width), before[1]]), "{}", t.app.status);
        assert_eq!(height(&t), 1000.0, "as high as the letters with ascender and descender");
        assert_eq!(t.app.view.selected().selection.shapes.iter().copied().collect::<Vec<_>>(), [count]);
        assert_eq!(t.app.places.as_ref().unwrap().active().place, crate::places::edit::DEF.id);

        show(&mut t, "part", &["home.svg"]);
        pick(&mut t, "Size", "Artboard to Em", "Original Units");
        press(&mut t, "Cancel");
        t.frames(4);
        assert_eq!(steps(&t), done + 1);
        show(&mut t, "part", &["home.svg"]);
        press(&mut t, "Import into n");
        t.frames(4);
        assert_eq!((n(&t)[0].0, height(&t)), (count + 2, 24.0), "{}", t.app.status);

        show(&mut t, "part", &["home.svg"]);
        pick(&mut t, "Import as", "Part of n", "Icons");
        press(&mut t, "Import 1 Glyph");
        t.frames(6);
        let font = t.app.session.font().unwrap();
        assert_eq!(font.glyph("home").unwrap().layer(&font.masters[0].id).unwrap().width, 1000.0, "{}", t.app.status);
        assert_eq!(n(&t)[0].0, count + 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With Edit All Masters a part goes into every master in one step. A locked letter has no part, nor have two files.
    #[test]
    fn a_part_follows_the_switch_and_the_lock() {
        let mut t = editing();
        t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": true}}));
        t.frames(2);
        let (done, before) = (steps(&t), n(&t));
        let dir = show(&mut t, "part-all", &["home.svg"]);
        press(&mut t, "Import into n");
        t.frames(4);
        let more: Vec<(usize, f64)> = before.iter().map(|(count, width)| (count + 1, *width)).collect();
        assert_eq!((steps(&t), n(&t)), (done + 1, more), "{}", t.app.status);

        show(&mut t, "part-all", &["home.svg", "ring.svg"]);
        assert!(found(&mut t, "Import 2 Glyphs").is_some() && found(&mut t, "Import into n").is_none());
        press(&mut t, "Cancel");
        t.ok("engine.execute", json!({"command": "glyph.toggleLocked", "params": {"glyphs": ["n"], "locked": true}}));
        show(&mut t, "part-all", &["home.svg"]);
        assert!(found(&mut t, "Import 1 Glyph").is_some() && found(&mut t, "Import into n").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With two or more taken names one list sets what all of those files do.
    #[test]
    fn names_in_use_are_set_at_once() {
        let mut t = window();
        let dir = show(&mut t, "names", &["n.svg", "home.svg"]);
        assert!(found(&mut t, "Names in Use").is_none(), "one name has its own list");
        press(&mut t, "Cancel");
        t.frames(4);
        let done = steps(&t);
        show(&mut t, "names", &["n.svg", "o.svg", "home.svg", "ring.svg"]);
        pick(&mut t, "Names in Use", "Add Beside", "Leave Out");
        assert!(found(&mut t, "Import 2 Glyphs").is_some(), "home and ring are new");
        pick(&mut t, "Names in Use", "Leave Out", "Replace");
        press(&mut t, "Import 4 Glyphs");
        t.frames(6);
        let font = t.app.session.font().unwrap();
        assert!(font.glyph("n.1").is_none() && font.glyph("o.1").is_none());
        assert_eq!((steps(&t), n(&t)[0]), (done + 1, (1, 1000.0)), "{}", t.app.status);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_first_code_is_a_code_or_none() {
        assert_eq!(code_of(" u+e010 ", "None"), Ok(Some(0xE010)));
        assert_eq!((code_of("", "None"), code_of("none", "None")), (Ok(None), Ok(None)));
        assert_eq!(code_of("home", "None"), Err(()));
    }
}
