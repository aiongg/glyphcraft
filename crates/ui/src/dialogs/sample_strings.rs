//! Sample strings: the Select Sample Text window (`editView.sampleStrings`) and the commands that put a stored sample
//! string into the edit view's text.
//!
//! The strings come from the user settings (`sampleStrings.groups`, a list of `{name, strings}`); while nothing is
//! stored, a built-in list of our own writing stands in. A string is written as the settings write it: `/name ` names
//! a glyph, `/Placeholder` is a placeholder, and the two characters `\n` are a line break.
//!
//! Choosing a string replaces the whole text (`editView.setText`). Next and Previous step through the strings of all
//! groups in order and wrap around at the ends.
//!
//! | In the window | Does |
//! |---|---|
//! | click a string | puts it into the text; the window closes unless it is pinned |
//! | Up, Down | puts the previous or next string into the text; the window stays open |
//! | Choose, Return | puts the selected string into the text and closes the window |
//! | Close, Escape | closes the window |
//! | Pin | keeps the window open after a click (`sampleStrings.togglePinned`) |

use std::borrow::Cow;

use craft::behavior::{ColumnKey, ColumnWidth, Selection, SelectionChange, keyed};
use craft::ui::buttons::ToggleButton;
use craft::ui::contract::{
    Bind, CollectionEvent, ColumnSpec, FieldLayout, LeadSource, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::form::Field;
use craft::ui::list::ListRow;
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::runtime::focus;
use craft::ui::table::Table;
use craft::ui::text::TextField;
use egui::Ui;
use glyphcraft_engine::Session;
pub use glyphcraft_engine::sample_strings::{Group, MAX_GROUPS, MAX_NAME_CHARS, MAX_STRING_BYTES, MAX_STRINGS, as_text, default_groups};
use serde_json::{Map, Value, json};

use super::windows;
use crate::app::{GlyphCraftApp, Msg};
use crate::shell::commands::{Module, UiCommand};

craft::ui::words! {
    /// The words of the Select Sample Text window.
    pub struct SampleStringsWords {
        title: "glyphcraftSampleStrings.title" = "Select Sample Text";
        choose: "glyphcraftSampleStrings.choose" = "Choose";
        close: "glyphcraftSampleStrings.close" = "Close";
        pin: "glyphcraftSampleStrings.pin" = "Pin";
        pin_tip: "glyphcraftSampleStrings.pinTip" = "Keep this window open after choosing a string";
        list: "glyphcraftSampleStrings.list" = "Sample strings";
        group: "glyphcraftSampleStrings.group" = "Group";
        string: "glyphcraftSampleStrings.string" = "String";
        none: "glyphcraftSampleStrings.none" = "No sample strings";
    }
}

/// Rows the list shows before it scrolls: the dialog body scrolls too, so the list must be capped.
const LIST_ROWS: u16 = 16;

const GROUP: ColumnKey = ColumnKey::new("group");
const STRING: ColumnKey = ColumnKey::new("string");

/// The window's state, part of the edit view's text state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SampleStrings {
    pub open: bool,
    pub pinned: bool,
    /// The string chosen last, counted over all groups in order.
    pub current: Option<usize>,
    /// What it said: the list can change after it.
    pub said: String,
}

/// Where the string `said`, chosen at `at`, stands in `strings` now: at the same place, else the first that says the same.
fn place_of<T>(strings: &[T], at: usize, said: &str, says: impl Fn(&T) -> &str) -> Option<usize> {
    let same = |one: &T| says(one) == said;
    strings.get(at).filter(|one| same(one)).map(|_| at).or_else(|| strings.iter().position(same))
}

/// The groups the settings hold; the built-in ones while none are stored.
pub fn groups(session: &Session) -> Vec<Group> {
    glyphcraft_engine::sample_strings::groups(session.settings())
}

