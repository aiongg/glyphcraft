//! The External Changes dialog's state and command (`dialog.externalChanges`).
//!
//! `shell::disk_watch` says that another program changed a document's files; its line, the question at a save and the
//! File menu lead here. For the open documents together the dialog asks first: Review, Reject All or Update All; for one
//! document it reviews at once. The review lists the selected font's changed items grouped by layer, each ticked; Accept
//! Selected takes the ticked items as one undo step, Reject All keeps the document as it is. Activating an item
//! (double-click, Enter) shows its glyph's stored text: the file's lines marked as additions, the document's as
//! removals.
//!
//! Nothing is reloaded without asking, whether or not the document has unsaved edits. Every action runs
//! `file.reviewExternalChanges`, which never lists what only the document changed. Take In of the line takes every
//! change at once, but opens the list when the document changed the same things. The dialog itself is
//! `dialogs::external_changes`.

use std::borrow::Cow;
use std::collections::BTreeSet;

use craft::i18n::fmt;
use glyphcraft_engine::cmd::external_changes::changed_on_disk;
use glyphcraft_engine::doc_ref;
use serde_json::{Value, json};

use super::commands::UiCommand;
use crate::app::GlyphCraftApp;
use crate::app::notices::{Told, counted};
use crate::app::tongue::Tongue;

/// The engine command every action runs.
const REVIEW: &str = "file.reviewExternalChanges";
/// Most lines of a glyph's text the dialog shows.
pub const MAX_TEXT_ROWS: usize = 5_000;
/// Most items one font lists.
pub const MAX_ITEMS: usize = 10_000;

craft::ui::words! {
    /// What Take In says after it ran, and the marks of the listed changes.
    pub struct ExternalChangesNoticeWords {
        /// `{title}` is the document's.
        nothing: template "glyphcraftExternalChanges.nothing" = "{title}: the file holds what the font holds";
        taken: count "glyphcraftExternalChanges.taken" = "{title}: {n} change taken in" | "{title}: {n} changes taken in";
        /// After `taken` and a comma.
        locked: count "glyphcraftExternalChanges.lockedStay" = "{n} locked glyph stays as it was" | "{n} locked glyphs stay as they were";
        /// The changes in the layer (master) `{name}`.
        layer: template "glyphcraftExternalChanges.layer" = "Layer {name}";
        /// A changed glyph or part of the font, and in `{marks}` what else is to know about it, with commas.
        marked: template "glyphcraftExternalChanges.marked" = "{name} ({marks})";
    }
}

/// Before the name of a layer in the heading of its changes.
const LAYER: &str = "Layer ";

/// The heading `title` of the list ([`Line::Header`]) in the language of `t`. The name of a layer stays.
pub fn heading_drawn(t: &Tongue, title: &str) -> String {
    match title.strip_prefix(LAYER) {
        Some(name) => t.words::<ExternalChangesNoticeWords>().layer.fill(&[("name", name)]),
        None => t.name(title).into_owned(),
    }
}

pub const COMMAND: UiCommand = UiCommand {
    id: "dialog.externalChanges",
    label: "Review External Changes…",
    menu: &["File"],
    shortcut: None,
    params: "{font?: index|title|path|reference, action?: \"review\" | \"updateAll\" | \"takeIn\" | \"rejectAll\" | \"acceptSelected\" | \"showText\" | \"selectFont\" | \"tick\" | \"close\", glyph?: name, index?: number, keys?: [item key], on?: bool} without action: show the External Changes dialog for the open documents whose files changed on disk (else the active document), or the list of changed items of the open document font; refused when nothing changed. The actions answer the dialog as its buttons do: review lists the changed items, updateAll takes every change of every listed font, takeIn takes every change of document font without the dialog, or shows its list when unsaved edits changed the same things, rejectAll keeps the documents as they are, close leaves the dialog without an answer, acceptSelected takes the ticked items of the selected font, showText shows the stored text of glyph, selectFont shows the items of the listed font at index, tick ticks (on, the default) or unticks the items with these keys",
};

