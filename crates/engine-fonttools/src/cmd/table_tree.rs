//! The table tree a table viewer shows, as queries (H11.tv.1): `tables.tree` returns the visible rows of a table's
//! decoded fields for a set of expanded records and an optional search, and `tables.byteRange` the bytes of one
//! record with their hex lines. Both read the font again on every call (`glyphcraft_tables::show`, as `tables.show`
//! does), so the caller keeps only the expanded paths, the search text and its scroll position.
//!
//! A read builds the levels the expanded records need plus two more, so every row knows whether it has children.
//! A search reads the whole table, so a match deep in it shows with every record above it. At most
//! [`MAX_HELD_NODES`] records are held; past that the rest is left out and the reply says `capped`.

use std::collections::{BTreeSet, HashMap};

use glyphcraft_tables::SfntFont;
use glyphcraft_tables::sfnt::{parse_tag, tag_str};
use glyphcraft_tables::show::{ShowNode, ShowOptions, show};
use serde_json::{Map, Value, json};

use super::*;
use crate::params::Params;

/// The commands of this module.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "tables.tree",
            "Table Tree",
            [],
            None,
            "{font?: path, face?: number|name, document?: bool, master?: id|name, instance?: name, other?: path, otherFace?: number|name, differing?: bool, table: tag, expanded?: [string], search?: string, from?: number, count?: number, glyphNames?: bool} the rows a table tree shows: the table's fields, and below each expanded record (a path as tables.show writes it, cmap.encodingRecords[0]) its children; with search only the records whose name or value contains the text, ignoring case, and the records above them, which open by themselves. document true reads the active document compiled in memory (its default master, or master or instance) instead of a font file. from and count (default 0 and 1000, at most 10000) pick a window of the visible rows; with other the same table of a second file stands beside it: each row then has `other` (null where that file lacks the record) and `differs`, which is true for a record with a difference anywhere below it, and differing keeps only those; a path that names no record is skipped; nothing is written → {table, length, decoded, error?, rows: [{path, depth, name, type, value, hasChildren, open, hit, offset?}], total, capped}",
            always,
            tables_tree
        ).own_text(const { &["value"] }).files(const { &[FileParam::read("font"), FileParam::read("other")] }),
        cmd!(
            query "tables.byteRange",
            "Table Record Bytes",
            [],
            None,
            "{font?: path, face?: number|name, document?: bool, master?: id|name, instance?: name, table?: tag, path: string} the bytes of one record of a table: from its offset, or its nearest ancestor's, to the next sibling's offset or the end of its parent, as offsets from the table's start, with the hex lines that hold them (at most 4096; font.dumpTables hex writes the same lines) and the line of the first in that dump; table defaults to the path's first part; nothing is written → {table, length, start, end, line, hex: [string], cut}",
            always,
            tables_byte_range
        ).files(const { &[FileParam::read("font")] }),
    ]
}

/// Levels read below the deepest expanded record, so every row knows whether it has children.
const TREE_DEPTH: usize = 2;
/// Records held for one call; past it the rest is left out.
pub const MAX_HELD_NODES: usize = 200_000;
/// Longest path or search text accepted, in bytes.
const MAX_PARAM_TEXT: usize = 4_096;
/// Most levels a path names below its table.
const MAX_RECORD_DEPTH: usize = 64;
/// Most expanded paths one call takes.
const MAX_EXPANDED: usize = 100_000;
/// Rows returned when the call does not say.
const DEFAULT_ROWS: i64 = 1_000;
/// Most rows one call returns.
const MAX_ROWS: i64 = 10_000;
/// Most hex lines `tables.byteRange` returns.
const MAX_HEX_LINES: usize = 4_096;

/// One record of a read table. A record's parent comes before it in [`Tree::nodes`].
struct Node {
    name: String,
    kind: &'static str,
    value: Option<String>,
    offset: Option<u64>,
    /// Children held, or counted below the levels read.
    has_children: bool,
    parent: Option<u32>,
    /// Its place among the children of its parent.
    position: usize,
    /// 0 for the table, 1 for its fields.
    level: u16,
    children: Vec<u32>,
}

/// A table's records as far as they were read; node 0 is the table.
struct Tree {
    nodes: Vec<Node>,
    /// Records were left out at [`MAX_HELD_NODES`].
    capped: bool,
}

