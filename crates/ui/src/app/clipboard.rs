//! The system clipboard, app side.
//!
//! - Copy and Cut on the canvas run `edit.copy` and `edit.cut` on the selection and put the `json` text of the result
//!   on the clipboard; our own fragment pastes back without loss, and `edit.paste` also reads the SVG other apps put
//!   there.
//!   In the window with places the text also holds the same parts of the other masters, and a paste gives each its own
//!   (`shell::every_master`).
//! - On the canvas with nothing selected in the open glyph, Copy runs `edit.copy` on the whole glyph, as in Font View, and
//!   says which drawing of it is shown ([`whole_glyph`]). A single copied glyph, from either view, pastes on the canvas as its
//!   drawing (`intoGlyph`); several are added to the font.
//! - In Font View, Copy runs `edit.copy` with the selected glyphs and Font View's master and puts the copied glyphs
//!   (the `glyphcraft-glyphs` text) on the clipboard; Paste runs `edit.paste` with that text, which adds the glyphs (a
//!   taken name gets the first free `.001` suffix), in this document or another. Text that holds no copied glyphs is
//!   not pasted in Font View.
//! - Copy Attributes puts the `text` of `edit.copyAttributes` on the clipboard; Paste Attributes waits for the
//!   clipboard's text as Paste does and runs `edit.pasteAttributes` on the canvas selection.
//! - Paste After waits for the text the same way and runs `edit.pasteAfter` with the copied glyphs on the edited glyph.
//! - Copy Glyph Names (the glyph menus) puts the `text` of `glyph.copyGlyphNames` on the clipboard.
//! - Edit › Paste and Paste Special fired without text wait for the clipboard's text ([`Clipboard::request`]). On the
//!   desktop the shell reads it from the system clipboard at once ([`read_waiting`], through
//!   `GlyphCraftApp::clipboard_reader`) and calls [`paste`]; without a reader (tests, the browser) it asks the window for
//!   a paste event and takes the text when it arrives. Paste Special opens `dialog.pasteSpecial` on
//!   copied glyphs, with the selected glyphs as its `targets` and Font View's master, or on the canvas the edited glyph
//!   and the master of the layer it shows. One copied glyph over one other begins with Selected Glyphs.
//! - Drawing apps put a PDF on the clipboard, which the text reader does not carry. On the canvas the desktop app's
//!   [`ClipboardFlavours`] (`GlyphCraftApp::clipboard_flavours`) reads it off the window's thread: Paste whose text is
//!   neither our fragment nor SVG, or that finds no text, starts the read with the edited glyph's targets and document
//!   as they are then ([`read_waiting`]). When the read ends, a later frame runs `edit.paste` with the PDF as base64 on
//!   those targets, or with the text when the clipboard holds no PDF ([`finish_pdf`]). Paste Special and Font View
//!   never read the PDF; without a reader (tests, the browser) only text is pasted.
//! - Font View's master is the current master (`view.selectMaster`). A drawing pastes into the layer the canvas shows
//!   (the Layers panel's pick), as the tools edit it.
//! - Only a person's copy reaches the system clipboard: a copy the control channel names (`engine.execute`) returns
//!   its text in the reply and leaves the clipboard alone.
//!
//! - In Font Info's Features sidebar, Copy runs `font.features.copyEntries` on the selected entries and puts its `text`
//!   on the clipboard; Paste (`font.info.features.paste`) asks for the clipboard's text and runs
//!   `font.features.pasteEntries` with it. Copy and Paste fired while one of the sidebar's lists holds the keyboard
//!   focus (Cmd+C, Cmd+V) go to that list, which posts the same commands ([`to_focused_list`]).
//! - In the Project panel, Copy and Paste (`window.project.copy`, `window.project.paste`) copy and duplicate instances;
//!   Paste asks for the clipboard's text and hands it back to `window.project.paste`. Copy and Paste fired while the
//!   instance list holds the keyboard focus go to that list, which posts the same commands.
//!
//! - In Font Info, Copy, Cut, Paste and Cmd+Delete act on the selected rows while nothing has the keyboard
//!   (`panels::font_info::rows::takes_edits`), through `font.info.rows.copy` and its siblings. The Masters and Exports
//!   lists take Copy and Paste for the rows too, so rows copied from one entry paste on others after a click on them.
//!   Edit › Paste of copied rows while the panel shows pastes them into the shown tab (`font.info.pasteRows`).
//!
//! - In the Kerning window, Copy runs `kerning.copyPairs` on the selected rows and puts its `text` on the clipboard;
//!   Paste (`dialog.pasteKerningConflict` without pairs) asks for the clipboard's text and pastes it into the master and
//!   direction listed, or into the master it names in the direction of the text; Select All selects every listed row. A menu gives the keyboard focus back to the list before its
//!   command runs, so the Edit menu reaches the list as the keys do.
//!
//! The text goes out through [`Clipboard::out`], which the shell hands to the window's clipboard.
//!
//! Why paste reads the clipboard itself: craft hands the platform's paste event only to a focused component that lists
//! Paste (a text field, a list taking edit commands, a canvas whose key use lists it). Anywhere else the event stands for
//! the Cmd+V chord, which fires `edit.paste`, and its text is dropped, so a paste event the app asks for never reaches
//! it. craft's own read path, `craft::platform::clipboard::Clipboard`, reads the text instead. The full version in craft
//! would hand the dropped text to the app with the fired command (a `paste` on the fired command or on `FrameOutput`),
//! which also covers the browser build, where the clipboard can only be read from a paste event.

