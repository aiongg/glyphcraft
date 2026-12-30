//! The desktop app runner with the connected monitors and the graphics adapter. Meant for `ui-shell/src/shell/app.rs`
//! (craft-ui-shell).
//!
//! craft's `app::run` takes its window services before eframe's window exists, so it cannot be given the ones that list
//! the monitors (`embed::listed_monitors`), and floating dock windows are placed against no monitor. It also keeps
//! eframe's renderer to itself, so an app cannot name the adapter it draws with, and its `ShellApp` never sees the window,
//! which the file panels need. [`run`] is the same runner over craft's public pieces with all three. In craft, `app::run`
//! would list the monitors itself, hand `make` the adapter and give the window at the end of a frame.
//!
//! The files macOS asks the app to open (Finder, Open With, a drop on the Dock icon) and its request to quit reach
//! [`ShellApp::opened`] as with craft's runner. The files of the command line do not: the app reads its own arguments.

use std::error::Error;
use std::sync::{Arc, OnceLock, PoisonError};

use craft::host::Wake;
use craft::platform::open::{FileIntake, OsRequests, listen};
use craft::ui::InstallSpec;
use craft::ui::fonts::{Family, FontRef, I18nScripts, SEMIBOLD, UiFonts};
use craft::ui::runtime::env::SystemReader;
use craft::ui::runtime::frame::request_repaint_after;
use craft::ui::runtime::motion;
use craft::ui::shell::app::{AppSpec, ShellApp, native_options, restore_position_with_defaults};
use craft::ui::shell::embed;
use craft::window::restore::MAIN;
use egui::{Context, FontProvider, Id};

use crate::ui::runtime::hints::WindowHints;
use crate::ui::runtime::keys::gate::KeyGate;

/// The graphics adapter the window draws with, as the renderer reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adapter {
    /// The graphics API (`vulkan`, `metal`, `dx12`, `gl`).
    pub backend: String,
    /// The GPU's or the software renderer's name.
    pub name: String,
}

/// Where [`last_frame`] is kept.
const LAST_FRAME: &str = "craft_ext.shell.lastFrame";

/// How long the window's thread worked on the frame before this one, painting too and waiting for the screen left out, in
/// seconds; `None` in the first frames and without a desktop window.
pub fn last_frame(ctx: &Context) -> Option<f32> {
    ctx.data(|data| data.get_temp(Id::unique(LAST_FRAME)))
}

/// An app that shows file panels on its window.
pub trait WindowApp: ShellApp {
    /// The end of a frame, with the root window: here the waiting file panels show (`FilePanels::pump`). macOS shows a Save
    /// panel as a sheet, on this window and nowhere else.
    fn frame_ended(&mut self, window: &eframe::Frame);

    /// The input of a window before anything reads it.
    fn raw_input(&mut self, _: &Context, _: &mut egui::RawInput) {}
}

/// Opens the root window with `icon` and runs `make`'s app until it closes, as craft's `app::run` does, with the
/// connected monitors known. The interface is written in `faces`, regular and semibold, or in the suite's face. `make` gets the adapter the window draws with, `None` when the renderer reports none.
pub fn run<A: WindowApp + 'static>(
    spec: AppSpec,
    icon: Option<egui::IconData>,
    faces: Option<[egui::FontData; 2]>,
    make: impl FnOnce(&Context, Option<Adapter>) -> A + 'static,
) -> eframe::Result {
    run_after(spec, icon, faces, None, |_| {}, make)
}

/// [`run`], with `first` run on the context before the runtime is installed: a plugin added there reads the input first.
/// `others` is asked for a font for the characters the interface face lacks, in place of craft's lookup among the installed
/// fonts.
pub fn run_after<A: WindowApp + 'static>(
    mut spec: AppSpec,
    icon: Option<egui::IconData>,
    faces: Option<[egui::FontData; 2]>,
    others: Option<Arc<dyn FontProvider>>,
    first: impl FnOnce(&Context) + 'static,
    make: impl FnOnce(&Context, Option<Adapter>) -> A + 'static,
) -> eframe::Result {
    if let Some(icon) = icon {
        spec.icon = Some(Arc::new(icon));
    }
    let mut options = native_options(&spec);
    // A windowless root has no window to give the icon to; the Dock of a Mac still takes it from there.
    if let Some(icon) = &spec.icon {
        options.viewport.icon = Some(Arc::clone(icon));
    }
    let title = spec.app_id.clone();
    // Before the event loop starts, so that the request that launched the app is caught.
    let requests = Requests::listen();
    eframe::run_native(&title, options, Box::new(create(spec, requests, faces, others, first, make)))
}

/// What the system asks of the running app. A request that arrives before the window exists is taken in its first frame.
struct Requests {
    intake: FileIntake,
    ctx: Arc<OnceLock<Context>>,
    _listening: OsRequests,
}

impl Requests {
    fn listen() -> Requests {
        let ctx: Arc<OnceLock<Context>> = Arc::default();
        let woken = Arc::clone(&ctx);
        let (intake, sender) = FileIntake::new(Wake::new(move || {
            if let Some(ctx) = woken.get() {
                ctx.request_repaint();
            }
        }));
        Requests { intake, ctx, _listening: listen(sender) }
    }
}

