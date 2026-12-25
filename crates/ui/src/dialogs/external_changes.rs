//! The External Changes dialog: shows `shell::external_changes`' state while it is open and answers through
//! `dialog.externalChanges` actions. First the question (Review…, Reject All, Update All), then the item list of the
//! selected font: a ticked row is accepted, activating a row shows its glyph's stored text.

use std::borrow::Cow;
use std::collections::BTreeSet;

use craft::behavior::{ColumnKey, ColumnWidth, GesturePhase, keyed};
use craft::i18n::fmt;
use craft::ui::choice::Segmented;
use craft::ui::contract::{Bind, CollectionEvent, ColumnSpec, Entry, Show as _, ShowCollection as _, ToggleColumn};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::list::{ListRow, ToggleCell, ToggleState};
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::table::Table;
use egui::{Ui, Vec2, vec2};
use serde_json::{Value, json};

use super::windows;
use crate::app::notices::counted;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};
use crate::shell::external_changes::{COMMAND, ExternalChanges, Item, Line};

craft::ui::words! {
    /// The words of the External Changes dialog.
    pub struct ExternalChangesWords {
        title: "glyphcraftExternalChanges.title" = "External Changes";
        changed_one: template "glyphcraftExternalChanges.changedOne" = "{font} was changed on disk by another program.";
        /// `{fonts}`: their names, with commas between them.
        changed_many: count "glyphcraftExternalChanges.changedMany" =
            "{n} open fonts were changed on disk by another program: {fonts}" | "{n} open fonts were changed on disk by another program: {fonts}";
        /// A heading over changed glyphs.
        layer: template "glyphcraftExternalChanges.layer" = "Layer {name}";
        unsaved: "glyphcraftExternalChanges.unsaved" = "Unsaved edits are kept; only the changes made on disk are offered.";
        review: "glyphcraftExternalChanges.review" = "Review…";
        reject_all: "glyphcraftExternalChanges.rejectAll" = "Reject All";
        update_all: "glyphcraftExternalChanges.updateAll" = "Update All";
        accept_selected: "glyphcraftExternalChanges.acceptSelected" = "Accept Selected";
        fonts: "glyphcraftExternalChanges.fonts" = "Font";
        items: "glyphcraftExternalChanges.items" = "Changed items";
        section: "glyphcraftExternalChanges.section" = "Part";
        item: "glyphcraftExternalChanges.item" = "Item";
        none: "glyphcraftExternalChanges.none" = "Nothing to accept.";
        text: template "glyphcraftExternalChanges.text" = "{glyph}: the file's lines (+) and the document's (−)";
        text_list: "glyphcraftExternalChanges.textList" = "Stored text";
        op: "glyphcraftExternalChanges.op" = "Change";
        line: "glyphcraftExternalChanges.line" = "Line";
        hint: "glyphcraftExternalChanges.hint" = "Untick what to keep as it is; activate an item to see its glyph's text.";
    }
}

/// Rows the lists show together before they scroll: the dialog body scrolls too, so the lists must be capped.
const LIST_ROWS: u16 = 10;
/// The size the review opens at, in points: the rows above, a glyph's text among them, stand in it whole.
const REVIEW_SIZE: Vec2 = vec2(560.0, 540.0);
/// The footer button positions `FormDialog` reports.
const OK: usize = 0;
const REJECT: usize = 1;
const FIRST_EXTRA: usize = 2;

const USE: ColumnKey = ColumnKey::new("use");
const SECTION: ColumnKey = ColumnKey::new("section");
const ITEM: ColumnKey = ColumnKey::new("item");
const OP: ColumnKey = ColumnKey::new("op");
const LINE: ColumnKey = ColumnKey::new("line");

/// What leaving the dialog posts: Reject All is an answer, Escape and the cross are none.
fn left(picked: Option<usize>) -> Value {
    json!({ "action": if picked == Some(REJECT) { "rejectAll" } else { "close" } })
}

