//! The theme the window shows: the choice the apps of the family share, through craft's `SuiteFollow`.
//!
//! What shows, field by field: GlyphCraft's own choice, else the one made for all apps, else [`defaults`], which is
//! GlyphCraft's own look (`places::theme`). [`Suite::frame`] puts it at the root of every pass, so craft's controls, the
//! places, the panels and the canvas ([`Suite::looks`]) all draw in it.
//!
//! craft knows its built-in themes and the ones installed for the family, but no theme an app brings itself. So this
//! module puts ours at the root when it is the one chosen, and adds it to the list in Settings ([`Suite::view`]). Its id
//! means nothing to the other apps, so it is only ever written to GlyphCraft's own choice ([`Suite::commit`]).

use std::sync::Arc;

use craft::theme::{
    AppDefaults, AppId, AppSizes, Appearance, ComponentSet, Contrast, Mode, ModeChoice, Selection, Size, ThemeDef, ThemeId, ThemePair, builtins,
    resolve_sized,
};
use craft::theme_store::{
    AppearanceAction, AppearanceDraft, FileKind, Problem, SelectionChange, Snapshot, StoreError, SuiteClient, SuiteView, Target,
};
use craft::ui::runtime::env::RootEnv;
use craft::ui::runtime::frame::{FrameInput, FrameOutput};
use craft::ui::shell::SuiteFollow;
use egui::Context;
use serde_json::{Value, json};

use crate::places::looks;
use crate::places::theme::{self, Own};
use crate::places::tokens::Look;

/// The looks of the shown theme, light and dark. A theme with one of the two has it in both places.
pub type Looks = [Look; 2];

/// What the looks were made from: the theme, the contrast, the size (it has corners of its own) and the state of the
/// suite folder, where an installed theme may have changed.
#[derive(Clone, PartialEq)]
struct MadeFrom {
    theme: ThemeId,
    contrast: Contrast,
    size: Size,
    generation: u64,
}

pub struct Suite {
    follow: SuiteFollow,
    /// The suite's last snapshot, and the same with our theme among the installed ones.
    listed: Option<(Arc<Snapshot>, Arc<Snapshot>)>,
    looks_of: Option<MadeFrom>,
}

/// What shows for every field nobody chose.
fn defaults() -> AppDefaults {
    let theme = theme::own().map_or_else(ThemeId::suite_default, |own| own.def.id.clone());
    AppDefaults {
        theme: ThemePair::same(theme),
        mode: ModeChoice::System,
        size: Size::Compact,
        sizes: AppSizes::default(),
        set: ComponentSet::Creative,
    }
}

fn app_id() -> Option<AppId> {
    AppId::parse(super::APP.id).ok()
}

impl Suite {
    /// A choice kept in memory only: tests, and the app until its window opens.
    pub fn memory() -> Option<Suite> {
        Some(Suite::over(SuiteFollow::new(SuiteClient::memory(), app_id()?, defaults())))
    }

    /// The choice in the folder the apps of the family share on this computer, or in the browser's storage.
    pub fn open(ctx: &Context) -> Option<Suite> {
        Some(Suite::over(SuiteFollow::open(ctx, app_id()?, defaults())))
    }

    fn over(follow: SuiteFollow) -> Suite {
        Suite { follow, listed: None, looks_of: None }
    }

    /// Takes the theme files dropped on the window, to install them. Call it before the app reads `output`.
    pub fn take_dropped(&mut self, output: &mut FrameOutput) {
        self.follow.take_dropped(output);
    }

    /// Puts the chosen theme and how it is drawn into the frame's `input`.
    pub fn frame(&mut self, ctx: &Context, input: &mut FrameInput) {
        self.follow.frame(ctx, input);
        let mode = input.root.resolved(ctx).mode;
        if let Some(own) = theme::own()
            && *self.follow.selection().theme.slot(mode) == own.def.id
        {
            input.root.set_library_theme(Arc::clone(&own.def));
        }
    }

