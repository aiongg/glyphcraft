//! The panel Tables (card B5): the tables of a font file and the fields of the one that is chosen, with its bytes, its text
//! and what differs from a second file. What is read, and the commands, are the Table Viewer's (`shell::table_viewer`).

use std::borrow::Cow;
use std::path::Path;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, FontFamily, FontId, Layout, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use serde_json::{Value, json};

use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::app::models::table_viewer::{TableItem, TableViewerModel, TextPane, TreeRow};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::panels::table_viewer::{TableViewerWords, status_text};
use crate::places::kit::panel::{HeadIcon, MenuRow, Row, RowTurn, Section, banner, body_and_foot, empty, foot, one, over_list};
use crate::places::kit::{self, Icon, Way, bare_scroll, lay, lay_line};
use crate::places::tokens::{Look, font, part, size};
use crate::places::{PlaceCx, inset};
use crate::shell::dock::PanelId;
use crate::shell::table_viewer::{MAX_HELD_NODES, shown};

pub const DEF: PanelDef =
    PanelDef::new("edit.tables", |w| &w.edit_tables, |w| &w.edit_tables_for, "view-table", Stands::Window(Some("tableViewer.show")), Body::Own(show))
        .reads(&[PanelId::TableViewer])
        .menu(rows, picked);

craft::ui::words! {
    /// The words of the panel Tables, beside those of the Table Viewer.
    pub struct TableWords {
        find: "glyphcraftTables.find" = "Find field";
        open: "glyphcraftTables.open" = "Open Font File…";
        none: "glyphcraftTables.none" = "No font file";
        bytes: count "glyphcraftTables.bytes" = "{n} byte" | "{n} bytes";
        /// Where a field stands in its table: its first byte and the one after its last.
        range: template "glyphcraftTables.range" = "Bytes {start} to {end}";
        compared: template "glyphcraftTables.compared" = "Compared with {file}";
        same: template "glyphcraftTables.same" = "Same as {file}";
        /// Under the last of the fields that show.
        left_out: template "glyphcraftTables.leftOut" = "Only the first {n} records";
    }
}

/// The rows of the panel's menu, and the icon of the bottom row.
const FIELDS: &str = "fields";
const TTX: &str = "ttx";
const DIFFERENCES: &str = "differences";
const COMPARE: &str = "tables.compare";
const STOP: &str = "tables.stop";
const RELOAD: &str = "tables.reload";
const OPEN: &str = "tables.open";

/// How wide the list of the tables is.
const TAGS: f32 = 70.0;
/// The height of a line of text, and how many lines of bytes show at once.
const LINE: f32 = 18.0;
const BYTES: usize = 6;

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {
    /// What the menu says, which is asked for without the file at hand.
    view: String,
    font: bool,
    table: bool,
    comparing: bool,
    /// The field that is selected; another one, which a command chose, is brought into view.
    selected: Option<u32>,
}

fn rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let state = &edit.panels.tables;
    let words = Env::of(ui).words::<TableViewerWords>();
    let view = |id: &'static str, name: &str| MenuRow::new(id, name).on(state.view == id).off(!state.table);
    vec![
        view(FIELDS, words.fields.as_str()),
        view(TTX, words.ttx.as_str()),
        view(DIFFERENCES, words.differences.as_str()).off(!state.table || !state.comparing),
        MenuRow::Line,
        MenuRow::new(COMPARE, words.compare_pick.as_str()).off(!state.font),
        MenuRow::new(STOP, words.stop.as_str()).off(!state.comparing),
        MenuRow::Line,
        MenuRow::new(RELOAD, words.reload.as_str()).off(!state.font),
    ]
}

fn picked(_: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    match id {
        COMPARE => cx.edit(CommandRef::new("tableViewer.compareWithFile")),
        OPEN => cx.edit(CommandRef::new("tableViewer.openFont")),
        STOP => cx.edit(to(json!({ "compareWith": null }))),
        RELOAD => cx.edit(to(json!({ "reload": true }))),
        view => cx.edit(to(json!({ "view": view }))),
    }
}

