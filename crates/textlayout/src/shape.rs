//! Edit View shaping (rows `text.shaping`, `features.previewScope`): the substitutions of the
//! compiled preview font applied to a tab's text before [`crate::layout()`] places it.
//!
//! The text goes to the shaper as characters: a typed character as itself, a glyph typed by name
//! as its code point, or as the private-use code point the preview font gave it when it has none
//! (`glyphcraft_compile::preview`), so substitutions reach glyphs typed by name too. Only the
//! features active in the tab apply: every other feature of the font is turned off, the shaper's
//! defaults for the script included. Localized Forms turns `locl` on and sets the OpenType script
//! and language tags. An active positional feature (`init`, `medi`, …) of a joining script is left
//! to the shaper, which applies it where the joining calls for it: asked for over the whole run, it
//! would give every letter one form. In a script whose letters stand by themselves, `ccmp` counts for a letter with marks
//! even where it is not active: accents above one another have glyphs of their own there. A letter without marks is not taken
//! apart, so that it can be edited.
//!
//! Of the glyphs read back, a preview font with a `GPOS` also gives what the active features add to their place and
//! advance ([`ShapedAs`]). Advances, kerning, marks and cursive attachment come from the live model in
//! [`crate::layout()`], so width, kerning and anchor edits show without compiling the features again; the features that
//! would place them a second time ([`LIVE`]) stay off. Distances the font keeps in its own code are not in that model. They
//! come from the compiled font without the lookups generated from the kerning table and the anchors
//! ([`PreviewShaper::with_generated`]): a text is then shaped without the kerning of the code and again with it, and the
//! difference is what the code adds to a glyph ([`Kern`]). As in the exported font it adds to the pair of the table.
//!
//! A run of shapeable items ends at a line break, a missing character and a glyph the preview font
//! does not have (added since the last compile, or not exported); those items keep their own
//! glyph. In a tab with lines of both directions a run also ends where the bidirectional level
//! changes, and every run is shaped in its own direction. Each run is split into script runs, and
//! each script run is shaped once. A shaping error leaves that script run unshaped, and the first
//! message is kept on the layout.
//!
//! What a text shaped to depends on its characters, the direction and the features, not on the
//! glyphs' outlines or widths, so a [`PreviewShaper`] keeps its last shapings: laying the same text
//! out again after a node or kerning edit, or for a second view of it, shapes nothing.
//! [`PreviewShaper::shape_ahead`] fills that store on any thread.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};

use glyphcraft_model::Font;
use glyphcraft_shaping::script::is_mark;
use glyphcraft_shaping::{CodeDistances, FeatureSetting, MAX_FEATURES, ShapeError, ShapeRequest, ShapingFont, Tag};

use crate::bidi::direction_at;
use crate::strings::is_ignorable;
use crate::text::{Item, Text};
use glyphcraft_spacing::kerning::Direction;

/// The `locl` feature tag, which Localized Forms turns on.
pub const LOCL: Tag = Tag::new(b"locl");

/// The features of `GPOS` whose work [`crate::layout()`] does from the live model.
pub const LIVE: &[Tag] = &[Tag::new(b"kern"), Tag::new(b"mark"), Tag::new(b"mkmk"), Tag::new(b"curs"), Tag::new(b"abvm"), Tag::new(b"blwm")];

/// The features of [`LIVE`] that put marks on their letters. The font's own places count where the glyphs have no anchors, as
/// in an imported font that keeps them in its code.
const MARKS: &[Tag] = &[Tag::new(b"mark"), Tag::new(b"mkmk"), Tag::new(b"abvm"), Tag::new(b"blwm")];

