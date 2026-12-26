//! The app layer: the only code that changes the engine.
//!
//! Views post [`Msg`]s into [`GlyphCraftApp::sent`]. After the frame, [`GlyphCraftApp::drain`] applies them: engine
//! commands through `Session::execute` (errors go to the status line), shell commands through their module's handler,
//! view messages into [`ViewState`]. Then [`GlyphCraftApp::project`] refreshes the view models when the engine or the
//! view state moved.

pub mod about;
pub mod appearance;
pub(crate) mod carry;
pub mod catalog;
pub mod clipboard;
pub mod clock;
pub mod close;
pub mod console;
pub mod context_menu;
pub mod document_menu;
pub mod dropped;
pub mod export_results;
pub mod file_questions;
pub mod files;
pub mod first_name;
pub mod font_view;
pub(crate) mod front;
pub(crate) mod item_targets;
pub mod kept_texts;
pub mod menu_alternates;
pub mod menu_drawn;
pub mod menu_labels;
pub mod menu_lists;
pub mod menu_needs;
pub mod menu_states;
pub mod menu_variants;
pub mod menus_dynamic;
pub mod models;
mod msg;
pub mod names;
pub mod native_menu;
pub(crate) mod notices;
pub mod open;
pub mod open_report;
pub mod plain_text;
pub mod preview_host;
#[cfg(not(target_arch = "wasm32"))]
pub mod print_host;
pub mod recovery;
pub mod saving;
pub mod script_texts;
pub mod shortcuts;
pub mod sidebar;
pub mod startup;
pub mod suite;
pub(crate) mod targets;
pub mod timing;
pub mod tongue;
pub mod tooltips;
pub mod typed;
pub mod user_store;
pub mod web_store;
pub(crate) mod window_state;

use std::sync::Arc;

use craft::behavior::CanvasView;
use craft::behavior::dock::Workspace;
use craft::behavior::kurbo::{Affine, Point};
use craft::host::{AppInfo, Host};
use craft::ui::contract::Tracked;
use craft::ui::rails::{LastUsed, RailTool, ToolSlot};
use craft::ui::runtime::commands::{CommandRef, FirePhase, FireSource, Fired};
use craft::ui::runtime::env::RootEnv;
use craft::ui::runtime::frame::{FrameInput, FrameOutput};
use craft::ui::shell::app::ShellApp;
use craft::ui::shell::embed::CloseDecision;
use glyphcraft_engine::cmd::every_master::Open;
use glyphcraft_engine::components::placed::has_inverse;
use glyphcraft_engine::{Session, file_access};
use glyphcraft_window::tabs::TabAct;
use serde_json::{Map, Value, json};

use self::catalog::{Catalog, Kind, TOOL_PREFIX};
use self::files::Picks;
use self::models::{Models, ProjectCx, Stamp};
pub use self::msg::{Msg, Preview, ViewMsg};
use self::notices::Told;
use crate::canvas::camera::{Camera, Placed};
use crate::shell::dock::{self, PanelId};
use crate::shell::every_weight;

/// The app's identity for the host: the settings folder name, the display name and the version.
pub const APP: AppInfo = AppInfo { id: "glyphcraft", name: "GlyphCraft", version: env!("CARGO_PKG_VERSION") };

/// Who started a run. The question a command's result asks ([`crate::dialogs::spec::After`]) opens only after the
/// person's own run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The person: a menu item, a shortcut, a dialog's OK, a click or key in the window, or one the control channel
    /// plays as a click (`ui.menu.invoke`, `ui.contextMenu.invoke`).
    Person,
    /// A request that names the command: `engine.execute` over the control channel, as an agent sends it.
    Control,
}

/// View and window state: what no engine command changes.
pub struct ViewState {
    /// What the window shows of each open font. [`GlyphCraftApp::act`] is the only way to change it.
    pub state: glyphcraft_window::State,
    /// What the window shows where, as the places said last (`Places::arranged`).
    pub layout: glyphcraft_window::Layout,
    /// What the letters that are selected in Edit can be joined to.
    pub ligatures: crate::places::edit::ligature::Offers,
    /// The current tool's id (`glyphcraft_tools::TOOLS`).
    pub tool: &'static str,
    /// The tool each rail slot showed last.
    pub tools_last_used: Tracked<LastUsed<&'static str>>,
    /// While the window with places is lent out, the name of the weight one holds when it lies between masters: the tab then
    /// still names a master, which commands must not take for the one in use. Read it with `GlyphCraftApp::between`.
    pub between: Option<String>,
    /// Whose tabs show, and how those are seen that are not live (`shell::tabs`). The tabs themselves: [`ViewState::tabs`].
    pub tab_views: crate::shell::tabs::TabViews,
    /// The dock: which panels show where.
    pub workspace: Workspace<PanelId>,
    /// The panels that places of the new window lend room (`places::frame::panels`).
    pub lent: crate::places::frame::panels::Lent,
    /// The document canvas's view. As the look of the `text` it is that of the live tab.
    pub canvas: CanvasView,
    /// Where in the letter of the line the glyph is edited, while it is open there and not as a letter of its own. Read it
    /// with [`ViewState::stands`]: it may still be about the glyph from before.
    pub placed: Option<Placed>,
    /// The canvas's display toggles (View menu).
    pub display: crate::canvas::Display,
    /// The masters unchecked for the nodes of a glyph, by its name: a move of the selected node leaves them out.
    pub unchecked_masters: (String, std::collections::BTreeSet<String>),
    /// Font View's mode, sort, columns and search.
    pub font_view: font_view::FontViewState,
    /// The sidebar's open entries and the glyph inspector's rows.
    pub sidebar: sidebar::SidebarView,
    /// The Font Info panel's tab and the dialog it asked for.
    pub font_info: crate::shell::font_info::FontInfoView,
    /// The fonts drawn behind the outline (`view.setReferenceFont`).
    pub reference_font: crate::shell::reference_font::ReferenceFontState,
    /// The Pairs & Phrases work lists and the auto-kerning proposal under review.
    pub kerning_review: crate::shell::kerning_review::KerningReviewState,
    /// Glyph Info's search, sort and selection.
    pub glyph_info: crate::shell::glyph_info::GlyphInfoState,
    /// The filters of the Layers panel and its open menu.
    pub layers: crate::shell::masters::LayersView,
    /// The Command Console, the command palette and About.
    pub commands: console::CommandSurfaces,
    /// The Kerning window's search, sort, selection and the dialogs it asked for.
    pub kerning: crate::shell::kerning_window::KerningView,
    /// The Kerning Pairs Preview's options and the Kerning Groups Editor's side, group, view and proposal.
    pub kerning_tools: crate::shell::kerning_tools::KerningToolsView,
    /// The Info box's reference point and size lock, the Transformations settings and the Fit Curve range.
    pub palette: crate::shell::palette::PaletteView,
    /// How the edit view sets the text of the live tab, and what is open beside it (`canvas::text`).
    pub text: crate::canvas::text::EditText,
    /// The Space Center's text, options and selected glyph.
    pub space_center: crate::shell::space_center::SpaceCenterState,
    /// The Start Window.
    pub start: crate::shell::start::StartState,
    /// The Settings window.
    pub settings: crate::shell::settings::SettingsState,
    /// The question asked when a save finds its file changed on disk.
    pub changed_on_disk: Option<crate::dialogs::changed_on_disk::Asked>,
    /// The questions asked before a save that leaves data out and before opening a font collection.
    pub file_questions: file_questions::FileQuestions,
    /// The texts typed in included feature files and not in their documents yet.
    pub typed_files: typed::FileTexts,
    /// The typed codes the font got whose fields may still speak of the code before.
    pub typed_given: Vec<typed::Given>,
    /// What the person's last export reported, and whether its window shows.
    pub export_results: export_results::ExportResults,
    /// What opening the documents reported, and whether the notice and the list show.
    pub open_report: open_report::OpenReports,
    /// The document the unsaved-changes dialog shows.
    pub unsaved_shown: crate::dialogs::unsaved::Shown,
    /// The Table Viewer's font, table, view, search, tree and what it read.
    pub table_viewer: crate::shell::table_viewer::TableViewerState,
    /// Compare Fonts' sides, collapsed headings and selected row.
    pub compare_fonts: crate::shell::compare_fonts::CompareFontsState,
    /// Compare Family's attribute, filter and reads.
    pub compare_family: crate::shell::compare_family::CompareFamilyState,
    /// Compare Fonts in List's documents, property and Only Differences.
    pub compare_in_list: crate::shell::compare_in_list::CompareInListState,
    /// The Text Preview's text, style, size, layout and find bar.
    pub text_preview: crate::shell::text_preview::TextPreviewState,
    /// Show Hints aside: the TrueType Instructor's state, the badge under a drag, the Review Hints dialog.
    pub hinting: crate::canvas::hinting::HintingView,
    /// The Higher-Order Interpolation tool's axis.
    pub hoi: crate::canvas::hoi::HoiView,
    /// The Actions window's state.
    pub actions: crate::dialogs::actions::ActionsState,
    pub font_audit: crate::shell::font_audit::FontAuditView,
    /// The component glyph picker and the smart settings windows.
    pub components: crate::shell::components::ComponentsView,
    /// The shown reporters and the External Changes dialog.
    pub extensions: crate::shell::extensions::ExtensionsView,
    /// The project the Project panel shows and its selected instances.
    pub project: crate::shell::project::ProjectWindowView,
    /// The Preview Area's and the Preview Panel's settings (`shell::preview`).
    pub preview: crate::shell::preview::PreviewState,
    /// The Overlay Fonts dialog's settings and preview.
    pub overlay_fonts: crate::dialogs::overlay_fonts::OverlayState,
    /// The glyph the Shape Order panel was opened on (`shell::shape_order`).
    pub shape_order: crate::shell::shape_order::ShapeOrderView,
    /// The Bitmap Glyph Editor's glyph, strike, tool, shade and the stroke in progress (`shell::bitmap_editor`).
    pub bitmap_editor: crate::shell::bitmap_editor::BitmapEditorView,
    /// The open Axis Mappings dialog (`dialogs::axis_mappings`).
    pub axis_mappings: crate::dialogs::axis_mappings::AxisMappingsState,
    /// Whether the Cross-Axis Mappings window shows (`dialogs::cross_axis`).
    pub cross_axis: crate::dialogs::cross_axis::CrossAxisState,
    /// Whether the window resolves to the dark appearance: the system's mode, as the theme reads it
    /// ([`GlyphCraftApp::set_system_dark`]).
    pub system_dark: bool,
    /// The colours of what is drawn light and of what is drawn dark (`app::suite`).
    pub looks: suite::Looks,
    /// The theme of the light ones; `None` before the first frame.
    pub light_theme: Option<Arc<craft::theme::ThemeDef>>,
}

