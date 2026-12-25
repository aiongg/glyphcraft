//! The rows of the Settings window: a control for each preference of a section, under the headings of its groups.
//!
//! Which preference stands where, its label and its help line come from the engine's table
//! (`glyphcraft_engine::settings::SCREEN`), so a preference added there shows without a change here. Its kind chooses the
//! control. A preference marked inert is left out: nothing reads it. Settings as Text still holds it.
//!
//! | Kind | Control |
//! |---|---|
//! | true or false | a check box |
//! | a choice | segments |
//! | a number | a number field |
//! | text | a text field; `guides.powerGuideKinds` a check box per kind of line |
//!
//! Every control posts `settings.set`. The colours, External Preview and the extension settings have bodies of their own
//! ([`has_own_body`]).

use std::collections::BTreeMap;

use craft::ui::buttons::Button;
use craft::ui::choice::{Checkbox, Segmented};
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::display::{Shade, Text};
use craft::ui::form::Field;
use craft::ui::layout_components::Stack;
use craft::ui::pickers::Select;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::style::TypeRole;
use craft::ui::text::{NumberField, TextField};
use egui::Ui;
use glyphcraft_engine::extension_index::SOURCES_SETTING;
use glyphcraft_engine::settings::{
    COLOR_PREFIX, GUIDE_OPACITY, GUIDE_OPACITY_KINDS, Kind, MAX_NAME_CHARS, MAX_TEXT_BYTES, POWER_GUIDE_KINDS, SCREEN, SETTINGS, ScreenDef,
    UserSettings, setting,
};
use serde_json::{Value, json};

use crate::app::Msg;
use crate::app::tongue::{self, Tongue};
use crate::shell::extension_manager::LOG_SETTING;

craft::ui::words! {
    /// The words of the rows that do not come from the engine's table.
    pub struct RowWords {
        small: "glyphcraftSettingsRows.small" = "Small";
        regular: "glyphcraftSettingsRows.regular" = "Regular";
        large: "glyphcraftSettingsRows.large" = "Large";
        optical: "glyphcraftSettingsRows.optical" = "Optical";
        tight: "glyphcraftSettingsRows.tight" = "Tight";
        custom: "glyphcraftSettingsRows.custom" = "Custom";
        immediately: "glyphcraftSettingsRows.immediately" = "Immediately";
        pointer_idle: "glyphcraftSettingsRows.pointerIdle" = "When the Pointer Rests";
        after_delay: "glyphcraftSettingsRows.afterDelay" = "After a Delay";
        glyph_guides: "glyphcraftSettingsRows.glyphGuides" = "Glyph Guides";
        font_guides: "glyphcraftSettingsRows.fontGuides" = "Font Guides";
        metric_lines: "glyphcraftSettingsRows.metricLines" = "Metric Lines";
        zones: "glyphcraftSettingsRows.zones" = "Alignment Zones";
        system_language: "glyphcraftSettingsRows.systemLanguage" = "Language of the Computer";
        /// Instead of a language's own name, where no font on the computer can show it.
        needs_font: template "glyphcraftSettingsRows.needsFont" = "{language}: needs a font";
        arabic: "glyphcraftSettingsRows.arabic" = "Arabic";
        chinese_simplified: "glyphcraftSettingsRows.chineseSimplified" = "Chinese (Simplified)";
        chinese_traditional: "glyphcraftSettingsRows.chineseTraditional" = "Chinese (Traditional)";
        hebrew: "glyphcraftSettingsRows.hebrew" = "Hebrew";
        hindi: "glyphcraftSettingsRows.hindi" = "Hindi";
        japanese: "glyphcraftSettingsRows.japanese" = "Japanese";
        one_opacity: "glyphcraftSettingsRows.oneOpacity" = "Use One Value for All";
    }
}

type WordOf = fn(&RowWords) -> &Label;

/// The kinds of line of `guides.powerGuideKinds`.
const LINES: [(&str, WordOf); 4] =
    [("local", |w| &w.glyph_guides), ("global", |w| &w.font_guides), ("metric", |w| &w.metric_lines), ("zone", |w| &w.zones)];

