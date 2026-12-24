//! The files the code includes: their rows in the left pane, and the text of the chosen one in the code editor.
//!
//! A text one changes stays with the document until it is written (`glyphcraft_engine::include_files`), so the letters
//! follow it at once and saving asks (`app/file_questions.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::DocState;
use glyphcraft_engine::features::glyph_refs::{Kind, text, tokenize};
use glyphcraft_engine::include_files::{self, File, IncludeTexts};
use glyphcraft_model::Features;
use serde_json::json;

use super::arrange::Act;
use super::code::{HEAD, PROBLEM, PROBLEMS, problem_lines};
use super::list::{Head, LOW};
use super::rules::paragraph;
use super::{FeaturesPlace, FeaturesWords, SIDE};
use crate::app::models::Stamp;
use crate::app::models::font_features::{DiagnosticModel, EntryPane};
use crate::app::{GlyphCraftApp, Msg, ViewMsg};
use crate::panels::font_info::code_editor::{self, Room};
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon, lay_line, press_on, say};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

craft::ui::words! {
    /// The words of the included files.
    pub struct FileWords {
        files: "glyphcraftFeatureFiles.files" = "Files";
        /// What the signs at a file say.
        changed: "glyphcraftFeatureFiles.changed" = "not written";
        conflict: "glyphcraftFeatureFiles.conflict" = "changed on disk";
        locked: "glyphcraftFeatureFiles.locked" = "read only";
        unread: "glyphcraftFeatureFiles.unread" = "not read";
    }
}

/// What the group is called where the folded ones are kept.
pub const FILES: &str = "files";

/// A file, and its text as the code editor takes it.
pub struct Listed {
    pub file: File,
    pane: EntryPane,
}

/// A text as it is typed in a file, and not given to the file's document yet ([`ViewState::typed_files`]).
///
/// [`ViewState::typed_files`]: crate::app::ViewState::typed_files
pub struct Typed {
    document: u64,
    file: String,
    code: String,
    /// The version of the text it began from.
    version: String,
}

impl Typed {
    /// Gives the text to its document, which need not be the one that shows.
    fn command(&self) -> CommandRef {
        let params = json!({ "document": self.document, "include": self.file, "code": self.code, "version": self.version });
        CommandRef::with_params("font.features.setIncluded", params)
    }
}

/// Takes the texts typed for the documents `of` says yes to: the commands that keep them. One of a closed document is gone.
fn take_typed(app: &mut GlyphCraftApp, of: impl Fn(u64) -> bool) -> Vec<CommandRef> {
    if app.view.typed_files.is_empty() {
        return Vec::new();
    }
    let (taken, left): (Vec<_>, Vec<_>) = std::mem::take(&mut app.view.typed_files).into_iter().partition(|(_, typed)| of(typed.document));
    app.view.typed_files = left.into_iter().collect();
    let open = |id: u64| app.session.documents().iter().any(|doc| doc.id == id);
    taken.iter().filter(|(_, typed)| open(typed.document)).map(|(_, typed)| typed.command()).collect()
}

/// Gives the documents what is typed in their included files, before a person's save or close looks at them.
pub(crate) fn keep_typed(app: &mut GlyphCraftApp) {
    for command in take_typed(app, |_| true) {
        if let Err(error) = app.apply_msg(GlyphCraftApp::route(command)) {
            app.status_failed = true;
            app.status = error;
        }
    }
}

/// What the list was read from.
struct Read {
    document: u64,
    features: Arc<Features>,
    path: Option<PathBuf>,
    changed: IncludeTexts,
}

impl Read {
    fn of(doc: &DocState) -> Read {
        Read { document: doc.id, features: Arc::clone(&doc.font.features), path: doc.path.clone(), changed: doc.changed_includes().clone() }
    }

    fn holds(&self, doc: &DocState) -> bool {
        let same = self.document == doc.id && Arc::ptr_eq(&self.features, &doc.font.features);
        same && self.path == doc.path && self.changed == *doc.changed_includes()
    }
}

/// The included files, and the one whose text shows.
#[derive(Default)]
pub struct Included {
    read: Option<Read>,
    /// The window had the keyboard at the last look: other programs change files while it has not.
    focused: bool,
    pub list: Vec<Listed>,
    /// When the problems in the files were looked up.
    stamp: Option<Stamp>,
    /// The name of the file whose text shows.
    pub open: Option<String>,
    /// The bytes of its text that are marked.
    mark: Option<(usize, usize)>,
}