impl ViewState {
    /// The look of what is drawn dark when `dark`, else of what is drawn light.
    pub fn look(&self, dark: bool) -> &crate::places::tokens::Look {
        let [light, dark_look] = &self.looks;
        if dark { dark_look } else { light }
    }

    /// Where the edited glyph stands in the letter of the line, while it is open there.
    pub fn stands(&self) -> Option<&Placed> {
        self.placed.as_ref().filter(|placed| self.tab().glyph.as_ref() == Some(&placed.glyph) && has_inverse(placed.by))
    }

    /// The edited glyph's units to those of the letter in the line, while it is open there.
    pub fn place(&self) -> Option<Affine> {
        self.stands().map(|placed| placed.by)
    }

    /// Screen points per unit of the edited glyph.
    pub fn scale(&self) -> f64 {
        Camera::new(self.canvas, 0.0).placed(self.place()).scale()
    }
}

impl Default for ViewState {
    fn default() -> Self {
        ViewState {
            state: Default::default(),
            layout: Default::default(),
            ligatures: Default::default(),
            tool: "select",
            tools_last_used: Tracked::default(),
            between: None,
            tab_views: Default::default(),
            workspace: dock::default_workspace(),
            lent: Default::default(),
            canvas: CanvasView::new(egui::Rect::NOTHING, Point::ZERO, 1.0),
            placed: None,
            display: crate::canvas::Display::default(),
            unchecked_masters: Default::default(),
            font_view: font_view::FontViewState::default(),
            sidebar: sidebar::SidebarView::default(),
            font_info: Default::default(),
            reference_font: Default::default(),
            kerning_review: Default::default(),
            glyph_info: Default::default(),
            layers: Default::default(),
            commands: console::CommandSurfaces::default(),
            kerning: Default::default(),
            kerning_tools: Default::default(),
            palette: Default::default(),
            text: Default::default(),
            space_center: Default::default(),
            start: Default::default(),
            settings: Default::default(),
            changed_on_disk: None,
            file_questions: Default::default(),
            typed_files: Default::default(),
            typed_given: Default::default(),
            export_results: Default::default(),
            open_report: Default::default(),
            unsaved_shown: Default::default(),
            table_viewer: Default::default(),
            compare_fonts: Default::default(),
            compare_family: Default::default(),
            compare_in_list: Default::default(),
            text_preview: Default::default(),
            hinting: Default::default(),
            actions: Default::default(),
            font_audit: Default::default(),
            components: Default::default(),
            extensions: Default::default(),
            project: Default::default(),
            preview: Default::default(),
            overlay_fonts: Default::default(),
            shape_order: Default::default(),
            hoi: Default::default(),
            bitmap_editor: Default::default(),
            axis_mappings: Default::default(),
            cross_axis: Default::default(),
            system_dark: false,
            looks: [crate::places::tokens::LIGHT, crate::places::tokens::DARK],
            light_theme: None,
        }
    }
}

/// The app: the engine session, the host services, the command catalog, view state and view models.
pub struct GlyphCraftApp {
    pub session: Session,
    /// The host services (language, settings, jobs, files); the same `Arc` goes into every frame.
    pub host: Arc<Host>,
    root: RootEnv,
    /// The theme the apps of the family share, and GlyphCraft's own choice (`suite`).
    pub suite: Option<suite::Suite>,
    pub(crate) tooltips: tooltips::Tooltips,
    pub catalog: Catalog,
    /// The tool rail's slots, one per tool group of `glyphcraft_tools::TOOLS`.
    pub tool_slots: Tracked<Vec<ToolSlot<&'static str>>>,
    /// What the dock reads of each panel, made at the first pass (`shell::dock`).
    pub dock_specs: Option<Tracked<dock::DockSpecs>>,
    pub view: ViewState,
    /// The canvas's active-tool slot.
    pub active_tool: Box<dyn crate::canvas::ActiveTool>,
    /// The Space Center preview's view and its drag tool.
    pub space_preview: crate::shell::space_center::drag::SpacePreview,
    /// The Bitmap Glyph Editor's pixel canvas: its view and its pointer tool.
    pub bitmap_canvas: crate::shell::bitmap_editor::BitmapCanvas,
    /// The toolbox and the running interaction.
    pub tools: crate::canvas::tools::Tools,
    /// The gradient knob drag in progress (`canvas::color::knobs`).
    pub knobs: crate::canvas::color::knobs::KnobDrag,
    /// The press on an incompatibility bar or a line end of the Master Compatibility view (`canvas::compatibility`).
    pub compat_press: Option<crate::app::models::compatibility::EndDrag>,
    /// The last press on the canvas was such a one: what follows it up to the next press is not the tool's.
    pub compat_taken: bool,
    /// Where the pointer last was over the canvas, in the edited glyph's font units, while the Master Compatibility view
    /// is on.
    pub compat_pointer: Option<glyphcraft_geom::Point>,
    /// The mouse was over the canvas at the last projection, by the window.
    pub compat_hovered: bool,
    /// The decoded image files and the image drag in progress (`canvas::images`).
    pub images: crate::canvas::images::Images,
    /// Moves with every applied [`ViewMsg`] and every view change a projection reads; part of the projection
    /// [`Stamp`].
    view_revision: u64,
    /// The engine part of the stamp the enabled states were last asked at.
    enabled_at: Option<Stamp>,
    pub models: Models,
    /// What views posted this frame.
    pub sent: Vec<Msg>,
    /// What waits with the font it was posted for ([`front`]); it runs before [`Self::sent`].
    pub(crate) posted: Vec<front::Posted>,
    /// The font the window shows, as [`front`] saw it last.
    pub(crate) shown: Option<Arc<about::About>>,
    /// A save that waits until the window says so, and what was posted after it.
    pub held: saving::Held,
    /// The status line: the last error or notice.
    pub status: String,
    /// The question asked before unsaved work is closed.
    pub closing: close::ClosePrompt,
    /// The hinting dialogs' state (`dialogs::tt`).
    pub tt: crate::dialogs::tt::TtState,
    /// The fonts of the open dialogs that stay with theirs.
    pub(crate) dialog_fonts: crate::dialogs::fonts::Fonts,
    /// The open form dialog (`dialogs::form`).
    pub dialogs: crate::dialogs::form::DialogState,
    /// What the drawing that is selected would become as a shared part.
    pub makes: crate::places::make::Makes,
    /// The open canvas and glyph context menus.
    pub context_menus: context_menu::ContextMenus,
    /// Text for the system clipboard and a paste waiting for its text.
    pub clipboard: clipboard::Clipboard,
    pub(crate) picks: Picks,
    /// Work the desktop app does each frame beside the UI (External Preview's server).
    pub frame_hook: Option<Box<dyn preview_host::FrameHook>>,
    /// The web server for the TrueType preview page; `None` where no port can be opened.
    pub preview_host: Option<Box<dyn preview_host::PreviewHost>>,
    /// The Print dialog (`dialogs::print`).
    pub printing: crate::dialogs::print::PrintState,
    /// The files Import Outlines is open for.
    pub importing: Option<crate::dialogs::import_outlines::Importing>,
    /// The size and the width last chosen there for a part of a glyph.
    pub import_part: crate::dialogs::import_outlines::PartChoice,
    /// The system's print service; `None` in tests, which print nothing.
    #[cfg(not(target_arch = "wasm32"))]
    pub print_host: Option<Arc<dyn print_host::PrintHost>>,
    /// Where the user's settings are kept between runs; `None` keeps nothing (tests, the browser).
    pub user_store: Option<Box<dyn user_store::UserStore>>,
    /// The window's layout as the store has it; `None` until the store is read.
    pub kept_layout: Option<user_store::KeptLayout>,
    /// Opens web links in the browser and shows files in the file manager; the desktop app supplies the system's,
    /// tests and the browser build have none.
    pub opener: craft_ext::platform::open::Opener,
    /// Reads the system clipboard's text for a paste outside a text field; the desktop app supplies
    /// [`clipboard::system_text`], tests and the browser build have none and wait for the window's paste event.
    pub clipboard_reader: Option<clipboard::ReadClipboardFn>,
    /// Reads the clipboard's PDF off the window's thread for a paste on the canvas; the desktop app supplies the
    /// system's, tests and the browser build have none and paste text only.
    pub clipboard_flavours: Option<Box<dyn clipboard::ClipboardFlavours>>,
    /// When the extension folders were last read ([`startup::poll_folders`]); the desktop app polls them, tests and the
    /// browser build do not.
    pub folder_poll: Option<startup::FolderPoll>,
    /// The looks at the files of the open documents ([`crate::shell::disk_watch`]); as with `folder_poll`, only the
    /// desktop app has them.
    pub disk_watch: Option<crate::shell::disk_watch::Watch>,
    /// Where the browser build keeps the modules and macros it installs ([`web_store`]); the desktop app has none.
    pub web_extensions: web_store::WebExtensions,
    /// The graphics adapter the window draws with, for About GlyphCraft; `None` in the browser and in tests.
    pub graphics: Option<crate::dialogs::about::Graphics>,
    /// The copies of unsaved work (`recovery`); without a host nothing is copied (tests, the browser).
    pub(crate) recovery: recovery::Recovery,
    /// The recent files as File › Open Recent lists them (`document_menu`).
    pub(crate) recent_files: document_menu::RecentFiles,
    /// The canvas overlays' switches, data and the text note being typed (`canvas::overlays`).
    pub overlays: crate::canvas::overlays::Overlays,
    /// The control channel: its listener, the window its input goes to, the replies waiting on frames.
    pub control: crate::control::Control,
    /// The window's context, kept from the last frame, so an edit command the person fires can reach the list that
    /// holds the keyboard focus ([`clipboard::to_focused_list`]).
    /// The Features tab's checks and compiles off the window's thread.
    pub(crate) feature_work: crate::shell::feature_work::FeatureWork,
    /// The font being built for the places' lines of text, off the window's thread.
    pub(crate) line_work: crate::shell::line_work::LineWork,
    /// The Exports tab's names as exported, computed off the window's thread.
    pub(crate) export_names: crate::shell::export_names::ExportNamesWork,
    pub(crate) window: Option<egui::Context>,
    /// From the English of the app and the engine to what the window shows (`tongue`).
    pub tongue: Arc<tongue::Tongue>,
    /// What the color labels of glyphs are called.
    pub labels: Arc<crate::places::shared::labels::LabelNames>,
    /// The last notice in the language of the window, beside its English in `status`.
    pub told: Option<notices::Told>,
    /// The language whose faces the window has (`tongue`).
    pub(crate) faces_for: Option<String>,
    /// The window with places, while it shows in place of the one with panels (`crate::places`).
    pub places: Option<crate::places::frame::Places>,
    /// The changes of the fonts that [`Self::places`] was not told of yet, because it was lent out ([`carry::follow`]).
    pub(crate) for_places: Vec<glyphcraft_engine::font_changes::FontChange>,
    /// The instances of each open project as the window knew them last ([`crate::shell::project::follow`]).
    pub(crate) project_lists: std::collections::BTreeMap<u64, (u64, Arc<Vec<glyphcraft_engine::model::Instance>>)>,
    /// What the old window showed before the message that runs now.
    pub(crate) watched: Option<crate::places::frame::old_window::Shown>,
    /// The Mac's menu bar; `None` where the menus are drawn in the window (`native_menu`).
    pub native_menu: Option<craft::menu::NativeMenu>,
    /// The status text is a failure nobody has seen yet; the window with places tells it apart from an answer.
    pub(crate) status_failed: bool,
    /// A place has a change open: begun, and neither committed nor cancelled.
    pub(crate) change_open: bool,
    /// The masters the open change does not reach, said when it is kept.
    change_left_out: Option<Told>,
    /// What is kept of the window with places between runs, as last read or shown.
    pub kept_places: Option<Value>,
    #[cfg(not(target_arch = "wasm32"))]
    file_panels: Option<craft::dialogs::service::FilePanels>,
}