/// The label of `item`: the glyph or the part of the font, and in brackets what is special about it.
fn label_of(t: &Tongue, item: &Item) -> String {
    let label = item.label.as_str();
    let at = item.glyph.as_ref().map(String::len).or_else(|| label.find(" (")).unwrap_or(label.len());
    let (name, marks) = label.split_at_checked(at).unwrap_or((label, ""));
    let name = if item.glyph.is_some() { Cow::Borrowed(name) } else { t.name(name) };
    match marks.strip_prefix(" (").and_then(|marks| marks.strip_suffix(')')) {
        Some(marks) => format!("{name} ({})", marks.split(", ").map(|mark| t.name(mark)).collect::<Vec<_>>().join(", ")),
        None => name.into_owned(),
    }
}

/// The heading `section` over `item`. That of a layer has the name of the layer in it.
fn heading_of(t: &Tongue, words: &ExternalChangesWords, section: &str, item: &Item) -> String {
    match section.strip_prefix("Layer ").filter(|_| item.key.starts_with("l:")) {
        Some(name) => words.layer.fill(&[("name", name)]),
        None => t.name(section).into_owned(),
    }
}

/// The dialog: a copy of the app's state, the ticked rows and the actions to post.
pub struct ExternalDialog {
    id: DialogId,
    state: ExternalChanges,
    /// The selected font's items with the heading of each, in list order.
    items: Vec<(String, Item)>,
    /// Ticked rows, as positions in `items`.
    ticked: BTreeSet<usize>,
    font: usize,
    /// `dialog.externalChanges` parameters to post.
    requests: Vec<Value>,
    /// The app closed the dialog: the next pass ends it.
    closing: bool,
    open: bool,
}

impl ExternalDialog {
    fn new(state: &ExternalChanges) -> ExternalDialog {
        let mut dialog = ExternalDialog {
            id: dialog_id("glyphcraft.externalChanges"),
            state: ExternalChanges::default(),
            items: Vec::new(),
            ticked: BTreeSet::new(),
            font: 0,
            requests: Vec::new(),
            closing: false,
            open: true,
        };
        dialog.take(state);
        dialog
    }

    /// Shows `state` from now on.
    fn take(&mut self, state: &ExternalChanges) {
        let mut heading = String::new();
        self.items = state
            .lines
            .iter()
            .filter_map(|line| match line {
                Line::Header(title) => {
                    heading = title.clone();
                    None
                }
                Line::Item(item) => Some((heading.clone(), item.clone())),
            })
            .collect();
        self.ticked = self.items.iter().enumerate().filter(|(_, (_, item))| !state.unticked.contains(&item.key)).map(|(at, _)| at).collect();
        self.font = state.selected;
        self.state = state.clone();
    }

    /// The tick actions that turn `before` into the dialog's ticked rows.
    fn ticks(&self, before: &BTreeSet<usize>) -> Vec<Value> {
        let keys = |on: bool| -> Vec<String> {
            self.items
                .iter()
                .enumerate()
                .filter(|(at, _)| self.ticked.contains(at) == on && before.contains(at) != on)
                .map(|(_, (_, item))| item.key.clone())
                .collect()
        };
        let (on, off) = (keys(true), keys(false));
        let mut out = Vec::new();
        if !on.is_empty() {
            out.push(json!({"action": "tick", "on": true, "keys": on}));
        }
        if !off.is_empty() {
            out.push(json!({"action": "tick", "on": false, "keys": off}));
        }
        out
    }