/// The group the field of Settings › Sample Texts holds, from pass to pass.
#[derive(Clone, Default)]
struct Held {
    /// Counts the groups the field has held: what was typed and its Undo end with each.
    serial: u64,
    group: Option<Group>,
    /// Where the group stood, among how many.
    at: usize,
    count: usize,
    field: Option<egui::Id>,
    name_field: Option<egui::Id>,
}

impl Held {
    fn memo() -> egui::Id {
        egui::Id::unique("settings.strings.held")
    }

    fn has_keyboard(&self, ctx: &egui::Context) -> bool {
        [self.field, self.name_field].into_iter().flatten().any(|id| ctx.memory(|m| m.has_focus(id)) || focus::has(ctx, id))
    }

    /// Where the held group stands now. It keeps its place while what stands there has its name or its strings and the
    /// list is as long as it was, as one change by this field or another writer alters only one of the two. Otherwise it
    /// is the group that reads the same, the nearest to that place.
    fn place(&self, groups: &[Group]) -> Option<usize> {
        let held = self.group.as_ref()?;
        let same_count = groups.len() == self.count;
        let there = |g: &Group| g == held || (same_count && (g.name == held.name || g.strings == held.strings));
        if groups.get(self.at).is_some_and(there) {
            return Some(self.at);
        }
        groups.iter().enumerate().filter(|(_, g)| *g == held).map(|(at, _)| at).min_by_key(|at| at.abs_diff(self.at))
    }
}

/// The field with the strings of one group, one per line, at least `least` lines high. It shows the group at `selected`;
/// while one types in it, it stays with its group, wherever a change of the list takes that one. With `captions` (the
/// name's and the strings'), as the window with places has it, a field with the group's name stands above, each field
/// has its caption above it, and the second caption is what the strings' field is called, instead of `label`. Gives the
/// place of the group it shows.
pub(super) fn strings_field(
    ui: &mut Ui,
    groups: &[Group],
    selected: usize,
    label: Label,
    least: usize,
    captions: Option<[Label; 2]>,
    sent: &mut Vec<Msg>,
) -> Option<usize> {
    let mut held: Held = ui.ctx().data(|data| data.get_temp(Held::memo())).unwrap_or_default();
    let typing = held.has_keyboard(ui.ctx());
    let place = held.place(groups);
    let followed = place.filter(|_| typing);
    let shown = followed.unwrap_or(selected.min(groups.len().saturating_sub(1)));
    if place != Some(shown) {
        held.serial = held.serial.wrapping_add(1);
    }
    let group = groups.get(shown);
    held.group = group.cloned();
    held.at = shown;
    held.count = groups.len();
    held.field = None;
    held.name_field = None;
    if followed.is_some_and(|at| at != selected) {
        sent.push(Msg::Shell(CommandRef::with_params("app.settings", json!({ "group": shown }))));
    }
    if let Some(group) = group {
        let serial = held.serial;
        if let Some([name, _]) = &captions {
            let mut out = None;
            Field::new(name.clone()).layout(FieldLayout::Above).show(ui, |ui, _| {
                let field = TextField::new(name.clone(), Bind::given(group.name.clone())).select_on_focus().limit(MAX_NAME_CHARS);
                out = Some(field.id_salt("settings.strings.name").edit_target(serial).sizing(Sizing::FillWidth).show(ui));
            });
            if let Some(out) = out {
                held.name_field = Some(out.response.id);
                if let Some(typed) = out.events.committed().map(|typed| typed.trim())
                    && !typed.is_empty()
                    && typed != group.name
                {
                    sent.push(Msg::Shell(CommandRef::with_params("settings.renameSampleStringGroup", json!({ "group": shown, "name": typed }))));
                }
            }
        }
        let strings = |ui: &mut Ui, label: Label| {
            let field = TextField::new(label, Bind::given(group.strings.join("\n"))).lines(group.strings.len().clamp(least, 16));
            field.id_salt("settings.strings").edit_target(serial).sizing(Sizing::FillWidth).show(ui)
        };
        let out = match captions {
            Some([_, caption]) => {
                let mut out = None;
                Field::new(caption.clone()).layout(FieldLayout::Above).show(ui, |ui, _| out = Some(strings(ui, caption.clone())));
                out
            }
            None => Some(strings(ui, label)),
        };
        if let Some(out) = out {
            held.field = Some(out.response.id);
            if let Some(typed) = out.events.committed() {
                let strings: Vec<&str> = typed.lines().filter(|l| !l.is_empty()).collect();
                sent.push(Msg::Shell(CommandRef::with_params("settings.setSampleStrings", json!({ "group": shown, "strings": strings }))));
            }
        }
    }
    ui.ctx().data_mut(|data| data.insert_temp(Held::memo(), held));
    group.map(|_| shown)
}