/// The dialog's state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalChanges {
    pub open: bool,
    /// Past the first question: the item list shows.
    pub reviewing: bool,
    /// The fonts the dialog is about, with their reports.
    pub fonts: Vec<ChangedFont>,
    /// The font whose items show (its position in `fonts`).
    pub selected: usize,
    /// The selected font's items, grouped.
    pub lines: Vec<Line>,
    /// Keys of the items the person unticked; everything else is accepted.
    pub unticked: BTreeSet<String>,
    /// The glyph whose stored text shows, and its lines as (op, text).
    pub text: Option<(String, Vec<(String, String)>)>,
    /// The last action's error.
    pub note: Option<String>,
    /// Moves with every change, so the dialog knows to show it again.
    pub revision: u64,
}

/// An open document whose files changed, with what `file.reviewExternalChanges` reported.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangedFont {
    /// The document's id; its position can change while the dialog is open.
    pub doc: u64,
    pub title: String,
    pub modified: bool,
    pub report: Value,
}

/// One line of the item list.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Header(String),
    Item(Item),
}

/// One reviewable change.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub key: String,
    pub label: String,
    /// What `accept` names for it.
    pub accept: Value,
    pub glyph: Option<String>,
}

impl Item {
    /// `label` in the language of `t`: `A (added, locked)`. The name of a glyph, which has no space in it, stays.
    pub fn drawn(&self, t: &Tongue) -> String {
        let (name, marks) = match self.label.split_once(" (") {
            Some((name, marks)) => (name, marks.strip_suffix(')')),
            None => (self.label.as_str(), None),
        };
        let name = if self.glyph.is_some() { Cow::Borrowed(name) } else { t.name(name) };
        let Some(marks) = marks else { return name.into_owned() };
        let marks: Vec<Cow<'_, str>> = marks.split(", ").map(|mark| t.name(mark)).collect();
        t.words::<ExternalChangesNoticeWords>().marked.fill(&[("name", &name), ("marks", &marks.join(", "))])
    }
}

/// Reviews each of `docs` and opens the dialog for those whose files changed something the document does not have.
/// A file that was only touched refreshes its stamp in the review and is not listed. Returns how many fonts the dialog
/// lists; the error of a review counts when there is nothing else to show.
fn open_for(app: &mut GlyphCraftApp, docs: &[u64]) -> Result<usize, String> {
    let mut found = Vec::new();
    let mut failed = None;
    for &doc in docs {
        match review(app, doc, json!({})) {
            Ok(report) if report.get("changed").and_then(Value::as_bool) == Some(true) => found.push(ChangedFont {
                doc,
                title: report.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),
                modified: report.get("modified").and_then(Value::as_bool).unwrap_or(false),
                report,
            }),
            Ok(_) => {}
            Err(e) => {
                failed.get_or_insert(e);
            }
        }
    }
    if found.is_empty() {
        return failed.map_or(Ok(0), Err);
    }
    let st = &mut app.view.extensions.external;
    list(st, found, if let [one] = docs { Some(*one) } else { None });
    st.open = true;
    Ok(st.fonts.len())
}

/// Lists `found` too. The document `asked` for shows, else the one that showed; while that is the same one, what the person
/// left out stays left out.
fn list(st: &mut ExternalChanges, found: Vec<ChangedFont>, asked: Option<u64>) {
    let shown = st.fonts.get(st.selected).map(|f| f.doc);
    for font in found {
        match st.fonts.iter_mut().find(|f| f.doc == font.doc) {
            Some(there) => *there = font,
            None => st.fonts.push(font),
        }
    }
    let place = |doc: u64| st.fonts.iter().position(|f| f.doc == doc);
    let selected = asked.and_then(place).or_else(|| shown.and_then(place)).unwrap_or(0);
    let same = st.fonts.get(selected).map(|f| f.doc) == shown;
    st.selected = selected;
    let unticked = std::mem::take(&mut st.unticked);
    refresh_lines(st);
    if same {
        st.unticked = unticked;
    }
}

/// Runs `file.reviewExternalChanges` on the document with this id.
fn review(app: &mut GlyphCraftApp, doc: u64, mut params: Value) -> Result<Value, String> {
    app.session.position_of(doc).ok_or("the document was closed")?;
    if let Some(o) = params.as_object_mut() {
        o.insert("font".into(), json!(doc_ref::of(doc)));
    }
    app.session.execute(REVIEW, &params).map_err(|e| e.to_string())
}