/// The command that shows something else in the panel.
fn to(params: Value) -> CommandRef {
    CommandRef::with_params("tableViewer.show", params)
}

/// The name of the file at `path`.
fn file(path: &str) -> Cow<'_, str> {
    Path::new(path).file_name().map_or(Cow::Borrowed(path), |name| name.to_string_lossy())
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<TableWords>();
    let viewer = Env::of(ui).words::<TableViewerWords>();
    let find = cx.slot.with("tables find");
    let all = ui.available_rect_before_wrap();
    let floor = all.bottom() - part::foot();
    let model: &TableViewerModel = &cx.old_window().models.table_viewer;
    let state = &mut edit.panels.tables;
    let selected = state.selected;
    *state = State {
        view: model.view.clone(),
        font: !model.font.is_empty(),
        table: !model.table.is_empty(),
        comparing: !model.compare_with.is_empty(),
        selected: model.selected,
    };
    let mut asked: Option<Value> = None;
    let body = |ui: &mut Ui| {
        let stop = if state.comparing {
            let name = file(&model.compare_with);
            let says = if model.identical == Some(true) { &words.same } else { &words.compared };
            let says = says.fill(&[("file", name.as_ref())]);
            banner(ui, Icon::Compare, &says, vec![HeadIcon::new(STOP, Icon::Close, viewer.stop.as_str())])
        } else {
            None
        };
        if model.tables.is_empty() {
            inset(ui, part::SIDE, |ui| empty(ui, words.none.as_str()));
            return stop;
        }
        ui.add_space(part::M);
        Section::bare(ui, "tables.find", |ui| {
            let rect = one(ui);
            let mut text = model.search.clone();
            if let Some(text) = kit::find(ui, rect, find, words.find.as_str(), &mut text, false).entered {
                asked = Some(json!({ "search": text }));
            }
        });
        let top = ui.cursor().top();
        let room = Rect::from_min_max(pos2(all.left(), top), pos2(all.right(), floor.max(top)));
        let look = Look::of(ui);
        ui.painter().hline(room.x_range(), room.top() + 0.5, look.rule());
        let split = (room.left() + TAGS).min(room.right());
        let way = Way::of(room);
        ui.painter().vline(way.x(split + 0.5), room.y_range(), look.rule());
        let left = Rect::from_min_max(pos2(room.left(), room.top() + 1.0), pos2(split, room.bottom()));
        let right = Rect::from_min_max(pos2(split + 1.0, room.top() + 1.0), room.max);
        let layout = Layout::top_down(Align::Min);
        if left.height() > part::row() && right.is_positive() {
            let table = kit::part(ui, way.rect(left), "tables.tags", layout, |ui| tags(ui, &viewer, model));
            let field = kit::part(ui, way.rect(right), "tables.fields", layout, |ui| content(ui, &words, &viewer, model, selected));
            asked = table.or(field).or(asked.take());
        }
        ui.allocate_space(room.size());
        stop
    };
    let below = |ui: &mut Ui| {
        let line = ui.available_rect_before_wrap();
        let pressed = foot(ui, vec![HeadIcon::new(OPEN, Icon::Folder, words.open.as_str())], Vec::new());
        if !model.font.is_empty() {
            let left = line.left() + 2.0 * part::S + part::slot();
            let rect = Rect::from_min_max(pos2(left, line.top()), pos2((line.right() - part::SIDE).max(left), line.bottom()));
            let rect = Way::of(line).rect(rect);
            lay_line(ui, rect.left_center(), &file(&model.font), font(part::TEXT), Look::of(ui).quiet, rect.width());
            kit::tip(ui, "tables.file", rect, &model.font);
        }
        pressed
    };
    let (stop, open) = body_and_foot(ui, "edit.tables", body, below);
    // What one selects oneself is in view already.
    if let Some(record) = asked.as_ref().and_then(|asked| asked.get("record")) {
        let pressed = model.rows.iter().find(|row| json!(row.record) == *record);
        state.selected = pressed.map(|row| row.id).or(state.selected);
    }
    if let Some(id) = stop.or(open) {
        picked(edit, id, cx);
    }
    if let Some(params) = asked {
        cx.edit(to(params));
    }
}