fn node_of(show: &ShowNode, parent: Option<u32>, position: usize, level: u16) -> Node {
    Node {
        name: show.name.clone(),
        kind: show.kind,
        value: show.value.clone(),
        offset: show.offset.and_then(|o| u64::try_from(o).ok()),
        has_children: !show.children.is_empty() || show.more > 0,
        parent,
        position,
        level,
        children: Vec::new(),
    }
}

/// The records of `root` in one list, every parent before its children, up to [`MAX_HELD_NODES`].
fn flatten(root: &ShowNode) -> Tree {
    let mut tree = Tree { nodes: vec![node_of(root, None, 0, 0)], capped: false };
    let mut stack: Vec<(u32, &ShowNode)> = vec![(0, root)];
    while let Some((parent, show)) = stack.pop() {
        let level = tree.nodes.get(parent as usize).map_or(0, |n| n.level.saturating_add(1));
        for (position, kid) in show.children.iter().enumerate() {
            let Ok(id) = u32::try_from(tree.nodes.len()) else {
                tree.capped = true;
                break;
            };
            if tree.nodes.len() >= MAX_HELD_NODES {
                tree.capped = true;
                break;
            }
            tree.nodes.push(node_of(kid, Some(parent), position, level));
            if let Some(p) = tree.nodes.get_mut(parent as usize) {
                p.children.push(id);
            }
            stack.push((id, kid));
        }
    }
    tree
}

/// The field names of a `tables.show` path, its table first (`GPOS.lookupList.lookups[3]` is GPOS, lookupList,
/// lookups, 3).
fn parse_path(path: &str) -> std::result::Result<Vec<String>, String> {
    if path.len() > MAX_PARAM_TEXT {
        return Err(format!("the path is longer than {MAX_PARAM_TEXT} bytes"));
    }
    let bad = |part: &str| format!("`{part}` is not a field name with optional [index] parts");
    let mut names = Vec::new();
    for part in path.split('.') {
        let (name, rest) = match part.find('[') {
            Some(at) => (part.get(..at).unwrap_or_default(), part.get(at..).unwrap_or_default()),
            None => (part, ""),
        };
        if name.is_empty() {
            return Err(bad(part));
        }
        names.push(name.to_string());
        for index in rest.split('[').skip(1) {
            let index = index.strip_suffix(']').filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            names.push(index.ok_or_else(|| bad(part))?.to_string());
        }
        if names.len() > MAX_RECORD_DEPTH + 1 {
            return Err(format!("the path names more than {MAX_RECORD_DEPTH} levels"));
        }
    }
    Ok(names)
}

/// The nodes of a tree by parent and name; the first of several children with one name.
type ByName<'t> = HashMap<(u32, &'t str), u32>;

fn by_name(tree: &Tree) -> ByName<'_> {
    let mut out = HashMap::with_capacity(tree.nodes.len());
    for (id, node) in (0u32..).zip(&tree.nodes) {
        if let Some(parent) = node.parent {
            out.entry((parent, node.name.as_str())).or_insert(id);
        }
    }
    out
}

/// The node the parsed path `names` leads to. A step is the child of that name; an index step that no child is
/// named by is the child at that position, which is how [`path_of`] writes a record whose name a path cannot hold.
fn find_node(tree: &Tree, index: &ByName<'_>, names: &[String]) -> Option<u32> {
    let (table, steps) = names.split_first()?;
    let root = tree.nodes.first()?;
    if root.name != *table {
        return None;
    }
    let mut at = 0u32;
    for step in steps {
        let node = tree.nodes.get(at as usize)?;
        let named = index.get(&(at, step.as_str())).copied();
        let positional =
            || step.bytes().all(|b| b.is_ascii_digit()).then(|| step.parse::<usize>().ok()).flatten().and_then(|i| node.children.get(i).copied());
        at = named.or_else(positional)?;
    }
    Some(at)
}

/// A record name as one part of a `tables.show` path; `None` when the path syntax cannot hold it.
fn path_part(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['.', '[', ']']) {
        return None;
    }
    if name.bytes().all(|b| b.is_ascii_digit()) { Some(format!("[{name}]")) } else { Some(format!(".{name}")) }
}

/// The path of node `id`; a record whose name a path cannot hold is written as its position, `[n]`.
fn path_of(tree: &Tree, id: u32) -> String {
    let mut parts = Vec::new();
    let mut at = id;
    // Parents come before their children, so every step goes to a smaller id and the walk ends.
    while let Some(node) = tree.nodes.get(at as usize) {
        let Some(parent) = node.parent.filter(|p| *p < at) else {
            parts.push(node.name.clone());
            break;
        };
        parts.push(path_part(&node.name).unwrap_or_else(|| format!("[{}]", node.position)));
        at = parent;
    }
    parts.reverse();
    parts.concat()
}

