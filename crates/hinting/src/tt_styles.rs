//! The autohinter's scripts: which zones a glyph is hinted with and which x-height scales them.
//!
//! Row: `autohint.tt.option.scripts`. ttfautohint measures zones per script and scales each script
//! by its own x-height; what follows is fitted to ttfautohint 1.8.4's output on synthetic fonts
//! (`docs/plans/M10.md`, M10.52), its source not read.
//!
//! The zones of a build form groups. Group 0 holds the master's TT zones, for Latin, and a zone for
//! each height of the Latin letters that none of them covers. A script
//! whose x-height lies in the x-height zone of that group joins it; any other script whose letters the
//! font draws has a group of its own, with zones measured on its letters. A group's zones scale
//! by the group's x-height, or only round ([`Script::scales`] off, or no x-height letter drawn).
//! Group [`NO_ZONES`] is for the glyphs of no script: their stems are hinted without zones. So are
//! those of a script's marks, which scale with its x-height all the same ([`GlyphStyle::Marks`]).
//!
//! Superscripts and subscripts each have a group of their own, measured on those glyphs, and a letter
//! that only a feature reaches counts by the glyph its name is a form of. A control instructions'
//! style line for a feature (`latn smcp @ a.sc, b.sc`) makes a group measured on the glyphs it
//! names, with its own `width` stems.
//!
//! The heights of a script: the tops and bottoms of its encoded letters, lower case, capitals and
//! caseless letters apart, gathered into clusters of [`CLUSTER_EM`] em. A cluster of at least a
//! fifth of those letters is a zone from the median flat edge to the median round one. The
//! x-height is the lowest such top of the lower case, else the commonest top of caseless letters.
//! Which letters make a cluster is decided on the main master, with its TTFBlueFuzz, so every master
//! of a variable font gets the same zones.

use std::collections::BTreeMap;

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData};
use glyphcraft_model::{Font, Glyph, glyph_props};

use crate::control::{ControlInstructions, GlyphNames, StyleForm, StyleLine};
use crate::settings::glyph_data;
use crate::{HintSettings, MAX_TT_ZONES, TtAutohintOptions, TtZone};

/// A script the autohinter measures zones for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Script {
    /// Its tag in the TTFAutohint options.
    pub tag: &'static str,
    /// Its name, the Unicode Script property value in lower case.
    pub name: &'static str,
    /// Its zones scale by its x-height, as ttfautohint's output on a font of one script's letters
    /// shows.
    pub scales: bool,
}

const fn script(tag: &'static str, name: &'static str, scales: bool) -> Script {
    Script { tag, name, scales }
}

/// Latin first; its zones are the master's.
pub const SCRIPTS: [Script; 40] = [
    script("latn", "latin", true),
    script("cyrl", "cyrillic", true),
    script("grek", "greek", true),
    script("armn", "armenian", true),
    script("geor", "georgian", true),
    script("copt", "coptic", true),
    script("glag", "glagolitic", true),
    script("deva", "devanagari", true),
    script("beng", "bengali", true),
    script("guru", "gurmukhi", true),
    script("gujr", "gujarati", true),
    script("thai", "thai", true),
    script("lao", "lao", true),
    script("mymr", "myanmar", true),
    script("khmr", "khmer", true),
    script("hebr", "hebrew", false),
    script("arab", "arabic", false),
    script("taml", "tamil", false),
    script("telu", "telugu", false),
    script("knda", "kannada", false),
    script("mlym", "malayalam", false),
    script("sinh", "sinhala", false),
    script("ethi", "ethiopic", false),
    script("cher", "cherokee", true),
    script("tfng", "tifinagh", false),
    // Scripts FreeType's autofitter lists beyond those above. Only Vai was observed (plain
    // rounding); the rest follow the pattern of the observed ones: x-height scaling for scripts with
    // lower case or a headline, plain rounding for the others (guesses in the row).
    script("vaii", "vai", false),
    script("orya", "oriya", false),
    script("tibt", "tibetan", true),
    script("thaa", "thaana", false),
    script("nkoo", "nko", false),
    script("syrc", "syriac", false),
    script("mong", "mongolian", false),
    script("cans", "canadian_aboriginal", false),
    script("adlm", "adlam", true),
    script("osge", "osage", true),
    script("dsrt", "deseret", true),
    script("olck", "ol_chiki", false),
    script("lisu", "lisu", false),
    script("runr", "runic", false),
    script("goth", "gothic", false),
];

/// Keys of the groups for raised and lowered glyphs, after the scripts' places.
const SUPERIOR: usize = SCRIPTS.len();
const INFERIOR: usize = SCRIPTS.len() + 1;

/// What the zone names and the scaling of a key of the script table come from: a script, or
/// the superscripts or subscripts of the font.
fn script_info(key: usize) -> Option<Script> {
    match key {
        SUPERIOR => Some(script("sups", "superscripts", false)),
        INFERIOR => Some(script("subs", "subscripts", false)),
        _ => SCRIPTS.get(key).copied(),
    }
}

/// Name suffixes (parts after a dot) that make a glyph a superscript or a subscript, or a small
/// capital or like form of another letter, which no script's zones are measured on.
const SUPERIOR_SUFFIXES: [&str; 3] = ["sups", "superior", "numr"];
const INFERIOR_SUFFIXES: [&str; 4] = ["subs", "inferior", "sinf", "dnom"];
const CASED_SUFFIXES: [&str; 3] = ["sc", "smcp", "c2sc"];

/// Whether `glyph` is a superscript ([`SUPERIOR`]) or a subscript ([`INFERIOR`]): by one of its
/// characters (the superscript and subscript forms of Latin-1 and the Unicode blocks of the same
/// names), else by its name's suffixes.
fn raised(glyph: &Glyph) -> Option<usize> {
    let by_char = |cp: &u32| match cp {
        0xB2 | 0xB3 | 0xB9 | 0x2070 | 0x2071 | 0x2074..=0x207F => Some(SUPERIOR),
        0x2080..=0x209C => Some(INFERIOR),
        _ => None,
    };
    if encoded(glyph) {
        return glyph.unicodes.iter().find_map(by_char);
    }
    let mut parts = glyph.name.split('.').skip(1);
    parts.find_map(|p| if SUPERIOR_SUFFIXES.contains(&p) { Some(SUPERIOR) } else { INFERIOR_SUFFIXES.contains(&p).then_some(INFERIOR) })
}

/// Whether a character says what `glyph` is. One of a private use area does not: the glyph then counts
/// by its name, as one without characters does.
fn encoded(glyph: &Glyph) -> bool {
    glyph.unicodes.iter().any(|cp| !matches!(cp, 0xE000..=0xF8FF | 0xF_0000..=0xF_FFFD | 0x10_0000..=0x10_FFFD))
}

/// The group of glyphs hinted without zones.
pub const NO_ZONES: usize = 1;
/// The first group of a script with zones of its own.
const FIRST_OWN: usize = 2;
/// Most letters of a script measured.
const MAX_LETTERS: usize = 512;
/// Most zones measured per case and side of a script.
const MAX_CLUSTERS: usize = 4;
/// Heights within this part of the em form one cluster.
const CLUSTER_EM: f64 = 0.03;
/// Heights closer than this are one, in font units.
const SAME_HEIGHT: f64 = 0.5;
/// Suffixes taken off an unencoded glyph's name to find the glyph it is an alternate of.
const MAX_SUFFIXES: usize = 8;

/// The features the autohinter hints as styles of their own when a style line assigns glyphs to
/// them: the ttfautohint manual's table of OpenType features it handles specially.
pub const STYLE_FEATURES: [&str; 9] = ["c2cp", "c2sc", "ordn", "pcap", "sinf", "smcp", "subs", "sups", "titl"];

/// The style a control instructions' style line names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum StyleKey {
    /// A script's default style, or the glyphs of no script: an existing group.
    Group(usize),
    /// A feature style: the script's place in [`SCRIPTS`] and the feature tag.
    Feature(usize, String),
}

/// The zones of one group (indexes into the settings' list) and the one that scales them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZoneGroup {
    pub zones: Vec<usize>,
    /// The x-height zone; `None`: the zones only round.
    pub x_height: Option<usize>,
}

/// How a glyph is hinted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphStyle {
    /// With the zones of this group.
    Group(usize),
    /// Without zones, scaled by the x-height of this group: a mark of its script.
    Marks(usize),
    /// Not at all.
    Unhinted,
}

impl GlyphStyle {
    /// The group whose x-height scales the glyph and whose stem widths it has; `None`: not hinted.
    pub fn group(self) -> Option<usize> {
        match self {
            GlyphStyle::Group(group) | GlyphStyle::Marks(group) => Some(group),
            GlyphStyle::Unhinted => None,
        }
    }
}