/// The tables of the file by their names, and those only the second file has.
fn tags(ui: &mut Ui, words: &TableViewerWords, model: &TableViewerModel) -> Option<Value> {
    let (look, t) = (Look::of(ui), Tongue::of(ui));
    let mut pressed = None;
    let mut tables: Vec<&TableItem> = model.tables.iter().collect();
    tables.sort_by_cached_key(|table| table.tag.to_lowercase());
    bare_scroll(ui);
    ScrollArea::vertical().id_salt("tables.tags").auto_shrink([false, false]).show_rows(ui, part::row(), tables.len(), |ui, seen| {
        inset(ui, part::SIDE, |ui| {
            for table in tables.iter().skip(seen.start).take(seen.len()) {
                let error = table.error.as_deref().map(|error| plain_text::refusal(&t, error, None));
                let status = if error.is_some() { status_text(words, &TableItem { error, ..(*table).clone() }) } else { status_text(words, table) };
                let mut row = Row::new(table.tag.as_str(), table.tag.trim_end()).on(table.tag == model.table);
                match (&table.error, table.status.as_deref()) {
                    (Some(_), _) => row = row.sign(Icon::Fault, look.bad, &status),
                    (None, Some("different" | "onlyA" | "onlyB")) => row = row.sign(Icon::Changed, look.warn, &status),
                    _ => {}
                }
                if row.show(ui).1.is_some() && table.tag != model.table {
                    pressed = Some(json!({ "table": table.tag }));
                }
            }
        });
    });
    pressed
}

/// What the panel shows of the table: its fields with the bytes of the selected one, or a text.
fn content(ui: &mut Ui, words: &TableWords, viewer: &TableViewerWords, model: &TableViewerModel, before: Option<u32>) -> Option<Value> {
    let Some(table) = model.tables.iter().find(|table| table.tag == model.table) else {
        inset(ui, part::SIDE, |ui| empty(ui, viewer.select_table.as_str()));
        return None;
    };
    head(ui, words, table);
    if model.view == TTX || model.view == DIFFERENCES {
        text(ui, viewer, &model.text, None);
        return None;
    }
    if let Some(note) = &model.tree_note {
        inset(ui, part::SIDE, |ui| empty(ui, &plain_text::refusal(&Tongue::of(ui), note, None)));
        return None;
    }
    let all = ui.available_rect_before_wrap();
    let layout = Layout::top_down(Align::Min);
    let shows = model.bytes.filter(|_| model.hex.text.is_some());
    let high = if shows.is_some() { part::over_list() + size::line(LINE) * BYTES as f32 + part::S } else { 0.0 };
    // The fields keep at least half of the room.
    let line = (all.bottom() - high).max(all.center().y);
    let line = if shows.is_some() { line } else { all.bottom() };
    let above = Rect::from_min_max(all.min, pos2(all.right(), line));
    let asked = kit::part(ui, above, "tables.records", layout, |ui| records(ui, viewer, model, before));
    if let Some((start, end)) = shows {
        let under = Rect::from_min_max(pos2(all.left(), line), all.max);
        ui.painter().hline(under.x_range(), under.top() + 0.5, Look::of(ui).rule());
        kit::part(ui, under, "tables.bytes", layout, |ui| {
            let kind = model.rows.iter().find(|row| Some(row.id) == model.selected).map_or("", |row| row.kind.as_str());
            let range = words.range.fill(&[("start", start.to_string().as_str()), ("end", end.to_string().as_str())]);
            inset(ui, part::SIDE, |ui| over_list(ui, kind, &range));
            text(ui, viewer, &model.hex, model.marked);
        });
    }
    ui.allocate_space(all.size());
    asked
}