/// The font the parameters name: a file (`font`, `face`) or the active document compiled in memory (`document`).
fn read_font(s: &mut Session, p: &Params<'_>) -> Result<SfntFont> {
    if p.bool_or("document", false)? {
        if p.get("font").is_some() {
            return Err(p.bad("give `font` or `document`, not both"));
        }
        let built = super::proof::build_document(s, p, true)?;
        return Ok(glyphcraft_tables::read(&built.bytes, 0)?);
    }
    if p.get("font").is_none() {
        return Err(p.bad("give a `font` file, or `document: true` for the active document"));
    }
    Ok(super::tables_file::load(p, "font", "face")?.font)
}

/// The table `text` names, as a tag.
fn table_tag(p: &Params<'_>, text: &str) -> Result<glyphcraft_tables::Tag> {
    parse_tag(text).map_err(|e| p.bad(e.to_string()))
}

/// What one read of a table returns: the table's records and its header facts.
struct TableRead {
    tree: Tree,
    tag_text: String,
    length: usize,
    decoded: bool,
    error: Option<String>,
    truncated: bool,
}

/// The table `tag` of `font`, `depth` levels down (`None`: all of it).
fn read_table(font: &SfntFont, tag: glyphcraft_tables::Tag, depth: Option<usize>, glyph_names: bool) -> Result<TableRead> {
    let options = ShowOptions { tables: vec![tag], depth, glyph_names };
    let shown = show(font, &options)?;
    let tag_text = tag_str(tag).trim_end().to_string();
    let Some(table) = shown.first() else {
        return Ok(TableRead { tree: Tree { nodes: Vec::new(), capped: false }, tag_text, length: 0, decoded: false, error: None, truncated: false });
    };
    let tree = flatten(&table.root);
    Ok(TableRead { tree, tag_text, length: table.length, decoded: table.decoded, error: table.error.clone(), truncated: table.truncated })
}

fn contains_ci(hay: &str, needle_lower: &str) -> bool {
    hay.to_lowercase().contains(needle_lower)
}