/// The zone groups of a build ([`crate::prepare_settings`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Styles {
    /// The groups of their own, from group [`FIRST_OWN`].
    pub own: Vec<ZoneGroup>,
    /// The group of each script that has zones, by its place in [`SCRIPTS`].
    scripts: BTreeMap<usize, usize>,
    /// Glyphs the control instructions' `@` form assigned to a group.
    assigned: BTreeMap<String, usize>,
    /// The horizontal TT stems (indexes into the settings' list) the control instructions'
    /// `width` form gives a group's glyphs, in place of the master's.
    widths: BTreeMap<usize, Vec<usize>>,
    /// The first stem the `width` form appended: from there on every stem belongs to one group, or to
    /// none when a later line replaced it.
    first_width: Option<usize>,
}

impl Styles {
    /// The group of zone `index`.
    pub fn zone_group(&self, index: usize) -> usize {
        self.own.iter().position(|g| g.zones.contains(&index)).map_or(0, |g| g.saturating_add(FIRST_OWN))
    }

    /// The groups of their own, with their numbers.
    pub fn own_groups(&self) -> impl Iterator<Item = (usize, &ZoneGroup)> {
        self.own.iter().enumerate().map(|(i, g)| (i.saturating_add(FIRST_OWN), g))
    }

    /// Moves the zones of the own groups `by` places down the list.
    pub(crate) fn shift(&mut self, by: usize) {
        for g in &mut self.own {
            g.zones.iter_mut().chain(g.x_height.as_mut()).for_each(|z| *z = z.saturating_add(by));
        }
    }

    /// The zones of `all` a glyph of `style` is hinted with.
    pub fn zones_of(&self, style: GlyphStyle, all: &[usize]) -> Vec<usize> {
        match style {
            GlyphStyle::Group(group) if group != NO_ZONES => all.iter().copied().filter(|z| self.zone_group(*z) == group).collect(),
            _ => Vec::new(),
        }
    }

    /// The horizontal TT stems of a glyph of `group`: the control instructions' widths for the
    /// group when there are any, else `stems`; vertical stems stay as they are.
    pub fn stems_of(&self, group: usize, settings: &HintSettings, stems: Vec<usize>) -> Vec<usize> {
        let others = |i: &usize| self.first_width.is_none_or(|first| *i < first);
        let Some(widths) = self.widths.get(&group) else { return stems.into_iter().filter(others).collect() };
        let vertical = |i: &usize| settings.tt_stems.get(*i).is_some_and(|s| !s.horizontal);
        stems.into_iter().filter(vertical).chain(widths.iter().copied()).collect()
    }

    /// Applies the style lines of `control`. `@` assigns glyphs to the group of the style, later
    /// lines winning; `width` appends horizontal stems to `settings` for the style's group. A
    /// script's default style is the script's group. A feature style ([`STYLE_FEATURES`]) gets a
    /// group of its own, with zones measured on the glyphs assigned to it, appended to `settings`;
    /// when they give no zone, the glyphs stay with their script. A line that cannot act is warned
    /// about, with its line number.
    pub(crate) fn apply_control(&mut self, font: &Font, settings: &mut HintSettings, control: &ControlInstructions, warnings: &mut Vec<String>) {
        let mut glyph_names = GlyphNames::new(font);
        let keys: Vec<Option<StyleKey>> = control
            .styles
            .iter()
            .map(|s| match self.style_key(s) {
                Ok(key) => Some(key),
                Err(why) => {
                    warnings.push(format!("control instructions, line {}: {why}; the line was left out", s.line));
                    None
                }
            })
            .collect();
        // The style of each glyph an `@` line names, and the feature styles in order of their first such line.
        let mut chosen: BTreeMap<String, StyleKey> = BTreeMap::new();
        let mut features: Vec<(StyleKey, usize)> = Vec::new();
        for (s, key) in control.styles.iter().zip(&keys) {
            let (Some(key), StyleForm::Glyphs(names)) = (key, &s.form) else { continue };
            if matches!(key, StyleKey::Feature(..)) && !features.iter().any(|(k, _)| k == key) {
                features.push((key.clone(), s.line));
            }
            for name in names {
                if let Some(name) = glyph_names.find(name) {
                    chosen.insert(name, key.clone());
                } else {
                    warnings.push(format!("control instructions, line {}: there is no glyph `{name}`", s.line));
                }
            }
        }
        let mut made: BTreeMap<StyleKey, usize> = BTreeMap::new();
        for (key, line) in features {
            let StyleKey::Feature(script, feature) = &key else { continue };
            let glyphs: Vec<(Class, String)> =
                chosen.iter().filter(|(_, k)| **k == key).map(|(n, _)| (Class::Caseless, n.clone())).take(MAX_LETTERS).collect();
            match self.feature_group(font, settings, *script, feature, &glyphs) {
                Some(group) => {
                    made.insert(key.clone(), group);
                }
                None => {
                    let tag = SCRIPTS.get(*script).map_or("", |s| s.tag);
                    warnings.push(format!(
                        "control instructions, line {line}: the glyphs of `{tag} {feature}` give it no zone, so they are hinted with their script"
                    ));
                }
            }
        }
        let group_of = |key: &StyleKey| match key {
            StyleKey::Group(g) => Some(*g),
            feature => made.get(feature).copied(),
        };
        for (name, key) in &chosen {
            if let Some(group) = group_of(key) {
                self.assigned.insert(name.clone(), group);
            }
        }
        for (s, key) in control.styles.iter().zip(&keys) {
            let (Some(key), StyleForm::Widths(sizes)) = (key, &s.form) else { continue };
            let mut warn = |why: String| warnings.push(format!("control instructions, line {}: {why}; the line was left out", s.line));
            let Some(group) = group_of(key) else {
                warn(format!("no glyph is hinted as `{} {}`", s.script, s.feature));
                continue;
            };
            if settings.tt_stems.len().saturating_add(sizes.len()) > crate::MAX_TT_STEMS {
                warn(format!("the font would have more than {} TT stems", crate::MAX_TT_STEMS));
                continue;
            }
            let style = if s.feature == "dflt" { s.script.clone() } else { format!("{} {}", s.script, s.feature) };
            let first = settings.tt_stems.len();
            self.first_width = self.first_width.or(Some(first));
            for (i, size) in sizes.iter().enumerate() {
                let name = format!("autohint {style} width {}", i.saturating_add(1));
                settings.tt_stems.push(crate::TtStem { name, horizontal: true, size: f64::from(*size), ..Default::default() });
            }
            self.widths.insert(group, (first..settings.tt_stems.len()).collect());
        }
    }

    /// The style a style line names, or why it names none.
    fn style_key(&self, s: &StyleLine) -> Result<StyleKey, String> {
        if s.font_index != 0 {
            return Err(format!("font index {} is not the first font", s.font_index));
        }
        if s.script == "none" {
            return match s.feature.as_str() {
                "dflt" => Ok(StyleKey::Group(NO_ZONES)),
                f => Err(format!("`none {f}` is not a style: the glyphs of no script have no feature styles")),
            };
        }
        let key = SCRIPTS.iter().position(|x| x.tag == s.script).ok_or_else(|| format!("`{}` is not a script the autohinter knows", s.script))?;
        if s.feature != "dflt" {
            if !STYLE_FEATURES.contains(&s.feature.as_str()) {
                return Err(format!("`{}` is not a feature the autohinter hints as a style of its own", s.feature));
            }
            return Ok(StyleKey::Feature(key, s.feature.clone()));
        }
        self.scripts
            .get(&key)
            .copied()
            .map(StyleKey::Group)
            .ok_or_else(|| format!("the font draws no letters of script `{}`, so it has no zones", s.script))
    }

    /// Makes the group of the feature style `feature` of script `script` (its place in
    /// [`SCRIPTS`]): zones measured on `glyphs` as on a script's caseless letters, appended to
    /// `settings`, scaled by the commonest top when the script scales. `None` when no zone is found.
    fn feature_group(&mut self, font: &Font, settings: &mut HintSettings, script: usize, feature: &str, glyphs: &[(Class, String)]) -> Option<usize> {
        let info = SCRIPTS.get(script)?;
        if glyphs.is_empty() {
            return None;
        }
        let main = if font.master(&settings.main_master).is_ok() { settings.main_master.clone() } else { settings.master.clone() };
        let zones = measure(font, &main, &settings.master, glyphs);
        let x = if info.scales { x_height(&zones) } else { None };
        let mut group = ZoneGroup::default();
        for (i, m) in zones.iter().enumerate() {
            let next = settings.tt_zones.len();
            if next >= MAX_TT_ZONES {
                break;
            }
            let side = if m.top { "top" } else { "bottom" };
            settings.tt_zones.push(zone(format!("{} {feature} {side} {}", info.tag, i.saturating_add(1)), m));
            if x == Some(i) {
                group.x_height = Some(next);
            }
            group.zones.push(next);
        }
        if group.zones.is_empty() {
            return None;
        }
        let number = self.own.len().saturating_add(FIRST_OWN);
        self.own.push(group);
        Some(number)
    }

