//! The edit view's text commands. Editing the text, moving its cursor, stepping the current glyph, the writing direction
//! and the kerning mode are engine commands (`glyphcraft_engine::text_session`); the window runs them on the live tab's
//! text ([`before_engine`], [`after_engine`]). The shell commands here change view state only: text mode, the group
//! members, the measurement line and showing a kerning pair. None makes an undo step, and a command that fails changes
//! nothing. `ui.inspect` reports the text under `editText`.

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::edit_tabs::{EditTab, PreviewSettings, Shows};
use glyphcraft_engine::model::{Font, MAX_COORDINATE};
use glyphcraft_engine::text_session::{SampleChoice, TabFeatures, TextSession, WINDOW_TAB, names_window_tab};
pub(crate) use glyphcraft_engine::text_session::{glyph_item, parse_items as items};
use glyphcraft_spacing::kerning::{Position, facing, members};
use glyphcraft_textlayout::{Item, Text};
use glyphcraft_window::tabs::TabAct;
use serde_json::{Map, Value, json};

use super::TEXT_TOOL;
use super::features::Features;
use crate::app::GlyphCraftApp;
use crate::shell::commands::{Module, UiCommand};
use crate::shell::preview;

pub const MODULE: Module = Module { commands: COMMANDS, run };

const fn command(
    id: &'static str,
    label: &'static str,
    menu: &'static [&'static str],
    shortcut: Option<&'static str>,
    params: &'static str,
) -> UiCommand {
    UiCommand { id, label, menu, shortcut, params }
}

const COMMANDS: &[UiCommand] = &[
    command(
        "editView.toggleTextMode",
        "Toggle Text Mode",
        &[],
        None,
        "{mode?: \"text\" | \"edit\"} switch the edit view between typing text (the Text tool) and editing the current glyph (the Select tool); omitted: the other one. Entering text mode puts the cursor before the edited glyph",
    ),
    command(
        "kerning.showPairInEditView",
        "Show Pair in Edit View",
        &[],
        None,
        "{left: name|\"@group\", right: name|\"@group\"} put a kerning pair into the edit view's text in place of the pair at the current glyph (the current glyph and the one before it; with no glyph before it, at the cursor); the cursor ends between the two. A group stands for its first member on the side facing the pair in the tab's direction. While Font View shows, the tab shown last comes to the front; with none open the pair opens in a new tab",
    ),
    command(
        "view.setMeasurementLineHeight",
        "Set Measurement Line Height",
        &[],
        None,
        "{y: number (from -32768 to 32767)} put the measurement line at this height above the baseline, in font units",
    ),
];

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let empty = Map::new();
    let p = command.params.as_object().unwrap_or(&empty);
    let id = command.id.as_str();
    if id == "editView.toggleTextMode" {
        return toggle(app, p);
    }
    if id == "view.setMeasurementLineHeight" {
        let y = p.get("y").and_then(Value::as_f64).ok_or("`y` (height above the baseline) is required")?;
        if !y.is_finite() || y.abs() > MAX_COORDINATE {
            return Err(format!("`y` must lie within ±{MAX_COORDINATE}"));
        }
        app.view.text.measurement_height = Some(y);
        app.view.text.touch();
        return Ok(());
    }
    if id == "kerning.showPairInEditView" {
        return show_pair(app, p);
    }
    Err(format!("unknown command `{id}`"))
}

/// `editView.toggleTextMode`: the Text tool for text mode, the Select tool for edit mode.
fn toggle(app: &mut GlyphCraftApp, p: &Map<String, Value>) -> Result<(), String> {
    let on = super::text_mode(&app.view);
    let text = match string(p, "mode")? {
        None => !on,
        Some("text") => true,
        Some("edit") => false,
        Some(other) => return Err(format!("`mode` must be \"text\" or \"edit\", got \"{other}\"")),
    };
    if text == on {
        return Ok(());
    }
    if text {
        super::hold_shown_glyph(app);
        // The cursor goes before the edited glyph; at the end of the text it stays after the last one.
        let mut next = Text::clone(&app.view.tab().text);
        let len = next.len();
        let cursor = next.cursor();
        let before = match next.edited_index() {
            Some(i) if i + 1 == cursor && cursor == len => cursor,
            Some(i) => i,
            None => cursor,
        };
        let current = next.current_glyph().map(str::to_string);
        next.set_cursor(before);
        next.set_current_glyph(current.as_deref());
        app.tab(TabAct::Text { text: next, goes: false });
    }
    let tool = if text { TEXT_TOOL } else { "select" };
    app.view.tool = tool;
    app.view_changed();
    crate::canvas::tools::apply::select_tool(app, tool)?;
    super::sync(app);
    Ok(())
}