impl GlyphCraftApp {
    /// The app for the desktop window of `ctx`: no document yet ([`startup::launch`] opens the first), the system file
    /// pickers.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(ctx: &egui::Context, i18n: craft::i18n::I18n) -> GlyphCraftApp {
        let window = ctx.clone();
        let ctx = ctx.clone();
        let (files, panels) = craft::dialogs::service::FileService::new(craft::host::Wake::new(move || ctx.request_repaint()));
        let host =
            Host::builder(APP).i18n(Arc::new(i18n)).lang(craft::i18n::Lang::EN).jobs(craft::host::default_jobs()).files(Arc::new(files)).build();
        let mut app = GlyphCraftApp::new(Session::new(), Arc::new(host));
        app.file_panels = Some(panels);
        // The first frame already asks for the theme.
        app.window = Some(window);
        app
    }

    /// The app over `session` with `host`; no window needed (tests, other front ends). What the user runs here may
    /// export where an Export Folder parameter climbs out of the destination (`Session::set_export_outside`); the
    /// control channel turns that off for its requests.
    pub fn new(mut session: Session, host: Arc<Host>) -> GlyphCraftApp {
        crate::icons::register();
        session.set_export_outside(true);
        session.set_window_commands(shortcuts::window_commands());
        session.report_font_changes();
        session.set_host_steps(crate::shell::commands::runs_itself);
        let root = appearance::root();
        let mut app = GlyphCraftApp {
            session,
            host,
            root,
            suite: suite::Suite::memory(),
            tooltips: tooltips::Tooltips::default(),
            catalog: Catalog::build(),
            tool_slots: Tracked::new(tool_slots()),
            dock_specs: None,
            view: ViewState::default(),
            active_tool: Box::new(crate::canvas::tools::bridge::ToolBridge::default()),
            space_preview: Default::default(),
            bitmap_canvas: Default::default(),
            tools: crate::canvas::tools::Tools::default(),
            knobs: Default::default(),
            compat_press: None,
            compat_taken: false,
            compat_pointer: None,
            compat_hovered: false,
            images: Default::default(),
            view_revision: 0,
            enabled_at: None,
            models: Models::default(),
            sent: Vec::new(),
            posted: Vec::new(),
            shown: None,
            held: saving::Held::default(),
            status: String::new(),
            closing: close::ClosePrompt::default(),
            tt: Default::default(),
            dialog_fonts: Default::default(),
            dialogs: crate::dialogs::form::DialogState::default(),
            makes: crate::places::make::Makes::default(),
            context_menus: context_menu::ContextMenus::default(),
            clipboard: clipboard::Clipboard::default(),
            overlays: Default::default(),
            recovery: Default::default(),
            recent_files: Default::default(),
            picks: Picks::default(),
            frame_hook: None,
            preview_host: None,
            printing: Default::default(),
            importing: None,
            import_part: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            print_host: None,
            user_store: None,
            kept_layout: None,
            opener: craft_ext::platform::open::Opener::NONE,
            clipboard_reader: None,
            clipboard_flavours: None,
            folder_poll: None,
            disk_watch: None,
            web_extensions: web_store::WebExtensions::browser(),
            graphics: None,
            control: crate::control::Control::default(),
            feature_work: Default::default(),
            line_work: Default::default(),
            export_names: Default::default(),
            window: None,
            tongue: Default::default(),
            labels: Default::default(),
            told: None,
            faces_for: None,
            places: None,
            for_places: Vec::new(),
            project_lists: Default::default(),
            watched: None,
            native_menu: None,
            status_failed: false,
            change_open: false,
            change_left_out: None,
            kept_places: None,
            #[cfg(not(target_arch = "wasm32"))]
            file_panels: None,
        };
        if let Some(error) = app.catalog.error.clone() {
            app.status = error;
        }
        // The window's first tab set is the document it opens with.
        crate::shell::tabs::follow_document(&mut app);
        app.project();
        // In the browser, the modules and macros installed on earlier visits.
        web_store::restore(&mut app);
        app
    }

    /// The app as [`Self::new`] gives it, with one Edit View tab showing the font's first glyph: the start the tests
    /// of the edit view build on.
    #[cfg(test)]
    pub fn with_edit_tab(session: Session, host: Arc<Host>) -> GlyphCraftApp {
        let mut app = GlyphCraftApp::new(session, host);
        crate::shell::tabs::open_blank(&mut app);
        app.project();
        app
    }

    /// Whether a document or project has changes not yet saved.
    pub fn has_unsaved_changes(&self) -> bool {
        close::has_unsaved(&self.session)
    }

    /// Applies what was posted: the only place that runs engine commands. A failed command changes nothing and
    /// leaves its message in the status line.
    pub fn drain(&mut self) {
        saving::run_waiting(self);
        self.drain_with(saving::release);
    }

    /// [`Self::drain`] between two frames of the window: a save waits until the window says so ([`saving`]).
    pub(crate) fn drain_frame(&mut self) {
        self.drain_with(saving::hold);
    }

    /// Runs the answer of a file window, as the person's, while a request acted last. Answers whether one came.
    pub(crate) fn take_file_answer(&mut self) -> bool {
        // What was posted before it runs first, as the request's.
        if !self.picks.waiting() || self.held.waits() || !front::is_idle(self) {
            return false;
        }
        let before = self.picks.done();
        file_access::Scope::PERSON.run(|| self.drain_frame());
        self.picks.done() != before
    }

    fn drain_with(&mut self, saves: fn(&mut GlyphCraftApp)) {
        crate::control::note_status(self);
        carry::follow(self);
        // Before the messages: the click that closed the field may have changed what is edited.
        crate::canvas::anchor_editor::finish(self);
        crate::canvas::annotation_editor::finish_first(self);
        let mut failed = typed::follow(self);
        // No other font can come to the front during a drag or over a dialog with a preview: answers wait for its end.
        // A change a place has open ends with the message.
        let settled = self.session.interaction().is_none() || self.change_open;
        // One answer at a time, and none while a save waits: what is pressed meanwhile is for the font in front. An answer
        // is the person's, so a request does not take it.
        let takes = !self.held.waits() && !file_access::scope().is_request();
        let came = if takes { self.picks.poll(&self.host, settled, &mut failed) } else { Vec::new() };
        if (self.held.waits() || !came.is_empty())
            && self.picks.waiting()
            && let Some(ctx) = &self.window
        {
            ctx.request_repaint();
        }
        self.sent.extend(came);
        front::claim(self);
        saves(self);
        for error in &failed {
            self.control.events.error(error);
        }
        let taken = crate::places::frame::take_old_window(self);
        timing::time("messages", || {
            let mut loan = front::Loan::default();
            for posted in std::mem::take(&mut self.posted) {
                if let Err(error) = loan.apply(self, posted) {
                    failed.push(error);
                }
            }
            if let Err(error) = loan.give_back(self) {
                failed.push(error);
            }
        });
        crate::places::frame::give_back(self, taken);
        if let Some(last) = failed.pop() {
            self.status_failed = true;
            self.status = last;
        }
        // A save that waited runs in the scope it was asked for in, inside another one.
        crate::control::note_status(self);
        // A shell command may have switched or closed the active document: its tab set shows before anything reads
        // the tabs, and again after a close the drain answered.
        timing::time("sync", || {
            crate::shell::tabs::follow_document(self);
            carry::follow(self);
            crate::canvas::tools::apply::sync(self);
            crate::canvas::text::sync(self);
            self.tools.refresh(self.view.selected());
            let spacing = crate::shell::space_center::shows(self);
            self.space_preview.end_if_hidden(spacing);
        });
        // After the tabs, which enter a name typed in the font of before.
        crate::canvas::anchor_editor::drop_stale(self);
        close::after_drain(self);
        crate::shell::tabs::follow_document(self);
        carry::follow(self);
        timing::time("models", || self.project());
        crate::canvas::text::after_project(self);
        // What was left open in the font of before runs in the next drain.
        if !front::is_idle(self)
            && let Some(ctx) = &self.window
        {
            ctx.request_repaint();
        }
        timing::time("events", || crate::control::events::observe(self));
    }

    /// Runs `msg` now, as `drain` would after the frame, and returns the command's result: what views posted
    /// before it is applied first. The control channel runs its requests here. With `ask_files`, a command of
    /// [`files::PICKED`] without its path opens the file picker and returns `{"picker": true}`; without, it runs
    /// as given and the engine reports the missing path. A failure also goes to the status line.
    pub fn run_now(&mut self, msg: Msg, ask_files: bool) -> Result<Value, String> {
        self.run_now_as(msg, ask_files, Origin::Person)
    }

    /// Runs `msg` now as a request that names the command (`engine.execute`): as [`Self::run_now`] without the file
    /// picker, and no follow-up question opens.
    pub fn run_request(&mut self, msg: Msg) -> Result<Value, String> {
        self.run_now_as(msg, false, Origin::Control)
    }

    fn run_now_as(&mut self, msg: Msg, ask_files: bool, origin: Origin) -> Result<Value, String> {
        if msg.command_id().is_some_and(|id| glyphcraft_engine::find_command(id).is_none_or(|spec| spec.journal)) {
            crate::places::frame::outside_command(self);
        }
        self.drain();
        let name = failing_name(&msg);
        let result = self.apply(msg, ask_files, origin);
        if let Err(error) = &result {
            self.status = with_name(name, error.clone());
            self.status_failed = true;
        }
        self.drain();
        result
    }

    /// Runs the engine command `id` now, as `drain` applies it, and returns its result. For shell commands that build
    /// on an engine command's reply.
    pub(crate) fn run_command(&mut self, id: &str, params: Value) -> Result<Value, String> {
        self.apply(Msg::run(id, params), false, Origin::Person)
    }

    /// Applies one message as `drain` does; the error names the command that failed.
    pub fn apply_msg(&mut self, msg: Msg) -> Result<(), String> {
        self.apply_msg_reply(msg).map(drop)
    }

    /// [`Self::apply_msg`], with the command's reply.
    pub(crate) fn apply_msg_reply(&mut self, msg: Msg) -> Result<Value, String> {
        let name = failing_name(&msg);
        self.apply(msg, true, Origin::Person).map_err(|error| with_name(name, error))
    }

    /// Applies one message: the only code that runs `Session::execute`. Tool input runs the toolbox, whose answer
    /// is applied here too, before the next message. Each command run, and each other failure, goes into the control
    /// channel's events; queries and shell getters, which change nothing, do not.
    fn apply(&mut self, msg: Msg, ask_files: bool, origin: Origin) -> Result<Value, String> {
        // An answer of a button is its presser's, whoever acts by then, and so is what it says when it fails.
        if msg.command_id() == Some(close::ANSWER)
            && let Some(whose) = self.closing.from_window.clone().filter(|whose| *whose != file_access::scope())
        {
            return crate::control::within(self, &whose, |app| {
                let name = failing_name(&msg);
                let result = app.apply(msg, ask_files, origin);
                if let Err(error) = &result {
                    // The caller says the same once more.
                    app.status = with_name(name, error.clone());
                }
                result
            });
        }
        // A command that waits for a name has not run yet.
        let waits = matches!(&msg, Msg::Ask(question) if crate::places::weights::names::open_in(&question.command).is_some());
        let command = msg.command_id().filter(|_| !waits).map(str::to_owned);
        let watches = crate::places::frame::old_window::watch(self);
        let selects = matches!(msg, Msg::View(ViewMsg::SelectForNext(_)));
        let result = self.apply_now(msg, ask_files, origin);
        carry::follow(self);
        if !selects {
            // A selection made for this message's command goes when the command changed nothing, failed or did not run.
            crate::canvas::tools::apply::settle(self);
        }
        crate::places::frame::old_window::go_along(self, watches);
        match command {
            Some(id) => {
                if id == close::ANSWER {
                    // Also when it failed before the question took it: the next answer may be somebody else's.
                    self.closing.from_window = None;
                    self.closing.pressed_for = None;
                }
                if origin == Origin::Person
                    && result.is_ok()
                    && crate::places::used::is_for_canvas(&id)
                    && let Some(ctx) = &self.window
                {
                    crate::places::used::middle(ctx);
                }
                if !only_reads(&id) {
                    let revision = self.session.active().map(|d| d.revision);
                    self.control.events.command(&id, result.as_ref().map(|_| ()).map_err(String::as_str), revision);
                }
            }
            None => {
                if let Err(error) = &result {
                    self.control.events.error(error);
                }
            }
        }
        result
    }

    /// Has the window hand `out`, the reply of the command that just ran for `question`, to the place that asked.
    pub(crate) fn reply_to(&mut self, question: crate::places::Question, out: Result<Value, String>) {
        let ran = self.session.active().map(|doc| (doc.id, Arc::clone(&doc.font)));
        if let Some(places) = &mut self.places {
            places.answers.push(crate::places::follow::Answer { question, out, ran });
        }
    }

    fn apply_now(&mut self, msg: Msg, ask_files: bool, origin: Origin) -> Result<Value, String> {
        if self.change_open && ends_change(&msg) {
            self.end_change()?;
        }
        if !matches!(msg, Msg::View(_)) {
            targets::note_choice(self, origin == Origin::Person);
        }
        match msg {
            Msg::Change(step) => self.change(step).map(|()| Value::Null),
            // It comes back with the name.
            Msg::Ask(question) if crate::places::weights::names::open_in(&question.command).is_some() => {
                self.dialogs.naming = Some(question);
                Ok(Value::Null)
            }
            Msg::Ask(question) => {
                let out = self.apply_now(GlyphCraftApp::route(question.command.clone()), ask_files, origin);
                // The reply that counts is that of the command OK runs.
                if out.is_ok()
                    && question.command.id == crate::dialogs::form::OPEN
                    && let Some(dialog) = &mut self.dialogs.open
                {
                    dialog.asked = Some(question);
                    return out;
                }
                if out.is_ok() && question.command.id == crate::shell::font_info::OPEN_DIALOG {
                    self.dialogs.picking = Some(question);
                    return out;
                }
                self.reply_to(question, out.clone());
                out
            }
            Msg::Show(about) => about.show(self).map(|()| Value::Null),
            Msg::For(about, inner) => {
                about.show(self)?;
                let inner = match *inner {
                    // The letters it goes into are those chosen in the font it is about.
                    Msg::Run(command) => {
                        // The weight may be another one than when the files were asked for.
                        let off = crate::canvas::images::drop::takes_layer(&command.id).then(|| targets::between_masters(self, &command));
                        if let Some(why) = off.flatten() {
                            return Err(why);
                        }
                        Self::route(crate::canvas::images::drop::picked(self, command))
                    }
                    other => other,
                };
                self.apply_now(inner, ask_files, origin)
            }
            Msg::Run(command) if command.id == crate::dialogs::form::OPEN => self.apply_now(Msg::Shell(command), ask_files, origin),
            // The window runs these on its own tabs, whoever asks.
            Msg::Run(command) if crate::shell::commands::own(&command.id).is_some() => self.apply_now(Msg::Shell(command), ask_files, origin),
            Msg::Run(command) => {
                crate::canvas::text::commands::check_tab(self, &command.id, &command.params)?;
                // What it names is checked before anybody is asked: the answer may come from the person.
                let command = if ask_files { file_questions::checked(self, command)? } else { command };
                // File › Open… of a module or macro installs it, as dropping it on the window does. A request that
                // names `file.open` gets the engine's answer.
                if origin == Origin::Person
                    && let Some(install) = dropped::open_as_install(&command)
                {
                    return self.apply_now(install, false, origin);
                }
                if origin == Origin::Person
                    && matches!(command.id.as_str(), "file.save" | "file.saveAs")
                    && let Some(doc) = self.session.active().map(|doc| doc.id)
                {
                    // A command that has its answers already is not asked.
                    if ask_files && command.params.get("strict").is_none_or(Value::is_null) {
                        if typed::hold(self, &command, Some(doc)) {
                            return Ok(json!({ "question": "typed" }));
                        }
                    } else {
                        let unkept = typed::keep(self, Some(doc));
                        if !unkept.is_empty() {
                            return Err(typed::said(&unkept));
                        }
                    }
                }
                if ask_files && self.picks.ask(&self.host, &self.session, &command) {
                    return Ok(json!({ "picker": true }));
                }
                if ask_files
                    && origin == Origin::Person
                    && let Some(asked) = file_questions::ask(self, &command)
                {
                    return Ok(asked);
                }
                let command = if origin == Origin::Person { crate::shell::every_master::naming(self, command) } else { command };
                let of_masters = (origin == Origin::Person && self.places.is_some()).then(|| command.clone());
                let every = if origin == Origin::Person { every_weight::everywhere(self, &command) } else { None };
                let left_out = every.as_ref().and_then(|every| every.told(&self.tongue));
                let asked = command.id.clone();
                let command = every.map_or(command, |every| every.command);
                let mut params = if command.params.is_null() { json!({}) } else { command.params.clone() };
                if origin == Origin::Person {
                    crate::canvas::tools::options::off_grid(self, &command.id, &mut params);
                }
                // The new window has no tabs: it keeps its lines in a record of its own, and the texts of the file stay.
                if self.places.is_none() && matches!(command.id.as_str(), "file.save" | "file.saveAs") {
                    crate::shell::tabs::upkeep::store_display_strings(self);
                }
                let refused = crate::places::frame::notes::before_command(self, &command.id, &params);
                let in_places = origin == Origin::Person && self.catalog.in_places();
                let first_name = if in_places { first_name::take(&mut self.session, &command.id, &params) } else { None };
                let began = self.session.active().map(|d| d.revision);
                let window_text = crate::canvas::text::commands::before_engine(self, &command.id, &mut params);
                // While a path is being drawn nothing is said of the masters: one draws them one after the other. The
                // Backspace that takes its last node ends it.
                let drew = self.tools.by_key;
                let font_before = of_masters.as_ref().and(self.session.active()).map(|doc| Arc::clone(&doc.font));
                crate::canvas::tools::apply::follow(self);
                let work = if origin == Origin::Control { self.control.work.take() } else { None };
                let held = if origin == Origin::Control { typed::held(self) } else { Vec::new() };
                let result = self.session.with_held_texts(held.clone(), |session| match work {
                    Some(work) => glyphcraft_engine::work::with(work.token, work.report, || session.execute(&command.id, &params)),
                    None => session.execute(&command.id, &params),
                });
                let result = match result {
                    // Another program wrote the same again: there is nothing to ask about.
                    Err(e) if crate::dialogs::changed_on_disk::only_touched(self, &command.id, &params, &e.to_string()) => {
                        self.session.with_held_texts(held, |session| session.execute(&command.id, &params))
                    }
                    other => other,
                };
                if let Some(tab) = window_text {
                    crate::canvas::text::commands::after_engine(self, &command.id, &tab, result.is_ok());
                }
                let reply = match result {
                    Ok(reply) => reply,
                    Err(e) => {
                        if first_name.is_some() {
                            first_name::give_back(&mut self.session);
                        }
                        let listed = if origin == Origin::Person { export_results::after_error(self, &command.id, &e) } else { None };
                        let error = e.to_string();
                        self.refuse_draft(&error);
                        crate::shell::start::after_error(self, &command.id, &error);
                        crate::shell::disk_watch::after_error(self, &command.id);
                        let asked = crate::dialogs::changed_on_disk::after_error(self, &command.id, &params, &error);
                        if asked && ask_files && origin == Origin::Person {
                            // The question says it all.
                            return Ok(json!({ "question": "changedOnDisk" }));
                        }
                        return Err(listed.unwrap_or(error));
                    }
                };
                if in_places && let Some(began) = began {
                    let name = || crate::shell::every_master::step_name(self.session.font().ok()?, of_masters.as_ref()?);
                    if let Some(name) = names::said(&command.id, &params).or_else(name) {
                        self.session.name_newest_step(began, &name);
                    }
                }
                crate::shell::switches::mirror(self);
                if command.id == "font.features.setCode" {
                    typed::settled(self);
                }
                let reply = match crate::shell::getters::completed(&command.id) {
                    Some(complete) => complete(self, reply),
                    None => reply,
                };
                crate::shell::tabs::follow_document(self);
                carry::follow(self);
                // A file opened anew brings back its tabs from its display strings.
                let mut opened = if command.id == "file.open" && reply.get("alreadyOpen").is_none() {
                    crate::shell::tabs::upkeep::open_display_strings(self)
                } else {
                    Vec::new()
                };
                open_report::after_run(self, &command.id, &reply);
                crate::shell::start::after_run(self, &command.id);
                // Of a command made on every weight, the run on the edited one tells what is selected, what to ask next and
                // what to say.
                let own = (command.id != asked).then(|| reply.pointer("/results/0")).flatten();
                let own = own.map(|own| {
                    let params = command.params.pointer("/steps/0/params").cloned().unwrap_or_default();
                    (CommandRef::with_params(asked.clone(), params), own)
                });
                crate::canvas::tools::apply::adopt(self, own.as_ref().map_or(&reply, |(_, own)| *own));
                if origin == Origin::Person {
                    match &own {
                        Some((one, own)) => crate::dialogs::after::after_run(self, &one.id, &one.params, own),
                        None => crate::dialogs::after::after_run(self, &command.id, &params, &reply),
                    }
                    // A request that names a copy gets the text in its reply; the system clipboard stays the person's.
                    match &own {
                        Some((one, own)) => clipboard::after_run(self, &one.id, own),
                        None => clipboard::after_run(self, &command.id, &reply),
                    }
                    crate::shell::font_info_tabs::after_run(self, &command.id, &reply);
                }
                kept_texts::after_run(self, &command.id);
                crate::dialogs::languages::after_run(self, &command.id, &reply);
                crate::dialogs::word_lists::after_run(self, &command.id, &reply);
                crate::dialogs::settings_shortcuts::after_run(self, &command.id, &reply);
                crate::shell::project::after_run(self, &command.id, &reply);
                crate::shell::extension_downloads::after_run(self, &command.id, &params, &reply);
                web_store::after_run(self, &command.id, &params, &reply);
                crate::shell::text_preview::note_export(&mut self.view.text_preview, &reply);
                let locked = self.session.font().ok().and_then(|font| Told::of(&self.tongue, |t| font_view::locked_notice(t, font, &reply)));
                let told = own.as_ref().and_then(|(one, own)| self.after_command(one, own).or_else(|| self.notice(&one.id, own)));
                let notice = told.or_else(|| self.after_command(&command, &reply)).or_else(|| self.notice(&command.id, &reply));
                let notice = notice.or(locked).or(left_out);
                let exported = if origin == Origin::Person { export_results::after_run(self, &command.id, &reply) } else { None };
                let drawing = drew || (self.tools.by_tool && self.tools.drawing());
                let told = of_masters.filter(|_| !drawing).zip(font_before).zip(self.session.font().ok());
                let doc = self.places.as_ref().and_then(|places| places.doc.as_deref());
                let open = Open::of(&self.session);
                let told = told.and_then(|((asked, before), font)| {
                    crate::shell::every_master::message_in(&self.tongue, (&before, font), doc, &open, &asked, &reply)
                });
                if let Some(mut told) = told {
                    // What the command itself warns of. The layers it left alone are in the message.
                    let warns = own
                        .as_ref()
                        .filter(|(one, own)| one.id == "edit.paste" || own.get("matched").is_none())
                        .and_then(|(one, own)| self.notice(&one.id, own))
                        .or_else(|| {
                            let (id, reply) = own.as_ref().map_or((&command.id, &reply), |(one, own)| (&one.id, *own));
                            notices::of_bends(&self.tongue, id, reply)
                        });
                    if let Some(warns) = warns {
                        told.words = format!("{}. {}", told.words.trim_end_matches('.'), warns.english);
                        told.shown = if self.tongue.is_english() {
                            told.words.clone()
                        } else {
                            crate::shell::every_master::and_then(&self.tongue, &told.shown, &warns.shown)
                        };
                    }
                    self.tell(told);
                } else if let Some(notice) = opened.pop().or(exported) {
                    self.status = notice;
                } else if let Some(notice) = notice {
                    self.notify(notice);
                }
                if let Some(told) = first_name.and_then(|name| first_name::says(&self.tongue, &name)) {
                    self.notify(told);
                }
                if let Some(left_out) = self.session.extensions_mut().take_left_out() {
                    self.status = left_out;
                }
                if let Some(refused) = refused {
                    // The command did its work, but what somebody typed is not in the font.
                    self.status = refused;
                    self.status_failed = true;
                }
                self.prune_font_view_selection();
                Ok(reply)
            }
            Msg::Shell(command) => {
                if let Some(get) = crate::shell::getters::find(&command.id) {
                    return Ok(get(self));
                }
                if crate::canvas::text::commands::on_live_tab(&command.id).is_some() {
                    return self.apply_now(Msg::Run(command), ask_files, origin);
                }
                if crate::shell::switches::is_engines(&command.id) {
                    return self.apply_now(Msg::Run(command), ask_files, origin);
                }
                if crate::shell::settings::ENGINE_SAMPLE_STRINGS.contains(&command.id.as_str()) {
                    let reply = self.apply_now(Msg::Run(command), ask_files, origin)?;
                    crate::shell::settings::after_sample_strings(self, &reply);
                    return Ok(reply);
                }
                if ask_files && self.picks.ask(&self.host, &self.session, &command) {
                    return Ok(json!({ "picker": true }));
                }
                // Shell commands change view state, which the projection reads.
                self.view_revision += 1;
                let given_up = match command.id.as_str() {
                    "app.quit" if origin == Origin::Control => close::without_typed(self, &command)?,
                    "window.fileQuestion" if origin == Origin::Control => file_questions::thrown_by(self, &command)?,
                    _ => Vec::new(),
                };
                crate::shell::commands::run(self, &command)?;
                Ok(if given_up.is_empty() { Value::Null } else { json!({ "discardedTyped": given_up }) })
            }
            Msg::Preview(step) => crate::canvas::tools::apply::preview(self, step).map(|()| Value::Null),
            Msg::Tool(input) => timing::time("tool", || crate::canvas::tools::apply::input(self, input)).pop().map_or(Ok(Value::Null), Err),
            Msg::View(ViewMsg::SelectTool(tool)) => {
                let previous = self.view.tool;
                self.apply_view(ViewMsg::SelectTool(tool))?;
                Ok(json!({ "tool": self.view.tool, "previous": previous }))
            }
            Msg::View(view) => self.apply_view(view).map(|()| Value::Null),
        }
    }

    /// Says what a command did to the masters, with its button.
    pub(crate) fn tell(&mut self, told: crate::shell::every_master::Told) {
        self.notify(Told::both(&self.tongue, told.words.clone(), told.shown.clone()));
        if let Some(places) = &mut self.places {
            places.told = Some(told);
        }
    }

    /// Has the status line say `told`, which the window draws in its own language.
    pub(crate) fn notify(&mut self, told: Told) {
        self.status.clone_from(&told.english);
        self.told = Some(told);
    }

    /// What the reply of the command `id` calls for ([`notices::written`]).
    pub(crate) fn notice(&self, id: &str, reply: &Value) -> Option<Told> {
        notices::told(&self.tongue, self.session.font().ok(), id, reply)
    }

    /// One step of a change a place has open. Steps after its end, which a place posted before it heard of it, do nothing.
    fn change(&mut self, step: Preview) -> Result<(), String> {
        match step {
            Preview::Begin(label) => {
                self.end_change()?;
                crate::canvas::tools::apply::follow(self);
                if let Err(error) = self.session.begin(&label) {
                    crate::places::frame::change_ended(self);
                    return Err(error.to_string());
                }
                self.change_open = true;
                self.change_left_out = None;
                Ok(())
            }
            _ if !self.change_open => Ok(()),
            Preview::Update(command) => {
                let every = every_weight::everywhere(self, &command);
                self.change_left_out = every.as_ref().and_then(|every| every.told(&self.tongue));
                let command = every.map_or(command, |every| every.command);
                let mut params = if command.params.is_null() { json!({}) } else { command.params };
                crate::canvas::tools::options::off_grid(self, &command.id, &mut params);
                timing::time("preview", || self.session.preview(&command.id, &params)).map(drop).map_err(|e| format!("{}: {e}", command.id))
            }
            Preview::Commit => self.end_change(),
            Preview::Cancel => {
                self.change_open = false;
                let cancelled = self.session.cancel();
                crate::canvas::tools::apply::follow(self);
                cancelled.map_err(|e| e.to_string())
            }
        }
    }

    /// Commits the change a place has open, as one undo step. Whatever is about to change the font or the document
    /// comes through here first, so an open change is never lost or in the way.
    pub(crate) fn end_change(&mut self) -> Result<(), String> {
        if !std::mem::take(&mut self.change_open) {
            return Ok(());
        }
        crate::places::frame::change_ended(self);
        if self.session.interaction().is_none() {
            return Ok(());
        }
        let committed = self.session.commit();
        // The step belongs to the tab that shows now, whatever the message that ended the change shows next.
        crate::canvas::tools::apply::follow(self);
        if let Some(told) = self.change_left_out.take().filter(|_| committed.is_ok()) {
            self.notify(told);
        }
        committed.map(drop).map_err(|e| e.to_string())
    }

    /// Copies what each panel shows into its view model when the engine or the view state moved.
    pub fn project(&mut self) {
        crate::control::own(self, GlyphCraftApp::project_models);
    }

    fn project_models(&mut self) {
        // The window with places reads the font itself; the view models follow for what still needs them.
        if let Some(places) = &mut self.places {
            if !places.wants_old_models() {
                // A shortcut set in Settings works here too.
                shortcuts::refresh(self);
                self.project_commands();
                if self.native_menu.is_some() {
                    // The Mac's bar takes new rows only while it is closed, so they are made before it opens.
                    document_menu::refresh(self);
                    crate::shell::window::refresh_menu(self);
                    menu_states::refresh_master(self);
                }
                return;
            }
            places.old_models_due = false;
        }
        // The switches another host of the session flipped, before anything reads them.
        crate::shell::switches::mirror(self);
        // First: the Info box reads whether the image is still selected.
        crate::canvas::images::refresh(self);
        crate::canvas::bounding_box::refresh(self);
        crate::canvas::mark_cloud::refresh(self);
        // Before the stamp: the last answer of several passes projects the models again.
        models::incompatibility::scan(self);
        crate::shell::compare_fonts::start(self);
        crate::shell::compare_in_list::start(self);
        let stamp = Stamp::of(&self.session, self.view_revision);
        let mut cx = ProjectCx { session: &mut self.session, view: &self.view };
        let projected = timing::time("all", || self.models.project(stamp, &mut cx));
        self.models.project_indicators(projected, &mut cx);
        self.models.project_sweep(&mut cx);
        self.models.step_previews(&mut cx, &self.host);
        models::console::project(&mut self.models.console, &mut cx);
        self.models.project.project(&mut cx);
        models::palette::project(&mut self.models.palette, &mut cx, &self.tools, stamp);
        models::palette_modules::project(&mut self.models.modules, &mut cx);
        models::compare::project_fonts(&mut self.models.compare_fonts, &mut cx);
        models::text_preview::project(&mut self.models.text_preview, &mut cx, &self.host);
        models::color::project(&mut self.models.color, &mut cx, stamp);
        self.models.project_selections(&mut cx, stamp);
        self.models.project_probe(&self.view.selected().selection, stamp, &cx);
        crate::canvas::compatibility::refresh(self);
        if self.models.compat_scan.waiting()
            && let Some(ctx) = &self.window
        {
            ctx.request_repaint();
        }
        // Last: it takes the whole app, so `cx` must be done.
        timing::time("overlays", || crate::canvas::overlays::refresh(self));
        crate::shell::extensions::refresh(self);
        crate::canvas::reporters::refresh(self);
        crate::canvas::reference_font::refresh(self);
        crate::canvas::images::cells::refresh(self);
        crate::canvas::images::cells::space_center(self);
        timing::time("menus", || {
            shortcuts::refresh(self);
            self.project_commands();
            menus_dynamic::refresh(self);
            document_menu::refresh(self);
            menu_lists::refresh(self);
            crate::shell::window::refresh_menu(self);
            menu_states::refresh(self);
        });
    }

    /// Asks the commands again whether they can run, once the engine moved. Not while a change is shown: it ends before a
    /// command runs.
    fn project_commands(&mut self) {
        let engine = Stamp::of(&self.session, 0);
        if self.enabled_at != Some(engine) && self.session.interaction().is_none() {
            self.enabled_at = Some(engine);
            self.catalog.refresh(&self.session);
        }
    }

    /// The commands and keys of a frame.
    pub(crate) fn command_input(&self) -> craft::ui::runtime::commands::CommandInput {
        let commands = self.catalog.input();
        if self.places.is_some() {
            // Plain keys are the places' own; the old window's tool keys stay silent.
            return commands.played_keys(craft::ui::runtime::commands::PlayedKeys::new(|_, _| true));
        }
        commands
    }

    /// Gives craft's controls the sizes of the window with places, or their own.
    pub(crate) fn dress(&mut self, places: bool) {
        self.root.sizes = crate::places::theme::sizes(places, self.native_menu.is_none());
        if let Some(suite) = &mut self.suite {
            suite.remake_looks();
        }
    }

    /// Puts the chosen theme into `input`, and takes its colours for what the app draws without craft.
    fn follow_theme(&mut self, input: &mut FrameInput) {
        let (Some(suite), Some(ctx)) = (&mut self.suite, &self.window) else { return };
        let kept = suite::Ours::stored(self.session.settings());
        suite.set_ours(kept.clone());
        suite.frame(ctx, input);
        if *suite.ours() != kept
            && let Err(e) = suite.ours().store(self.session.settings_mut())
        {
            log::warn!("the choice of GlyphCraft's own theme was not kept: {e}");
        }
        self.root = input.root.clone();
        crate::places::tokens::set_sizes(self.root.density, self.root.text_size);
        if let Some(suite::Shown { looks, light }) = suite.looks(ctx, &self.root)
            && (looks != self.view.looks || self.view.light_theme.as_ref() != Some(&light))
        {
            self.view.looks = looks;
            self.view.light_theme = Some(light);
            self.view_changed();
        }
    }

    /// Records whether the window is drawn dark; the canvas colours and the Always use Light Mode scopes follow it.
    pub fn set_system_dark(&mut self, dark: bool) {
        if self.view.system_dark != dark {
            self.view.system_dark = dark;
            self.view_revision += 1;
        }
    }

    /// Records a change to view state that a projection reads, made outside [`ViewMsg`] (a shell command).
    pub fn view_changed(&mut self) {
        self.view_revision += 1;
    }

    fn apply_view(&mut self, msg: ViewMsg) -> Result<(), String> {
        // Which cells are in view changes no model by itself.
        if let ViewMsg::UncheckedCells(glyphs) = msg {
            self.models.compat_scan.ask(glyphs);
            return Ok(());
        }
        self.view_revision += 1;
        match msg {
            ViewMsg::SelectTool(tool) => {
                self.view.tool = tool;
                return crate::canvas::tools::apply::select_tool(self, tool);
            }
            ViewMsg::ToolsLastUsed(last_used) => {
                if *self.view.tools_last_used != last_used {
                    *self.view.tools_last_used = last_used;
                }
            }
            ViewMsg::SelectForNext(selection) => crate::canvas::tools::apply::select_for_next(self, *selection),
            ViewMsg::SelectGlyph(glyph) => {
                self.tab(TabAct::Glyph(glyph));
            }
            ViewMsg::Agents(change) => return crate::control::agents::change(self, change),
            ViewMsg::TogglePanel(panel) => dock::toggle(&mut self.view.workspace, panel),
            ViewMsg::LayerMenu(row) => self.view.layers.menu_row = row,
            ViewMsg::TextPreviewArea(area) => self.view.text_preview.area = area,
            ViewMsg::SidebarMenu(path) => self.view.sidebar.menu_row = path,
            ViewMsg::FeatureCompletion(ask) => self.view.font_info.features.completion = ask,
            ViewMsg::FeatureDraft(draft) => typed::drafted(self, draft),
            ViewMsg::FeatureLeft(draft) => return typed::left(self, draft),
            ViewMsg::FeaturePut(id) => return typed::put(self, id),
            ViewMsg::FeatureDiscard(id) => typed::discard(self, id),
            ViewMsg::FeatureCaretPlaced => self.view.font_info.features.caret = None,
            ViewMsg::FeatureJumped => self.view.font_info.features.jump = None,
            ViewMsg::FeatureFilter(filter) => self.view.font_info.features.filter = filter,
            ViewMsg::FeatureNotesHeight(height) => {
                self.view.font_info.features.notes_height = Some(height).filter(|h| h.is_finite() && *h > 0.0);
            }
            ViewMsg::FeatureExpanded(shown) => self.view.font_info.features.expanded = shown,
            ViewMsg::FeaturePreview(ask) => self.view.font_info.features.preview = ask,
            ViewMsg::FeatureFind(find) => self.view.font_info.features.find = find,
            ViewMsg::FontViewSearchFocused => self.view.font_view.focus_search = false,
            ViewMsg::UncheckedCells(_) => {}
            ViewMsg::FontViewCell(draft) => self.view.font_view.draft = draft,
            ViewMsg::FontViewEditCell(column) => self.view.font_view.edit_cell = column,
            ViewMsg::FontViewNextCell { glyph, column } => self.next_cell(glyph, column),
            ViewMsg::FontViewRevealed => self.view.font_view.reveal = None,
            ViewMsg::Bitmap(input) => return crate::shell::bitmap_editor::input(self, input),
        }
        Ok(())
    }

    /// The message a fired command posts. `tool.select` with a `tool` parameter makes that tool current; one naming no
    /// tool goes to the shell command, which refuses it.
    pub fn route(command: CommandRef) -> Msg {
        match catalog::kind(&command.id) {
            Kind::Tool(own) => match catalog::chosen_tool(own, &command) {
                Ok(tool) => Msg::View(ViewMsg::SelectTool(tool)),
                Err(_) => Msg::Shell(command),
            },
            Kind::Shell => Msg::Shell(command),
            Kind::Engine => Msg::Run(command),
        }
    }
}

