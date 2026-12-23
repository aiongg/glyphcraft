//! `layers.rowMenu`, `layers.menuAction` and `layers.drop`: the Layers palette's row context menu and row drag
//! (`docs/spec/04-palette.md` § Layers). The caller names the palette's glyphs, the selected rows and the row the
//! menu opened on (or the row dropped and its neighbours); the engine decides which layers an item acts on, why it
//! is refused, and which commands it runs, as one undo step. Rows are those of `layers.rows`, filters ignored.

use std::collections::{HashMap, HashSet};

use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use super::common::{locked_entry, report_locked, skip_locked};
use super::layers_rows::{LayerRow, MAX_ROWS, panel_rows, row_menu};
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Most glyphs one menu item or drop acts on.
const MAX_GLYPHS: usize = 4096;
/// Furthest west of UTC a `utcOffset` may lie, in minutes (UTC−12:00).
const MIN_UTC_OFFSET: i64 = -12 * 60;
/// Furthest east of UTC a `utcOffset` may lie, in minutes (UTC+14:00).
const MAX_UTC_OFFSET: i64 = 14 * 60;

/// The status items of the row menu: the command that gives a status, the one that takes it off, and the status.
const STATUSES: [(&str, &str, Part); 2] =
    [("layers.setIntermediate", "layers.clearIntermediate", Part::Intermediate), ("layers.setAlternate", "layers.clearAlternate", Part::Alternate)];

const MASTER_STAYS: &str = "A master layer goes with its master";
const ONLY_BACKUPS: &str = "Only a backup layer can become the master layer";
const ONE_BACKUP: &str = "Select one backup layer of each master";
const MASTER_NOT_INTERMEDIATE: &str = "A master layer cannot be an intermediate layer";
const ONE_GLYPH: &str = "Select one glyph";
const MASTER_NO_COLOR: &str = "A master layer cannot be a colour layer: add a backup layer first";
const BACKUP_NO_PLACE: &str = "A backup layer has no place between the masters to interpolate at";
const COLOR_NOT_INTERPOLATED: &str = "Colour layers are not interpolated";

/// The items that turn a layer into a colour layer.
pub const COLOR_KINDS: [&str; 4] = ["layer.convertToColor", "layer.convertToColorPalette", "layer.convertToIColor", "layer.convertToSvg"];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "layers.rowMenu",
            "List Layer Row Menu",
            [],
            None,
            "{glyphs: [names], layers?: [row ids] (the selected rows; default none), row: id (the row the menu opened on)} the items of a Layers row's context menu, as `layers.rows` lists the rows. An item acts on every selected row when `row` is one of them, else on `row` alone; the status items (Intermediate, Alternate) are ticked while `row` has that status, and picking a ticked one takes the status off → {row, rows: [ids the items act on], items: [{id, label, checked: null | bool, refused: null | reason}]}",
            has_doc,
            row_menu_query
        ),
        cmd!(
            "layers.menuAction",
            "Run Layer Row Menu Item",
            [],
            None,
            "{glyphs: [names], layers?: [row ids] (the selected rows), row: id, id: command id (an item of `layers.rowMenu`), name?: string (Rename: the new name, required; Use as Master: the new backup's name), utcOffset?: minutes (-720 to 840; Use as Master without `name`: the backup is named with the local date and time at this offset, else UTC), coordinates?: {tag: number | null} (Intermediate), ranges?: {tag: {min?, max?}} (Alternate)} run a Layers row menu item on the layers its rows stand for in every glyph, as one undo step. Delete skips master layers; Rename renames `row`; a status item on a row without the status needs `coordinates` or `ranges`, and without them changes nothing and returns the editor to open; on a row with the status it takes the status off the acted-on rows that have it. A refused item changes nothing → {id, steps: [{command, params}], results: [value], editor: null | {part: \"intermediate\" | \"alternate\", glyph, layers: [ids]}}",
            has_doc,
            menu_action
        ),
        cmd!(
            "layers.drop",
            "Drop Layer Row",
            [],
            None,
            "{glyph: name | glyphs: [names], layer: row id (the dragged row), above?: row id, below?: row id (the shown rows the drop lands between), over?: row id (the row under the pointer), name?: string, utcOffset?: minutes (for the backup Use as Master makes)} drop a dragged Layers row: between two rows of its own master it moves there (`layers.reorder`, whose index counts every non-master layer of the master in the glyph, hidden rows and layers the other glyphs lack included; toIndex is the first glyph's); onto its own master's row a backup layer becomes the master layer (`layers.useAsMaster`) and another layer moves to the top. A master layer, or a drop among another master's rows, is refused → {action: \"reorder\" | \"useAsMaster\" | \"nothing\", toIndex: null | number, steps: [{command, params}], results: [value]}",
            has_doc,
            drop_row
        ),
    ]
}

