//! File › Import › Metrics… and 23.5.11: what to take from a text file with spacing and kerning, or an AFM.

use std::collections::BTreeSet;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::model::noun;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, FilePick, Part, Room, RowDef, RowState, Ui, Value, gap, json, own, plain, t, way};
use glyphcraft_widgets::blocks::{Count, Entry, Fill, PickList, Rows, Tabs, grouped};
use glyphcraft_widgets::files_in::FONTS;
use glyphcraft_widgets::{Beside, form};

const COMMAND: &str = "file.importMetrics";
const DIALOG: &str = "23.5.11";
/// The ways of 14.1.8, each with its name in the command and its picture.
const FROM: [(&str, &str, &str); 4] = [
    ("Left and Width", "lsbAndWidth", "from-left"),
    ("Right and Width", "rsbAndWidth", "from-right"),
    ("Both Sides", "bothSidebearings", "from-both"),
    ("Width, Centered", "widthCentered", "from-center"),
];
/// The most names listed one by one.
const NAMED: usize = 4;

pub const ROW: RowDef = RowDef::new("file.import.metrics", choose).when(|cx| if cx.font().is_some() { RowState::ON } else { RowState::OFF });

fn choose(cx: &Cx<'_>) {
    // The first is what Export writes.
    let kinds = vec![(t("Spacing and kerning").to_owned(), ["tsv", "txt", "afm"].into_iter().chain(FONTS).collect())];
    cx.pick_files(FilePick { title: t("Import Metrics").to_owned(), kinds, ..FilePick::default() }, |cx, files| {
        let Some(file) = files.into_iter().next() else { return };
        let names: Vec<String> = match cx.tab() {
            Some(_) => cx.letter().map(str::to_owned).into_iter().collect(),
            None => cx.stand.picked.iter().cloned().collect(),
        };
        let params = json!({ "file": file, "master": cx.master() });
        cx.desk(move |_, stand| stand.question = Some(Question { command: COMMAND, params, names }));
        cx.open(DIALOG);
    });
}

#[derive(Default)]
pub struct Metrics {
    list: Option<PickList>,
    from: usize,
    only: bool,
    counts: Beside<Counts>,
    /// The list shows what the file has.
    sorted: bool,
    /// There is something to import, as far as is known.
    can: bool,
}

/// What an import can take from the file.
#[derive(Clone, Copy)]
struct Holds {
    spacing: bool,
    kerning: bool,
    groups: bool,
    /// It is a font, not a file of spacing and kerning.
    font: bool,
}

/// What the import would do, tried on a copy of the font.
struct Counts {
    holds: Holds,
    spacing: u64,
    /// The pairs of the master, and its groups, before and after.
    pairs: (u64, u64),
    groups: (u64, u64),
}

fn question<'a>(cx: &Cx<'a>) -> Option<&'a Question> {
    cx.stand.question.as_ref().filter(|question| question.command == COMMAND)
}

/// Whether the name of the file ends in `end`.
fn ends(question: &Question, end: &str) -> bool {
    let file = question.params.get("file").and_then(Value::as_str).unwrap_or_default();
    std::path::Path::new(file).extension().is_some_and(|own| own.eq_ignore_ascii_case(end))
}

/// Whether the file can hold kerning groups.
fn has_groups(question: &Question) -> bool {
    !ends(question, "afm")
}

/// Why the file can't be read, for the person who chose it.
fn unread(why: &str) -> String {
    if why.starts_with("Cannot open ") {
        return "This file can’t be opened".to_owned();
    }
    let line = why.split_once("): line ").map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect::<String>());
    match line.as_deref() {
        // A file that is about something else is refused at its beginning.
        None if !why.contains("not a font source") => why.to_owned(),
        None | Some("1") => "No spacing or kerning in this file".to_owned(),
        Some(line) => format!("Line {line} can’t be read"),
    }
}

fn pairs(font: &Font, master: &str) -> u64 {
    let tables = [&font.kerning.ltr, &font.kerning.rtl, &font.kerning.vertical];
    let own = tables.into_iter().flat_map(|table| &table.0).filter(|own| own.master == master);
    own.flat_map(|own| &own.firsts).map(|first| first.seconds.len() as u64).sum()
}

fn groups(font: &Font) -> u64 {
    let mut named = BTreeSet::new();
    for glyph in font.glyphs.iter() {
        let own = &glyph.kern_groups;
        for (side, name) in [&own.left, &own.right, &own.top, &own.bottom].into_iter().enumerate() {
            named.extend(name.as_ref().map(|name| (side, name.clone())));
        }
    }
    named.len() as u64
}

