//! The app's own theme: craft draws its panels, menus and controls in the colors of [`LIGHT`] and [`DARK`]. The theme pins
//! what they say; craft derives the rest from its seeds.

use std::sync::{Arc, LazyLock};

use craft::theme::{
    AppSizes, Appearance, ColorToken, Contrast, Mode, ModePins, ModeSeeds, Pins, RadiusSeed, Rgba, SeedOverrides, Seeds, ShapeSeed, Size, Status,
    TextSize, ThemeDef, ThemeId, Variants, builtins, resolve_sized,
};
use craft::ui::buttons::ActiveLook;
use craft::ui::choice::ChoiceLook;
use craft::ui::contract::{ShowContainer as _, ThemeScope};
use craft::ui::layout_components::Stack;
use craft::ui::runtime::egui::style::EguiStyle;
use craft::ui::runtime::env::RootEnv;
use craft::ui::runtime::measure;
use craft::ui::sections::DialogFooterLook;
use craft::ui::style::StyleCx;
use craft::ui::text::NumberLook;

use egui::{Color32, Id, Rect, Ui, UiBuilder};

use crate::look::{DARK, LIGHT, Look, size};
use crate::{accent, dialog};

/// The id of the theme.
pub const ID: &str = "glyphcraft.theme";

fn rgba(c: egui::Color32) -> Rgba {
    Rgba(c.to_srgba_unmultiplied())
}

fn pins(look: &Look) -> Pins {
    use ColorToken as T;
    let pinned = [
        // Craft draws the rows of the panel tabs on it.
        (T::SurfaceBackground, look.shade),
        (T::SurfaceChrome, look.frame),
        (T::SurfaceTitle, look.frame),
        (T::SurfacePage, look.paper),
        (T::SurfacePanel, look.pane),
        (T::SurfaceRaised, look.paper),
        (T::SurfaceControl, look.paper),
        (T::SurfaceSunken, look.paper),
        (T::TextNormal, look.text),
        (T::TextMuted, look.quiet),
        (T::AccentIndicator, look.hold),
        (T::AccentText, look.hold),
        (T::AccentFill, look.fill),
        (T::TextOnAccentFill, look.on_hold),
        (T::AccentSoft, look.soft),
        (T::LineControlEdge, look.edge),
        (T::LineDivider, look.line),
        (T::LineFocus, look.hold),
        // One red for what is wrong and for the button that destroys something, apart from the accent.
        (T::StatusBadText, look.bad),
        (T::StatusBadOnNeutral, look.bad),
        // The chosen one of several is gray, whoever draws it: the accent is for what one acts with.
        (T::StateSelected, look.chosen),
        (T::StateSelectedHover, look.chosen),
        (T::StatePressed, look.chosen),
        (T::TextOnSelected, look.text),
    ];
    Pins::from_iter(pinned.map(|(token, color)| (token, rgba(color))))
}

fn seeds(look: &Look) -> Seeds {
    let [warn, bad, good] = look.marks.map(rgba);
    Seeds { neutral: rgba(look.quiet), accent: rgba(look.fill), status: Status { good, warn, bad, info: rgba(look.quiet) } }
}

/// The theme with the accent a person chose, over craft's first built-in one.
pub fn own(accent: Color32) -> Option<Arc<ThemeDef>> {
    let [light, dark, light_high, dark_high] = accent::looks(accent);
    let mut theme = builtins().first()?.clone();
    theme.id = ThemeId::parse(ID).ok()?;
    "GlyphCraft".clone_into(&mut theme.name);
    theme.version = 1;
    theme.based_on = None;
    theme.author = None;
    theme.description = Some("The look GlyphCraft comes with.".to_owned());
    theme.seeds = seeds(&light);
    let night = seeds(&dark);
    let status = Status { good: Some(night.status.good), warn: Some(night.status.warn), bad: Some(night.status.bad), info: Some(night.status.info) };
    theme.mode_seeds =
        ModeSeeds { light: SeedOverrides::default(), dark: SeedOverrides { neutral: Some(night.neutral), accent: Some(night.accent), status } };
    theme.pins = ModePins { light: pins(&light), dark: pins(&dark) };
    theme.high_contrast = ModePins { light: pins(&light_high), dark: pins(&dark_high) };
    theme.shape = Some(shape());
    theme.apps.clear();
    Some(Arc::new(theme))
}

/// The radius of the window's controls and menus.
fn shape() -> ShapeSeed {
    let radius = RadiusSeed { control: Some(size::RADIUS), button: Some(size::RADIUS), surface: Some(size::RADIUS_MENU), ..RadiusSeed::default() };
    ShapeSeed { radius: Some(radius), radius_offset: None, edge: None, knob: None, wells: None }
}

/// The colors the window has in `theme`, for `mode`.
pub fn look_of(theme: &ThemeDef, mode: Mode, contrast: Contrast) -> Look {
    let appearance = Appearance { mode, contrast, size: Size::Compact, text_size: TextSize::default(), reduced_motion: false };
    let resolved = resolve_sized(theme, appearance, None, &sizes());
    Look::from_tokens(&resolved.tokens)
}