use base64::Engine as _;
/// Wakes the window when a clipboard read that runs off its thread ends.
pub use craft::host::Wake;
use craft::ui::runtime::commands::CommandRef;
use craft_ext::ui::list::{EditCommand, deliver};
use serde_json::{Map, Value, json};

use super::{GlyphCraftApp, Msg};
use crate::panels::font_info::rows;

const COPY: &str = "edit.copy";
const CUT: &str = "edit.cut";
const PASTE: &str = "edit.paste";
const PASTE_SPECIAL: &str = "edit.pasteSpecial";
const SELECT_ALL: &str = "edit.selectAll";
/// The commands whose shortcut is Cmd+Delete.
const REMOVE_GLYPH: &str = "glyph.removeGlyph";
const REMOVE_FIELD: &str = "font.info.removeField";
const COPY_ATTRIBUTES: &str = "edit.copyAttributes";
const PASTE_ATTRIBUTES: &str = "edit.pasteAttributes";
const PASTE_AFTER: &str = "edit.pasteAfter";
/// The `format` the engine writes into copied glyphs (`edit.copy` with `glyphs`).
const GLYPHS_FORMAT: &str = "glyphcraft-glyphs";
/// The `format` of copied corner components (`edit.copy` with `corners`).
const CORNERS_FORMAT: &str = "glyphcraft-corners";
/// The `format` of copied caps, segment components and brushes (`edit.copy` with `caps`, `segmentComponents` or
/// `brushes`).
const ATTACHMENTS_FORMAT: &str = "glyphcraft-attachments";
/// Longest clipboard text a paste takes.
pub const MAX_PASTE_BYTES: usize = 16 * 1024 * 1024;

/// Largest PDF a paste takes from the clipboard: `edit.paste`'s limit.
pub const MAX_PASTE_PDF_BYTES: usize = 64 << 20;
/// How often a frame looks for the end of a clipboard read, should the reader not wake the window.
pub const READ_POLL: std::time::Duration = std::time::Duration::from_millis(100);

/// Reads the system clipboard's text: `Ok(None)` when it holds none.
pub type ReadClipboardFn = fn() -> Result<Option<String>, String>;

/// What reading the clipboard's PDF gave: the PDF, `None` when the clipboard holds none, or why it could not be read
/// (data larger than the limit included).
pub type PdfRead = Result<Option<Vec<u8>>, String>;

/// Clipboard data the text reader does not carry. The desktop app gives `GlyphCraftApp::clipboard_flavours` one;
/// without it (the browser, tests) only text is pasted.
pub trait ClipboardFlavours: Send {
    /// Starts reading the PDF on the system clipboard, refusing more than `max_bytes`, unless a read is running
    /// already. The read must not hold up the caller: the desktop app runs it on a thread of its own and calls `wake`
    /// when it ends.
    fn request_pdf(&mut self, max_bytes: usize, wake: Wake);
    /// The result of the read started last, once it has ended; `None` while it runs, and after its result was taken.
    fn take_pdf(&mut self) -> Option<PdfRead>;
}

/// A clipboard read under way: `edit.paste` with the targets of the moment it started, the document they are in, and
/// the text to paste when the clipboard holds no PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingPdf {
    pub command: CommandRef,
    pub document: Option<u64>,
    pub text: Option<String>,
}

/// The system clipboard's text, through craft's clipboard (size limits included). Not in the browser build, whose
/// clipboard is read from paste events only.
#[cfg(not(target_arch = "wasm32"))]
pub fn system_text() -> Result<Option<String>, String> {
    use craft::platform::clipboard::{Clipboard as SystemReader, SystemClipboard};
    SystemReader::new(SystemClipboard::new()).read_text().map_err(|e| e.to_string())
}

/// Which paste waits for the clipboard's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteKind {
    Paste,
    Special,
    /// To the caret in a text of the window with places.
    Text,
    /// Copied glyphs into the font, whatever the canvas holds.
    Glyphs,
    /// Copied attributes onto the selected paths or nodes.
    Attributes,
    /// Copied glyphs after the content of the edited glyph.
    After,
    /// Feature entries into the Features sidebar.
    FeatureEntries,
    /// Font Info rows into what the shown tab shows (`font.info.rows.paste`).
    InfoRows,
    /// Kerning pairs (`dialog.pasteKerningConflict`) into the master the command named and the direction of the text, or
    /// into the master and direction the Kerning window lists.
    KerningPairs,
    /// Instances copied in the Project panel, into the project with this id (`window.project.paste`).
    ProjectInstances(u64),
}