/// Runs the import on the copy and counts.
fn tried(session: &mut Session, params: &Value) -> Result<Counts, String> {
    let master = |session: &Session| -> Result<(u64, u64), String> {
        let font = &session.doc().map_err(|e| plain(&e))?.font;
        let id = params.get("master").and_then(Value::as_str).or_else(|| font.masters.first().map(|own| own.id.as_str()));
        Ok((pairs(font, id.unwrap_or_default()), groups(font)))
    };
    let (pairs_before, groups_before) = master(session)?;
    // Without a word about the spacing and the kerning every file is taken: the answer says what it has.
    let (mut first, mut second) = (params.clone(), params.clone());
    if let Some(first) = first.as_object_mut() {
        first.retain(|key, _| key != "importMetrics" && key != "importKerning");
    }
    let reply = session.execute(COMMAND, &first).map_err(|e| unread(&plain(&e)))?;
    let has = |key: &str| reply.get("holds").and_then(|holds| holds.get(key)).and_then(Value::as_bool) == Some(true);
    let font = reply.get("source").and_then(Value::as_str) == Some("font");
    let holds = Holds { spacing: has("metrics"), kerning: has("kerning"), groups: has("groups"), font };
    let (pairs_after, groups_after) = master(session)?;
    let mut spacing = 0;
    if holds.spacing {
        if let Some(second) = second.as_object_mut() {
            second.extend(["importKerning", "importKerningGroups"].map(|key| (key.to_owned(), json!(false))));
        }
        let reply = session.execute(COMMAND, &second).map_err(|e| plain(&e))?;
        let glyphs = reply.get("metrics").and_then(|metrics| metrics.get("glyphs"));
        spacing = glyphs.and_then(|glyphs| glyphs.as_u64().or_else(|| Some(glyphs.as_array()?.len() as u64))).unwrap_or(0);
    }
    Ok(Counts { holds, spacing, pairs: (pairs_before, pairs_after), groups: (groups_before, groups_after) })
}

impl Metrics {
    fn ticked(&self, what: &str) -> bool {
        self.list.as_ref().is_some_and(|list| list.ticked().contains(what))
    }

    /// The parameters of the import with these three taken or not.
    fn params(&self, question: &Question, spacing: bool, kerning: bool, groups: bool) -> Value {
        let mut params = question.params.clone();
        let from = FROM.get(self.from).map(|(_, name, _)| *name);
        if let Some(map) = params.as_object_mut() {
            map.insert("importKerning".to_owned(), json!(kerning));
            map.insert("importKerningGroups".to_owned(), json!(groups && has_groups(question)));
            map.insert("importMetrics".to_owned(), if spacing { json!(from) } else { json!(false) });
            if self.only {
                map.insert("glyphs".to_owned(), json!(question.names));
            }
        }
        params
    }
}