    /// How `glyph` is hinted: with its script's group, an unencoded glyph of unknown script as one of
    /// the default script, any other by the fallback options.
    pub fn of(&self, font: &Font, glyph: &str, options: &TtAutohintOptions) -> GlyphStyle {
        let tagged = |tag: &str| SCRIPTS.iter().position(|s| s.tag == tag);
        if let Some(group) = self.assigned.get(glyph) {
            return GlyphStyle::Group(*group);
        }
        if let Some(group) = font.glyph(glyph).and_then(|g| raised(g)).and_then(|key| self.scripts.get(&key)) {
            return GlyphStyle::Group(*group);
        }
        let script = font.glyph(glyph).map_or(Lookup::None, |g| script_of(font, g, MAX_SUFFIXES));
        let (script, marks) = match script {
            Lookup::Script(s) => (Some(s), false),
            Lookup::Marks(s) => (Some(s), true),
            Lookup::Unencoded => (tagged(&options.default_script), false),
            Lookup::None => (None, false),
        };
        if let Some(group) = script.and_then(|s| self.scripts.get(&s)) {
            return if marks { GlyphStyle::Marks(*group) } else { GlyphStyle::Group(*group) };
        }
        if options.fallback_scaling {
            return GlyphStyle::Unhinted;
        }
        GlyphStyle::Group(tagged(&options.fallback_script).and_then(|s| self.scripts.get(&s)).copied().unwrap_or(NO_ZONES))
    }
}

/// The script ttfautohint 1.8.4 hints a character of no script with (Unicode's Common and Inherited), by its
/// tag, and whether as one of the script's marks. Measured on fonts of one script's letters and all
/// such characters; the superscripts and subscripts among them come first ([`raised`]).
fn shared_character(cp: u32) -> Option<(&'static str, bool)> {
    Some(match cp {
        0x5E..=0x60
        | 0x7E
        | 0xA8..=0xA9
        | 0xAE..=0xB0
        | 0xB4
        | 0xB8
        | 0xBC..=0xBE
        | 0x2B9..=0x2DF
        | 0x2E5..=0x2E9
        | 0x2EC..=0x36F
        | 0x1AB0..=0x1ABE
        | 0x1DC0..=0x1DFF
        | 0x2017
        | 0x203E
        | 0xA788 => ("latn", true),
        0x21..=0x7D
        | 0xA1..=0xBF
        | 0xD7
        | 0xF7
        | 0x200B..=0x2070
        | 0x2074..=0x207E
        | 0x2080..=0x208E
        | 0x20A0..=0x20B8
        | 0x20BA..=0x20C0
        | 0x2150..=0x215F
        | 0x2189..=0x218B
        | 0x2E00..=0x2E5D
        | 0xA720..=0xA721
        | 0xA789..=0xA78A
        | 0xAB5B
        | 0xAB6A..=0xAB6B
        | 0x1_D400..=0x1_D7FF => ("latn", false),
        0x374 | 0x37E | 0x387 => ("grek", false),
        0x485..=0x486 => ("cyrl", true),
        0x60C | 0x61B | 0x61F | 0x640 | 0x6DD | 0xFD3E..=0xFD3F | 0xFEFF => ("arab", false),
        0x953..=0x954 => ("deva", true),
        0xE3F => ("thai", false),
        0x10FB => ("geor", false),
        0x20B9 => ("deva", false),
        _ => return None,
    })
}

/// Whether ttfautohint 1.8.4 hints `cp`, a character of a script, as one of its marks: the nonspacing
/// and enclosing marks, and the spacing accents and signs listed.
fn is_mark(data: &GlyphData, cp: u32) -> bool {
    let sign = matches!(
        cp,
        0x37A
            | 0x384
            | 0x559..=0x55F
            | 0x1FBD..=0x1FC1
            | 0x1FCD..=0x1FCF
            | 0x1FDD..=0x1FDF
            | 0x1FED..=0x1FEF
            | 0x1FFD..=0x1FFE
            | 0xA7FA
    );
    sign || matches!(data.general_category(cp), GeneralCategory::Mn | GeneralCategory::Me)
}

/// The place in [`SCRIPTS`] of the script `name`.
fn script_named(name: &str) -> Option<usize> {
    SCRIPTS.iter().position(|s| s.name.eq_ignore_ascii_case(name))
}

/// What [`script_of`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lookup {
    /// A script, by its place in [`SCRIPTS`].
    Script(usize),
    /// A mark of a script.
    Marks(usize),
    /// No script of [`SCRIPTS`].
    None,
    /// Nothing says: no character, and a name the glyph data gives no script.
    Unencoded,
}

impl Lookup {
    fn new(script: Option<usize>, mark: bool) -> Lookup {
        match script {
            Some(s) if mark => Lookup::Marks(s),
            Some(s) => Lookup::Script(s),
            None => Lookup::None,
        }
    }
}

/// The script `characters` stand for: that of the first with one of its own, else that of the first
/// character of no script that a script shares.
fn script_of_characters(data: &GlyphData, characters: &[u32]) -> Lookup {
    let own = characters.iter().find_map(|cp| Some((data.unicode_script(*cp).and_then(script_named)?, is_mark(data, *cp))));
    let shared = || characters.iter().find_map(|cp| shared_character(*cp));
    match own {
        Some((s, mark)) => Lookup::new(Some(s), mark),
        None => shared().map_or(Lookup::None, |(tag, mark)| Lookup::new(SCRIPTS.iter().position(|s| s.tag == tag), mark)),
    }
}

/// The script of `glyph`: the one it stores, else that of its characters, else the glyph data's for its
/// name; a glyph whose characters and name give none has the script of the glyph its name without the last
/// suffix names. A glyph is a mark by its characters or, without any, by the glyph data for its name.
fn script_of(font: &Font, glyph: &Glyph, suffixes: usize) -> Lookup {
    let Some(data) = glyph_data() else { return Lookup::None };
    let has_characters = encoded(glyph);
    let characters = || script_of_characters(data, &glyph.unicodes);
    if let Some(stored) = glyph.info.script.as_deref() {
        return Lookup::new(script_named(stored), has_characters && matches!(characters(), Lookup::Marks(_)));
    }
    if has_characters {
        return characters();
    }
    let props = glyph_props(glyph, data, false);
    if let Some(name) = props.script.value.as_deref() {
        let mark = props.category.value.as_deref() == Some("Mark") && props.sub_category.value.as_deref() == Some("Nonspacing");
        return Lookup::new(script_named(name), mark);
    }
    let base = glyph.name.rsplit_once('.').filter(|(base, _)| !base.is_empty()).and_then(|(base, _)| font.glyph(base));
    match (base, suffixes.checked_sub(1)) {
        (Some(base), Some(left)) => script_of(font, base, left),
        _ if glyph.unicodes.is_empty() => Lookup::Unencoded,
        _ => Lookup::None,
    }
}

/// A letter of a script, as measured.
#[derive(Clone, Copy, Debug)]
struct Extreme {
    y: f64,
    round: bool,
}

/// One zone found: the letters whose extreme lies in it.
struct Cluster {
    letters: Vec<String>,
}

/// Case classes of letters, each measured apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Lower,
    Upper,
    Caseless,
}

/// The glyph a letter reached only through features is a form of: the nearest one up its name's
/// suffixes that has a character.
fn base_of<'a>(font: &'a Font, glyph: &'a Glyph) -> Option<&'a Glyph> {
    let mut at = glyph;
    for _ in 0..MAX_SUFFIXES {
        if encoded(at) {
            return Some(at);
        }
        let (base, _) = at.name.rsplit_once('.').filter(|(base, _)| !base.is_empty())?;
        at = font.glyph(base)?;
    }
    None
}

/// The letters of each script but Latin that the main master draws, by class, and under
/// [`SUPERIOR`] and [`INFERIOR`] the superscripts and subscripts. A glyph without character that a
/// feature reaches takes its script and case from the glyph its name is a form of; the small
/// capitals are left out, as they do not stand at the heights of their script's letters. So are
/// letters with an accent (those with a canonical decomposition), of which polytonic Greek has more than
/// plain ones, unless the script has no others.
fn letters(font: &Font, master: &str) -> BTreeMap<usize, Vec<(Class, String)>> {
    let mut out: BTreeMap<usize, Vec<(Class, String)>> = BTreeMap::new();
    let mut accented: BTreeMap<usize, Vec<(Class, String)>> = BTreeMap::new();
    let Some(data) = glyph_data() else { return out };
    for g in font.glyphs.iter() {
        if g.layer(master).is_none_or(|l| l.shapes.is_empty()) {
            continue;
        }
        let list = |out: &mut BTreeMap<usize, Vec<(Class, String)>>, key: usize, class: Class| {
            let list = out.entry(key).or_default();
            if list.len() < MAX_LETTERS {
                list.push((class, g.name.clone()));
            }
        };
        if let Some(key) = raised(g) {
            list(&mut out, key, Class::Caseless);
            continue;
        }
        let from = if encoded(g) {
            Some(&**g)
        } else if g.name.split('.').skip(1).any(|p| CASED_SUFFIXES.contains(&p)) {
            None
        } else {
            base_of(font, g)
        };
        let Some(from) = from else { continue };
        let Lookup::Script(s) = script_of(font, from, 0) else { continue };
        if s == 0 {
            continue;
        }
        let props = glyph_props(from, data, false);
        if props.category.value.as_deref() != Some("Letter") {
            continue;
        }
        let class = match props.case.value.as_deref() {
            Some("lower") => Class::Lower,
            Some("upper") => Class::Upper,
            _ => Class::Caseless,
        };
        let composed = from.unicodes.iter().any(|cp| data.canonical_decomposition(*cp).is_some());
        list(if composed { &mut accented } else { &mut out }, s, class);
    }
    for (s, list) in accented {
        out.entry(s).or_insert(list);
    }
    out
}