/// A special status a layer can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// `{…}`: coordinates.
    Intermediate,
    /// `[…]`: ranges.
    Alternate,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Part::Intermediate => "intermediate",
            Part::Alternate => "alternate",
        }
    }

    /// The parameter of the set command that carries the status's values.
    fn values_key(self) -> &'static str {
        match self {
            Part::Intermediate => "coordinates",
            Part::Alternate => "ranges",
        }
    }
}

fn has(row: &LayerRow, part: Part) -> bool {
    match part {
        Part::Intermediate => row.brace.is_some(),
        Part::Alternate => row.bracket.is_some(),
    }
}

/// One command a menu item or drop runs.
type Step = (String, Value);

/// The palette a request describes: its glyphs, their rows, and the selected rows.
struct Panel {
    glyphs: Vec<String>,
    /// The locked ones of several glyphs: a command that takes one `glyph` is not run on them, as
    /// it would refuse the whole item.
    locked: Vec<String>,
    all: Vec<LayerRow>,
    selection: Vec<String>,
}

impl Panel {
    fn read(p: &Params, font: &Font) -> Result<Panel> {
        let glyphs = match (p.opt_str("glyph")?, p.opt_glyphs("glyphs", font)?) {
            (Some(_), Some(_)) => return Err(p.bad("give `glyph` or `glyphs`, not both")),
            (Some(name), None) => {
                font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
                vec![name.to_string()]
            }
            (None, Some(glyphs)) => glyphs,
            (None, None) => return Err(p.bad("`glyphs` is required")),
        };
        if glyphs.is_empty() {
            return Err(p.bad("`glyphs` is empty"));
        }
        if glyphs.len() > MAX_GLYPHS {
            return Err(p.bad(format!("`glyphs` lists {} glyphs; at most {MAX_GLYPHS} are allowed", glyphs.len())));
        }
        let all = panel_rows(font, &glyphs);
        let mut selection: Vec<String> = Vec::new();
        for id in p.opt_strings("layers")?.unwrap_or_default() {
            if selection.len() >= MAX_ROWS {
                return Err(p.bad(format!("`layers` lists more than {MAX_ROWS} rows")));
            }
            if !all.iter().any(|r| r.id == id) {
                return Err(p.bad(format!("`layers` names `{id}`, which is no row of these glyphs")));
            }
            if !selection.iter().any(|s| s == id) {
                selection.push(id.to_string());
            }
        }
        let mut free = glyphs.clone();
        if glyphs.len() > 1 {
            skip_locked(font, &mut free);
        }
        let free: HashSet<String> = free.into_iter().collect();
        let locked = glyphs.iter().filter(|g| glyphs.len() > 1 && !free.contains(*g)).cloned().collect();
        Ok(Panel { glyphs, locked, all, selection })
    }

    fn row(&self, id: &str) -> Option<&LayerRow> {
        self.all.iter().find(|r| r.id == id)
    }

    /// The row the string parameter `key` names; `None` when it is absent.
    fn opt_row(&self, p: &Params, key: &str) -> Result<Option<&LayerRow>> {
        match p.opt_str(key)? {
            None => Ok(None),
            Some(id) => self.row(id).map(Some).ok_or_else(|| p.bad(format!("`{key}` names `{id}`, which is no row of these glyphs"))),
        }
    }

    fn selected(&self, row: &LayerRow) -> bool {
        self.selection.contains(&row.id)
    }
}

/// The layers `row` stands for in `glyphs`: each id with the glyphs that have it under that id, the row's own id
/// first. Glyphs without an entry in `others` have the row's own id.
fn layer_groups(row: &LayerRow, glyphs: &[String]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = vec![(row.id.clone(), Vec::new())];
    let mut at: HashMap<&str, usize> = HashMap::from([(row.id.as_str(), 0)]);
    for (index, glyph) in glyphs.iter().enumerate() {
        let id = row.layer_in(index);
        let group = *at.entry(id).or_insert_with(|| {
            out.push((id.to_string(), Vec::new()));
            out.len().saturating_sub(1)
        });
        if let Some((_, names)) = out.get_mut(group) {
            names.push(glyph.clone());
        }
    }
    out.retain(|(_, names)| !names.is_empty());
    out
}