fn index(params: &Value, key: &str) -> Result<Option<usize>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().and_then(|n| usize::try_from(n).ok()).map(Some).ok_or_else(|| format!("`{key}` is a position from 0")),
    }
}

/// Runs one `dialog.externalChanges` request.
pub fn run(app: &mut GlyphCraftApp, params: &Value) -> Result<(), String> {
    let mut listed: Vec<u64> = app.view.extensions.external.fonts.iter().map(|f| f.doc).collect();
    let action = params.get("action").and_then(Value::as_str);
    let taken_in = if action == Some("takeIn") { document(app, params).ok() } else { None };
    let result = act(app, params);
    let st = &mut app.view.extensions.external;
    match &result {
        Err(e) => st.note = Some(crate::app::plain_text::without_command(e).into_owned()),
        Ok(()) => listed.extend(taken_in),
    }
    // What left the list was dealt with and is not told any more, also when another font failed. Closed without an
    // answer, the line that led here stays.
    if action != Some("close")
        && let Some(watch) = &mut app.disk_watch
    {
        listed.iter().filter(|doc| st.fonts.iter().all(|f| f.doc != **doc)).for_each(|doc| watch.done(*doc));
    }
    st.revision = st.revision.wrapping_add(1);
    result
}

/// The id of the document `font` names.
fn document(app: &GlyphCraftApp, params: &Value) -> Result<u64, String> {
    let font = params.get("font").filter(|v| !v.is_null()).ok_or("`font` is missing")?;
    doc_ref::find(&app.session, font).map_err(|e| format!("`font`: {e}"))
}

/// Whether the document changed something its file changed too, as the review `report` says.
fn conflicts(report: &Value) -> bool {
    let marked = |v: &Value| v.get("conflict").and_then(Value::as_bool) == Some(true);
    ["glyphs", "parts"].iter().filter_map(|key| report.get(*key).and_then(Value::as_array)).flatten().any(marked)
}

/// Takes every change of document `doc`'s files, or shows the list when unsaved edits would be lost by it.
fn take_in(app: &mut GlyphCraftApp, doc: u64) -> Result<(), String> {
    let modified = app.session.documents().iter().any(|d| d.id == doc && d.modified());
    if modified && conflicts(&review(app, doc, json!({}))?) {
        open_for(app, &[doc])?;
        app.view.extensions.external.reviewing = true;
        return Ok(());
    }
    let reply = review(app, doc, json!({ "accept": "all" }))?;
    let count = |key: &str| reply.get(key).and_then(Value::as_u64).unwrap_or(0);
    let title = reply.get("title").and_then(Value::as_str).unwrap_or_default();
    let locked = reply.get("skipped").and_then(Value::as_array).map_or(0, Vec::len);
    let taken = usize::try_from(count("accepted")).unwrap_or(usize::MAX);
    let told = Told::of(&app.tongue, |t| {
        let words = t.words::<ExternalChangesNoticeWords>();
        if taken == 0 && locked == 0 {
            return Some(words.nothing.fill(&[("title", title)]));
        }
        let said = fmt(&counted(t, &words.taken, taken), &[("title", title)]);
        Some(if locked == 0 { said } else { format!("{said}, {}", counted(t, &words.locked, locked)) })
    });
    if let Some(told) = told {
        app.notify(told);
    }
    Ok(())
}

