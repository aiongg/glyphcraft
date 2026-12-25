//! The files the code includes: their rows in the left pane, and the text of the chosen one in the code editor.
//!
//! The window shows them and does not change them ([`EDITS_FILES`]): one changes a file in another program, and it is read
//! again when one comes back. What the document has for a file (`font.features.setIncluded`) shows in place of its text on
//! disk. The rest of this holds where the window takes typing in files.
//!
//! A text one changes stays with the document until it is written (`glyphcraft_engine::include_files`), so the letters
//! follow it at once and saving asks (`app/file_questions.rs`). What is typed and not in the document yet is kept by
//! `app/typed.rs`; a text the document refused shows here with the reason, also when its file is gone, until it is taken or
//! thrown away.

use std::path::PathBuf;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::DocState;
use glyphcraft_engine::features::glyph_refs::{Kind, text, tokenize};
use glyphcraft_engine::include_files::{self, File, IncludeTexts};
use glyphcraft_model::Features;

use super::arrange::Act;
use super::code::{PROBLEM, PROBLEMS, problem_lines};
use super::list::under;
use super::rules::paragraph;
use super::{FeaturesPlace, FeaturesWords};
use crate::app::models::Stamp;
use crate::app::models::font_features::{DiagnosticModel, EntryPane};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::app::typed::{FileText, file_key};
use crate::app::{GlyphCraftApp, Msg, ViewMsg};
use crate::panels::font_info::code_editor::{self, ReadOnly, Room};
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, Button, Row, RowTurn};
use crate::places::kit::{self, Icon, Way, lay_line, say, way};
use crate::places::tokens::{Look, bold, font, part};

craft::ui::words! {
    /// The words of the included files.
    pub struct FileWords {
        files: "glyphcraftFeatureFiles.files" = "Files";
        /// What the signs at a file say.
        changed: "glyphcraftFeatureFiles.changed" = "not written";
        conflict: "glyphcraftFeatureFiles.conflict" = "changed on disk";
        locked: "glyphcraftFeatureFiles.locked" = "read only";
        unread: "glyphcraftFeatureFiles.unread" = "not read";
        unkept: "glyphcraftFeatureFiles.unkept" = "not kept";
        /// The sign of a file whose code has an error.
        wrong: "glyphcraftFeatureFiles.wrong" = "Error in the code";
        /// Throws away a text that can't be kept.
        discard: "glyphcraftFeatureFiles.discard" = "Discard";
    }
}

/// Whether the window takes typing in included files. Off, their text can be read, selected and copied. What the document
/// already has for a file shows and is saved either way. Before it is turned on, such a text has to be kept with who typed it
/// (`file_access::Reader`): the person's save would write a request's text into a file the request may not reach.
pub const EDITS_FILES: bool = false;

/// What the section of the files is called where the window keeps folded ones.
pub const FILES: &str = "features.files";

/// A file, and its text as the code editor takes it.
pub struct Listed {
    pub file: File,
    pane: EntryPane,
    /// The code does not include it any more: it is listed for what is typed in it.
    gone: bool,
    /// A text typed in it was refused.
    unkept: bool,
    /// The window takes typing in files.
    edits: bool,
}

