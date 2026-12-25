//! Glyph Info: the glyph data as a table, searched and sorted by `glyphData.search`, with Add to Font
//! (`glyphInfo.addToFont`).
//!
//! | Input | Does |
//! |---|---|
//! | typing in the search field | searches again (`window.glyphInfo {query}`) |
//! | a header press | sorts by the column (`{sortBy}`) |
//! | a click, Shift+click, Cmd+click on rows | selects rows (`{select}`) |
//! | Add to Font | `glyphInfo.addToFont` with the selected names |
//! | Save as File…, Edit File… | the dialogs of custom glyph data files (`dialogs::glyph_data_file`) |
//!
//! The table lays out only the rows in view.

use std::borrow::Cow;

use craft::behavior::{ColumnKey, ColumnWidth, DisplayOrder, ItemSource, Selection};
use craft::i18n::fmt;
use craft::ui::buttons::Button;
use craft::ui::contract::{
    Bind, CollectionEvent, ColumnEvent, ColumnSort, ColumnSpec, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Tracked,
};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::list::ListRow;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::table::Table;
use craft::ui::text::TextField;
use egui::Ui;
use serde_json::{Value, json};

use crate::app::Msg;
use crate::app::models::glyph_info::{GlyphInfoModel, InfoRow};
use crate::app::notices::counted;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::dialogs::glyph_data_file;
use crate::shell::glyph_info::{Column, MAX_QUERY_CHARS, MAX_ROWS};

craft::ui::words! {
    /// The words of the Glyph Info panel.
    pub struct GlyphInfoWords {
        search: "glyphcraftGlyphInfo.search" = "Search name, character or code point";
        table: "glyphcraftGlyphInfo.table" = "Glyph data";
        none: "glyphcraftGlyphInfo.none" = "No matches";
        name: "glyphcraftGlyphInfo.name" = "Name";
        unicode: "glyphcraftGlyphInfo.unicode" = "Unicode";
        category: "glyphcraftGlyphInfo.category" = "Category";
        sub_category: "glyphcraftGlyphInfo.subCategory" = "Subcategory";
        script: "glyphcraftGlyphInfo.script" = "Script";
        description: "glyphcraftGlyphInfo.description" = "Description";
        /// The matches and the selected rows.
        matches: count "glyphcraftGlyphInfo.matches" = "{n} matches, {selected} selected" | "{n} matches, {selected} selected";
        /// The same when the search found more rows than the table lists: `n` is the row limit.
        first: count "glyphcraftGlyphInfo.first" = "The first {n} matches, {selected} selected" | "The first {n} matches, {selected} selected";
        add: "glyphcraftGlyphInfo.add" = "Add to Font";
        add_tip: "glyphcraftGlyphInfo.addTip" = "Add the selected glyphs to the font";
        save: "glyphcraftGlyphInfo.save" = "Save as File…";
        save_tip: "glyphcraftGlyphInfo.saveTip" = "Write the data of the selected glyphs, or all of it, to a glyph data file you can edit";
        edit: "glyphcraftGlyphInfo.edit" = "Edit File…";
        edit_tip: "glyphcraftGlyphInfo.editTip" = "Add, change or remove a glyph in a glyph data file";
        no_font: "glyphcraftGlyphInfo.noFont" = "Open a font first";
    }
}

fn header(words: &GlyphInfoWords, column: Column) -> Label {
    match column {
        Column::Name => words.name.clone(),
        Column::Unicode => words.unicode.clone(),
        Column::Category => words.category.clone(),
        Column::SubCategory => words.sub_category.clone(),
        Column::Script => words.script.clone(),
        Column::Description => words.description.clone(),
    }
}

fn key(column: Column) -> ColumnKey {
    ColumnKey::new(column.id())
}

pub struct Props<'a> {
    pub model: &'a Tracked<GlyphInfoModel>,
    pub sent: &'a mut Vec<Msg>,
}

pub fn show(ui: &mut Ui, mut props: Props<'_>) {
    view(&mut props, ui);
}

fn command(params: Value) -> Msg {
    Msg::Shell(CommandRef::with_params("window.glyphInfo", params))
}

fn open_dialog(params: Value) -> Msg {
    Msg::Shell(CommandRef::with_params("dialog.open", params))
}

/// The rows as the table's item source: the row number is the key.
struct Rows<'a>(&'a [InfoRow]);

impl DisplayOrder<usize> for Rows<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> usize {
        at
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.get(at).map(|r| Cow::Borrowed(r.name.as_str()))
    }
}

impl ItemSource<usize> for Rows<'_> {}