impl Included {
    /// Follows the document, and the disk when one comes back to the window. What was typed for another document goes to
    /// that one.
    pub fn follow(&mut self, app: &mut GlyphCraftApp) {
        let shows = app.session.active().map(|doc| doc.id);
        let left = take_typed(app, |id| Some(id) != shows);
        app.sent.extend(left.into_iter().map(GlyphCraftApp::route));
        let focused = app.window.as_ref().is_none_or(|ctx| ctx.input(|i| i.focused));
        let back = focused && !std::mem::replace(&mut self.focused, focused);
        let Some(doc) = app.session.active() else {
            *self = Included::default();
            return;
        };
        if self.read.as_ref().is_some_and(|read| read.document != doc.id) {
            *self = Included { focused, ..Included::default() };
        }
        if back || !self.read.as_ref().is_some_and(|read| read.holds(doc)) {
            self.read = Some(Read::of(doc));
            let files = include_files::files(&app.session).unwrap_or_default();
            let was = self.open_code();
            self.list = files.into_iter().map(|file| Listed { pane: pane(&file), file }).collect();
            if self.open_code() != was {
                self.mark = None;
            }
            self.stamp = None;
            if self.open.as_ref().is_some_and(|name| !self.list.iter().any(|l| l.file.name == *name)) {
                self.open = None;
            }
            let id = doc.id;
            app.view.typed_files.retain(|_, typed| typed.document != id || self.list.iter().any(|l| l.file.name == typed.file));
        }
        let stamp = Stamp::of(&app.session, 0);
        if self.stamp != Some(stamp) {
            self.stamp = Some(stamp);
            for listed in &mut self.list {
                let (found, compiled) = include_files::problems(&app.session, &listed.file);
                listed.pane.compiled = compiled;
                listed.pane.diagnostics = found
                    .into_iter()
                    .map(|p| DiagnosticModel { error: p.error, message: p.message, line: p.line as u64, range: Some(p.range), ..Default::default() })
                    .collect();
            }
        }
    }

    fn open_code(&self) -> Option<Arc<str>> {
        let name = self.open.as_ref()?;
        self.list.iter().find(|l| l.file.name == *name).map(|l| Arc::clone(&l.file.code))
    }

    /// The file that opens the feature `tag`, and the bytes of its text that do.
    pub fn holding(&self, tag: &str) -> Option<(String, (usize, usize))> {
        self.list.iter().find_map(|l| Some((l.file.name.clone(), opening(&l.file.code, tag)?)))
    }
}

/// The text of `file` for the code editor. The key only tells it from other texts: no entry has that place.
fn pane(file: &File) -> EntryPane {
    EntryPane {
        key: EntryKey { kind: EntryKind::Prefix, name: file.name.clone(), index: usize::MAX },
        code: file.code.to_string(),
        automatic: file.locked.is_some(),
        ..EntryPane::default()
    }
}

/// The bytes of `code` with which it opens the feature `tag`: the keyword and the tag.
fn opening(code: &str, tag: &str) -> Option<(usize, usize)> {
    let toks = tokenize(code);
    toks.iter().enumerate().filter(|(_, tok)| tok.kind == Kind::Word && text(code, tok) == "feature").find_map(|(at, tok)| {
        let next = |by: usize| toks.get(at + by);
        let opens = |by: usize| next(by).is_some_and(|t| t.kind == Kind::Punct(b'{'));
        let named = next(1).filter(|t| text(code, t) == tag)?;
        let extension = next(2).is_some_and(|t| text(code, t) == "useExtension");
        (opens(2) || extension && opens(3)).then_some((tok.start, named.end))
    })
}

/// The folder of a file's name with the slash after it, and the rest.
fn parted(name: &str) -> (&str, &str) {
    name.rfind('/').and_then(|at| name.split_at_checked(at + 1)).unwrap_or(("", name))
}

