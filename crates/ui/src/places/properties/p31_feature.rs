//! A feature (card P31, [`Thing::Feature`](super::Thing::Feature)). The place Features shows its lists of glyphs and its
//! shared code with the same form.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui};
use glyphcraft_engine::features::EntryKind as Made;
use glyphcraft_engine::features::auto::is_generated;
use glyphcraft_model::Features;
use serde_json::{Value, json};

use super::{Of, Thing};
use crate::places::features::arrange::entries;
use crate::places::features::book::Rule;
use crate::places::features::files::unnamed;
use crate::places::features::language::{self, Language, Languages};
use crate::places::features::words::RuleWords;
use crate::places::features::{DEF, FeaturesWords, picture};
use crate::places::kit::Icon;
use crate::places::kit::panel::{HeadIcon, Kind, Section, Strip, StripPick, Tag, Text, one, switch, tags, what};
use crate::places::proof::effects;
use crate::places::shared::order::Order;
use crate::places::tokens::{Look, part};
use crate::places::{PlaceCx, Seen, glyphs};
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// The form shows.
pub const READY: bool = true;

/// Rules read of a feature: on a page, and pages. Glyphs read of one set, and kept in all.
const PAGE: usize = 1_000;
const PAGES: usize = 10;
const SET: usize = 200;
const MOST: usize = 5_000;
/// Glyphs in the picture at the head.
const PICTURED: usize = 3;
/// Most rules one command takes out.
const REMOVED: usize = 1_000;

craft::ui::words! {
    /// The words of the form.
    pub struct FeatureFormWords {
        export: "glyphcraftFeatureForm.export" = "Export";
        /// Whether the text over the rules is set with a feature that stands in a file.
        preview: "glyphcraftFeatureForm.preview" = "Preview";
        automatic: "glyphcraftFeatureForm.automatic" = "Update automatically";
        /// The name of a stylistic set in the menus of other apps.
        name_in_apps: "glyphcraftFeatureForm.nameInApps" = "Name in apps";
        name: "glyphcraftFeatureForm.name" = "Name";
        languages: "glyphcraftFeatureForm.languages" = "Languages";
        language: "glyphcraftFeatureForm.language" = "Language";
        remove_language: "glyphcraftFeatureForm.removeLanguage" = "Remove Language";
        /// `{name}` is what was typed.
        no_language: template "glyphcraftFeatureForm.noLanguage" = "No language {name}";
        shared: "glyphcraftFeatureForm.shared" = "Rules shared with another language";
        glyphs: "glyphcraftFeatureForm.glyphs" = "Glyphs";
        grid: "glyphcraftFeatureForm.grid" = "Show in Grid";
    }
}