fn tables_tree(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("tables.tree", v)?;
    let tag = table_tag(&p, p.str("table")?)?;
    let expanded = p.opt_strings("expanded")?.unwrap_or_default();
    if expanded.len() > MAX_EXPANDED {
        return Err(p.bad(format!("`expanded` holds more than {MAX_EXPANDED} paths")));
    }
    let parsed = expanded.iter().map(|path| parse_path(path).map_err(|e| p.bad(format!("`expanded`: {e}")))).collect::<Result<Vec<_>>>()?;
    let search = p.opt_str("search")?.unwrap_or_default();
    if search.len() > MAX_PARAM_TEXT {
        return Err(p.bad(format!("`search` is longer than {MAX_PARAM_TEXT} bytes")));
    }
    let from = usize::try_from(p.opt_int("from", 0, i64::from(u32::MAX))?.unwrap_or(0)).unwrap_or(0);
    let count = usize::try_from(p.opt_int("count", 0, MAX_ROWS)?.unwrap_or(DEFAULT_ROWS)).unwrap_or(0);
    let glyph_names = p.bool_or("glyphNames", true)?;
    let font = read_font(s, &p)?;
    if p.get("other").is_some() {
        let second = super::tables_file::load(&p, "other", "otherFace")?.font;
        let differing = p.bool_or("differing", false)?;
        let one = read_side(&font, tag, glyph_names)?;
        let two = read_side(&second, tag, glyph_names)?;
        return Ok(compared(&one, &two, &expanded, &search.to_lowercase(), differing, from, count));
    }

    let deepest = parsed.iter().map(|names| names.len().saturating_sub(1)).max().unwrap_or(0);
    let depth = if search.is_empty() { Some(deepest.saturating_add(TREE_DEPTH)) } else { None };
    let read = read_table(&font, tag, depth, glyph_names)?;
    let tree = &read.tree;

    let index = by_name(tree);
    let open: BTreeSet<u32> = parsed.iter().filter_map(|names| find_node(tree, &index, names)).collect();
    let needle = search.to_lowercase();
    // Own matches, and with them every record above a match; children come after their parents, so a backwards walk
    // marks every ancestor.
    let (own, below): (Vec<bool>, Option<Vec<bool>>) = if needle.is_empty() {
        (vec![false; tree.nodes.len()], None)
    } else {
        let own: Vec<bool> =
            tree.nodes.iter().map(|n| contains_ci(&n.name, &needle) || n.value.as_deref().is_some_and(|v| contains_ci(v, &needle))).collect();
        let mut marks = own.clone();
        for i in (0..tree.nodes.len()).rev() {
            if !marks.get(i).copied().unwrap_or(false) {
                continue;
            }
            if let Some(parent) = tree.nodes.get(i).and_then(|n| n.parent)
                && let Some(m) = marks.get_mut(parent as usize)
            {
                *m = true;
            }
        }
        (own, Some(marks))
    };
    let shown = |id: u32| below.as_ref().is_none_or(|m| m.get(id as usize).copied().unwrap_or(false));

    let mut rows = Vec::new();
    let mut total = 0usize;
    let roots = tree.nodes.first().map(|r| r.children.as_slice()).unwrap_or_default();
    let mut stack: Vec<u32> = roots.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(node) = tree.nodes.get(id as usize) else { continue };
        if !shown(id) {
            continue;
        }
        let is_open = open.contains(&id) || (below.is_some() && node.children.iter().any(|c| shown(*c)));
        if is_open {
            stack.extend(node.children.iter().rev().copied());
        }
        if total >= from && rows.len() < count {
            let mut row = Map::new();
            row.insert("path".into(), json!(path_of(tree, id)));
            row.insert("depth".into(), json!(node.level.saturating_sub(1)));
            row.insert("name".into(), json!(node.name));
            row.insert("type".into(), json!(node.kind));
            row.insert("value".into(), json!(node.value));
            row.insert("hasChildren".into(), json!(node.has_children));
            row.insert("open".into(), json!(is_open && node.has_children));
            row.insert("hit".into(), json!(own.get(id as usize).copied().unwrap_or(false)));
            if let Some(offset) = node.offset {
                row.insert("offset".into(), json!(offset));
            }
            rows.push(Value::Object(row));
        }
        total = total.saturating_add(1);
    }

    let mut out = json!({
        "table": read.tag_text,
        "length": read.length,
        "decoded": read.decoded,
        "rows": rows,
        "total": total,
        "capped": tree.capped || read.truncated,
    });
    if let (Some(error), Some(obj)) = (&read.error, out.as_object_mut()) {
        obj.insert("error".into(), json!(error));
    }
    Ok(out)
}

/// The whole table of one of two files; a file that lacks it has no records.
fn read_side(font: &SfntFont, tag: glyphcraft_tables::Tag, glyph_names: bool) -> Result<TableRead> {
    if !font.tables.contains_key(&tag) {
        let tag_text = tag_str(tag).trim_end().to_string();
        return Ok(TableRead { tree: Tree { nodes: Vec::new(), capped: false }, tag_text, length: 0, decoded: false, error: None, truncated: false });
    }
    read_table(font, tag, None, glyph_names)
}

/// A record of either file, matched by name below a matched record.
struct Both {
    one: Option<u32>,
    two: Option<u32>,
    children: Vec<usize>,
    level: u16,
    differs: bool,
}

/// The record `id` of a read table, when the file has it.
fn at(read: &TableRead, id: Option<u32>) -> Option<(u32, &Node)> {
    id.and_then(|id| read.tree.nodes.get(id as usize).map(|node| (id, node)))
}