/// The clipboard's state on the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clipboard {
    /// Text for the system clipboard, put there by the shell in the next pass.
    pub out: Option<String>,
    /// A paste waits for the clipboard's text.
    pub request: Option<PasteKind>,
    /// The master a waiting paste of kerning goes to, when it named one.
    pub master: Option<String>,
    /// The master that a waiting Paste is kept to, when it was asked for in that one only (`shell::every_master::ONLY`).
    pub only: Option<String>,
    /// The pass the window was asked for the clipboard's text in.
    pub asked: Option<u64>,
    /// The clipboard's PDF is being read for this paste.
    pub pending: Option<PendingPdf>,
}

/// After a run of `id`: Copy and Cut put their `json` text on the clipboard, Copy Glyph Names, Copy Feature Entries and
/// Copy Kerning Pairs their `text`.
pub fn after_run(app: &mut GlyphCraftApp, id: &str, result: &Value) {
    let key = match id {
        COPY | CUT => "json",
        COPY_ATTRIBUTES | "glyph.copyGlyphNames" | "font.features.copyEntries" | "font.info.copyRows" | "kerning.copyPairs" => "text",
        _ => return,
    };
    if let Some(text) = result.get(key).and_then(Value::as_str) {
        app.clipboard.out = Some(text.to_string());
    }
}

fn is_empty(params: &Value) -> bool {
    params.is_null() || params.as_object().is_some_and(Map::is_empty)
}

/// Why the paste `id` has no drawing to go into, at a weight between two masters.
fn off_between(app: &GlyphCraftApp, id: &str) -> Option<String> {
    let spec = glyphcraft_engine::find_command(id)?;
    super::targets::off_between(app, spec).map(|why| format!("{}: {why}", spec.label))
}

/// Whether `command` is a paste that reads the clipboard first: it names nothing to paste.
pub(super) fn waits(command: &CommandRef) -> bool {
    [PASTE, PASTE_SPECIAL, PASTE_ATTRIBUTES, PASTE_AFTER].contains(&command.id.as_str())
        && ["json", "svg", "pdf", "text"].iter().all(|k| command.params.get(k).is_none_or(Value::is_null))
}

/// A clipboard command the person fired (menu item, shortcut), after its targets were filled. Returns the command to
/// run, or `None` when it waits for the clipboard's text: Paste and Paste Special with nothing to paste ask the window
/// for it. Copy and Cut in Font View copy the selected glyphs.
pub fn fired(app: &mut GlyphCraftApp, command: CommandRef) -> Option<CommandRef> {
    match command.id.as_str() {
        PASTE | PASTE_SPECIAL if ["json", "svg", "pdf", "text"].iter().all(|k| command.params.get(k).is_none_or(Value::is_null)) => {
            app.clipboard.request = Some(if command.id == PASTE { PasteKind::Paste } else { PasteKind::Special });
            app.clipboard.only = None;
            None
        }
        PASTE_ATTRIBUTES if command.params.get("text").is_none_or(Value::is_null) => {
            app.clipboard.request = Some(PasteKind::Attributes);
            None
        }
        // In Font View, or with no glyph to paste into, the refusal comes before the clipboard is read.
        PASTE_AFTER
            if !app.font_view_shows()
                && app.targets_chosen()
                && ["json", "text"].iter().all(|k| command.params.get(k).is_none_or(Value::is_null)) =>
        {
            app.clipboard.request = Some(PasteKind::After);
            None
        }
        COPY if is_empty(&command.params) && in_font_view(app) => {
            let mut m = Map::new();
            m.insert("glyphs".into(), json!(app.view.tabs().selected()));
            if let Some(master) = font_view_master(app) {
                m.insert("master".into(), json!(master));
            }
            Some(CommandRef::with_params(COPY, Value::Object(m)))
        }
        _ => Some(command),
    }
}

/// The Copy that a person `fired`, which became `targeted` when its targets were filled. With nothing selected in the open glyph
/// it is for the whole glyph, and names the drawing that is shown: the layer, and the side that is edited. Any other command is
/// `targeted`.
pub(super) fn whole_glyph(app: &GlyphCraftApp, fired: &CommandRef, targeted: CommandRef) -> CommandRef {
    // Between two masters the selection belongs to a drawing that doesn't show.
    let selected = app.between().is_none() && (!app.view.selected().selection.is_empty() || crate::canvas::images::is_selected(app));
    if fired.id != COPY || !is_empty(&fired.params) || app.font_view_shows() || !app.targets_chosen() || selected {
        return targeted;
    }
    let Some(glyph) = targeted.params.get("glyph") else { return targeted };
    let mut params = Map::new();
    params.insert("glyphs".into(), json!([glyph]));
    let shown = ["layer", "side"].into_iter().filter_map(|key| Some((key.to_string(), targeted.params.get(key)?.clone())));
    let shown: Map<String, Value> = shown.collect();
    if shown.contains_key("layer") {
        params.insert("shown".into(), Value::Object(shown));
    }
    CommandRef::with_params(COPY, Value::Object(params))
}