/// The features a joining letter takes one of by its neighbours.
const POSITIONAL: &[&[u8; 4]] = &[b"isol", b"init", b"medi", b"fina", b"med2", b"fin2", b"fin3"];
const CCMP: Tag = Tag::new(b"ccmp");
const KERN: Tag = Tag::new(b"kern");
const DIST: Tag = Tag::new(b"dist");
const CURS: Tag = Tag::new(b"curs");
/// The features a shaper uses by itself where a script asks for them: the letters of its syllables are not to be read
/// without them, and no app offers them as a choice.
const BY_SCRIPT: &[&[u8; 4]] = &[
    b"nukt", b"akhn", b"rphf", b"rkrf", b"pref", b"blwf", b"abvf", b"half", b"pstf", b"vatu", b"cjct", b"cfar", b"pres", b"abvs", b"blws", b"psts",
    b"haln", b"dist", b"ljmo", b"vjmo", b"tjmo", b"stch", b"mset",
];
/// The scripts whose letters stand by themselves: no feature is needed to read them.
const PLAIN_SCRIPTS: &[&[u8; 4]] = &[
    b"Latn", b"Grek", b"Cyrl", b"Armn", b"Geor", b"Geok", b"Hani", b"Hira", b"Kana", b"Bopo", b"Cher", b"Copt", b"Goth", b"Runr", b"Ogam", b"Zyyy",
    b"Zinh", b"Zzzz",
];
/// The scripts whose letters join, by Unicode script tag.
const JOINING_SCRIPTS: &[&[u8; 4]] =
    &[b"Arab", b"Syrc", b"Adlm", b"Chrs", b"Rohg", b"Mand", b"Mani", b"Mong", b"Nkoo", b"Ougr", b"Phag", b"Phlp", b"Sogd"];

/// A compiled preview font ready for Edit View: the shaping font, the names of its glyphs and its
/// substitution features. Build it once per preview font and share it.
pub struct PreviewShaper {
    font: Arc<ShapingFont>,
    names: Arc<[Arc<str>]>,
    ids: Arc<HashMap<Arc<str>, u16>>,
    private_use: Arc<HashMap<u16, u32>>,
    features: Vec<Tag>,
    /// The glyphs that are marks.
    marks: Arc<HashSet<u16>>,
    /// The `GPOS` lookups generated from the kerning table and the anchors; `None` when nobody said.
    generated: Option<Arc<[u16]>>,
    /// The distances of the font's own code, read when a line is first shaped.
    code: OnceLock<Option<CodeDistances>>,
    /// The last shapings, newest last.
    shaped: Mutex<VecDeque<(ShapeKey, Arc<Shaped>)>>,
}

/// Shapings one [`PreviewShaper`] keeps.
const MAX_KEPT: usize = 4;

/// What a shaping depends on: the characters of the items (`None` ends a run), and how they are
/// shaped.
#[derive(PartialEq, Eq)]
struct ShapeKey {
    chars: Vec<Option<char>>,
    /// The items before which a run ends.
    apart: Vec<usize>,
    direction: Direction,
    levels: Option<Vec<u8>>,
    /// The items of a column that are shaped as a line.
    turned: Vec<bool>,
    on: Vec<bool>,
    /// With the kerning of the font's code.
    kerned: bool,
    language: Option<String>,
}

/// The glyphs of every item and the first shaping error.
type Shaped = (ShapedItems, Option<String>);

impl std::fmt::Debug for PreviewShaper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewShaper").field("glyphs", &self.names.len()).field("features", &self.features).finish()
    }
}

impl PreviewShaper {
    /// `glyph_order`: the font's glyph names in glyph-id order (at most 65,536 are read);
    /// `private_use`: (code point, glyph id) for the glyphs without a code point; `features`: the
    /// font's feature tags (each kept once, at most [`MAX_FEATURES`]).
    pub fn new(bytes: Arc<[u8]>, glyph_order: &[String], private_use: &[(u32, u16)], features: &[Tag]) -> Result<Self, ShapeError> {
        let font = ShapingFont::new(bytes, private_use)?;
        let names: Arc<[Arc<str>]> = glyph_order.iter().take(usize::from(u16::MAX) + 1).map(|n| Arc::from(n.as_str())).collect();
        let mut ids = HashMap::with_capacity(names.len());
        for (gid, name) in (0..=u16::MAX).zip(names.iter()) {
            ids.entry(name.clone()).or_insert(gid);
        }
        let mut reverse = HashMap::with_capacity(private_use.len());
        for &(cp, gid) in private_use.iter().take(glyphcraft_shaping::MAX_PRIVATE_USE) {
            reverse.entry(gid).or_insert(cp);
        }
        let mut tags: Vec<Tag> = Vec::new();
        for tag in features {
            if tags.len() < MAX_FEATURES && !tags.contains(tag) {
                tags.push(*tag);
            }
        }
        let marks = Arc::new(font.marks());
        Ok(Self {
            marks,
            font: Arc::new(font),
            names,
            ids: Arc::new(ids),
            private_use: Arc::new(reverse),
            features: tags,
            generated: None,
            code: OnceLock::new(),
            shaped: Mutex::default(),
        })
    }

