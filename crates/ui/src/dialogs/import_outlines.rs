//! Import Outlines (`dialog.importOutlines`): what files chosen with File › Import › Outlines… become, before anything is
//! added. At the left stand the settings for all files, at the right each file as it will stand in the font, between the
//! baseline, the cap height and the descender, with its name and its code.
//!
//! | In the window | Does |
//! |---|---|
//! | Import as, Size, Width, Unicode from | change every picture at once |
//! | the name below a picture | renames the glyph |
//! | the list below a name that is taken | puts the drawing into that glyph, adds a glyph beside it, or leaves the file out |
//! | Import | runs `file.importOutlines` with `as`, one undo step; the new glyphs are chosen in Glyphs |
//!
//! What the settings mean, the names and the codes are the engine's (`cmd::import_drawings`). One file chosen while a letter
//! is open goes into that letter without this window (`canvas::images::drop::picked`).

use std::sync::Arc;

use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Rect, ScrollArea, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::cmd::import_drawings::{Drawings, Existing, Item, Kind, MAX_IMPORT_FILES, Plan, Settings, Size, Width, room_in};
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Font, Metrics};
use glyphcraft_engine::params::codepoint;
use serde_json::Value;

use crate::app::{GlyphCraftApp, Msg};
use crate::places::glyphs::dialog;
use crate::places::kit;
use crate::places::kit::panel::{self, Button, Choice, DialogPress, List, Number, Segment, Text, Turn};
use crate::places::shared::ink::Ink;
use crate::places::shared::store::Drawn;
use crate::places::tokens::{Look, font, part};
use crate::shell::commands::{Module, UiCommand};
use crate::shell::params::{flag, strings};

craft::ui::words! {
    /// The words of Import Outlines.
    pub struct ImportOutlinesWords {
        title: "glyphcraftImportOutlines.title" = "Import Outlines";
        kind: "glyphcraftImportOutlines.kind" = "Import as";
        icons: "glyphcraftImportOutlines.icons" = "Icons";
        glyphs: "glyphcraftImportOutlines.glyphs" = "Glyphs";
        size: "glyphcraftImportOutlines.size" = "Size";
        artboard_to_em: "glyphcraftImportOutlines.artboardToEm" = "Artboard to Em";
        to_cap_height: "glyphcraftImportOutlines.toCapHeight" = "Drawing to Cap Height";
        to_x_height: "glyphcraftImportOutlines.toXHeight" = "Drawing to x-Height";
        original: "glyphcraftImportOutlines.original" = "Original Units";
        width: "glyphcraftImportOutlines.width" = "Width";
        artboard: "glyphcraftImportOutlines.artboard" = "Artboard";
        with_sidebearings: "glyphcraftImportOutlines.withSidebearings" = "Drawing plus Sidebearings";
        sidebearings: "glyphcraftImportOutlines.sidebearings" = "Sidebearings";
        unicode: "glyphcraftImportOutlines.unicode" = "Unicode from";
        none: "glyphcraftImportOutlines.none" = "None";
        name: "glyphcraftImportOutlines.name" = "Name";
        taken: "glyphcraftImportOutlines.taken" = "The font has this name";
        replace: "glyphcraftImportOutlines.replace" = "Replace";
        /// A name that is free, such as `ring.1`.
        add_as: "glyphcraftImportOutlines.addAs" = "Add as {name}";
        leave_out: "glyphcraftImportOutlines.leaveOut" = "Leave Out";
        cancel: "glyphcraftImportOutlines.cancel" = "Cancel";
        import: "glyphcraftImportOutlines.import" = "Import {count} Glyphs";
        import_one: "glyphcraftImportOutlines.importOne" = "Import 1 Glyph";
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
    params: "{files: [paths] (SVG, PDF or EPS), open?: bool (default true; false closes the window)} shows the files as they would stand in the font, with the size, the width, the names and the codes to choose before file.importOutlines imports them as glyphs of their own (its `as`); file.importPlan gives the same without the window",
}];

/// The files the window is open for.
pub struct Importing {
    files: Arc<Drawings>,
    /// The id of the font they are for.
    pub doc: u64,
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
}

impl Stand {
    fn of(app: &GlyphCraftApp, doc: u64) -> Option<Stand> {
        let font = Arc::clone(&app.session.active().filter(|front| front.id == doc)?.font);
        let data = app.session.glyph_data().ok()?;
        let (metrics, step) = room_in(&font, crate::shell::masters::current_master(&font, &app.view.layers)?);
        Some(Stand { font, data, metrics, step })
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
    plan: Plan,
    /// What the plan was made for.
    planned: Option<(Arc<Font>, Settings)>,
    /// The names and the first code as they are typed.
    names: Vec<String>,
    code: String,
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
    press: Option<DialogPress>,
}

impl Work {
    fn new(files: Arc<Drawings>, stand: Stand) -> Work {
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
            plan: Plan::default(),
            planned: None,
            names: Vec::new(),
            code,
            first_code,
            room,
        };
        work.plan_again();
        work.names = work.plan.items.iter().map(|item| item.name.clone()).collect();
        work
    }

