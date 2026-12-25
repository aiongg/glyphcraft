//! AI Agents: whether agents may use this window, on which port, in which folders, and what the command line tool does
//! while the app is closed. The words are those of the suite's page (`craft::automation::ui::agents`), whose rows for the
//! folders show only with the suite's `AI-MCP` flag; here they are always in force, so they always show.
//!
//! With the flag the switch is the ArtCraft Launcher's, for every app at once, and a line says so in its place.

use std::path::Path;

use craft::automation::agents::{AgentLinkStatus, WhenAppClosed};
use craft::automation::ui::agents::AgentsWords;
use craft::ui::runtime::env::Env;
use egui::{Rect, Sense, Ui, vec2};
use glyphcraft_host::agents::{APP_NAME, Saved};

use super::model::Model;
use super::words::PrefsWords;
use super::{Asked, rows};
use crate::app::{GlyphCraftApp, Msg, ViewMsg};
use crate::control::agents::{Agents, Change};
use crate::places::kit::panel::{self, Choice, List, Text};

/// The width of the field for the port.
const PORT: f32 = 160.0;
/// The most digits of a port, and one more, so that a longer number does not turn into a port.
const PORT_DIGITS: usize = 6;

/// What the section shows.
#[derive(Clone, Debug)]
pub struct AgentsModel {
    pub saved: Saved,
    pub status: AgentLinkStatus,
    /// The switch is the launcher's.
    pub launcher_decides: bool,
    /// The folder an empty setting stands for.
    pub default_folder: String,
}

impl AgentsModel {
    pub fn of(agents: &Agents) -> AgentsModel {
        AgentsModel {
            saved: agents.saved().clone(),
            status: agents.status().clone(),
            launcher_decides: agents.launcher_decides(),
            default_folder: agents.default_folder().map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default(),
        }
    }

    /// What gives every row its default, for those that differ from it. A switch that does not show stays as it is.
    pub fn resets(&self) -> Vec<Msg> {
        let standard = Saved::default();
        let (now, standard) = (&self.saved, &standard);
        let changes = [
            (now.consent != standard.consent && !self.launcher_decides, Change::Allow(standard.consent)),
            (now.settings.control_port != standard.settings.control_port, Change::Port(standard.settings.control_port)),
            (now.settings.read_root != standard.settings.read_root, Change::Read(standard.settings.read_root.clone())),
            (now.settings.write_root != standard.settings.write_root, Change::Write(standard.settings.write_root.clone())),
            (now.settings.when_app_closed != standard.settings.when_app_closed, Change::Closed(standard.settings.when_app_closed)),
        ];
        changes.into_iter().filter(|(differs, _)| *differs).map(|(_, change)| post(change)).collect()
    }

    /// How the connection stands; `None` while it is off and nothing is wrong.
    fn line(&self, words: &AgentsWords) -> Option<String> {
        let status = &self.status;
        if status.launch_flags {
            Some(words.managed.as_str().to_string())
        } else if let Some(problem) = &status.problem {
            Some(words.problem(problem, APP_NAME))
        } else if let Some(port) = status.port {
            Some(words.listening.fill(&[("port", &port.to_string())]))
        } else if status.starting {
            Some(words.starting.as_str().to_string())
        } else {
            // It says where the launcher has its switch.
            self.launcher_decides.then(|| words.off.as_str().to_string())
        }
    }
}

fn post(change: Change) -> Msg {
    Msg::View(ViewMsg::Agents(change))
}

/// The names of the rows, in the order they stand.
pub fn names(w: &PrefsWords, words: &AgentsWords) -> [String; 5] {
    [
        w.let_agents.as_str().to_string(),
        words.control_port.as_str().to_string(),
        words.read_root.as_str().to_string(),
        words.write_root.as_str().to_string(),
        words.when_closed.fill(&[("app", APP_NAME)]),
    ]
}