/// What the rules of an entry say, for the code and the glyphs they were read with.
struct Read {
    features: Arc<Features>,
    order: Rc<Order>,
    key: EntryKey,
    /// The languages that have rules of their own, with the ids of those that are for no other language too.
    languages: Vec<(Language, Vec<String>)>,
    /// The glyphs the rules give, or those they move.
    glyphs: Vec<Arc<str>>,
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    read: Option<Read>,
    /// The languages the code of the font names.
    named: Languages,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Thing::Feature(index) = of.thing else { return };
        let Some(name) = cx.view.doc.font.features.features.get(*index).map(|e| e.name.clone()) else { return };
        self.entry(ui, &EntryKey { kind: EntryKind::Feature, name, index: *index }, cx);
    }

    /// The form of a feature, a list of glyphs or shared code.
    pub fn entry(&mut self, ui: &mut Ui, key: &EntryKey, cx: &mut PlaceCx<'_>) {
        let features = Arc::clone(&cx.view.doc.font.features);
        let Some(entry) = key.snippet(&features) else { return };
        self.named.sync(&features);
        if self.read.as_ref().is_none_or(|r| r.key != *key || !Arc::ptr_eq(&r.features, &features) || !Rc::ptr_eq(&r.order, &cx.view.doc.order)) {
            self.read = Some(read(key, &features, cx));
        }
        let Some(read) = &self.read else { return };
        let words = Env::of(ui).words::<FeatureFormWords>();
        let feature = key.kind == EntryKind::Feature;

        // The grid keeps the title of a list over frames: it gets the English one.
        let english = match key.kind {
            EntryKind::Feature => effects::title(&cx.view.doc, &key.name),
            EntryKind::Class => format!("@{}", key.name),
            EntryKind::Prefix if key.name.trim().is_empty() => unnamed(&entry.code, &FeaturesWords::english()),
            EntryKind::Prefix => key.name.clone(),
        };
        let title = match key.kind {
            EntryKind::Feature => effects::title_in(&cx.app.tongue, &cx.view.doc, &key.name),
            EntryKind::Prefix if key.name.trim().is_empty() => unnamed(&entry.code, &Env::of(ui).words::<FeaturesWords>()),
            _ => english.clone(),
        };
        let quiet = match key.kind {
            EntryKind::Feature if english != key.name => key.name.clone(),
            EntryKind::Class => cx.app.tongue.count(read.glyphs.len()),
            _ => String::new(),
        };
        let (view, ink, look) = (cx.view.clone(), cx.ink, &Look::of(ui));
        let few = read.glyphs.get(..PICTURED).unwrap_or(&read.glyphs);
        let paint = |ui: &Ui, rect: Rect| picture::small(ui, rect, (&view, ink), few, part::STRIP_GLYPH, look.ink);
        let sign = match key.kind {
            EntryKind::Prefix => Kind::Icon(Icon::Script),
            _ if few.is_empty() => Kind::Icon(Icon::Joined),
            _ => Kind::Paint(&paint),
        };
        what(ui, sign, &title, &quiet, Vec::new());

        let (exported, automatic) = (!entry.disabled, entry.automatic);
        let made = match key.kind {
            EntryKind::Feature => Made::Feature,
            EntryKind::Class => Made::Class,
            EntryKind::Prefix => Made::Prefix,
        };
        let by_app = automatic || is_generated(made, &entry.name);
        let (export, update) = Section::bare(ui, "feature.state", |ui| {
            let export = switch(ui, words.export.as_str(), Some(exported), false);
            (export, switch(ui, words.automatic.as_str(), Some(automatic), !by_app))
        });
        if let Some(on) = export {
            cx.run("font.features.setDisabled", json!({ "entries": entries(std::slice::from_ref(key)), "disabled": !on }));
        }
        if let Some(on) = update {
            cx.run("font.features.setAutomatic", key.with(&[("automatic", json!(on))]));
        }

        if feature && is_set(&key.name) {
            let label = entry.labels.first().map(|l| (l.language.clone(), l.value.clone()));
            let mut typed = None;
            Section::new("feature.name", words.name_in_apps.as_str()).show(ui, cx, |ui, _| {
                let now = label.as_ref().map_or("", |(_, name)| name.as_str());
                let rect = one(ui);
                typed = Text::new(words.name.as_str(), Some(now)).placeholder(words.name.as_str()).show(ui, rect);
            });
            if let Some(name) = typed {
                set_name(key, label, name.trim(), cx);
            }
        }

        let mut act = None;
        if feature {
            let rule_words = Env::of(ui).words::<RuleWords>();
            let t = &cx.app.tongue;
            let names: Vec<String> = read.languages.iter().map(|(l, _)| language::name_in(t, &rule_words, l, &self.named.list)).collect();
            Section::new("feature.languages", words.languages.as_str()).show(ui, cx, |ui, _| {
                act = tags(ui, &names, words.language.as_str(), words.remove_language.as_str());
            });
        }
        glyph_strip(ui, cx, &english, &read.glyphs, &words);
        match act {
            Some(Tag::Remove(nth)) => {
                let rules = read.languages.get(nth).map(|(_, rules)| rules.as_slice()).unwrap_or_default();
                if rules.is_empty() {
                    cx.say(words.shared.as_str());
                } else {
                    let ids = rules.get(..REMOVED).unwrap_or(rules);
                    cx.run("font.features.removeRules", json!({ "ids": ids, "takeOver": automatic }));
                }
            }
            // A feature is for a language once it has a rule for it, so the place Features begins one.
            Some(Tag::Add(text)) => {
                let rule_words = Env::of(ui).words::<RuleWords>();
                match language::find_in(&cx.app.tongue, &rule_words, &text, &self.named.list, &cx.view.doc.font) {
                    Some((script, language)) => cx.go(DEF.id, json!({ "script": script, "language": language })),
                    None => cx.say(words.no_language.fill(&[("name", &text)])),
                }
            }
            None => {}
        }
    }
}

