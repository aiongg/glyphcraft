//! Features that are no entry of the font: those in files its code includes, and those written in its shared code. The
//! rules of both show like those of an entry; the text of a
//! whole file is in [`super::included`].

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::features::glyph_refs::{Kind, text, tokenize};
use glyphcraft_model::Features;
use glyphcraft_textlayout::preview::Source;
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::{PreviewShaper, WidthCache};

use super::{FeaturesPlace, FeaturesWords};
use crate::places::PlaceCx;
use crate::places::proof::set::{self, Room, Setting};
use crate::places::shared::order::Kind as Sort;
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// The longest code read for them.
const LONGEST: usize = 4 << 20;
/// Features a font gets from its kerning and its anchors: that one works does not say that a file holds it.
const BUILT: [&str; 10] = ["kern", "dist", "mark", "mkmk", "abvm", "blwm", "curs", "opbd", "lfbd", "rtbd"];

/// A feature that is no entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Filed {
    pub tag: String,
    /// The entry that holds it, or that includes files.
    pub entry: EntryKey,
    /// It stands in a file, not in the entry itself.
    pub file: bool,
}

/// What is known of the included files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Known {
    /// The font includes none, or what they hold is listed.
    #[default]
    All,
    /// The preview font that says it is being built.
    Waits,
    /// They could not be read, or the code does not work.
    Failed,
}

/// The features of a font that are no entries, and the one that is chosen.
#[derive(Default)]
pub struct Files {
    document: u64,
    features: Option<Arc<Features>>,
    /// The first entry that includes a file.
    includes: Option<EntryKey>,
    shared: Vec<Filed>,
    pub list: Vec<Filed>,
    pub known: Known,
    pub chosen: Option<String>,
    /// The features that are off in the lines over the rules.
    pub off: HashSet<String>,
}

impl Files {
    /// Follows the font. `setting` is what texts are set with: its features are those that work, wherever they are written.
    pub fn sync(&mut self, document: u64, features: &Arc<Features>, setting: &Setting) {
        if self.document != document {
            *self = Files { document, ..Files::default() };
        }
        if self.features.as_ref().is_none_or(|f| !Arc::ptr_eq(f, features)) {
            self.features = Some(Arc::clone(features));
            (self.includes, self.shared) = outside(features);
        }
        // Until the preview font of a change is there, the one before it stands for it.
        let settled = setting.wake.is_none();
        let working = setting.shaper().map(|s| s.features().iter().map(|t| tag_of(t.to_be_bytes())).collect::<Vec<_>>());
        self.known = match (&self.includes, &working) {
            (None, _) | (Some(_), Some(_)) => Known::All,
            (Some(_), None) if setting.error.is_some() => Known::Failed,
            (Some(_), None) => Known::Waits,
        };
        if settled || self.list.is_empty() || self.includes.is_none() {
            self.list = listed(features, self.includes.as_ref(), &self.shared, working.as_deref().unwrap_or_default());
        } else {
            self.list.retain(|f| !is_entry(features, &f.tag));
        }
        if settled {
            let list = &self.list;
            self.off.retain(|tag| list.iter().any(|f| f.tag == *tag));
        }
        if self.chosen.as_ref().is_some_and(|tag| self.of(tag).is_none()) {
            self.chosen = None;
        }
    }

    pub fn of(&self, tag: &str) -> Option<&Filed> {
        self.list.iter().find(|f| f.tag == tag)
    }
}

fn tag_of(bytes: [u8; 4]) -> String {
    String::from_utf8_lossy(&bytes).trim_end().to_string()
}

fn is_entry(features: &Features, tag: &str) -> bool {
    features.features.iter().any(|e| e.name == tag)
}