/// The group the field holds is removed or replaced: what comes into its place is another one, also when it reads alike.
pub(super) fn forget_held(ctx: &egui::Context) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Held>(Held::memo()).group = None);
}

/// Whether one types in a field of [`strings_field`]. The page then stays with that field's group.
pub(super) fn typing(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<Held>(Held::memo())).is_some_and(|held| held.has_keyboard(ctx))
}

/// What was clicked acts now. While `busy`, as when one types in a field, the keyboard is taken from there first and the
/// click acts in the next pass: the field gives what was typed to what it was typed in, and the page is free to go on.
pub(super) fn when_free<T: Copy + Send + Sync + 'static>(ui: &Ui, salt: &str, busy: bool, clicked: Option<T>) -> Option<T> {
    let (waiting, pass) = (egui::Id::unique((salt, "waiting")), ui.ctx().cumulative_pass_nr());
    let waited = ui.data(|data| data.get_temp::<(T, u64)>(waiting));
    ui.data_mut(|data| data.remove::<(T, u64)>(waiting));
    let Some(what) = clicked else {
        // One left over from a window that closed in between is dropped.
        return waited.filter(|(_, then)| pass.checked_sub(*then).is_some_and(|passed| passed <= 2)).map(|(what, _)| what);
    };
    if !busy {
        return Some(what);
    }
    focus::release_keyboard(ui.ctx());
    ui.data_mut(|data| data.insert_temp(waiting, (what, pass)));
    None
}