/// How large the table is, and its checksum.
fn head(ui: &mut Ui, words: &TableWords, table: &TableItem) {
    if table.in_font {
        let bytes = words.bytes.text(table.length, &table.length.to_string());
        inset(ui, part::SIDE, |ui| over_list(ui, &bytes, &table.checksum));
    }
}

/// The fields of the table, those of a group under it. A press on a group opens it, and shuts it.
fn records(ui: &mut Ui, words: &TableViewerWords, model: &TableViewerModel, before: Option<u32>) -> Option<Value> {
    if model.rows.is_empty() {
        let says = if model.search.is_empty() { &words.no_records } else { &words.no_match };
        inset(ui, part::SIDE, |ui| empty(ui, says.as_str()));
        return None;
    }
    bare_scroll(ui);
    let tall = part::row();
    let mut scroll = ScrollArea::vertical().id_salt(("tables.records", model.table.as_str())).auto_shrink([false, false]);
    if model.selected != before
        && let Some(at) = model.rows.iter().position(|row| Some(row.id) == model.selected)
    {
        scroll = scroll.vertical_scroll_offset((at as f32 * tall - ui.available_height() / 2.0).max(0.0));
    }
    let digit = ui.ctx().fonts_mut(|fonts| fonts.glyph_width(&font(part::TEXT), '0')).max(1.0);
    let mut asked = None;
    let own = Env::of(ui).words::<TableWords>();
    scroll.show_rows(ui, tall, model.rows.len() + usize::from(model.rows_cut), |ui, seen| {
        for nth in seen {
            let Some(row) = model.rows.get(nth) else {
                let says = own.left_out.fill(&[("n", MAX_HELD_NODES.to_string().as_str())]);
                let rect = ui.allocate_space(vec2(ui.available_width(), tall)).1.shrink2(vec2(part::SIDE, 0.0));
                lay_line(ui, rect.left_center(), &says, font(part::TEXT), Look::of(ui).quiet, rect.width());
                continue;
            };
            asked = record(ui, row, model.selected == Some(row.id), digit).or(asked.take());
        }
    });
    asked
}

/// A field with its value, as deep as it stands in its table; `digit` is how wide a digit is.
fn record(ui: &mut Ui, row: &TreeRow, on: bool, digit: f32) -> Option<Value> {
    /// The deepest step inwards that is drawn, so that there is room for the name.
    const DEEPEST: usize = 5;
    let rect = ui.allocate_space(vec2(ui.available_width(), part::row())).1;
    let inside = Rect::from_min_max(
        pos2(rect.left() + part::SIDE + row.depth.min(DEEPEST) as f32 * part::L, rect.top()),
        pos2(rect.right() - part::SIDE, rect.bottom()),
    );
    // The value takes at most half of the row.
    let most = (inside.width() / 2.0 / digit).max(1.0) as usize;
    let more = if row.more > 0 { row.more.to_string() } else { String::new() };
    let value = row.value.as_deref().unwrap_or(&more);
    let cut = match value.char_indices().nth(most) {
        Some((at, _)) => Cow::Owned(format!("{}…", value.get(..at).unwrap_or_default())),
        None => Cow::Borrowed(value),
    };
    let mut shows = Row::new(row.id, &row.name).quiet(&cut).on(on);
    if row.has_children {
        shows = shows.icon(if row.open { Icon::Down } else { Icon::Fold });
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Way::of(rect).rect(inside)).id_salt(("tables.record", row.id)));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    let (response, turn) = shows.show(&mut child);
    if cut.len() != value.len() {
        let _ = response.on_hover_text(value);
    }
    match turn {
        Some(RowTurn::Press(_)) if row.has_children => Some(json!({ "record": row.record, "expand": !row.open })),
        Some(RowTurn::Press(_)) => Some(json!({ "record": row.record })),
        _ => None,
    }
}