/// `kerning.showPairInEditView`: the pair in place of the pair at the current glyph, the cursor between the two.
pub fn show_pair(app: &mut GlyphCraftApp, p: &Map<String, Value>) -> Result<(), String> {
    let left = string(p, "left")?.ok_or("`left` (a glyph name or @group) is required")?.to_string();
    let right = string(p, "right")?.ok_or("`right` (a glyph name or @group) is required")?.to_string();
    show_pair_of(app, &left, &right, None)
}

/// Shows the pair of the sides `left` and `right`, whose groups face each other in `direction` (`None`: the tab's).
pub(crate) fn show_pair_of(
    app: &mut GlyphCraftApp,
    left: &str,
    right: &str,
    direction: Option<glyphcraft_textlayout::Direction>,
) -> Result<(), String> {
    let font = app.session.font().map_err(|e| e.to_string())?;
    let direction = direction.unwrap_or_else(|| app.view.text.direction.layout());
    let l = side_glyph(font, direction, Position::First, left)?;
    let r = side_glyph(font, direction, Position::Second, right)?;
    if !crate::shell::tabs::bring_edit_view(app) {
        crate::shell::tabs::open_glyphs(app, &[l, r])?;
        super::set_direction(app, direction);
        let mut next = Text::clone(&app.view.tab().text);
        next.set_cursor(1);
        app.tab(TabAct::Text { text: next, goes: true });
        return Ok(());
    }
    let font = app.session.font().map_err(|e| e.to_string())?;
    if !super::shows_text(font, &app.view) {
        super::hold_shown_glyph(app);
    }
    let font = app.session.font().map_err(|e| e.to_string())?;
    let mut next = Text::clone(&app.view.tab().text);
    let range = match next.edited_index() {
        Some(i) if i > 0 && next.item_glyph(i - 1).is_some() => i - 1..i + 1,
        _ => {
            let c = next.cursor();
            c..c
        }
    };
    let start = range.start;
    next.replace(range, vec![glyph_item(font, &l), glyph_item(font, &r)]).map_err(|e| e.to_string())?;
    next.set_cursor(start + 1);
    app.tab(TabAct::Text { text: next, goes: true });
    Ok(())
}

/// The glyph a pair side shows: the glyph itself, or the first member of the group on the side facing the pair.
fn side_glyph(font: &Font, direction: glyphcraft_textlayout::Direction, position: Position, side: &str) -> Result<String, String> {
    match side.strip_prefix('@') {
        None => font.glyph(side).map(|g| g.name.clone()).ok_or_else(|| format!("the font has no glyph `{side}`")),
        Some(group) => {
            let side = facing(direction, position);
            members(font, side, group)
                .first()
                .map(|m| m.to_string())
                .ok_or_else(|| format!("no glyph has the {} kerning group `{group}`", side.name()))
        }
    }
}

fn string<'a>(p: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

/// What a command sets in the live tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The text with its cursor and current glyph. The shown glyph follows.
    Text,
    Direction,
    Kerning,
    Features,
    /// The sample string chosen last.
    Sample,
}