/// The signs at a file: what is to be known before one changes it.
fn signs<'a>(file: &File, words: &'a FileWords, look: &Look) -> Vec<(Icon, &'a str, Color32)> {
    let mut out = Vec::new();
    if file.unread.is_some() {
        out.push((Icon::Warning, words.unread.as_str(), look.warn));
    } else if file.locked.is_some() {
        out.push((Icon::Lock, words.locked.as_str(), look.quiet));
    }
    if file.conflict {
        out.push((Icon::Warning, words.conflict.as_str(), look.warn));
    }
    if file.changed {
        out.push((Icon::Save, words.changed.as_str(), look.quiet));
    }
    out
}

/// The name of `file` with what its signs say.
fn said(file: &File, signs: &[(Icon, &str, Color32)]) -> String {
    std::iter::once(file.name.as_str()).chain(signs.iter().map(|sign| sign.1)).collect::<Vec<_>>().join(", ")
}

impl FeaturesPlace {
    /// Whether what shows is no entry of the font: a feature that stands elsewhere, or a file.
    pub(super) fn elsewhere(&self) -> bool {
        self.files.chosen.is_some() || self.included.open.is_some()
    }

    /// Shows the text of the included file `name`, with `mark` marked in it.
    pub(super) fn open_file(&mut self, name: String, mark: Option<(usize, usize)>, cx: &mut PlaceCx<'_>) {
        self.leave_file(cx);
        self.files.chosen = None;
        self.rules.cancel();
        self.rules.chosen = None;
        self.included.open = Some(name);
        self.included.mark = mark;
    }

    /// Shows no file any more. What was typed is kept.
    pub(super) fn leave_file(&mut self, cx: &mut PlaceCx<'_>) {
        self.included.mark = None;
        self.included.open = None;
        let slot = cx.slot;
        if let Some(typed) = cx.old_window().view.typed_files.remove(&slot) {
            cx.edit(typed.command());
        }
    }

    /// The group of the included files. Returns whether it has a row.
    pub(super) fn file_group(&self, ui: &mut Ui, acts: &mut Vec<Act>) -> bool {
        let found: Vec<&Listed> = self.included.list.iter().filter(|l| self.pane.finds(&[l.file.name.as_str()])).collect();
        if found.is_empty() {
            return false;
        }
        let words = Env::of(ui).words::<FileWords>();
        self.head(ui, &Head { id: FILES, title: words.files.as_str(), count: self.included.list.len(), plus: None, due: None }, acts);
        if self.pane.open(FILES) {
            for listed in found {
                self.file_row(ui, listed, &words, acts);
            }
        }
        true
    }

    fn file_row(&self, ui: &mut Ui, listed: &Listed, words: &FileWords, acts: &mut Vec<Act>) {
        let rect = ui.allocate_space(vec2(ui.available_width(), size::row(LOW))).1;
        if !ui.is_rect_visible(rect) {
            return;
        }
        let look = Look::of(ui);
        let file = &listed.file;
        let signs = signs(file, words, look);
        let name = said(file, &signs);
        let on = self.included.open.as_ref() == Some(&file.name);
        let response = press_on(ui, rect, ui.scope_id().with(("included", &file.name)), &name, true, on);
        if on || response.hovered() {
            ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
        }
        kit::controls::focus_ring(ui, &response, rect, look);
        let (left, y) = (rect.left() + gap::S, rect.center().y);
        let mut right = rect.right() - gap::S;
        for (icon, _, colour) in &signs {
            right -= size::icon();
            kit::mark(ui, pos2(right, y), *icon, "", *colour);
            right -= gap::XS;
        }
        let colour = if listed.pane.compiled && listed.pane.diagnostics.iter().any(|d| d.error) {
            look.bad
        } else if on {
            look.hold
        } else {
            look.text
        };
        let (folder, base) = parted(&file.name);
        let room = (right - left).max(0.0);
        let wide = kit::lay(ui.painter(), base, font(size::TEXT), colour).size().x.min(room);
        lay_line(ui, pos2(left, y), base, font(size::TEXT), colour, wide + 1.0);
        let folder_at = left + wide + gap::S;
        if right > folder_at {
            lay_line(ui, pos2(folder_at, y), folder, font(size::SMALL), look.quiet, right - folder_at);
        }
        if response.on_hover_text(name).clicked() {
            acts.push(Act::File(file.name.clone()));
        }
    }

