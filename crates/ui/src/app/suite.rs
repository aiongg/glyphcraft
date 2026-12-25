//! The theme the window shows: the choice the apps of the family share, through craft's `SuiteFollow`.
//!
//! What shows, field by field: GlyphCraft's own choice, else the one made for all apps, else [`defaults`], which is
//! GlyphCraft's own look (`places::theme`). [`Suite::frame`] puts it at the root of every pass, so craft's controls, the
//! places, the panels and the canvas ([`Suite::looks`]) all draw in it.
//!
//! craft knows its built-in themes and the ones installed for the family, but no theme an app brings itself. So this
//! module puts ours at the root when it is the one chosen, and adds it to the list in Settings ([`Suite::view`]).
//!
//! craft's store refuses a theme it has no file of, and the whole change with it. So the id of ours never reaches craft:
//! [`Suite::commit`] and [`Suite::preview`] take it out of every change, and that ours is chosen is kept in GlyphCraft's
//! own settings ([`Ours`]).

use std::sync::Arc;

use craft::theme::{
    AppDefaults, AppId, AppSizes, Appearance, ComponentSet, Contrast, Mode, ModeChoice, Selection, Size, SuiteChoice, ThemeDef, ThemeId, ThemePair,
    Variants, builtins, resolve_sized,
};
use craft::theme_store::{
    AppearanceAction, AppearanceDraft, FileKind, Problem, SelectionChange, Snapshot, StoreError, SuiteClient, SuiteView, Target,
};
use craft::ui::runtime::env::RootEnv;
use craft::ui::runtime::frame::{FrameInput, FrameOutput};
use craft::ui::shell::SuiteFollow;
use egui::Context;
use glyphcraft_engine::settings::{Reserved, SettingsError, UserSettings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::places::looks;
use crate::places::theme::{self, Own};
use crate::places::tokens::Look;

/// What is drawn light and what is drawn dark: the first is always a light look, the second a dark one.
pub type Looks = [Look; 2];

/// What the shown themes draw with.
pub struct Shown {
    /// The look of the theme for light and that of the theme for dark. The one of the window's own mode is the window's.
    /// Where a theme lacks the side, GlyphCraft's own stands in.
    pub looks: Looks,
    /// The theme of the light look: a view that is kept light under a dark window is drawn in it.
    pub light: Arc<ThemeDef>,
}

/// What the looks were made from: the theme the window is drawn in and its mode, the themes chosen for light and for dark,
/// the contrast, the size (it has corners of its own) and the state of the suite folder, where an installed theme may have
/// changed.
#[derive(Clone, PartialEq)]
struct MadeFrom {
    theme: ThemeId,
    mode: Mode,
    slots: ThemePair,
    contrast: Contrast,
    size: Size,
    generation: u64,
}

/// Where GlyphCraft's own theme is the one chosen: for light, for dark, or both. Nothing chosen at all shows ours too,
/// unless a theme is chosen for all apps; this is what holds ours over that one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ours {
    #[serde(skip_serializing_if = "Option::is_none")]
    light: Option<Over>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dark: Option<Over>,
}

/// The theme craft would show in the place of ours, `None` where nobody chose one. When it becomes another one, somebody
/// chose that theme after ours: for all apps in another app, or in the question after a theme file was dropped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Over {
    over: Option<ThemeId>,
}

impl Ours {
    /// As `settings` keep it; a value nobody could have written counts as none.
    pub fn stored(settings: &UserSettings) -> Ours {
        settings.reserved(Reserved::OwnTheme).ok().flatten().unwrap_or_default()
    }

    pub fn store(&self, settings: &mut UserSettings) -> Result<(), SettingsError> {
        if *self == Ours::default() {
            settings.clear_reserved(Reserved::OwnTheme);
            return Ok(());
        }
        settings.set_reserved(Reserved::OwnTheme, self)
    }

    fn slots(&self) -> Slots {
        Slots { light: self.light.is_some(), dark: self.dark.is_some() }
    }
}

/// The modes that show our theme by choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Slots {
    light: bool,
    dark: bool,
}

impl Slots {
    /// These after `draft`: a theme it picks takes the modes it fills, ours or another, and "Same as All Apps" gives up
    /// both first.
    fn after(self, draft: &AppearanceDraft) -> Slots {
        let before = if draft.same_as_all_apps { Slots::default() } else { self };
        let slot = |picked: &Option<ThemeId>, before: bool| picked.as_ref().map_or(before, is_ours);
        Slots { light: slot(&draft.change.theme_light, before.light), dark: slot(&draft.change.theme_dark, before.dark) }
    }
}