/// The edit command a fired command stands for while a list holds the keyboard focus: the Edit menu's, and with
/// `by_key` the two commands Cmd+Delete fires.
fn edit_command(id: &str, by_key: bool) -> Option<EditCommand> {
    match id {
        REMOVE_GLYPH | REMOVE_FIELD if by_key => Some(EditCommand::Delete),
        COPY => Some(EditCommand::Copy),
        CUT => Some(EditCommand::Cut),
        PASTE => Some(EditCommand::Paste),
        SELECT_ALL => Some(EditCommand::SelectAll),
        _ => None,
    }
}

/// Whether the command `id`, chosen in a menu while a text field has the keyboard, is about the text in it. What is typed stays
/// open for it.
pub(super) fn is_for_text(id: &str) -> bool {
    edit_command(id, false).is_some() || matches!(id, "edit.undo" | "edit.redo")
}

/// Hands an Edit command the person fired with no parameters to the list that holds the keyboard focus and takes it
/// (the Features sidebar and the Project panel's instance list take Copy and Paste, the Masters and Exports lists of
/// Font Info take all but Select All, the Kerning window's list takes Copy, Paste and Select All), else to the selected
/// Font Info rows while nothing has the keyboard; `true` when the list took it, and the document is left alone.
/// `by_key`: a key fired it, so a click on Glyph › Remove Glyph never reaches a list.
pub fn to_focused_list(app: &mut GlyphCraftApp, command: &CommandRef, by_key: bool) -> bool {
    let Some(edit) = edit_command(&command.id, by_key) else { return false };
    let Some(ctx) = app.window.as_ref().filter(|_| is_empty(&command.params)) else { return false };
    if deliver(ctx, edit) {
        return true;
    }
    let Some(id) = rows::edit_row_command(edit).filter(|_| rows::takes_edits(ctx)) else { return false };
    ctx.request_repaint();
    app.sent.push(Msg::Shell(CommandRef::new(id)));
    true
}

/// Whether the Font Info panel shows a tab with rows.
fn info_rows_show(app: &GlyphCraftApp) -> bool {
    let panel = crate::shell::dock::PanelId::FontInfo;
    app.view.panel_shows(panel) && app.models.font_info.shown_rows().is_some()
}

/// Whether clipboard text holds Font Info rows: ours, or the property list the reference app copies.
fn holds_info_rows(text: &str) -> bool {
    let t = text.trim_start();
    let ours = t.starts_with("{\"") && t.contains("glyphcraftRows");
    (ours || t.starts_with('(')) && glyphcraft_engine::fontinfo::rows::from_text(text).is_ok_and(|rows| !rows.is_empty())
}

/// Font View shows with glyphs selected: copying and pasting act on whole glyphs.
fn in_font_view(app: &GlyphCraftApp) -> bool {
    !app.view.tabs().selected().is_empty() && app.font_view_shows()
}

/// Font View's master: the current master (`view.selectMaster`).
pub(crate) fn font_view_master(app: &GlyphCraftApp) -> Option<String> {
    let font = app.session.font().ok()?;
    crate::shell::masters::current_master(font, app.view.tab()).map(|m| m.id.clone())
}

/// The master of the layer the canvas shows (the Layers panel's pick), else the current master.
fn canvas_master(app: &GlyphCraftApp) -> Option<String> {
    let font = app.session.font().ok()?;
    crate::canvas::tools::active_master(font, &app.view).map(|m| m.id.clone())
}

/// Whether clipboard text holds copied glyphs rather than a drawing.
fn holds_glyphs(text: &str) -> bool {
    text.trim_start().starts_with('{') && text.contains(GLYPHS_FORMAT)
}

/// Whether clipboard text holds copied corner components, or copied caps, segment components or brushes, which
/// `edit.paste` puts onto the nodes in `points`.
fn holds_corners(text: &str) -> bool {
    text.trim_start().starts_with('{') && (text.contains(CORNERS_FORMAT) || text.contains(ATTACHMENTS_FORMAT))
}