/// The top or bottom of `outline`: the highest (lowest) on-curve point, flat when a straight
/// segment runs along it, else round when a curve's handle beside it lies at its height.
fn extreme(outline: &BezPath, top: bool) -> Option<Extreme> {
    let better = |a: f64, b: f64| if top { a > b } else { a < b };
    let mut best: Option<f64> = None;
    let mut see = |p: Point| {
        if p.y.is_finite() && best.is_none_or(|b| better(p.y, b)) {
            best = Some(p.y);
        }
    };
    for el in outline.elements() {
        match *el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => see(p),
            PathEl::ClosePath => {}
        }
    }
    let y = best?;
    let at = |p: Point| (p.y - y).abs() <= SAME_HEIGHT;
    let (mut flat, mut round) = (false, false);
    let (mut from, mut start) = (Point::ZERO, Point::ZERO);
    for el in outline.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                (from, start) = (p, p);
            }
            PathEl::LineTo(p) => {
                flat |= at(from) && at(p) && (from.x - p.x).abs() > SAME_HEIGHT;
                from = p;
            }
            PathEl::QuadTo(c, p) => {
                round |= at(c) && (at(from) || at(p));
                from = p;
            }
            PathEl::CurveTo(a, b, p) => {
                round |= (at(a) && at(from)) || (at(b) && at(p));
                from = p;
            }
            PathEl::ClosePath => {
                flat |= at(from) && at(start) && (from.x - start.x).abs() > SAME_HEIGHT;
                from = start;
            }
        }
    }
    Some(Extreme { y, round: round && !flat })
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// The flat and the round edge of `letters` on `master`: medians, one standing for both when the
/// other has no letter or lies on the wrong side.
fn edges(font: &Font, master: &str, letters: &[String], top: bool) -> Option<(f64, f64)> {
    let found: Vec<Extreme> =
        letters.iter().filter_map(|name| font.glyph(name)).filter_map(|g| font.outline_of(g, master).ok()).filter_map(|o| extreme(&o, top)).collect();
    let of = |round: bool| median(found.iter().filter(|e| e.round == round).map(|e| e.y).collect());
    let (flat, round) = match (of(false), of(true)) {
        (Some(f), Some(r)) => (f, r),
        (Some(v), None) | (None, Some(v)) => (v, v),
        (None, None) => return None,
    };
    let overshoot = if top { round - flat } else { flat - round };
    if overshoot < 0.0 { Some(((flat + round) / 2.0, (flat + round) / 2.0)) } else { Some((flat, round)) }
}

/// The clusters of one class and side in order of height: those of at least a fifth of the
/// letters, the [`MAX_CLUSTERS`] largest.
fn clusters(font: &Font, master: &str, letters: &[&String], top: bool) -> Vec<Cluster> {
    let mut heights: Vec<(f64, &String)> =
        letters.iter().filter_map(|name| Some((extreme(&font.outline_of(font.glyph(name)?, master).ok()?, top)?.y, *name))).collect();
    heights.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    let reach = f64::from(font.units_per_em) * CLUSTER_EM;
    let mut found: Vec<(f64, Cluster)> = Vec::new();
    for (y, name) in heights {
        match found.last_mut() {
            Some((lowest, c)) if y - *lowest <= reach => c.letters.push(name.clone()),
            _ => found.push((y, Cluster { letters: vec![name.clone()] })),
        }
    }
    let least = letters.len().div_ceil(5);
    found.retain(|(_, c)| c.letters.len() >= least);
    let mut sizes: Vec<usize> = found.iter().map(|(_, c)| c.letters.len()).collect();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    let smallest = sizes.get(MAX_CLUSTERS.saturating_sub(1)).copied().unwrap_or(0);
    found.retain(|(_, c)| c.letters.len() >= smallest);
    found.truncate(MAX_CLUSTERS);
    found.into_iter().map(|(_, c)| c).collect()
}

/// A measured zone of a script, on the main master and on the settings' master.
struct Measured {
    top: bool,
    /// (flat edge, round edge) on the main master, which decides what the zone is.
    main: (f64, f64),
    here: (f64, f64),
    letters: usize,
    class: Class,
}

fn measure(font: &Font, main: &str, here: &str, list: &[(Class, String)]) -> Vec<Measured> {
    let mut out = Vec::new();
    for class in [Class::Lower, Class::Upper, Class::Caseless] {
        let names: Vec<&String> = list.iter().filter(|(c, _)| *c == class).map(|(_, n)| n).collect();
        if names.is_empty() {
            continue;
        }
        for top in [false, true] {
            for c in clusters(font, main, &names, top) {
                let Some(on_main) = edges(font, main, &c.letters, top) else { continue };
                let on_here = if here == main { Some(on_main) } else { edges(font, here, &c.letters, top) };
                out.push(Measured { top, main: on_main, here: on_here.unwrap_or(on_main), letters: c.letters.len(), class });
            }
        }
    }
    out
}

/// The measured zone that is the script's x-height.
fn x_height(zones: &[Measured]) -> Option<usize> {
    let tops = || zones.iter().enumerate().filter(|(_, z)| z.top);
    let lower = tops().filter(|(_, z)| z.class == Class::Lower).min_by(|a, b| a.1.main.0.total_cmp(&b.1.main.0));
    lower.or_else(|| tops().filter(|(_, z)| z.class == Class::Caseless).max_by_key(|(_, z)| z.letters)).map(|(i, _)| i)
}

/// The zone of `zones` that holds both edges of `m`, on its side.
fn held(zones: &[TtZone], fuzz: f64, m: &Measured) -> Option<usize> {
    zones.iter().position(|z| {
        let (lo, hi) = (z.position.min(z.position + z.size) - fuzz, z.position.max(z.position + z.size) + fuzz);
        z.size != 0.0 && (z.size > 0.0) == m.top && [m.main.0, m.main.1].iter().all(|y| *y >= lo && *y <= hi)
    })
}

/// The TT zone of `m`, one unit high when its edges are one.
fn zone(name: String, m: &Measured) -> TtZone {
    let one = if m.top { 1.0 } else { -1.0 };
    let (flat, size) = (m.here.0.round(), (m.here.1 - m.here.0).round());
    TtZone { name, position: flat, size: if size == 0.0 { one } else { size }, ..TtZone::default() }
}

/// Highest and lowest place of a measured Latin zone, in font units.
const MAX_ZONE_HEIGHT: f64 = 16_383.0;

/// The letters the Latin zones are measured on ([`measured_zones`]): the name of the zone, its
/// side and the letters that end there. The x-height and cap-height letters are those the
/// ttfautohint manual lists.
const LATIN_ZONES: [(&str, bool, &[char]); 5] = [
    ("baseline", false, &['H', 'E', 'Z', 'O', 'C', 'S', 'x', 'z', 'o', 'e', 's', 'c', 'n', 'r']),
    ("xHeight", true, &['u', 'v', 'x', 'z', 'o', 'e', 's', 'c']),
    ("capHeight", true, &['T', 'H', 'E', 'Z', 'O', 'C', 'Q', 'S']),
    ("ascender", true, &['b', 'd', 'f', 'h', 'k', 'l']),
    ("descender", false, &['g', 'j', 'p', 'q', 'y']),
];

/// The TT zones of a font that states none, such as a compiled one: the baseline, x-height, cap
/// height, ascender and descender of its Latin letters on `master`, each from the median flat edge
/// to the median round edge of the largest cluster of its letters. A zone without a drawn letter
/// is left out, and so is one whose edges lie in an earlier zone of its side (ascenders as tall as
/// the capitals). [`crate::prepare_settings`] adds the zones of the other scripts.
pub fn measured_zones(font: &Font, master: &str) -> Vec<TtZone> {
    let mut out: Vec<TtZone> = Vec::new();
    for (name, measured) in latin(font, master, master) {
        if held(&out, 0.0, &measured).is_none() {
            out.push(zone(name.to_string(), &measured));
        }
    }
    out
}

