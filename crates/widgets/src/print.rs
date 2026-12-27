//! 13.3.1 Printing finished pages: the dialog with the printers of the system, for a part that has a PDF. Where there is no
//! printer, the pages open in the PDF viewer of the system, which can print them too.
//!
//! A part keeps `Option<Print>`, sets it with [`Print::new`] and calls [`Print::show`] in every frame until that gives `false`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use craft::print::ui::{Destination, Discover, Duplex, Feedback, Printer, Settings, State, Submission};
use craft::print::{Job, Scaling};
use craft::ui::contract::{Bind, ShowContainer as _};
use craft::ui::dialog::Dialog;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{RichText, Ui};
use glyphcraft_kit::{Cx, Look, gap, size};

/// Room for the names of printers.
const WIDTH: f32 = 430.0;

pub struct Print {
    /// The name of the job, and of the file for the viewer.
    title: String,
    pdf: Arc<[u8]>,
    state: State,
}

impl Print {
    pub fn new(title: impl Into<String>, pdf: Vec<u8>) -> Print {
        Print { title: title.into(), pdf: pdf.into(), state: State::default() }
    }

    /// Shows the dialog. `false` once it is closed or the pages are with the printer.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) -> bool {
        let discover: Discover = Box::new(printers);
        let buttons = vec![
            FooterButton::new("Cancel", DialogRole::Cancel),
            FooterButton::new("Open in PDF Viewer", DialogRole::Other),
            FooterButton::new("Print", DialogRole::Accept).enabled(self.state.ready()),
        ];
        let mut open = true;
        let state = &mut self.state;
        let shown = Dialog::new("Print".to_owned()).opened(Bind::bound(&mut open)).buttons(buttons).show(ui, |ui, _| {
            ui.set_width(WIDTH);
            state.run(ui, &discover);
            if let Some(said) = said(state.message.as_ref()) {
                ui.add_space(gap::S);
                ui.label(RichText::new(said).size(size::WORDS).color(Look::of(ui).quiet));
            }
        });
        if let Some(Feedback::Submitted(_)) = self.state.message {
            cx.say("The pages are with the printer.");
            return false;
        }
        match shown.picked {
            Some(0) => return false,
            Some(1) => match for_viewer(&self.title, &self.pdf) {
                Ok(path) => {
                    cx.open_file(path);
                    return false;
                }
                Err(e) => cx.say(format!("The pages can’t be opened: {e}")),
            },
            Some(_) => {
                // A refused job is one more press while the first is on its way.
                let _ = self.state.begin(submit(Arc::clone(&self.pdf), job(&self.title, &self.state.settings)));
            }
            None => return shown.closed.is_none(),
        }
        true
    }
}

fn said(message: Option<&Feedback>) -> Option<String> {
    Some(match message? {
        Feedback::FindingPrinters => "Looking for printers…".to_owned(),
        Feedback::NoPrinters => "This computer has no printer. The PDF viewer can show the pages.".to_owned(),
        Feedback::DiscoveryFailed => "The printers can’t be listed.".to_owned(),
        Feedback::Submitting => "Sending the pages to the printer…".to_owned(),
        Feedback::Failed(why) => format!("Not printed: {why}"),
        Feedback::WorkerStopped => "Not printed. Try again.".to_owned(),
        _ => return None,
    })
}

/// Asking for the printers and sending pages can wait on a device, so each has a thread of its own. When one can't start, its
/// channel closes, which the dialog reports.
fn beside<T: Send + 'static>(name: &str, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (send, receive) = channel();
    let run = move || {
        // Nobody waits any more when the dialog was closed.
        let _ = send.send(work());
    };
    if let Err(e) = std::thread::Builder::new().name(name.to_owned()).spawn(run) {
        log::warn!("{name}: {e}");
    }
    receive
}

fn printers() -> Receiver<Vec<Printer>> {
    beside("glyphcraft.printers", || {
        let found = craft::print::printer_queues();
        found.into_iter().map(|printer| Printer::new(printer.name).label(printer.description).is_default(printer.default)).collect()
    })
}

fn submit(pdf: Arc<[u8]>, job: Job) -> Submission {
    beside("glyphcraft.print", move || craft::print::submit(&pdf, &job).map_err(|e| e.to_string()))
}

/// The job for what is chosen. A page larger than the paper is shrunk to fit it.
fn job(title: &str, settings: &Settings) -> Job {
    let printer = match &settings.destination {
        Destination::Printer(name) => Some(name.clone()).filter(|name| !name.is_empty()),
        _ => None,
    };
    // What isn't chosen stays as the printer has it.
    let duplex = match settings.duplex {
        Some(Duplex::Off) => Some(craft::print::Duplex::Off),
        Some(Duplex::LongEdge) => Some(craft::print::Duplex::LongEdge),
        Some(Duplex::ShortEdge) => Some(craft::print::Duplex::ShortEdge),
        _ => None,
    };
    Job {
        printer,
        copies: settings.copies,
        collate: settings.collate,
        duplex,
        scaling: Scaling::ShrinkToFit,
        grayscale: settings.grayscale,
        title: title.to_owned(),
        ..Job::default()
    }
}

/// Writes the pages where the viewer can read them: a folder of this run in the system's folder for such files.
fn for_viewer(title: &str, pdf: &[u8]) -> std::io::Result<PathBuf> {
    let safe: String = title.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '-' }).take(80).collect();
    let folder: &Path = &std::env::temp_dir().join(format!("glyphcraft-{}", std::process::id()));
    std::fs::create_dir_all(folder)?;
    let path = folder.join(format!("{}.pdf", if safe.trim().is_empty() { "Pages" } else { safe.trim() }));
    std::fs::write(&path, pdf)?;
    Ok(path)
}