    /// Lines take the distances of the font's own code too. `generated`: the `GPOS` lookups made from the kerning table and
    /// the anchors, whose work [`crate::layout()`] does from the live model.
    pub fn with_generated(self, generated: &[u16]) -> Self {
        Self { generated: Some(Arc::from(generated)), code: OnceLock::new(), ..self }
    }

    fn code(&self) -> Option<&CodeDistances> {
        self.code.get_or_init(|| self.font.code_distances(self.generated.as_deref()?)).as_ref()
    }

    /// Whether the font's own code kerns or spaces letters.
    pub fn has_code_distances(&self) -> bool {
        self.code().is_some_and(|code| code.kern || code.dist || code.curs)
    }

    /// Another state of the preview font, with the same glyphs and features: only `bytes` differ.
    pub fn with_bytes(&self, bytes: Arc<[u8]>) -> Result<Self, ShapeError> {
        Ok(Self {
            font: Arc::new(self.font.with_bytes(bytes)?),
            names: Arc::clone(&self.names),
            ids: Arc::clone(&self.ids),
            private_use: Arc::clone(&self.private_use),
            features: self.features.clone(),
            marks: Arc::clone(&self.marks),
            generated: self.generated.clone(),
            code: OnceLock::new(),
            shaped: Mutex::default(),
        })
    }

    /// The same font after some of its glyphs got other names: `(before, after)`.
    pub fn renamed(&self, names: &HashMap<String, String>) -> Self {
        let new = |name: &Arc<str>| names.get(&**name).map_or_else(|| Arc::clone(name), |new| Arc::from(new.as_str()));
        let names: Arc<[Arc<str>]> = self.names.iter().map(new).collect();
        let mut ids = HashMap::with_capacity(names.len());
        for (gid, name) in (0u16..=u16::MAX).zip(names.iter()) {
            ids.entry(Arc::clone(name)).or_insert(gid);
        }
        Self {
            font: Arc::clone(&self.font),
            names,
            ids: Arc::new(ids),
            private_use: Arc::clone(&self.private_use),
            features: self.features.clone(),
            marks: Arc::clone(&self.marks),
            generated: self.generated.clone(),
            code: OnceLock::new(),
            shaped: Mutex::default(),
        }
    }

    /// The names of the glyphs that are marks.
    pub fn marks(&self) -> impl Iterator<Item = &Arc<str>> {
        self.marks.iter().filter_map(|gid| self.glyph_name(*gid))
    }

    /// The font's feature tags, each once.
    pub fn features(&self) -> &[Tag] {
        &self.features
    }

    /// Whether a layout of `text` in one direction and with kerning finds its shaping kept.
    pub fn is_shaped(&self, font: &Font, text: &Text, direction: Direction, active: &[Tag], localized: Option<(Tag, Tag)>) -> bool {
        let shaping = Shaping { shaper: self, active, localized };
        self.kept(&shaping.key(font, text, direction, None, true)).is_some()
    }

    /// Shapes `text` for the layouts in one direction and with kerning to come, which find it kept.
    pub fn shape_ahead(&self, font: &Font, text: &Text, direction: Direction, active: &[Tag], localized: Option<(Tag, Tag)>) {
        shape_items(font, text, (direction, None, &[]), None, &Shaping { shaper: self, active, localized }, true);
    }

    fn kept(&self, key: &ShapeKey) -> Option<Arc<Shaped>> {
        // A poisoned store is only a cache.
        let mut kept = self.shaped.lock().ok()?;
        let at = kept.iter().position(|(k, _)| k == key)?;
        let found = kept.remove(at)?;
        let shaped = Arc::clone(&found.1);
        kept.push_back(found);
        Some(shaped)
    }

    fn keep(&self, key: ShapeKey, shaped: &Arc<Shaped>) {
        let Ok(mut kept) = self.shaped.lock() else { return };
        while kept.len() >= MAX_KEPT {
            kept.pop_front();
        }
        kept.push_back((key, Arc::clone(shaped)));
    }

