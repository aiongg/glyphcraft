//! The chips that switch the features of a text (cards FC1 to FC5 of the design): one look, one order, one hint and one
//! menu wherever they stand. A chip shows the short name of its feature, or the code of four letters while "Show Codes"
//! is on. The setting is read here, so every place changes at once.
//!
//! A chip's `Id` and the name a screen reader says come from the tag and the full name, so neither changes with what
//! the chip shows.

use std::borrow::Cow;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Color32, Rect, Response, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::super::controls::focus_ring;
use super::super::icon::{self, Icon};
use super::super::press_on;
use super::super::text::lay_in;
use super::super::way::Way;
use super::choose::{chips_end, wrapped};
use super::frame::{HeadIcon, Section};
use super::press::{MenuRow, context_menu};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::features::due::{self, UPDATE};
use crate::places::proof::effects;
use crate::places::tokens::{Look, bold, part};

/// The setting that has chips show codes.
pub const SETTING: &str = "appearance.featureCodes";
/// The command that switches it.
pub const COMMAND: &str = "view.featureCodes";
/// The row of a menu that switches it ([`codes_row`]).
pub const CODES_ROW: &str = "featureCodes";
const SHOW_ROW: &str = "showFeatures";
/// The buttons in the head of a section of chips.
const UPDATE_ICON: &str = "update";
const RESET_ICON: &str = "reset";
const SHOW_ICON: &str = "open";

/// The registered tags in the order of their chips: kerning, ligatures, capitals, figures, forms, then what is always
/// on. Sets and variants follow, then every other tag as the caller has it.
const ORDER: &str = "kern liga calt clig dlig hlig smcp c2sc pcap c2pc case cpsp titl lnum onum pnum tnum zero frac afrc sups subs \
    sinf ordn swsh cswh salt hist ccmp locl mark mkmk";
/// The side of the sign of code that is out of date.
const SIGN: f32 = 12.0;
/// The radius of the dot of a feature that is not as it would be by itself, and how far its middle is from the corner.
const DOT: f32 = 2.0;
const DOT_IN: f32 = 5.0;

craft::ui::words! {
    /// The words of the chips of features. A name is short where the rest of it means no other feature; a feature
    /// without a word here shows its full name.
    pub struct FeatureWords {
        liga: "glyphcraftFeature.liga" = "Ligatures";
        dlig: "glyphcraftFeature.dlig" = "Discretionary";
        calt: "glyphcraftFeature.calt" = "Contextual";
        case: "glyphcraftFeature.case" = "Case Forms";
        smcp: "glyphcraftFeature.smcp" = "Small Caps";
        c2sc: "glyphcraftFeature.c2sc" = "Caps to Small Caps";
        pcap: "glyphcraftFeature.pcap" = "Petite Caps";
        c2pc: "glyphcraftFeature.c2pc" = "Caps to Petite Caps";
        onum: "glyphcraftFeature.onum" = "Oldstyle";
        lnum: "glyphcraftFeature.lnum" = "Lining";
        pnum: "glyphcraftFeature.pnum" = "Proportional";
        tnum: "glyphcraftFeature.tnum" = "Tabular";
        afrc: "glyphcraftFeature.afrc" = "Stacked Fractions";
        sinf: "glyphcraftFeature.sinf" = "Inferiors";
        salt: "glyphcraftFeature.salt" = "Alternates";
        hist: "glyphcraftFeature.hist" = "Historical";
        mark: "glyphcraftFeature.mark" = "Marks";
        mkmk: "glyphcraftFeature.mkmk" = "Marks on Marks";
        ccmp: "glyphcraftFeature.ccmp" = "Composition";
        locl: "glyphcraftFeature.locl" = "Localized";
        /// A stylistic set the font has no name for.
        set: template "glyphcraftFeature.set" = "Set {n}";
        /// A character variant the font has no name for.
        variant: template "glyphcraftFeature.variant" = "Variant {n}";
        show_codes: "glyphcraftFeature.showCodes" = "Show Codes";
        show_features: "glyphcraftFeature.showFeatures" = "Show Features";
        reset_features: "glyphcraftFeature.resetFeatures" = "Reset Features";
        update_features: "glyphcraftFeature.updateFeatures" = "Update All Features";
        default_on: "glyphcraftFeature.defaultOn" = "Default: on";
        default_off: "glyphcraftFeature.defaultOff" = "Default: off";
        always: "glyphcraftFeature.always" = "Always on";
        stale: "glyphcraftFeature.stale" = "Code out of date";
    }
}