/// Every string of every group, in order, with its group's name.
fn all_strings(groups: &[Group]) -> Vec<(&str, &str)> {
    groups.iter().flat_map(|g| g.strings.iter().map(move |s| (g.name.as_str(), s.as_str()))).collect()
}

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: "edit.selectSampleText",
        label: "Select Sample Text…",
        menu: &["Edit", "Sample Text"],
        shortcut: Some("Cmd+Alt+F"),
        params: "{index?: integer, text?: string} without index or text, open the sample strings window; index puts that string (counted over all groups in order, from 0) into the edit view in place of its whole text, text puts the given string there; /name, /Placeholder and \\n are read as in the settings. The window closes after a choice unless it is pinned",
    },
    UiCommand {
        id: "edit.selectNextSampleString",
        label: "Select Next Sample String",
        menu: &["Edit", "Sample Text"],
        shortcut: None,
        params: "{} replace the edit view's text with the sample string after the last one chosen (none chosen yet: the first); after the last string comes the first",
    },
    UiCommand {
        id: "edit.selectPreviousSampleString",
        label: "Select Previous Sample String",
        menu: &["Edit", "Sample Text"],
        shortcut: None,
        params: "{} replace the edit view's text with the sample string before the last one chosen (none chosen yet: the last); before the first string comes the last",
    },
    UiCommand {
        id: "sampleStrings.togglePinned",
        label: "Pin Sample Strings Window",
        menu: &[],
        shortcut: None,
        params: "{on?: bool} keep the sample strings window open after a string is chosen (omitted: the other state)",
    },
];

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let empty = Map::new();
    let p = command.params.as_object().unwrap_or(&empty);
    let id = command.id.as_str();
    if id == "sampleStrings.togglePinned" {
        let st = &mut app.view.text.samples;
        st.pinned = match p.get("on") {
            None | Some(Value::Null) => !st.pinned,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err("`on` must be true or false".into()),
        };
        return Ok(());
    }
    let groups = groups(&app.session);
    let strings = all_strings(&groups);
    let count = strings.len();
    let chosen = match id {
        "edit.selectSampleText" => match (p.get("index").filter(|v| !v.is_null()), p.get("text").filter(|v| !v.is_null())) {
            (Some(_), Some(_)) => return Err("give `index` or `text`, not both".into()),
            (Some(i), None) => {
                let i = i
                    .as_u64()
                    .and_then(|i| usize::try_from(i).ok())
                    .filter(|i| *i < count)
                    .ok_or_else(|| format!("`index` must be a whole number below the number of sample strings ({count})"))?;
                Some((Some(i), strings.get(i).map_or("", |s| s.1).to_string()))
            }
            (None, Some(text)) => {
                let text = text.as_str().ok_or("`text` must be a string")?;
                if text.len() > MAX_STRING_BYTES {
                    return Err(format!("`text` holds at most {MAX_STRING_BYTES} bytes"));
                }
                Some((strings.iter().position(|s| s.1 == text), text.to_string()))
            }
            (None, None) => None,
        },
        "edit.selectNextSampleString" | "edit.selectPreviousSampleString" => {
            if count == 0 {
                return Err("there are no sample strings".into());
            }
            let st = &app.view.text.samples;
            // Once the string is gone, from the place it had.
            let current = st.current.and_then(|c| place_of(&strings, c, &st.said, |s| s.1).or(Some(c)).filter(|c| *c < count));
            let i = match (current, id == "edit.selectNextSampleString") {
                (Some(c), true) => (c + 1) % count,
                (Some(c), false) => c.checked_sub(1).unwrap_or(count - 1),
                (None, true) => 0,
                (None, false) => count - 1,
            };
            Some((Some(i), strings.get(i).map_or("", |s| s.1).to_string()))
        }
        other => return Err(format!("unknown command `{other}`")),
    };
    let Some((at, sample)) = chosen else {
        app.view.text.samples.open = true;
        return Ok(());
    };
    crate::shell::commands::run(app, &CommandRef::with_params("editView.setText", json!({ "text": as_text(&sample) })))?;
    let st = &mut app.view.text.samples;
    (st.current, st.said) = (at, sample);
    if id == "edit.selectSampleText" && !st.pinned {
        st.open = false;
    }
    Ok(())
}

/// `ui.inspect`'s `editText.sampleStrings`: `{open, pinned, current, groups: [{name, strings}]}`.
pub fn reply(app: &GlyphCraftApp) -> Value {
    let st = &app.view.text.samples;
    let groups: Vec<Value> = groups(&app.session).into_iter().map(|g| json!({"name": g.name, "strings": g.strings})).collect();
    json!({"open": st.open, "pinned": st.pinned, "current": st.current, "groups": groups})
}

/// The window on the dialog host.
pub struct SampleStringsDialog {
    id: DialogId,
    /// Group name and string, over all groups in order.
    pub strings: Vec<(String, String)>,
    pub pinned: bool,
    pub selection: Selection<usize>,
    open: bool,
    /// What the person did since [`run_dialog`] last took it.
    picked: Vec<Msg>,
}

impl SampleStringsDialog {
    fn new(groups: &[Group], st: &SampleStrings) -> SampleStringsDialog {
        let strings = Self::list(groups);
        let current = st.current.and_then(|at| place_of(&strings, at, &st.said, |s| &s.1));
        let selection = current.map_or_else(Selection::default, Selection::single);
        SampleStringsDialog { id: dialog_id("editView.sampleStrings"), strings, pinned: st.pinned, selection, open: true, picked: Vec::new() }
    }

    fn list(groups: &[Group]) -> Vec<(String, String)> {
        all_strings(groups).into_iter().map(|(g, s)| (g.to_string(), s.to_string())).collect()
    }