/// The zones of [`LATIN_ZONES`] with a drawn letter: which letters make each is decided on `main`,
/// their heights are read on both masters.
fn latin(font: &Font, main: &str, here: &str) -> Vec<(&'static str, Measured)> {
    let mut out = Vec::new();
    for (name, top, list) in LATIN_ZONES {
        let names: Vec<&String> = list
            .iter()
            .filter_map(|c| font.glyphs.iter().find(|g| g.unicodes.contains(&u32::from(*c))))
            .filter(|g| g.layer(main).is_some_and(|l| !l.shapes.is_empty()))
            .map(|g| &g.name)
            .collect();
        let Some(largest) = clusters(font, main, &names, top).into_iter().max_by_key(|c| c.letters.len()) else { continue };
        let Some(on_main) = edges(font, main, &largest.letters, top) else { continue };
        let on_here = if here == main { None } else { edges(font, here, &largest.letters, top) };
        out.push((name, Measured { top, main: on_main, here: on_here.unwrap_or(on_main), letters: largest.letters.len(), class: Class::Caseless }));
    }
    out
}

/// What [`complete_latin`] adds to a master's TT zones.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LatinZones {
    /// The zones to append to the main master's list, and to the settings' list, one for one.
    pub main: Vec<TtZone>,
    pub here: Vec<TtZone>,
    /// The place in either list, the added zones included, of the zone the x-height letters end in;
    /// `None` without such a letter.
    pub x_zone: Option<usize>,
}

/// The heights of the Latin letters that none of the main master's TT zones covers, as zones
/// ([`LATIN_ZONES`]), since ttfautohint measures its own and hints a font without zones too. A zone of
/// the master that covers a part of a measured one stands for it.
pub(crate) fn complete_latin(font: &Font, settings: &HintSettings, main_zones: &[TtZone], fuzz: f64) -> LatinZones {
    let mut out = LatinZones::default();
    if settings.tt_zones.len() != main_zones.len() {
        return out;
    }
    let main = if font.master(&settings.main_master).is_ok() { settings.main_master.as_str() } else { settings.master.as_str() };
    let fuzz = if fuzz.is_finite() { fuzz.max(0.0) } else { 0.0 };
    let mut all = main_zones.to_vec();
    for (name, measured) in latin(font, main, &settings.master) {
        let at = held(&all, fuzz, &measured).or_else(|| overlapping(&all, fuzz, &measured));
        if at.is_none() {
            let Measured { main: (a, b), here: (c, d), .. } = measured;
            // What a `cvt ` entry cannot hold is no zone.
            if all.len() >= MAX_TT_ZONES || [a, b, c, d].iter().any(|v| v.abs() > MAX_ZONE_HEIGHT) {
                continue;
            }
            let name = if all.iter().any(|z| z.name == name) { format!("autohint {name}") } else { name.to_string() };
            out.here.push(zone(name.clone(), &measured));
            let on_main = zone(name, &Measured { here: measured.main, ..measured });
            out.main.push(on_main.clone());
            all.push(on_main);
        }
        if name == "xHeight" {
            out.x_zone = at.or_else(|| all.len().checked_sub(1));
        }
    }
    out
}

/// The zone of `zones` that shares a height with `m`, on its side.
fn overlapping(zones: &[TtZone], fuzz: f64, m: &Measured) -> Option<usize> {
    let (bottom, top) = (m.main.0.min(m.main.1), m.main.0.max(m.main.1));
    zones.iter().position(|z| {
        let (lo, hi) = (z.position.min(z.position + z.size) - fuzz, z.position.max(z.position + z.size) + fuzz);
        z.size != 0.0 && (z.size > 0.0) == m.top && lo <= top && bottom <= hi
    })
}

/// What [`measure_scripts`] adds.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ScriptZones {
    /// The zones of its groups are numbered from the first of `zones`.
    pub styles: Styles,
    /// A script that shares the master's x-height zone draws an x-height letter.
    pub x_height: bool,
    /// A letter of one of the scripts has its top in the zone: the x-height zone, `capHeight`.
    pub holds: [bool; 2],
    /// Zones to append to the settings' list, in order.
    pub zones: Vec<TtZone>,
}