/// `command` with `fields` added to each of `targets`.
fn steps(command: &str, fields: &Value, targets: Vec<Value>) -> Vec<Step> {
    targets
        .into_iter()
        .map(|mut params| {
            if let (Value::Object(params), Value::Object(fields)) = (&mut params, fields) {
                params.extend(fields.clone());
            }
            (command.to_string(), params)
        })
        .collect()
}

/// `command`, which takes `glyphs` and `layer`, on the layers `rows` stand for in every glyph.
fn on_layers(panel: &Panel, rows: &[&LayerRow], command: &str, fields: &Value) -> Vec<Step> {
    let targets = rows.iter().flat_map(|row| layer_groups(row, &panel.glyphs)).map(|(layer, glyphs)| json!({ "glyphs": glyphs, "layer": layer }));
    steps(command, fields, targets.collect())
}

/// `command`, which takes `glyph` and `layer`, on the layers `rows` stand for in every glyph, one run per glyph.
fn on_each(panel: &Panel, rows: &[&LayerRow], command: &str, fields: &Value) -> Vec<Step> {
    let layers = rows.iter().flat_map(|row| layer_groups(row, &panel.glyphs));
    let locked: HashSet<&str> = panel.locked.iter().map(String::as_str).collect();
    let each = layers.flat_map(|(layer, glyphs)| glyphs.into_iter().map(move |glyph| (glyph, layer.clone())));
    let targets = each.filter(|(glyph, _)| !locked.contains(glyph.as_str())).map(|(glyph, layer)| json!({ "glyph": glyph, "layer": layer }));
    steps(command, fields, targets.collect())
}

/// `layers.delete` on the layers `rows` stand for: one run when every glyph has them under the same ids.
fn delete(panel: &Panel, rows: &[&LayerRow]) -> Vec<Step> {
    let same = rows.iter().all(|row| row.others.is_empty());
    let targets = match rows {
        [] => Vec::new(),
        rows if same => vec![json!({ "glyphs": panel.glyphs, "layers": rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>() })],
        rows => rows
            .iter()
            .flat_map(|row| layer_groups(row, &panel.glyphs))
            .map(|(layer, glyphs)| json!({ "glyphs": glyphs, "layers": [layer] }))
            .collect(),
    };
    steps("layers.delete", &Value::Null, targets)
}

/// `layers.useAsMaster` on the backups `rows` stand for, the new backups named `name` when given.
fn use_as_master(panel: &Panel, rows: &[&LayerRow], name: Option<String>) -> Vec<Step> {
    let fields = name.map_or_else(|| json!({}), |name| json!({ "name": name }));
    on_layers(panel, rows, "layers.useAsMaster", &fields)
}

/// Whether Use as Master can act on `rows`: backups, at most one of each master.
fn usable_as_masters(rows: &[&LayerRow]) -> bool {
    let mut masters: Vec<&str> = rows.iter().filter(|r| r.is_backup()).map(|r| r.master.as_str()).collect();
    masters.sort_unstable();
    masters.dedup();
    !rows.is_empty() && masters.len() == rows.len()
}

/// The name of the backup Use as Master makes: `name`, else the local date and time at `utcOffset` minutes from
/// UTC, else `None` (the command's default, the date and time in UTC).
fn backup_name(p: &Params) -> Result<Option<String>> {
    if let Some(name) = p.opt_str("name")? {
        return Ok(Some(name.to_string()));
    }
    let Some(offset) = p.opt_int("utcOffset", MIN_UTC_OFFSET, MAX_UTC_OFFSET)? else { return Ok(None) };
    Ok(Some(super::layers::date_time(super::shared::clock().saturating_add(offset.saturating_mul(60)))))
}

/// The rows the menu of `row` acts on: every selected row when it is one of them, else it alone.
fn menu_rows<'m>(panel: &'m Panel, row: &'m LayerRow) -> Vec<&'m LayerRow> {
    if !panel.selected(row) {
        return vec![row];
    }
    panel.all.iter().filter(|r| panel.selected(r)).collect()
}