impl GlyphCraftApp {
    /// A command the person fired (menu item, shortcut): posts what [`Self::fired`] gives, or leaves its failure in
    /// the status line.
    pub(crate) fn fire(&mut self, command: CommandRef) {
        crate::places::frame::outside_command(self);
        match self.fired(command) {
            Ok(Some(msg)) => self.sent.push(msg),
            Ok(None) => {}
            Err(error) => {
                self.status_failed = true;
                self.status = error;
            }
        }
    }

    /// What a command the person fired (menu item, shortcut, `ui.menu.invoke`) runs: an engine command takes its
    /// targets from the selection ([`Self::with_targets`]); one that has a dialog and was fired without parameters
    /// opens the dialog on those targets instead of running. `None` when the click was handled here: a question or
    /// dialog opened, or text mode posted its edits.
    pub(crate) fn fired(&mut self, command: CommandRef) -> Result<Option<Msg>, String> {
        let command = catalog::own_command(command);
        // Quit and Close with unsaved work, and New from Glyph Sets from the menu, ask first.
        if close::fired(self, &command) || crate::shell::start::fired(self, &command) || crate::places::commands::fired(self, &command) {
            return Ok(None);
        }
        let msg = match GlyphCraftApp::route(command) {
            Msg::Run(fired) => {
                // Text mode's Edit menu acts on the text.
                if let Some(result) = crate::canvas::text::edit::fired(self, &fired) {
                    self.sent.extend(result?);
                    return Ok(None);
                }
                if let Some(why) = targets::between_masters(self, &fired) {
                    return Err(why);
                }
                // An extension's menu row fills in the filter or macro it runs.
                let fired = menus_dynamic::fill_targets(self, fired)?;
                // A row that gives its command a word gets the targets; a selection an item cannot take refuses it.
                let fired = menu_variants::fill(self, fired)?;
                if (fired.params.is_null() || fired.params.as_object().is_some_and(Map::is_empty))
                    && let Some(spec) = glyphcraft_engine::find_command(&fired.id)
                    && let Some(why) = menu_variants::refused(self, spec)
                {
                    return Err(why);
                }
                let targeted = self.with_targets(fired.clone());
                let targeted = clipboard::whole_glyph(self, &fired, targeted);
                let Some(command) = clipboard::fired(self, targeted) else { return Ok(None) };
                let chosen = self.targets_chosen();
                // A batch is no target list for the dialog, which then reads the selection itself.
                let targets = match &command.params {
                    Value::Object(m) if command.id == fired.id && chosen => m.clone(),
                    _ => Map::new(),
                };
                if crate::dialogs::after::fired(self, &fired.id, &fired.params, &targets) {
                    return Ok(None);
                }
                if let Some(why) = self.refused(&fired, &command) {
                    return Err(why);
                }
                Msg::Run(command)
            }
            other => other,
        };
        Ok(Some(msg))
    }
}