/// Another theme than the app's own, as the window takes it: with the window's sizes, and with `accent` where the person
/// chose one, made readable on this theme's colors.
pub fn worn(theme: &ThemeDef, accent: Option<Color32>) -> Arc<ThemeDef> {
    let mut worn = theme.clone();
    worn.shape = Some(shape());
    worn.apps.clear();
    if let Some(chosen) = accent {
        accented(&mut worn, theme, chosen);
    }
    // A page can stay light in a dark window (24.9): a theme for dark only takes the app's own light side for it.
    if theme.variants.mode_for(Mode::Light) != Mode::Light
        && let Some(own) = own(accent.unwrap_or(LIGHT.fill))
    {
        let seeds = &own.seeds;
        let status =
            Status { good: Some(seeds.status.good), warn: Some(seeds.status.warn), bad: Some(seeds.status.bad), info: Some(seeds.status.info) };
        worn.mode_seeds.light = SeedOverrides { neutral: Some(seeds.neutral), accent: Some(seeds.accent), status };
        worn.pins.light = own.pins.light.clone();
        worn.high_contrast.light = own.high_contrast.light.clone();
        worn.variants = Variants::Both;
    }
    filled(&mut worn);
    Arc::new(worn)
}

/// Puts the accent `chosen` into `worn`, on the colors `theme` has.
fn accented(worn: &mut ThemeDef, theme: &ThemeDef, chosen: Color32) {
    use ColorToken as T;
    for (mode, contrast) in
        [(Mode::Light, Contrast::Standard), (Mode::Dark, Contrast::Standard), (Mode::Light, Contrast::High), (Mode::Dark, Contrast::High)]
    {
        let base = look_of(theme, mode, contrast);
        let look = accent::on(base, chosen, contrast == Contrast::High);
        let layer = match contrast {
            Contrast::High => &mut worn.high_contrast,
            _ => &mut worn.pins,
        };
        let pins = match mode {
            Mode::Light => &mut layer.light,
            Mode::Dark => &mut layer.dark,
        };
        for (token, color) in [
            (T::AccentIndicator, look.hold),
            (T::AccentText, look.hold),
            (T::AccentFill, look.fill),
            (T::TextOnAccentFill, look.on_hold),
            (T::AccentSoft, look.soft),
            (T::LineFocus, look.hold),
        ] {
            pins.colors.insert(token, rgba(color));
            pins.refs.remove(&token);
        }
    }
}

/// Fills the main button with the accent wherever a theme leaves it too close to the window to be told from Cancel.
fn filled(worn: &mut ThemeDef) {
    use ColorToken as T;
    for (mode, contrast) in
        [(Mode::Light, Contrast::Standard), (Mode::Dark, Contrast::Standard), (Mode::Light, Contrast::High), (Mode::Dark, Contrast::High)]
    {
        let appearance = Appearance { mode, contrast, size: Size::Compact, text_size: TextSize::default(), reduced_motion: false };
        let resolved = resolve_sized(worn, appearance, None, &sizes());
        let look = Look::from_tokens(&resolved.tokens);
        // Cancel has no fill of its own: it lies on the pane.
        let primary = crate::look::on_ground(resolved.tokens.color(T::SurfacePrimary), look.pane);
        if accent::contrast(primary, look.pane) >= accent::APART {
            continue;
        }
        let (fill, words) = accent::button(look);
        let layer = match contrast {
            Contrast::High => &mut worn.high_contrast,
            _ => &mut worn.pins,
        };
        let pins = match mode {
            Mode::Light => &mut layer.light,
            Mode::Dark => &mut layer.dark,
        };
        for (token, color) in [(T::SurfacePrimary, fill), (T::TextOnPrimary, words)] {
            pins.colors.insert(token, rgba(color));
            pins.refs.remove(&token);
        }
        // Under the pointer and while pressed it follows the new fill.
        for token in [T::SurfacePrimaryHover, T::SurfacePrimaryPressed] {
            pins.colors.remove(&token);
            pins.refs.remove(&token);
        }
    }
}

/// The sizes craft gives the fixed parts of the window, where they are the app's own.
fn sizes() -> Arc<AppSizes> {
    static SIZES: LazyLock<Arc<AppSizes>> = LazyLock::new(|| {
        let mut sizes = serde_json::json!({ "all": {
            "size.bar.options": size::bar(),
            "space.pad.dialog": dialog::PAD,
            "size.dialog.least": dialog::LEAST,
        } });
        // The three buttons of a Mac's window have a fixed middle line: the title bar gets the same one.
        if cfg!(target_os = "macos")
            && let Some(all) = sizes.get_mut("all").and_then(serde_json::Value::as_object_mut)
        {
            all.insert("size.bar.title".to_owned(), serde_json::json!(2.0 * craft::window::mac::os_default().centre_from_top));
        }
        Arc::new(AppSizes::parse_or_default(sizes.to_string().as_bytes()))
    });
    Arc::clone(&SIZES)
}