    fn question(&mut self, ui: &mut Ui, words: &ExternalChangesWords) -> Option<DialogResult<Vec<Value>>> {
        let t = Tongue::of(ui);
        let titles: Vec<&str> = self.state.fonts.iter().map(|f| f.title.as_str()).collect();
        let message = match titles.as_slice() {
            [one] => words.changed_one.fill(&[("font", one)]),
            _ => fmt(&counted(&t, &words.changed_many, titles.len()), &[("fonts", &titles.join(", "))]),
        };
        let unsaved = self.state.fonts.iter().any(|f| f.modified);
        let note = self.state.note.clone();
        let mut value = false;
        let shown = FormDialog::new(words.title.clone(), Bind::bound(&mut value))
            .shaped(windows::question(ui))
            .opened(Bind::bound(&mut self.open))
            .ok_label(words.update_all.clone())
            .cancel_label(words.reject_all.clone())
            .accept_stays_open(true)
            .extra_buttons([FooterButton::new(words.review.clone(), DialogRole::Other)])
            .show(ui, |ui, _, _| {
                Text::new(message.clone()).show(ui);
                if unsaved {
                    Text::new(words.unsaved.clone()).shade(Shade::Muted).show(ui);
                }
                if let Some(note) = &note {
                    Text::new(plain_text::refusal(&t, note, None)).show(ui);
                }
                true
            });
        if shown.picked == Some(FIRST_EXTRA) {
            self.requests.push(json!({"action": "review"}));
        } else if shown.picked == Some(OK) || shown.accepted.is_some() {
            self.requests.push(json!({"action": "updateAll"}));
        } else if shown.picked == Some(REJECT) || shown.closed.is_some() {
            self.requests.push(left(shown.picked));
            return Some(DialogResult::Ok(std::mem::take(&mut self.requests)));
        }
        None
    }

