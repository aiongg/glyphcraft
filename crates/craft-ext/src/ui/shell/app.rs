//! The desktop app runner with the connected monitors and the graphics adapter. Meant for `ui-shell/src/shell/app.rs`
//! (craft-ui-shell).
//!
//! craft's `app::run` takes its window services before eframe's window exists, so it cannot be given the ones that list
//! the monitors (`embed::listed_monitors`), and floating dock windows are placed against no monitor. It also keeps
//! eframe's renderer to itself, so an app cannot name the adapter it draws with. [`run`] is the same runner over craft's
//! public pieces with both. In craft, `app::run` would list the monitors itself and hand `make` the adapter.

use std::error::Error;
use std::sync::{Arc, PoisonError};

use craft::ui::InstallSpec;
use craft::ui::fonts::{I18nScripts, UiFonts};
use craft::ui::runtime::env::SystemReader;
use craft::ui::runtime::frame::request_repaint_after;
use craft::ui::runtime::motion;
use craft::ui::shell::app::{AppSpec, ShellApp, native_options, restore_position_with_defaults};
use craft::ui::shell::embed;
use craft::window::restore::MAIN;
use egui::Context;

/// The graphics adapter the window draws with, as the renderer reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adapter {
    /// The graphics API (`vulkan`, `metal`, `dx12`, `gl`).
    pub backend: String,
    /// The GPU's or the software renderer's name.
    pub name: String,
}

/// Opens the root window with `icon` and runs `make`'s app until it closes, as craft's `app::run` does, with the
/// connected monitors known. `make` gets the adapter the window draws with, `None` when the renderer reports none.
pub fn run<A: ShellApp + 'static>(
    mut spec: AppSpec,
    icon: Option<egui::IconData>,
    make: impl FnOnce(&Context, Option<Adapter>) -> A + 'static,
) -> eframe::Result {
    if let Some(icon) = icon {
        spec.icon = Some(Arc::new(icon));
    }
    let options = native_options(&spec);
    let title = spec.app_id.clone();
    eframe::run_native(&title, options, Box::new(create(spec, make)))
}

/// eframe's `App` over a `ShellApp`, as craft's own driver is.
struct Driver<A> {
    app: A,
}

impl<A: ShellApp> eframe::App for Driver<A> {
    fn raw_input_hook(&mut self, ctx: &Context, _: &mut egui::RawInput) {
        embed::before_input(ctx, |output| {
            self.app.output(output);
            self.app.frame_input()
        });
    }

    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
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
    }
}

/// Installs the runtime on eframe's context, puts the root window within reach, then builds the app with `make`.
fn create<A: ShellApp + 'static>(
    spec: AppSpec,
    make: impl FnOnce(&Context, Option<Adapter>) -> A + 'static,
) -> impl FnOnce(&eframe::CreationContext<'_>) -> Result<Box<dyn eframe::App>, Box<dyn Error + Send + Sync>> {
    move |cc| {
        let saved = spec.placement.lock().unwrap_or_else(PoisonError::into_inner).get(MAIN);
        if let (Some(window), Some(saved)) = (cc.winit_window(), &saved) {
            restore_position_with_defaults(window, saved, &spec.defaults);
        }
        let ctx = cc.egui_ctx.clone();
        let system = SystemReader::start(move || ctx.request_repaint());
        let mut install = InstallSpec::new(spec.shell_info, embed::listed_monitors(cc)).placement(spec.placement).system(system).app_id(spec.app_id);
        if let Some(decision) = spec.frame {
            install = install.frame(decision);
        }
        if spec.stories {
            install = install.stories();
        }
        install = install.open_links(craft::platform::open::open_external);
        // The suite's interface face; an app that installs its own fonts in `make` replaces it.
        let fonts = UiFonts::new(&I18nScripts);
        embed::install(&cc.egui_ctx, install, &fonts).map_err(|error| format!("the runtime could not be installed: {error}"))?;
        let adapter = cc.wgpu_render_state.as_ref().map(|state| {
            let info = state.adapter.get_info();
            Adapter { backend: info.backend.to_str().to_owned(), name: info.name }
        });
        Ok(Box::new(Driver { app: make(&cc.egui_ctx, adapter) }))
    }
}