/// The form of the feature `tag` that is no entry of the font, such as one of an included file. It is changed where it is
/// written, so nothing here can be switched. `made` are the glyphs that come out of it.
pub fn filed(ui: &mut Ui, tag: &str, made: &[Arc<str>], on: bool, cx: &mut PlaceCx<'_>) -> Option<bool> {
    let words = Env::of(ui).words::<FeatureFormWords>();
    let (english, title) = (effects::name(tag), effects::name_in(&cx.app.tongue, tag).into_owned());
    let (view, ink, look) = (cx.view.clone(), cx.ink, &Look::of(ui));
    let paint = |ui: &Ui, rect: Rect| picture::small(ui, rect, (&view, ink), made, part::STRIP_GLYPH, look.ink);
    let sign = if made.is_empty() { Kind::Icon(Icon::Joined) } else { Kind::Paint(&paint) };
    what(ui, sign, &title, if english == tag { "" } else { tag }, Vec::new());
    let turned = Section::bare(ui, "feature.state", |ui| switch(ui, words.preview.as_str(), Some(on), false));
    glyph_strip(ui, cx, english, made, &words);
    turned
}

/// The glyphs of a feature: a press opens one in Edit, the icon shows them all in the grid under `title`, which is English.
fn glyph_strip(ui: &mut Ui, cx: &mut PlaceCx<'_>, title: &str, names: &[Arc<str>], words: &FeatureFormWords) {
    let bare = names.is_empty();
    let grid = HeadIcon::new("grid", Icon::Grid, words.grid.as_str()).off(bare);
    let mut picked = None;
    let pressed = Section::new("feature.glyphs", words.glyphs.as_str()).icon(grid).empty(bare).show(ui, cx, |ui, cx| {
        picked = Strip::new("feature.glyphs", names).show(ui, &cx.view, cx.ink);
    });
    match (picked, pressed) {
        (Some(StripPick::Glyph(name)), _) => cx.open_in_edit(Seen { letters: vec![name], ..Seen::default() }),
        (Some(StripPick::More), _) | (None, Some(_)) => {
            let names: Vec<&str> = names.iter().map(|name| &**name).collect();
            cx.go(glyphs::DEF.id, json!({ "show": { "title": title, "names": names } }));
        }
        (None, None) => {}
    }
}

/// Whether apps show a name for the feature: ss01 to ss20.
fn is_set(tag: &str) -> bool {
    tag.strip_prefix("ss").and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=20).contains(&n))
}

/// Gives a stylistic set the name `name`, in the language of the one it has.
fn set_name(key: &EntryKey, label: Option<(String, String)>, name: &str, cx: &mut PlaceCx<'_>) {
    let has = label.is_some();
    let language = label.map_or_else(|| "dflt".to_string(), |(language, _)| language);
    if !name.is_empty() {
        cx.run("font.features.setLabel", json!({ "tag": key.name, "index": key.index, "language": language, "name": name }));
    } else if has {
        cx.run("font.features.removeLabel", json!({ "tag": key.name, "index": key.index, "language": language }));
    }
}