fn view(props: &mut Props<'_>, ui: &mut Ui) {
    let words = Env::of(ui).words::<GlyphInfoWords>();
    let model: &GlyphInfoModel = props.model;
    let sent = &mut *props.sent;
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    let mut middle = Vec::new();
    let _ = Stack::new()
        .fill()
        .header(|ui, _| search(ui, &words, model, &mut top))
        .footer(|ui, _| footer(ui, &words, model, &mut bottom))
        .show(ui, |ui, _| table(ui, &words, model, &mut middle));
    sent.extend(top.into_iter().chain(middle).chain(bottom));
}

fn search(ui: &mut Ui, words: &GlyphInfoWords, model: &GlyphInfoModel, sent: &mut Vec<Msg>) {
    let mut text = model.query.clone();
    TextField::search(words.search.clone(), Bind::bound(&mut text)).placeholder(words.search.clone()).limit(MAX_QUERY_CHARS).show(ui);
    if text != model.query {
        sent.push(command(json!({ "query": text })));
    }
}

fn table(ui: &mut Ui, words: &GlyphInfoWords, model: &GlyphInfoModel, sent: &mut Vec<Msg>) {
    let specs: Vec<ColumnSpec> = Column::ALL.iter().map(|&c| ColumnSpec::new(key(c), header(words, c), ColumnWidth::Content).sortable()).collect();
    let sort = Some(ColumnSort::new(key(model.sort_by.unwrap_or_default()), false));
    let lead = model.selected.last().copied();
    let mut selection = Selection::new(model.selected.clone(), lead, lead);
    let t = Tongue::of(ui);
    let out = Table::<usize>::new(words.table.clone(), specs)
        .empty(words.none.clone())
        .sort(sort)
        .striped(true)
        .type_ahead(true)
        .selection(Bind::bound(&mut selection))
        .show_items(ui, &Rows(&model.rows), &mut |at, icx| {
            let row = model.rows.get(*at);
            let text = |c: Column| row.map(|r| r.cell(c).to_string()).unwrap_or_default();
            let mut list_row = ListRow::new(text(Column::Name)).cells(icx.cells()).striped(icx.row.striped);
            for &c in Column::ALL.iter().skip(1) {
                let raw = text(c);
                let named = matches!(c, Column::Category | Column::SubCategory | Column::Script);
                list_row = list_row.cell(key(c), if named { t.name(&raw).into_owned() } else { raw });
            }
            list_row
        });
    if selection.items != model.selected {
        let names: Vec<&str> = selection.items.iter().filter_map(|&i| model.rows.get(i)).map(|r| r.name.as_str()).collect();
        sent.push(command(json!({ "select": names })));
    }
    for event in &out.events {
        match event {
            CollectionEvent::Column(ColumnEvent::Sort { key, .. }) => {
                if let Some(column) = key.as_str().and_then(Column::of_id) {
                    sent.push(command(json!({ "sortBy": column.id() })));
                }
            }
            CollectionEvent::Column(ColumnEvent::Unsorted) => sent.push(command(json!({ "sortBy": Column::Name.id() }))),
            _ => {}
        }
    }
}

fn footer(ui: &mut Ui, words: &GlyphInfoWords, model: &GlyphInfoModel, sent: &mut Vec<Msg>) {
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        let t = Tongue::of(ui);
        let selected = t.count(model.selected.len());
        match &model.error {
            Some(error) => Text::new(plain_text::refusal(&t, error, None)).show(ui),
            None if model.rows.len() >= MAX_ROWS => {
                Text::new(fmt(&counted(&t, &words.first, MAX_ROWS), &[("selected", &selected)])).shade(Shade::Muted).show(ui)
            }
            None => Text::new(fmt(&counted(&t, &words.matches, model.rows.len()), &[("selected", &selected)])).shade(Shade::Muted).show(ui),
        };
        let enabled = model.has_font && !model.selected.is_empty();
        let tip = if model.has_font { words.add_tip.clone() } else { words.no_font.clone() };
        if Button::new(words.add.clone()).tooltip(tip).enabled(enabled).show(ui).clicked() && enabled {
            let names: Vec<&str> = model.selected.iter().filter_map(|&i| model.rows.get(i)).map(|r| r.name.as_str()).collect();
            sent.push(Msg::run("glyphInfo.addToFont", json!({ "names": names })));
        }
        let tip = |label: &Label| if model.has_font { label.clone() } else { words.no_font.clone() };
        if Button::new(words.save.clone()).tooltip(tip(&words.save_tip)).enabled(model.has_font).show(ui).clicked() && model.has_font {
            let names: Vec<&str> = model.selected.iter().filter_map(|&i| model.rows.get(i)).map(|r| r.name.as_str()).collect();
            sent.push(open_dialog(json!({ "dialog": glyph_data_file::SAVE, "params": { "names": names } })));
        }
        if Button::new(words.edit.clone()).tooltip(tip(&words.edit_tip)).enabled(model.has_font).show(ui).clicked() && model.has_font {
            sent.push(open_dialog(json!({ "dialog": glyph_data_file::EDIT })));
        }
    });
}

#[cfg(test)]
mod tests;