    /// The text of the open file, with what is wrong with it below. `false` while none is open.
    pub(super) fn file_text(&mut self, ui: &mut Ui, room: Rect, cx: &mut PlaceCx<'_>, words: &FeaturesWords) -> bool {
        let Included { read, list, open, mark, .. } = &mut self.included;
        let Some(document) = read.as_ref().map(|read| read.document) else { return false };
        let Some(listed) = open.as_ref().and_then(|name| list.iter_mut().find(|l| l.file.name == *name)) else { return false };
        let file_words = Env::of(ui).words::<FileWords>();
        let look = Look::of(ui);
        let file = &listed.file;
        let inside = Rect::from_min_max(pos2(room.left() + SIDE, room.top()), pos2(room.right() - SIDE, room.bottom() - gap::M));
        let y = inside.top() + HEAD / 2.0;
        let (folder, base) = parted(&file.name);
        let mut x = say(ui, pos2(inside.left(), y), Align2::LEFT_CENTER, base, bold(size::TITLE), look.text).right() + gap::S;
        if !folder.is_empty() {
            x = say(ui, pos2(x, y), Align2::LEFT_CENTER, folder, font(size::SMALL), look.quiet).right() + gap::S;
        }
        for (icon, says, colour) in signs(file, &file_words, look) {
            x = kit::mark(ui, pos2(x + gap::S, y), icon, says, colour).right();
        }
        let below = Rect::from_min_max(pos2(inside.left(), inside.top() + HEAD), inside.max);
        if let Some(why) = &file.unread {
            kit::part(ui, below, "why a file is not read", Layout::top_down(egui::Align::Min), |ui| paragraph(ui, why, look.warn));
            return true;
        }

        let pane = &mut listed.pane;
        let slot = cx.slot;
        pane.draft = cx.old_window().view.typed_files.get(&slot).map(|typed| typed.code.clone());
        // Those of the text before one typed say nothing about the text now.
        let known = pane.compiled && pane.draft.is_none();
        let problems: Vec<&DiagnosticModel> = pane.diagnostics.iter().filter(|_| known).take(PROBLEMS).collect();
        let under = problems.len() as f32 * PROBLEM;
        let editor = Rect::from_min_max(below.min, pos2(below.right(), (below.bottom() - under).max(below.top() + 40.0)));
        let out = kit::part(ui, editor, "code of a file", Layout::top_down(egui::Align::Min), |ui| {
            let room = Room { top: ui.cursor().min.y, height: editor.height(), under: 0.0, mark: *mark, locked: file.locked.is_some() };
            code_editor::view(ui, pane, room)
        });
        problem_lines(ui, &problems, editor.left_bottom(), editor.width(), words);
        // It goes on from the text the last one began from, unless the document has that one by now.
        let next = |code: String, before: Option<Typed>| {
            let version = before.filter(|typed| typed.code != *file.code).map_or_else(|| file.version(), |typed| typed.version);
            Typed { document, file: file.name.clone(), code, version }
        };
        for msg in out.sent {
            let typed_files = &mut cx.old_window().view.typed_files;
            match msg {
                Msg::View(ViewMsg::FeatureDraft(Some(typed))) => {
                    let typed = next(typed.code, typed_files.remove(&slot));
                    typed_files.insert(slot, typed);
                    *mark = None;
                }
                Msg::View(ViewMsg::FeatureDraft(None)) => drop(typed_files.remove(&slot)),
                Msg::Run(command) if command.id == "font.features.setCode" => {
                    if let Some(code) = command.params.get("code").and_then(serde_json::Value::as_str) {
                        let typed = next(code.to_string(), typed_files.remove(&slot));
                        cx.edit(typed.command());
                    }
                }
                // Names to complete, the find bar and previews of names are those of entries.
                _ => {}
            }
        }
        true
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn the_place_a_file_opens_a_feature_is_found_past_comments_and_mentions() {
        let code = "# feature liga {\nfeature aalt { feature liga; } aalt;\nfeature liga useExtension { sub f i by f_i; } liga;";
        let (start, end) = opening(code, "liga").unwrap();
        assert_eq!((&code[start..end], &code[end..end + 13]), ("feature liga", " useExtension"));
        assert_eq!(opening(code, "smcp"), None);
        assert_eq!((parted("features/liga.fea"), parted("liga.fea")), (("features/", "liga.fea"), ("", "liga.fea")));
    }
}