    /// Makes the plan for the font and the settings as they are now.
    fn plan_again(&mut self) {
        let same = self.planned.as_ref().is_some_and(|(font, settings)| Arc::ptr_eq(font, &self.stand.font) && *settings == self.settings);
        if !same {
            self.plan = self.files.plan(&self.stand.font, &self.stand.data, &self.settings);
            self.planned = Some((Arc::clone(&self.stand.font), self.settings.clone()));
        }
    }

    /// Takes over what the hand did.
    fn take(&mut self, done: &mut Done) {
        if let Some(settings) = done.settings.take() {
            self.settings = settings;
        }
        if let Some((at, name)) = done.named.take().and_then(|at| Some((at, self.names.get(at)?))) {
            self.settings.names.insert(at, name.clone());
        }
        if let Some((at, existing)) = done.existing.take() {
            self.settings.existing.insert(at, existing);
        }
        self.plan_again();
    }
}

/// The code typed as `text`: none for an empty field and for the word `none`, `Err` for what is no code.
fn code_of(text: &str, none: &str) -> Result<Option<u32>, ()> {
    let text = text.trim();
    if text.is_empty() || text.to_lowercase() == none.to_lowercase() {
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
            ui.vertical(|ui| {
                ui.set_width(left);
                form(ui, work, words, &mut done);
            });
            ui.vertical(|ui| pictures(ui, work, words, &mut done));
        });
    });
    let count = work.plan.count();
    let main = if count == 1 { words.import_one.as_str().to_string() } else { words.import.as_str().replace("{count}", &count.to_string()) };
    let no_code = work.settings.kind == Kind::Icons && code_of(&work.code, words.none.as_str()).is_err();
    done.press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(&main).off(count == 0 || no_code));
    done
}