/// Whether `msg` may change the font or the documents, which an open change of a place must not be in the way of.
fn ends_change(msg: &Msg) -> bool {
    match msg {
        Msg::Run(command) | Msg::Shell(command) => {
            glyphcraft_engine::find_command(&command.id).is_none_or(|spec| spec.journal) && crate::shell::getters::find(&command.id).is_none()
        }
        Msg::Tool(input) => !input.passes_by(),
        Msg::Preview(_) | Msg::For(..) | Msg::Show(_) => true,
        // An `Ask` runs its command as one of the first two; `Change` looks after itself.
        Msg::Ask(_) | Msg::Change(_) | Msg::View(_) => false,
    }
}

/// What the status line says when a glyph command is fired with no glyph shown and none selected in Font View.
pub(crate) fn select_glyph_first(id: &str) -> String {
    let label = glyphcraft_engine::find_command(id).map_or(id, |spec| spec.label);
    format!("{label}: select a glyph first")
}

/// What stands before the error when `msg` fails: the id of its command, or what a batch calls itself.
fn failing_name(msg: &Msg) -> Option<String> {
    let id = msg.command_id()?;
    let params = match msg {
        Msg::Run(command) => &command.params,
        Msg::Ask(question) => &question.command.params,
        Msg::For(_, inner) => return failing_name(inner),
        _ => return Some(id.to_owned()),
    };
    let label = params.get("label").and_then(Value::as_str).filter(|label| id == targets::BATCH && !label.is_empty());
    Some(label.unwrap_or(id).to_owned())
}

