//! Font View's List View as data (H11.fv.1, `docs/spec/05-font-view.md` § 4): the text of every column of a glyph's
//! row, the status chip, and the order the rows show in when the list is sorted by a column (`fontView.listRows`),
//! and the names Font View shows in that order (`fontView.visibleGlyphs`, which Select All and Invert Selection act
//! on).
//!
//! The default columns are the ones `fontView.setColumns` and `fontView.sortByColumn` name; six more, for vertical
//! text, show only when asked for. Sorting compares numbers as
//! numbers and text lowercased; a glyph without a value goes last in either direction, and ties keep glyph order.
//!
//! Rows: `fontView.listRows`, `fontView.visibleGlyphs`, `fontView.sortByColumn`, `fontView.column.*`.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_fontinfo::target;
use glyphcraft_geom::Shape as _;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{
    ColorLabel, Font, Glyph, GlyphProps, MAX_GLYPHS, Prop, PropSource, PropsCache, Shape, glyph_order, glyph_order_sections, glyph_props,
    keeps_alternates,
};
use glyphcraft_spacing::Field;
use serde_json::{Map, Value, json};

use super::status::{self, StatusDef};
use super::*;
use crate::params::Params;

/// Most rows one `fontView.listRows` answer holds.
pub const MAX_ROWS: usize = 5_000;

/// The twelve colour label names, in index order (`glyph.colorLabelIndices`).
pub const COLOR_LABEL_NAMES: [&str; 12] =
    ["Red", "Orange", "Brown", "Yellow", "Light Green", "Dark Green", "Cyan", "Blue", "Purple", "Pink", "Light Gray", "Dark Gray"];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "fontView.listRows",
            "List Font View Rows",
            [],
            None,
            "{glyphs?: [names] | query?: {entries?, rules?, search?} (as fontView.queryGlyphs), columns?: [column], sort?: {column, ascending?: bool (default true)}, master?: id|name|index, from?: n, count?: n} the List View rows of the glyphs named (in that order), or of those the query shows, or of every glyph in glyph order; sorted by `sort` when given: numbers as numbers, text lowercased, glyphs without a value last in either direction, ties in glyph order. `columns` default to every column in the default order: id, char, name, unicode, productionName, script, category, subCategory, case, direction, export, color, tags, sortName, note, components, lastChanged, lsb, rsb, width, leftGroup, rightGroup, status. Also, only when asked for: topGroup, bottomGroup, tsb, bsb, vertWidth, vertOrigin. Metrics and Components read `master` (default: the first master). Rows `from` (default 0) to `from + count` (count 1 to 5,000, default 5,000) → {columns: [{id, label, numeric}], rows: [{glyph, cells: [text, one per column], derived: [column ids whose value comes from the glyph data], status: {code, name, color: [r, g, b, a] bytes}|null}], total: rows in the whole list, next: the `from` of the next page|null}",
            has_doc,
            list_rows
        ),
        cmd!(
            query "fontView.visibleGlyphs",
            "List Visible Glyphs",
            [],
            None,
            "{query?: {entries?, rules?, search?} (as fontView.queryGlyphs), sort?: {column, ascending?: bool}, master?: id|name|index} the glyphs Font View shows for the query (every glyph without one), in the order it shows them: glyph order (a list filter's order while one is selected), or the List View sort. Select All and Invert Selection act on these. In glyph order, `sections` are the `**Title**` lines of the `glyphOrder` parameter, each with the position among these glyphs where its section starts (empty sections left out); no `sections` with a list filter or a sort → {glyphs: [names], count, sections?: [{title, at}]}",
            has_doc,
            visible_glyphs
        ),
    ]
}

// ── Columns ─────────────────────────────────────────────────────────────────────────────────────

/// A List View column (`fontView.column.*`). The id is the column's name in commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Column {
    Id,
    Char,
    Name,
    Unicode,
    ProductionName,
    Script,
    Category,
    SubCategory,
    Case,
    Direction,
    Export,
    Color,
    Tags,
    SortName,
    Note,
    Components,
    LastChanged,
    Lsb,
    Rsb,
    Width,
    LeftGroup,
    RightGroup,
    Status,
    TopGroup,
    BottomGroup,
    Tsb,
    Bsb,
    VertWidth,
    VertOrigin,
}