impl Listed {
    fn new(file: File, gone: bool) -> Listed {
        Listed { pane: pane(&file), file, gone, unkept: false, edits: false }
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
    /// How often the files were read: what was made of them before is old when it changes.
    pub reads: u64,
    /// When the problems in the files were looked up.
    stamp: Option<Stamp>,
    /// The name of the file whose text shows.
    pub open: Option<String>,
    /// The bytes of its text that are marked.
    mark: Option<(usize, usize)>,
}

impl Included {
    /// Follows the document, and the disk when one comes back to the window. A file with a typed text stays in the list.
    pub fn follow(&mut self, app: &mut GlyphCraftApp) {
        let returns = |i: &egui::InputState| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)));
        let (focused, returned) = app.window.as_ref().map_or((true, false), |ctx| ctx.input(|i| (i.focused, returns(i))));
        let back = focused && (!std::mem::replace(&mut self.focused, focused) || returned);
        let Some(doc) = app.session.active() else {
            *self = Included { reads: self.reads, ..Included::default() };
            return;
        };
        if self.read.as_ref().is_some_and(|read| read.document != doc.id) {
            *self = Included { focused, reads: self.reads, ..Included::default() };
        }
        let texts = &mut app.view.typed_files;
        let over = self.list.iter().any(|l| l.gone && !texts.holds(doc.id, &l.file.name));
        if back || over || !self.read.as_ref().is_some_and(|read| read.holds(doc)) {
            self.read = Some(Read::of(doc));
            self.reads = self.reads.wrapping_add(1);
            let files = include_files::files(&app.session).unwrap_or_default();
            let was = self.open_code();
            let shut: Vec<String> = self.list.iter().filter(|l| l.file.refusal().is_some()).map(|l| l.file.name.clone()).collect();
            self.list = files.into_iter().map(|file| Listed::new(file, false)).collect();
            for name in texts.files(doc.id) {
                if !self.list.iter().any(|l| l.file.name == name) {
                    self.list.push(Listed::new(File::gone(name.clone()), true));
                }
                let refusal = self.list.iter().find(|l| l.file.name == name).and_then(|l| l.file.refusal());
                match refusal {
                    Some(why) => texts.refuse(doc.id, &name, why),
                    None if shut.contains(&name) => texts.retry(doc.id, &name),
                    None => {}
                }
            }
            if self.open_code() != was {
                self.mark = None;
            }
            self.stamp = None;
            if self.open.as_ref().is_some_and(|name| !self.list.iter().any(|l| l.file.name == *name)) {
                self.open = None;
            }
        }
        for listed in &mut self.list {
            listed.unkept = texts.is_refused(doc.id, &listed.file.name);
            listed.edits = texts.edits;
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

/// The text of `file` for the code editor.
fn pane(file: &File) -> EntryPane {
    EntryPane { key: file_key(&file.name), code: file.code.to_string(), automatic: file.locked.is_some(), ..EntryPane::default() }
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

/// The signs at a file: what is to be known before one changes it. `unkept`: a text typed in it was refused. `edits`: the
/// window takes typing in files, so one that can't be changed is marked.
fn signs<'a>(file: &File, unkept: bool, edits: bool, words: &'a FileWords, look: &Look) -> Vec<(Icon, &'a str, Color32)> {
    let mut out = Vec::new();
    if unkept {
        out.push((Icon::Warning, words.unkept.as_str(), look.bad));
    }
    if file.unread.is_some() {
        out.push((Icon::Warning, words.unread.as_str(), look.warn));
    } else if edits && file.locked.is_some() {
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

/// `name` with what the signs of its file say.
fn said(name: &str, signs: &[(Icon, &str, Color32)]) -> String {
    std::iter::once(name).chain(signs.iter().map(|sign| sign.1)).collect::<Vec<_>>().join(", ")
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

    /// Shows no file any more. The document gets what was typed.
    pub(super) fn leave_file(&mut self, cx: &mut PlaceCx<'_>) {
        self.included.mark = None;
        self.included.open = None;
        let slot = cx.slot;
        cx.old_window().view.typed_files.leave(slot);
    }

    /// The section of the included files, when the code includes some the search leaves. Returns whether it has a row.
    pub(super) fn file_group(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, acts: &mut Vec<Act>) -> bool {
        let found: Vec<&Listed> = self.included.list.iter().filter(|l| self.pane.finds(&[l.file.name.as_str()])).collect();
        if found.is_empty() {
            return false;
        }
        let words = Env::of(ui).words::<FileWords>();
        under(ui, cx, (FILES, words.files.as_str()), None, (self.pane.searching(), false), |ui, _| {
            panel::list(ui, |ui| {
                for listed in found {
                    self.file_row(ui, listed, &words, acts);
                }
            });
        });
        true
    }

    /// The row of a file: its name with what is to be known of it, and its folder.
    fn file_row(&self, ui: &mut Ui, listed: &Listed, words: &FileWords, acts: &mut Vec<Act>) {
        let look = Look::of(ui);
        let file = &listed.file;
        let signs = signs(file, listed.unkept, listed.edits, words, look);
        let (folder, base) = parted(&file.name);
        let name = said(base, &signs);
        let mut row = Row::new(("included", &file.name), &name).quiet(folder).on(self.included.open.as_ref() == Some(&file.name));
        if let Some((icon, says, colour)) = signs.first() {
            row = row.sign(*icon, *colour, says);
        } else if listed.pane.compiled && listed.pane.diagnostics.iter().any(|d| d.error) {
            row = row.sign(Icon::Fault, look.bad, words.wrong.as_str());
        }
        if matches!(row.show(ui).1, Some(RowTurn::Press(_) | RowTurn::Open)) {
            acts.push(Act::File(file.name.clone()));
        }
    }

    /// The text of the open file in `room` under its name in `head`, with what is wrong with it below. `false` while none
    /// is open.
    pub(super) fn file_text(&mut self, ui: &mut Ui, (head, room): (Rect, Rect), cx: &mut PlaceCx<'_>, words: &FeaturesWords) -> bool {
        let Included { read, list, open, mark, .. } = &mut self.included;
        let Some(document) = read.as_ref().map(|read| read.document) else { return false };
        let Some(listed) = open.as_ref().and_then(|name| list.iter_mut().find(|l| l.file.name == *name)) else { return false };
        let file_words = Env::of(ui).words::<FileWords>();
        let look = Look::of(ui);
        let file = &listed.file;
        let inside = Rect::from_min_max(pos2(room.left() + part::L, head.bottom()), pos2(room.right() - part::L, room.bottom()));
        let (way, y, t) = (Way::of(head), head.center().y, Tongue::of(ui));
        let anchor = way.anchor(Align2::LEFT_CENTER);
        let (folder, base) = parted(&file.name);
        let mut x = way.rect(say(ui, way.pos(pos2(inside.left(), y)), anchor, base, bold(part::TITLE), look.text)).right() + part::M;
        if !folder.is_empty() {
            x = way.rect(say(ui, way.pos(pos2(x, y)), anchor, folder, font(part::TEXT), look.quiet)).right() + part::M;
        }
        let slot = cx.slot;
        let texts = &cx.old_window().view.typed_files;
        let typed = texts.get(slot, document, &file.name);
        let refusal = typed.and_then(FileText::refusal).map(str::to_string);
        let edits = texts.edits;
        for (icon, says, colour) in signs(file, refusal.is_some(), edits, &file_words, look) {
            let at = Rect::from_min_size(pos2(x + part::M, y), vec2(kit::mark_width(ui, says), 0.0));
            kit::mark(ui, way.rect(at).left_center(), icon, says, colour);
            x = at.right();
        }
        ui.painter().hline(head.x_range(), head.bottom() - 0.5, look.rule());
        let mut below = Rect::from_min_max(pos2(inside.left(), inside.top() + part::M), inside.max);
        let pane = &mut listed.pane;
        pane.base = typed.map(|typed| typed.base().to_string());
        pane.draft = typed.and_then(FileText::draft).map(str::to_string);
        pane.automatic = !edits || file.locked.is_some();
        (pane.document, pane.thrown) = (document, texts.thrown);
        let known = pane.compiled && typed.is_none();
        if let Some(why) = &refusal {
            let row = Rect::from_min_max(below.min, pos2(below.right(), below.top() + part::field()));
            let button = Button::new(file_words.discard.as_str());
            let at = Rect::from_min_max(pos2(row.right() - button.width(ui), row.top()), row.max);
            let line = Rect::from_min_max(row.left_center(), pos2(at.left() - part::M, row.center().y));
            let why = plain_text::refusal(&t, why, None);
            lay_line(ui, way.rect(line).left_center(), &why, font(part::TEXT), look.bad, line.width());
            let discards = button.show(ui, way.rect(at)).clicked();
            if discards {
                cx.old_window().view.typed_files.throw(document, &file.name);
                ui.ctx().request_repaint();
                return true;
            }
            below.min.y = row.bottom() + part::M;
        } else if let Some(why) = &file.unread {
            let why = plain_text::refusal(&t, why, None);
            kit::part(ui, below, "why a file is not read", Layout::top_down(egui::Align::Min), |ui| paragraph(ui, &why, look.warn));
            return true;
        }

        // Those of the text before one typed say nothing about the text now.
        let problems: Vec<&DiagnosticModel> = pane.diagnostics.iter().filter(|_| known).take(PROBLEMS).collect();
        let under = problems.len() as f32 * PROBLEM;
        let editor = Rect::from_min_max(below.min, pos2(below.right(), (below.bottom() - under).max(below.top() + 40.0)));
        // Code is written from the left in every language.
        let out = way::as_it_is(|| {
            kit::part(ui, editor, "code of a file", Layout::top_down(egui::Align::Min), |ui| {
                let because = if edits { ReadOnly::Locked } else { ReadOnly::Files };
                let room = Room { top: ui.cursor().min.y, height: editor.height(), under: 0.0, mark: *mark, because };
                code_editor::view(ui, pane, room)
            })
        });
        problem_lines(ui, &problems, editor.left_bottom(), editor.width(), words);
        for msg in out.sent {
            let texts = &mut cx.old_window().view.typed_files;
            match msg {
                Msg::View(ViewMsg::FeatureDraft(typed)) if typed.code == typed.was => texts.untyped(slot, document, &file.name),
                Msg::View(ViewMsg::FeatureDraft(typed)) => {
                    texts.typed(slot, document, file, (typed.was, typed.code), false);
                    *mark = None;
                }
                Msg::View(ViewMsg::FeatureLeft(typed)) => {
                    texts.typed(slot, document, file, (typed.was, typed.code), true);
                    // The document takes it before the next frame.
                    ui.ctx().request_repaint();
                }
                // Names to complete, the find bar and previews of names are those of entries.
                _ => {}
            }
        }
        true
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_place_a_file_opens_a_feature_is_found_past_comments_and_mentions() {
        let code = "# feature liga {\nfeature aalt { feature liga; } aalt;\nfeature liga useExtension { sub f i by f_i; } liga;";
        let (start, end) = opening(code, "liga").unwrap();
        assert_eq!((code.get(start..end), code.get(end..end + 13)), (Some("feature liga"), Some(" useExtension")));
        assert_eq!(opening(code, "smcp"), None);
        assert_eq!((parted("features/liga.fea"), parted("liga.fea")), (("features/", "liga.fea"), ("", "liga.fea")));
    }
}
