//! The web preview address (`hint.tt.showPreviewAddress`, Show Preview Address… of the TrueType Instructor): where a
//! browser, on this computer or another device of the local network, opens the hinted preview while the dialog is open.
//!
//! Rows: `dialog.ttPreviewAddress`, `hint.tt.showPreviewAddress`.
//!
//! The command builds the font as File › Export writes it, as TrueType, and the page of
//! [`glyphcraft_host::hinting_preview`], which sets the edit view's text at every pixel size. The app's
//! [`PreviewHost`](crate::app::preview_host::PreviewHost) serves both; the desktop app supplies one, the browser build
//! has none and the command is refused there. The dialog shows the address with Copy, who can reach it, Only this
//! computer and Update. Closing it stops the server.

use craft::ui::buttons::Button;
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft::ui::dialog::{Dialog, DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::Ui;
use glyphcraft_host::hinting_preview::{self, Export, Exported, page, summary};
use serde_json::{Map, Value, json};

use crate::app::preview_host::{Scope, Site};
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};
use crate::dialogs::windows;

pub const ID: &str = "hint.tt.showPreviewAddress";

pub const PARAMS: &str = "{close?: bool (true closes the dialog and stops the server), text?: string (the sample text, at most 500 characters; default the edit view's glyphs, by their characters, leaving out glyphs without one), instance?: string (a static instance by name, `#n` for an unnamed one; default the first exported static instance, else the first master), thisComputerOnly?: bool (true serves this computer only; default the local network)} builds the instance as TrueType as File › Export would, starts a web server for a page that sets the text at every pixel size from 8 to 80 in that font, and opens the Preview Address dialog with the page's address. Run again while the dialog is open, it serves the font as it is now at the same address. Desktop app only";

craft::ui::words! {
    /// The words of the Preview Address dialog.
    pub struct PreviewAddressWords {
        title: "glyphcraftPreviewAddress.title" = "Preview Address";
        intro: "glyphcraftPreviewAddress.intro" = "Open this address in a web browser to see the hinted preview:";
        copy: "glyphcraftPreviewAddress.copy" = "Copy";
        network: "glyphcraftPreviewAddress.network" = "While this window is open, any device on the local network that has the address can load the font.";
        this_computer: "glyphcraftPreviewAddress.thisComputer" = "Only browsers on this computer can open the address.";
        only_here: "glyphcraftPreviewAddress.onlyHere" = "Only this computer";
        update: "glyphcraftPreviewAddress.update" = "Update";
        update_tip: "glyphcraftPreviewAddress.updateTip" = "Serve the font as it is now; reload the page to see it";
        done: "glyphcraftPreviewAddress.done" = "Done";
    }
}

/// The dialog's app state, in `TtState::preview_address`. Never saved: a server never outlives the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewAddressState {
    pub open: bool,
    pub address: Option<String>,
    pub scope: Scope,
    /// The instance served and the characters shown.
    pub summary: String,
    /// The `text` and `instance` the dialog was opened with, so its controls rebuild the same page.
    pub given: Map<String, Value>,
    /// Moves with every serve, so an open dialog shows the new address and summary.
    pub generation: u64,
}

/// Runs `hint.tt.showPreviewAddress`.
pub fn command(app: &mut GlyphCraftApp, params: &Value) -> Result<(), String> {
    let flag = |key: &str| -> Result<bool, String> {
        match params.get(key) {
            None | Some(Value::Null) => Ok(false),
            Some(v) => v.as_bool().ok_or_else(|| format!("`{key}` must be true or false")),
        }
    };
    let text_of = |key: &str| -> Result<Option<String>, String> {
        match params.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_str().map(|s| Some(s.to_string())).ok_or_else(|| format!("`{key}` must be text")),
        }
    };
    if flag("close")? {
        close(app);
        return Ok(());
    }
    let scope = if flag("thisComputerOnly")? { Scope::ThisComputer } else { Scope::LocalNetwork };
    let given_text = text_of("text")?;
    let instance = text_of("instance")?;
    if app.preview_host.is_none() {
        return Err("the web preview needs the desktop app: no web server can be started here".into());
    }
    let (text, left_out) = sample_text(app, given_text.as_deref())?;
    let built = build_font(app, instance.as_deref())?;
    let title = app.session.active().map(|d| d.title.clone()).unwrap_or_default();
    let site = Site { page: page(&title, &built.instance, &text), font: built.font };
    let host = app.preview_host.as_mut().ok_or("no web server")?;
    let address = host.serve(site, scope).map_err(|e| format!("the web server could not start: {e}"))?;
    let st = &mut app.tt.preview_address;
    st.open = true;
    st.address = Some(address);
    st.scope = scope;
    st.summary = summary(&built.instance, &text, left_out);
    st.given = Map::new();
    if let Some(t) = given_text {
        st.given.insert("text".into(), json!(t));
    }
    if let Some(i) = instance {
        st.given.insert("instance".into(), json!(i));
    }
    st.generation = st.generation.wrapping_add(1);
    if !built.warnings.is_empty() {
        let n = built.warnings.len();
        app.status = format!("{n} export warning(s) for the preview font");
    }
    Ok(())
}