pub fn show(ui: &mut Ui, model: &Model, w: &PrefsWords, sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) {
    let Some(agents) = &model.agents else { return };
    let words = Env::of(ui).words::<AgentsWords>();
    let [allow, port, read, write, closed] = names(w, &words);
    let (settings, standard) = (&agents.saved.settings, Saved::default());
    let reset = |ui: &mut Ui, at: Rect, name: &str| rows::reset_button(ui, at, &format!("{}: {name}", w.reset.as_str()));

    if agents.launcher_decides {
        rows::note(ui, words.intro.as_str());
    } else {
        let on = agents.saved.consent;
        let cells = rows::labeled(ui, &allow, Some(w.let_agents_help.as_str()));
        let id = ui.scope_id().with("prefs.agents.allow");
        if rows::switch(ui, cells.control, id, &allow, on) {
            sent.push(post(Change::Allow(!on)));
        }
    }
    if let Some(line) = agents.line(&words) {
        rows::note(ui, &line);
    }

    let cells = rows::labeled(ui, &port, Some(w.agents_port_help.as_str()));
    let text = if settings.control_port == 0 { String::new() } else { settings.control_port.to_string() };
    let way = crate::places::kit::Way::of(cells.control);
    let logical = way.rect(cells.control);
    let at = way.rect(Rect::from_min_size(logical.min, vec2(logical.width().min(PORT), logical.height())));
    let field = Text::new(&port, Some(&text)).placeholder(w.automatic.as_str()).limit(PORT_DIGITS).guarded();
    // What is no number leaves the port as it is.
    let typed = field.show(ui, at).and_then(|typed| if typed.trim().is_empty() { Some(0) } else { typed.trim().parse().ok() });
    if let Some(number) = typed.filter(|number| *number != settings.control_port) {
        sent.push(post(Change::Port(number)));
    }
    if settings.control_port != standard.settings.control_port && reset(ui, cells.slot, &port) {
        sent.push(post(Change::Port(standard.settings.control_port)));
    }

    for (name, now, saves) in [(&read, &settings.read_root, false), (&write, &settings.write_root, true)] {
        let to = |folder: String| post(if saves { Change::Write(folder) } else { Change::Read(folder) });
        let cells = rows::labeled(ui, name, None);
        let id = ui.scope_id().with(("prefs.agents.folder", saves));
        let none = if agents.default_folder.is_empty() { words.none.as_str() } else { agents.default_folder.as_str() };
        let choose = format!("{}: {name}", w.agents_choose.as_str().trim_end_matches('…'));
        let (entered, pressed) = rows::path(ui, cells.control, id, name, now, none, &choose);
        sent.extend(entered.map(to));
        if pressed {
            asked.push(Asked::ChooseAgentsFolder { write: saves });
        }
        // The field shows the end of a long path or its beginning.
        let whole = if now.is_empty() { none } else { now.as_str() };
        ui.interact(rows::path_field(cells.control), id.with("whole"), Sense::hover()).on_hover_text(whole);
        if !now.is_empty() && reset(ui, cells.slot, name) {
            sent.push(to(String::new()));
        }
    }

    let cells = rows::labeled(ui, &closed, None);
    let choices = WhenAppClosed::ALL.map(|choice| {
        let words = match choice {
            WhenAppClosed::Launch => words.launch.fill(&[("app", APP_NAME)]),
            WhenAppClosed::Headless => words.headless.as_str().to_string(),
            WhenAppClosed::Error => words.ask.fill(&[("app", APP_NAME)]),
        };
        Choice::new(choice, words)
    });
    let picked = panel::salted(ui, "prefs.agents.closed", |ui| List::new(&closed, Some(&settings.when_app_closed), &choices).show(ui, cells.control));
    sent.extend(picked.map(|choice| post(Change::Closed(choice))));
    if settings.when_app_closed != standard.settings.when_app_closed && reset(ui, cells.slot, &closed) {
        sent.push(post(Change::Closed(standard.settings.when_app_closed)));
    }
}

/// Asks for the folder agents save to when `write`, else for the one they open from, beginning at the one there is.
pub fn choose(app: &mut GlyphCraftApp, write: bool) {
    let Some(agents) = &app.control.agents else { return };
    let settings = &agents.saved().settings;
    let now = if write { settings.write_folder() } else { settings.read_folder() };
    let now = now.or_else(|| agents.default_folder().map(Path::to_path_buf)).filter(|folder| folder.is_dir());
    let words = app.tongue.words::<AgentsWords>();
    let title = if write { words.write_root.as_str() } else { words.read_root.as_str() };
    let mut request = craft::host::PickRequest::folder("agents").title(title);
    if let Some(now) = now {
        request = request.directory(now);
    }
    let w = app.tongue.words::<PrefsWords>();
    app.picks.pick(&app.host, &app.session, request, w.no_picker.as_str(), move |path| {
        let folder = path.to_str()?.to_string();
        Some(post(if write { Change::Write(folder) } else { Change::Read(folder) }))
    });
}