/// The first entry that includes a file, and the features written out in the shared code.
fn outside(features: &Features) -> (Option<EntryKey>, Vec<Filed>) {
    let mut includes = None;
    let mut shared: Vec<Filed> = Vec::new();
    for (kind, entries) in [(EntryKind::Prefix, &features.prefixes), (EntryKind::Feature, &features.features)] {
        for (index, entry) in entries.iter().enumerate().filter(|(_, e)| !e.disabled && e.code.len() <= LONGEST) {
            let code = entry.code.as_str();
            if !code.contains("include") && !(kind == EntryKind::Prefix && code.contains("feature")) {
                continue;
            }
            let key = || EntryKey { kind, name: entry.name.clone(), index };
            let toks = tokenize(code);
            for (at, tok) in toks.iter().enumerate().filter(|(_, t)| t.kind == Kind::Word) {
                let next = |by: usize| toks.get(at + by);
                let opens = |by: usize| next(by).is_some_and(|t| t.kind == Kind::Punct(b'{'));
                let extension = next(2).is_some_and(|t| text(code, t) == "useExtension");
                match text(code, tok) {
                    "include" if includes.is_none() && next(1).is_some_and(|t| t.kind == Kind::Punct(b'(')) => includes = Some(key()),
                    // `feature smcp {` holds rules; `feature smcp;` in `aalt` only names it.
                    "feature" if kind == EntryKind::Prefix && (opens(2) || extension && opens(3)) => {
                        let tag = next(1).map(|t| text(code, t)).unwrap_or_default();
                        if !tag.is_empty() && !shared.iter().any(|f| f.tag == tag) {
                            shared.push(Filed { tag: tag.to_string(), entry: key(), file: false });
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    (includes, shared)
}

/// The features that are no entries: those of the shared code, then what works in the font and stands nowhere else.
fn listed(features: &Features, includes: Option<&EntryKey>, shared: &[Filed], working: &[String]) -> Vec<Filed> {
    let mut out: Vec<Filed> = shared.iter().filter(|f| !is_entry(features, &f.tag)).cloned().collect();
    if let Some(entry) = includes {
        for tag in working {
            if !BUILT.contains(&tag.as_str()) && !is_entry(features, tag) && !out.iter().any(|f| f.tag == *tag) {
                out.push(Filed { tag: tag.clone(), entry: entry.clone(), file: true });
            }
        }
    }
    out
}

/// Glyphs that fonts join, tried beside the font's own characters.
const JOINED: &str = "fi fl ff ffi ffl fb fh fj fk ft tt ct st sp Th 1/2 1/4 3/4 1st 2nd 2a -> ";
/// Most characters tried.
const TRIED: usize = 3_000;

/// The glyphs a feature that is no entry puts in the place of others, with what they were read from.
pub struct Made {
    tag: String,
    document: (u64, u64),
    shaper: Arc<PreviewShaper>,
    glyphs: Rc<Vec<Arc<str>>>,
}

impl FeaturesPlace {
    /// The glyphs that come out of the font's characters with the feature `tag` and not without it: what
    /// follows a language, or glyphs no character has, is not among them. Nothing while there is no preview font.
    pub(super) fn made(&mut self, cx: &mut PlaceCx<'_>, tag: &str) -> Rc<Vec<Arc<str>>> {
        let weight = cx.focus.weight;
        let setting = self.shapers.of(cx, weight);
        let document = (cx.view.doc.id, cx.view.doc.revision);
        let Some((shaper, feature)) = setting.shaper().zip(glyphcraft_textlayout::tag(tag)) else { return Rc::default() };
        if let Some(made) = self.made.as_ref().filter(|m| m.tag == tag && m.document == document && Arc::ptr_eq(&m.shaper, shaper)) {
            return Rc::clone(&made.glyphs);
        }
        let codes = cx.view.doc.order.letters().filter(|e| e.kind != Sort::Mark).filter_map(|e| e.code).filter_map(char::from_u32);
        let text: String = JOINED.chars().chain(codes.filter(|c| !c.is_control())).take(TRIED).collect();
        let room = Room { width: 0.0, wraps: false };
        let names = |on: bool| {
            let lines = set::set(&cx.view, &setting, &WidthCache::new(), &text, room, &[FeatureSetting::global(feature, on)]);
            let letters = lines.into_iter().flat_map(|line| line.letters);
            letters.filter_map(|letter| if let Source::Glyph(name) = letter.source { Some(name) } else { None })
        };
        let mut known: HashSet<Arc<str>> = names(false).collect();
        let glyphs: Rc<Vec<Arc<str>>> = Rc::new(names(true).filter(|name| known.insert(Arc::clone(name))).collect());
        self.made = Some(Made { tag: tag.to_string(), document, shaper: Arc::clone(shaper), glyphs: Rc::clone(&glyphs) });
        glyphs
    }
}

/// What shared code without a name is called, by what it begins with.
pub fn unnamed(code: &str, words: &FeaturesWords) -> String {
    let first = code.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or_default();
    let says = if first.starts_with("include") {
        &words.unnamed_files
    } else if first.starts_with("languagesystem") {
        &words.unnamed_languages
    } else {
        &words.unnamed
    };
    says.as_str().to_string()
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::Snippet;

    use super::*;

    #[test]
    fn features_of_files_and_of_shared_code_are_known_and_told_apart() {
        let entry = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), ..Snippet::default() };
        let features = Features {
            prefixes: vec![entry("", "# include(no.fea);\ninclude(features/liga.fea);\nfeature smcp { sub a by b; } smcp;")],
            features: vec![entry("aalt", "feature salt;"), entry("locl", "sub a by b;")],
            ..Features::default()
        };
        let (includes, shared) = outside(&features);
        assert_eq!(includes.as_ref().map(|k| (k.kind, k.index)), Some((EntryKind::Prefix, 0)));
        let working = ["aalt", "kern", "liga", "locl", "smcp"].map(String::from);
        let of = |includes: Option<&EntryKey>| -> Vec<(String, bool)> {
            listed(&features, includes, &shared, &working).into_iter().map(|f| (f.tag, f.file)).collect()
        };
        assert_eq!(of(includes.as_ref()), [("smcp".to_string(), false), ("liga".to_string(), true)]);
        assert_eq!(of(None), [("smcp".to_string(), false)]);
    }
}
