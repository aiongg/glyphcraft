//! What stands in the questions the shell asks by itself: 23.5.6 What Would Be Lost, 23.5.9 Revert and 23.5.12 File Changed
//! Outside. The shell has their buttons and does what they say.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::controls::check;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::{Asked, Cx, Label, Ui, Value, json, ours, own, sentence, t};
use glyphcraft_widgets::blocks::{Drawn, GlyphStrip, Has, Sign, SignedRow, sides, signed_rows_told};
use glyphcraft_widgets::unsaved::{Unsaved, sign, unsaved};

/// The room of the list of what would be lost, before it scrolls.
const LOSSES: usize = 7;
/// The most glyphs named under the pointer.
const NAMED: usize = 12;

/// Makes what stands in the question `about`.
pub fn asked(about: &Value) -> Box<dyn Asked> {
    match about.get("kind").and_then(Value::as_str) {
        Some("losses") => Box::new(Losses::of(about)),
        Some("changed") => Box::new(Changed::of(about)),
        _ => Box::new(Revert),
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

struct Losses {
    rows: Vec<SignedRow>,
    /// The first of what is lost, or the engine's own words and the first glyphs, for the pointer.
    told: Vec<String>,
    /// Whether smart components can be drawn as shapes.
    offers_shapes: bool,
    shapes: bool,
}

/// A few words for what the engine names in a sentence, and whether all of it is lost.
fn short(what: &str) -> (String, Has) {
    const KEPT: &str = ", kept in the glyph lib";
    if let Some((kind, _)) = what.split_once(KEPT) {
        return (capital(kind), Has::Partly);
    }
    let words = [
        ("keys read from that format", "Other app data"),
        ("shapes read from that format", "Unknown shapes"),
        ("data only the UFO", "UFO data"),
        ("bitmap strikes", "Bitmap strikes"),
        ("files of the designspace", "Other UFO files"),
        ("files beside the glyphs", "Other files"),
        ("font information", "Font info"),
        ("layers", "Layers"),
        ("written under their own names", "Production names"),
        ("newer format version", "Newer data"),
        ("images among the shapes", "Image order"),
        ("corners, caps", "Corners and caps"),
        ("off-curve nodes", "Stray nodes"),
        ("names of which", "Names"),
        ("values the version", "Some values"),
        ("scaled components", "Stroke scaling"),
        ("color", "Colors"),
    ];
    let found = words.iter().find(|(part, _)| what.contains(part)).map_or_else(|| first_words(what), |(_, words)| (*words).to_owned());
    let partly = what.contains("only in part") || what.contains("images among the shapes");
    (found, if partly { Has::Partly } else { Has::No })
}

fn capital(words: &str) -> String {
    let mut rest = words.chars();
    rest.next().map_or_else(String::new, |first| first.to_uppercase().chain(rest).collect())
}

/// What an item of the font information is, in the words of the app: `instance `Bold`: user data` is user data.
fn kind(item: &str) -> String {
    let words = [
        ("control characters", "Control characters"),
        ("user data", "User data"),
        ("color layer mapping", "Color layers"),
        ("parameter `", "Parameters"),
        ("property `", "Names"),
        ("alignment zones", "Alignment zones"),
        ("stem", "Stems"),
        ("guide", "Guides"),
        ("axis `", "Axes"),
        ("axis subsets", "Variable fonts"),
        ("metric", "Metrics"),
        ("visibility", "Master visibility"),
        ("icon", "Master icons"),
        ("italic angle", "Italic angle"),
        ("settings", "Font settings"),
        ("default master", "Default master"),
        ("instance `", "Instances"),
        ("master `", "Masters"),
    ];
    words.iter().find(|(part, _)| item.contains(part)).map_or_else(|| first_words(item), |(_, words)| (*words).to_owned())
}

/// The engine's own words up to the first explanation.
fn first_words(words: &str) -> String {
    let words = words.strip_prefix("the font's ").or_else(|| words.strip_prefix("the ")).unwrap_or(words);
    let end = [": ", " (", ", ", "; ", " which ", " that "].iter().filter_map(|sign| words.find(sign)).min().unwrap_or(words.len());
    capital(words.get(..end).unwrap_or(words))
}

/// `lines` for the pointer, the first few and how many more.
fn named_lines(lines: &[&str]) -> String {
    let mut out: Vec<String> = lines.iter().take(NAMED).map(|line| sentence(line)).collect();
    out.extend(lines.len().checked_sub(NAMED).filter(|more| *more > 0).map(|more| format!("+{more}")));
    out.join("\n")
}

impl Losses {
    fn of(about: &Value) -> Losses {
        let mut rows = Vec::new();
        let mut told = Vec::new();
        for loss in list(about, "losses") {
            let what = text(loss, "what");
            let items: Vec<&str> = list(loss, "items").iter().filter_map(Value::as_str).collect();
            // Font information of many kinds comes as one loss: each kind is a row.
            if !items.is_empty() && (what.contains("can't hold") || what.starts_with("font information")) {
                let mut kinds: Vec<(String, Vec<&str>)> = Vec::new();
                for item in items {
                    let kind = kind(item);
                    match kinds.iter_mut().find(|(other, _)| *other == kind) {
                        Some((_, items)) => items.push(item),
                        None => kinds.push((kind, vec![item])),
                    }
                }
                for (words, items) in kinds {
                    rows.push(SignedRow { has: Has::No, words, note: items.len().to_string() });
                    told.push(named_lines(&items));
                }
                continue;
            }
            let (words, has) = short(what);
            let glyphs: Vec<&str> = list(loss, "glyphs").iter().filter_map(Value::as_str).collect();
            let all = loss.get("glyphCount").and_then(Value::as_u64).unwrap_or(glyphs.len() as u64);
            let count = if glyphs.is_empty() { loss.get("entries").and_then(Value::as_u64).unwrap_or_default() } else { all };
            let named = glyphs.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
            rows.push(SignedRow { has, words, note: count.to_string() });
            told.push(match all.saturating_sub(NAMED as u64) {
                _ if glyphs.is_empty() && items.is_empty() => sentence(what),
                _ if glyphs.is_empty() => named_lines(&items),
                0 => format!("{}\n{named}", sentence(what)),
                more => format!("{}\n{named} +{more}", sentence(what)),
            });
        }
        let offers_shapes = about.get("smartComponents").and_then(Value::as_u64).unwrap_or(0) > 0;
        Losses { rows, told, offers_shapes, shapes: false }
    }
}

impl Asked for Losses {
    fn show(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        signed_rows_told(ui, &self.rows, &self.told, LOSSES as f32 * glyphcraft_kit::size::glyph_row());
        if self.offers_shapes
            && let Some(on) = check(ui, "Smart components as shapes", self.shapes)
        {
            self.shapes = on;
        }
    }

    fn ticked(&self) -> bool {
        self.shapes
    }
}

/// The glyphs that go back.
struct Revert;

impl Asked for Revert {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        let Unsaved { glyphs, parts } = unsaved(doc);
        let parts = listed(&parts);
        if glyphs.is_empty() {
            GlyphStrip::new(&[]).empty(own(&parts)).show_large(ui, None);
        } else if parts.is_empty() {
            GlyphStrip::new(&glyphs).show_large(ui, Drawn::of(cx));
        } else {
            sides(ui, &[own(&parts)], |ui, _| GlyphStrip::new(&glyphs).show_large(ui, Drawn::of(cx)));
        }
    }
}

/// What was changed here beside what was changed in the file.
struct Changed {
    path: String,
    modified: bool,
    /// The names of the glyphs the file has changed.
    names: Vec<String>,
    parts: Vec<String>,
    /// The file as it is now, for the drawings of its glyphs.
    disk: Rc<RefCell<Option<(Session, Letters)>>>,
    read: bool,
}

impl Changed {
    fn of(about: &Value) -> Changed {
        let report = about.get("report").unwrap_or(&Value::Null);
        let names = list(report, "glyphs").iter().map(|glyph| text(glyph, "glyph").to_owned()).collect();
        let parts = list(report, "parts").iter().map(|part| match text(part, "part") {
            "info" => "Font info".to_owned(),
            "glyphOrder" => "Glyph order".to_owned(),
            "bitmapStrikes" => "Bitmaps".to_owned(),
            part => capital(part),
        });
        Changed {
            path: text(about, "path").to_owned(),
            modified: about.get("modified").and_then(Value::as_bool) == Some(true),
            names,
            parts: parts.collect(),
            disk: Rc::default(),
            read: false,
        }
    }

    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if std::mem::replace(&mut self.read, true) {
            return;
        }
        let (path, disk) = (self.path.clone(), Rc::clone(&self.disk));
        cx.work(move |session, _, _| {
            let mut copy = Session::from(session.without_documents());
            // A file that can't be read leaves the glyphs as they are drawn here.
            if copy.execute("file.open", &json!({ "path": path })).is_ok() {
                *disk.borrow_mut() = Some((copy, Letters::default()));
            }
            None
        });
        ui.ctx().request_repaint();
    }

    /// The glyphs of the file, black where it has them; `words`, as they show, where there are none.
    fn on_disk(&self, ui: &mut Ui, cx: &Cx<'_>, words: &str) {
        let disk = self.disk.borrow();
        let copy = disk.as_ref().and_then(|(copy, letters)| Some((copy.documents().first()?, letters)));
        let here = cx.master().and_then(|id| cx.font()?.masters.iter().find(|master| master.id == id));
        let drawn = copy.and_then(|(doc, letters)| {
            let same = doc.font.masters.iter().find(|master| here.is_some_and(|here| here.name == master.name));
            let master = same.or_else(|| doc.font.masters.first())?;
            Some(Drawn { letters, doc, master: &master.id })
        });
        let signs: Vec<Sign> = self
            .names
            .iter()
            .filter_map(|name| match (copy, cx.font()) {
                (Some((doc, _)), _) => Some(sign(&doc.font, name, doc.font.glyph(name).is_some())),
                (None, Some(font)) => Some(sign(font, name, true)),
                (None, None) => None,
            })
            .collect();
        GlyphStrip::new(&signs).empty(own(words)).show_large(ui, drawn.or_else(|| Drawn::of(cx)));
    }
}