/// Every preference's value, by id.
pub type Values = BTreeMap<&'static str, Value>;

/// What `settings` holds for each preference, its default where nothing is stored.
pub fn values(settings: &UserSettings) -> Values {
    SETTINGS.iter().map(|def| (def.id, settings.get(def.id).unwrap_or(Value::Null))).collect()
}

/// Whether a section shows the preference with controls of its own.
pub fn has_own_body(id: &str) -> bool {
    id.starts_with(COLOR_PREFIX) || [glyphcraft_engine::cmd::sharing::ENABLE_SETTING, SOURCES_SETTING, LOG_SETTING].contains(&id)
}

/// The groups of `section` with their preferences, in the table's order.
fn groups(section: &str) -> Vec<(&'static str, Vec<&'static ScreenDef>)> {
    let mut groups: Vec<(&'static str, Vec<&'static ScreenDef>)> = Vec::new();
    for def in SCREEN.iter().filter(|d| d.section == section && d.inert.is_none() && !has_own_body(d.id)) {
        match groups.iter_mut().find(|(title, _)| *title == def.group) {
            Some((_, rows)) => rows.push(def),
            None => groups.push((def.group, vec![def])),
        }
    }
    groups
}

/// A bold heading with what belongs to it. `key` tells the group from the others of its section.
pub fn group(ui: &mut Ui, key: &str, title: &Label, mut body: impl FnMut(&mut Ui)) {
    let _ = Stack::new().id_salt(("glyphcraftSettings.group", key)).show(ui, |ui, _| {
        Text::new(title.clone()).role(TypeRole::BodyStrong).show(ui);
        body(ui);
    });
}