impl Column {
    /// The kerning groups and metrics of vertical text: shown only when asked for.
    const VERTICAL: [Column; 6] = [Column::TopGroup, Column::BottomGroup, Column::Tsb, Column::Bsb, Column::VertWidth, Column::VertOrigin];

    /// Every column shown by default, in the default order: the documented columns first, then the properties in the order the
    /// Glyph Properties section lists them, then Status.
    pub(super) const ALL: [Column; 23] = [
        Column::Id,
        Column::Char,
        Column::Name,
        Column::Unicode,
        Column::ProductionName,
        Column::Script,
        Column::Category,
        Column::SubCategory,
        Column::Case,
        Column::Direction,
        Column::Export,
        Column::Color,
        Column::Tags,
        Column::SortName,
        Column::Note,
        Column::Components,
        Column::LastChanged,
        Column::Lsb,
        Column::Rsb,
        Column::Width,
        Column::LeftGroup,
        Column::RightGroup,
        Column::Status,
    ];

    pub(super) fn id(self) -> &'static str {
        match self {
            Column::Id => "id",
            Column::Char => "char",
            Column::Name => "name",
            Column::Unicode => "unicode",
            Column::ProductionName => "productionName",
            Column::Script => "script",
            Column::Category => "category",
            Column::SubCategory => "subCategory",
            Column::Case => "case",
            Column::Direction => "direction",
            Column::Export => "export",
            Column::Color => "color",
            Column::Tags => "tags",
            Column::SortName => "sortName",
            Column::Note => "note",
            Column::Components => "components",
            Column::LastChanged => "lastChanged",
            Column::Lsb => "lsb",
            Column::Rsb => "rsb",
            Column::Width => "width",
            Column::LeftGroup => "leftGroup",
            Column::RightGroup => "rightGroup",
            Column::Status => "status",
            Column::TopGroup => "topGroup",
            Column::BottomGroup => "bottomGroup",
            Column::Tsb => "tsb",
            Column::Bsb => "bsb",
            Column::VertWidth => "vertWidth",
            Column::VertOrigin => "vertOrigin",
        }
    }

    /// The header, in English; a UI translates it by the id.
    pub(super) fn label(self) -> &'static str {
        match self {
            Column::Id => "ID",
            Column::Char => "Char",
            Column::Name => "Name",
            Column::Unicode => "Unicode",
            Column::ProductionName => "Production Name",
            Column::Script => "Script",
            Column::Category => "Category",
            Column::SubCategory => "Subcategory",
            Column::Case => "Case",
            Column::Direction => "Direction",
            Column::Export => "Exports",
            Column::Color => "Color",
            Column::Tags => "Tags",
            Column::SortName => "Sort Name",
            Column::Note => "Note",
            Column::Components => "Components",
            Column::LastChanged => "Last Changed",
            Column::Lsb => "LSB",
            Column::Rsb => "RSB",
            Column::Width => "Width",
            Column::LeftGroup => "Left Group",
            Column::RightGroup => "Right Group",
            Column::Status => "Status",
            Column::TopGroup => "Top Group",
            Column::BottomGroup => "Bottom Group",
            Column::Tsb => "TSB",
            Column::Bsb => "BSB",
            Column::VertWidth => "Vertical Width",
            Column::VertOrigin => "Vertical Origin",
        }
    }

    pub(super) fn parse(id: &str) -> Option<Column> {
        Column::ALL.iter().chain(&Column::VERTICAL).copied().find(|c| c.id() == id)
    }

    /// Every id, for error messages.
    pub(super) fn ids() -> String {
        Column::ALL.iter().chain(&Column::VERTICAL).map(|c| c.id()).collect::<Vec<_>>().join(", ")
    }

    /// The vertical metric a column shows.
    fn vertical_field(self) -> Option<Field> {
        Some(match self {
            Column::Tsb => Field::Top,
            Column::Bsb => Field::Bottom,
            Column::VertWidth => Field::VertWidth,
            Column::VertOrigin => Field::VertOrigin,
            _ => return None,
        })
    }

    /// Numbers are drawn flush to the end.
    pub(super) fn is_numeric(self) -> bool {
        matches!(self, Column::Id | Column::Lsb | Column::Rsb | Column::Width) || self.vertical_field().is_some()
    }
}

