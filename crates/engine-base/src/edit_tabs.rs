//! The Edit View tabs of each document: which tab shows, the master each tab draws in, the layers it shows single
//! glyphs in, the side it edits and its preview settings. The commands are `cmd/tabs.rs` and `cmd/tab_previews.rs`; the
//! positions, closing and reopening are [`TabSet`]'s.
//!
//! A tab's id is also the id of its text session ([`crate::text_session`]), written as a number: the `editView.*`
//! commands work on the tab's text, and on the showing tab's when they name none. A closed tab keeps its text with it.
//!
//! A window keeps its tabs itself, and the strip of its session stays empty. For a command on the tab that shows it hands
//! that one over ([`Session::lend_tab`]); any other command that asks for it is refused (`Session::shown_tab`).
//!
//! The strip is a document extension ([`crate::slots`]): a failing command rolls it back with its document, undo leaves
//! it alone, and closing the document drops it. Nothing here is written to a file. When an edit, undo or redo renames or
//! removes glyphs, the tabs follow ([`follow_glyphs`]). A picked layer or master that is gone is found when it is read:
//! the glyph then shows its layer of the picked layer's master, and the tab the font's first master.

use std::collections::BTreeMap;

use glyphcraft_model::{Font, Glyph, Layer, LayerSide, Master};
use glyphcraft_textlayout::Item;

use crate::prelude::SessionTextExt;
use crate::tabs::{TabError, TabSet};
use crate::text_session::{Fates, TextSession};
use crate::{DocState, EngineError, Result, Session};

/// The commands that change the tab strip alone; none can be an interaction's preview.
pub(crate) const TAB_COMMANDS: &[&str] = &[
    "fontView.show",
    "view.newTab",
    "view.editSelectedGlyphs",
    "view.showTab",
    "view.showNextTab",
    "view.showPreviousTab",
    "view.closeTab",
    "view.closeOtherTabs",
    "view.reopenLastClosedTab",
    "view.selectMaster",
    "layers.select",
    "path.editBackground",
    "image.editMask",
    "url.show",
    "preview.setInstance",
    "preview.showAllInstances",
    "preview.invert",
    "preview.flip",
    "preview.setBlur",
    "preview.alwaysCenterActiveGlyph",
    "preview.setOffset",
];

/// What a preview draws its line in.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Shows {
    /// The tab's current master.
    #[default]
    Master,
    /// A static instance, by the name or `#index` that finds it.
    Instance(String),
    /// A location: internal coordinates by axis tag.
    Location(BTreeMap<String, f64>),
    /// The edited glyph once for each static instance whose eye is on.
    All,
}

/// How one preview draws.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewSettings {
    pub shows: Shows,
    /// Light on dark.
    pub invert: bool,
    /// Upside down.
    pub flip: bool,
    /// The blur in pixels.
    pub blur: f64,
    /// How far the line is shifted sideways, in screen points.
    pub offset: f64,
    /// The edited glyph stays in the middle.
    pub always_center: bool,
}

impl Default for PreviewSettings {
    fn default() -> Self {
        PreviewSettings { shows: Shows::Master, invert: false, flip: false, blur: 0.0, offset: 0.0, always_center: true }
    }
}

/// The two previews a tab has settings for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preview {
    /// The Preview Area under the edit view.
    #[default]
    Area,
    /// The Preview Panel.
    Panel,
}

/// A layer picked for one glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    layer: String,
    /// The master the layer belongs to, shown in its place when the layer is gone.
    home: String,
}

/// The state of one Edit View tab, besides its text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditTab {
    /// The master the tab draws in; `None`, or one the font lacks: the first.
    master: Option<String>,
    /// The glyphs shown in another layer than theirs of the current master.
    layers: BTreeMap<String, Picked>,
    /// The side of the layers the tab edits.
    pub side: LayerSide,
    pub area: PreviewSettings,
    pub panel: PreviewSettings,
    /// The tab's text while the tab is closed.
    text: Option<TextSession>,
}

impl EditTab {
    /// A window's tab, which draws in `master`, and each glyph that `layers` names in the layer after it, whose master comes
    /// last.
    pub fn of_window(master: Option<String>, layers: impl IntoIterator<Item = (String, String, String)>) -> Self {
        let layers = layers.into_iter().map(|(glyph, layer, home)| (glyph, Picked { layer, home })).collect();
        EditTab { master, layers, ..EditTab::default() }
    }

