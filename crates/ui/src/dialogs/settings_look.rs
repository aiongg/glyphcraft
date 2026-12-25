//! Settings › Appearance, first group: the theme, light or dark, size, text size, contrast and motion, for GlyphCraft or
//! for all apps of the family. The rows are craft's `AppearanceGroup`, the same in every app.
//!
//! What the person picks goes into a draft that the window shows at once and nothing keeps: OK keeps it, Cancel drops it
//! (`shell::settings`). Installing, removing and marking a theme change the family's library at once.

use craft::theme::variant::Tone;
use craft::theme_store::{AppearanceAction, AppearanceDraft, SuiteView};
use craft::ui::contract::{Bind, Show as _, ShowContainer as _};
use craft::ui::form::FieldGroup;
use craft::ui::notices::{Notice, NoticeAction, NoticeLayout};
use craft::ui::patterns::preferences::appearance::AppearanceGroup;
use craft::ui::runtime::env::Env;
use egui::Ui;

use super::settings_rows::{group, note};
use crate::app::GlyphCraftApp;
use crate::app::plain_text;
use crate::app::suite::Suite;
use crate::app::tongue::Tongue;

craft::ui::words! {
    /// The words around the theme group.
    pub struct LookWords {
        theme: "glyphcraftLook.theme" = "Theme";
        stays_here: "glyphcraftLook.staysHere" = "The other apps don't have GlyphCraft's own theme: they keep theirs.";
        conflict: "glyphcraftLook.conflict" = "Another app changed the theme";
        apply_mine: "glyphcraftLook.applyMine" = "Apply Mine";
        dismiss: "glyphcraftLook.dismiss" = "Dismiss";
        not_kept: template "glyphcraftLook.notKept" = "The theme couldn't be saved: {why}";
        retry: "glyphcraftLook.retry" = "Retry";
    }
}

/// What a click in the group asks the app for, beside the draft.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Library(AppearanceAction),
    ApplyMine,
    Retry,
    Dismiss,
}

/// The group's state in the dialog.
#[derive(Default)]
pub struct LookGroup {
    /// The choices and the themes; `None` shows nothing.
    view: Option<SuiteView>,
    draft: AppearanceDraft,
    /// The draft as the app last had it.
    synced: AppearanceDraft,
    conflict: bool,
    failure: Option<String>,
    asked: Vec<Asked>,
}

impl LookGroup {
    /// Gives the app what the person picked, shows it, and takes what there is to show.
    pub fn sync(&mut self, app: &mut GlyphCraftApp) {
        let Some(suite) = &mut app.suite else { return };
        let state = &mut app.view.settings;
        if self.draft != self.synced {
            state.draft = self.draft.clone();
        }
        for asked in self.asked.drain(..) {
            match asked {
                Asked::Library(action) => {
                    if let Err(why) = suite.run(action) {
                        app.status = why.to_string();
                    }
                }
                Asked::ApplyMine => suite.apply_mine(),
                Asked::Retry => suite.retry(),
                Asked::Dismiss => suite.dismiss(),
            }
        }
        if let Some(theme) = suite.take_imported() {
            state.draft.change = std::mem::take(&mut state.draft.change).then(theme);
            state.section = "appearance".to_string();
        }
        suite.preview(Some(&state.draft));
        self.draft = state.draft.clone();
        self.synced = state.draft.clone();
        self.view = Some(suite.view());
        self.conflict = suite.conflict();
        self.failure = suite.failure().map(ToString::to_string);
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let LookGroup { view, draft, conflict, failure, asked, .. } = self;
        let Some(view) = view else { return };
        let (words, t) = (Env::of(ui).words::<LookWords>(), Tongue::of(ui));
        group(ui, "theme", &words.theme, |ui| {
            let _ = FieldGroup::new(words.theme.clone()).show(ui, |ui, _| {
                if let Some(action) = AppearanceGroup::new(view, Bind::bound(draft)).show(ui).action {
                    asked.push(Asked::Library(action));
                }
            });
            if Suite::stays_here(draft) {
                note(ui, &words.stays_here);
            }
            if *conflict {
                let notice = Notice::new(Tone::Warn, words.conflict.clone()).layout(NoticeLayout::Inline);
                let notice = notice.action(NoticeAction::new(words.apply_mine.clone())).action(NoticeAction::new(words.dismiss.clone()));
                asked.extend(notice.show(ui).action.map(|at| if at == 0 { Asked::ApplyMine } else { Asked::Dismiss }));
            }
            if let Some(why) = failure {
                let notice = Notice::new(Tone::Bad, words.not_kept.fill(&[("why", &plain_text::reason(&t, why, None))])).layout(NoticeLayout::Inline);
                let notice = notice.action(NoticeAction::new(words.retry.clone())).action(NoticeAction::new(words.dismiss.clone()));
                asked.extend(notice.show(ui).action.map(|at| if at == 0 { Asked::Retry } else { Asked::Dismiss }));
            }
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::{Value, json};

    use crate::testing::TestApp;

    fn run(t: &mut TestApp, id: &str, params: Value) {
        t.ok("engine.execute", json!({"command": id, "params": params}));
        t.frames(3);
    }

    /// A theme picked while Settings is open shows at once, in the window's colours and on the canvas. Cancel goes back;
    /// OK keeps it.
    #[test]
    fn a_picked_theme_shows_at_once_and_ok_keeps_it() {
        let mut t = TestApp::new();
        let before = (t.app.view.looks, t.app.models.canvas_tokens.canvas);
        for keep in [false, true] {
            run(&mut t, "app.settings", json!({"section": "appearance"}));
            run(&mut t, "app.appearance", json!({"theme": "Gruvbox", "mode": "dark"}));
            assert_ne!(t.app.view.looks, before.0);
            assert!(t.app.view.system_dark);
            assert_eq!(t.app.models.canvas_tokens.canvas, t.app.view.look(true).paper);
            run(&mut t, "app.settings", if keep { json!({"open": false}) } else { json!({"cancel": true}) });
            let now = (t.app.view.looks, t.app.models.canvas_tokens.canvas);
            assert_eq!(now == before, !keep, "keep: {keep}");
        }
        let shown = t.app.suite.as_ref().unwrap().inspect();
        assert_eq!((&shown["dark"], &shown["mode"]), (&json!("craft.gruvbox"), &json!("dark")));
    }

    /// The group is there with our theme in its list, and a theme that does not exist is refused.
    #[test]
    fn the_list_has_our_theme() {
        let mut t = TestApp::new();
        run(&mut t, "app.settings", json!({"section": "appearance"}));
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        assert!(all["elements"].as_array().unwrap().iter().any(|e| e["label"] == "Apply to" || e["label"] == "Contrast"), "{all}");
        let error = t.error("engine.execute", json!({"command": "app.appearance", "params": {"theme": "no such"}}));
        assert!(error.contains("no such"), "{error}");
    }
}