/// The rows of one table of two files side by side.
fn compared(one: &TableRead, two: &TableRead, expanded: &[&str], needle: &str, differing: bool, from: usize, count: usize) -> Value {
    let root = |read: &TableRead| (!read.tree.nodes.is_empty()).then_some(0u32);
    let mut all = vec![Both { one: root(one), two: root(two), children: Vec::new(), level: 0, differs: false }];
    let mut next = 0;
    while let Some(both) = all.get(next) {
        let (a, b, level) = (at(one, both.one), at(two, both.two), both.level.saturating_add(1));
        // The second file's children by name, the first of each name taken first.
        let mut theirs: HashMap<&str, Vec<u32>> = HashMap::new();
        for &id in b.map(|(_, node)| node.children.as_slice()).unwrap_or_default().iter().rev() {
            if let Some(node) = two.tree.nodes.get(id as usize) {
                theirs.entry(node.name.as_str()).or_default().push(id);
            }
        }
        let mut kids = Vec::new();
        for &id in a.map(|(_, node)| node.children.as_slice()).unwrap_or_default() {
            let Some(node) = one.tree.nodes.get(id as usize) else { continue };
            let matched = theirs.get_mut(node.name.as_str()).and_then(Vec::pop);
            kids.push((Some(id), matched));
        }
        let mut left: Vec<u32> = theirs.into_values().flatten().collect();
        left.sort_unstable();
        kids.extend(left.into_iter().map(|id| (None, Some(id))));
        for (one, two) in kids {
            let place = all.len();
            all.push(Both { one, two, children: Vec::new(), level, differs: false });
            if let Some(parent) = all.get_mut(next) {
                parent.children.push(place);
            }
        }
        next += 1;
    }
    // Children come after their parents, so a walk from the end knows them first.
    let mut hit = vec![false; all.len()];
    let mut own_hit = vec![false; all.len()];
    for i in (0..all.len()).rev() {
        let Some(both) = all.get(i) else { continue };
        let (a, b) = (at(one, both.one), at(two, both.two));
        let own = match (a, b) {
            (Some((_, a)), Some((_, b))) => a.value != b.value,
            _ => true,
        };
        let differs = own || both.children.iter().any(|c| all.get(*c).is_some_and(|c| c.differs));
        let matches = [a.map(|a| a.1), b.map(|b| b.1)]
            .into_iter()
            .flatten()
            .any(|n| !needle.is_empty() && (contains_ci(&n.name, needle) || n.value.as_deref().is_some_and(|v| contains_ci(v, needle))));
        let below = both.children.iter().any(|c| hit.get(*c).copied().unwrap_or(false));
        if let Some(slot) = own_hit.get_mut(i) {
            *slot = matches;
        }
        if let Some(slot) = hit.get_mut(i) {
            *slot = matches || below;
        }
        if let Some(both) = all.get_mut(i) {
            both.differs = differs;
        }
    }
    let shown = |i: usize| all.get(i).is_some_and(|b| !differing || b.differs) && (needle.is_empty() || hit.get(i).copied().unwrap_or(false));
    let open: BTreeSet<&str> = expanded.iter().copied().collect();
    let mut rows = Vec::new();
    let mut total = 0usize;
    let mut stack: Vec<usize> = all.first().map(|r| r.children.iter().rev().copied().collect()).unwrap_or_default();
    while let Some(i) = stack.pop() {
        let Some(both) = all.get(i) else { continue };
        if !shown(i) {
            continue;
        }
        let (a, b) = (at(one, both.one), at(two, both.two));
        let Some((path, node)) = a.map(|(id, node)| (path_of(&one.tree, id), node)).or_else(|| b.map(|(id, node)| (path_of(&two.tree, id), node)))
        else {
            continue;
        };
        let has_children = !both.children.is_empty();
        let is_open = has_children && (open.contains(path.as_str()) || (!needle.is_empty() && both.children.iter().any(|c| shown(*c))));
        if is_open {
            stack.extend(both.children.iter().rev().copied());
        }
        if total >= from && rows.len() < count {
            rows.push(json!({
                "path": path,
                "depth": both.level.saturating_sub(1),
                "name": node.name,
                "type": node.kind,
                "value": a.and_then(|a| a.1.value.as_deref()),
                "other": b.and_then(|b| b.1.value.as_deref()),
                "differs": both.differs,
                "hasChildren": has_children,
                "open": is_open,
                "hit": own_hit.get(i).copied().unwrap_or(false),
            }));
        }
        total = total.saturating_add(1);
    }
    let mut out = json!({
        "table": one.tag_text,
        "length": one.length,
        "decoded": one.decoded || two.decoded,
        "rows": rows,
        "total": total,
        "capped": one.tree.capped || two.tree.capped || one.truncated || two.truncated,
    });
    if let (Some(error), Some(obj)) = (one.error.as_ref().or(two.error.as_ref()), out.as_object_mut()) {
        obj.insert("error".into(), json!(error));
    }
    out
}