    /// The language system a text of `scripts` goes without attached marks for ([`ShapingFont::without_marks`]).
    pub fn without_marks(&self, scripts: &[Tag], language: Option<Tag>) -> Option<(Tag, Tag)> {
        self.font.without_marks(scripts, language)
    }

    /// The glyph id of a glyph of the preview font.
    pub fn glyph_id(&self, name: &str) -> Option<u16> {
        self.ids.get(name).copied()
    }

    /// The name of a glyph id of the preview font.
    pub fn glyph_name(&self, gid: u16) -> Option<&Arc<str>> {
        self.names.get(usize::from(gid))
    }

    /// The glyph the font's own `cmap` gives each character.
    pub fn nominal(&self, text: impl IntoIterator<Item = char>) -> Vec<Option<u16>> {
        self.font.nominal(text)
    }

    /// The shaping font.
    pub(crate) fn shaping_font(&self) -> &ShapingFont {
        &self.font
    }

    /// Whether this font, with a `GPOS` of its own, puts the last character of `text`, a mark, on those before it: it moves
    /// the mark, or takes it into their glyph.
    pub fn places_mark(&self, text: &str) -> bool {
        let Some((at, _)) = text.char_indices().next_back() else { return false };
        if !self.font.has_positioning() {
            return false;
        }
        // Hebrew, Arabic and the other scripts that run to the left.
        let leftward = |c: char| matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF);
        let direction =
            if text.chars().any(leftward) { glyphcraft_shaping::Direction::RightToLeft } else { glyphcraft_shaping::Direction::LeftToRight };
        let request = ShapeRequest {
            text,
            direction,
            script: glyphcraft_shaping::script::itemize(text).first().map(|run| run.script),
            language: None,
            features: &[],
            advances: None,
            vertical: None,
            drop_ignorable: false,
            by_character: true,
        };
        let Ok(glyphs) = glyphcraft_shaping::shape(&self.font, &request) else { return false };
        let own = glyphs.iter().filter(|glyph| usize::try_from(glyph.cluster).is_ok_and(|cluster| cluster == at));
        let mut own = own.peekable();
        own.peek().is_none() || own.any(|glyph| glyph.x_offset != 0 || glyph.y_offset != 0)
    }

    /// Whether the preview font has the glyph.
    pub fn has_glyph(&self, name: &str) -> bool {
        self.ids.contains_key(name)
    }

    /// The character that reaches the glyph `name` through the preview font: its private-use code
    /// point when it has one, else the character it was typed as, else its first code point in
    /// the model. `None` when the preview font lacks the glyph.
    pub fn char_of(&self, font: &Font, name: &str, typed: Option<char>) -> Option<char> {
        let gid = *self.ids.get(name)?;
        if let Some(cp) = self.private_use.get(&gid) {
            return char::from_u32(*cp);
        }
        typed.or_else(|| font.glyph(name)?.unicodes.iter().find_map(|u| char::from_u32(*u)))
    }
}

/// A tag from text: one to four printable ASCII characters, not starting with a space, padded with
/// spaces.
pub fn tag(text: &str) -> Option<Tag> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 4 || !bytes.iter().all(|b| (0x20..=0x7e).contains(b)) || bytes.first() == Some(&b' ') {
        return None;
    }
    let mut out = [b' '; 4];
    for (slot, b) in out.iter_mut().zip(bytes) {
        *slot = *b;
    }
    Some(Tag::new(&out))
}

/// What Edit View shapes a tab's text with.
#[derive(Clone, Copy, Debug)]
pub struct Shaping<'a> {
    pub shaper: &'a PreviewShaper,
    /// The features active in the tab (the Features menu).
    pub active: &'a [Tag],
    /// Localized Forms: the OpenType script and language tags it evaluates `locl` for; `None`
    /// when it is off.
    pub localized: Option<(Tag, Tag)>,
}