/// eframe's `App` over a `ShellApp`, as craft's own driver is.
struct Driver<A> {
    app: A,
    requests: Requests,
}

impl<A: WindowApp> eframe::App for Driver<A> {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        self.app.raw_input(ctx, raw);
        embed::before_input(ctx, |output| {
            self.app.output(output);
            self.app.frame_input()
        });
    }

    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        if let Some(seconds) = frame.info().cpu_usage {
            ctx.data_mut(|data| data.insert_temp(Id::unique(LAST_FRAME), seconds));
        }
        let requests = self.requests.intake.take();
        if !requests.is_empty() {
            self.app.opened(ctx, requests);
        }
        self.app.logic(ctx);
        let now = motion::now();
        if let Some(due) = self.app.tick(now) {
            request_repaint_after(ctx, due.saturating_duration_since(now).as_secs_f64());
        }
        embed::logic(ctx, || self.app.close_requested());
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        embed::before_ui(ui.ctx(), frame);
        self.app.ui(ui);
        self.app.frame_ended(frame);
    }
}

/// Installs the runtime on eframe's context, puts the root window within reach, then builds the app with `make`.
fn create<A: WindowApp + 'static>(
    spec: AppSpec,
    requests: Requests,
    faces: Option<[egui::FontData; 2]>,
    others: Option<Arc<dyn FontProvider>>,
    first: impl FnOnce(&Context) + 'static,
    make: impl FnOnce(&Context, Option<Adapter>) -> A + 'static,
) -> impl FnOnce(&eframe::CreationContext<'_>) -> Result<Box<dyn eframe::App>, Box<dyn Error + Send + Sync>> {
    move |cc| {
        let saved = spec.placement.lock().unwrap_or_else(PoisonError::into_inner).get(MAIN);
        if let (Some(window), Some(saved)) = (cc.winit_window(), &saved) {
            restore_position_with_defaults(window, saved, &spec.defaults);
        }
        let _ = requests.ctx.set(cc.egui_ctx.clone());
        let ctx = cc.egui_ctx.clone();
        let system = SystemReader::start(move || ctx.request_repaint());
        let mut install = InstallSpec::new(spec.shell_info, embed::listed_monitors(cc)).placement(spec.placement).system(system).app_id(spec.app_id);
        if let Some(decision) = spec.frame {
            install = install.frame(decision);
        }
        if spec.windowless_root {
            install = install.windowless_root();
        }
        if spec.stories {
            install = install.stories();
        }
        install = install.open_links(craft::platform::open::open_external);
        // The suite's interface face; an app that installs its own fonts in `make` replaces it.
        let mut fonts = UiFonts::new(&I18nScripts);
        if let Some([regular, semibold]) = faces {
            fonts = fonts
                .app_face("ui", regular, &[FontRef::proportional()])
                .app_face("ui-semibold", semibold, &[FontRef::named(SEMIBOLD)])
                .family(Family::named(SEMIBOLD).weight(600));
        }
        if let Some(others) = others {
            fonts = fonts.system_provider(others);
        }
        // Plugins see the input in the order they were added, and the runtime takes the keys out of it.
        first(&cc.egui_ctx);
        cc.egui_ctx.add_plugin(KeyGate::default());
        cc.egui_ctx.add_plugin(WindowHints::default());
        embed::install(&cc.egui_ctx, install, &fonts).map_err(|error| format!("the runtime could not be installed: {error}"))?;
        let adapter = cc.wgpu_render_state.as_ref().map(|state| {
            let info = state.adapter.get_info();
            Adapter { backend: info.backend.to_str().to_owned(), name: info.name }
        });
        Ok(Box::new(Driver { app: make(&cc.egui_ctx, adapter), requests }))
    }
}

#[cfg(test)]
mod tests {
    use craft::ui::fonts::system_font_provider;

    /// The interface face has no U+2318 (Command), U+2325 (Option) or U+2303 (Control): without the installed fonts they
    /// draw as boxes, and so does every letter of a script the face lacks.
    #[test]
    fn the_installed_fonts_are_asked_for_what_the_interface_face_lacks() {
        assert!(system_font_provider("en").is_some(), "craft is built without `ui-system_fonts`");
    }

    /// The signs of a Mac's modifier keys draw in the families menus and buttons are written in.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_shortcut_draws_in_signs() {
        use craft::ui::fonts::{FontRef, I18nScripts, SEMIBOLD, Sample, UiFonts, missing_glyphs};
        let stack = UiFonts::new(&I18nScripts).stack();
        for family in [FontRef::proportional(), FontRef::named(SEMIBOLD)] {
            let missing = missing_glyphs(&stack, &family, [Sample::new("en", "a shortcut", "\u{2318}\u{2325}\u{21e7}\u{2303}")], true);
            assert!(missing.is_empty(), "{family:?}: {missing:?}");
        }
    }
}