/// The column `id` names, or an error that lists the ids.
pub(super) fn column(p: &Params, key: &str, id: &str) -> Result<Column> {
    Column::parse(id).ok_or_else(|| p.bad(format!("`{key}`: no column `{id}`; columns are {}", Column::ids())))
}

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

/// A List View sort.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sort {
    pub column: Column,
    pub ascending: bool,
}

fn opt_sort(p: &Params) -> Result<Option<Sort>> {
    let Some(sort) = p.opt_object("sort")? else { return Ok(None) };
    let Some(id) = sort.get("column").and_then(Value::as_str) else { return Err(p.bad("`sort.column` is required: a column id")) };
    let ascending = match sort.get("ascending") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(p.bad("`sort.ascending` must be true or false")),
    };
    Ok(Some(Sort { column: column(p, "sort.column", id)?, ascending }))
}

/// The master id `master` names; the first master without it.
pub(super) fn master_id(p: &Params, font: &Font) -> Result<String> {
    Ok(match p.get("master") {
        None | Some(Value::Null) => font.masters.first().map(|m| m.id.clone()).unwrap_or_default(),
        Some(raw) => {
            let r = target::parse(raw).map_err(|e| p.bad(e.to_string()))?;
            let i = target::master(font, &r).map_err(|e| p.bad(e.to_string()))?;
            font.masters.get(i).map(|m| m.id.clone()).unwrap_or_default()
        }
    })
}

/// The names `query` shows (`fontView.queryGlyphs`, reading layer rules in `master`); every glyph in glyph order
/// without a query. With them their sections, unless a list filter decides the order.
fn shown(s: &mut Session, p: &Params, master: &str) -> Result<(Vec<String>, Option<Value>)> {
    let Some(query) = p.opt_object("query")? else {
        let font = s.font()?;
        let names: Vec<String> = display_order(font).into_iter().map(str::to_string).collect();
        let sections = sections(font, &names);
        return Ok((names, Some(sections)));
    };
    let mut params: Map<String, Value> = query.clone();
    if !master.is_empty() {
        params.entry("master").or_insert_with(|| Value::String(master.to_string()));
    }
    let result = s.query("fontView.queryGlyphs", &Value::Object(params))?;
    let names = result.get("glyphs").and_then(Value::as_array).ok_or_else(|| p.bad("the query gave no glyph list"))?;
    let names = names.iter().filter_map(Value::as_str).take(MAX_GLYPHS).map(str::to_string).collect();
    Ok((names, result.get("sections").cloned()))
}

// ── Order and sections ──────────────────────────────────────────────────────────────────────────

/// Every glyph's name in the order Font View shows them.
pub(super) fn display_order(font: &Font) -> Vec<&str> {
    glyph_order(font).into_iter().filter_map(|i| font.glyphs.as_arcs().get(i)).map(|g| g.name.as_str()).collect()
}

/// The `glyphOrder` section headers over `shown` (names in glyph order): each title with the position among them
/// where its section starts. A section that shows no glyph is left out.
pub(super) fn sections(font: &Font, shown: &[String]) -> Value {
    let headers = glyph_order_sections(font);
    if headers.is_empty() {
        return json!([]);
    }
    let position: HashMap<&str, usize> = display_order(font).into_iter().enumerate().map(|(i, n)| (n, i)).collect();
    let at: Vec<usize> = shown.iter().filter_map(|n| position.get(n.as_str()).copied()).collect();
    let out: Vec<Value> = headers
        .iter()
        .enumerate()
        .filter_map(|(i, (start, title))| {
            let end = headers.get(i.saturating_add(1)).map_or(usize::MAX, |(next, _)| *next);
            let from = at.partition_point(|p| p < start);
            let to = at.partition_point(|p| *p < end);
            (from < to).then(|| json!({"title": title, "at": from}))
        })
        .collect();
    Value::Array(out)
}

// ── Queries ─────────────────────────────────────────────────────────────────────────────────────