    /// Takes the strings the settings have now. The selected one stays selected; nothing is once it is gone.
    fn follow(&mut self, groups: &[Group]) {
        let now = Self::list(groups);
        if self.strings == now {
            return;
        }
        let was = self.selection.items.first().and_then(|at| Some((*at, &self.strings.get(*at)?.1)));
        let at = was.and_then(|(at, said)| place_of(&now, at, said, |s| &s.1));
        self.selection = at.map_or_else(Selection::default, Selection::single);
        self.strings = now;
    }
}

fn shell(id: &str, params: Value) -> Msg {
    Msg::Shell(CommandRef::with_params(id, params))
}

impl StackDialog for SampleStringsDialog {
    /// What the person did in the pass the window closed.
    type Result = Vec<Msg>;

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Vec<Msg>>> {
        if !self.open {
            return Some(DialogResult::Ok(std::mem::take(&mut self.picked)));
        }
        let words = Env::of(ui).words::<SampleStringsWords>();
        let SampleStringsDialog { strings, pinned, selection, open, picked, .. } = self;
        let before = selection.items.first().copied();
        let shown = FormDialog::new(words.title.clone(), Bind::bound(selection))
            .shaped(windows::form(ui, "sampleText"))
            .opened(Bind::bound(open))
            .ok_label(words.choose.clone())
            .cancel_label(words.close.clone())
            .show(ui, |ui, _, selection| {
                let pin = ToggleButton::new(words.pin.clone(), Bind::given(*pinned)).tooltip(words.pin_tip.clone()).show(ui);
                if pin.response.clicked() {
                    picked.push(shell("sampleStrings.togglePinned", json!({})));
                }
                if strings.is_empty() {
                    Text::new(words.none.clone()).shade(Shade::Muted).show(ui);
                    return false;
                }
                let columns = vec![
                    ColumnSpec::new(GROUP, words.group.clone(), ColumnWidth::Content),
                    ColumnSpec::new(STRING, words.string.clone(), ColumnWidth::Content),
                ];
                let positions: Vec<usize> = (0..strings.len()).collect();
                let source = keyed(&positions, |at| *at).with_text(|at| Cow::Owned(strings.get(*at).map_or_else(String::new, |s| s.1.clone())));
                let out = Table::<usize>::new(words.list.clone(), columns)
                    .select(SelectMode::Single)
                    .selection(Bind::bound(selection))
                    .max_rows(LIST_ROWS)
                    .show_items(ui, &source, &mut |at, icx| {
                        let Some((group, string)) = strings.get(*at) else { return ListRow::new("") };
                        ListRow::new(group.clone()).cells(icx.cells()).cell(STRING, string.replace("\\n", " ⏎ "))
                    });
                let by_keys = out.events.iter().any(|e| matches!(e, CollectionEvent::LeadMoved { by: LeadSource::Keys, .. }));
                for event in &out.events {
                    if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event
                        && let Some(&at) = keys.last()
                        && Some(at) != before
                    {
                        // A click chooses the string; Up and Down step to the one before or after and keep the window.
                        picked.push(match (by_keys, before) {
                            (true, Some(b)) if at < b => shell("edit.selectPreviousSampleString", json!({})),
                            (true, Some(_)) => shell("edit.selectNextSampleString", json!({})),
                            _ => shell("edit.selectSampleText", json!({ "index": at })),
                        });
                    }
                }
                !selection.items.is_empty()
            });
        if let Some(selection) = shown.accepted {
            if let Some(&at) = selection.items.first() {
                picked.push(shell("edit.selectSampleText", json!({ "index": at })));
            }
            return Some(DialogResult::Ok(std::mem::take(picked)));
        }
        shown.closed.map(|_| DialogResult::Ok(std::mem::take(picked)))
    }
}