    fn review(&mut self, ui: &mut Ui, words: &ExternalChangesWords) -> Option<DialogResult<Vec<Value>>> {
        let t = Tongue::of(ui);
        let before = self.ticked.clone();
        let fonts: Vec<Entry<usize>> = self.state.fonts.iter().enumerate().map(|(at, f)| Entry::new(at, f.title.clone())).collect();
        let note = self.state.note.clone();
        let text = self.state.text.clone();
        // The glyph's text takes half of the rows, so both lists stay in view.
        let rows = if text.is_some() { LIST_ROWS / 2 } else { LIST_ROWS };
        let mut activated = None;
        let ExternalDialog { items, ticked, font, open, .. } = self;
        let list: &[(String, Item)] = items;
        let mut value = false;
        let shown = FormDialog::new(words.title.clone(), Bind::bound(&mut value))
            .shaped(windows::listing(ui, "externalChanges.review", REVIEW_SIZE))
            .opened(Bind::bound(open))
            .ok_label(words.accept_selected.clone())
            .cancel_label(words.reject_all.clone())
            .accept_stays_open(true)
            .show(ui, |ui, _, _| {
                if fonts.len() > 1 {
                    Segmented::new(words.fonts.clone(), Bind::bound(&mut *font), &fonts).show(ui);
                }
                Text::new(words.hint.clone()).shade(Shade::Muted).show(ui);
                let columns = vec![
                    ColumnSpec::toggle(USE, words.accept_selected.clone(), ToggleColumn::sweepable()),
                    ColumnSpec::new(SECTION, words.section.clone(), ColumnWidth::Content),
                    ColumnSpec::new(ITEM, words.item.clone(), ColumnWidth::Content),
                ];
                let positions: Vec<usize> = (0..list.len()).collect();
                let source = keyed(&positions, |at| *at).with_text(|at| Cow::Owned(list.get(*at).map_or_else(String::new, |(_, i)| label_of(&t, i))));
                let out = Table::<usize>::new(words.items.clone(), columns).max_rows(rows).empty(words.none.clone()).show_items(
                    ui,
                    &source,
                    &mut |at, icx| {
                        let Some((section, item)) = list.get(*at) else { return ListRow::new("") };
                        ListRow::new(heading_of(&t, words, section, item))
                            .cells(icx.cells())
                            .state(icx.row.clone())
                            .cell(ITEM, label_of(&t, item))
                            .toggle(ToggleCell::check(USE, ToggleState::of(ticked.contains(at)), words.accept_selected.clone()))
                    },
                );
                for event in &out.events {
                    match event {
                        CollectionEvent::Activate(at) => activated = list.get(*at).and_then(|(_, item)| item.glyph.clone()),
                        CollectionEvent::Toggle(edit) if matches!(edit.phase(), Some(GesturePhase::Commit) | None) => {
                            if let Some(cell) = edit.value().filter(|cell| cell.column == USE) {
                                if cell.on {
                                    ticked.insert(cell.key);
                                } else {
                                    ticked.remove(&cell.key);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if let Some((glyph, lines)) = &text {
                    Text::new(words.text.fill(&[("glyph", glyph)])).show(ui);
                    let columns = vec![
                        ColumnSpec::new(OP, words.op.clone(), ColumnWidth::Content),
                        ColumnSpec::new(LINE, words.line.clone(), ColumnWidth::Content),
                    ];
                    let positions: Vec<usize> = (0..lines.len()).collect();
                    let source = keyed(&positions, |at| *at).with_text(|at| Cow::Owned(lines.get(*at).map_or_else(String::new, |(_, t)| t.clone())));
                    let _ = Table::<usize>::new(words.text_list.clone(), columns).max_rows(rows).show_items(ui, &source, &mut |at, icx| {
                        let Some((op, line)) = lines.get(*at) else { return ListRow::new("") };
                        ListRow::new(op.clone()).cells(icx.cells()).cell(LINE, line.clone())
                    });
                }
                if let Some(note) = &note {
                    Text::new(plain_text::refusal(&t, note, None)).show(ui);
                }
                true
            });
        if self.font != self.state.selected {
            self.requests.push(json!({"action": "selectFont", "index": self.font}));
        }
        let ticks = self.ticks(&before);
        self.requests.extend(ticks);
        if let Some(glyph) = activated {
            self.requests.push(json!({"action": "showText", "glyph": glyph}));
        }
        if shown.picked == Some(OK) || shown.accepted.is_some() {
            self.requests.push(json!({"action": "acceptSelected"}));
        } else if shown.picked == Some(REJECT) || shown.closed.is_some() {
            self.requests.push(left(shown.picked));
            return Some(DialogResult::Ok(std::mem::take(&mut self.requests)));
        }
        None
    }
}

impl StackDialog for ExternalDialog {
    /// The actions still to post when the dialog ends.
    type Result = Vec<Value>;

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Vec<Value>>> {
        if self.closing {
            return Some(DialogResult::Ok(Vec::new()));
        }
        let words = Env::of(ui).words::<ExternalChangesWords>();
        if self.state.reviewing {
            // Under an id of its own: with the question's, which has the same title, it would keep that one's small window.
            ui.push_id("review", |ui| self.review(ui, &words)).inner
        } else {
            self.question(ui, &words)
        }
    }
}

/// Opens the dialog while the app's state asks for it, shows each change of that state, and posts what the person
/// did as `dialog.externalChanges` actions.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    let post = |app: &mut GlyphCraftApp, requests: Vec<Value>| {
        for params in requests {
            app.sent.push(Msg::Shell(CommandRef::with_params(COMMAND.id, params)));
        }
    };
    if let Some(answer) = host.take::<ExternalDialog>() {
        match answer {
            DialogResult::Ok(requests) => post(app, requests),
            // Dismissed by the window: the documents stay as they are.
            _ if app.view.extensions.external.open => post(app, vec![json!({"action": "close"})]),
            _ => {}
        }
        return;
    }
    let state = &app.view.extensions.external;
    match host.get_mut::<ExternalDialog>() {
        Some(dialog) => {
            let requests = std::mem::take(&mut dialog.requests);
            if !state.open {
                dialog.closing = true;
            } else if dialog.state.revision != state.revision {
                dialog.take(state);
            }
            post(app, requests);
        }
        None if state.open && !super::queued(app, COMMAND.id) => {
            host.open(ExternalDialog::new(state));
        }
        None => {}
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
#[path = "external_changes_tests.rs"]
mod tests;