/// Reads the rules of `key`, or the glyphs of a list.
fn read(key: &EntryKey, features: &Arc<Features>, cx: &mut PlaceCx<'_>) -> Read {
    let mut out =
        Read { features: Arc::clone(features), order: Rc::clone(&cx.view.doc.order), key: key.clone(), languages: Vec::new(), glyphs: Vec::new() };
    let listed = |reply: &Value, key: &str| reply.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    if key.kind == EntryKind::Class {
        let reply = cx.query("font.features.previewName", &json!({ "name": format!("@{}", key.name) })).unwrap_or_default();
        out.glyphs = listed(&reply, "glyphs").iter().filter_map(Value::as_str).map(Arc::from).collect();
        return out;
    }
    let mut seen = std::collections::HashSet::new();
    let mut moved = Vec::new();
    for page in 0..PAGES {
        let mut ask = json!({ "from": page * PAGE, "limit": PAGE, "glyphs": SET });
        if let Some(ask) = ask.as_object_mut() {
            if key.kind == EntryKind::Feature {
                ask.insert("feature".into(), json!(key.name));
            } else {
                ask.extend(key.params());
            }
        }
        let reply = cx.query("font.features.rules", &ask).unwrap_or_default();
        let rules = listed(&reply, "rules");
        for rule in rules.iter().filter_map(Rule::read) {
            take(rule, key, &mut out, &mut seen, &mut moved);
        }
        if rules.len() < PAGE {
            break;
        }
    }
    if out.glyphs.is_empty() {
        out.glyphs = moved;
    }
    out.languages.sort();
    out
}

/// Adds what `rule` says: its results, or in `moved` the glyphs it moves, and the language it is for.
fn take(rule: Rule, key: &EntryKey, out: &mut Read, seen: &mut std::collections::HashSet<Arc<str>>, moved: &mut Vec<Arc<str>>) {
    // Rules of shared code that the feature runs are taken out there.
    if let Some(script) = rule.holds.script.as_ref().filter(|_| rule.entry == *key) {
        let tags = if rule.holds.languages.is_empty() { vec![String::new()] } else { rule.holds.languages.clone() };
        let own = (tags.len() == 1).then(|| rule.id.clone());
        for tag in tags {
            let language = (script.clone(), tag);
            match out.languages.iter_mut().find(|(l, _)| *l == language) {
                Some((_, ids)) => ids.extend(own.clone()),
                None => out.languages.push((language, own.iter().cloned().collect())),
            }
        }
    }
    let bare = rule.results.is_empty();
    let (sets, to) = if bare { (rule.input, moved) } else { (rule.results, &mut out.glyphs) };
    for name in sets.into_iter().flat_map(|set| set.glyphs) {
        if to.len() < MOST && seen.insert(Arc::clone(&name)) {
            to.push(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feature_knows_its_languages_and_glyphs() {
        let rule = |id: &str, script: Value, languages: Value, results: Value| {
            let set = |names: &Value| json!({ "text": "", "class": null, "glyphs": names, "count": 1 });
            let results: Vec<Value> = results.as_array().unwrap().iter().map(|name| set(&json!([name]))).collect();
            let v = json!({
                "id": id, "entry": { "kind": "feature", "name": "locl", "index": 0 }, "kind": "single", "input": [set(&json!(["i"]))], "results": results,
                "origin": "hand", "range": [0, 1], "text": "", "script": script, "languages": languages, "flags": "",
            });
            Rule::read(&v).unwrap()
        };
        let key = EntryKey { kind: EntryKind::Feature, name: "locl".into(), index: 0 };
        let (mut seen, mut moved) = (std::collections::HashSet::new(), Vec::new());
        let mut out = Read { features: Arc::default(), order: Rc::default(), key: key.clone(), languages: Vec::new(), glyphs: Vec::new() };
        for rule in [
            rule("a", Value::Null, json!([]), json!(["i.alt"])),
            rule("b", json!("latn"), json!(["TRK", "AZE"]), json!(["i.trk"])),
            rule("c", json!("latn"), json!(["TRK"]), json!([])),
        ] {
            take(rule, &key, &mut out, &mut seen, &mut moved);
        }
        let languages: Vec<(&str, Vec<String>)> = out.languages.iter().map(|((_, tag), ids)| (tag.as_str(), ids.clone())).collect();
        assert_eq!(languages, [("TRK", vec!["c".to_string()]), ("AZE", Vec::new())], "one rule is for both");
        assert_eq!(out.glyphs.iter().map(|n| &**n).collect::<Vec<_>>(), ["i.alt", "i.trk"]);
        assert_eq!(moved.iter().map(|n| &**n).collect::<Vec<_>>(), ["i"]);
    }
}