fn act(app: &mut GlyphCraftApp, params: &Value) -> Result<(), String> {
    let action = params.get("action").and_then(Value::as_str);
    match action {
        None => {
            let named = params.get("font").is_some_and(|v| !v.is_null());
            let docs: Vec<u64> = match named {
                true => vec![document(app, params)?],
                false => {
                    let changed: Vec<u64> = changed_on_disk(&app.session).iter().map(|c| c.doc).collect();
                    if changed.is_empty() { app.session.active().filter(|d| d.path.is_some()).map(|d| d.id).into_iter().collect() } else { changed }
                }
            };
            if open_for(app, &docs)? == 0 {
                return Err("no open document changed on disk since it was read or saved".into());
            }
            app.view.extensions.external.reviewing = named;
        }
        Some("review") => app.view.extensions.external.reviewing = true,
        Some("rejectAll" | "close") => close(&mut app.view.extensions.external),
        Some("takeIn") => {
            let doc = document(app, params)?;
            take_in(app, doc)?;
        }
        Some("updateAll") => {
            let fonts: Vec<u64> = app.view.extensions.external.fonts.iter().map(|f| f.doc).collect();
            let mut failed = None;
            for doc in fonts {
                if let Err(e) = take_listed(app, doc, json!("all")) {
                    failed.get_or_insert(e);
                }
            }
            if let Some(e) = failed {
                return Err(e);
            }
        }
        Some("acceptSelected") => {
            let st = &app.view.extensions.external;
            let doc = st.fonts.get(st.selected).map(|f| f.doc).ok_or("no font is selected")?;
            let accept: Vec<Value> = st
                .lines
                .iter()
                .filter_map(|l| match l {
                    Line::Item(item) if !st.unticked.contains(&item.key) => Some(item.accept.clone()),
                    _ => None,
                })
                .collect();
            take_listed(app, doc, json!(accept))?;
        }
        Some("showText") => {
            let glyph = params.get("glyph").and_then(Value::as_str).ok_or("showText needs `glyph`")?.to_string();
            let st = &app.view.extensions.external;
            let doc = st.fonts.get(st.selected).map(|f| f.doc).ok_or("no font is selected")?;
            let report = review(app, doc, json!({ "glyph": glyph }))?;
            let lines: Vec<(String, String)> = report
                .get("text")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .take(MAX_TEXT_ROWS)
                .map(|l| {
                    let field = |k: &str| l.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
                    (field("op"), field("text"))
                })
                .collect();
            app.view.extensions.external.text = Some((glyph, lines));
        }
        Some("selectFont") => {
            let at = index(params, "index")?.ok_or("selectFont needs `index`")?;
            let st = &mut app.view.extensions.external;
            if at >= st.fonts.len() {
                return Err(format!("the dialog lists no font {at}"));
            }
            st.selected = at;
            refresh_lines(st);
        }
        Some("tick") => {
            let on = params.get("on").and_then(Value::as_bool).unwrap_or(true);
            let keys = params.get("keys").and_then(Value::as_array).ok_or("tick needs `keys`")?;
            let st = &mut app.view.extensions.external;
            for key in keys.iter().filter_map(Value::as_str).take(MAX_ITEMS) {
                if on {
                    st.unticked.remove(key);
                } else {
                    st.unticked.insert(key.to_string());
                }
            }
        }
        Some(other) => return Err(format!("unknown action `{other}`")),
    }
    app.view.extensions.external.note = None;
    Ok(())
}

/// Takes the changes `accept` names into the listed document `doc`, which then leaves the list. A document closed since
/// it was listed leaves it too: nothing can be taken into it.
fn take_listed(app: &mut GlyphCraftApp, doc: u64, accept: Value) -> Result<(), String> {
    let open = app.session.documents().iter().any(|d| d.id == doc);
    if open {
        review(app, doc, json!({ "accept": accept }))?;
    }
    let st = &mut app.view.extensions.external;
    st.fonts.retain(|f| f.doc != doc);
    if st.fonts.is_empty() {
        close(st);
    } else {
        st.selected = 0;
        refresh_lines(st);
    }
    Ok(())
}

/// Closes the dialog.
fn close(st: &mut ExternalChanges) {
    *st = ExternalChanges { revision: st.revision, ..Default::default() };
}

/// Rebuilds the item list of the selected font. Every item starts ticked.
fn refresh_lines(st: &mut ExternalChanges) {
    st.unticked.clear();
    st.text = None;
    st.lines = st.fonts.get(st.selected).map(|f| lines(&f.report)).unwrap_or_default();
}