    /// The looks of the theme at `root`, when they may differ from the ones given last.
    pub fn looks(&mut self, ctx: &Context, root: &RootEnv) -> Option<Looks> {
        let of = MadeFrom {
            theme: root.theme_id().clone(),
            contrast: root.resolved(ctx).contrast,
            size: root.density,
            generation: self.follow.client().snapshot().generation,
        };
        if self.looks_of.as_ref() == Some(&of) {
            return None;
        }
        let def = self.find(of.theme.as_str())?;
        let looks = [Mode::Light, Mode::Dark].map(|mode| {
            let appearance = Appearance { mode, contrast: of.contrast, size: root.density, text_size: root.text_size, reduced_motion: false };
            let resolved = resolve_sized(&def, appearance, app_id().as_ref(), &root.sizes);
            looks::from_tokens(&resolved.tokens, resolved.variant_used, of.contrast)
        });
        self.looks_of = Some(of);
        Some(looks)
    }

    /// The looks are made again at the next frame: the sizes at the root changed.
    pub fn remake_looks(&mut self) {
        self.looks_of = None;
    }

    /// The theme with this id or name: ours, a built-in one or an installed one.
    pub fn find(&self, name: &str) -> Option<Arc<ThemeDef>> {
        let is = |def: &ThemeDef| def.id.as_str() == name || def.name.eq_ignore_ascii_case(name);
        if let Some(own) = theme::own().filter(|own| is(&own.def)) {
            return Some(Arc::clone(&own.def));
        }
        if let Some(def) = builtins().iter().find(|def| is(def)) {
            return Some(Arc::new(def.clone()));
        }
        let installed = ThemeId::parse(name).ok().and_then(|id| self.follow.client().preview(&id));
        installed.or_else(|| self.follow.themes().into_iter().find(|def| is(def))).map(Arc::new)
    }

    /// The choice that shows, every field filled.
    pub fn selection(&self) -> &Selection {
        self.follow.selection()
    }

    /// The choices and the themes for craft's Appearance group, with our theme listed, and marked where nobody chose one.
    pub fn view(&mut self) -> SuiteView {
        let mut view = self.follow.view();
        let Some(own) = theme::own() else { return view };
        for choice in [&mut view.suite, &mut view.shown] {
            choice.theme_light.get_or_insert_with(|| own.def.id.clone());
            choice.theme_dark.get_or_insert_with(|| own.def.id.clone());
        }
        view.snapshot = self.with_ours(&view.snapshot, own);
        view
    }

    /// `snapshot` with our theme among the installed ones: the same `Arc` for the same snapshot, since the list makes its
    /// pictures again for a new one.
    fn with_ours(&mut self, snapshot: &Arc<Snapshot>, own: &Own) -> Arc<Snapshot> {
        if let Some((of, listed)) = &self.listed
            && Arc::ptr_eq(of, snapshot)
        {
            return Arc::clone(listed);
        }
        let mut with = Snapshot::clone(snapshot);
        // The library has no file for it, and need not.
        with.problems.retain(|p| !matches!(p, Problem::File { kind: FileKind::Theme, stem, .. } if stem == own.def.id.as_str()));
        with.active.retain(|record| record.theme.id != own.def.id);
        with.active.push(own.record.clone());
        let with = Arc::new(with);
        self.listed = Some((Arc::clone(snapshot), Arc::clone(&with)));
        with
    }

    /// Shows `draft` over the choice, in this window only and without keeping it; `None` shows the choice again.
    pub fn preview(&mut self, draft: Option<&AppearanceDraft>) {
        self.follow.preview(draft);
    }

    /// Keeps `draft` where it says: for GlyphCraft, or for all apps. Our own theme picked for all apps is kept for
    /// GlyphCraft, and the other apps keep the theme they have.
    pub fn commit(&mut self, mut draft: AppearanceDraft) {
        let ours = if draft.target == Target::AllApps { take_ours(&mut draft.change) } else { SelectionChange::default() };
        self.follow.commit(draft);
        if !ours.is_empty() {
            self.follow.choose(ours);
        }
    }

    /// Whether `draft` asks for something only GlyphCraft can show, for all apps.
    pub fn stays_here(draft: &AppearanceDraft) -> bool {
        draft.target == Target::AllApps && !take_ours(&mut draft.change.clone()).is_empty()
    }