impl Part for Metrics {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(question) = question(cx) else { return };
        let params = self.params(question, true, true, true);
        let worked = self.counts.get(ui, cx, &params.to_string(), {
            let params = params.clone();
            move |session| tried(session, &params)
        });
        let list = self.list.get_or_insert_with(|| {
            let names: &[(&str, &str)] = &[("spacing", "Spacing"), ("kerning", "Kerning"), ("groups", "Groups")];
            let names = names.iter().take(if has_groups(question) { 3 } else { 2 });
            let entries = names.clone().map(|(id, name)| Entry { id: (*id).to_owned(), name: (*name).to_owned(), ..Entry::default() });
            let ticked = names.map(|(id, _)| (*id).to_owned());
            PickList::new(entries.collect()).named_by_app().rows(Rows::Tall).row_ticks().marked_by_keys().leaving(0.0).ticking(ticked)
        });
        match worked.as_deref() {
            Some(Ok(counts)) => {
                let change = |(was, then): (u64, u64)| format!("{} → {}", grouped(was), grouped(then));
                let holds = counts.holds;
                let whole = |count: u64| usize::try_from(count).unwrap_or(usize::MAX);
                // The counts are set anew in each frame, so they are given as they show.
                let spacing = glyphcraft_kit::count!(whole(counts.spacing), "{n} glyph", "{n} glyphs", n = grouped(counts.spacing));
                let spacing = Count::Words(spacing.shown().to_owned());
                let no_spacing = if holds.font { "No spacing in this font" } else { "No spacing in this file" };
                let kerning = own(change(counts.pairs));
                let kerning = glyphcraft_kit::count!(whole(counts.pairs.1), "{change} pair", "{change} pairs", change = kerning);
                let kerning = Count::Words(kerning.shown().to_owned());
                let glyphs = holds.font && (ends(question, "glyphs") || ends(question, "glyphspackage"));
                let no_kerning = if glyphs { "A .glyphs file gives groups only" } else { "No kerning in this file" };
                let rows = [
                    ("spacing", holds.spacing, spacing, no_spacing),
                    ("kerning", holds.kerning, kerning, no_kerning),
                    ("groups", holds.groups, Count::Words(change(counts.groups)), "No groups in this file"),
                ];
                for (id, has, count, why) in rows {
                    if has {
                        list.set_count(id, count);
                    } else if !self.sorted {
                        list.set_lacking(id, why);
                    }
                }
            }
            Some(Err(problem)) if !self.sorted => ["spacing", "kerning", "groups"].iter().for_each(|id| list.set_lacking(id, problem)),
            _ => {}
        }
        let can = worked.as_deref().map_or(self.sorted && self.can, Result::is_ok);
        if (can, worked.is_some() || self.sorted) != (self.can, self.sorted) {
            (self.can, self.sorted) = (can, worked.is_some() || self.sorted);
            // The buttons were asked for before.
            ui.ctx().request_repaint();
        }
        list.show(ui, Fill::default());
        let spacing = self.ticked("spacing");
        ui.add_space(gap::xs());
        form::row(ui, "Spacing from", |ui| {
            let off: &[usize] = if spacing { &[] } else { &[0, 1, 2, 3] };
            let names = FROM.map(|(name, _, _)| name);
            let icons = FROM.map(|(_, _, icon)| icon);
            if let Some(from) = way::as_it_is(|| Tabs::new("Spacing from", &names, self.from).icons(&icons).off(off).show(ui)) {
                self.from = from;
                ui.ctx().request_repaint();
            }
        });
        form::row(ui, "Glyphs", |ui| {
            let off: &[usize] = if question.names.is_empty() { &[1] } else { &[] };
            if let Some(only) = Tabs::new("Glyphs", &["All", "Selection"], usize::from(self.only)).fitted().off(off).show(ui) {
                self.only = only == 1;
                ui.ctx().request_repaint();
            }
        });
        if let Some(Err(problem)) = worked.as_deref() {
            form::warn(ui, problem);
        }
    }

    fn room(&self) -> Room {
        Room::Wide(420.0)
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Import" || self.can && self.list.as_ref().is_some_and(|list| !list.ticked().is_empty())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if let Some(question) = question(cx).filter(|_| button == "Import") {
            let params = self.params(question, self.ticked("spacing"), self.ticked("kerning"), self.ticked("groups"));
            cx.work(move |session, _, _| match session.execute(COMMAND, &params) {
                Ok(reply) => Some(told(&reply)),
                Err(e) => Some(plain(&e)),
            });
        }
        cx.desk(|_, stand| stand.question = None);
        true
    }
}

/// What came in, and what was left out.
fn told(reply: &Value) -> String {
    let part = |of: &str, key: &str| reply.get(of).and_then(|part| part.get(key));
    let count = |value: Option<&Value>| value.and_then(|value| value.as_u64().or_else(|| u64::try_from(value.as_array()?.len()).ok()));
    let mut came = Vec::new();
    came.extend(count(part("metrics", "glyphs")).map(|n| format!("spacing of {n} {}", noun(n, "glyph", "glyphs"))));
    came.extend(count(part("kerning", "pairs")).map(|n| format!("{n} {}", noun(n, "kerning pair", "kerning pairs"))));
    came.extend(count(part("groups", "glyphs")).map(|n| format!("groups of {n} {}", noun(n, "glyph", "glyphs"))));
    let list = came.join(", ");
    let mut said = vec![if came.is_empty() { "Nothing was imported".to_owned() } else { format!("Imported: {list}") }];
    let list = |values: Vec<&str>| {
        let more = values.len().saturating_sub(NAMED);
        let named: Vec<&str> = values.into_iter().take(NAMED).collect();
        if more > 0 { format!("{} and {more} more", named.join(", ")) } else { named.join(", ") }
    };
    let names =
        |of: &str, key: &str| -> Vec<&str> { part(of, key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect() };
    let mut lacking = names("metrics", "unknownGlyphs");
    for other in names("kerning", "unknownGlyphs").into_iter().chain(names("groups", "unknownGlyphs")) {
        if !lacking.contains(&other) {
            lacking.push(other);
        }
    }
    if !lacking.is_empty() {
        said.push(format!("not in this font: {}", list(lacking)));
    }
    let skipped: Vec<&str> =
        part("metrics", "skipped").and_then(Value::as_array).into_iter().flatten().filter_map(|skipped| skipped.get("glyph")?.as_str()).collect();
    if !skipped.is_empty() {
        said.push(format!("left as they were: {}", list(skipped)));
    }
    let loose = names("metrics", "unaligned");
    if !loose.is_empty() {
        said.push(format!("no longer placed automatically: {}", list(loose)));
    }
    said.join("; ")
}