/// The engine's commands on the tab that shows, when they name none, that the window hands its live tab to
/// ([`before_engine`]), each with what it sets there, which is all that comes back ([`after_engine`]); a query sets nothing.
/// [`NOT_HERE`] has the others: together they are the commands with `glyphcraft_engine::CommandSpec::showing_tab`.
pub const ON_LIVE_TAB: &[(&str, &[Part])] = &[
    ("editView.insertText", &[Part::Text]),
    ("editView.setText", &[Part::Text]),
    ("editView.getText", &[]),
    ("editView.setCursor", &[Part::Text]),
    ("editView.moveCursor", &[Part::Text]),
    ("editView.delete", &[Part::Text]),
    ("edit.addPlaceholder", &[Part::Text]),
    ("editView.previousGlyph", &[Part::Text]),
    ("editView.nextGlyph", &[Part::Text]),
    ("editView.previousVisibleGlyph", &[Part::Text]),
    ("editView.nextVisibleGlyph", &[Part::Text]),
    ("editView.setWritingDirection", &[Part::Direction]),
    ("kerning.setMode", &[Part::Kerning]),
    ("editView.copyText", &[]),
    ("editView.pasteText", &[Part::Text]),
    ("editView.setFeature", &[Part::Features]),
    ("editView.clearTabFeatures", &[Part::Features]),
    ("editView.setTabLocalizedForms", &[Part::Features]),
    ("editView.featureList", &[]),
    ("editView.showPairInTab", &[Part::Text, Part::Direction]),
    ("editView.setSampleText", &[Part::Text, Part::Sample]),
    ("editView.stepSampleText", &[Part::Text, Part::Sample]),
    ("editView.layout", &[]),
    ("editView.hit", &[]),
    ("editView.kerningContext", &[]),
    ("preview.editViewLine", &[]),
    ("preview.line", &[]),
    ("preview.render", &[]),
];

/// What the command `id` sets in the live tab; `None` when it is not one of [`ON_LIVE_TAB`].
pub fn on_live_tab(id: &str) -> Option<&'static [Part]> {
    ON_LIVE_TAB.iter().find(|(command, _)| *command == id).map(|(_, parts)| *parts)
}

/// The engine's commands on the tab that shows, when they name none, that are refused then, and why.
pub const NOT_HERE: &[(&str, &str)] = &[
    ("editView.pointer", "the window's canvas takes the pointer itself: send ui.pointer"),
    ("editView.key", "the window takes the keys itself: send ui.key"),
    ("editView.openDisplayStrings", "the window opens them itself with their file: send view.newTab with a `text`"),
    ("editView.storeDisplayStrings", "the window stores the texts of its tabs itself as it saves: send file.save"),
];

/// Whether the engine command `id` with `params` works on the tab that shows, because the parameters name none.
pub fn on_showing_tab(id: &str, params: &Value) -> bool {
    glyphcraft_engine::find_command(id).and_then(|command| command.showing_tab).is_some_and(|leaves| leaves(params))
}

/// Refuses a command on a tab of the window's own that it does not reach: one of [`ON_LIVE_TAB`] takes the one that shows, any
/// other command none.
pub fn check_tab(app: &GlyphCraftApp, id: &str, params: &Value) -> Result<(), String> {
    let live = on_live_tab(id).is_some();
    let named = params.get("tab").and_then(Value::as_str).filter(|_| names_window_tab(params));
    if let Some(tab) = named {
        if !live {
            return Err(format!("`{id}` does not reach `{tab}`, a tab of the window's own"));
        }
        if tab != window_tab(app.view.tabs().live_id()) {
            return Err(format!("`{tab}` is not the tab that shows: show it with view.showTab first"));
        }
    } else if !on_showing_tab(id, params) {
        return Ok(());
    } else if !live {
        let why = NOT_HERE.iter().find(|(other, _)| *other == id).map_or("the window does not hand that one over", |(_, why)| *why);
        return Err(format!("`{id}` works on the tab that shows when it names none, and {why}"));
    }
    if id == "editView.setWritingDirection" && params.get("bidi") == Some(&Value::Bool(true)) {
        return Err("the window lays each line out in one direction: `bidi` can only be on in a `tab` of the engine's".into());
    }
    Ok(())
}

/// The engine tab id the window gives the text of its tab `tab` (0: no tab is live).
fn window_tab(tab: Option<u64>) -> String {
    format!("{WINDOW_TAB}{}", tab.unwrap_or(0))
}