fn list_rows(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.listRows", v)?;
    let font = s.font()?.clone();
    let master = master_id(&p, &font)?;
    let columns: Vec<Column> = match p.opt_strings("columns")? {
        None => Column::ALL.to_vec(),
        Some(ids) => {
            let mut out: Vec<Column> = Vec::new();
            for id in ids {
                let c = column(&p, "columns", id)?;
                if !out.contains(&c) {
                    out.push(c);
                }
            }
            out
        }
    };
    let sort = opt_sort(&p)?;
    let from = p.opt_int("from", 0, MAX_GLYPHS as i64)?.map_or(0, |n| usize::try_from(n).unwrap_or(0));
    let count = p.opt_int("count", 1, MAX_ROWS as i64)?.map_or(MAX_ROWS, |n| usize::try_from(n).unwrap_or(MAX_ROWS));
    let names = match p.opt_glyphs("glyphs", &font)? {
        Some(names) => {
            if p.get("query").is_some() {
                return Err(p.bad("give `glyphs` or `query`, not both"));
            }
            names
        }
        None => shown(s, &p, &master)?.0,
    };
    let props = Props::of(s, &font)?;
    let lister = Lister::new(&font, &master, &props);
    let names = lister.ordered(names, sort);
    let total = names.len();
    let rows: Vec<Value> = names.iter().skip(from).take(count).filter_map(|n| lister.row(n, &columns)).collect();
    let end = from.saturating_add(count);
    let next = if end < total { json!(end) } else { Value::Null };
    let columns: Vec<Value> = columns.iter().map(|c| json!({"id": c.id(), "label": c.label(), "numeric": c.is_numeric()})).collect();
    Ok(json!({ "columns": columns, "rows": rows, "total": total, "next": next }))
}

fn visible_glyphs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.visibleGlyphs", v)?;
    let font = s.font()?.clone();
    let master = master_id(&p, &font)?;
    let sort = opt_sort(&p)?;
    let (names, sections) = shown(s, &p, &master)?;
    if sort.is_some() {
        let props = Props::of(s, &font)?;
        let names = Lister::new(&font, &master, &props).ordered(names, sort);
        return Ok(json!({ "count": names.len(), "glyphs": names }));
    }
    let mut out = json!({ "count": names.len(), "glyphs": names });
    if let (Some(sections), Some(out)) = (sections, out.as_object_mut()) {
        out.insert("sections".into(), sections);
    }
    Ok(out)
}

// ── Rows ────────────────────────────────────────────────────────────────────────────────────────

/// The glyph properties the columns read: the session's cache, else computed from the glyph data.
pub(super) struct Props {
    cache: Arc<PropsCache>,
    data: Arc<GlyphData>,
    keep_alternates: bool,
}

impl Props {
    pub(super) fn of(s: &mut Session, font: &Font) -> Result<Props> {
        Ok(Props { cache: s.effective_props()?, data: s.glyph_data()?, keep_alternates: keeps_alternates(font) })
    }

    pub(super) fn get(&self, glyph: &Glyph) -> Arc<GlyphProps> {
        match self.cache.get(glyph) {
            Some(p) => Arc::clone(p),
            None => Arc::new(glyph_props(glyph, &self.data, self.keep_alternates)),
        }
    }
}

/// What the rows of one font and master are made from.
pub(super) struct Lister<'a> {
    font: &'a Font,
    master: &'a str,
    props: &'a Props,
    /// Position in glyph order, by name.
    position: HashMap<&'a str, usize>,
    statuses: Vec<StatusDef>,
}

impl<'a> Lister<'a> {
    pub(super) fn new(font: &'a Font, master: &'a str, props: &'a Props) -> Lister<'a> {
        let position = display_order(font).into_iter().enumerate().map(|(i, n)| (n, i)).collect();
        Lister { font, master, props, position, statuses: status::definitions(font) }
    }

    /// The cells of glyph `name`.
    pub(super) fn cell(&self, name: &str) -> Option<Cell<'_>> {
        let glyph = self.font.glyph(name)?;
        let id = self.position.get(name).copied().unwrap_or(usize::MAX);
        Some(Cell { font: self.font, glyph, id, master: self.master, props: self.props.get(glyph), status: self.status_of(name) })
    }

    /// The status `name` is in: its stored code's definition, else the default one. A stored code the font does not
    /// define is in none.
    fn status_of(&self, name: &str) -> Option<&StatusDef> {
        let code = match status::stored_status(self.font, name) {
            Some(code) => code,
            None => self.statuses.iter().find(|d| d.is_default)?.code,
        };
        self.statuses.iter().find(|d| d.code == code)
    }