/// One feature of a text.
#[derive(Clone, Debug)]
pub struct Feature<'a> {
    pub tag: &'a str,
    /// What this font calls it.
    pub own: Option<Cow<'a, str>>,
    pub on: bool,
    /// Its code no longer fits the font.
    pub stale: bool,
}

/// What was done with [`feature_chips`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pressed<'a> {
    /// The feature to switch.
    pub switch: Option<&'a str>,
    /// The pointer is on a chip, so its hint may show.
    pub hovered: bool,
}

/// Whether chips show codes.
pub fn codes(cx: &PlaceCx<'_>) -> bool {
    cx.app.session.settings().get_bool(SETTING) == Some(true)
}

/// The row "Show Codes" for the menu of a panel that has chips, checked while they show codes.
pub fn codes_row(ui: &Ui, codes: bool) -> MenuRow {
    MenuRow::new(CODES_ROW, Env::of(ui).words::<FeatureWords>().show_codes.as_str()).on(codes)
}

/// Answers [`codes_row`].
pub fn switch_codes(cx: &mut PlaceCx<'_>) {
    let to = !codes(cx);
    cx.fire(CommandRef::with_params(COMMAND, json!({"on": to})));
}

/// `section` with the buttons of the head of chips: "Update All Features" while code is out of date (`stale`), "Reset
/// Features", off unless a feature `differs` from what it would be by itself, and "Show Features".
pub fn head<'a>(section: Section<'a>, words: &'a FeatureWords, differs: bool, stale: bool) -> Section<'a> {
    let section = if stale { section.icon(HeadIcon::new(UPDATE_ICON, Icon::Refresh, words.update_features.as_str())) } else { section };
    section.icon(HeadIcon::new(RESET_ICON, Icon::Reset, words.reset_features.as_str()).off(!differs)).icon(HeadIcon::new(
        SHOW_ICON,
        Icon::Joined,
        words.show_features.as_str(),
    ))
}

/// Answers a button of [`head`]. `true`: the features are to be as they are by themselves.
pub fn head_pressed(cx: &mut PlaceCx<'_>, pressed: Option<&str>) -> bool {
    match pressed {
        Some(SHOW_ICON) => cx.go("features", Value::Null),
        Some(UPDATE_ICON) => cx.run(UPDATE, due::params()),
        Some(RESET_ICON) => return true,
        _ => {}
    }
    false
}

/// Where the chip of `tag` stands among others.
fn rank(tag: &str) -> (usize, u8) {
    let count = ORDER.split_whitespace().count();
    if let Some(at) = ORDER.split_whitespace().position(|known| known == tag) {
        return (at, 0);
    }
    match numbered(tag) {
        Some((false, n)) => (count, n),
        Some((true, n)) => (count + 1, n),
        None => (count + 2, 0),
    }
}

/// The number of a stylistic set (`ss01` to `ss20`: `false`) or of a character variant (`cv01` to `cv99`: `true`).
fn numbered(tag: &str) -> Option<(bool, u8)> {
    let (variant, digits, most) = match (tag.strip_prefix("ss"), tag.strip_prefix("cv")) {
        (Some(digits), _) => (false, digits, 20),
        (_, Some(digits)) => (true, digits, 99),
        _ => return None,
    };
    let n = digits.parse::<u8>().ok().filter(|_| digits.len() == 2 && digits.bytes().all(|b| b.is_ascii_digit()))?;
    (1..=most).contains(&n).then_some((variant, n))
}