/// Closes the dialog and stops its server.
pub fn close(app: &mut GlyphCraftApp) {
    if let Some(host) = app.preview_host.as_mut() {
        host.stop();
    }
    let st = &mut app.tt.preview_address;
    st.open = false;
    st.address = None;
    st.summary.clear();
    st.generation = st.generation.wrapping_add(1);
}

/// The sample text: `given`, else the edit view's glyphs by their characters, and how many of its glyphs have no
/// character to show.
fn sample_text(app: &GlyphCraftApp, given: Option<&str>) -> Result<(String, usize), String> {
    match given {
        Some(text) => Ok((hinting_preview::given_text(text)?, 0)),
        None => hinting_preview::sample_text(app.session.font().map_err(|e| e.to_string())?, &app.view.tab().text),
    }
}

/// The instance as File › Export writes it, with TrueType outlines, in memory.
fn build_font(app: &mut GlyphCraftApp, instance: Option<&str>) -> Result<Exported, String> {
    let export = Export::new(app.session.font().map_err(|e| e.to_string())?, instance);
    let reply = app.run_command(Export::COMMAND, export.params.clone())?;
    export.read(&reply)
}

/// What the dialog's controls asked for, taken by [`run`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    /// Copy the address to the clipboard.
    pub copy: bool,
    /// Serve again, to this computer only (`true`) or the local network.
    pub serve: Option<bool>,
}

/// The Preview Address dialog on the window's host.
pub struct PreviewAddressDialog {
    pub state: PreviewAddressState,
    pub asked: Asked,
    pub closing: bool,
    open: bool,
}

impl PreviewAddressDialog {
    pub fn new(state: PreviewAddressState) -> Self {
        PreviewAddressDialog { state, asked: Asked::default(), closing: false, open: true }
    }
}

/// The dialog's body: the address with Copy, the summary, who can reach it, Only this computer and Update.
pub fn view(ui: &mut Ui, state: &PreviewAddressState, asked: &mut Asked) {
    let words = Env::of(ui).words::<PreviewAddressWords>();
    let _ = Stack::new().show(ui, |ui, _| {
        Text::new(words.intro.clone()).show(ui);
        let _ = Row::new().show(ui, |ui, _| {
            Text::new(state.address.clone().unwrap_or_default()).show(ui);
            if Button::new(words.copy.clone()).show(ui).clicked() {
                asked.copy = true;
            }
        });
        Text::new(Tongue::of(ui).message(&state.summary).into_owned()).shade(Shade::Muted).show(ui);
        let reach = match state.scope {
            Scope::LocalNetwork => words.network.clone(),
            Scope::ThisComputer => words.this_computer.clone(),
        };
        Text::new(reach).shade(Shade::Muted).show(ui);
        let _ = Row::new().show(ui, |ui, _| {
            let here = state.scope == Scope::ThisComputer;
            let only = Checkbox::new(Bind::given(here)).label(words.only_here.clone()).show(ui);
            if let Some(on) = only.events.committed()
                && *on != here
            {
                asked.serve = Some(*on);
            }
            if Button::new(words.update.clone()).tooltip(words.update_tip.clone()).show(ui).clicked() {
                asked.serve = Some(here);
            }
        });
    });
}

impl StackDialog for PreviewAddressDialog {
    type Result = ();

    fn id(&self) -> DialogId {
        dialog_id("glyphcraftTtPreviewAddress")
    }