/// The rows a status item of `row`'s menu acts on: as [`menu_rows`], without master layers for Intermediate.
fn status_rows<'m>(panel: &'m Panel, row: &'m LayerRow, part: Part) -> Vec<&'m LayerRow> {
    if !panel.selected(row) {
        return vec![row];
    }
    let takes = |r: &&LayerRow| part == Part::Alternate || !r.is_master();
    panel.all.iter().filter(|r| panel.selected(r)).filter(takes).collect()
}

/// Why item `id` of the menu of `row` cannot act on `rows` ([`menu_rows`]), if it cannot.
fn refusal(panel: &Panel, id: &str, row: &LayerRow, rows: &[&LayerRow]) -> Option<&'static str> {
    match id {
        "layers.delete" if rows.iter().all(|r| r.is_master()) => Some(MASTER_STAYS),
        "layers.rename" if row.is_master() => Some(MASTER_STAYS),
        "layers.useAsMaster" if !row.is_backup() => Some(ONLY_BACKUPS),
        "layers.useAsMaster" if !usable_as_masters(rows) => Some(ONE_BACKUP),
        "layers.setIntermediate" if row.is_master() => Some(MASTER_NOT_INTERMEDIATE),
        "layers.reInterpolate" if rows.iter().any(|r| r.is_backup()) => Some(BACKUP_NO_PLACE),
        "layers.reInterpolate" if rows.iter().any(|r| r.color.is_some()) => Some(COLOR_NOT_INTERPOLATED),
        id if COLOR_KINDS.contains(&id) => rows.iter().all(|r| r.is_master()).then_some(MASTER_NO_COLOR),
        _ => {
            // Ticked, the item takes the status off; else it opens the editor, which edits the layers of one glyph.
            let (_, _, part) = STATUSES.iter().find(|(set, _, _)| *set == id)?;
            (!has(row, *part) && panel.glyphs.len() > 1).then_some(ONE_GLYPH)
        }
    }
}

fn row_menu_query(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.rowMenu", v)?;
    let menu = row_menu(s);
    let font = s.font()?;
    let panel = Panel::read(&p, font)?;
    let row = panel.opt_row(&p, "row")?.ok_or_else(|| p.bad("`row` is required"))?;
    let rows = menu_rows(&panel, row);
    let items: Vec<Value> = menu
        .iter()
        .filter(|c| !STATUSES.iter().any(|(_, clear, _)| *clear == c.id))
        .map(|c| {
            let checked = STATUSES.iter().find(|(set, _, _)| *set == c.id).map(|(_, _, part)| has(row, *part));
            let refused = c.refused.clone().or_else(|| refusal(&panel, &c.id, row, &rows).map(str::to_string));
            json!({ "id": c.id, "label": c.label, "checked": checked, "refused": refused })
        })
        .collect();
    let acted: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    Ok(json!({ "row": row.id, "rows": acted, "items": items }))
}

/// What a menu item does: commands to run, or the editor of a status to open.
enum Plan {
    Steps(Vec<Step>),
    Editor(Value),
}

/// The plan of item `id` of the menu of `row`, which [`refusal`] has let through.
fn plan(panel: &Panel, row: &LayerRow, id: &str, p: &Params) -> Result<Plan> {
    if let Some((_, clear, part)) = STATUSES.iter().find(|(set, _, _)| *set == id) {
        let rows = status_rows(panel, row, *part);
        let glyph = panel.glyphs.first().ok_or_else(|| p.bad("`glyphs` is empty"))?;
        if !has(row, *part) {
            let layers: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
            let key = part.values_key();
            return Ok(match p.get(key) {
                None | Some(Value::Null) => Plan::Editor(json!({ "part": part.name(), "glyph": glyph, "layers": layers })),
                Some(values) => {
                    let mut params = Map::new();
                    params.insert("glyph".into(), json!(glyph));
                    params.insert("layers".into(), json!(layers));
                    params.insert(key.into(), values.clone());
                    Plan::Steps(vec![(id.to_string(), Value::Object(params))])
                }
            });
        }
        let having: Vec<&LayerRow> = rows.into_iter().filter(|r| has(r, *part)).collect();
        return Ok(Plan::Steps(match having.as_slice() {
            [_] => on_each(panel, &having, clear, &json!({})),
            many if panel.glyphs.len() == 1 => {
                let layers: Vec<&str> = many.iter().map(|r| r.id.as_str()).collect();
                vec![(clear.to_string(), json!({ "glyph": glyph, "layers": layers }))]
            }
            many => on_each(panel, many, clear, &json!({})),
        }));
    }
    let rows = menu_rows(panel, row);
    Ok(Plan::Steps(match id {
        "layers.delete" => delete(panel, &rows.into_iter().filter(|r| !r.is_master()).collect::<Vec<_>>()),
        "layers.useAsMaster" => use_as_master(panel, &rows, backup_name(p)?),
        "layers.rename" => {
            let name = p.opt_str("name")?.ok_or_else(|| p.bad("Rename needs `name`"))?;
            on_layers(panel, &[row], "layers.rename", &json!({ "name": name }))
        }
        id if COLOR_KINDS.contains(&id) => on_each(panel, &rows.into_iter().filter(|r| !r.is_master()).collect::<Vec<_>>(), id, &json!({})),
        _ => on_each(panel, &rows, id, &json!({})),
    }))
}