/// `error` with `name` ([`failing_name`]) in front.
fn with_name(name: Option<String>, error: String) -> String {
    match name {
        Some(name) => format!("{name}: {error}"),
        None => error,
    }
}

/// One rail slot per tool group, in toolbar order; a tool without a group has a slot of its own.
fn tool_slots() -> Vec<ToolSlot<&'static str>> {
    let mut slots: Vec<(&'static str, Vec<RailTool<&'static str>>)> = Vec::new();
    for tool in glyphcraft_tools::TOOLS {
        let rail_tool = RailTool::new(tool.id, CommandRef::new(format!("{TOOL_PREFIX}{}", tool.id)));
        match slots.iter_mut().find(|(group, _)| !tool.group.is_empty() && *group == tool.group) {
            Some((_, tools)) => tools.push(rail_tool),
            None => slots.push((tool.group, vec![rail_tool])),
        }
    }
    slots.into_iter().zip(0u32..).map(|((_, tools), id)| ToolSlot::new(id, tools)).collect()
}

/// Whether the command `id` changes nothing: a query of the engine or a getter of the window.
pub(crate) fn only_reads(id: &str) -> bool {
    glyphcraft_engine::find_command(id).is_some_and(|spec| !spec.journal) || crate::shell::getters::find(id).is_some()
}