    fn modeless(&self) -> bool {
        true
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<()>> {
        if self.closing {
            return Some(DialogResult::Cancel);
        }
        if windows::waits(ui, "ttPreviewAddress") {
            return None;
        }
        let words = Env::of(ui).words::<PreviewAddressWords>();
        let PreviewAddressDialog { state, asked, open, .. } = self;
        let dialog = Dialog::new(words.title.clone())
            .opened(Bind::bound(open))
            .modeless()
            .buttons([FooterButton::new(words.done.clone(), DialogRole::Accept)]);
        let shown = windows::tool(ui, "ttPreviewAddress", dialog).show(ui, |ui, _| {
            windows::note_key(ui);
            view(ui, state, asked)
        });
        shown.output.closed.map(|_| DialogResult::Ok(()))
    }
}

/// Opens, refreshes or closes the dialog to match [`PreviewAddressState`], and acts on what its controls asked for.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    // Closed by the person: the server stops with it.
    if host.take::<PreviewAddressDialog>().is_some() && app.tt.preview_address.open {
        app.sent.push(Msg::Shell(CommandRef::with_params(ID, json!({ "close": true }))));
        app.tt.preview_address.open = false;
    }
    if !app.tt.preview_address.open && app.tt.preview_address.address.is_some() {
        // Its font was closed: no server runs without the dialog that stops it.
        close(app);
    }
    let st = &app.tt.preview_address;
    match host.get_mut::<PreviewAddressDialog>() {
        Some(dialog) => {
            if !st.open {
                dialog.closing = true;
            } else if dialog.state.generation != st.generation {
                dialog.state = st.clone();
            }
            let asked = std::mem::take(&mut dialog.asked);
            if asked.copy
                && let Some(address) = &dialog.state.address
            {
                app.clipboard.out = Some(address.clone());
            }
            if let Some(here) = asked.serve {
                let mut params = app.tt.preview_address.given.clone();
                params.insert("thisComputerOnly".into(), json!(here));
                app.sent.push(Msg::Shell(CommandRef::with_params(ID, Value::Object(params))));
            }
        }
        None if st.open => _ = host.open(PreviewAddressDialog::new(st.clone())),
        None => {}
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::{Arc, Mutex};

    use craft::host::Host;
    use glyphcraft_engine::Session;

    use super::*;
    use crate::app::APP;
    use crate::app::preview_host::PreviewHost;

    /// One request to the server: what to serve, or `None` for stop.
    type Served = Option<(Site, Scope)>;

    /// A server that records what it was asked to serve.
    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Vec<Served>>>);

    impl PreviewHost for Recorder {
        fn serve(&mut self, site: Site, scope: Scope) -> Result<String, String> {
            self.0.lock().unwrap().push(Some((site, scope)));
            Ok("http://192.0.2.1:8123/".into())
        }

        fn stop(&mut self) {
            self.0.lock().unwrap().push(None);
        }
    }

    fn shell(app: &mut GlyphCraftApp, params: Value) -> Result<Value, String> {
        app.run_now(Msg::Shell(CommandRef::with_params(ID, params)), false)
    }

    /// The command serves the page and the TrueType font with the given text and opens the dialog; Only this computer
    /// serves again to this computer; close stops the server. Without a server it is refused.
    #[test]
    fn the_command_serves_the_page_and_closing_stops_it() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        assert!(shell(&mut app, json!({"text": "Hamburg"})).unwrap_err().contains("desktop app"));

        let served = Recorder::default();
        app.preview_host = Some(Box::new(served.clone()));
        app.run_now(Msg::run("path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 400, "height": 600})), false).unwrap();
        shell(&mut app, json!({"text": "A<b>"})).unwrap();
        let st = app.tt.preview_address.clone();
        assert!(st.open);
        assert_eq!(st.address.as_deref(), Some("http://192.0.2.1:8123/"));
        assert_eq!(st.scope, Scope::LocalNetwork);
        {
            let log = served.0.lock().unwrap();
            let Some(Some((site, scope))) = log.first() else { panic!("one serve") };
            assert_eq!(*scope, Scope::LocalNetwork);
            assert!(site.page.contains("A&lt;b&gt;"), "the text is escaped on the page");
            assert!(site.page.contains("font-size:80px") && site.page.contains("font-size:8px"));
            assert_eq!(site.font.get(..4), Some(&[0u8, 1, 0, 0][..]), "a TrueType font");
        }

        // What the dialog's Only this computer asks for, as `run` posts it.
        let mut params = st.given.clone();
        params.insert("thisComputerOnly".into(), json!(true));
        shell(&mut app, Value::Object(params)).unwrap();
        assert_eq!(app.tt.preview_address.scope, Scope::ThisComputer);
        assert!(app.tt.preview_address.generation > st.generation, "an open dialog refreshes");

        shell(&mut app, json!({"close": true})).unwrap();
        assert!(!app.tt.preview_address.open);
        assert_eq!(served.0.lock().unwrap().last(), Some(&None), "closing stops the server");
    }
}