    /// `names` in the order the list shows them: as given without a sort.
    pub(super) fn ordered(&self, names: Vec<String>, sort: Option<Sort>) -> Vec<String> {
        let Some(sort) = sort else { return names };
        let mut keyed: Vec<(SortValue, usize, String)> = names
            .into_iter()
            .map(|n| {
                let cell = self.cell(&n);
                let key = cell.as_ref().map_or(SortValue::None, |c| c.sort_value(sort.column));
                let id = cell.map_or(usize::MAX, |c| c.id);
                (key, id, n)
            })
            .collect();
        keyed.sort_by(|(a, ai, _), (b, bi, _)| {
            let order = match (a, b) {
                (SortValue::None, SortValue::None) => std::cmp::Ordering::Equal,
                (SortValue::None, _) => return std::cmp::Ordering::Greater,
                (_, SortValue::None) => return std::cmp::Ordering::Less,
                _ => a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal),
            };
            let order = if sort.ascending { order } else { order.reverse() };
            order.then(ai.cmp(bi))
        });
        keyed.into_iter().map(|(_, _, n)| n).collect()
    }

    /// The row of glyph `name` for `columns`.
    fn row(&self, name: &str, columns: &[Column]) -> Option<Value> {
        let cell = self.cell(name)?;
        let cells: Vec<String> = columns.iter().map(|c| cell.text(*c)).collect();
        let derived: Vec<&str> = columns.iter().filter(|c| cell.is_derived(**c)).map(|c| c.id()).collect();
        let status = cell.status.map_or(Value::Null, |d| json!({"code": d.code, "name": d.name, "color": rgba(d.color)}));
        Some(json!({ "glyph": name, "cells": cells, "derived": derived, "status": status }))
    }
}

/// A colour with components from 0 to 1 as bytes.
fn rgba(c: [f64; 4]) -> [u8; 4] {
    c.map(|v| if v.is_finite() { (v.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 })
}

/// What a column sorts by.
#[derive(Clone, Debug, PartialEq, PartialOrd)]
enum SortValue {
    Number(f64),
    Text(String),
    /// No value: sorts after every value in either order.
    None,
}

/// One glyph's cells.
pub(super) struct Cell<'a> {
    font: &'a Font,
    pub glyph: &'a Glyph,
    /// The position in glyph order.
    pub id: usize,
    master: &'a str,
    props: Arc<GlyphProps>,
    /// The status the glyph is in.
    status: Option<&'a StatusDef>,
}