/// Opens the window when the text state asks for it, posts what the person did, and closes it when a choice closed
/// the window.
pub fn run_dialog(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if let Some(result) = host.take::<SampleStringsDialog>() {
        app.view.text.samples.open = false;
        if let DialogResult::Ok(mut msgs) = result {
            app.sent.append(&mut msgs);
        }
    }
    let st = app.view.text.samples.clone();
    match host.get_mut::<SampleStringsDialog>() {
        None if st.open => {
            let groups = groups(&app.session);
            host.open(SampleStringsDialog::new(&groups, &st));
        }
        Some(dialog) => {
            app.sent.append(&mut dialog.picked);
            dialog.follow(&groups(&app.session));
            dialog.pinned = st.pinned;
            if !st.open {
                dialog.open = false;
            }
        }
        None => {}
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;

    use super::*;
    use crate::app::{APP, ViewMsg};
    use crate::dialogs::find_glyphs::FindGlyphsDialog;

    fn app() -> GlyphCraftApp {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
        app.drain();
        app
    }

    fn shell_ok(app: &mut GlyphCraftApp, id: &str, params: Value) {
        app.status.clear();
        app.sent.push(shell(id, params));
        app.drain();
        assert!(app.status.is_empty(), "{id}: {}", app.status);
    }

    fn text(app: &GlyphCraftApp) -> Value {
        crate::canvas::text::reply(app)["text"].clone()
    }

    #[test]
    fn sample_strings_replace_the_text_step_and_wrap_and_the_window_follows_the_state() {
        let mut app = app();
        let count = all_strings(&default_groups()).len();
        let mut host = DialogHost::new();

        shell_ok(&mut app, "edit.selectSampleText", json!({}));
        assert!(app.view.text.samples.open);
        run_dialog(&mut host, &mut app);
        assert!(host.is_open::<SampleStringsDialog>(), "the window opens");
        assert_eq!(host.get::<SampleStringsDialog>().unwrap().strings.len(), count);

        shell_ok(&mut app, "edit.selectSampleText", json!({"index": 1}));
        assert_eq!(text(&app), json!("oooooooo"));
        assert_eq!(app.view.text.samples.current, Some(1));
        assert!(!app.view.text.samples.open, "a choice closes the window");

        shell_ok(&mut app, "edit.selectPreviousSampleString", json!({}));
        shell_ok(&mut app, "edit.selectPreviousSampleString", json!({}));
        assert_eq!(app.view.text.samples.current, Some(count - 1), "before the first comes the last");
        shell_ok(&mut app, "edit.selectNextSampleString", json!({}));
        assert_eq!(app.view.text.samples.current, Some(0), "after the last comes the first");

        shell_ok(&mut app, "sampleStrings.togglePinned", json!({}));
        shell_ok(&mut app, "edit.selectSampleText", json!({}));
        shell_ok(&mut app, "edit.selectSampleText", json!({"index": 6}));
        assert!(app.view.text.samples.open, "a pinned window stays open");
        let lines = text(&app);
        assert!(lines.as_str().unwrap().contains('\n'), "\\n in a sample string is a line break: {lines}");

        app.status.clear();
        app.sent.push(shell("edit.selectSampleText", json!({"index": count})));
        app.drain();
        assert!(!app.status.is_empty(), "an index past the strings is refused");
        assert!(!app.session.doc().unwrap().modified(), "the text is view state");
    }

    /// The window lists what the settings have, so that a row gives the string it shows, and Next goes on from the chosen one.
    #[test]
    fn a_change_of_the_strings_shows_in_the_open_window() {
        let mut app = app();
        let set = |app: &mut GlyphCraftApp, strings: &[&str]| {
            shell_ok(app, "settings.setSampleStrings", json!({"group": 0, "strings": strings}));
        };
        set(&mut app, &["one", "two", "three"]);
        shell_ok(&mut app, "sampleStrings.togglePinned", json!({"on": true}));
        shell_ok(&mut app, "edit.selectSampleText", json!({}));
        shell_ok(&mut app, "edit.selectSampleText", json!({"index": 1}));
        let mut host = DialogHost::new();
        run_dialog(&mut host, &mut app);
        for (strings, selected) in [(&["two", "three"][..], Some(0)), (&["new", "two", "three"], Some(1)), (&["new", "three"], None)] {
            set(&mut app, strings);
            run_dialog(&mut host, &mut app);
            let dialog = host.get_mut::<SampleStringsDialog>().unwrap();
            let listed: Vec<&str> = dialog.strings.iter().take(strings.len()).map(|s| s.1.as_str()).collect();
            assert_eq!((listed.as_slice(), dialog.selection.items.first().copied()), (strings, selected));
        }
        set(&mut app, &["zero", "one", "two", "three"]);
        shell_ok(&mut app, "edit.selectNextSampleString", json!({}));
        assert_eq!(app.view.text.samples.current, Some(3), "after `two`");
    }

    #[test]
    fn find_glyphs_searches_and_inserts_the_selected_results() {
        let mut app = app();
        shell_ok(&mut app, "editView.setText", json!({"glyphs": ["A"]}));
        shell_ok(&mut app, "edit.find", json!({"query": "V"}));
        let st = app.view.text.find.clone();
        assert!(st.open && st.results.iter().any(|r| r.name == "V"), "{st:?}");
        assert_eq!(st.selected.len(), 1, "a new search selects its first result");
        let mut host = DialogHost::new();
        crate::dialogs::find_glyphs::run_dialog(&mut host, &mut app);
        assert!(host.is_open::<FindGlyphsDialog>());

        app.status.clear();
        app.sent.push(shell("edit.find", json!({"select": ["nope"]})));
        app.drain();
        assert!(!app.status.is_empty(), "a glyph that is not a result is refused");

        shell_ok(&mut app, "edit.find", json!({"select": ["V"], "insert": true}));
        assert_eq!(crate::canvas::text::reply(&app)["items"], json!(["A", "V"]));
        assert!(!app.view.text.find.open, "inserting closes the pop-up");
    }

    #[test]
    fn the_typed_in_group_is_found_after_each_change_of_the_list() {
        let g = |name: &str, strings: &[&str]| Group { name: name.to_string(), strings: strings.iter().map(|s| s.to_string()).collect() };
        let (a, b, c, new) = (g("A", &["a"]), g("B", &["b"]), g("C", &["c"]), g("New Group", &[]));
        // What the list was, where the held group stood, what the list is, where the group stands.
        let cases = [
            ("nothing", vec![&a, &b, &c], 1, vec![a.clone(), b.clone(), c.clone()], Some(1)),
            ("one added", vec![&a, &b], 1, vec![a.clone(), b.clone(), new.clone()], Some(1)),
            ("the one above removed", vec![&a, &b, &c], 1, vec![b.clone(), c.clone()], Some(0)),
            ("the one below removed", vec![&a, &b, &c], 1, vec![a.clone(), b.clone()], Some(1)),
            ("itself removed", vec![&a, &b, &c], 1, vec![a.clone(), c.clone()], None),
            ("renamed", vec![&a, &b, &c], 1, vec![a.clone(), g("X", &["b"]), c.clone()], Some(1)),
            ("other strings", vec![&a, &b, &c], 1, vec![a.clone(), g("B", &["x"]), c.clone()], Some(1)),
            ("another renamed", vec![&a, &b, &c], 1, vec![g("X", &["a"]), b.clone(), c.clone()], Some(1)),
            ("all replaced", vec![&a, &b], 1, vec![g("X", &["x"]), g("Y", &["y"])], None),
            ("renamed, with a twin", vec![&new, &new], 1, vec![new.clone(), g("Mine", &[])], Some(1)),
            ("other strings, with a twin", vec![&new, &new], 1, vec![new.clone(), g("New Group", &["x"])], Some(1)),
            ("the one above twins removed", vec![&a, &new, &new], 2, vec![new.clone(), new.clone()], Some(1)),
        ];
        for (change, was, at, is, expected) in cases {
            let held = Held { group: was.get(at).map(|group| (*group).clone()), at, count: was.len(), ..Held::default() };
            assert_eq!(held.place(&is), expected, "{change}");
        }
    }
}