/// Measures the scripts other than Latin that the font draws; `main_zones` are the main master's
/// TT zones, `latin_x` the one of them the Latin x-height letters end in (`None`: the one named
/// `xHeight`) and `fuzz` its TTFBlueFuzz; `settings` are the master's being built.
pub(crate) fn measure_scripts(font: &Font, settings: &HintSettings, main_zones: &[TtZone], latin_x: Option<usize>, fuzz: f64) -> ScriptZones {
    let mut out = ScriptZones::default();
    out.styles.scripts.insert(0, 0);
    let main = if font.master(&settings.main_master).is_ok() { settings.main_master.as_str() } else { settings.master.as_str() };
    let fuzz = if fuzz.is_finite() { fuzz.max(0.0) } else { 0.0 };
    let named = |n: &str| main_zones.iter().position(|z| z.name == n);
    let (x_zone, cap_zone) = (latin_x.or_else(|| named("xHeight")), named("capHeight"));
    let room = MAX_TT_ZONES.saturating_sub(settings.tt_zones.len());
    for (s, list) in letters(font, main) {
        let Some(script) = script_info(s) else { continue };
        let zones = measure(font, main, &settings.master, &list);
        if zones.is_empty() {
            continue;
        }
        let x = if script.scales { x_height(&zones) } else { None };
        let shared = x.is_some() && x_zone.is_some() && x.and_then(|x| zones.get(x)).and_then(|m| held(main_zones, fuzz, m)) == x_zone;
        let mut group = ZoneGroup::default();
        for (i, m) in zones.iter().enumerate() {
            if shared && let Some(at) = held(main_zones, fuzz, m) {
                for (hold, named) in out.holds.iter_mut().zip([x_zone, cap_zone]) {
                    *hold |= named == Some(at);
                }
                continue;
            }
            let next = out.zones.len();
            if next >= room {
                break;
            }
            let side = if m.top { "top" } else { "bottom" };
            out.zones.push(zone(format!("{} {side} {}", script.tag, i.saturating_add(1)), m));
            if x == Some(i) {
                group.x_height = Some(next);
            }
            group.zones.push(next);
        }
        if shared {
            out.x_height = true;
            out.styles.scripts.insert(s, 0);
        } else {
            out.styles.scripts.insert(s, out.styles.own.len().saturating_add(FIRST_OWN));
            out.styles.own.push(group);
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use glyphcraft_model::{Node, NodeKind, Path, Shape};

    use super::*;
    use crate::tt_testfont as tt;

    /// A font with a box `height` units tall for each character.
    fn boxes(letters: &[(char, f64)]) -> Font {
        let mut font = Font::new("Scripts");
        for (c, height) in letters {
            let cp = u32::from(*c);
            let name = match font.glyphs.iter().find(|g| g.unicodes.contains(&cp)) {
                Some(g) => g.name.clone(),
                None => {
                    let name = format!("uni{cp:04X}");
                    let mut g = Glyph::new(&name);
                    g.unicodes.push(cp);
                    g.layers.push(glyphcraft_model::Layer::new("m01", 600.0));
                    font.glyphs.push(g);
                    name
                }
            };
            font.glyph_mut(&name).unwrap().layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 450.0, *height))];
        }
        font
    }

    #[test]
    fn latin_zones_are_measured_on_the_letters_that_end_there() {
        let ends =
            |font: &Font| -> Vec<(String, f64, f64)> { measured_zones(font, "m01").into_iter().map(|z| (z.name, z.position, z.size)).collect() };
        let zone = |name: &str, position: f64, size: f64| (name.to_string(), position, size);
        assert!(ends(&Font::new("Empty")).is_empty(), "no letter is drawn");

        // Flat letters give zones one unit high; `z` is an outlier the cluster leaves out.
        let font = boxes(&[('x', 500.0), ('v', 500.0), ('z', 600.0), ('H', 700.0), ('l', 740.0)]);
        assert_eq!(
            ends(&font),
            [zone("baseline", 0.0, -1.0), zone("xHeight", 500.0, 1.0), zone("capHeight", 700.0, 1.0), zone("ascender", 740.0, 1.0)]
        );

        // A round letter gives the overshoot; ascenders as tall as the capitals share their zone.
        let mut font = boxes(&[('x', 500.0), ('o', 0.0), ('H', 700.0), ('l', 700.0), ('p', 500.0)]);
        let off = |x, y| Node::new(x, y, NodeKind::OffCurve);
        let on = |x, y| Node::new(x, y, NodeKind::QCurve);
        let ring = vec![
            off(500.0, -12.0),
            on(500.0, 250.0),
            off(500.0, 512.0),
            on(250.0, 512.0),
            off(0.0, 512.0),
            on(0.0, 250.0),
            off(0.0, -12.0),
            on(250.0, -12.0),
        ];
        font.glyph_mut("o").unwrap().layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::new(true, ring))];
        font.glyph_mut("p").unwrap().layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(50.0, -210.0, 450.0, 500.0))];
        assert_eq!(
            ends(&font),
            [zone("baseline", 0.0, -12.0), zone("xHeight", 500.0, 12.0), zone("capHeight", 700.0, 1.0), zone("descender", -210.0, -1.0)]
        );
    }

    fn name_of(font: &Font, c: char) -> String {
        font.glyphs.iter().find(|g| g.unicodes.contains(&u32::from(c))).unwrap().name.clone()
    }

    fn top(font: &Font, c: char, options: &TtAutohintOptions, ppem: u16) -> f32 {
        let built = tt::autohinted(font, &name_of(font, c), options);
        tt::hinted_y(&built, ppem, tt::grayscale()).into_iter().fold(0.0, f32::max)
    }

    /// A Cyrillic-only font keeps the xHeight and capHeight zones and scales by them: ttfautohint
    /// puts a top of 516 on row 7 at 12 PPM (6.19 pixels, rounded up from 3/16).
    #[test]
    fn a_cyrillic_font_keeps_the_masters_zones() {
        let mut font = boxes(&[('п', 516.0), ('н', 516.0), ('Н', 700.0), ('П', 700.0)]);
        let settings = HintSettings::for_master(&font, "m01").unwrap();
        let mut prepared = settings.clone();
        let measured = crate::prepare_settings(&font, &mut prepared, &TtAutohintOptions::default());
        assert!(measured.left_out.is_empty() && measured.x_height, "{measured:?}");
        assert_eq!(prepared.tt_zones.len(), settings.tt_zones.len(), "nothing to add");
        let options = TtAutohintOptions::default();
        assert_eq!(top(&font, 'п', &options, 12), 7.0);
        let capital = name_of(&font, 'П');
        let mut g = font.glyph_mut(&capital).unwrap();
        g.unicodes.clear();
        drop(g);
        assert_eq!(measured.styles.of(&font, &capital, &options), GlyphStyle::Group(0), "by its name");
    }

    /// Two scripts of different x-heights scale apart: ttfautohint gives a Cyrillic x-height of 1100
    /// of 2000 the same rows beside a Latin one of 1000 and alone.
    #[test]
    fn scripts_scale_by_their_own_x_height() {
        let font = boxes(&[('x', 500.0), ('o', 500.0), ('п', 550.0), ('н', 550.0), ('т', 550.0)]);
        let options = TtAutohintOptions::default();
        let mut settings = HintSettings::for_master(&font, "m01").unwrap();
        let measured = crate::prepare_settings(&font, &mut settings, &options);
        assert_eq!(measured.styles.own.len(), 1);
        assert!(measured.styles.own[0].x_height.is_some());
        for (ppem, latin, cyrillic) in [(14, 8.0, 8.0), (16, 8.0, 9.0), (18, 9.0, 10.0), (20, 10.0, 11.0), (27, 14.0, 15.0)] {
            assert_eq!(top(&font, 'x', &options, ppem), latin, "x at {ppem} PPM");
            assert_eq!(top(&font, 'п', &options, ppem), cyrillic, "п at {ppem} PPM");
        }
    }

    /// A master with a TTFBlueFuzz of its own gets the zones the main master gets: a Cyrillic x-height
    /// 4 units above the xHeight zone stays a group of its own. A family zone for each of the master's
    /// zones keeps applying beside the appended ones.
    #[test]
    fn every_master_gets_the_zones_of_the_main_masters_blue_fuzz() {
        use std::sync::Arc;
        let mut font = boxes(&[('x', 500.0), ('H', 700.0), ('п', 520.0), ('н', 520.0), ('т', 520.0)]);
        let mut bold = font.masters[0].clone();
        bold.id = "m02".into();
        bold.params.set(crate::settings::TTF_BLUE_FUZZ, glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::int(10)));
        Arc::make_mut(&mut font.masters).push(bold);
        for name in font.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
            let mut g = font.glyph_mut(&name).unwrap();
            let mut layer = g.layer("m01").unwrap().clone();
            layer.id = "m02".into();
            layer.master = "m02".into();
            g.layers.push(layer);
        }
        let prepared = |master: &str| {
            let mut settings = HintSettings::for_master(&font, master).unwrap();
            let measured = crate::prepare_settings(&font, &mut settings, &TtAutohintOptions::default());
            (measured, settings)
        };
        let ((main, settings), (other, bold)) = (prepared("m01"), prepared("m02"));
        assert_eq!(bold.tt_blue_fuzz, 10.0);
        assert_eq!(main.styles.own.len(), 1, "{main:?}");
        assert_eq!(main, other);
        let names = |s: &HintSettings| s.tt_zones.iter().map(|z| z.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&settings), names(&bold));

        let own = main.own_zones;
        assert!(own < settings.tt_zones.len());
        let family = main.family_zones(settings.tt_zones[..own].to_vec(), &settings);
        assert_eq!(family, settings.tt_zones);
        assert_eq!(main.family_zones(family[..own - 1].to_vec(), &settings).len(), own - 1, "another count does not apply");
        assert!(main.family_zones(Vec::new(), &settings).is_empty());
        let mut threshold = settings.clone();
        threshold.tt_family_zones_threshold = Some(12);
        assert_eq!(crate::CvtLayout::new(&threshold, &family).unwrap().family.len(), threshold.tt_zones.len());
    }

    /// A glyph of no script is hinted without zones; with a fallback script as one of it; with
    /// Fallback Scaling not at all.
    #[test]
    fn fallback_options_place_glyphs_of_no_script() {
        let font = boxes(&[('x', 500.0), ('o', 500.0), ('→', 500.0), ('«', 500.0)]);
        let mut settings = HintSettings::for_master(&font, "m01").unwrap();
        let styles = crate::prepare_settings(&font, &mut settings, &TtAutohintOptions::default()).styles;
        let style = |c: char, options: &str| styles.of(&font, &name_of(&font, c), &TtAutohintOptions::parse(options).unwrap().0);
        assert_eq!(style('«', ""), GlyphStyle::Group(0));
        assert_eq!(style('→', ""), GlyphStyle::Group(NO_ZONES));
        assert!(styles.zones_of(GlyphStyle::Group(NO_ZONES), &[0, 1]).is_empty());
        assert_eq!(style('→', "--fallback-script=latn"), GlyphStyle::Group(0));
        assert_eq!(style('→', "--fallback-script=grek"), GlyphStyle::Group(NO_ZONES), "a script the font does not draw");
        assert_eq!(style('→', "--fallback-scaling"), GlyphStyle::Unhinted);
        assert_eq!(style('x', "--fallback-scaling"), GlyphStyle::Group(0));
        assert_eq!(styles.of(&font, ".notdef", &TtAutohintOptions::default()), GlyphStyle::Group(0), "unencoded: the default script");
    }

    fn group_of(font: &Font, c: char) -> GlyphStyle {
        let mut settings = HintSettings::for_master(font, "m01").unwrap();
        let options = TtAutohintOptions::default();
        crate::prepare_settings(font, &mut settings, &options).styles.of(font, &name_of(font, c), &options)
    }

    /// Scripts beyond the first 25 are measured too: Oriya letters of their own height get a group
    /// of their own instead of the fallback's.
    #[test]
    fn a_script_outside_the_first_list_gets_its_own_zones() {
        let font = boxes(&[('x', 500.0), ('o', 500.0), ('\u{b05}', 640.0), ('\u{b06}', 640.0), ('\u{b07}', 640.0)]);
        assert!(matches!(group_of(&font, '\u{b05}'), GlyphStyle::Group(g) if g >= FIRST_OWN));
        assert_eq!(group_of(&font, 'x'), GlyphStyle::Group(0));
    }

    /// Superscripts and subscripts are measured apart from the letters beside them, by their
    /// characters or by their names' suffixes.
    #[test]
    fn raised_glyphs_get_zones_of_their_own() {
        let font = boxes(&[('x', 500.0), ('o', 500.0), ('\u{b2}', 360.0), ('\u{b3}', 360.0), ('\u{b9}', 360.0)]);
        assert!(matches!(group_of(&font, '\u{b2}'), GlyphStyle::Group(g) if g >= FIRST_OWN));
        assert_eq!(group_of(&font, 'x'), GlyphStyle::Group(0));
        let named = |name: &str| raised(&Glyph::new(name));
        assert_eq!(named("o.sups"), Some(SUPERIOR));
        assert_eq!(named("a.ss01.sinf"), Some(INFERIOR));
        assert_eq!(named("o"), None);
    }

    /// A letter only a feature reaches counts for the script of the glyph its name is a form of;
    /// small capitals do not.
    #[test]
    fn feature_letters_count_by_their_names() {
        let mut font = boxes(&[('x', 500.0), ('\u{43f}', 550.0), ('\u{43d}', 550.0)]);
        let base = name_of(&font, '\u{43f}');
        for suffix in ["alt", "sc"] {
            let mut g = Glyph::new(format!("{base}.{suffix}"));
            g.layers.push(glyphcraft_model::Layer::new("m01", 600.0));
            g.layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 450.0, 550.0))];
            font.glyphs.push(g);
        }
        let list = &letters(&font, "m01")[&1];
        assert!(list.iter().any(|(_, n)| n.ends_with(".alt")), "{list:?}");
        assert!(!list.iter().any(|(_, n)| n.ends_with(".sc")), "{list:?}");
    }

    /// The `@` form moves a glyph to another script's group, and the `width` form gives the
    /// glyphs of a script the stem widths named, replacing the master's horizontal ones; lines that
    /// cannot act are warned about.
    #[test]
    fn style_lines_assign_glyphs_and_widths() {
        let font = boxes(&[('x', 500.0), ('o', 500.0), ('п', 550.0), ('н', 550.0), ('т', 550.0)]);
        let (x, cyr) = (name_of(&font, 'x'), name_of(&font, 'п'));
        let options = TtAutohintOptions::default();
        let prepare = |text: &str| {
            let mut settings = HintSettings::for_master(&font, "m01").unwrap();
            let control = crate::control::parse(text).unwrap();
            let measured = crate::prepare_settings_with(&font, &mut settings, &options, &control);
            (measured, settings)
        };
        let (plain, _) = prepare("");
        let (Some(GlyphStyle::Group(own)), GlyphStyle::Group(0)) =
            (Some(plain.styles.of(&font, &cyr, &options)), plain.styles.of(&font, &x, &options))
        else {
            panic!("the Cyrillic letters have a group of their own")
        };
        assert_ne!(own, 0);

        let (m, settings) = prepare(&format!(
            "cyrl dflt @ {x}\nlatn dflt width 77, 88\ncyrl smcp @ {cyr}\nlatn dflt @ nothere\nxxxx dflt width 5\ngrek dflt width 9"
        ));
        assert_eq!(m.styles.of(&font, &x, &options), GlyphStyle::Group(own), "assigned to Cyrillic");
        assert!(
            matches!(m.styles.of(&font, &cyr, &options), GlyphStyle::Group(g) if g != own && g >= FIRST_OWN),
            "a smcp style has a group of its own"
        );
        let latin = m.styles.stems_of(0, &settings, settings.tt_stems_for(&font, &x));
        let sizes: Vec<f64> = latin.iter().filter_map(|i| settings.tt_stems.get(*i)).filter(|s| s.horizontal).map(|s| s.size).collect();
        assert_eq!(sizes, [77.0, 88.0]);
        let cyrillic = m.styles.stems_of(own, &settings, settings.tt_stems_for(&font, &cyr));
        assert!(cyrillic.iter().filter_map(|i| settings.tt_stems.get(*i)).all(|s| s.size != 77.0), "other scripts keep their stems");
        let warned = |what: &str| m.warnings.iter().any(|w| w.contains(what));
        assert!(warned("line 4") && warned("line 5") && warned("line 6"), "{:?}", m.warnings);
        assert_eq!(m.warnings.len(), 3, "{:?}", m.warnings);
    }

    /// A feature style gets zones measured on the glyphs assigned to it and the widths of its
    /// `width` line, even when that line comes first; the script's other glyphs keep their zones
    /// and stems. A feature that is not hinted as a style is warned about.
    #[test]
    fn a_feature_style_has_its_own_zones_and_widths() {
        let mut font = boxes(&[('x', 500.0), ('o', 500.0), ('H', 700.0)]);
        for name in ["a.sc", "b.sc"] {
            let mut g = Glyph::new(name);
            g.layers.push(glyphcraft_model::Layer::new("m01", 600.0));
            g.layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 450.0, 560.0))];
            font.glyphs.push(g);
        }
        let x = name_of(&font, 'x');
        let options = TtAutohintOptions::default();
        let mut settings = HintSettings::for_master(&font, "m01").unwrap();
        let plain = {
            let mut s = settings.clone();
            crate::prepare_settings(&font, &mut s, &options);
            s.tt_zones.len()
        };
        let control = crate::control::parse("latn smcp width 40\nlatn smcp @ a.sc, b.sc\nlatn onum @ a.sc").unwrap();
        let m = crate::prepare_settings_with(&font, &mut settings, &options, &control);
        let GlyphStyle::Group(sc) = m.styles.of(&font, "a.sc", &options) else { panic!("a.sc is hinted") };
        assert!(sc >= FIRST_OWN, "{sc}");
        assert_eq!(m.styles.of(&font, "b.sc", &options), GlyphStyle::Group(sc));
        assert_eq!(m.styles.of(&font, &x, &options), GlyphStyle::Group(0));
        let zones = m.styles.zones_of(GlyphStyle::Group(sc), &settings.tt_zones_for(&font, "a.sc"));
        assert!(!zones.is_empty() && zones.iter().all(|z| *z >= plain), "{zones:?}");
        let tops: Vec<f64> = zones.iter().filter_map(|z| settings.tt_zones.get(*z)).filter(|z| z.size > 0.0).map(|z| z.position).collect();
        assert_eq!(tops, [560.0], "{:?}", settings.tt_zones);
        let widths = |glyph: &str, group: usize| -> Vec<f64> {
            let stems = m.styles.stems_of(group, &settings, settings.tt_stems_for(&font, glyph));
            stems.iter().filter_map(|i| settings.tt_stems.get(*i)).filter(|s| s.horizontal).map(|s| s.size).collect()
        };
        assert_eq!(widths("a.sc", sc), [40.0]);
        assert!(!widths(&x, 0).contains(&40.0), "the script's other glyphs keep their stems");
        assert!(m.warnings.iter().any(|w| w.contains("line 3") && w.contains("onum")), "{:?}", m.warnings);
        assert_eq!(m.warnings.len(), 1, "{:?}", m.warnings);
    }

    /// A later `width` line for a script replaces the earlier one everywhere: its stems fall to no
    /// other script either.
    #[test]
    fn a_replaced_width_line_gives_its_stems_to_no_glyph() {
        let font = boxes(&[('x', 500.0), ('o', 500.0), ('п', 550.0), ('н', 550.0), ('т', 550.0)]);
        let (x, cyr) = (name_of(&font, 'x'), name_of(&font, 'п'));
        let options = TtAutohintOptions::default();
        let mut settings = HintSettings::for_master(&font, "m01").unwrap();
        let control = crate::control::parse("latn dflt width 40\nlatn dflt width 60").unwrap();
        let m = crate::prepare_settings_with(&font, &mut settings, &options, &control);
        let sizes = |name: &str| -> Vec<f64> {
            let GlyphStyle::Group(group) = m.styles.of(&font, name, &options) else { panic!("{name} is hinted") };
            let stems = m.styles.stems_of(group, &settings, settings.tt_stems_for(&font, name));
            stems.iter().filter_map(|i| settings.tt_stems.get(*i)).filter(|s| s.horizontal).map(|s| s.size).collect()
        };
        assert_eq!(sizes(&x), [60.0]);
        assert!(!sizes(&cyr).is_empty() && sizes(&cyr).iter().all(|s| ![40.0, 60.0].contains(s)), "{:?}", sizes(&cyr));
    }

    /// A UFO or a compiled font may state no zones, or zones without the metrics' names. The rows are
    /// those of the same letters with named zones.
    #[test]
    fn latin_letters_have_zones_and_scaling_without_named_ones() {
        let mut font = boxes(&[('x', 516.0), ('v', 516.0), ('H', 700.0), ('E', 700.0)]);
        let options = TtAutohintOptions::default();
        let rows = |font: &Font| [9, 12, 16, 20, 27].map(|ppem| (top(font, 'x', &options, ppem), top(font, 'H', &options, ppem)));
        let named = rows(&font);
        assert_eq!(named[1].0, 7.0, "6.19 pixels go up with the x-height scaling");

        let masters = std::sync::Arc::make_mut(&mut font.masters);
        masters[0].metric_values.values_mut().for_each(|v| v.over = 0.0);
        let mut settings = HintSettings::for_master(&font, "m01").unwrap();
        assert!(settings.tt_zones.is_empty());
        let measured = crate::prepare_settings(&font, &mut settings, &options);
        let names: Vec<&str> = settings.tt_zones.iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["baseline", "xHeight", "capHeight"]);
        assert_eq!((measured.own_zones, measured.x_zone, measured.x_height), (0, Some(1), true));
        assert_eq!(rows(&font), named, "no zones at all");

        // The master's own zone under another name scales, and the heights it lacks are added.
        let masters = std::sync::Arc::make_mut(&mut font.masters);
        masters[0].zones = vec![glyphcraft_model::AlignmentZone { pos: 510.0, size: 12.0 }];
        let mut settings = HintSettings::for_master(&font, "m01").unwrap();
        let measured = crate::prepare_settings(&font, &mut settings, &options);
        let names: Vec<&str> = settings.tt_zones.iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["zone 1", "baseline", "capHeight"]);
        assert_eq!((measured.own_zones, measured.x_zone), (1, Some(0)));
        assert_eq!(top(&font, 'x', &options, 12), 7.0);
    }

    /// Outside the hint set range the origin of a stem in no zone is placed as at the range's end,
    /// stretched to the size, so it differs from the rounding at the size; inside the range the
    /// range changes nothing.
    #[test]
    fn a_stem_outside_the_hinting_range_is_placed_by_the_end_of_the_range() {
        let mut font = boxes(&[('x', 500.0), ('o', 500.0), ('-', 330.0)]);
        let dash = name_of(&font, '-');
        font.glyph_mut(&dash).unwrap().layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(50.0, 210.0, 450.0, 330.0))];
        let edges = |options: &str, ppem: u16| {
            let options = TtAutohintOptions::parse(options).unwrap().0;
            let built = tt::autohinted(&font, &dash, &options);
            let ys = tt::hinted_y(&built, ppem, tt::grayscale());
            (ys.iter().copied().fold(f32::MAX, f32::min), ys.iter().copied().fold(f32::MIN, f32::max))
        };
        let wide = "--hinting-range-max=100 --hinting-limit=200";
        assert_eq!(edges("", 20), edges(wide, 20), "inside the range nothing depends on it");
        let (inside, outside) = (edges(wide, 72), edges("", 72));
        assert_ne!(inside, outside, "a range that ends at 50 PPM places the stem of 72 PPM apart");
    }

    fn put(font: &mut Font, c: char, contour: &[(f64, f64)]) {
        let nodes = contour.iter().map(|(x, y)| Node::new(*x, *y, NodeKind::Line)).collect();
        let name = name_of(font, c);
        font.glyph_mut(&name).unwrap().layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::new(true, nodes))];
    }

    /// Bars in no zone stand where ttfautohint 1.8.4 puts them with `--stem-width-mode=nnn`, on a font of
    /// the same outlines: by their width, moved with the lowest edge on a zone or else the lowest bar, and on
    /// the x-height's row while they are close to it. An arrow is in no script, so it does not scale; a
    /// combining accent does.
    #[test]
    fn bars_outside_the_zones_stand_where_ttfautohint_puts_them() {
        let mut font = boxes(&[
            ('x', 516.0),
            ('v', 516.0),
            ('o', 516.0),
            ('H', 700.0),
            ('E', 700.0),
            ('-', 1.0),
            ('_', 1.0),
            ('+', 1.0),
            ('<', 1.0),
            ('=', 1.0),
            ('→', 1.0),
            ('\u{300}', 1.0),
        ]);
        let bar = |lo: f64, hi: f64| vec![(50.0, lo), (50.0, hi), (450.0, hi), (450.0, lo)];
        let two = |low: f64| {
            let high = 300.0;
            vec![
                (50.0, low),
                (50.0, high + 80.0),
                (450.0, high + 80.0),
                (450.0, high),
                (130.0, high),
                (130.0, low + 80.0),
                (450.0, low + 80.0),
                (450.0, low),
            ]
        };
        // Zones as tall as the letters, so the top of `=` lies outside the one of the x-height.
        std::sync::Arc::make_mut(&mut font.masters)[0].metric_values.values_mut().for_each(|v| v.over = 0.0);
        // `o` gives the standard width: a ring with bars of 80 units.
        let counter = [(130.0, 80.0), (370.0, 80.0), (370.0, 436.0), (130.0, 436.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
        let ring = name_of(&font, 'o');
        font.glyph_mut(&ring).unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::new(true, counter.to_vec())));
        put(&mut font, '-', &bar(210.0, 290.0));
        put(&mut font, '_', &bar(210.0, 390.0));
        put(&mut font, '+', &two(0.0));
        put(&mut font, '<', &two(60.0));
        put(&mut font, '=', &bar(420.0, 500.0));
        put(&mut font, '→', &bar(600.0, 680.0));
        put(&mut font, '\u{300}', &bar(600.0, 680.0));
        let options = TtAutohintOptions::parse("--stem-width-mode=nnn").unwrap().0;
        // A character, and the heights its bars have at each size.
        type Case<'a> = (char, [(u16, &'a [f32]); 4]);
        let cases: [Case<'_>; 7] = [
            ('-', [(10, &[2.11, 2.91]), (12, &[2.86, 3.95]), (20, &[4.0, 5.55]), (30, &[7.0, 9.48])]),
            ('_', [(10, &[2.0, 3.77]), (12, &[3.0, 5.45]), (20, &[4.0, 7.48]), (30, &[7.0, 12.58])]),
            ('+', [(10, &[0.0, 0.78, 3.13, 3.89]), (12, &[0.0, 1.08, 3.86, 4.95]), (20, &[0.0, 1.55, 6.0, 7.55]), (30, &[0.0, 2.48, 9.52, 12.0])]),
            ('<', [(10, &[0.11, 0.91, 2.13, 2.89]), (12, &[0.86, 1.95, 3.86, 4.95]), (20, &[1.0, 2.55, 5.45, 7.0]), (30, &[2.0, 4.48, 9.52, 12.0])]),
            ('=', [(10, &[4.22, 5.0]), (12, &[5.92, 7.0]), (20, &[8.45, 10.0]), (24, &[10.98, 13.0])]),
            ('→', [(10, &[6.11, 6.91]), (12, &[7.03, 7.98]), (20, &[12.0, 13.59]), (30, &[18.0, 20.41])]),
            ('\u{300}', [(10, &[6.13, 6.89]), (12, &[7.88, 8.95]), (20, &[12.0, 13.55]), (30, &[19.0, 21.48])]),
        ];
        let mut wrong = Vec::new();
        for (c, sizes) in cases {
            let built = tt::autohinted(&font, &name_of(&font, c), &options);
            for (ppem, wanted) in sizes {
                let mut ys = tt::hinted_y(&built, ppem, tt::grayscale());
                ys.sort_by(f32::total_cmp);
                ys.dedup_by(|a, b| (*a - *b).abs() < 0.01);
                if ys.len() != wanted.len() || ys.iter().zip(wanted).any(|(a, b)| (a - b).abs() > 0.05) {
                    wrong.push(format!("{c} at {ppem} PPM: {ys:?}, not {wanted:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Marks have the x-height of their script and no zones; signs follow the script ttfautohint 1.8.4
    /// gives them; a glyph in a private use area counts by its name, and by nothing else.
    #[test]
    fn marks_signs_and_private_glyphs_have_the_script_ttfautohint_gives_them() {
        let mut font = boxes(&[('x', 500.0), ('o', 500.0), ('п', 550.0), ('н', 550.0), ('т', 550.0)]);
        let GlyphStyle::Group(cyrillic) = group_of(&font, 'п') else { panic!("п is hinted") };
        assert!(cyrillic >= FIRST_OWN);
        let mut style = |name: &str, unicode: Option<u32>| {
            let mut g = Glyph::new(name);
            g.unicodes.extend(unicode);
            g.layers.push(glyphcraft_model::Layer::new("m01", 600.0));
            font.glyphs.push(g);
            let mut settings = HintSettings::for_master(&font, "m01").unwrap();
            let options = TtAutohintOptions::default();
            let styles = crate::prepare_settings(&font, &mut settings, &options).styles;
            let style = styles.of(&font, name, &options);
            assert!(!matches!(style, GlyphStyle::Marks(_)) || styles.zones_of(style, &[0, 1, 2, 3]).is_empty());
            style
        };
        let none = GlyphStyle::Group(NO_ZONES);
        for (name, unicode, wanted) in [
            ("circumflexcomb", Some(0x302), GlyphStyle::Marks(0)),
            ("circumflexcomb.case", None, GlyphStyle::Marks(0)),
            ("circumflexcomb.alt", Some(0xE010), GlyphStyle::Marks(0)),
            ("dieresis", Some(0xA8), GlyphStyle::Marks(0)),
            ("titlo", Some(0x483), GlyphStyle::Marks(cyrillic)),
            ("psili", Some(0x486), GlyphStyle::Marks(cyrillic)),
            ("manat", Some(0x20BC), GlyphStyle::Group(0)),
            ("rupeeIndian", Some(0x20B9), none),
            ("numero", Some(0x2116), none),
            ("o.ss01", Some(0xE011), GlyphStyle::Group(0)),
            ("logo", Some(0xE012), none),
        ] {
            assert_eq!(style(name, unicode), wanted, "{name}");
        }
    }

    /// Polytonic Greek has more letters with accents than without: the zones come from the plain ones. A
    /// font that draws accented letters only has zones from those.
    #[test]
    fn accented_letters_do_not_outnumber_the_plain_ones() {
        let accented: Vec<(char, f64)> =
            ('\u{1f00}'..='\u{1f07}').chain('\u{1f20}'..='\u{1f27}').chain('\u{1f60}'..='\u{1f67}').map(|c| (c, 800.0)).collect();
        let mut all = accented.clone();
        all.extend(['α', 'η', 'ω'].map(|c| (c, 550.0)));
        let tops = |font: &Font| -> Vec<f64> {
            let mut settings = HintSettings::for_master(font, "m01").unwrap();
            crate::prepare_settings(font, &mut settings, &TtAutohintOptions::default());
            settings.tt_zones.iter().filter(|z| z.name.starts_with("grek top")).map(|z| z.position).collect()
        };
        assert_eq!(tops(&boxes(&all)), [550.0]);
        assert_eq!(tops(&boxes(&accented)), [800.0]);
    }
}