/// A text with the numbers of its lines, while one searches only those that match; the lines `marked` stand out.
fn text(ui: &mut Ui, words: &TableViewerWords, pane: &TextPane, marked: Option<(usize, usize)>) {
    let look = Look::of(ui);
    let Some(text) = &pane.text else {
        let note = pane.note.as_deref().map_or_else(|| words.reading.as_str().to_string(), |note| plain_text::refusal(&Tongue::of(ui), note, None));
        inset(ui, part::SIDE, |ui| empty(ui, &note));
        return;
    };
    let count = pane.hits.as_ref().map_or(text.len(), Vec::len);
    if count == 0 {
        let says = if pane.hits.is_some() { &words.no_line } else { &words.empty_text };
        inset(ui, part::SIDE, |ui| empty(ui, says.as_str()));
        return;
    }
    let face = FontId::new(font(part::TEXT).size, FontFamily::Monospace);
    let tall = size::line(LINE);
    let digits = text.len().max(1).ilog10() as usize + 1;
    bare_scroll(ui);
    // Bytes and the text of a table are code: their lines begin at the left in every language, and so does what one scrolls.
    let mut lines = ui.new_child(egui::UiBuilder::new().layout(Layout::top_down(Align::Min)).id_salt("tables.lines"));
    let ui = &mut lines;
    let mut scroll = ScrollArea::both().id_salt("tables.text").auto_shrink([false, false]);
    let key = ui.scope_id().with("tables.marked");
    if let Some((first, _)) = marked
        && ui.data(|d| d.get_temp::<usize>(key)) != Some(first)
    {
        ui.data_mut(|d| d.insert_temp(key, first));
        scroll = scroll.vertical_scroll_offset((first as f32 - 1.0).max(0.0) * tall);
    }
    scroll.show_rows(ui, tall, count + usize::from(text.cut), |ui, seen| {
        for nth in seen {
            let line = match &pane.hits {
                Some(hits) => hits.get(nth).map(|at| *at as usize),
                None => (nth < text.len()).then_some(nth),
            };
            let says = line.map_or(Cow::Borrowed(words.text_cut.as_str()), |line| shown(text.line(line)));
            let number = line.map_or(String::new(), |line| format!("{:>digits$}", line.saturating_add(1)));
            let number = lay(ui.painter(), &number, face.clone(), look.quiet);
            let laid = lay(ui.painter(), &says, face.clone(), look.text);
            let (gap, wide) = (number.size().x + part::M, laid.size().x);
            let rect = ui.allocate_space(vec2((2.0 * part::SIDE + gap + wide).max(ui.available_width()), tall)).1;
            if line.zip(marked).is_some_and(|(line, (first, last))| (first..=last).contains(&line)) {
                ui.painter().rect_filled(rect, 0.0, look.soft);
            }
            let response = ui.interact(rect, ui.scope_id().with(("line", nth)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, says.as_ref()));
            let y = rect.center().y;
            ui.painter().galley(pos2(rect.left() + part::SIDE, y - number.size().y / 2.0), number, look.quiet);
            ui.painter().galley(pos2(rect.left() + part::SIDE + gap, y - laid.size().y / 2.0), laid, look.text);
        }
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use serde_json::json;

    use crate::places::testing::{enter, go, press, started};

    /// The tables of a file: one is chosen, a field is found and selected, and its bytes show.
    #[test]
    fn a_field_is_found_in_a_table_and_shows_its_bytes() {
        let file = std::env::temp_dir().join(format!("glyphcraft-ui-tables-{}.ttf", std::process::id()));
        let mut t = started();
        t.ok("engine.execute", json!({"command": "file.exportStatic", "params": {"destination": file, "timestamp": 0}}));
        go(&mut t, json!({"place": "edit", "glyph": "n"}));
        t.ok("engine.execute", json!({"command": "tableViewer.show", "params": {"font": file}}));
        t.frames(6);
        press(&mut t, "OS/2");
        assert_eq!(t.app.view.table_viewer.table, "OS/2");
        enter(&mut t, "Find field", "usWeight");
        assert_eq!(t.app.view.table_viewer.search, "usWeight");
        press(&mut t, "usWeightClass");
        assert!(t.frames.texts().iter().any(|run| run.text == "Bytes 4 to 6"), "the third field of two bytes");
        let _ = std::fs::remove_file(file);
    }
}