    /// A tab that draws in `master`.
    fn in_master(master: Option<String>) -> Self {
        EditTab { master, ..EditTab::default() }
    }

    pub fn preview(&self, which: Preview) -> &PreviewSettings {
        match which {
            Preview::Area => &self.area,
            Preview::Panel => &self.panel,
        }
    }

    pub fn preview_mut(&mut self, which: Preview) -> &mut PreviewSettings {
        match which {
            Preview::Area => &mut self.area,
            Preview::Panel => &mut self.panel,
        }
    }

    /// The master the tab draws in: the picked one, else the font's first.
    pub fn current_master<'f>(&self, font: &'f Font) -> Option<&'f Master> {
        current_master(font, self.master.as_deref())
    }

    /// The layer the tab shows `glyph` in: the one picked for it (its master's layer when that is gone), else its layer
    /// of the current master.
    pub fn shown_layer<'g>(&self, font: &Font, glyph: &'g Glyph) -> Option<&'g Layer> {
        if let Some(picked) = self.layers.get(&glyph.name) {
            let layer = glyph.layers.iter().find(|l| l.id == picked.layer).or_else(|| glyph.layer(&picked.home));
            if layer.is_some() {
                return layer;
            }
        }
        glyph.layer(&self.current_master(font)?.id)
    }

    /// The layer each glyph with a picked one is shown in, by glyph name.
    pub fn picked_layers<'f>(&self, font: &'f Font) -> BTreeMap<&'f str, &'f str> {
        let glyphs = self.layers.keys().filter_map(|name| font.glyph(name));
        glyphs.filter_map(|g| Some((g.name.as_str(), self.shown_layer(font, g)?.id.as_str()))).collect()
    }

    /// Shows `glyph` in its layer `layer`.
    pub fn pick_layer(&mut self, glyph: &str, layer: &Layer) {
        self.layers.insert(glyph.to_string(), Picked { layer: layer.id.clone(), home: layer.master.clone() });
    }
}

fn current_master<'f>(font: &'f Font, picked: Option<&str>) -> Option<&'f Master> {
    picked.and_then(|id| font.masters.iter().find(|m| m.id == id)).or_else(|| font.masters.first())
}

/// The tab of a window that a command works on, for as long as it runs ([`Session::lend_tab`]).
struct WindowTab {
    /// The id of its text session.
    id: String,
    view: EditTab,
}

/// The tab strip of one document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DocTabs {
    strip: TabSet<EditTab>,
    /// The tab shown last: Font View draws in its master.
    last: Option<u64>,
    /// The master Font View draws in when the tab shown last is closed.
    master: Option<String>,
}

impl DocTabs {
    pub fn strip(&self) -> &TabSet<EditTab> {
        &self.strip
    }

    /// The showing tab, or while Font View shows, the tab shown last.
    pub fn current(&self) -> Option<u64> {
        self.strip.active().or(self.last).filter(|id| self.strip.index(*id).is_some())
    }

    fn picked_master(&self) -> Option<&str> {
        match self.current().and_then(|id| self.strip.tab(id)) {
            Some(tab) => tab.payload.master.as_deref(),
            None => self.master.as_deref(),
        }
    }

    /// The master the showing tab or Font View draws in.
    pub fn current_master<'f>(&self, font: &'f Font) -> Option<&'f Master> {
        current_master(font, self.picked_master())
    }

    /// Runs `change` on the strip and keeps the tab shown last and Font View's master in step.
    pub fn change<T>(&mut self, change: impl FnOnce(&mut TabSet<EditTab>) -> T) -> T {
        let before = self.picked_master().map(str::to_string);
        let out = change(&mut self.strip);
        if self.strip.active().is_some() {
            self.last = self.strip.active();
        }
        if self.current().is_none() {
            self.last = None;
            self.master = before;
        }
        out
    }

    /// The payload of the tab `id`.
    pub fn tab_mut(&mut self, id: u64) -> Option<&mut EditTab> {
        self.strip.tab_mut(id).map(|t| &mut t.payload)
    }

    /// Draws every glyph in the master `id`: layers picked for single glyphs are dropped.
    pub fn select_master(&mut self, id: &str) {
        match self.current().and_then(|tab| self.strip.tab_mut(tab)) {
            Some(tab) => {
                tab.payload.master = Some(id.to_string());
                tab.payload.layers.clear();
            }
            None => self.master = Some(id.to_string()),
        }
    }
}

/// What a tab edits, by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    pub glyph: String,
    pub layer: Option<String>,
    pub master: String,
    pub side: LayerSide,
}