impl GlyphCraftApp {
    /// The commands that keys, buttons and menus fired in the last frame.
    fn take_fired(&mut self, fired: Vec<Fired>) {
        for fired in fired {
            let by_key = fired.source == FireSource::Key;
            // A macro's or a filter module's shortcut and a numbered one fire a catalog definition of their own; the
            // id of a numbered one holds the parameters.
            let module = self.catalog.module_keys().iter().find(|key| key.is(&fired.command.id)).map(|key| (key.chord, key.command.clone()));
            let of_shortcut = by_key || module.is_some();
            let command = match module {
                // Another command the user gave the combination may come first.
                Some((chord, command)) if by_key => shortcuts::pressed_command(self, &chord).unwrap_or(command),
                Some((_, command)) => command,
                None => catalog::own_command(craft_ext::ui::runtime::commands::fired_command(fired.command)),
            };
            // A key of craft's for a command the app lacks does nothing.
            if by_key && !catalog::known(&command.id) {
                log::debug!("no command for the key of {}", command.id);
                continue;
            }
            // A key fires only the commands whose shortcut works where the window is (a tool's keys not in Font View).
            // Another one may have the same key there.
            let command = if by_key && !catalog::shortcut_works(&command.id, self.font_view_shows(), self.view.tool) {
                let Some(other) = shortcuts::instead(self, &command) else { continue };
                other
            } else {
                command
            };
            if let Some(why) = shortcuts::gone(self, &command).filter(|_| of_shortcut) {
                self.status = why;
                continue;
            }
            // A spacing or kerning key pressed while a button has the keyboard acts on the text as it does on the canvas.
            if by_key && let Some(id) = crate::canvas::text::input::side_shortcut(&command.id) {
                if fired.phase != FirePhase::Release
                    && !crate::places::frame::covered::keeps_from(self, &command, fired.source)
                    && let Err(error) = crate::canvas::text::input::shortcut(self, id)
                {
                    self.status = error;
                }
                continue;
            }
            // craft lets these commands through from every dialog. While one waits for an answer they do nothing.
            if self.dialogs.modal && catalog::is_for_the_file(&command.id) {
                continue;
            }
            // A held tool key fires again on release; the tool stays.
            if fired.phase != FirePhase::Release
                && !crate::dialogs::windows::closes_window(self, &command, fired.source)
                && !crate::places::frame::close_page::closes_page(self, &command, fired.source)
                && !crate::places::frame::own_print::prints_page(self, &command, fired.source)
                && !clipboard::to_focused_list(self, &command, by_key)
                && !crate::places::frame::covered::keeps_from(self, &command, fired.source)
                && !(by_key && crate::places::commands::deletes_aside(self, &command))
            {
                self.fire(command);
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl craft_ext::ui::shell::app::WindowApp for GlyphCraftApp {
    fn frame_ended(&mut self, window: &eframe::Frame) {
        let (Some(panels), Some(ctx)) = (self.file_panels.as_mut(), self.window.as_ref()) else { return };
        // Where the system shows no panel on `window`, the app's own file chooser opens on the main window.
        let opened = craft::ui::shell::WindowDialogs::of(ctx, &craft::ui::runtime::env::WindowKey::main()).with(|host| {
            let before = host.openings().len();
            panels.pump_with(host, Some(window));
            host.openings().len() > before
        });
        // The dialogs of this frame are drawn already.
        if opened {
            ctx.request_repaint();
        }
    }
}

impl ShellApp for GlyphCraftApp {
    fn frame_input(&mut self) -> FrameInput {
        native_menu::poll(self);
        tongue::follow(self);
        crate::places::shared::labels::follow(self);
        // In the window with places the paper moves under the pointer, also while a number in a pane has the keyboard.
        let root = self.root.clone().tooltips(self.tooltips.show).pointer_scoped_field_wheel(self.places.is_some());
        let mut input = FrameInput::new(root).host(Arc::clone(&self.host)).commands(self.command_input());
        self.follow_theme(&mut input);
        crate::places::kit::way::set(input.root.direction);
        input
    }

    fn output(&mut self, mut output: FrameOutput) {
        if let Some(suite) = &mut self.suite {
            suite.take_dropped(&mut output);
        }
        crate::control::fired(self, output.fired, GlyphCraftApp::take_fired);
    }

    fn opened(&mut self, ctx: &egui::Context, requests: Vec<craft::platform::open::Intake>) {
        open::requested(self, ctx, requests);
    }

    fn logic(&mut self, ctx: &egui::Context) {
        if self.window.is_none() {
            self.window = Some(ctx.clone());
        }
        if ctx.viewport_id() == egui::ViewportId::ROOT && ctx.current_pass_index() == 0 {
            #[cfg(not(target_arch = "wasm32"))]
            timing::frame(craft_ext::ui::shell::app::last_frame(ctx));
            #[cfg(target_arch = "wasm32")]
            timing::frame(None);
        }
        craft_ext::ui::runtime::keys::commands::install(ctx);
        craft_ext::ui::runtime::clicks::install(ctx);
        // Edit says it for its own Text tool.
        craft_ext::ui::runtime::keys::gate::writing(ctx, crate::canvas::text::text_mode(&self.view));
        native_menu::run_clicks(self, ctx);
        self.set_system_dark(appearance::system_dark(&self.root, ctx));
        crate::control::own(self, |app| {
            models::text_preview::logic(&mut app.models.text_preview, ctx);
            models::preview::logic(&app.models.preview_cache, ctx);
            crate::shell::feature_work::logic(app, ctx);
            crate::shell::export_names::logic(app, ctx);
        });
        crate::dialogs::print::logic(self, ctx);
        dropped::take(self, ctx);
        crate::shell::disk_watch::logic(self, ctx);
        document_menu::on_focus(self, ctx);
        crate::control::own(self, |app| crate::canvas::images::logic(app, ctx));
        crate::control::logic(self, ctx);
        open::take_dropped(self, ctx);
        crate::canvas::images::drop::take(self, ctx);
        crate::control::own(self, |app| {
            crate::shell::font_audit::logic(app, ctx);
            crate::shell::axis_sweep::logic(app, ctx);
        });
        startup::poll_folders(self, ctx);
        if clipboard::finish_pdf(self) {
            ctx.request_repaint_after(clipboard::READ_POLL);
        }
        timing::time("commands", || crate::control::drain(self));
        // Dialogs run some commands without a message.
        if self.session.extensions().recording.is_some() {
            self.session.extensions_mut().choice = Some(targets::choice(self));
        }
        if let Some(mut hook) = self.frame_hook.take() {
            if let Some(after) = hook.frame(self) {
                ctx.request_repaint_after(after);
            }
            self.frame_hook = Some(hook);
        }
        if let Some(again) = recovery::tick(self, ctx) {
            ctx.request_repaint_after(again);
        }
        if let Some(again) = user_store::save(self) {
            ctx.request_repaint_after(again);
        }
        self.catalog.speak(&self.tongue);
        native_menu::sync(self, ctx);
        close::settle(self, ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        timing::time("window", || {
            crate::control::act(self, |app| {
                if app.places.is_some() {
                    crate::places::frame::show(app, ui);
                } else {
                    crate::shell::show(app, ui);
                }
            });
        });
        if ui.ctx().viewport_id() == egui::ViewportId::ROOT {
            self.dialogs.modal = crate::dialogs::windows::note_modal(ui.ctx());
            crate::dialogs::windows::keep_on_screen(ui.ctx());
        }
        self.tooltips.after_pass(ui.ctx());
        crate::control::after_ui(self, ui.ctx());
    }

    fn close_requested(&mut self) -> CloseDecision {
        let decision = crate::control::act(self, |app| {
            if let Err(error) = app.end_change() {
                log::warn!("{error}");
            }
            close::close_requested(app)
        });
        if decision == CloseDecision::Close {
            user_store::flush(self);
            recovery::finish(self);
        }
        decision
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod menu_order_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod active_layer_tests;