impl Shaping<'_> {
    /// Every feature of the font: whether it is active (and `locl` with Localized Forms).
    fn on(&self) -> Vec<bool> {
        let code = self.shaper.code();
        let on = |tag: &Tag| {
            !LIVE.contains(tag) && self.active.contains(tag)
                || (*tag == LOCL && self.localized.is_some())
                || code.is_some_and(|code| *tag == DIST && code.dist || *tag == CURS && code.curs)
        };
        self.shaper.features().iter().map(on).collect()
    }

    /// What the shaping of `text` depends on.
    fn key(&self, font: &Font, text: &Text, direction: Direction, levels: Option<&[u8]>, kerned: bool) -> ShapeKey {
        let current = text.current_glyph();
        // The letters beside a joiner join across it, whether the font has it or not, and letters join to one the font lacks.
        let hidden = |c: &char| is_ignorable(*c);
        let chars = text
            .items()
            .iter()
            .map(|item| match item {
                Item::Glyph { name, typed } => self.shaper.char_of(font, name, *typed).or(typed.filter(hidden)),
                Item::Placeholder => current.and_then(|n| self.shaper.char_of(font, n, None)),
                Item::Missing(c) => Some(*c),
                Item::LineBreak => None,
            })
            .collect();
        let kerned = kerned && direction != Direction::Vertical && self.shaper.code().is_some_and(|code| code.kern);
        let levels = levels.map(<[u8]>::to_vec);
        ShapeKey { chars, apart: Vec::new(), direction, levels, turned: Vec::new(), on: self.on(), kerned, language: self.language() }
    }

    /// [`opentype_language`] of Localized Forms' script and language.
    fn language(&self) -> Option<String> {
        let (script, language) = self.localized?;
        opentype_language(script, language)
    }
}

/// The language tag that carries an OpenType script and language to the shaper (private-use subtags
/// `hbsc` and `hbot`); `None` for `DFLT` with `dflt`, the shaper's own choice.
pub fn opentype_language(script: Tag, language: Tag) -> Option<String> {
    let text = |tag: Tag| -> String { tag.to_be_bytes().iter().filter(|b| b.is_ascii_alphanumeric()).map(|b| char::from(*b)).collect() };
    let (script, language) = (text(script), text(language));
    let mut out = String::from("x");
    if !script.is_empty() && script != "DFLT" {
        out.push_str("-hbsc");
        out.push_str(&script.to_ascii_lowercase());
    }
    if !language.is_empty() && language != "dflt" {
        out.push_str("-hbot");
        out.push_str(&language);
    }
    (out.len() > 1).then_some(out)
}

/// Whether a script asks for the feature by itself, so that it is no choice of the person's.
pub fn is_by_script(tag: Tag) -> bool {
    BY_SCRIPT.iter().any(|t| tag == Tag::new(t))
}

fn is(list: &[&[u8; 4]], tag: Tag) -> bool {
    list.iter().any(|t| tag == Tag::new(t))
}

/// What of `settings` goes to the shaper for text in `script`; the rest is left to it. In a script whose letters join or
/// stand in syllables it knows which letter takes which feature. A letter may first have to be taken apart (`ccmp`): in many
/// Arabic fonts only the letters without their dots have an initial form. The forms by the place in the word can be
/// switched off.
fn settings_for(script: Tag, settings: &[FeatureSetting]) -> Vec<FeatureSetting> {
    if is(PLAIN_SCRIPTS, script) {
        return settings.to_vec();
    }
    let joins = is(JOINING_SCRIPTS, script);
    let joined = settings.iter().any(|f| f.value > 0 && is(POSITIONAL, f.tag));
    let own = |f: &&FeatureSetting| {
        if is(POSITIONAL, f.tag) {
            !joins || f.value > 0
        } else if f.tag == CCMP {
            !joins || joined
        } else {
            is_by_script(f.tag)
        }
    };
    settings.iter().filter(|f| !own(f)).cloned().collect()
}

/// The byte ranges of the letters of `text` that have marks, each with its marks: at most `most`, of which the last then
/// reaches to the end of the last such letter. Marks before the first letter are on none.
fn marked_letters(text: &str, shaper: &PreviewShaper, most: usize) -> Vec<Range<usize>> {
    let is_mark = |c: char| is_mark(c) || shaper.font.private_use_glyph(u32::from(c)).is_some_and(|glyph| shaper.marks.contains(&glyph));
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut letter = None;
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        if !is_mark(c) {
            // A joiner between a letter and its mark is no letter.
            if !is_ignorable(c) {
                letter = Some(at);
            }
        } else if let Some(start) = letter {
            let full = out.len() >= most;
            match out.last_mut() {
                Some(last) if full || last.start == start => last.end = end,
                None if full => return out,
                _ => out.push(start..end),
            }
        }
    }
    out
}