/// The glyph a tab with `text` edits: the text's current glyph, else its first glyph.
pub fn edited_glyph(text: &TextSession) -> Option<&str> {
    text.text.current_glyph().or_else(|| {
        text.text.items().iter().find_map(|item| match item {
            Item::Glyph { name, .. } => Some(&**name),
            _ => None,
        })
    })
}

/// Brings the tabs of `doc` up to date after glyphs were renamed or removed as `fates` says and the texts followed. The
/// tabs `emptied` names, whose text lost its last glyph, close and are not kept for Reopen Last Closed Tab; a closed tab
/// whose text lost its last glyph is forgotten.
pub(crate) fn follow_glyphs(doc: &mut DocState, fates: &Fates, emptied: &[String]) {
    let Some(mut tabs) = doc.ext::<DocTabs>().cloned() else { return };
    let follow = |tab: &mut EditTab| {
        let layers = std::mem::take(&mut tab.layers);
        tab.layers = layers
            .into_iter()
            .filter_map(|(glyph, picked)| match fates.get(glyph.as_str()) {
                None => Some((glyph, picked)),
                Some(Some(new)) => Some((new.to_string(), picked)),
                Some(None) => None,
            })
            .collect();
    };
    let gone: Vec<u64> = tabs.strip.tabs().iter().map(|t| t.id).filter(|id| emptied.contains(&id.to_string())).collect();
    tabs.change(|strip| {
        for (_, tab) in strip.payloads_mut() {
            follow(tab);
        }
        strip.retain_closed(|tab| {
            follow(tab);
            let Some(next) = tab.text.as_ref().and_then(|text| text.followed(fates)) else { return true };
            let kept = next.has_glyph() || !tab.text.as_ref().is_some_and(TextSession::has_glyph);
            tab.text = Some(next);
            kept
        });
        for id in &gone {
            strip.remove(*id);
        }
    });
    if doc.ext::<DocTabs>() == Some(&tabs) {
        return;
    }
    doc.set_ext(tabs);
    for id in gone {
        crate::text_session::drop_text(doc, &id.to_string());
    }
}

impl Session {
    /// The active document's tab strip; `None` while it has none.
    pub fn edit_tabs(&self) -> Option<&DocTabs> {
        self.active()?.ext::<DocTabs>()
    }

    /// The Edit View tab `tab` of the active document, by its text session's id.
    pub fn edit_tab(&self, tab: &str) -> Option<&EditTab> {
        if let Some(window) = self.window_tab().filter(|window| window.id == tab) {
            return Some(&window.view);
        }
        let id = tab.parse::<u64>().ok().filter(|id| id.to_string() == tab)?;
        self.edit_tabs()?.strip.tab(id).map(|t| &t.payload)
    }

    /// The showing Edit View tab's id; `None` while Font View shows.
    pub fn showing_tab(&self) -> Option<u64> {
        self.edit_tabs()?.strip.active()
    }

    /// Hands the tab that shows in a window over for the command that runs next: `tab` is its id
    /// ([`crate::text_session::WINDOW_TAB`]), `text` its text and `view` how it draws. [`Session::take_back_tab`] ends that.
    pub fn lend_tab(&mut self, tab: &str, text: TextSession, view: EditTab) -> Result<()> {
        self.put_text_session(tab, text)?;
        self.doc_mut()?.set_ext(WindowTab { id: tab.to_string(), view });
        Ok(())
    }

    /// Ends [`Session::lend_tab`]: the text of `tab` as the command left it.
    pub fn take_back_tab(&mut self, tab: &str) -> Option<TextSession> {
        self.doc_mut().ok()?.remove_ext::<WindowTab>();
        self.take_text_session(tab)
    }

    fn window_tab(&self) -> Option<&WindowTab> {
        self.active()?.ext::<WindowTab>()
    }

    /// Whether the tabs that show are a window's, which has handed none over.
    pub fn tabs_are_the_windows(&self) -> bool {
        self.host_steps.is_some() && self.window_tab().is_none()
    }