/// Runs `steps` in order as one undo step named `label`; if one fails, none takes effect.
fn run_plan(s: &mut Session, label: &str, steps: &[Step]) -> Result<Vec<Value>> {
    if steps.is_empty() {
        return Ok(Vec::new());
    }
    s.one_step(label, |s| steps.iter().map(|(command, params)| s.execute(command, params)).collect())
}

fn steps_json(steps: &[Step]) -> Vec<Value> {
    steps.iter().map(|(command, params)| json!({ "command": command, "params": params })).collect()
}

fn menu_action(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.menuAction", v)?;
    let id = p.str("id")?;
    if let Some((set, _, _)) = STATUSES.iter().find(|(_, clear, _)| *clear == id) {
        return Err(p.bad(format!("`{id}` is no item of the menu: `{set}` takes the status off a layer that has it")));
    }
    let menu = row_menu(s);
    let item = menu.iter().find(|c| c.id == id).ok_or_else(|| p.bad(format!("`{id}` is no item of the Layers row menu")))?;
    if let Some(why) = &item.refused {
        return Err(EngineError::Disabled(id.to_string(), why.clone()));
    }
    let (plan, locked) = {
        let font = s.font()?;
        let panel = Panel::read(&p, font)?;
        let row = panel.opt_row(&p, "row")?.ok_or_else(|| p.bad("`row` is required"))?;
        let rows = menu_rows(&panel, row);
        if let Some(why) = refusal(&panel, id, row, &rows) {
            return Err(EngineError::Disabled(id.to_string(), why.to_string()));
        }
        // The other items run commands on `glyphs` lists, which list the locked ones themselves.
        let listed = matches!(id, "layers.delete" | "layers.useAsMaster" | "layers.rename");
        let locked: Vec<Value> = if listed { Vec::new() } else { panel.locked.iter().map(|g| locked_entry(g)).collect() };
        (plan(&panel, row, id, &p)?, locked)
    };
    match plan {
        Plan::Editor(editor) => Ok(json!({ "id": id, "steps": [], "results": [], "editor": editor })),
        Plan::Steps(steps) => {
            let results = run_plan(s, &item.label, &steps)?;
            let mut reply = json!({ "id": id, "steps": steps_json(&steps), "results": results, "editor": null });
            report_locked(&mut reply, locked);
            Ok(reply)
        }
    }
}

/// What dropping a dragged row does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum DropAction<'r> {
    /// `layers.reorder` to this place among the master's non-master layers.
    Reorder(Place<'r>),
    /// `layers.useAsMaster`: a backup dropped on its master's row.
    UseAsMaster,
    /// A master layer, or a drop among another master's rows.
    Refused,
    /// Dropped where it already is.
    Nothing,
}