/// A glyph an item shaped to, and what the features added to its advance and moved it by, in font units. Nothing is moved
/// in vertical text.
#[derive(Clone, Debug)]
pub(crate) struct ShapedAs {
    pub name: Arc<str>,
    pub spacing: f64,
    pub moved: (f64, f64),
    /// What the kerning of the font's code adds to both.
    pub kern: Kern,
    /// It takes room in the line: it is no mark.
    pub room: bool,
    pub on: Option<On>,
}

/// What the kerning in the font's code adds to the advance of a glyph and moves it by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Kern {
    pub spacing: f64,
    pub moved: (f64, f64),
    /// It comes after cursive attachment, so attached letters keep it.
    pub after_joining: bool,
}

/// Where the compiled font puts a mark: on the glyph with room that is `back` such glyphs before the nearest one, its origin
/// `x` and `y` from that glyph's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct On {
    pub back: usize,
    pub x: f64,
    pub y: f64,
}

const COLUMN_FORMS: [Tag; 2] = [Tag::new(b"vert"), Tag::new(b"vrt2")];

/// Per text item, the glyphs it shaped to (see [`shape_items`]).
type ShapedItems = Vec<Option<Vec<ShapedAs>>>;

/// The glyphs each item shows after shaping: `None` keeps the item's own glyph; an empty list
/// means the item's glyph merged into an earlier item's (the components of a ligature after the
/// first); more than one glyph means the item became several. The second value is the first
/// shaping error. `levels` holds the bidirectional level of every item (`None`: all read in
/// `direction`), `kerned` whether the kerning of the font's code counts.
pub(crate) fn shape_items(
    font: &Font,
    text: &Text,
    (direction, levels, turned): (Direction, Option<&[u8]>, &[bool]),
    apart: Option<&BTreeSet<usize>>,
    shaping: &Shaping<'_>,
    kerned: bool,
) -> Arc<Shaped> {
    let mut key = shaping.key(font, text, direction, levels, kerned);
    key.apart = apart.into_iter().flatten().copied().collect();
    key.turned = turned.to_vec();
    if let Some(kept) = shaping.shaper.kept(&key) {
        return kept;
    }
    let mut out: ShapedItems = vec![None; key.chars.len()];
    let mut error = None;
    let settings: Vec<FeatureSetting> = shaping
        .shaper
        .features()
        .iter()
        .zip(&key.on)
        .filter(|(tag, _)| !MARKS.contains(tag))
        .map(|(tag, on)| FeatureSetting::global(*tag, *on))
        .collect();
    // A run that lies on its side takes no forms for columns.
    let across: Vec<FeatureSetting> = settings.iter().filter(|setting| !COLUMN_FORMS.contains(&setting.tag)).cloned().collect();
    let request = |(level, lies): (Option<u8>, bool)| Request {
        direction: if lies { Direction::Ltr } else { direction_at(direction, level) },
        settings: if lies { &across } else { &settings },
        kerned: key.kerned,
        language: key.language.as_deref(),
    };
    let mut run = Run::default();
    let mut run_way = (None, false);
    for (i, c) in key.chars.iter().enumerate() {
        let way = (levels.and_then(|l| l.get(i).copied()), key.turned.get(i).copied().unwrap_or(false));
        if c.is_none() || way != run_way || key.apart.contains(&i) {
            run.flush(shaping.shaper, &request(run_way), &mut out, &mut error);
            run_way = way;
        }
        if let Some(c) = c {
            run.push(i, *c);
        }
    }
    run.flush(shaping.shaper, &request(run_way), &mut out, &mut error);
    // A joiner shows its own glyph where the font has one, and takes no room where it has none.
    for (slot, (c, item)) in out.iter_mut().zip(key.chars.iter().zip(text.items())) {
        if c.is_some_and(is_ignorable) {
            *slot = match item {
                Item::Glyph { name, .. } if font.glyph(name).is_some() => None,
                _ => Some(Vec::new()),
            };
        } else if matches!(item, Item::Missing(_)) {
            *slot = None;
        }
    }
    let shaped = Arc::new((out, error));
    shaping.shaper.keep(key, &shaped);
    shaped
}