/// A quiet line under a control.
pub fn note(ui: &mut Ui, text: &Label) {
    Text::new(text.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
}

/// The message that gives the preference `id` the value `value`; null returns it to its default.
pub fn set(id: &str, value: Value) -> Msg {
    Msg::run("settings.set", json!({ "id": id, "value": value }))
}

/// Shows the groups of `section`.
pub fn show(ui: &mut Ui, section: &str, values: &Values, sent: &mut Vec<Msg>) {
    let (words, t) = (Env::of(ui).words::<RowWords>(), Tongue::of(ui));
    for (title, defs) in groups(section) {
        group(ui, title, &named(&t, title), |ui| {
            for def in &defs {
                row(ui, def, values.get(def.id).unwrap_or(&Value::Null), sent, &words, &t);
            }
            if defs.iter().any(|def| def.id == GUIDE_OPACITY) {
                one_opacity(ui, values, sent, &words);
            }
        });
    }
}

/// A name or a help line of the engine's table, in the language of `t`.
pub fn named(t: &Tongue, english: &'static str) -> Label {
    Label::from(t.name(english).into_owned())
}

fn row(ui: &mut Ui, def: &'static ScreenDef, value: &Value, sent: &mut Vec<Msg>, words: &RowWords, t: &Tongue) {
    let Some(kind) = setting(def.id).map(|s| s.kind) else { return };
    let label = named(t, def.label);
    let salt = ("glyphcraftSettings.row", def.id);
    match kind {
        Kind::Bool => {
            let on = value.as_bool().unwrap_or(false);
            if let Some(next) = Checkbox::new(Bind::given(on)).label(label).id_salt(salt).show(ui).events.committed() {
                sent.push(set(def.id, json!(next)));
            }
        }
        Kind::Choice(choices) => {
            let entries: Vec<Entry<String>> = choices.iter().map(|c| Entry::new((*c).to_string(), choice(c, words, t))).collect();
            let held = value.as_str().unwrap_or_default().to_string();
            let mut picked = held.clone();
            Field::new(label.clone()).show(ui, |ui, _| {
                Segmented::new(label.clone(), Bind::bound(&mut picked), &entries).id_salt(salt).show(ui);
            });
            if picked != held {
                sent.push(set(def.id, json!(picked)));
            }
        }
        Kind::Number { min, max } => {
            let held = value.as_f64().filter(|n| n.is_finite()).unwrap_or(min);
            let mut typed = None;
            Field::new(label.clone()).show(ui, |ui, _| {
                typed = NumberField::new(label.clone(), Bind::given(Some(held)))
                    .range(min..=max)
                    .id_salt(salt)
                    .show(ui)
                    .edit
                    .events
                    .committed()
                    .copied()
                    .flatten();
            });
            if let Some(n) = typed.filter(|n| n.is_finite() && (*n - held).abs() > 1e-9) {
                sent.push(set(def.id, json!(n)));
            }
        }
        Kind::Text if def.id == tongue::SETTING => language(ui, def, value.as_str().unwrap_or(tongue::SYSTEM), sent, words, t),
        Kind::Text if def.id == POWER_GUIDE_KINDS => lines(ui, def, value.as_str().unwrap_or_default(), sent, words, t),
        Kind::Text | Kind::Name => {
            let limit = if kind == Kind::Name { MAX_NAME_CHARS } else { MAX_TEXT_BYTES };
            let held = value.as_str().unwrap_or_default().to_string();
            Field::new(label.clone()).show(ui, |ui, _| {
                let field = TextField::new(label.clone(), Bind::given(held.clone())).limit(limit).id_salt(salt).sizing(Sizing::FillWidth);
                if let Some(typed) = field.show(ui).events.committed()
                    && *typed != held
                {
                    sent.push(set(def.id, json!(typed.trim())));
                }
            });
        }
        // The colours stand in a grid of their own.
        Kind::Color => return,
    }
    note(ui, &named(t, def.help));
}

/// The languages, each in its own name; one that no font can show is off and says so. A stored one without a catalog shows as
/// the computer's.
fn language(ui: &mut Ui, def: &ScreenDef, held: &str, sent: &mut Vec<Msg>, words: &RowWords, t: &Tongue) {
    let host = tongue::host_of(ui);
    let choices = tongue::choices(host.as_ref().and_then(|host| host.i18n()), words.system_language.as_str());
    let held = choices.iter().find(|(code, _)| code.eq_ignore_ascii_case(held)).map_or(tongue::SYSTEM, |(code, _)| code.as_str()).to_owned();
    let entry = |(code, name): (String, String)| {
        if tongue::drawable(&code) {
            return Entry::new(code, Label::from(name));
        }
        let off = words.needs_font.fill(&[("language", plain_name(&code, words))]);
        Entry::new(code, Label::from(off)).enabled(false)
    };
    let entries: Vec<Entry<String>> = choices.into_iter().map(entry).collect();
    let label = named(t, def.label);
    let mut picked = None;
    Field::new(label.clone()).show(ui, |ui, _| {
        let select = Select::new(label.clone(), Bind::given(held.clone()), &entries).id_salt(("glyphcraftSettings.row", def.id));
        picked = select.show(ui).events.committed().cloned();
    });
    if let Some(picked) = picked.filter(|picked| *picked != held) {
        sent.push(set(def.id, json!(picked)));
    }
}

/// The name of the language `code` in the language of the window, for one whose own name can't be shown; else its code.
fn plain_name<'a>(code: &'a str, words: &'a RowWords) -> &'a str {
    match code {
        "ar" => words.arabic.as_str(),
        "zh-hans" => words.chinese_simplified.as_str(),
        "zh-hant" => words.chinese_traditional.as_str(),
        "he" => words.hebrew.as_str(),
        "hi" => words.hindi.as_str(),
        "ja" => words.japanese.as_str(),
        code => code,
    }
}

/// How a choice reads.
fn choice(value: &str, words: &RowWords, t: &Tongue) -> Label {
    match value {
        "small" => words.small.clone(),
        "regular" => words.regular.clone(),
        "large" => words.large.clone(),
        "optical" => words.optical.clone(),
        "tight" => words.tight.clone(),
        "custom" => words.custom.clone(),
        "immediately" => words.immediately.clone(),
        "onPointerIdle" => words.pointer_idle.clone(),
        "afterDelay" => words.after_delay.clone(),
        other => Label::from(t.name(other).into_owned()),
    }
}

/// `list` with `kind` in it or not, in the order of [`LINES`].
fn with_line(list: &str, kind: &str, on: bool) -> String {
    let has = |k: &str| list.split(',').any(|part| part.trim().eq_ignore_ascii_case(k));
    let kept: Vec<&str> = LINES.iter().map(|(k, _)| *k).filter(|k| if *k == kind { on } else { has(k) }).collect();
    kept.join(", ")
}

/// A check box for each kind of line nodes can be linked to.
fn lines(ui: &mut Ui, def: &ScreenDef, held: &str, sent: &mut Vec<Msg>, words: &RowWords, t: &Tongue) {
    Text::new(named(t, def.label)).show(ui);
    for (kind, word) in &LINES {
        let on = held.split(',').any(|part| part.trim().eq_ignore_ascii_case(kind));
        let check = Checkbox::new(Bind::given(on)).label(word(words).clone()).id_salt(("glyphcraftSettings.line", *kind));
        if let Some(next) = check.show(ui).events.committed() {
            sent.push(set(def.id, json!(with_line(held, kind, *next))));
        }
    }
}

/// The button that gives every guide opacity the value of the first one.
fn one_opacity(ui: &mut Ui, values: &Values, sent: &mut Vec<Msg>, words: &RowWords) {
    let all = values.get(GUIDE_OPACITY);
    let differs = GUIDE_OPACITY_KINDS.iter().any(|(_, id)| values.get(id) != all);
    if Button::new(words.one_opacity.clone()).enabled(differs).show(ui).clicked() && differs {
        // The metric lines never follow the first one by themselves, so they are given its number.
        sent.extend(GUIDE_OPACITY_KINDS.iter().map(|(kind, id)| {
            let own = if *kind == "metricLines" { all.cloned() } else { None };
            set(id, own.unwrap_or(Value::Null))
        }));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::ui::testing::Fixture;
    use egui::{Key, Modifiers, vec2};

    use super::*;

    fn shown(section: &'static str, values: Values) -> (Fixture, Rc<RefCell<Vec<Msg>>>) {
        let posted = Rc::new(RefCell::new(Vec::<Msg>::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            show(ui, section, &values, &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.room(vec2(700.0, 1600.0)).settle();
        (fixture, posted)
    }

    /// A choice, a number and the kinds of line post `settings.set` with values the setting takes.
    #[test]
    fn each_kind_of_control_writes_its_setting() {
        let mut settings = UserSettings::new();
        let (mut fixture, posted) = shown("appearance", values(&settings));
        let large = fixture.by_label("Large").expect("the Large segment");
        fixture.click(&large).settle();
        let width = fixture.by_label("Text View Width").expect("the width field");
        fixture.click(&width).key(Key::A, Modifiers::COMMAND).type_text("5000").key(Key::Enter, Modifiers::NONE).settle();
        assert_eq!(*posted.borrow(), vec![set("appearance.handleSize", json!("large")), set("appearance.textViewWidth", json!(5000.0))]);

        let (mut fixture, posted) = shown("editing", values(&settings));
        let metric = fixture.by_label("Metric Lines").expect("the metric lines box");
        fixture.click(&metric).settle();
        assert_eq!(*posted.borrow(), vec![set(POWER_GUIDE_KINDS, json!("local, global, zone"))]);

        settings.set(GUIDE_OPACITY_KINDS[1].1, json!(20)).unwrap();
        let (mut fixture, posted) = shown("appearance", values(&settings));
        let one = fixture.by_label("Use One Value for All").expect("the button");
        fixture.click(&one).settle();
        assert_eq!(posted.borrow().len(), GUIDE_OPACITY_KINDS.len());
        let shared = values(&settings).get(GUIDE_OPACITY).cloned().unwrap();
        assert!(posted.borrow().contains(&set("appearance.guideOpacity.metricLines", shared)), "the metric lines are given the number");
    }

    #[test]
    fn a_kind_of_line_goes_and_comes_back_in_its_place() {
        assert_eq!(with_line("Zone,local , metric", "metric", false), "local, zone");
        assert_eq!(with_line("local, zone", "global", true), "local, global, zone");
        assert_eq!(with_line("local", "local", false), "");
    }
}