/// The short name of a registered feature.
fn short(words: &FeatureWords, t: &Tongue, tag: &str) -> Option<String> {
    if let Some((variant, n)) = numbered(tag) {
        let template = if variant { &words.variant } else { &words.set };
        return Some(template.fill(&[("n", &t.count(usize::from(n)))]));
    }
    let word = match tag {
        "liga" => &words.liga,
        "dlig" => &words.dlig,
        "calt" => &words.calt,
        "case" => &words.case,
        "smcp" => &words.smcp,
        "c2sc" => &words.c2sc,
        "pcap" => &words.pcap,
        "c2pc" => &words.c2pc,
        "onum" => &words.onum,
        "lnum" => &words.lnum,
        "pnum" => &words.pnum,
        "tnum" => &words.tnum,
        "afrc" => &words.afrc,
        "sinf" => &words.sinf,
        "salt" => &words.salt,
        "hist" => &words.hist,
        "mark" => &words.mark,
        "mkmk" => &words.mkmk,
        "ccmp" => &words.ccmp,
        "locl" => &words.locl,
        _ => return None,
    };
    Some(word.as_str().to_string())
}

/// What a feature is called in a sentence: as on a chip, without a name the font gives it.
pub fn short_name(t: &Tongue, tag: &str) -> String {
    short(&t.words::<FeatureWords>(), t, tag).unwrap_or_else(|| effects::name_in(t, tag).into_owned())
}

/// What a chip is called (the font's name, else the registered one, else the tag) and what stands on it.
fn face(one: &Feature<'_>, codes: bool, words: &FeatureWords, t: &Tongue) -> (String, String) {
    let own = one.own.as_deref();
    let name = own.map_or_else(|| effects::name_in(t, one.tag).into_owned(), str::to_string);
    let shown =
        if codes { one.tag.to_string() } else { own.map(str::to_string).or_else(|| short(words, t, one.tag)).unwrap_or_else(|| name.clone()) };
    (name, shown)
}

/// The lines of a chip's hint, whatever it shows: the full name, the code, and what is out of the ordinary.
fn hint(one: &Feature<'_>, name: &str, words: &FeatureWords) -> Vec<String> {
    let mut lines = vec![name.to_string()];
    if name != one.tag {
        lines.push(one.tag.to_string());
    }
    let usual = effects::default_on(one.tag);
    if one.on != usual {
        lines.push(if usual { &words.default_on } else { &words.default_off }.as_str().to_string());
    } else if !effects::optional(one.tag) && usual {
        lines.push(words.always.as_str().to_string());
    }
    if one.stale {
        lines.push(words.stale.as_str().to_string());
    }
    lines
}