/// The items of a report: a section per layer, then the glyphs' own data, added and removed glyphs, and the
/// font-level parts.
pub fn lines(report: &Value) -> Vec<Line> {
    let mut sections: Vec<(String, Vec<Item>)> = Vec::new();
    let mut count = 0usize;
    let mut add = |section: String, item: Item| {
        if count >= MAX_ITEMS {
            return;
        }
        count += 1;
        match sections.iter_mut().find(|(s, _)| *s == section) {
            Some((_, items)) => items.push(item),
            None => sections.push((section, vec![item])),
        }
    };
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let flag = |v: &Value, k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
    let list = |v: &Value, k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut glyph_data = Vec::new();
    let mut whole = Vec::new();
    for g in list(report, "glyphs").iter().take(MAX_ITEMS) {
        let name = s(g, "glyph");
        let mut mark = String::new();
        if flag(g, "conflict") {
            mark.push_str(", also changed here");
        }
        if flag(g, "locked") {
            mark.push_str(", locked");
        }
        let change = s(g, "change");
        if change != "changed" {
            let label = format!("{name} ({change}{mark})");
            whole.push(Item { key: format!("g:{name}"), label, accept: json!({ "glyph": name }), glyph: Some(name.clone()) });
            continue;
        }
        let suffix = if mark.is_empty() { String::new() } else { format!(" ({})", mark.trim_start_matches(", ")) };
        if flag(g, "attributes") {
            glyph_data.push(Item {
                key: format!("a:{name}"),
                label: format!("{name}{suffix}"),
                accept: json!({ "glyph": name, "attributes": true }),
                glyph: Some(name.clone()),
            });
        }
        for l in list(g, "layers").iter().take(MAX_ITEMS) {
            let (id, layer_change) = (s(l, "layer"), s(l, "change"));
            let label = if layer_change == "changed" { format!("{name}{suffix}") } else { format!("{name} (layer {layer_change}{mark})") };
            add(
                format!("{LAYER}{}", s(l, "name")),
                Item { key: format!("l:{id}:{name}"), label, accept: json!({ "glyph": name, "layer": id }), glyph: Some(name.clone()) },
            );
        }
    }
    for item in glyph_data {
        add("Glyph data".into(), item);
    }
    for item in whole {
        add("Glyphs added or removed".into(), item);
    }
    for p in list(report, "parts").iter().take(MAX_ITEMS) {
        let part = s(p, "part");
        let conflict = if flag(p, "conflict") { " (also changed here)" } else { "" };
        add(
            "Font data".into(),
            Item { key: format!("p:{part}"), label: format!("{}{conflict}", part_label(&part)), accept: json!({ "part": part }), glyph: None },
        );
    }
    sections.into_iter().flat_map(|(title, items)| std::iter::once(Line::Header(title)).chain(items.into_iter().map(Line::Item))).collect()
}