/// The message that pastes `text` as `kind` asks: `edit.paste` into the edited glyph (on the canvas; a single copied glyph as
/// its drawing) or the copied glyphs into the font (in Font View), or Paste Special's dialog. Errors when there is nothing to paste, or no glyph
/// to paste a drawing into ([`GlyphCraftApp::targets_chosen`]).
pub fn paste_msg(app: &mut GlyphCraftApp, text: &str, kind: PasteKind) -> Result<Msg, String> {
    if text.len() > MAX_PASTE_BYTES {
        return Err(format!("Paste: the clipboard's text is larger than {} MiB", MAX_PASTE_BYTES >> 20));
    }
    if text.trim().is_empty() {
        return Err("Paste: the clipboard holds no text".into());
    }
    if kind == PasteKind::FeatureEntries {
        return Ok(Msg::run("font.features.pasteEntries", json!({ "text": text })));
    }
    if kind == PasteKind::InfoRows || (kind == PasteKind::Paste && holds_info_rows(text) && info_rows_show(app)) {
        let (target, _) = app.models.font_info.shown_rows().ok_or("Paste: the shown Font Info tab has no rows")?;
        let mut params = target.params();
        params.insert("text".into(), json!(text));
        return Ok(Msg::run("font.info.pasteRows", Value::Object(params)));
    }
    if let PasteKind::ProjectInstances(project) = kind {
        let params = json!({ "project": project, "text": text });
        return Ok(Msg::Shell(CommandRef::with_params(crate::shell::project::PASTE, params)));
    }
    if matches!(kind, PasteKind::Attributes | PasteKind::After) {
        let id = if kind == PasteKind::After { PASTE_AFTER } else { PASTE_ATTRIBUTES };
        if app.font_view_shows() || !app.targets_chosen() {
            return Err(super::select_glyph_first(id));
        }
        if let Some(why) = off_between(app, id) {
            return Err(why);
        }
        if kind == PasteKind::After && !holds_glyphs(text) {
            return Err("Paste After: the clipboard holds no copied glyphs; copy glyphs in Font View first".into());
        }
        let mut command = crate::canvas::tools::targets::with_targets(app, CommandRef::new(id));
        let mut params = match command.params {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        params.insert("text".into(), json!(text));
        command.params = Value::Object(params);
        return Ok(Msg::Run(command));
    }
    if kind == PasteKind::KerningPairs {
        let mut params = Map::new();
        params.insert("text".into(), json!(text));
        if let Some(master) = app.clipboard.master.take() {
            params.insert("master".into(), json!(master));
        } else {
            params.insert("direction".into(), json!(crate::app::models::kerning_window::direction(&app.view).name()));
            if let Some(master) = crate::shell::kerning_window::listed_master(app) {
                params.insert("master".into(), json!(master));
            }
        }
        return Ok(Msg::Shell(CommandRef::with_params("dialog.pasteKerningConflict", Value::Object(params))));
    }
    let glyphs = holds_glyphs(text);
    if glyphs && kind == PasteKind::Paste && app.clipboard.only.is_some() && glyphcraft_engine::cmd::copied_names(text).len() > 1 {
        app.clipboard.only = None;
        return Err(crate::shell::every_master::several_glyphs());
    }
    if kind == PasteKind::Special {
        if !glyphs {
            return Err("Paste Special: the clipboard holds no copied glyphs".into());
        }
        // With no glyph chosen the copied glyphs go over the glyphs of their names, not over the font's first glyph.
        let targets: Vec<String> = if in_font_view(app) {
            app.view.tabs().selected().to_vec()
        } else if app.targets_chosen() {
            crate::canvas::tools::target(&app.session, &app.view).map(|t| t.glyph).into_iter().collect()
        } else {
            Vec::new()
        };
        let mut params = Map::new();
        params.insert("text".into(), json!(text));
        if glyphcraft_engine::cmd::over_another(text, &targets) {
            params.insert("mode".into(), json!("selected"));
        }
        if !targets.is_empty() {
            params.insert("targets".into(), json!(targets));
        }
        let master = if !in_font_view(app) && app.targets_chosen() { canvas_master(app) } else { font_view_master(app) };
        if let Some(master) = master {
            params.insert("master".into(), json!(master));
        }
        return Ok(Msg::Shell(CommandRef::with_params("dialog.open", json!({"dialog": "dialog.pasteSpecial", "params": params}))));
    }
    if kind == PasteKind::Glyphs && !glyphs {
        return Err("Paste: the clipboard holds no copied glyphs to add to the font".into());
    }
    if glyphs && (kind == PasteKind::Glyphs || app.font_view_shows()) {
        return Ok(Msg::run(PASTE, json!({ "text": text })));
    }
    if app.font_view_shows() && in_font_view(app) {
        return Err("Paste: the clipboard holds no copied glyphs to add to the font".into());
    }
    if !app.targets_chosen() {
        return Err(super::select_glyph_first(PASTE));
    }
    if let Some(why) = off_between(app, PASTE) {
        return Err(why);
    }
    let mut command = crate::canvas::tools::targets::with_targets(app, CommandRef::new(PASTE));
    let mut params = match command.params {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    let points = &app.view.selected().selection.points;
    if holds_corners(text) && !points.is_empty() {
        params.insert("points".into(), json!(points.iter().map(|&(s, n)| [s, n]).collect::<Vec<_>>()));
    }
    if glyphs {
        params.insert("intoGlyph".into(), json!(true));
    }
    params.insert("text".into(), json!(text));
    params.insert("holes".into(), json!(true));
    command.params = Value::Object(params);
    keep_to_one(app, &mut command);
    Ok(Msg::Run(command))
}

/// Keeps a paste to the master it was asked for, when that was one only.
fn keep_to_one(app: &mut GlyphCraftApp, command: &mut CommandRef) {
    if let Some(master) = app.clipboard.only.take() {
        crate::shell::every_master::keep(command, Some(&master));
    }
}

/// Takes the clipboard's text for the paste that waits for it from `GlyphCraftApp::clipboard_reader` and pastes it.
/// On the canvas, text that is neither our fragment nor SVG, or no text, starts reading the clipboard's PDF instead
/// ([`start_pdf`]). `false` when no paste waits or the app has no reader: the shell then asks the window for a paste
/// event.
pub fn read_waiting(app: &mut GlyphCraftApp) -> bool {
    let (Some(kind), Some(read)) = (app.clipboard.request, app.clipboard_reader) else { return false };
    app.clipboard.request = None;
    app.clipboard.asked = None;
    // The place that has the keys may have lent the canvas to another since the command.
    crate::places::frame::outside_command(app);
    let read = read();
    if kind == PasteKind::Paste && reads_pdf(app) {
        match &read {
            Ok(Some(text)) if !pasteable(text) && !(holds_info_rows(text) && info_rows_show(app)) && text.len() <= MAX_PASTE_BYTES => {
                start_pdf(app, Some(text.clone()));
                return true;
            }
            Ok(None) => {
                start_pdf(app, None);
                return true;
            }
            _ => {}
        }
    }
    match read {
        Ok(Some(text)) => paste(app, &text, kind),
        Ok(None) => app.status = "Paste: the clipboard holds no text".into(),
        Err(e) => app.status = format!("Paste: {e}"),
    }
    true
}

/// Whether `edit.paste` can read clipboard text: JSON (our fragment or copied glyphs) or an SVG document. Other text
/// gives way to the clipboard's PDF.
fn pasteable(text: &str) -> bool {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    t.starts_with('{') || (t.starts_with('<') && t.contains("<svg"))
}

/// Whether a paste may read the clipboard's PDF: the app has a reader, and the paste goes into a glyph on the canvas.
fn reads_pdf(app: &GlyphCraftApp) -> bool {
    app.clipboard_flavours.is_some() && !app.font_view_shows() && app.targets_chosen()
}

/// Starts reading the clipboard's PDF for a paste into the edited glyph, with `text` to paste should the clipboard
/// hold no PDF. While another read runs, this paste is dropped with a message.
fn start_pdf(app: &mut GlyphCraftApp, text: Option<String>) {
    if let Some(why) = off_between(app, PASTE) {
        app.status = why;
        return;
    }
    if app.clipboard.pending.is_some() {
        app.status = "Paste: the clipboard is still being read for the last paste".into();
        return;
    }
    let mut command = crate::canvas::tools::targets::with_targets(app, CommandRef::new(PASTE));
    keep_to_one(app, &mut command);
    let document = app.session.active().map(|d| d.id);
    let wake = match &app.window {
        Some(ctx) => {
            let ctx = ctx.clone();
            Wake::new(move || ctx.request_repaint())
        }
        None => Wake::none(),
    };
    let Some(reader) = app.clipboard_flavours.as_mut() else { return };
    reader.request_pdf(MAX_PASTE_PDF_BYTES, wake);
    app.clipboard.pending = Some(PendingPdf { command, document, text });
}

/// Once the running clipboard read has ended, posts `edit.paste` with the PDF on the targets taken when the read
/// started, or with the text when the clipboard holds no PDF. It waits while a dialog is open. A PDF that cannot be
/// read, or a document closed or switched meanwhile, leaves a message in the status line. Returns whether a read still
/// runs, so the window looks again after [`READ_POLL`].
pub fn finish_pdf(app: &mut GlyphCraftApp) -> bool {
    if app.clipboard.pending.is_none() {
        return false;
    }
    if app.dialogs.open.is_some() {
        return true;
    }
    let read = match app.clipboard_flavours.as_mut() {
        Some(reader) => match reader.take_pdf() {
            Some(read) => read,
            None => return true,
        },
        None => Ok(None),
    };
    let Some(PendingPdf { mut command, document, text }) = app.clipboard.pending.take() else { return false };
    let (key, value) = match read {
        Ok(Some(bytes)) if bytes.len() > MAX_PASTE_PDF_BYTES => {
            app.status = format!("Paste: the clipboard's PDF is larger than {} MiB", MAX_PASTE_PDF_BYTES >> 20);
            return false;
        }
        Ok(Some(bytes)) => ("pdf", Value::String(base64::engine::general_purpose::STANDARD.encode(bytes))),
        Ok(None) => match text {
            Some(text) => ("text", Value::String(text)),
            None => {
                app.status = "Paste: the clipboard holds no text".into();
                return false;
            }
        },
        // The text, if any, is neither our fragment nor SVG, so the reason the PDF failed is the one worth showing.
        Err(e) => {
            app.status = format!("Paste: the clipboard's PDF cannot be read: {e}");
            return false;
        }
    };
    if app.session.active().map(|d| d.id) != document {
        app.status = "Paste: the document changed while the clipboard was read; nothing was pasted".into();
        return false;
    }
    let mut params = match command.params {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    params.insert(key.into(), value);
    params.insert("holes".into(), json!(true));
    command.params = Value::Object(params);
    app.sent.push(Msg::Run(command));
    false
}

/// Pastes `text` as `kind` asks, after what views posted: the shell calls it when the clipboard's text arrives.
pub fn paste(app: &mut GlyphCraftApp, text: &str, kind: PasteKind) {
    if kind == PasteKind::Text && text.len() <= MAX_PASTE_BYTES {
        crate::places::commands::paste_text(app, text);
        return;
    }
    match paste_msg(app, text, kind) {
        Ok(msg) => app.sent.push(msg),
        Err(e) => app.status = e,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use craft::host::Host;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::{ClipboardFlavours, PasteKind, PdfRead, ReadClipboardFn, Wake, finish_pdf, read_waiting};
    use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};

    fn copied() -> Result<Option<String>, String> {
        Ok(Some("feature liga { sub f i by f_i; } liga;".to_string()))
    }

    fn empty() -> Result<Option<String>, String> {
        Ok(None)
    }

    /// With a reader, a waiting paste takes the system clipboard's text at once, without a paste event; without one
    /// it keeps waiting for the window's event; an empty clipboard says so in the status line.
    #[test]
    fn a_waiting_paste_reads_the_system_clipboard() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.clipboard.request = Some(PasteKind::FeatureEntries);
        assert!(!read_waiting(&mut app), "no reader: the paste waits for the window's event");
        assert_eq!(app.clipboard.request, Some(PasteKind::FeatureEntries));

        app.clipboard_reader = Some(copied);
        assert!(read_waiting(&mut app));
        assert_eq!(app.clipboard.request, None);
        assert_eq!(app.sent, vec![Msg::run("font.features.pasteEntries", json!({ "text": "feature liga { sub f i by f_i; } liga;" }))]);

        app.sent.clear();
        app.clipboard_reader = Some(empty);
        app.clipboard.request = Some(PasteKind::Paste);
        assert!(read_waiting(&mut app));
        assert!(app.sent.is_empty());
        assert_eq!(app.status, "Paste: the clipboard holds no text");
    }

    /// A one-page PDF with a 100-point page drawing a 50-point black square.
    fn square_pdf() -> Vec<u8> {
        let content = "0 0 0 rg 0 0 50 50 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        let mut out = b"%PDF-1.5\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
        out
    }

    /// A clipboard holding `pdf` beside the text of the app's reader. A read ends once `delay` calls have looked for
    /// it, as a read on another thread would; `requests` counts the reads started.
    struct PdfClipboard {
        pdf: Option<Vec<u8>>,
        delay: usize,
        waiting: Option<usize>,
        requests: Arc<AtomicUsize>,
    }

    impl ClipboardFlavours for PdfClipboard {
        fn request_pdf(&mut self, _: usize, _: Wake) {
            if self.waiting.is_none() {
                self.requests.fetch_add(1, Ordering::Relaxed);
                self.waiting = Some(self.delay);
            }
        }

        fn take_pdf(&mut self) -> Option<PdfRead> {
            let left = self.waiting?;
            if left > 0 {
                self.waiting = Some(left - 1);
                return None;
            }
            self.waiting = None;
            Some(Ok(self.pdf.clone()))
        }
    }

    fn caption() -> Result<Option<String>, String> {
        Ok(Some("a caption".to_string()))
    }

    fn svg() -> Result<Option<String>, String> {
        Ok(Some(r#"<svg xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="10" height="10"/></svg>"#.to_string()))
    }

    /// An Edit View tab on glyph A over a clipboard whose text `text` gives and whose PDF (`pdf`) is read in `delay`
    /// calls; and the count of reads started.
    fn pdf_app(text: ReadClipboardFn, pdf: Option<Vec<u8>>, delay: usize) -> (GlyphCraftApp, Arc<AtomicUsize>) {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
        app.drain();
        let requests = Arc::new(AtomicUsize::new(0));
        app.clipboard_reader = Some(text);
        app.clipboard_flavours = Some(Box::new(PdfClipboard { pdf, delay, waiting: None, requests: Arc::clone(&requests) }));
        (app, requests)
    }

    /// Edit › Paste or the paste key: the paste waits for the clipboard and the shell reads it.
    fn paste(app: &mut GlyphCraftApp, kind: PasteKind) {
        app.clipboard.request = Some(kind);
        assert!(read_waiting(app));
    }

    /// The `edit.paste` posted last and its `key` parameter.
    fn posted(app: &GlyphCraftApp, key: &str) -> Option<serde_json::Value> {
        app.sent.iter().rev().find_map(|m| match m {
            Msg::Run(c) if c.id == "edit.paste" => c.params.get(key).cloned(),
            _ => None,
        })
    }

    /// On the canvas, text that is neither our fragment nor SVG, or no text, gives way to the clipboard's PDF, which a
    /// later frame pastes as `pdf`; SVG pastes as text without a read, Paste Special and Font View never read it,
    /// and with no PDF on the clipboard the text is pasted.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_canvas_pastes_the_clipboards_pdf_when_no_readable_text_comes() {
        use base64::Engine as _;

        let (mut app, requests) = pdf_app(caption, Some(square_pdf()), 0);
        paste(&mut app, PasteKind::Paste);
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        assert!(app.sent.is_empty(), "nothing is pasted before the read ends");
        assert!(!finish_pdf(&mut app), "the read ended");
        assert_eq!(posted(&app, "pdf"), Some(json!(base64::engine::general_purpose::STANDARD.encode(square_pdf()))));
        let glyph = posted(&app, "glyph").and_then(|g| g.as_str().map(str::to_string)).unwrap();
        let shapes = |app: &GlyphCraftApp| app.session.font().unwrap().glyph(&glyph).unwrap().layers.first().unwrap().shapes.len();
        let before = shapes(&app);
        app.drain();
        assert_eq!(shapes(&app), before + 1, "the PDF's square was pasted");

        // No text on the clipboard reads the PDF too.
        app.clipboard_reader = Some(empty);
        paste(&mut app, PasteKind::Paste);
        assert_eq!(requests.load(Ordering::Relaxed), 2);
        assert!(!finish_pdf(&mut app));

        // SVG pastes as it is; Paste Special never reads the PDF.
        app.sent.clear();
        app.clipboard_reader = Some(svg);
        paste(&mut app, PasteKind::Paste);
        assert!(posted(&app, "text").is_some());
        app.clipboard_reader = Some(caption);
        paste(&mut app, PasteKind::Special);
        assert_eq!(requests.load(Ordering::Relaxed), 2, "no PDF read for SVG or Paste Special");

        // With no PDF on the clipboard the text is pasted.
        let (mut app, _) = pdf_app(caption, None, 0);
        paste(&mut app, PasteKind::Paste);
        assert!(!finish_pdf(&mut app));
        assert_eq!(posted(&app, "text"), Some(json!("a caption")));

        // Font View takes no drawing, from the PDF or else.
        let mut app = GlyphCraftApp::new(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let requests = Arc::new(AtomicUsize::new(0));
        app.clipboard_reader = Some(caption);
        app.clipboard_flavours = Some(Box::new(PdfClipboard { pdf: Some(square_pdf()), delay: 0, waiting: None, requests: Arc::clone(&requests) }));
        paste(&mut app, PasteKind::Paste);
        assert_eq!(requests.load(Ordering::Relaxed), 0);
        assert!(app.clipboard.pending.is_none());
    }

    /// A slow read pastes later, into the targets taken when it started; a paste made meanwhile is dropped with a
    /// message, and a document switched meanwhile pastes nothing.
    #[test]
    #[allow(clippy::unwrap_used, clippy::panic)]
    fn a_slow_clipboard_read_pastes_later_into_the_targets_it_started_with() {
        let (mut app, requests) = pdf_app(caption, Some(square_pdf()), 2);
        paste(&mut app, PasteKind::Paste);
        let started = app.clipboard.pending.clone().unwrap().command;
        assert!(finish_pdf(&mut app), "the read runs");
        paste(&mut app, PasteKind::Paste);
        assert_eq!(app.status, "Paste: the clipboard is still being read for the last paste");
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        assert!(finish_pdf(&mut app));
        assert!(!finish_pdf(&mut app));
        match app.sent.last() {
            Some(Msg::Run(c)) => {
                assert_eq!(c.id, "edit.paste");
                assert_eq!(c.params.get("glyph"), started.params.get("glyph"));
                assert!(c.params.get("pdf").is_some());
            }
            other => panic!("expected edit.paste, got {other:?}"),
        }

        let (mut app, _) = pdf_app(caption, Some(square_pdf()), 1);
        paste(&mut app, PasteKind::Paste);
        app.run_now(Msg::run("file.new", json!({})), false).unwrap();
        assert!(finish_pdf(&mut app));
        assert!(!finish_pdf(&mut app));
        assert!(posted(&app, "pdf").is_none());
        assert_eq!(app.status, "Paste: the document changed while the clipboard was read; nothing was pasted");
    }
}