/// A chip for each of `all`, in the order of the kinds of features, in as many rows as they need. A right click has
/// "Show Features" and "Show Codes", which are answered here. `picture` draws in a hint what the feature does to letters of
/// the font, where the caller knows it.
pub fn feature_chips<'a>(ui: &mut Ui, cx: &mut PlaceCx<'_>, all: &[Feature<'a>], picture: &dyn Fn(&mut Ui, &str)) -> Pressed<'a> {
    let mut pressed = Pressed::default();
    if all.is_empty() {
        return pressed;
    }
    let (words, t, codes) = (Env::of(ui).words::<FeatureWords>(), Tongue::of(ui), codes(cx));
    let mut order: Vec<&Feature<'a>> = all.iter().collect();
    order.sort_by_key(|one| rank(one.tag));
    let area = ui.available_rect_before_wrap();
    let mut at = area.min;
    for one in order {
        let (name, shown) = face(one, codes, &words, &t);
        let response = chip(ui, one, &name, &shown, area, &mut at);
        pressed.hovered |= response.hovered();
        let rows = [MenuRow::new(SHOW_ROW, words.show_features.as_str()).icon(Icon::Joined), MenuRow::Line, codes_row(ui, codes)];
        match context_menu(ui, &response, &name, &rows) {
            Some(SHOW_ROW) => cx.go("features", Value::Null),
            Some(CODES_ROW) => switch_codes(cx),
            _ => {}
        }
        if response.clicked() {
            pressed.switch = Some(one.tag);
        }
        response.on_hover_ui(|ui| {
            for line in hint(one, &name, &words) {
                ui.label(line);
            }
            picture(ui, one.tag);
        });
    }
    chips_end(ui, at);
    pressed
}

/// Draws the chip of `one` at `at`. The dot lies on it, so that it keeps its width when it is switched.
fn chip(ui: &Ui, one: &Feature<'_>, name: &str, shown: &str, area: Rect, at: &mut egui::Pos2) -> Response {
    let look = Look::of(ui);
    let usual = effects::default_on(one.tag);
    // What is always on looks apart from what one has switched on.
    let fixed = !effects::optional(one.tag);
    let ink = if one.on && !fixed { look.hold } else { look.quiet };
    let sign = if one.stale { SIGN + part::XS } else { 0.0 };
    // The weight is the same in every state, so that a chip keeps its width.
    let laid = lay_in(ui.painter(), shown, bold(part::TEXT), ink, area.width() - 2.0 * part::M - sign);
    let rect = wrapped(at, area, laid.size().x.ceil() + 2.0 * part::M + sign);
    let response = press_on(ui, rect, ui.scope_id().with(("panel.feature", one.tag)), name, true, one.on);
    let ground = match (one.on, response.hovered()) {
        (true, _) if fixed => look.hover,
        (true, _) => look.soft,
        (_, true) => look.hover,
        _ => Color32::TRANSPARENT,
    };
    let edge = if one.on { Stroke::NONE } else { Stroke::new(1.0, look.edge) };
    ui.painter().rect(rect, look.radius_chip, ground, edge, StrokeKind::Inside);
    focus_ring(ui, &response, rect, look);
    let way = Way::of(rect);
    if one.stale {
        let sign = Rect::from_center_size(pos2(rect.left() + part::M + SIGN / 2.0, rect.center().y), egui::Vec2::splat(SIGN));
        icon::paint(ui.painter(), way.rect(sign), Icon::Warning, SIGN, look.warn);
    }
    let words = Rect::from_min_size(pos2(rect.left() + part::M + sign, rect.center().y - laid.size().y / 2.0), vec2(laid.size().x, laid.size().y));
    ui.painter().galley(way.rect(words).min, laid, ink);
    if one.on != usual {
        ui.painter().circle_filled(way.pos(pos2(rect.right() - DOT_IN, rect.top() + DOT_IN)), DOT, look.hold);
    }
    response
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use std::borrow::Cow;

    use craft::ui::runtime::env::WordSet as _;
    use serde_json::json;

    use super::{Feature, FeatureWords, SETTING, face, hint, rank};
    use crate::app::tongue::Tongue;
    use crate::places::testing::{choose, chord, element, found, go, key, pick_row, rect, window, written};
    use crate::testing::TestApp;

    fn feature<'a>(tag: &'a str, own: Option<&'a str>, on: bool) -> Feature<'a> {
        Feature { tag, own: own.map(Cow::Borrowed), on, stale: false }
    }

    #[test]
    fn a_chip_shows_a_short_name_or_the_code_and_is_called_the_same() {
        let (words, t) = (FeatureWords::english(), Tongue::default());
        for (tag, own, name, shown) in [
            ("kern", None, "Kerning", "Kerning"),
            ("liga", None, "Standard Ligatures", "Ligatures"),
            ("clig", None, "Contextual Ligatures", "Contextual Ligatures"),
            ("smcp", None, "Small Capitals", "Small Caps"),
            ("c2sc", None, "Small Capitals From Capitals", "Caps to Small Caps"),
            ("frac", None, "Fractions", "Fractions"),
            ("ss01", None, "Stylistic Set 1", "Set 1"),
            ("ss20", None, "Stylistic Set 20", "Set 20"),
            ("ss02", Some("Round a"), "Round a", "Round a"),
            ("cv12", None, "Character Variant 12", "Variant 12"),
            // No registered feature has these, so they show as they are.
            ("ss21", None, "ss21", "ss21"),
            ("ss00", None, "ss00", "ss00"),
            ("cv1", None, "cv1", "cv1"),
            ("TEST", None, "TEST", "TEST"),
        ] {
            let one = feature(tag, own, false);
            assert_eq!(face(&one, false, &words, &t), (name.to_string(), shown.to_string()), "{tag}");
            assert_eq!(face(&one, true, &words, &t), (name.to_string(), tag.to_string()), "{tag} as a code");
        }
    }

    #[test]
    fn a_hint_has_the_name_the_code_and_what_is_out_of_the_ordinary() {
        let words = FeatureWords::english();
        for (tag, on, stale, lines) in [
            ("liga", true, false, &["Standard Ligatures", "liga"][..]),
            ("liga", false, false, &["Standard Ligatures", "liga", "Default: on"]),
            ("dlig", true, false, &["Discretionary Ligatures", "dlig", "Default: off"]),
            ("mark", true, false, &["Mark Positioning", "mark", "Always on"]),
            ("mark", false, false, &["Mark Positioning", "mark", "Default: on"]),
            ("onum", false, true, &["Oldstyle Figures", "onum", "Code out of date"]),
            ("TEST", false, false, &["TEST"]),
        ] {
            let name = crate::places::proof::effects::name(tag);
            assert_eq!(hint(&Feature { tag, own: None, on, stale }, name, &words), lines, "{tag} {on}");
        }
    }

    /// The words painted on the chip that is called `name`.
    fn on_chip(t: &mut TestApp, name: &str) -> Vec<String> {
        let at = rect(t, name);
        written(t, at)
    }

    /// One setting: the chips of a line in Properties and those of Proof follow it at once, and keep their ids.
    #[test]
    fn show_codes_changes_every_place_at_once_and_no_id() {
        let mut t = window();
        t.ok("engine.execute", json!({"command": "font.features.addFeature", "params": {"tag": "smcp", "code": "sub n by o;"}}));
        go(&mut t, json!({"place": "edit", "glyph": "n"}));
        key(&mut t, "t", json!({}));
        chord(&mut t, "a");
        t.ok("ui.text", json!({"text": "hoho"}));
        t.frames(4);
        let id = element(&mut t, "Small Capitals");
        assert_eq!(on_chip(&mut t, "Small Capitals"), ["Small Caps"]);
        t.ok("ui.click", json!({"element": id, "button": "right"}));
        t.frames(4);
        pick_row(&mut t, "Show Codes");
        assert_eq!(element(&mut t, "Small Capitals"), id);
        assert_eq!(on_chip(&mut t, "Small Capitals"), ["smcp"]);
        assert_eq!(t.app.session.settings().get_bool(SETTING), Some(true));

        go(&mut t, json!({"place": "proof"}));
        // The section is folded at first. The bar has a place of this name too, at the left.
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let heads = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Features");
        let head = heads.max_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap())).unwrap()["id"].clone();
        t.ok("ui.click", json!({"element": head}));
        // The features show when the preview font is built.
        for _ in 0..200 {
            t.frames(1);
            if found(&mut t, "Small Capitals").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // Where the chip stands settles once the examples are tried.
        t.frames(10);
        assert_eq!(on_chip(&mut t, "Small Capitals"), ["smcp"]);
        // Back to names from the menu of this panel, and the line has them too.
        choose(&mut t, "Panel Menu", "Show Codes");
        assert_eq!(on_chip(&mut t, "Small Capitals"), ["Small Caps"]);
        go(&mut t, json!({"place": "edit"}));
        assert_eq!(on_chip(&mut t, "Small Capitals"), ["Small Caps"]);
        assert_eq!(element(&mut t, "Small Capitals"), id);
    }

    #[test]
    fn chips_stand_by_their_kind_not_by_the_order_of_the_code() {
        let mut tags = ["cv01", "ss02", "zzzz", "smcp", "ss01", "aaaa", "kern", "onum", "liga", "salt"];
        tags.sort_by_key(|tag| rank(tag));
        assert_eq!(tags, ["kern", "liga", "smcp", "onum", "salt", "ss01", "ss02", "cv01", "zzzz", "aaaa"]);
    }
}