fn part_label(part: &str) -> &str {
    match part {
        "info" => "Font info",
        "axes" => "Axes",
        "masters" => "Masters and metrics",
        "instances" => "Instances",
        "kerning" => "Kerning",
        "features" => "Features",
        "groups" => "Groups",
        "glyphOrder" => "Glyph order",
        "other" => "Other font data",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;

    use super::*;
    use crate::app::Msg;

    fn shell(app: &mut GlyphCraftApp, params: Value) -> Result<Value, String> {
        app.run_now(Msg::Shell(CommandRef::with_params(COMMAND.id, params)), false)
    }

    fn keys(app: &GlyphCraftApp) -> Vec<String> {
        app.view.extensions.external.lines.iter().filter_map(|l| if let Line::Item(i) = l { Some(i.key.clone()) } else { None }).collect()
    }

    #[test]
    fn the_font_asked_for_shows_and_one_that_goes_on_showing_keeps_its_ticks() {
        let font = |doc: u64| ChangedFont { doc, title: String::new(), modified: false, report: json!({}) };
        for (listed, selected, found, asked, shows, keeps) in [
            (&[0_u64; 0][..], 0, &[7][..], None, 7, false),
            // Another font is asked for.
            (&[1, 2], 0, &[3], Some(3), 3, false),
            (&[1, 2], 0, &[2], Some(2), 2, false),
            // The one that shows is read again, by itself and with the others.
            (&[1, 2], 0, &[1], Some(1), 1, true),
            (&[1, 2, 3], 1, &[1, 2, 3], None, 2, true),
        ] {
            let fonts = listed.iter().map(|doc| font(*doc)).collect();
            let mut st = ExternalChanges { fonts, selected, unticked: ["g:A".to_string()].into(), ..ExternalChanges::default() };
            list(&mut st, found.iter().map(|doc| font(*doc)).collect(), asked);
            let what = format!("{listed:?}, {found:?} found");
            assert_eq!((st.fonts[st.selected].doc, st.unticked.contains("g:A")), (shows, keeps), "{what}");
            assert_eq!(st.fonts.iter().filter(|f| f.doc == shows).count(), 1, "{what}");
        }
    }

    #[test]
    fn a_file_changed_on_disk_is_listed_and_the_ticked_items_are_accepted() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-next-external-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Test.glyphspackage");
        let mut app = GlyphCraftApp::with_edit_tab(Session::new(), Arc::new(Host::builder(crate::app::APP).build()));
        app.run_now(Msg::run("file.new", json!({})), false).unwrap();
        app.run_now(Msg::run("file.saveAs", json!({ "path": path })), false).unwrap();
        assert!(shell(&mut app, json!({})).is_err(), "nothing changed yet");
        let mut other = Session::new();
        other.execute("file.open", &json!({ "path": path })).unwrap();
        other.execute("spacing.setWidth", &json!({ "glyphs": ["A", "B"], "value": 1234 })).unwrap();
        other.execute("glyph.newGlyph", &json!({ "name": "A.alt" })).unwrap();
        other.execute("file.save", &json!({})).unwrap();

        shell(&mut app, json!({})).unwrap();
        let st = &app.view.extensions.external;
        assert!(st.open && !st.reviewing);
        let listed = keys(&app);
        assert!(listed.iter().any(|k| k.starts_with("l:") && k.ends_with(":A")), "{listed:?}");
        assert!(listed.iter().any(|k| k == "g:A.alt"), "{listed:?}");
        shell(&mut app, json!({ "action": "close" })).unwrap();
        assert!(!app.view.extensions.external.open);

        shell(&mut app, json!({})).unwrap();
        shell(&mut app, json!({ "action": "review" })).unwrap();
        let untick: Vec<String> = keys(&app).into_iter().filter(|k| !k.ends_with(":A")).collect();
        shell(&mut app, json!({ "action": "tick", "on": false, "keys": untick })).unwrap();
        shell(&mut app, json!({ "action": "acceptSelected" })).unwrap();
        assert!(!app.view.extensions.external.open);
        let font = app.session.font().unwrap();
        let width = |name: &str| font.glyphs.get(name).unwrap().layers.first().unwrap().width;
        assert_eq!(width("A"), 1234.0);
        assert_ne!(width("B"), 1234.0);
        assert!(font.glyphs.get("A.alt").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_all_keeps_listed_only_the_open_fonts_it_could_not_read() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-next-update-all-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paths = [dir.join("A.glyphs"), dir.join("B.glyphs")];
        let mut app = GlyphCraftApp::with_edit_tab(Session::new(), Arc::new(Host::builder(crate::app::APP).build()));
        for path in &paths {
            app.run_now(Msg::run("file.new", json!({})), false).unwrap();
            app.run_now(Msg::run("file.saveAs", json!({ "path": path })), false).unwrap();
            let mut other = Session::new();
            other.execute("file.open", &json!({ "path": path })).unwrap();
            other.execute("spacing.setWidth", &json!({ "glyphs": ["A"], "value": 1234 })).unwrap();
            other.execute("file.save", &json!({})).unwrap();
        }
        shell(&mut app, json!({})).unwrap();
        let listed = |app: &GlyphCraftApp| app.view.extensions.external.fonts.iter().map(|f| f.doc).collect::<Vec<_>>();
        let docs = listed(&app);
        assert_eq!(docs.len(), 2);

        std::fs::write(&paths[0], "not a font").unwrap();
        assert!(shell(&mut app, json!({ "action": "updateAll" })).is_err());
        assert_eq!(listed(&app), [docs[0]], "the font that was taken in left the list");

        app.run_now(Msg::run("document.activate", json!({ "index": 0 })), false).unwrap();
        app.run_now(Msg::run("file.close", json!({ "discard": true })), false).unwrap();
        shell(&mut app, json!({ "action": "acceptSelected" })).unwrap();
        assert!(!app.view.extensions.external.open, "a closed font is not left listed");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