    /// Runs what the group's list asked for: installs, removes or marks a theme. Ours is no file of the library, so it can
    /// be neither removed nor marked; the answer says so.
    pub fn run(&mut self, action: AppearanceAction) -> Result<(), &'static str> {
        match &action {
            AppearanceAction::Remove(id) if id.as_str() == theme::ID => Err("GlyphCraft's own theme can't be removed."),
            AppearanceAction::Favorite(id, _) if id.as_str() == theme::ID => Err("GlyphCraft's own theme can't be a favorite of all apps."),
            _ => {
                self.follow.run(action);
                Ok(())
            }
        }
    }

    /// The theme installed last while a draft shows, once: the draft picks it.
    pub fn take_imported(&mut self) -> Option<SelectionChange> {
        let id = self.follow.take_imported()?;
        self.follow.client().preview(&id).map(|def| SelectionChange::pick_theme(&def))
    }

    /// Another app changed the choice while ours was on its way.
    pub fn conflict(&self) -> bool {
        self.follow.client().conflict().is_some()
    }

    /// Why the choice could not be kept.
    pub fn failure(&self) -> Option<&StoreError> {
        self.follow.client().failure().map(|(_, why)| why)
    }

    pub fn apply_mine(&mut self) {
        self.follow.client_mut().apply_mine();
    }

    pub fn retry(&mut self) {
        self.follow.client_mut().retry();
    }

    pub fn dismiss(&mut self) {
        self.follow.client_mut().dismiss();
    }

    /// `ui.inspect`'s `appearance`.
    pub fn inspect(&self) -> Value {
        let shown = self.selection();
        json!({
            "light": shown.theme.light.as_str(),
            "dark": shown.theme.dark.as_str(),
            "mode": shown.mode,
            "contrast": shown.contrast,
            "size": shown.size,
            "textSize": shown.text_size,
            "motion": shown.motion,
        })
    }
}

/// Takes our theme out of `change`, and returns what it was picked for.
fn take_ours(change: &mut SelectionChange) -> SelectionChange {
    let ours = |id: &mut ThemeId| id.as_str() == theme::ID;
    SelectionChange { theme_light: change.theme_light.take_if(ours), theme_dark: change.theme_dark.take_if(ours), ..SelectionChange::default() }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use craft::theme_store::Scope;

    use super::*;

    fn pick(suite: &Suite, name: &str, target: Target) -> AppearanceDraft {
        AppearanceDraft { target, change: SelectionChange::pick_theme(&suite.find(name).unwrap()), ..AppearanceDraft::default() }
    }

    /// Nobody chose a theme: ours shows, and it is listed and marked. All Apps never hears of it, and keeps the theme it
    /// has when ours is picked there.
    #[test]
    fn our_theme_is_the_default_and_stays_ours() {
        let mut suite = Suite::memory().unwrap();
        assert_eq!(suite.selection().theme.light.as_str(), theme::ID);
        let view = suite.view();
        assert_eq!(view.shown.theme_dark.as_ref().unwrap().as_str(), theme::ID);
        assert!(view.snapshot.app_themes().iter().any(|def| def.id.as_str() == theme::ID));
        assert!(Arc::ptr_eq(&view.snapshot, &suite.view().snapshot), "the list keeps its pictures");

        let all = pick(&suite, "Nord", Target::AllApps);
        suite.commit(all);
        suite.follow.sync();
        assert_eq!(suite.selection().theme.dark.as_str(), "craft.nord");
        let mut ours = pick(&suite, "GlyphCraft", Target::AllApps);
        ours.change.mode = Some(ModeChoice::Dark);
        assert!(Suite::stays_here(&ours));
        suite.commit(ours);
        for _ in 0..4 {
            suite.follow.sync();
        }
        assert_eq!(suite.selection().theme.dark.as_str(), theme::ID, "this app shows it");
        let kept = suite.follow.client().accepted().clone();
        assert_eq!(kept.suite.theme_dark.as_ref().unwrap().as_str(), "craft.nord", "the others keep theirs");
        assert_eq!(kept.suite.mode, Some(ModeChoice::Dark));
        assert_eq!(kept.entry(&Scope::App(app_id().unwrap())).theme_light.unwrap().as_str(), theme::ID);
    }
}