struct Request<'a> {
    /// The direction the run reads in.
    direction: Direction,
    settings: &'a [FeatureSetting],
    kerned: bool,
    language: Option<&'a str>,
}

/// Consecutive shapeable items as text: each item is one character.
#[derive(Default)]
struct Run {
    text: String,
    /// (byte offset in `text`, item index), one per character.
    starts: Vec<(usize, usize)>,
}

impl Run {
    fn push(&mut self, item: usize, c: char) {
        self.starts.push((self.text.len(), item));
        self.text.push(c);
    }

    /// The position in `starts` of the character at byte `at` (the last one starting at or
    /// before it); `starts.len()` past the end.
    fn local(&self, at: usize) -> usize {
        if at >= self.text.len() {
            return self.starts.len();
        }
        self.starts.partition_point(|(b, _)| *b <= at).saturating_sub(1)
    }

    fn flush(&mut self, shaper: &PreviewShaper, request: &Request<'_>, out: &mut [Option<Vec<ShapedAs>>], error: &mut Option<String>) {
        if self.text.is_empty() {
            return;
        }
        let direction = match request.direction {
            Direction::Ltr => glyphcraft_shaping::Direction::LeftToRight,
            Direction::Rtl => glyphcraft_shaping::Direction::RightToLeft,
            Direction::Vertical => glyphcraft_shaping::Direction::TopToBottom,
        };
        for script in glyphcraft_shaping::script::itemize(&self.text) {
            let Some(slice) = self.text.get(script.range.clone()) else { continue };
            let mut features = settings_for(script.script, request.settings);
            if is(PLAIN_SCRIPTS, script.script) && features.iter().any(|f| f.tag == CCMP && f.value == 0) {
                let room = MAX_FEATURES.saturating_sub(features.len());
                features.extend(marked_letters(slice, shaper, room).into_iter().map(|range| FeatureSetting {
                    tag: CCMP,
                    value: 1,
                    range: Some(range),
                }));
            }
            let vertical = direction == glyphcraft_shaping::Direction::TopToBottom;
            let advance = |gid: u16| Some(if vertical || shaper.marks.contains(&gid) { 0 } else { ROOM });
            let shape_request = ShapeRequest {
                text: slice,
                direction,
                script: Some(script.script),
                language: request.language,
                features: &features,
                // With one width for all, an advance tells what the features add, and an offset which glyph a mark is on.
                advances: Some(&advance),
                vertical: None,
                drop_ignorable: false,
                by_character: true,
            };
            let code = shaper.code();
            let font = code.map_or(&*shaper.font, |code| &code.font);
            let mut glyphs = match glyphcraft_shaping::shape(font, &shape_request) {
                Ok(g) => g,
                Err(e) => {
                    error.get_or_insert_with(|| e.to_string());
                    continue;
                }
            };
            // The glyphs are the same with kerning, only their places are others.
            let mut kerned = Vec::new();
            if request.kerned {
                let on = |f: &FeatureSetting| if f.tag == KERN { FeatureSetting::global(KERN, true) } else { f.clone() };
                let features: Vec<FeatureSetting> = features.iter().map(on).collect();
                match glyphcraft_shaping::shape(font, &ShapeRequest { features: &features, ..shape_request }) {
                    Ok(g) => kerned = g,
                    Err(e) => {
                        error.get_or_insert_with(|| e.to_string());
                    }
                }
            }
            // Back to logical order.
            if direction == glyphcraft_shaping::Direction::RightToLeft {
                glyphs.reverse();
                kerned.reverse();
            }
            let after_joining = code.is_some_and(|code| code.after_joining);
            let kern = |at: usize| match (glyphs.get(at), kerned.get(at)) {
                (Some(g), Some(k)) if g.glyph == k.glyph => {
                    let [spacing, x, y] =
                        [(g.x_advance, k.x_advance), (g.x_offset, k.x_offset), (g.y_offset, k.y_offset)].map(|(g, k)| f64::from(k) - f64::from(g));
                    Kern { spacing, moved: (x, y), after_joining }
                }
                _ => Kern::default(),
            };
            let places = if vertical { Vec::new() } else { places(&glyphs, direction, shaper) };
            let end = self.local(script.range.end);
            let mut k = 0usize;
            while let Some(first) = glyphs.get(k) {
                let cluster = first.cluster;
                let size = glyphs.iter().skip(k).take_while(|g| g.cluster == cluster).count().max(1);
                let next = glyphs.get(k + size).map_or(end, |g| self.local(script.range.start + g.cluster as usize));
                let from = self.local(script.range.start + cluster as usize);
                // A character the shaping font lacks, as of a glyph encoded since it was built: the glyph stands as typed.
                if glyphs.iter().skip(k).take(size).all(|g| g.glyph == 0) {
                    k += size;
                    continue;
                }
                let names: Vec<ShapedAs> = (k..k.saturating_add(size))
                    .filter_map(|at| {
                        let name = shaper.glyph_name(glyphs.get(at)?.glyph)?.clone();
                        let place = places.get(at).copied().unwrap_or(Put { spacing: 0.0, moved: (0.0, 0.0), room: true, on: None });
                        // The offset of a mark on a letter holds the distances up to that letter.
                        let kern = if place.on.is_some() { Kern::default() } else { kern(at) };
                        Some(ShapedAs { name, spacing: place.spacing, moved: place.moved, kern, room: place.room, on: place.on })
                    })
                    .collect();
                assign(&self.starts, from..next.max(from), names, out);
                k += size;
            }
        }
        self.text.clear();
        self.starts.clear();
    }
}