/// The parts of a font one after the other, in the language of the window.
fn listed<S: AsRef<str>>(parts: &[S]) -> String {
    parts.iter().map(|part| ours(part.as_ref()).shown().to_owned()).collect::<Vec<_>>().join(", ")
}

/// `side`, and what has changed there beside glyphs.
fn headed<S: AsRef<str>>(side: &'static str, parts: &[S], glyphs: bool) -> Label<'static> {
    match glyphs && !parts.is_empty() {
        true => own(format!("{} · {}", t(side), listed(parts))),
        false => side.into(),
    }
}

impl Asked for Changed {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.read(ui, cx);
        let mine = cx.doc().filter(|_| self.modified).map(unsaved);
        let theirs_words = listed(&self.parts);
        let theirs = headed("On disk", &self.parts, !self.names.is_empty());
        let Some(mine) = mine else {
            sides(ui, &[theirs], |ui, _| self.on_disk(ui, cx, &theirs_words));
            return;
        };
        let mine_words = listed(&mine.parts);
        let names = [headed("Yours", &mine.parts, !mine.glyphs.is_empty()), theirs];
        sides(ui, &names, |ui, at| match at {
            0 => GlyphStrip::new(&mine.glyphs).empty(own(&mine_words)).show_large(ui, Drawn::of(cx)),
            _ => self.on_disk(ui, cx, &theirs_words),
        });
    }
}