/// Where a dropped row goes among its master's non-master layers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place<'r> {
    Top,
    Before(&'r LayerRow),
    After(&'r LayerRow),
}

/// What dropping `layer` between the rows `above` and `below`, with the pointer over the row `over`, does.
fn drop_action<'r>(
    panel: &Panel,
    layer: &str,
    above: Option<&'r LayerRow>,
    below: Option<&'r LayerRow>,
    over: Option<&'r LayerRow>,
) -> DropAction<'r> {
    let Some(dragged) = panel.row(layer).filter(|r| !r.is_master()) else { return DropAction::Refused };
    let siblings: Vec<&str> = panel.all.iter().filter(|r| r.master == dragged.master && !r.is_master()).map(|r| r.id.as_str()).collect();
    let Some(from) = siblings.iter().position(|id| *id == layer) else { return DropAction::Refused };
    let sibling = |row: Option<&'r LayerRow>| {
        row.filter(|r| r.master == dragged.master && !r.is_master()).and_then(|r| Some((r, siblings.iter().position(|id| *id == r.id)?)))
    };
    let own_master = |row: Option<&LayerRow>| row.is_some_and(|r| r.is_master() && r.master == dragged.master);
    let (slot, place) = if own_master(over) {
        if dragged.is_backup() {
            return DropAction::UseAsMaster;
        }
        (0, Place::Top)
    } else if let Some((row, at)) = sibling(below) {
        (at, Place::Before(row))
    } else if let Some((row, at)) = sibling(above) {
        (at.saturating_add(1), Place::After(row))
    } else if own_master(above) {
        (0, Place::Top)
    } else {
        return DropAction::Refused;
    };
    // `slot` counts the dragged row, so its own place is the slot before it and the one after it.
    if slot == from || slot == from.saturating_add(1) { DropAction::Nothing } else { DropAction::Reorder(place) }
}

/// `layers.reorder` of the layers `row` stands for to `place`, and the index in the first glyph. The index counts
/// every other non-master layer of the master in that glyph, those without a row included, so each glyph has its own.
fn reorder(font: &Font, panel: &Panel, row: &LayerRow, place: Place<'_>) -> (Option<usize>, Vec<Step>) {
    let mut groups: Vec<((&str, usize), Vec<&str>)> = Vec::new();
    let mut at: HashMap<(&str, usize), usize> = HashMap::new();
    for (index, name) in panel.glyphs.iter().enumerate() {
        let Some(glyph) = font.glyph(name) else { continue };
        let id = row.layer_in(index);
        let others: Vec<&str> =
            glyph.layers.iter().filter(|l| l.master == row.master && !l.is_master_layer()).map(|l| l.id.as_str()).filter(|l| *l != id).collect();
        let position = |r: &LayerRow| others.iter().position(|l| *l == r.layer_in(index));
        let to = match place {
            Place::Top => 0,
            Place::Before(r) => position(r).unwrap_or(0),
            Place::After(r) => position(r).map_or_else(|| others.len(), |i| i.saturating_add(1)),
        };
        let group = *at.entry((id, to)).or_insert_with(|| {
            groups.push(((id, to), Vec::new()));
            groups.len().saturating_sub(1)
        });
        if let Some((_, names)) = groups.get_mut(group) {
            names.push(name);
        }
    }
    let first = groups.first().map(|((_, to), _)| *to);
    let steps = groups
        .into_iter()
        .map(|((layer, to), glyphs)| ("layers.reorder".to_string(), json!({ "glyphs": glyphs, "layer": layer, "toIndex": to })))
        .collect();
    (first, steps)
}

fn drop_row(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.drop", v)?;
    let (name, label, to, steps) = {
        let font = s.font()?;
        let panel = Panel::read(&p, font)?;
        let row = panel.opt_row(&p, "layer")?.ok_or_else(|| p.bad("`layer` is required"))?;
        let (above, below, over) = (panel.opt_row(&p, "above")?, panel.opt_row(&p, "below")?, panel.opt_row(&p, "over")?);
        match drop_action(&panel, &row.id, above, below, over) {
            DropAction::Reorder(place) => {
                let (to, steps) = reorder(font, &panel, row, place);
                ("reorder", "Reorder Layer", to, steps)
            }
            DropAction::UseAsMaster => ("useAsMaster", "Use as Master", None, use_as_master(&panel, &[row], backup_name(&p)?)),
            DropAction::Nothing => ("nothing", "", None, Vec::new()),
            DropAction::Refused => {
                return Err(p.bad("a master layer stays with its master, and another layer moves only among its own master's layers"));
            }
        }
    };
    let results = run_plan(s, label, &steps)?;
    Ok(json!({ "action": name, "toIndex": to, "steps": steps_json(&steps), "results": results }))
}