/// Before an engine command of [`ON_LIVE_TAB`] that leaves its tab to the one that shows: the live tab goes to the engine under
/// the window's tab id, with its text as it shows (`editView.getText` alone gives the text behind a glyph that shows by itself)
/// and how it draws. Nothing changes in the window: the command may fail. One that sets something gets the tab id in `params`,
/// by which a recording knows it; a visible-glyph step gets Font View's list. Returns the tab id, for [`after_engine`]. A
/// command that names its own `tab` works on the engine's text of that tab alone.
pub fn before_engine(app: &mut GlyphCraftApp, id: &str, params: &mut Value) -> Option<String> {
    let parts = on_live_tab(id).filter(|_| on_showing_tab(id, params) || names_window_tab(params))?;
    if matches!(id, "editView.previousGlyph" | "editView.nextGlyph" | "editView.previousVisibleGlyph" | "editView.nextVisibleGlyph") {
        crate::places::frame::leave_part(app);
    }
    let tab = window_tab(app.view.tabs().live_id());
    let alone = if id == "editView.getText" { None } else { super::shown_alone(app) };
    let state = &app.view.text;
    let sample = state.samples.current.and_then(|index| {
        let string = crate::dialogs::sample_strings::groups(&app.session).into_iter().flat_map(|group| group.strings).nth(index)?;
        Some(SampleChoice { index, string })
    });
    let session = TextSession {
        text: alone.unwrap_or_else(|| Text::clone(&app.view.tab().text)),
        direction: state.direction,
        kerning: state.kerning,
        features: TabFeatures {
            active: state.features.active.clone(),
            localized: state.features.localized,
            script: state.features.script.clone(),
            language: state.features.language.clone(),
        },
        sample,
        measurement_height: state.measurement_height,
        ..TextSession::default()
    };
    let map = params.as_object_mut()?;
    let drawn = drawn(app);
    app.session.lend_tab(&tab, session, drawn).ok()?;
    if !parts.is_empty() {
        map.insert("tab".into(), json!(tab));
    }
    if id.ends_with("VisibleGlyph") && !map.contains_key("listed") {
        let listed: Vec<&str> = app.models.font_view.rows.iter().map(|r| r.name.as_str()).collect();
        map.insert("listed".into(), json!(listed));
    }
    Some(tab)
}

/// The master, the layers and the previews of the live tab, as the engine keeps those of its own.
fn drawn(app: &GlyphCraftApp) -> EditTab {
    let shown = app.view.tab();
    let font = app.session.font().ok();
    // The master of a picked layer; that of a master has its id.
    let home = |glyph: &str, id: &String| {
        let layer = font.and_then(|font| font.glyph(glyph)).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == *id));
        layer.map_or(id, |layer| &layer.master).clone()
    };
    let layers = shown.layers.iter().map(|(glyph, layer)| (glyph.clone(), layer.clone(), home(glyph, layer)));
    let preview = |target| {
        let (options, shows) = (app.view.preview.options(target), app.view.preview.shows(target));
        PreviewSettings {
            shows: match shows {
                preview::Shows::Master => Shows::Master,
                preview::Shows::Instance(name) => Shows::Instance(name.clone()),
                preview::Shows::All => Shows::All,
                preview::Shows::Location => Shows::Location(app.view.preview.location(target).clone()),
            },
            invert: options.invert,
            flip: options.flip,
            blur: options.blur(),
            offset: options.offset(),
            always_center: options.always_center,
        }
    };
    let mut tab = EditTab::of_window(shown.master.clone(), layers);
    tab.area = preview(preview::Target::Area);
    tab.panel = preview(preview::Target::Panel);
    tab
}

/// After the engine command `id` ran on the window's tab `tab`: when it succeeded, what it sets ([`ON_LIVE_TAB`]) comes back
/// to the live tab. The engine keeps no copy.
pub fn after_engine(app: &mut GlyphCraftApp, id: &str, tab: &str, ok: bool) {
    let Some(session) = app.session.take_back_tab(tab) else { return };
    let Some(parts) = on_live_tab(id).filter(|parts| ok && !parts.is_empty()) else { return };
    let sets = |part: Part| parts.contains(&part);
    let state = &mut app.view.text;
    if sets(Part::Direction) {
        state.direction = session.direction;
    }
    if sets(Part::Kerning) {
        state.kerning = session.kerning;
    }
    if sets(Part::Features) {
        let TabFeatures { active, localized, script, language } = session.features;
        state.features = Features { active, localized, script, language };
    }
    if sets(Part::Sample) {
        state.samples.current = session.sample.map(|sample| sample.index);
    }
    if id == "editView.setText" || sets(Part::Sample) {
        state.fit_pending = true;
    }
    state.touch();
    app.view_changed();
    if sets(Part::Text) {
        app.tab(TabAct::Text { text: session.text, goes: true });
    }
}