pub struct Suite {
    follow: SuiteFollow,
    app: AppId,
    ours: Ours,
    /// `ours` came from the settings, and is still to be compared with what craft shows.
    unchecked: bool,
    /// What a draft being tried out makes of `ours`.
    trial: Option<Slots>,
    /// The context of the last frame, for the repaint a change of ours asks for.
    ctx: Option<Context>,
    /// The suite's last snapshot, and the same with our theme among the installed ones.
    listed: Option<(Arc<Snapshot>, Arc<Snapshot>)>,
    looks_of: Option<MadeFrom>,
    /// Which modes the theme at the root has, kept for its id and the library's generation.
    variants_of: Option<(ThemeId, u64, Variants)>,
}

/// What shows for every field nobody chose.
pub(crate) fn defaults() -> AppDefaults {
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
        Some(Suite::over(SuiteFollow::new(SuiteClient::memory(), app_id()?, defaults()), app_id()?))
    }

    /// The choice in the folder the apps of the family share on this computer, or in the browser's storage.
    pub fn open(ctx: &Context) -> Option<Suite> {
        Some(Suite::over(SuiteFollow::open(ctx, app_id()?, defaults()), app_id()?))
    }

    /// The choice in the folder `dir`, read and written on the caller's thread.
    #[cfg(test)]
    pub fn at(dir: &std::path::Path) -> Option<Suite> {
        use craft::theme_store::{Store, StoreOptions, SuiteDir, SuiteWatch};
        let watch = SuiteWatch::inline(Store::open(&SuiteDir::at(dir), StoreOptions::new("glyphcraft tests")), || {});
        Some(Suite::over(SuiteFollow::new(SuiteClient::new(watch), app_id()?, defaults()), app_id()?))
    }

    fn over(follow: SuiteFollow, app: AppId) -> Suite {
        Suite { follow, app, ours: Ours::default(), unchecked: false, trial: None, ctx: None, listed: None, looks_of: None, variants_of: None }
    }

    /// Where our theme is chosen, for the settings to keep.
    pub fn ours(&self) -> &Ours {
        &self.ours
    }

    /// Takes what the settings keep.
    pub fn set_ours(&mut self, ours: Ours) {
        if self.ours != ours {
            self.ours = ours;
            self.unchecked = true;
        }
    }

    /// What craft would show without ours, changes on their way included.
    fn beneath(&self) -> SuiteChoice {
        self.follow.client().shown_with(&self.app, &AppearanceDraft::default())
    }

    /// Gives up ours where another theme was chosen after it.
    fn yield_to_newer(&mut self) {
        if self.ours == Ours::default() || !self.follow.client().selection_read() {
            return;
        }
        let beneath = self.beneath();
        self.ours.light.take_if(|ours| ours.over != beneath.theme_light);
        self.ours.dark.take_if(|ours| ours.over != beneath.theme_dark);
    }

    fn repaint(&self) {
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }

    /// Takes the theme files dropped on the window, to install them. Call it before the app reads `output`.
    pub fn take_dropped(&mut self, output: &mut FrameOutput) {
        self.follow.take_dropped(output);
    }

    /// Puts the chosen theme and how it is drawn into the frame's `input`. [`Self::ours`] may be another afterwards.
    pub fn frame(&mut self, ctx: &Context, input: &mut FrameInput) {
        self.ctx = Some(ctx.clone());
        let changed = self.follow.frame(ctx, input);
        if changed || std::mem::take(&mut self.unchecked) {
            self.yield_to_newer();
        }
        let mode = input.root.resolved(ctx).mode;
        if let Some(own) = theme::own()
            && is_ours(self.selection().theme.slot(mode))
        {
            input.root.set_library_theme(Arc::clone(&own.def));
        }
        // A theme with one side is drawn in it whatever the mode says. The root has the mode that is drawn, so everything that
        // asks for it agrees with the colours.
        let id = input.root.theme_id().clone();
        let drawn = self.variants(&id).mode_for(mode);
        if drawn != mode {
            input.root.mode = drawn.into();
        }
    }

    /// Which modes the theme `id` has; both for one that is not there yet.
    fn variants(&mut self, id: &ThemeId) -> Variants {
        let generation = self.library_generation();
        if let Some((of, at, variants)) = &self.variants_of
            && of == id
            && *at == generation
        {
            return *variants;
        }
        let Some(def) = self.find(id.as_str()) else { return Variants::Both };
        self.variants_of = Some((id.clone(), generation, def.variants));
        def.variants
    }

    /// The looks of the shown themes, when they may differ from the ones given last. `root` is as [`Self::frame`] left it.
    pub fn looks(&mut self, ctx: &Context, root: &RootEnv) -> Option<Shown> {
        let resolved = root.resolved(ctx);
        let of = MadeFrom {
            theme: root.theme_id().clone(),
            mode: resolved.mode,
            slots: self.selection().theme,
            contrast: resolved.contrast,
            size: root.density,
            generation: self.library_generation(),
        };
        if self.looks_of.as_ref() == Some(&of) {
            return None;
        }
        let window = self.find(of.theme.as_str())?;
        let theme_for = |mode: Mode| {
            let chosen = if mode == of.mode { Some(Arc::clone(&window)) } else { self.find(of.slots.slot(mode).as_str()) };
            let has_side = chosen.filter(|def| def.variants.mode_for(mode) == mode);
            has_side.or_else(|| theme::own().map(|own| Arc::clone(&own.def))).unwrap_or_else(|| Arc::clone(&window))
        };
        let look = |def: &ThemeDef, mode: Mode| {
            let appearance = Appearance { mode, contrast: of.contrast, size: root.density, text_size: root.text_size, reduced_motion: false };
            let resolved = resolve_sized(def, appearance, app_id().as_ref(), &root.sizes);
            looks::from_tokens(&resolved.tokens, resolved.variant_used, of.contrast)
        };
        let light = theme_for(Mode::Light);
        let looks = [look(&light, Mode::Light), look(&theme_for(Mode::Dark), Mode::Dark)];
        self.looks_of = Some(of);
        Some(Shown { looks, light })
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

    /// Changes when a theme was installed, removed or edited.
    pub fn library_generation(&self) -> u64 {
        self.follow.client().snapshot().generation
    }

    /// Ours, the built-in and the installed themes, each once.
    pub fn all_themes(&self) -> Vec<Arc<ThemeDef>> {
        let ours = theme::own().map(|own| Arc::clone(&own.def));
        let others = builtins().iter().cloned().chain(self.follow.themes()).map(Arc::new);
        let mut all: Vec<Arc<ThemeDef>> = Vec::new();
        for def in ours.into_iter().chain(others) {
            if !all.iter().any(|known| known.id == def.id) {
                all.push(def);
            }
        }
        all
    }

    /// The choice that shows, every field filled.
    pub fn selection(&self) -> Selection {
        let mut shown = self.follow.selection().clone();
        let ours = self.trial.unwrap_or_else(|| self.ours.slots());
        if let Some(own) = theme::own() {
            if ours.light {
                shown.theme.light = own.def.id.clone();
            }
            if ours.dark {
                shown.theme.dark = own.def.id.clone();
            }
        }
        shown
    }

    /// The choices and the themes for craft's Appearance group, with our theme listed, and marked where nobody chose one.
    pub fn view(&mut self) -> SuiteView {
        let mut view = self.follow.view();
        let Some(own) = theme::own() else { return view };
        let ours = self.ours.slots();
        for choice in [&mut view.own, &mut view.shown] {
            if ours.light {
                choice.theme_light = Some(own.def.id.clone());
            }
            if ours.dark {
                choice.theme_dark = Some(own.def.id.clone());
            }
        }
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
        let trial = draft.map(|draft| self.ours.slots().after(draft));
        let rest = draft.cloned().map(without_ours);
        self.follow.preview(rest.as_ref());
        if self.trial != trial {
            self.trial = trial;
            self.repaint();
        }
    }

    /// Keeps `draft` where it says: for GlyphCraft, or for all apps. Our own theme picked for all apps is chosen for
    /// GlyphCraft, and the other apps keep the theme they have. The caller writes [`Self::ours`] to the settings.
    pub fn commit(&mut self, draft: AppearanceDraft) {
        let Slots { light, dark } = self.ours.slots().after(&draft);
        self.trial = None;
        self.follow.commit(without_ours(draft));
        let SuiteChoice { theme_light, theme_dark, .. } = self.beneath();
        self.ours = Ours { light: light.then_some(Over { over: theme_light }), dark: dark.then_some(Over { over: theme_dark }) };
        self.repaint();
    }

    /// Whether `draft` asks for something only GlyphCraft can show, for all apps.
    pub fn stays_here(draft: &AppearanceDraft) -> bool {
        draft.target == Target::AllApps && [&draft.change.theme_light, &draft.change.theme_dark].into_iter().flatten().any(is_ours)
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

fn is_ours(id: &ThemeId) -> bool {
    id.as_str() == theme::ID
}

/// `draft` as craft may have it.
fn without_ours(mut draft: AppearanceDraft) -> AppearanceDraft {
    draft.change.theme_light.take_if(|id| is_ours(id));
    draft.change.theme_dark.take_if(|id| is_ours(id));
    draft
}

#[cfg(test)]
#[path = "suite_tests.rs"]
mod tests;