fn in_mode(ui: &mut Ui, rect: Rect, mode: Mode, show: impl FnOnce(&mut Ui)) {
    let mut show = Some(show);
    let measured = measure::active(ui.ctx());
    let mut place = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("mode"));
    place.set_clip_rect(rect.intersect(ui.clip_rect()));
    Stack::new().fill().theme(ThemeScope::new().mode(mode)).show(&mut place, |ui, _| {
        // craft can run this once more before, only to measure it. The place is given, so nothing has to be measured.
        if measure::active(ui.ctx()) == measured
            && let Some(show) = show.take()
        {
            show(ui);
        }
    });
}

fn mode_of_window() -> Id {
    Id::unique("mode of the window")
}

/// Draws a page that stays light in a dark window when `light` (24.9). What stands in `rect` but belongs to the window draws
/// itself with [`as_window`].
pub fn page(ui: &mut Ui, rect: Rect, light: bool, show: impl FnOnce(&mut Ui)) {
    let own = StyleCx::with_scoped(ui, &ThemeScope::new(), |style| style.mode());
    ui.data_mut(|data| data.insert_temp(mode_of_window(), own));
    in_mode(ui, rect, if light { Mode::Light } else { own }, show);
}

/// Draws a part of a page light or dark as the window is.
pub fn as_window(ui: &mut Ui, rect: Rect, show: impl FnOnce(&mut Ui)) {
    let here = StyleCx::with_scoped(ui, &ThemeScope::new(), |style| style.mode());
    let own = ui.data(|data| data.get_temp(mode_of_window())).unwrap_or(here);
    crate::look::off_page(ui, |ui| in_mode(ui, rect, own, show));
}

/// Draws what takes no room in `ui`, such as a menu, light or dark as the window is, where `ui` is on a page that is not.
pub(crate) fn of_window(ui: &mut Ui, show: impl FnOnce(&mut Ui)) {
    let here = StyleCx::with_scoped(ui, &ThemeScope::new(), |style| style.mode());
    let own = ui.data(|data| data.get_temp(mode_of_window())).unwrap_or(here);
    if here == own {
        show(ui);
    } else {
        as_window(ui, ui.clip_rect(), show);
    }
}

/// Set in the environment, egui says in red where two widgets have one id.
const ID_WARNINGS: &str = "GLYPHCRAFT_ID_WARNINGS";

/// What egui draws by itself: tips that look like craft's, light or dark as the app is, and scroll bars that stand back
/// behind the content, thin and pale beside the pointer, darker and wider under it, none otherwise.
pub fn egui_style(ctx: &egui::Context) {
    // A widget's id used twice is for who builds the app to repair, never for who uses it: no red text over the window.
    ctx.options_mut(|options| options.warn_on_id_clash = std::env::var_os(ID_WARNINGS).is_some());
    for (theme, look) in [(egui::Theme::Light, &LIGHT), (egui::Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |style| {
            style.visuals.widgets.noninteractive.fg_stroke.color = look.ink;
            style.visuals.window_stroke = egui::Stroke::new(1.0, look.edge);
        });
    }
    ctx.all_styles_mut(|style| {
        style.visuals.menu_corner_radius = egui::CornerRadius::from(size::RADIUS);
        style.visuals.popup_shadow = egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(40) };
        style.spacing.scroll = egui::style::ScrollStyle {
            bar_width: 7.0,
            floating_width: 3.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            active_handle_opacity: 0.18,
            interact_handle_opacity: 0.4,
            ..egui::style::ScrollStyle::floating()
        };
    });
}

/// `root` with the app's own look. Without a theme craft accepts it keeps craft's.
pub fn dress(mut root: RootEnv) -> RootEnv {
    root.sizes = sizes();
    // The number and its unit in the face of the words, not the number alone in the one for code.
    root.values.set(NumberLook::Inline);
    // Cancel, then the action, on every system.
    root.values.set(DialogFooterLook::End);
    // An icon that is on is one of several, as a segment is: gray. The tools say for themselves that theirs has the accent.
    root.values.set(ActiveLook::Pressed);
    root.values.set(ChoiceLook::Fill);
    // egui's own style is light or dark as the app is, not as the system is.
    root.values.set(EguiStyle::Theme);
    // Esc puts the old text back and gives the keys to the line or the canvas, also with nothing typed.
    root.escape_leaves_fields = true;
    set_accent(&mut root, LIGHT.fill);
    root
}

/// Gives the window the accent `chosen`. It makes the theme anew: call it only when the color is another one.
pub fn set_accent(root: &mut RootEnv, chosen: Color32) {
    match own(chosen) {
        Some(theme) => root.set_library_theme(theme),
        None => log::error!("the app's own theme can't be made"),
    }
}