impl Cell<'_> {
    fn prop(&self, column: Column) -> Option<&Prop> {
        let p = &*self.props;
        Some(match column {
            Column::ProductionName => &p.production_name,
            Column::Script => &p.script,
            Column::Category => &p.category,
            Column::SubCategory => &p.sub_category,
            Column::Case => &p.case,
            Column::Direction => &p.direction,
            Column::SortName => &p.sort_name,
            _ => return None,
        })
    }

    /// Whether the column's value comes from the glyph data rather than from the glyph.
    pub(super) fn is_derived(&self, column: Column) -> bool {
        self.prop(column).is_some_and(|p| !matches!(p.source, PropSource::Stored))
    }

    /// The text the cell of `column` shows.
    pub(super) fn text(&self, column: Column) -> String {
        let glyph = self.glyph;
        if let Some(prop) = self.prop(column) {
            return prop.value.clone().unwrap_or_default();
        }
        match column {
            Column::Id => self.id.to_string(),
            Column::Char => first_char(glyph).map(String::from).unwrap_or_default(),
            Column::Name => glyph.name.clone(),
            Column::Unicode => glyph.unicodes.iter().map(|u| format!("{u:04X}")).collect::<Vec<_>>().join(" "),
            Column::Export => if glyph.export { "Yes" } else { "No" }.into(),
            Column::Color => glyph.info.color.map(color_name).unwrap_or_default(),
            Column::Tags => glyph.info.tags.join(", "),
            Column::Note => glyph.info.note.lines().next().unwrap_or_default().to_string(),
            Column::Components => components(glyph, self.master).join(", "),
            Column::LastChanged => glyph.info.last_change.clone().unwrap_or_default(),
            // Adding 0.0 turns the -0 that -0.4 rounds to into 0.
            Column::Lsb | Column::Rsb | Column::Width => self.number(column).map(|n| format!("{}", n.round() + 0.0)).unwrap_or_default(),
            Column::LeftGroup => glyph.kern_groups.left.clone().unwrap_or_default(),
            Column::RightGroup => glyph.kern_groups.right.clone().unwrap_or_default(),
            Column::Status => self.status.map(|d| d.name.clone()).unwrap_or_default(),
            Column::TopGroup => glyph.kern_groups.top.clone().unwrap_or_default(),
            Column::BottomGroup => glyph.kern_groups.bottom.clone().unwrap_or_default(),
            Column::Tsb | Column::Bsb | Column::VertWidth | Column::VertOrigin => {
                self.number(column).map(|n| format!("{}", n.round())).unwrap_or_default()
            }
            Column::ProductionName
            | Column::Script
            | Column::Category
            | Column::SubCategory
            | Column::Case
            | Column::Direction
            | Column::SortName => String::new(),
        }
    }

    /// The metric columns' values in the master.
    fn number(&self, column: Column) -> Option<f64> {
        let layer = self.glyph.layer(self.master)?;
        if let Some(field) = column.vertical_field() {
            return glyphcraft_spacing::glyph_metric(self.font, self.glyph, layer, field).ok().flatten().filter(|n| n.is_finite());
        }
        if column == Column::Width {
            return Some(layer.width).filter(|n| n.is_finite());
        }
        let outline = self.font.outline_of(self.glyph, self.master).ok()?;
        if outline.elements().is_empty() {
            return None;
        }
        let bounds = outline.bounding_box();
        match column {
            Column::Lsb => Some(bounds.x0),
            Column::Rsb => Some(layer.width - bounds.x1),
            _ => None,
        }
        .filter(|n| n.is_finite())
    }

    fn sort_value(&self, column: Column) -> SortValue {
        let glyph = self.glyph;
        match column {
            Column::Id => SortValue::Number(self.id as f64),
            Column::Unicode => glyph.unicodes.first().map_or(SortValue::None, |u| SortValue::Number(f64::from(*u))),
            Column::Char => first_char(glyph).map_or(SortValue::None, |c| SortValue::Number(f64::from(u32::from(c)))),
            Column::Lsb | Column::Rsb | Column::Width | Column::Tsb | Column::Bsb | Column::VertWidth | Column::VertOrigin => {
                self.number(column).map_or(SortValue::None, SortValue::Number)
            }
            Column::Color => match glyph.info.color {
                Some(ColorLabel::Index(i)) => SortValue::Number(f64::from(i)),
                Some(ColorLabel::Rgba(_)) => SortValue::Number(f64::from(u8::MAX)),
                None => SortValue::None,
            },
            Column::Export => SortValue::Number(if glyph.export { 0.0 } else { 1.0 }),
            _ => {
                let text = self.text(column);
                if text.is_empty() { SortValue::None } else { SortValue::Text(text.to_lowercase()) }
            }
        }
    }
}

/// The glyph's first code point as a character, unless it is a control character.
fn first_char(glyph: &Glyph) -> Option<char> {
    glyph.unicodes.first().and_then(|u| char::from_u32(*u)).filter(|c| !c.is_control())
}

/// A colour label's name; a colour of its own as `#RRGGBBAA`.
pub(super) fn color_name(color: ColorLabel) -> String {
    match color {
        ColorLabel::Index(i) => COLOR_LABEL_NAMES.get(usize::from(i)).map_or_else(|| i.to_string(), |n| (*n).to_string()),
        ColorLabel::Rgba([r, g, b, a]) => {
            let byte = |v: f64| if v.is_finite() { (v.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 };
            format!("#{:02X}{:02X}{:02X}{:02X}", byte(r), byte(g), byte(b), byte(a))
        }
    }
}

/// The glyphs the master layer uses as components, in order.
pub(super) fn components<'g>(glyph: &'g Glyph, master: &str) -> Vec<&'g str> {
    let Some(layer) = glyph.layer(master) else { return Vec::new() };
    layer
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Component(c) => Some(c.glyph.as_str()),
            _ => None,
        })
        .collect()
}