    /// The tab that shows, by its text session's id, for `command`, whose parameters name none; `None` while none shows.
    /// Refused for a command whose entry does not say that it asks ([`crate::CommandSpec::showing_tab`]), in every host, and
    /// in a window that has not handed its tab over: the strip here says nothing about what shows there. The commands reach
    /// the strip only through this, but for those that a window runs itself (`tests/engine/edit_tabs.rs` has the list).
    pub fn shown_tab(&self, command: &str) -> Result<Option<String>> {
        if crate::find_command(command).is_none_or(|spec| spec.showing_tab.is_none()) {
            return Err(EngineError::Internal(format!(
                "`{command}` works on the tab that shows, and its entry does not say so (`CommandSpec::on_showing_tab`)"
            )));
        }
        if self.tabs_are_the_windows() {
            return Err(EngineError::BadParams {
                command: command.into(),
                message: "its parameters name no tab, and the one that shows is the window's own".into(),
            });
        }
        Ok(match self.window_tab() {
            Some(window) => Some(window.id.clone()),
            None => self.showing_tab().map(|id| id.to_string()),
        })
    }

    /// What the Edit View tab `id` of the active document edits; `None` when its text has no glyph of the font.
    pub fn edited_in(&self, id: u64) -> Option<Edited> {
        let font = self.font().ok()?;
        let tab = &self.edit_tabs()?.strip.tab(id)?.payload;
        let text = self.text_session(&id.to_string())?;
        let glyph = font.glyph(edited_glyph(text)?)?;
        // The edited item's own layer comes before the tab's.
        let own = text.text.edited_index().and_then(|i| text.text.layer(i)).and_then(|own| glyph.layers.iter().find(|l| l.id == own));
        let layer = own.or_else(|| tab.shown_layer(font, glyph));
        // A mask is edited where there is one; any other letter shows its drawing.
        let has = |side: LayerSide| !side.is_mask() || layer.is_some_and(|layer| layer.mask_on(side).is_some());
        let side = if has(tab.side) { tab.side } else { tab.side.of_image() };
        Some(Edited { glyph: glyph.name.clone(), layer: layer.map(|l| l.id.clone()), master: tab.current_master(font)?.id.clone(), side })
    }

    /// Changes the active document's tab strip; nothing is kept when `change` fails.
    pub fn change_tabs<T>(&mut self, change: impl FnOnce(&mut DocTabs) -> Result<T>) -> Result<T> {
        let doc = self.doc_mut()?;
        let mut tabs = doc.ext::<DocTabs>().cloned().unwrap_or_default();
        let out = change(&mut tabs)?;
        doc.set_ext(tabs);
        Ok(out)
    }

    /// Adds a tab with `text` at the end of the active document's strip, in the master the showing tab draws in, and
    /// shows it with `show`. Its id is the whole number after the highest one a tab or a text session had.
    pub fn add_tab(&mut self, text: TextSession, show: bool) -> std::result::Result<u64, String> {
        let texts = self.text_tabs().iter().filter_map(|t| t.parse::<u64>().ok()).max().unwrap_or(0);
        let next = self.edit_tabs().map_or(1, |t| t.strip.next_id());
        let id = next.max(texts.saturating_add(1));
        if self.text_session(&id.to_string()).is_some() {
            return Err("there is no whole number left for a new tab's id".into());
        }
        let master = self.edit_tabs().and_then(DocTabs::picked_master).map(str::to_string);
        self.put_text_session(&id.to_string(), text).map_err(|e| e.to_string())?;
        let added = self.change_tabs(|tabs| {
            Ok(tabs.change(|strip| {
                strip.add(id, EditTab::in_master(master))?;
                if show {
                    strip.show(Some(id));
                }
                Ok::<(), TabError>(())
            }))
        });
        match added.map_err(|e| e.to_string())? {
            Ok(()) => Ok(id),
            Err(e) => {
                self.take_text_session(&id.to_string());
                Err(e.to_string())
            }
        }
    }

    /// Puts the texts of the tabs `closed` away with their tabs, which left the strip for its closed list.
    pub fn park_texts(&mut self, closed: &[u64]) -> Result<()> {
        let texts: Vec<(u64, TextSession)> = closed.iter().filter_map(|id| Some((*id, self.take_text_session(&id.to_string())?))).collect();
        self.change_tabs(|tabs| {
            let mut texts: BTreeMap<u64, TextSession> = texts.into_iter().collect();
            tabs.strip.closed_mut().for_each(|(id, tab)| {
                if let Some(text) = texts.remove(&id) {
                    tab.text = Some(text);
                }
            });
            Ok(())
        })
    }

    /// Gives the reopened tab `id` its text back.
    pub fn unpark_text(&mut self, id: u64) -> Result<()> {
        let text = self.change_tabs(|tabs| Ok(tabs.tab_mut(id).and_then(|tab| tab.text.take())))?;
        self.put_text_session(&id.to_string(), text.unwrap_or_default())
    }
}