/// The settings for all files.
fn form(ui: &mut Ui, work: &mut Work, words: &ImportOutlinesWords, done: &mut Done) {
    let mut next = work.settings.clone();
    let rect = panel::row(ui, words.kind.as_str());
    let kinds = [Segment::words(Kind::Icons, words.icons.as_str()), Segment::words(Kind::Glyphs, words.glyphs.as_str())];
    if let Some(kind) = panel::segments(ui, rect, Some(next.kind), &kinds) {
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
    let widths = [Choice::new(Width::Artboard, words.artboard.as_str()), Choice::new(Width::Sidebearings, words.with_sidebearings.as_str())];
    if let Some(width) = List::new(words.width.as_str(), Some(&work.settings.width), &widths).show(ui, rect) {
        next.width = width;
    }
    if work.settings.width == Width::Sidebearings {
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
    let choices: Vec<&str> = [work.first_code.as_str(), none].into_iter().filter(|choice| !choice.is_empty()).collect();
    let field = Text::new(words.unicode.as_str(), None).placeholder(none).choices(&choices).off(work.settings.kind == Kind::Glyphs);
    field.bad(code_of(&work.code, none).is_err()).live(ui, rect, &mut work.code);
    if let Ok(code) = code_of(&work.code, none) {
        next.unicode_from = code;
    }
    done.settings = (next != work.settings).then_some(next);
}

/// The files, side by side.
fn pictures(ui: &mut Ui, work: &mut Work, words: &ImportOutlinesWords, done: &mut Done) {
    let (wide, count) = (ui.available_width(), work.plan.items.len());
    let columns = (((wide + GAP) / (CELL + GAP)).floor() as usize).max(1);
    let cell = ((wide - GAP * (columns as f32 - 1.0)) / columns as f32).max(0.0);
    let high = PICTURE + 2.0 * (part::XS + part::field()) + GAP;
    let lines = count.div_ceil(columns);
    let shown = lines.clamp(1, ROWS) as f32 * high;
    kit::bare_scroll(ui);
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let area = ScrollArea::vertical().id_salt("importOutlines.files").max_height(shown).auto_shrink([false, true]);
    area.show_rows(ui, high, lines, |ui, seen| {
        for line in seen {
            let row = ui.allocate_space(vec2(ui.available_width(), high)).1;
            for nth in 0..columns {
                let at = line * columns + nth;
                if at >= count {
                    break;
                }
                let rect = Rect::from_min_size(pos2(row.left() + nth as f32 * (cell + GAP), row.top()), vec2(cell, high - GAP));
                panel::salted(ui, ("importOutlines.file", at), |ui| file(ui, rect, at, work, words, done));
            }
        }
    });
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

    let below = |top: f32| Rect::from_min_size(pos2(rect.left(), top + part::XS), vec2(rect.width(), part::field()));
    let name = below(frame.bottom());
    let line = below(name.bottom());
    let unread = work.files.files.get(at).is_none_or(|one| one.outline.is_err());
    if let Some(typed) = work.names.get_mut(at)
        && Text::new(words.name.as_str(), None).limit(MAX_NAME).bad(wrong).off(unread).live(ui, name, typed).entered.is_some()
    {
        done.named = Some(at);
    }
    let code = item.unicode.map_or_else(|| "–".to_string(), |code| format!("U+{code:04X}"));
    if let Some(why) = &item.problem {
        kit::lay_line(ui, line.left_center(), why, font(part::TEXT), look.bad, line.width());
    } else if item.taken {
        // The list stands where the code does otherwise.
        kit::lay_line(ui, frame.left_top() + vec2(part::S, part::L), &code, font(part::OVER_LIST), look.quiet, frame.width() - 2.0 * part::S);
        let choices = [
            Choice::new(Existing::Replace, words.replace.as_str()).off(!item.can_replace),
            Choice::new(Existing::Add, words.add_as.as_str().replace("{name}", &item.add_as)),
            Choice::new(Existing::Skip, words.leave_out.as_str()),
        ];
        if let Some(existing) = List::new(words.taken.as_str(), Some(&item.existing), &choices).show(ui, line) {
            done.existing = Some((at, existing));
        }
    } else {
        kit::lay_line(ui, line.left_center(), &code, font(part::TEXT), look.quiet, line.width());
    }
}

/// The drawing in `room` as it will stand in the font: the letter field fills the height.
fn paint(ui: &Ui, room: Rect, at: usize, item: &Item, work: &Work) {
    let (look, metrics) = (Look::of(ui), &work.stand.metrics);
    let scale = (room.height() - 2.0 * MARGIN) / (metrics.ascender - metrics.descender) as f32;
    if !(scale.is_finite() && scale > 0.0) {
        return;
    }
    let high = |y: f64| room.top() + MARGIN + (metrics.ascender - y) as f32 * scale;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
    for y in [metrics.cap_height, 0.0, metrics.descender] {
        painter.hline(room.x_range(), high(y), Stroke::new(1.0, look.hair));
    }
    let outline = work.files.files.get(at).and_then(|one| one.outline.as_ref().ok());
    let (Some(outline), Some(Some(drawn))) = (outline, work.drawn.get(at)) else { return };
    let Ok(fit) = outline.fit(&work.settings, metrics, work.stand.step) else { return };
    let origin = pos2(room.center().x + (fit.dx - fit.advance / 2.0) as f32 * scale, high(fit.dy));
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

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Msg>> {
        if self.closing {
            return Some(DialogResult::Cancel);
        }
        let words = Env::of(ui).words::<ImportOutlinesWords>();
        let work = &mut self.work;
        work.plan_again();
        let wide = WIDE.min(ui.ctx().content_rect().width() - 2.0 * part::DIALOG_SIDE);
        let (done, closed) = dialog::show(ui, "importOutlines", words.title.as_str(), wide, |ui| view(ui, work, &words));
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
    if let Some(result) = host.take::<ImportOutlinesDialog>() {
        app.importing = None;
        if let DialogResult::Ok(import) = result {
            app.sent.push(import);
        }
    }
    let now = app.importing.as_ref().and_then(|importing| Some((Arc::clone(&importing.files), Stand::of(app, importing.doc)?)));
    match (host.get_mut::<ImportOutlinesDialog>(), now) {
        (Some(dialog), Some((files, stand))) => {
            if Arc::ptr_eq(&dialog.work.files, &files) {
                dialog.work.stand = stand;
            } else {
                dialog.work = Work::new(files, stand);
            }
        }
        (Some(dialog), None) => {
            app.importing = None;
            dialog.closing = true;
        }
        (None, Some((files, stand))) => {
            let _ = host.open(ImportOutlinesDialog { work: Work::new(files, stand), closing: false });
        }
        (None, None) => app.importing = None,
    }
}

/// After a person's import of files as glyphs of their own, which are chosen then, Glyphs shows them.
pub fn after_run(app: &mut GlyphCraftApp, command: &str, result: &Value) {
    let some = |key: &str| result.get(key).and_then(Value::as_array).is_some_and(|names| !names.is_empty());
    if command == IMPORT && result.get("replaced").is_some() && (some("added") || some("replaced")) {
        crate::places::frame::show_letters(app);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use craft::ui::runtime::commands::CommandRef;
    use serde_json::json;

    use super::{ID, code_of};
    use crate::app::Msg;
    use crate::places::testing::{choose, press, steps, window};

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
        assert_eq!(t.app.view.font_view.selected, ["home", "ring"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_first_code_is_a_code_or_none() {
        assert_eq!(code_of(" u+e010 ", "None"), Ok(Some(0xE010)));
        assert_eq!((code_of("", "None"), code_of("none", "None")), (Ok(None), Ok(None)));
        assert_eq!(code_of("home", "None"), Err(()));
    }
}