/// The bytes of node `id` in the table: from its offset, or its nearest ancestor's, to the next sibling's offset or
/// the end of its parent.
fn byte_range(tree: &Tree, id: u32, table_length: u64) -> Option<(u64, u64)> {
    // The nearest node, `id` or above it, with an offset.
    let with_offset = |from: u32| -> Option<u32> {
        let mut at = from;
        loop {
            let node = tree.nodes.get(at as usize)?;
            if node.offset.is_some() {
                return Some(at);
            }
            at = node.parent.filter(|p| *p < at)?;
        }
    };
    let first = with_offset(id)?;
    let start = tree.nodes.get(first as usize)?.offset?;
    let mut at = first;
    let end = loop {
        let node = tree.nodes.get(at as usize)?;
        let own = node.offset.unwrap_or(start);
        let Some(parent) = node.parent.filter(|p| *p < at) else { break table_length };
        let siblings = &tree.nodes.get(parent as usize)?.children;
        let next = siblings.iter().filter_map(|s| tree.nodes.get(*s as usize)?.offset).filter(|o| *o > own).min();
        if let Some(next) = next {
            break next;
        }
        match with_offset(parent) {
            Some(up) => at = up,
            None => break table_length,
        }
    };
    Some((start, end.max(start).min(table_length.max(start))))
}

/// One line of the hex dump: the offset, 16 bytes in two groups of eight and their printable characters, as
/// `font.dumpTables` writes it.
fn hex_row(offset: usize, chunk: &[u8]) -> String {
    let mut line = format!("{offset:08x} ");
    for i in 0..16 {
        if i == 8 {
            line.push(' ');
        }
        match chunk.get(i) {
            Some(b) => line.push_str(&format!(" {b:02x}")),
            None => line.push_str("   "),
        }
    }
    line.push_str("  |");
    line.extend(chunk.iter().map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' }));
    line.push('|');
    line
}

fn tables_byte_range(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("tables.byteRange", v)?;
    let path = p.str("path")?;
    let names = parse_path(path).map_err(|e| p.bad(format!("`path`: {e}")))?;
    let first = names.first().map(String::as_str).unwrap_or_default();
    let tag = table_tag(&p, p.opt_str("table")?.unwrap_or(first))?;
    let tag_text = tag_str(tag).trim_end().to_string();
    if first != tag_text {
        return Err(p.bad(format!("`path` starts with `{first}`, not the table `{tag_text}`")));
    }
    let glyph_names = p.bool_or("glyphNames", true)?;
    let font = read_font(s, &p)?;
    let read = read_table(&font, tag, Some(names.len().saturating_sub(1)), glyph_names)?;
    let id = find_node(&read.tree, &by_name(&read.tree), &names).ok_or_else(|| p.bad(format!("the table has no record `{path}`")))?;
    let length = u64::try_from(read.length).unwrap_or(u64::MAX);
    let (start, end) = byte_range(&read.tree, id, length).unwrap_or((0, length));
    let data = font.get(tag).unwrap_or_default();
    let first_row = usize::try_from(start / 16).unwrap_or(usize::MAX);
    let end_row = usize::try_from(end.div_ceil(16)).unwrap_or(usize::MAX);
    let rows = end_row.saturating_sub(first_row);
    let hex: Vec<String> = data
        .chunks(16)
        .enumerate()
        .skip(first_row)
        .take(rows.min(MAX_HEX_LINES))
        .map(|(row, chunk)| hex_row(row.saturating_mul(16), chunk))
        .collect();
    Ok(json!({
        "table": tag_text,
        "length": length,
        "start": start,
        "end": end,
        // The dump's first line is the table's heading; 16 bytes a line follow it.
        "line": first_row.saturating_add(1),
        "hex": hex,
        "cut": rows > MAX_HEX_LINES,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, children: Vec<ShowNode>) -> ShowNode {
        ShowNode { name: name.into(), kind: "record", value: None, offset: None, children, more: 0 }
    }

    #[test]
    fn every_path_of_a_long_array_leads_back_to_its_record() {
        // Names that are not the positions, one a path cannot hold, and one that repeats.
        let mut kids: Vec<ShowNode> = (0..MAX_EXPANDED).map(|i| record(&format!("glyph{i}"), Vec::new())).collect();
        kids.extend([record("a.b", Vec::new()), record("glyph7", Vec::new())]);
        let tree = flatten(&record("glyf", vec![record("glyphs", kids)]));
        let index = by_name(&tree);
        let last = tree.nodes.len() - 1;
        let id_of = |i: usize| u32::try_from(i).unwrap();
        for id in 0..tree.nodes.len() {
            let path = path_of(&tree, id_of(id));
            let expected = if id == last { 2 + 7 } else { id };
            assert_eq!(find_node(&tree, &index, &parse_path(&path).unwrap()), Some(id_of(expected)), "{path}");
        }
        assert_eq!(path_of(&tree, id_of(last - 1)), format!("glyf.glyphs[{MAX_EXPANDED}]"));
        assert_eq!(find_node(&tree, &index, &parse_path("glyf.glyphs.none").unwrap()), None);
    }
}