/// The width every glyph but the marks is shaped with: more than any distance in a font.
const ROOM: i32 = 100_003;

/// Where a shaped glyph stands, as [`ShapedAs`] says it.
#[derive(Clone, Copy)]
struct Put {
    spacing: f64,
    moved: (f64, f64),
    room: bool,
    on: Option<On>,
}

/// Reads the places of `glyphs`, in the order of the text and shaped with [`ROOM`]. A mark's offset leads from the pen to its
/// letter and so holds the widths of the glyphs that stand between the two.
fn places(glyphs: &[glyphcraft_shaping::ShapedGlyph], direction: glyphcraft_shaping::Direction, shaper: &PreviewShaper) -> Vec<Put> {
    let rtl = direction == glyphcraft_shaping::Direction::RightToLeft;
    let marked = shaper.features.iter().any(|tag| MARKS.contains(tag));
    let room = f64::from(ROOM);
    // The offsets of the glyphs with room so far.
    let mut before: Vec<(f64, f64)> = Vec::new();
    let mut out = Vec::with_capacity(glyphs.len());
    for g in glyphs {
        let [advance, x, y] = [g.x_advance, g.x_offset, g.y_offset].map(f64::from);
        let wide = advance.abs() > room / 2.0;
        // From left to right the letter's own width lies between, from right to left it does not.
        let between = if rtl { (x / room).round() } else { (-x / room).round() };
        let first = if rtl && !wide { 0.0 } else { 1.0 };
        let is_mark = shaper.marks.contains(&g.glyph);
        let back = (marked && between >= first && (between > 0.0 || is_mark)).then_some((between - first) as usize);
        let on = back.and_then(|back| {
            let (from_x, from_y) = before.len().checked_sub(back.saturating_add(1)).and_then(|at| before.get(at))?;
            let along = room * if rtl { -between } else { between };
            Some(On { back, x: x + along - from_x, y: y - from_y })
        });
        let moved = if on.is_some() { (0.0, 0.0) } else { (x, y) };
        if wide && on.is_none() {
            before.push(moved);
        }
        out.push(Put { spacing: if wide { advance - room } else { advance }, moved, room: wide, on });
    }
    out
}

/// Gives the glyphs of one cluster to the items it covers: one each in order, the last item
/// taking the rest, and items beyond the glyphs merged (empty).
fn assign(starts: &[(usize, usize)], range: Range<usize>, names: Vec<ShapedAs>, out: &mut [Option<Vec<ShapedAs>>]) {
    let count = range.len();
    if count == 0 {
        return;
    }
    let mut names = names.into_iter();
    for (n, local) in range.enumerate() {
        let Some(&(_, item)) = starts.get(local) else { break };
        let glyphs: Vec<ShapedAs> = if n + 1 == count { names.by_ref().collect() } else { names.next().into_iter().collect() };
        if let Some(slot) = out.get_mut(item) {
            *slot = Some(glyphs);
        }
    }
}
