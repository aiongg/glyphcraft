//! Small caps, subscripts and superscripts derived from existing glyphs (M13.19): `glyph.addSmallCaps`
//! and `glyph.addSubSuperscripts`.
//!
//! Both commands make new glyphs from the outlines of existing ones and never touch the
//! originals. Each new layer is the source layer scaled about the origin (and, for subscripts and
//! superscripts, shifted up or down).
//!
//! The strokes are kept along the medial axis (`glyphcraft_pathops::medial`). Those of a small capital are as thick as in
//! the small letters: uprights as in n, level strokes as in e. It is a little wider than its height calls for, by the
//! thickness its stems gain. Small figures are [`SMALL_HEIGHT`] high and [`SMALL_WIDTH`] wide in every weight, with
//! [`SMALL_UPRIGHT`] and [`SMALL_LEVEL`] of the strokes: nearly all of a thin stroke, and less the heavier the stems are. That is
//! what the superiors of 33 fonts have in the middle.
//!
//! Where the font has such forms already, new ones take their height, width and strokes ([`own_forms`]).
//!
//! A glyph that already exists under the new name gets new layers for the masters the command
//! works on; its other layers stay. The substitutions go into the font's features: lines missing
//! from a hand-written feature with the tag are appended to it, and an automatic feature with the
//! tag is regenerated instead; the report says so when it cannot be. Without a feature with the tag
//! one is added: automatic when the glyph names alone give the substitutions, else with the lines. Running a command twice does not repeat a line.
//!
//! Paths are scaled node by node; components are scaled with them, and a component whose base
//! glyph has a derived glyph (made in the same run or already in the font) points at that glyph
//! instead. A glyph built only of glyphs without a derived one, as a figure of its lining form, is copied as their
//! outlines, so that its strokes are kept too ([`outlines_of_parts`]); a letter with an accent is not. Images and shapes the model keeps unread are left out.
//!
//! What sits beside the changed outline follows it: anchors and components move with the stems
//! next to them. A layer built on derived glyphs has the width they give it: each of its bases
//! takes its own derived advance, the bases after it move along, and accents, paths and anchors
//! keep their place relative to the base they are over, so a centred accent stays centred.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::ComponentIndex;
use glyphcraft_components::propagate::effective_anchors_with;
use glyphcraft_features::auto::{self, AutoContext};
use glyphcraft_features::{EntryKind, EntryRef, MAX_ENTRIES, MAX_ENTRY_BYTES};
use glyphcraft_geom::{Affine, Point, Rect, Shape as _, Vec2};
use glyphcraft_model::glyphdata::{Category, GlyphData, validate};
use glyphcraft_model::plist::Value as PValue;
use glyphcraft_model::shown_metrics;
use glyphcraft_model::{
    Component, Font, Glyph, Layer, MAX_COORDINATE, MAX_GLYPHS, MAX_NAME_LEN, Master, ModelError, NodeKind, Shape, Snippet, Transform,
    insert_by_sort_key, metric,
};
use glyphcraft_pathops::medial::{self, Measured, Scaling, Shares};
use glyphcraft_pathops::stem_filters::PositionMap;
use glyphcraft_pathops::{Contour, Node as PNode, NodeKind as PKind};
use serde_json::json;

use super::common::{grid, in_range, master_metrics};
use super::decompose::{CallBudget, decompose_where, decompose_with_pens, outline_strokes, passed_anchors};
use super::keep_marks::follow;
use super::*;
use crate::EngineError;
use crate::params::Params;
use glyphcraft_engine_base::stem_width;

/// Most bytes of a suffix.
const MAX_SUFFIX_BYTES: usize = 64;
/// Largest scale factor (outline and stems).
const MAX_FACTOR: f64 = 10.0;
/// Most master ids one `masters` list may hold.
const MAX_MASTER_IDS: usize = 1024;
/// Most derived bases side by side on one composite; a layer with more keeps its scaled width.
const MAX_BASES: usize = 1024;
/// How high and how wide superiors, inferiors and the figures of fractions are, in parts of the figure.
const SMALL_HEIGHT: f64 = 0.6;
const SMALL_WIDTH: f64 = 0.65;
/// How thick their upright and level strokes are, in parts of the figure's: in the lightest weight, and in those whose stems are
/// [`HEAVY_STEM`] of the em or more.
const SMALL_UPRIGHT: (f64, f64) = (1.0, 0.73);
const SMALL_LEVEL: (f64, f64) = (0.98, 0.71);
const HEAVY_STEM: f64 = 0.14;
/// The stem, in parts of the em, of a font without one to measure.
const USUAL_STEM: f64 = 0.085;
/// The characters of the superior figures zero to nine.
const SUPERIORS: [u32; 10] = [0x2070, 0xB9, 0xB2, 0xB3, 0x2074, 0x2075, 0x2076, 0x2077, 0x2078, 0x2079];
/// How far the proportions of a small form and its figure may differ: an old-style one is no measure for a lining superior.
const MAX_UNLIKE: f64 = 1.35;
/// The character of the inferior figure zero; those to nine follow.
const INFERIOR_ZERO: u32 = 0x2080;
/// The reference's default raise, in units of a 1000-unit em.
const DEFAULT_RAISE: f64 = 450.0;
/// Our default drop for subscripts and scientific inferiors, in units of a 1000-unit em.
const DEFAULT_DROP: f64 = -150.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.addSmallCaps",
            "Add Small Caps…",
            ["Glyph", "Build"],
            None,
            "{glyphs?: [names] (default: every glyph with a character; letters without a capital and lowercase pair, and other characters without `includeSymbols`, are left out quietly), masters?: [ids] (default: all), suffix?: string (default \".sc\", \".pc\" with `petite`; a dot is added in front when it has none), height?: units (the small-cap height; default: the master's smallCapHeight parameter, else that of the small capitals the font has, else its x-height), stemScale?: number or {h?: number, v?: number} (new stem width ÷ the capital's: `v` for vertical stems, `h` for horizontal ones, a number for both; default: as in the small capitals the font has, else `v` the lowercase n's stem ÷ the capital H's, `h` the bar of e ÷ that of H; `h` is the same as `v` when only `v` is given), petite?: bool (petite capitals: suffix .pc, features pcap and c2pc), includeSymbols?: bool (figures, punctuation and symbols get a scaled copy too, under their own name plus the suffix, mapped in both features)} makes, for each letter, the small capital named after the lowercase letter plus the suffix (A and a both give a.sc) from the capital's outlines: scaled from the cap height to the small-cap height, with strokes as thick as in the small letters (along the medial axis: no node is added or removed) and as much wider as the stems of an H gain, or as wide as the small capitals the font has. An italic keeps its angle. A letter built from components takes the width of its base's small capital, with its accents centered on it again; one built only of glyphs without a small capital gets their outlines, unless a part is an accent. A new one that is drawn gets kerning groups of its own on the left and right, named after the capital's plus the suffix (H in the group H gives h.sc the group H.sc); one built of components joins the groups of its parts. The originals stay as they are. The substitutions go into the features smcp (lowercase → small cap) and c2sc (capital → small cap), or pcap and c2pc: appended to a hand-written feature with the tag, regenerated when that feature is automatic, or added as a new feature, which is automatic where the glyph names alone give the substitutions. One undo step → {glyphs: [made or remade], created: [names], replaced: [names], skipped: [{glyph, master?, reason}], features: [{tag, action: \"added\" | \"appended\" | \"unchanged\" | \"automatic\" | \"notRegenerated\" (an automatic feature that could not be regenerated keeps its code, with a warning), lines}], warnings: [text]}",
            has_doc,
            add_small_caps
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "glyph.addSubSuperscripts",
            "Add Subscripts / Superscripts…",
            ["Glyph", "Build"],
            None,
            "{glyphs?: [names] (default: the figures zero to nine), masters?: [ids] (default: all), suffix: string (a dot is added in front when it has none), feature: tag (four letters, digits or underscores, such as sups, subs, sinf, numr, dnom), scale?: number (height and width ÷ the source's; default: as in the small figures the font has, else 0.6 of the height and 0.65 of the width), height?: units (the height of the small figures, in place of what `scale` makes of the figures' height; without `scale`, and without small figures in the font, the width follows it), stemScale?: number or {h?: number, v?: number} (new stem width ÷ the source's: `v` for vertical stems, `h` for horizontal ones, a number for both; default: as in the small figures the font has, else by how thick the stem of one is on each master: `v` from 1 in the lightest weight down to 0.73 at 0.14 of the em, `h` from 0.98 down to 0.71; `h` is the same as `v` when only `v` is given), shiftY?: units (default: where the font's own small figures for the feature stand, if they are of the same style, as one.lf.sups for two.lf; else 450 units per 1000 of the em up for every feature but subs, sinf, numr and dnom; 150 per 1000 down for subs and sinf; 0 for dnom; for numr, on each master, what puts the numerators' top at the figures' top: the figures' height × (1 − the share of the height), the height being the top of one, else of seven, else the cap height, and 450 per 1000 up without any of them)} makes a smaller copy of each glyph, raised or lowered, under the suffixed name and maps each original to its copy in the feature. Its strokes are kept along the medial axis: no node is added or removed, and an italic keeps its angle. The small figures the font has are measured on each master, each beside its figure, without those this run makes again: for the feature, the names with the suffix or the feature's tag as ending, and for sups, subs and sinf also the characters ⁰ to ⁹ and ₀ to ₉; letters count where there is no figure. numr, dnom and sinf without any of their own take size and strokes, not the place, from those of another of the five features. A glyph built from components takes the width of its base's copy, with its accents centered on it again; one built only of glyphs without such a copy (two of two.lf) gets their outlines, unless a part is an accent. When it is new it joins the kerning groups of its parts. The originals stay as they are. The substitutions are appended to a hand-written feature with the tag, regenerated when that feature is automatic, or added as a new feature, which is automatic where the glyph names alone give the substitutions. One undo step → {glyphs: [made or remade], created: [names], replaced: [names], skipped: [{glyph, master?, reason}], features: [{tag, action (as for glyph.addSmallCaps), lines}], warnings: [text]}",
            has_doc,
            add_sub_superscripts
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

// ── Plans ───────────────────────────────────────────────────────────────────────────────────────

/// One glyph to make.
struct Plan {
    name: String,
    /// The glyph whose outlines it takes.
    source: String,
    /// Feature lines that map to it, as (tag, line).
    lines: Vec<(String, String)>,
}

/// How one master's layers are made.
struct MasterCx {
    id: String,
    /// The scale of the height, and how far up the copy is moved.
    scale: f64,
    shift: f64,
    /// The scale of the width.
    across: f64,
    /// How thick the strokes are.
    shares: Shares,
    /// Where serifs stand.
    heights: Vec<f64>,
    stem: Option<f64>,
}

impl MasterCx {
    /// Where a point of a source layer goes before the width and the strokes are set.
    fn map(&self) -> Affine {
        Affine::translate((0.0, self.shift)) * Affine::scale(self.scale)
    }
}

/// What the run made, before it is written.
#[derive(Default)]
struct Made {
    new_glyphs: Vec<Glyph>,
    /// Existing glyph → its new master layers.
    replaced: Vec<(String, Vec<Layer>)>,
    /// The (glyph, master) layers made. A new glyph's other master layers are empty.
    layers: HashSet<(String, String)>,
    skipped: Vec<Value>,
    warnings: Vec<String>,
    /// For small capitals: the ending their kerning groups get, after the names of their capitals' groups.
    groups_suffix: Option<String>,
}

/// Puts each new small capital that is drawn into groups of its own, named after those of the capital it was made from:
/// `H.sc` after `H`. One built of components gets those of its parts afterwards.
fn name_groups(font: &mut Font, created: &[String], sources: &HashMap<String, String>, suffix: &str) -> Result<()> {
    for name in created {
        let drawn = font
            .glyph(name)
            .is_some_and(|g| g.layers.iter().filter(|l| l.is_master_layer()).flat_map(|l| &l.shapes).any(|s| !matches!(s, Shape::Component(_))));
        let Some(of) = sources.get(name).and_then(|source| font.glyph(source)).map(|g| g.kern_groups.clone()) else { continue };
        if !drawn || of.is_empty() {
            continue;
        }
        let named = |group: Option<String>| group.map(|group| format!("{group}{suffix}"));
        let mut glyph = font.glyph_mut(name)?;
        if glyph.kern_groups.is_empty() {
            glyph.kern_groups.left = named(of.left);
            glyph.kern_groups.right = named(of.right);
        }
    }
    Ok(())
}

fn skip(list: &mut Vec<Value>, glyph: &str, master: Option<&str>, reason: impl Into<String>) {
    let mut v = json!({"glyph": glyph, "reason": reason.into()});
    if let (Some(m), Some(o)) = (master, v.as_object_mut()) {
        o.insert("master".into(), json!(m));
    }
    list.push(v);
}

/// The suffix as given, with a dot in front when it has none.
fn suffix(p: &Params, raw: &str) -> Result<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "." {
        return Err(p.bad("`suffix` is empty"));
    }
    if raw.len() > MAX_SUFFIX_BYTES {
        return Err(p.bad(format!("`suffix` is longer than {MAX_SUFFIX_BYTES} bytes")));
    }
    let s = if raw.starts_with('.') { raw.to_string() } else { format!(".{raw}") };
    validate(&format!("a{s}"), true).map_err(|e| p.bad(format!("`suffix` `{s}`: {e}")))?;
    Ok(s)
}

/// A factor above 0 and at most [`MAX_FACTOR`].
fn factor(p: &Params, key: &str, v: f64) -> Result<f64> {
    if v.is_finite() && v > 0.0 && v <= MAX_FACTOR { Ok(v) } else { Err(p.bad(format!("`{key}` must be above 0 and at most {MAX_FACTOR}, got {v}"))) }
}

/// The masters named by `masters`, else all.
fn masters<'f>(p: &Params, font: &'f Font) -> Result<Vec<&'f Master>> {
    let Some(ids) = p.opt_strings("masters")? else { return Ok(font.masters.iter().collect()) };
    if ids.len() > MAX_MASTER_IDS {
        return Err(p.bad(format!("`masters` holds {} ids; at most {MAX_MASTER_IDS} are allowed", ids.len())));
    }
    if ids.is_empty() {
        return Err(p.bad("`masters` is empty"));
    }
    let mut out: Vec<&Master> = Vec::new();
    for id in ids {
        let m = font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?;
        if !out.iter().any(|o| o.id == m.id) {
            out.push(m);
        }
    }
    Ok(out)
}

/// The font's glyph for each code point (the first in glyph order).
fn by_code_point(font: &Font) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    for g in font.glyphs.iter() {
        for &u in &g.unicodes {
            map.entry(u).or_insert_with(|| g.name.clone());
        }
    }
    map
}

/// The glyph's character: its first code point, else the glyph data's for its name.
fn code_point(font: &Font, data: &GlyphData, name: &str) -> Option<u32> {
    font.glyph(name).and_then(|g| g.unicodes.first().copied()).or_else(|| data.lookup(name, &[]).unicode.map(|u| u.value))
}

fn single(mut it: impl Iterator<Item = char>) -> Option<char> {
    let c = it.next()?;
    it.next().is_none().then_some(c)
}

/// The (capital, lowercase) pair of a cased letter.
fn case_pair(c: char) -> Option<(char, char)> {
    let (upper, lower) = if c.is_uppercase() {
        (c, single(c.to_lowercase())?)
    } else if c.is_lowercase() {
        (single(c.to_uppercase())?, c)
    } else {
        return None;
    };
    (upper != lower).then_some((upper, lower))
}

/// Figures, punctuation and symbols.
fn is_symbol(data: &GlyphData, cp: u32) -> bool {
    matches!(data.general_category(cp).glyph_category().0, Category::Number | Category::Punctuation | Category::Symbol)
}

/// A name the naming rules accept, or why not.
fn name_problem(name: &str) -> Option<String> {
    if name.len() > MAX_NAME_LEN {
        return Some(format!("the name `{name}` would be longer than {MAX_NAME_LEN} bytes"));
    }
    validate(name, true).err().map(|e| format!("`{name}`: {e}"))
}

/// What small cap a glyph gives: its plan, or why it gives none.
struct SmallCaps<'a> {
    font: &'a Font,
    data: &'a GlyphData,
    cps: HashMap<u32, String>,
    suffix: String,
    symbols: bool,
    tags: (&'static str, &'static str),
}

impl SmallCaps<'_> {
    fn plan(&self, name: &str) -> std::result::Result<Plan, String> {
        let Some(cp) = code_point(self.font, self.data, name) else { return Err("the glyph has no character".into()) };
        let Some(c) = char::from_u32(cp) else { return Err("the glyph has no character".into()) };
        let (lower_tag, upper_tag) = self.tags;
        if let Some((upper, lower)) = case_pair(c) {
            let Some(upper_name) = self.cps.get(&u32::from(upper)) else {
                return Err(format!("the font has no uppercase {}", upper.escape_unicode()));
            };
            let lower_glyph = self.cps.get(&u32::from(lower));
            let lower_name = lower_glyph.cloned().unwrap_or_else(|| self.data.nice_name(u32::from(lower)));
            let derived = format!("{lower_name}{}", self.suffix);
            let mut lines = Vec::new();
            if let Some(l) = lower_glyph {
                lines.push((lower_tag.to_string(), format!("sub {l} by {derived};")));
            }
            // A capital maps to the small cap of its own lowercase only (dotless i is not I's).
            if single(upper.to_lowercase()) == Some(lower) {
                lines.push((upper_tag.to_string(), format!("sub {upper_name} by {derived};")));
            }
            return Ok(Plan { name: derived, source: upper_name.clone(), lines });
        }
        if !is_symbol(self.data, cp) {
            return Err("not a letter with an uppercase and a lowercase form".into());
        }
        if !self.symbols {
            return Err("not a letter; turn on includeSymbols for figures, punctuation and symbols".into());
        }
        let derived = format!("{name}{}", self.suffix);
        let lines = vec![(lower_tag.to_string(), format!("sub {name} by {derived};")), (upper_tag.to_string(), format!("sub {name} by {derived};"))];
        Ok(Plan { name: derived, source: name.to_string(), lines })
    }
}

// ── Forms the font has ──────────────────────────────────────────────────────────────────────────

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|w| w.is_finite());
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n == 0 {
        return None;
    }
    let hi = v.get(n / 2).copied()?;
    if n % 2 == 1 { Some(hi) } else { v.get(n / 2 - 1).map(|lo| (lo + hi) / 2.0) }
}

/// How thick the strokes of the first of `candidates` that `wanted` finds in are, and its serifs.
fn measured<T>(
    font: &Font,
    cps: &HashMap<u32, String>,
    (master, heights): (&str, &[f64]),
    candidates: &[char],
    wanted: impl Fn(&Measured) -> Option<T>,
) -> Option<T> {
    candidates.iter().filter_map(|c| cps.get(&u32::from(*c))).find_map(|name| wanted(&strokes_of(font, name, master, heights)?))
}

/// How thick the strokes of the glyph `name` are, of an italic as it stands upright; `None` when it draws nothing. One built
/// of components is measured on their outlines.
fn strokes_of(font: &Font, name: &str, master: &str, heights: &[f64]) -> Option<Measured> {
    let glyph = font.glyph(name)?;
    let layer = glyph.layer(master)?;
    let (mut shapes, _) = contours(&layer.resolved());
    if shapes.is_empty() && components(layer).next().is_some() {
        let parts = decompose_where(font, layer, &layer.shapes, |_| true).ok()?;
        shapes = contours(&Layer { shapes: parts, ..layer.clone() }.resolved()).0;
    }
    shapes.retain(|c| c.closed && c.to_bez().is_ok());
    let slant = font.master(master).map_or(0.0, |found| shown_metrics::glyph_slant(font, found, Some(glyph), None));
    let slant = medial::leaning(&shapes, slant);
    shapes.iter_mut().flat_map(|c| &mut c.nodes).for_each(|n| n.point.x -= slant * n.point.y);
    (!shapes.is_empty()).then(|| medial::measured(&shapes, f64::from(font.units_per_em), heights))
}

/// What the small forms that the font has show, each beside the glyph it is a form of: the middle values of all that are measured.
#[derive(Default)]
struct Own {
    /// The height small capitals have, in units.
    height: Option<f64>,
    /// Their height and width in parts of the large glyph's.
    tall: Option<f64>,
    across: Option<f64>,
    upright: Option<f64>,
    level: Option<f64>,
    serif: Option<(f64, f64)>,
    /// Where each begins, and where its large glyph does.
    feet: Vec<(f64, f64)>,
}

impl Own {
    /// How far up they were moved, when `scale` is the scale of their height.
    fn shift(&self, scale: f64) -> Option<f64> {
        median(self.feet.iter().map(|(small, large)| small - scale * large).collect())
    }
}

/// [`Own`] of `pairs`, each a large glyph and its small form. Small capitals stand on the baseline, and `capitals` is how
/// high the capitals are; figures stand anywhere.
fn own_forms(font: &Font, pairs: &[(String, String)], master: &str, capitals: Option<f64>, heights: &[f64]) -> Own {
    let (mut tops, mut talls, mut widths, mut uprights, mut levels) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut lengths, mut thick, mut feet) = (Vec::new(), Vec::new(), Vec::new());
    for (name, small) in pairs {
        let Some((large, little)) = drawn_box(font, name, master).zip(drawn_box(font, small, master)) else { continue };
        // Round letters go over the line.
        if capitals.is_some_and(|height| (large.y1 - height).abs() <= height * 0.005) {
            tops.push(little.y1);
        }
        if large.width() > 0.0 && large.height() > 0.0 {
            widths.push(little.width() / large.width());
            talls.push(little.height() / large.height());
            feet.push((little.y0, large.y0));
        }
        let small_heights = [if capitals.is_some() { 0.0 } else { little.y0 }, little.y1];
        let Some((large, little)) = strokes_of(font, name, master, heights).zip(strokes_of(font, small, master, &small_heights)) else { continue };
        let ratio = |a: Option<f64>, b: Option<f64>| a.zip(b).filter(|(a, _)| *a > 0.0).map(|(a, b)| b / a);
        uprights.extend(ratio(large.upright, little.upright));
        levels.extend(ratio(large.level, little.level));
        lengths.extend(ratio(large.serif.map(|s| s.0), little.serif.map(|s| s.0)));
        thick.extend(ratio(large.serif.map(|s| s.1), little.serif.map(|s| s.1)));
    }
    Own {
        height: median(tops).filter(|h| *h > 0.0),
        tall: median(talls).filter(|h| *h > 0.0),
        across: median(widths).filter(|w| *w > 0.0),
        upright: median(uprights),
        level: median(levels),
        serif: median(lengths).zip(median(thick)),
        feet,
    }
}

/// The box around what the glyph `name` draws on `master`; `None` when it draws nothing.
fn drawn_box(font: &Font, name: &str, master: &str) -> Option<Rect> {
    font.outline(name, master).ok().filter(|o| !o.elements().is_empty()).map(|o| o.bounding_box())
}

/// The stem scale asked for, as (horizontal, vertical): one number for both, or an object with `h` and `v`.
fn stem_scale(p: &Params) -> Result<(Option<f64>, Option<f64>)> {
    let m = match p.get("stemScale") {
        None | Some(Value::Null) => return Ok((None, None)),
        Some(Value::Object(m)) => m,
        Some(one) => {
            let n = one.as_f64().ok_or_else(|| p.bad("`stemScale` must be a number or an object with h and v"))?;
            let both = Some(factor(p, "stemScale", n)?);
            return Ok((both, both));
        }
    };
    if let Some(k) = m.keys().find(|k| !["h", "v"].contains(&k.as_str())) {
        return Err(p.bad(format!("`stemScale` takes h and v, not `{k}`")));
    }
    let get = |k: &str| -> Result<Option<f64>> {
        match m.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(x) => {
                let n = x.as_f64().ok_or_else(|| p.bad(format!("`stemScale.{k}` must be a number")))?;
                factor(p, &format!("stemScale.{k}"), n).map(Some)
            }
        }
    };
    Ok((get("h")?, get("v")?))
}

/// The height asked for, in units.
fn asked_height(p: &Params) -> Result<Option<f64>> {
    match p.opt_f64("height")? {
        Some(h) if !(in_range(h) && h > 0.0) => Err(p.bad(format!("`height` must be above 0 and within ±{MAX_COORDINATE}, got {h}"))),
        height => Ok(height),
    }
}

/// A number of a master's or the font's parameter `name`.
fn param_number(font: &Font, master: &Master, name: &str) -> Option<f64> {
    let number = |v: &PValue| match v {
        PValue::Number(_) => v.as_num().map(|n| n.as_f64()),
        _ => v.as_str().and_then(|s| s.trim().parse::<f64>().ok()),
    };
    master.params.get(name).and_then(number).or_else(|| font.info.params.get(name).and_then(number)).filter(|v| in_range(*v))
}

// ── Building layers ─────────────────────────────────────────────────────────────────────────────

fn snap(v: f64, step: f64) -> f64 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

fn pkind(k: NodeKind) -> PKind {
    match k {
        NodeKind::Line => PKind::Line,
        NodeKind::Curve => PKind::Curve,
        NodeKind::QCurve => PKind::QCurve,
        NodeKind::OffCurve => PKind::OffCurve,
    }
}

/// A transform in the simplest form that holds `a`.
fn transform_of(a: Affine, step: f64) -> Transform {
    let [xx, yx, xy, yy, dx, dy] = a.as_coeffs();
    let (dx, dy) = (snap(dx, step), snap(dy, step));
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    if near(yx, 0.0) && near(xy, 0.0) {
        if near(xx, 1.0) && near(yy, 1.0) {
            return Transform::translate(dx, dy);
        }
        return Transform::Decomposed { pos: (dx, dy), scale: (xx, yy), angle: 0.0, slant: (0.0, 0.0) };
    }
    Transform::Matrix([xx, yx, xy, yy, dx, dy])
}

/// The paths of `layer` as contours, with the shape index of each.
fn contours(layer: &Layer) -> (Vec<Contour>, Vec<usize>) {
    let (mut out, mut slots) = (Vec::new(), Vec::new());
    for (i, shape) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = shape else { continue };
        let nodes = path.nodes.iter().map(|n| PNode { point: Point::new(n.x, n.y), kind: pkind(n.kind), smooth: n.smooth, tag: None }).collect();
        out.push(Contour::new(path.closed, nodes));
        slots.push(i);
    }
    (out, slots)
}

/// Moves the nodes of `layer` as its outline went from the contours `was` to `moved`, node by node.
fn write_back(layer: &mut Layer, slots: &[usize], was: &[Contour], moved: &[Contour], step: f64) -> std::result::Result<(), String> {
    for ((&slot, was), contour) in slots.iter().zip(was).zip(moved) {
        let Some(Shape::Path(path)) = layer.shapes.get_mut(slot) else { return Err("a path went missing".into()) };
        if path.nodes.len() != contour.nodes.len() || was.nodes.len() != contour.nodes.len() {
            return Err("the stem change altered a path's nodes".into());
        }
        for ((node, was), new) in path.nodes.iter_mut().zip(&was.nodes).zip(&contour.nodes) {
            follow(node, was.point, new.point, step);
        }
    }
    Ok(())
}

fn components(layer: &Layer) -> impl Iterator<Item = &Component> {
    layer.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c) } else { None })
}

fn components_mut(layer: &mut Layer) -> impl Iterator<Item = &mut Component> {
    layer.shapes.iter_mut().filter_map(|s| if let Shape::Component(c) = s { Some(c) } else { None })
}

/// Puts the offset of `t` at the horizontal position `x`.
fn set_x(t: &mut Transform, x: f64) {
    match t {
        Transform::Matrix([.., dx, _]) => *dx = x,
        Transform::Decomposed { pos, .. } => pos.0 = x,
    }
}

/// The middle of what the component `c` draws on `master`, moved by `map`; where its origin goes when it
/// draws nothing.
fn middle(font: &Font, c: &Component, master: &str, map: Affine) -> Point {
    match font.component_outline(c, master) {
        Ok(outline) if !outline.elements().is_empty() => (map * outline).bounding_box().center(),
        _ => map * c.affine() * Point::ZERO,
    }
}

/// Whether the glyph's outline on `master` is over the size limit, so that measuring its components
/// one by one could take without bound.
fn too_large(font: &Font, glyph: &Glyph, master: &str) -> bool {
    matches!(font.outline_of(glyph, master), Err(ModelError::OutlineTooLarge(_)))
}

/// The middle of the box around the nodes of the layer's paths.
fn paths_middle(layer: &Layer) -> Option<Point> {
    let mut nodes = layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).flat_map(|p| &p.nodes);
    let first = nodes.next()?;
    let (mut lo, mut hi) = ((first.x, first.y), (first.x, first.y));
    for n in nodes {
        lo = (lo.0.min(n.x), lo.1.min(n.y));
        hi = (hi.0.max(n.x), hi.1.max(n.y));
    }
    Some(Point::new((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0))
}

/// Whether every number of the layer lies in the coordinate range, and its width is not negative.
fn fits(layer: &Layer) -> bool {
    let shapes = layer.shapes.iter().all(|s| match s {
        Shape::Path(p) => p.nodes.iter().all(|n| in_range(n.x) && in_range(n.y)),
        Shape::Component(c) => c.transform.numbers().into_iter().all(in_range),
        _ => true,
    });
    shapes && layer.anchors.iter().all(|a| in_range(a.x) && in_range(a.y)) && in_range(layer.width) && layer.width >= 0.0
}

/// Gives `layer`, which was made from the layer `src` of `source` by [`MasterCx::map`] alone, the width and the strokes of a
/// small form, along the medial axis. An italic keeps its angle.
fn keep_strokes(
    font: &Font,
    (source, src): (&Glyph, &Layer),
    layer: &mut Layer,
    m: &MasterCx,
    step: f64,
    warnings: &mut Vec<String>,
) -> std::result::Result<(), String> {
    let (whole, _) = contours(&src.resolved());
    let (was, slots) = contours(&layer.resolved());
    // A path that makes no outline is scaled only.
    let outlines: Vec<usize> = whole.iter().enumerate().filter(|(_, c)| c.closed && c.to_bez().is_ok()).map(|(at, _)| at).collect();
    let chosen: Vec<Contour> = outlines.iter().filter_map(|at| whole.get(*at).cloned()).collect();
    let slant = font.master(&m.id).map_or(0.0, |master| shown_metrics::glyph_slant(font, master, Some(source), None));
    let slant = if chosen.is_empty() { slant } else { medial::leaning(&chosen, slant) };
    let full = Affine::new([m.across, 0.0, (m.scale - m.across) * slant, m.scale, 0.0, m.shift]);
    let on_grid = |p: Point| Point::new(snap(p.x, step), snap(p.y, step));

    let mut moved = was.clone();
    // How much farther out than scaled its sides are: those of a sans I or a period, whose stroke is all its width.
    let mut wider = (0.0, 0.0);
    for (to, from) in moved.iter_mut().zip(&whole) {
        to.nodes.iter_mut().zip(&from.nodes).for_each(|(to, from)| to.point = on_grid(full * from.point));
    }
    if !chosen.is_empty() {
        let em = f64::from(font.units_per_em);
        let scaling = Scaling { x: m.across, y: m.scale, em, heights: m.heights.clone(), shares: m.shares, slant, stem: m.stem };
        match medial::keep(&chosen, &scaling) {
            Ok(found) => {
                // A mark without a width of its own stays over its place.
                if src.width > 0.0 {
                    wider = found.wider;
                }
                for (at, points) in outlines.iter().zip(&found.points) {
                    let Some(to) = moved.get_mut(*at) else { continue };
                    to.nodes.iter_mut().zip(points).for_each(|(node, p)| node.point = on_grid(Point::new(p.x, p.y + m.shift)));
                }
                if found.share < 1.0 {
                    let share = (found.share * 100.0).round();
                    warnings.push(format!("layer `{}` of `{}`: its strokes have {share}% of the thickness they should have", src.id, source.name));
                }
            }
            Err(e) => warnings.push(format!("layer `{}` of `{}`: its strokes are scaled with it: {e}", src.id, source.name)),
        }
    }
    // The space beside it stays as it is scaled.
    let aside = Vec2::new(wider.0, 0.0);
    moved.iter_mut().flat_map(|c| &mut c.nodes).for_each(|node| node.point = on_grid(node.point + aside));
    write_back(layer, &slots, &was, &moved, step)?;
    let full = Affine::translate(aside) * full;
    layer.width = snap(src.width * m.across + wider.0 + wider.1, step);
    for (new, old) in layer.anchors.iter_mut().zip(&src.anchors) {
        let at = on_grid(full * Point::new(old.x, old.y));
        (new.x, new.y) = (at.x, at.y);
    }
    let map = m.map();
    for (new, old) in components_mut(layer).zip(components(src)) {
        let from = middle(font, old, &m.id, map);
        let by = (full * map.inverse() * from).x - from.x;
        let [.., x, _] = new.affine().as_coeffs();
        set_x(&mut new.transform, snap(x + by, step));
    }
    Ok(())
}

/// The new layer made from `src` for one master, or why it cannot be made.
fn derive_layer(
    font: &Font,
    (source, src): (&Glyph, &Layer),
    m: &MasterCx,
    bases: &HashMap<String, String>,
    step: f64,
    warnings: &mut Vec<String>,
) -> std::result::Result<Layer, String> {
    let map = m.map();
    let at = |x: f64, y: f64| {
        let p = map * Point::new(x, y);
        (snap(p.x, step), snap(p.y, step))
    };
    let mut layer = Layer::new(m.id.clone(), snap(src.width * m.scale, step));
    let mut dropped = 0usize;
    for shape in &src.shapes {
        match shape {
            Shape::Path(path) => {
                let mut path = path.clone();
                for n in &mut path.nodes {
                    (n.x, n.y) = at(n.x, n.y);
                }
                layer.shapes.push(Shape::Path(path));
            }
            Shape::Component(c) => {
                let derived = bases.get(&c.glyph);
                let t = c.transform.affine();
                // A derived base is already scaled and shifted, so only the placement is mapped.
                let placed = if derived.is_some() { map * t * map.inverse() } else { map * t };
                let mut c = Component { transform: transform_of(placed, step), ..c.clone() };
                if let Some(d) = derived {
                    d.clone_into(&mut c.glyph);
                }
                layer.shapes.push(Shape::Component(c));
            }
            Shape::Image(_) | Shape::Raw(_) => dropped += 1,
        }
    }
    if dropped > 0 {
        warnings.push(format!(
            "{dropped} {image} of layer `{}` {were} left out",
            src.id,
            image = glyphcraft_model::noun(dropped, "image or unread shape", "images or unread shapes"),
            were = glyphcraft_model::noun(dropped, "was", "were")
        ));
    }
    for a in &src.anchors {
        let mut a = a.clone();
        (a.x, a.y) = at(a.x, a.y);
        layer.anchors.push(a);
    }

    keep_strokes(font, (source, src), &mut layer, m, step, warnings)?;
    if !fits(&layer) {
        return Err(format!("the result would lie outside ±{MAX_COORDINATE} units"));
    }
    Ok(layer)
}

/// `source` with the outlines of its parts in place of its components, on every master, when it is built of nothing else and
/// none of the parts has a derived glyph in `bases`. `None` for any other glyph, for a letter with an accent, and when a part
/// can't be taken apart: then its components are copied.
fn outlines_of_parts(font: &Font, data: &GlyphData, source: &Glyph, bases: &HashMap<String, String>, warnings: &mut Vec<String>) -> Option<Glyph> {
    let is_mark = |name: &str| {
        let codes = font.glyph(name).map(|g| g.unicodes.as_slice()).unwrap_or_default();
        data.lookup(name, codes).category.is_some_and(|c| c.value == Category::Mark)
    };
    let mut drawn: Vec<&Layer> = source.layers.iter().filter(|l| l.is_master_layer() && !l.shapes.is_empty()).collect();
    drawn.retain(|l| font.master(&l.id).is_ok());
    let of_parts = |shape: &Shape| matches!(shape, Shape::Component(c) if !bases.contains_key(&c.glyph) && !is_mark(&c.glyph));
    if drawn.is_empty() || !drawn.iter().flat_map(|l| &l.shapes).all(of_parts) || drawn.iter().any(|l| too_large(font, source, &l.id)) {
        return None;
    }
    let mut made: Vec<(&str, Vec<Shape>)> = Vec::new();
    for layer in &drawn {
        made.push((&layer.id, decompose_with_pens(font, layer, &layer.shapes, |_| true).ok()?));
    }
    // The strokes of all masters at once, so that they stay alike.
    let mut layers: Vec<(&str, &mut Vec<Shape>)> = made.iter_mut().map(|(master, shapes)| (*master, shapes)).collect();
    let done = outline_strokes(&mut layers, &mut CallBudget::new(), warnings);
    done.into_iter().collect::<std::result::Result<Vec<_>, _>>().ok()?;
    let mut out = source.clone();
    for (master, shapes) in made {
        let layer = out.layer_mut(master)?;
        // What the parts pass on goes with them.
        let passed = effective_anchors_with(font, Some(data), &source.name, master).map(|list| passed_anchors(list, layer)).unwrap_or_default();
        layer.shapes = shapes;
        layer.anchors.extend(passed);
    }
    Some(out)
}

/// Builds every planned glyph's layers. Plans whose new glyph is locked, and layers that cannot
/// be made, go to `skipped`.
fn build(font: &Font, data: &GlyphData, plans: &[Plan], masters: &[MasterCx], derived_name: &dyn Fn(&str) -> String, made: &mut Made) {
    let step = grid(font);
    let planned: HashSet<&str> = plans.iter().map(|pl| pl.name.as_str()).collect();
    // Two new glyphs may come from one source (`i.sc` and `dotlessi.sc` from `I`): components of the
    // source then point at the source's own derived glyph.
    let mut bases: HashMap<String, String> = HashMap::new();
    for pl in plans {
        if !bases.contains_key(&pl.source) || derived_name(&pl.source) == pl.name {
            bases.insert(pl.source.clone(), pl.name.clone());
        }
    }
    for plan in plans {
        let Some(source) = font.glyph(&plan.source) else {
            skip(&mut made.skipped, &plan.source, None, "the glyph is gone");
            continue;
        };
        let existing = font.glyph(&plan.name);
        if existing.is_some_and(|g| g.info.locked) {
            skip(&mut made.skipped, &plan.source, None, format!("the glyph `{}` is locked", plan.name));
            continue;
        }
        for layer in &source.layers {
            for c in layer.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c) } else { None }) {
                if bases.contains_key(&c.glyph) {
                    continue;
                }
                let candidate = derived_name(&c.glyph);
                if candidate != c.glyph && (font.glyph(&candidate).is_some() || planned.contains(candidate.as_str())) {
                    bases.insert(c.glyph.clone(), candidate);
                }
            }
        }
        let taken_apart = outlines_of_parts(font, data, source, &bases, &mut made.warnings);
        let mut layers = Vec::new();
        for m in masters {
            let Some(src) = taken_apart.as_ref().unwrap_or(source).layer(&m.id) else {
                skip(&mut made.skipped, &plan.source, Some(m.id.as_str()), "the glyph has no layer for this master");
                continue;
            };
            if too_large(font, source, &m.id) {
                skip(&mut made.skipped, &plan.source, Some(m.id.as_str()), "its outline with the components resolved is too large");
                continue;
            }
            match derive_layer(font, (source, src), m, &bases, step, &mut made.warnings) {
                Ok(l) => {
                    made.layers.insert((plan.name.clone(), m.id.clone()));
                    layers.push(l);
                }
                Err(reason) => skip(&mut made.skipped, &plan.source, Some(m.id.as_str()), reason),
            }
        }
        if layers.is_empty() {
            continue;
        }
        match existing {
            Some(_) => made.replaced.push((plan.name.clone(), layers)),
            None => {
                let mut g = Glyph::new(plan.name.as_str());
                for fm in font.masters.iter() {
                    match layers.iter().position(|l| l.id == fm.id) {
                        Some(i) => g.layers.push(layers.swap_remove(i)),
                        None => {
                            let width = source.layer(&fm.id).map_or(0.0, |l| l.width);
                            g.layers.push(Layer::new(fm.id.clone(), width));
                        }
                    }
                }
                made.new_glyphs.push(g);
            }
        }
    }
    drop_baseless(font, plans, &planned, made);
}

/// Takes out of `made` the glyphs with a component of a planned glyph that neither was made nor is in
/// the font, then those with a component of one of these, and lists them as skipped.
fn drop_baseless(font: &Font, plans: &[Plan], planned: &HashSet<&str>, made: &mut Made) {
    let layers = made.new_glyphs.iter().map(|g| (&g.name, &g.layers)).chain(made.replaced.iter().map(|(n, l)| (n, l)));
    let mut built: HashSet<String> = HashSet::new();
    let mut users: HashMap<String, Vec<String>> = HashMap::new();
    for (name, layers) in layers {
        built.insert(name.clone());
        for shape in layers.iter().flat_map(|l| &l.shapes) {
            if let Shape::Component(c) = shape
                && planned.contains(c.glyph.as_str())
                && font.glyph(&c.glyph).is_none()
            {
                users.entry(c.glyph.clone()).or_default().push(name.clone());
            }
        }
    }
    let mut missing: Vec<String> = users.keys().filter(|base| !built.contains(*base)).cloned().collect();
    missing.sort();
    let mut dropped: HashMap<String, String> = HashMap::new();
    while let Some(base) = missing.pop() {
        for user in users.remove(&base).unwrap_or_default() {
            if let std::collections::hash_map::Entry::Vacant(slot) = dropped.entry(user.clone()) {
                slot.insert(base.clone());
                // An existing glyph keeps the layers it has, so what refers to it still shows an outline.
                if font.glyph(&user).is_none() {
                    missing.push(user);
                }
            }
        }
    }
    if dropped.is_empty() {
        return;
    }
    made.new_glyphs.retain(|g| !dropped.contains_key(&g.name));
    made.replaced.retain(|(name, _)| !dropped.contains_key(name));
    for plan in plans {
        if let Some(base) = dropped.get(&plan.name) {
            skip(&mut made.skipped, &plan.source, None, format!("its component glyph `{base}` could not be made"));
        }
    }
}

// ── Composites on derived bases ─────────────────────────────────────────────────────────────────

/// One base of a composite whose glyph is a derived one.
struct Base {
    /// Its place among the layer's components.
    index: usize,
    /// Its advance box as the scaling alone leaves it.
    lo: f64,
    hi: f64,
    /// The advance of its derived glyph.
    width: f64,
    /// It is flipped horizontally, so its origin is at the right of the box.
    flipped: bool,
}

/// The advance width of the glyph `c` draws, on the layer it reads.
fn advance(font: &Font, c: &Component, master: &str) -> Option<f64> {
    let g = font.glyph(&c.glyph)?;
    c.pinned_layer(g).or_else(|| g.layer(master)).map(|l| l.width)
}

/// What [`settle_composites`] reads: the font before the run and with the new glyphs in it, and
/// the layers the run made.
struct Settle<'a> {
    before: &'a Font,
    after: &'a Font,
    data: &'a GlyphData,
    made: &'a HashSet<(String, String)>,
    step: f64,
}

impl Settle<'_> {
    /// The bases of `built` (made from `src`) that are derived glyphs, from left to right. A component
    /// that shares more than half of its box, or of the other's, with a base already found is an
    /// accent; letters are looked at first. None for a layer with more than [`MAX_BASES`].
    fn bases(&self, src: &Layer, built: &Layer, m: &MasterCx) -> Vec<Base> {
        let mut found: Vec<(bool, Base)> = Vec::new();
        for (index, (new, old)) in components(built).zip(components(src)).enumerate() {
            // A new glyph has an empty layer for a master that could not be made.
            let drawn = self.before.glyph(&new.glyph).is_some() || self.made.contains(&(new.glyph.clone(), m.id.clone()));
            if new.glyph == old.glyph || !drawn {
                continue;
            }
            let (Some(old_width), Some(new_width)) = (advance(self.before, old, &m.id), advance(self.after, new, &m.id)) else { continue };
            let [xx, yx, _, _, x, _] = (m.map() * old.affine()).as_coeffs();
            let end = x + xx * old_width;
            let [new_xx, ..] = new.affine().as_coeffs();
            let (lo, hi, width) = (x.min(end), x.max(end), new_xx.abs() * new_width);
            // A base turned on its side, or a mark without an advance, gives the layer no width.
            if yx.abs() > 1e-9 || hi <= lo || width <= 0.0 {
                continue;
            }
            let letter = code_point(self.before, self.data, &old.glyph).and_then(char::from_u32).is_some_and(char::is_alphabetic);
            found.push((letter, Base { index, lo, hi, width, flipped: xx < 0.0 }));
        }
        found.sort_by_key(|(letter, _)| !letter);
        let mut bases: Vec<Base> = Vec::new();
        for (_, b) in found {
            let over = |o: &Base| b.hi.min(o.hi) - b.lo.max(o.lo) > (b.hi - b.lo).min(o.hi - o.lo) / 2.0;
            if !bases.iter().any(over) {
                if bases.len() == MAX_BASES {
                    return Vec::new();
                }
                bases.push(b);
            }
        }
        bases.sort_by(|a, b| a.lo.total_cmp(&b.lo));
        bases
    }

    /// `built`, made from the layer `src` of `source`, with the width its derived bases give it and everything over them
    /// moved along; `None` when it has no such base.
    fn layer(&self, source: &Glyph, src: &Layer, built: &Layer, m: &MasterCx) -> Option<Layer> {
        let bases = self.bases(src, built, m);
        if bases.is_empty() {
            return None;
        }
        let (map, step) = (m.map(), self.step);
        let mut points: Vec<(f64, f64)> = Vec::with_capacity(bases.len() * 2);
        let mut origins: HashMap<usize, f64> = HashMap::new();
        let mut grown = 0.0;
        for b in &bases {
            let start = b.lo + grown;
            // A base that overlaps the one before it a little shares that one's end of the map.
            if points.last().is_none_or(|p| b.lo > p.0) {
                points.push((b.lo, start));
            }
            points.push((b.hi, start + b.width));
            origins.insert(b.index, if b.flipped { start + b.width } else { start });
            grown += b.width - (b.hi - b.lo);
        }
        // Accents of a slanted design stand to the right of the middle by their height. The source was drawn at the angle of
        // its script, which need not be the master's.
        let master = self.before.master(&m.id).ok();
        let angle = master.and_then(|master| shown_metrics::glyph_italic_angle(self.before, master, Some(source), Some(self.data)));
        let slant = angle.filter(|a| a.is_finite()).unwrap_or(0.0).to_radians().tan();
        let along = PositionMap::Columns { points, slope: 1.0, slant };

        let mut out = built.clone();
        out.width = snap(m.scale * src.width + grown, step);
        for (i, (new, old)) in components_mut(&mut out).zip(components(src)).enumerate() {
            let x = match origins.get(&i) {
                Some(x) => *x,
                None => {
                    let wanted = along.apply(middle(self.before, old, &m.id, map));
                    let [.., x, _] = new.affine().as_coeffs();
                    x + wanted.x - middle(self.after, new, &m.id, Affine::IDENTITY).x
                }
            };
            set_x(&mut new.transform, snap(x, step));
        }
        // The paths move as one, so counters stay in their contours.
        if let (Some(old), Some(new)) = (paths_middle(src), paths_middle(built)) {
            let by = snap(along.apply(map * old).x - new.x, step);
            for shape in &mut out.shapes {
                if let Shape::Path(path) = shape {
                    path.nodes.iter_mut().for_each(|n| n.x += by);
                }
            }
        }
        for (new, old) in out.anchors.iter_mut().zip(&src.anchors) {
            new.x = snap(along.apply(map * Point::new(old.x, old.y)).x, step);
        }
        Some(out)
    }
}

/// Gives the composites among the glyphs made (new name → source) the widths of their derived
/// bases, each after its bases. `before` is the font the glyphs were made from. Automatic alignment
/// runs after the command and has the last word on the components it places.
fn settle_composites(
    before: &Font,
    font: &mut Font,
    data: &GlyphData,
    sources: &HashMap<String, String>,
    made: &HashSet<(String, String)>,
    masters: &[MasterCx],
    warnings: &mut Vec<String>,
) -> Result<()> {
    let step = grid(font);
    let order: Vec<String> = ComponentIndex::new(font).dependency_order().iter().filter(|n| sources.contains_key(*n)).cloned().collect();
    for name in order {
        let Some(source) = sources.get(&name).and_then(|s| before.glyph(s)) else { continue };
        for m in masters.iter().filter(|m| made.contains(&(name.clone(), m.id.clone()))) {
            let settle = Settle { before, after: font, data, made, step };
            if font.glyph(&name).is_none_or(|g| too_large(font, g, &m.id)) {
                continue;
            }
            let layers = source.layer(&m.id).zip(font.glyph(&name).and_then(|g| g.layer(&m.id)));
            let Some(new) = layers.and_then(|(src, built)| settle.layer(source, src, built, m)) else { continue };
            if !fits(&new) {
                warnings.push(format!(
                    "layer `{}` of `{name}` keeps its scaled width: with its base's it would lie outside ±{MAX_COORDINATE} units",
                    m.id
                ));
                continue;
            }
            if let Some(layer) = font.glyph_mut(&name)?.layer_mut(&m.id) {
                *layer = new;
            }
        }
    }
    Ok(())
}

// ── Writing ─────────────────────────────────────────────────────────────────────────────────────

/// Writes the substitutions `lines` (tag, line) into the features; returns one report per tag.
fn write_features(font: &mut Font, data: &GlyphData, command: &str, lines: &[(String, String)], warnings: &mut Vec<String>) -> Result<Vec<Value>> {
    let mut tags: Vec<&str> = Vec::new();
    for (tag, _) in lines {
        if !tags.contains(&tag.as_str()) {
            tags.push(tag);
        }
    }
    let mut report = Vec::new();
    for tag in tags {
        let mut wanted: Vec<&str> = Vec::new();
        for (t, line) in lines {
            if t == tag && !wanted.contains(&line.as_str()) {
                wanted.push(line);
            }
        }
        let entries = &font.features.features;
        // An entry that is switched on comes first; one that is off takes the lines when there is no other.
        let find = |automatic: bool, disabled: bool| entries.iter().position(|e| e.name == tag && e.automatic == automatic && e.disabled == disabled);
        let on = find(true, false);
        let manual = find(false, false).or_else(|| if on.is_none() { find(false, true) } else { None });
        let automatic = on.or_else(|| find(true, true));
        let disabled = manual.or(automatic).and_then(|i| entries.get(i)).is_some_and(|e| e.disabled);
        let action = match (manual, automatic) {
            (Some(i), _) => {
                let code = entries.get(i).map(|e| e.code.clone()).unwrap_or_default();
                let have: HashSet<&str> = code.lines().map(str::trim).collect();
                let missing: Vec<&str> = wanted.iter().copied().filter(|l| !have.contains(l)).collect();
                if missing.is_empty() {
                    "unchanged"
                } else {
                    let mut code = code.trim_end().to_string();
                    for l in &missing {
                        if !code.is_empty() {
                            code.push('\n');
                        }
                        code.push_str(l);
                    }
                    code.push('\n');
                    if code.len() > MAX_ENTRY_BYTES {
                        return Err(EngineError::BadParams {
                            command: command.into(),
                            message: format!("the feature `{tag}` would hold more than {MAX_ENTRY_BYTES} bytes"),
                        });
                    }
                    if let Some(e) = Arc::make_mut(&mut font.features).features.get_mut(i) {
                        e.code = code;
                    }
                    "appended"
                }
            }
            (None, Some(i)) => {
                let updated = AutoContext::from_font(font, data, None)
                    .and_then(|cx| auto::update_entry(&font.features, EntryRef { kind: EntryKind::Feature, index: i }, &cx));
                match updated {
                    Ok(updated) => {
                        font.features = Arc::new(updated);
                        "automatic"
                    }
                    Err(e) => {
                        warnings.push(format!("the automatic feature `{tag}` was not regenerated, so it lacks the new substitutions: {e}"));
                        "notRegenerated"
                    }
                }
            }
            (None, None) => {
                let f = &font.features;
                if f.prefixes.len() + f.classes.len() + f.features.len() >= MAX_ENTRIES {
                    return Err(EngineError::BadParams {
                        command: command.into(),
                        message: format!("the font already has {MAX_ENTRIES} prefixes, classes and features"),
                    });
                }
                // A feature the generators write from the names stays theirs, so that Update keeps it complete.
                let own = AutoContext::from_font(font, data, None).and_then(|cx| auto::generated_code(&cx, EntryKind::Feature, tag));
                let own = own.ok().flatten().filter(|code| {
                    let have: HashSet<&str> = code.lines().collect();
                    wanted.iter().all(|line| have.contains(line))
                });
                let automatic = own.is_some();
                let mut code = own.unwrap_or_else(|| wanted.join("\n"));
                if !code.ends_with('\n') {
                    code.push('\n');
                }
                if code.len() > MAX_ENTRY_BYTES {
                    return Err(EngineError::BadParams {
                        command: command.into(),
                        message: format!("the feature `{tag}` would hold more than {MAX_ENTRY_BYTES} bytes"),
                    });
                }
                let features = &mut Arc::make_mut(&mut font.features).features;
                let at = if automatic { auto::place_of(features, EntryKind::Feature, tag).min(features.len()) } else { features.len() };
                features.insert(at, Snippet { name: tag.to_string(), code, automatic, ..Snippet::default() });
                "added"
            }
        };
        let mut entry = json!({"tag": tag, "action": action, "lines": wanted.len()});
        if disabled {
            warnings.push(format!("the feature `{tag}` is disabled, so its substitutions do nothing until it is enabled"));
            if let Some(entry) = entry.as_object_mut() {
                entry.insert("disabled".into(), json!(true));
            }
        }
        report.push(entry);
    }
    Ok(report)
}

/// Builds and writes the planned glyphs and their features as one edit.
fn run_plans(
    s: &mut Session,
    p: &Params,
    label: &str,
    plans: Vec<Plan>,
    masters: Vec<MasterCx>,
    derived_name: &dyn Fn(&str) -> String,
    mut made: Made,
) -> Result<Value> {
    let data = s.glyph_data()?;
    {
        let font = s.font()?;
        if font.glyphs.len().saturating_add(plans.len()) > MAX_GLYPHS {
            return Err(p.bad(glyphcraft_model::ModelError::TooManyGlyphs.to_string()));
        }
        build(font, &data, &plans, &masters, derived_name, &mut made);
    }
    let built: HashSet<String> = made.new_glyphs.iter().map(|g| g.name.clone()).chain(made.replaced.iter().map(|(n, _)| n.clone())).collect();
    let lines: Vec<(String, String)> = plans.iter().filter(|pl| built.contains(&pl.name)).flat_map(|pl| pl.lines.iter().cloned()).collect();
    let created: Vec<String> = made.new_glyphs.iter().map(|g| g.name.clone()).collect();
    let replaced: Vec<String> = made.replaced.iter().map(|(n, _)| n.clone()).collect();
    let glyphs: Vec<&String> = plans.iter().map(|pl| &pl.name).filter(|n| built.contains(*n)).collect();
    let sources: HashMap<String, String> =
        plans.iter().filter(|pl| built.contains(&pl.name)).map(|pl| (pl.name.clone(), pl.source.clone())).collect();
    let Made { new_glyphs, replaced: new_layers, layers: made_layers, skipped, mut warnings, groups_suffix } = made;
    let before = Arc::clone(&s.doc()?.font);
    let features = s.edit(label, |font| {
        insert_by_sort_key(font, &data, new_glyphs)?;
        for (name, layers) in new_layers {
            let mut g = font.glyph_mut(&name)?;
            for new in layers {
                match g.layers.iter_mut().find(|l| l.id == new.id) {
                    Some(old) => {
                        old.width = new.width;
                        old.shapes = new.shapes;
                        old.anchors = new.anchors;
                    }
                    None => g.layers.push(new),
                }
            }
        }
        settle_composites(&before, font, &data, &sources, &made_layers, &masters, &mut warnings)?;
        if let Some(suffix) = &groups_suffix {
            name_groups(font, &created, &sources, suffix)?;
        }
        crate::base_groups::join(font, &data, &created)?;
        write_features(font, &data, p.command(), &lines, &mut warnings)
    })?;
    Ok(json!({
        "glyphs": glyphs,
        "created": created,
        "replaced": replaced,
        "skipped": skipped,
        "features": features,
        "warnings": warnings,
    }))
}

// ── glyph.addSmallCaps ──────────────────────────────────────────────────────────────────────────

fn add_small_caps(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.addSmallCaps", v)?;
    let petite = p.bool_or("petite", false)?;
    let symbols = p.bool_or("includeSymbols", false)?;
    let suffix = suffix(&p, p.opt_str("suffix")?.unwrap_or(if petite { ".pc" } else { ".sc" }))?;
    let height = asked_height(&p)?;
    let (ratio_h, ratio_v) = stem_scale(&p)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let chosen = p.opt_glyphs("glyphs", font)?;
    let quiet = chosen.is_none();
    let names: Vec<String> = chosen.unwrap_or_else(|| font.glyphs.iter().filter(|g| !g.unicodes.is_empty()).map(|g| g.name.clone()).collect());
    let tags = if petite { ("pcap", "c2pc") } else { ("smcp", "c2sc") };
    let rules = SmallCaps { font, data: &data, cps: by_code_point(font), suffix, symbols, tags };

    let mut made = Made { groups_suffix: Some(rules.suffix.clone()), ..Made::default() };
    let mut plans: Vec<Plan> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for name in &names {
        let plan = rules.plan(name).and_then(|pl| name_problem(&pl.name).map_or(Ok(pl), Err));
        match plan {
            Ok(pl) => match index.get(&pl.name).and_then(|&i| plans.get_mut(i)) {
                Some(same) => {
                    for line in pl.lines {
                        if !same.lines.contains(&line) {
                            same.lines.push(line);
                        }
                    }
                }
                None => {
                    index.insert(pl.name.clone(), plans.len());
                    plans.push(pl);
                }
            },
            Err(reason) if !quiet => skip(&mut made.skipped, name, None, reason),
            Err(_) => {}
        }
    }

    let mut masters_cx = Vec::new();
    for m in masters(&p, font)? {
        let metrics = master_metrics(font, m);
        if !(metrics.cap_height.is_finite() && metrics.cap_height > 0.0) {
            return Err(p.bad(format!("master `{}` has no cap height above 0 to scale from", m.id)));
        }
        let heights: Vec<f64> = vec![0.0, metrics.x_height, metrics.cap_height];
        let pairs: Vec<(String, String)> = ('A'..='Z')
            .filter_map(|c| rules.cps.get(&u32::from(c)).cloned().zip(rules.cps.get(&u32::from(c.to_ascii_lowercase()))))
            .map(|(capital, letter)| (capital, format!("{letter}{}", rules.suffix)))
            .filter(|(_, small)| !index.contains_key(small))
            .collect();
        let own = own_forms(font, &pairs, &m.id, Some(metrics.cap_height), &heights);
        let target = height.or_else(|| param_number(font, m, "smallCapHeight")).or(own.height).unwrap_or(metrics.x_height);
        if !(target.is_finite() && target > 0.0) {
            return Err(p.bad(format!("master `{}`: the small-cap height {target} is not above 0", m.id)));
        }
        let scale = factor(&p, "height ÷ cap height", target / metrics.cap_height)?;
        let at = (m.id.as_str(), heights.as_slice());
        let ratio = |capitals: &[char], letters: &[char], of: fn(&Measured) -> Option<f64>| {
            let (capital, letter) = (measured(font, &rules.cps, at, capitals, of)?, measured(font, &rules.cps, at, letters, of)?);
            (capital > 0.0).then_some(letter / capital)
        };
        let upright = ratio_v.or(own.upright).or_else(|| ratio(&['H', 'I'], &['n', 'l'], |s| s.upright));
        if upright.is_none() {
            made.warnings.push(format!("master `{}`: no stems of H and n to compare; the strokes of the small caps are scaled with them", m.id));
        }
        let v = upright.unwrap_or(scale);
        let level = ratio_h.or(own.level);
        // One share asked for counts for both.
        // The bowl of a letter without a bar, such as an italic e, is thicker or thinner than its bars would be.
        let level = level.or_else(|| if ratio_v.is_some() { None } else { ratio(&['H', 'E'], &['e', 'z', 't', 'f'], |s| s.bar) });
        let h = level.unwrap_or(v);
        let serif = own.serif.or_else(|| {
            let of = |letters: &[char]| measured(font, &rules.cps, at, letters, |s| s.serif);
            let ((length, thick), (small_length, small_thick)) = (of(&['H', 'I'])?, of(&['n', 'i', 'l'])?);
            (length > 0.0 && thick > 0.0).then_some((small_length / length, small_thick / thick))
        });
        // As much wider as an H whose stems are thickened between counters that are scaled.
        let across = own.across.or_else(|| {
            let stem = measured(font, &rules.cps, at, &['H', 'I'], |s| s.upright)?;
            let width = ['H', 'I'].iter().find_map(|c| font.outline(rules.cps.get(&u32::from(*c))?, &m.id).ok()).map(|o| o.bounding_box().width())?;
            (width > 0.0).then(|| scale + (v - scale) * stem / width)
        });
        let across = factor(&p, "width ÷ the capital's", across.unwrap_or(scale))?;
        let (serif_length, serif_thickness) = serif.unwrap_or((across, h));
        let shares = Shares { upright: v, level: h, serif_length, serif_thickness };
        masters_cx.push(MasterCx { id: m.id.clone(), scale, shift: 0.0, across, shares, heights, stem: stem_width::of_master(font, m) });
    }
    // Owned copies: the closure outlives the borrow of the font.
    let cps = rules.cps.clone();
    let suffix = rules.suffix.clone();
    let cp_of: HashMap<String, u32> = font.glyphs.iter().filter_map(|g| g.unicodes.first().map(|&u| (g.name.clone(), u))).collect();
    let data = Arc::clone(&data);
    let derived_name = move |base: &str| match cp_of.get(base).copied() {
        Some(cp) => match char::from_u32(cp).and_then(case_pair) {
            Some((_, lower)) => format!("{}{suffix}", cps.get(&u32::from(lower)).cloned().unwrap_or_else(|| data.nice_name(u32::from(lower)))),
            None => format!("{base}{suffix}"),
        },
        None => format!("{base}{suffix}"),
    };
    run_plans(s, &p, if petite { "Add Petite Caps" } else { "Add Small Caps" }, plans, masters_cx, &derived_name, made)
}

// ── glyph.addSubSuperscripts ────────────────────────────────────────────────────────────────────

/// How high the figures stand on `master`: the top of one, else of seven, which are flat where
/// round figures overshoot. Those the copies are made from come first, then the same variant of
/// them as another figure's (`one.lf` beside `six.lf`), then the font's own. Without any, the cap
/// height.
fn figure_height(font: &Font, cps: &HashMap<u32, String>, plans: &[Plan], master: &Master) -> Option<f64> {
    let flat: Vec<&str> = ['1', '7'].iter().filter_map(|c| cps.get(&u32::from(*c))).map(String::as_str).collect();
    let sources = || plans.iter().map(|pl| pl.source.as_str());
    let plain = sources().filter(|s| flat.contains(s));
    let variants = sources().filter(|s| s.split_once('.').is_some_and(|(base, _)| flat.contains(&base)));
    let beside: Vec<String> =
        sources().filter_map(|s| s.split_once('.')).flat_map(|(_, end)| flat.iter().map(move |f| format!("{f}.{end}"))).collect();
    plain
        .chain(variants)
        .chain(beside.iter().map(String::as_str))
        .chain(flat.iter().copied())
        .filter_map(|name| font.outline(name, &master.id).ok())
        .filter(|outline| !outline.elements().is_empty())
        .map(|outline| outline.bounding_box().y1)
        .chain(font.metric(master, metric::CAP_HEIGHT).map(|m| m.pos))
        .find(|top| top.is_finite() && *top > 0.0)
}

/// The features of small figures whose forms those of `tag` are like when the font has none for `tag`, the nearest first.
fn alike(tag: &str) -> &'static [&'static str] {
    match tag {
        "numr" => &["dnom", "sups", "subs", "sinf"],
        "dnom" => &["numr", "sinf", "subs", "sups"],
        "sinf" => &["subs", "dnom", "numr", "sups"],
        _ => &[],
    }
}

/// The style of the figures the copies are made from, as the ending of their names: `.lf` for one.lf, nothing for one.
fn figure_style(plans: &[Plan]) -> &str {
    let mut styles = plans.iter().map(|pl| pl.source.find('.').and_then(|at| pl.source.get(at..)).unwrap_or_default());
    let first = styles.next().unwrap_or_default();
    if styles.any(str::is_empty) { "" } else { first }
}

/// The figures of the font and their small forms for the feature `tag`, and whether those are of the `style` of figures wanted:
/// then they show the place too. A small form has one of `endings`, or is the glyph of the small figure's character. Those named
/// after a figure of the style come first, then those of the plain figures. The lining figure stands in for one that is unlike
/// its small form. Letters count where no figure has one. Forms that are `planned`, or built of those, are made anew and left out.
fn small_forms(
    font: &Font,
    cps: &HashMap<u32, String>,
    master: &str,
    tag: &str,
    (endings, style): (&[&str], &str),
    planned: &HashSet<&str>,
) -> (Vec<(String, String)>, bool) {
    let stays = |name: &String| {
        let Some(layer) = font.glyph(name).and_then(|g| g.layer(master)) else { return false };
        !planned.contains(name.as_str()) && !components(layer).any(|c| planned.contains(c.glyph.as_str())) && drawn_box(font, name, master).is_some()
    };
    let form = |c: char| {
        let large = cps.get(&u32::from(c))?;
        let styled = format!("{large}{style}");
        let own = match (tag, c.to_digit(10)) {
            ("sups", Some(n)) => SUPERIORS.get(n as usize).copied(),
            ("subs" | "sinf", Some(n)) => Some(INFERIOR_ZERO + n),
            _ => None,
        };
        if !style.is_empty()
            && let Some(small) = endings.iter().map(|ending| format!("{styled}{ending}")).find(stays)
        {
            return Some((styled, small, true));
        }
        let named = endings.iter().map(|ending| format!("{large}{ending}"));
        let small = named.chain(own.and_then(|own| cps.get(&own)).cloned()).find(stays)?;
        let proportions = |name: &str| drawn_box(font, name, master).filter(|b| b.width() > 0.0 && b.height() > 0.0).map(|b| b.width() / b.height());
        let wanted = proportions(&small)?;
        let is_like = |name: &String| proportions(name).is_some_and(|found| (found / wanted).max(wanted / found) <= MAX_UNLIKE);
        let found = [styled.clone(), large.clone(), format!("{large}.lf")].into_iter().find(is_like)?;
        let same = style.is_empty() || found == styled;
        Some((found, small, same))
    };
    let mut found: Vec<(String, String, bool)> = ('0'..='9').filter_map(form).collect();
    if found.is_empty() {
        found = ('A'..='Z').chain('a'..='z').filter_map(form).collect();
    }
    let same = found.iter().any(|f| f.2);
    (found.into_iter().filter(|f| f.2 == same).map(|(large, small, _)| (large, small)).collect(), same)
}

fn add_sub_superscripts(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.addSubSuperscripts", v)?;
    let suffix = suffix(&p, p.str("suffix")?)?;
    let tag = p.str("feature")?;
    if !(tag.len() == 4 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
        return Err(p.bad(format!("`feature` must be four letters, digits or underscores, got `{tag}`")));
    }
    let asked = p.opt_f64("scale")?.map(|scale| factor(&p, "scale", scale)).transpose()?;
    let height = asked_height(&p)?;
    let (ratio_h, ratio_v) = stem_scale(&p)?;
    let font = s.font()?;
    let em = f64::from(font.units_per_em) / 1000.0;
    let given = match p.opt_f64("shiftY")? {
        Some(y) if !in_range(y) => return Err(p.bad(format!("`shiftY` must be within ±{MAX_COORDINATE}, got {y}"))),
        y => y,
    };
    let standard = match tag {
        "subs" | "sinf" => DEFAULT_DROP * em,
        "dnom" => 0.0,
        _ => DEFAULT_RAISE * em,
    };
    let cps = by_code_point(font);
    let names: Vec<String> = match p.opt_glyphs("glyphs", font)? {
        Some(n) => n,
        None => {
            let figures: Vec<String> = ('0'..='9').filter_map(|c| cps.get(&u32::from(c)).cloned()).collect();
            if figures.is_empty() {
                return Err(p.bad("the font has no figures zero to nine: give `glyphs`"));
            }
            figures
        }
    };

    let mut made = Made::default();
    let mut plans = Vec::new();
    for name in &names {
        if name.ends_with(suffix.as_str()) {
            skip(&mut made.skipped, name, None, format!("the name already ends in `{suffix}`"));
            continue;
        }
        let derived = format!("{name}{suffix}");
        if let Some(reason) = name_problem(&derived) {
            skip(&mut made.skipped, name, None, reason);
            continue;
        }
        let lines = vec![(tag.to_string(), format!("sub {name} by {derived};"))];
        plans.push(Plan { name: derived, source: name.clone(), lines });
    }

    let planned: HashSet<&str> = plans.iter().map(|pl| pl.name.as_str()).collect();
    let tagged = format!(".{tag}");
    let style = figure_style(&plans);
    let mut masters_cx = Vec::new();
    for m in masters(&p, font)? {
        let metrics = master_metrics(font, m);
        let figures = figure_height(font, &cps, &plans, m);
        let heights: Vec<f64> = [0.0, metrics.x_height, metrics.cap_height].into_iter().chain(figures).filter(|h| h.is_finite()).collect();
        let forms = |tag: &str, endings: &[&str]| {
            let (pairs, same) = small_forms(font, &cps, &m.id, tag, (endings, style), &planned);
            let mut own = Some(own_forms(font, &pairs, &m.id, None, &heights)).filter(|own| own.tall.is_some())?;
            if !same {
                own.feet.clear();
            }
            Some(own)
        };
        let own = forms(tag, &[suffix.as_str(), tagged.as_str()])
            // Those of another feature have the size and the strokes, and a place of their own.
            .or_else(|| {
                let other = alike(tag).iter().find_map(|tag| forms(tag, &[format!(".{tag}").as_str()]))?;
                Some(Own { feet: Vec::new(), ..other })
            })
            .unwrap_or_default();

        let wanted = match height {
            Some(height) => {
                let of = figures.ok_or_else(|| p.bad(format!("master `{}` has no figures and no cap height to compare `height` with", m.id)))?;
                Some(factor(&p, "height ÷ the figures' height", height / of)?)
            }
            None => asked,
        };
        let scale = factor(&p, "height ÷ the figure's", wanted.or(own.tall).unwrap_or(SMALL_HEIGHT))?;
        let across = factor(&p, "width ÷ the figure's", asked.or(own.across).unwrap_or(scale * SMALL_WIDTH / SMALL_HEIGHT))?;
        let stem = measured(font, &cps, (&m.id, &heights), &['1', 'H', 'I', 'n', 'l'], |s| s.upright);
        let heavy = (stem.map_or(USUAL_STEM, |stem| stem / (em * 1000.0)) / HEAVY_STEM).min(1.0);
        let usual = |(light, full): (f64, f64)| light + (full - light) * heavy;
        let upright = ratio_v.or(own.upright).unwrap_or(usual(SMALL_UPRIGHT));
        // One share asked for counts for both.
        let level = ratio_h.or(ratio_v).or(own.level).unwrap_or(usual(SMALL_LEVEL));
        let (serif_length, serif_thickness) = own.serif.unwrap_or((across, level));
        // One raise for every numerator of a master: by each figure's own height, old-style ones
        // would stand at different heights.
        let hung = figures.filter(|_| tag == "numr").map(|height| height * (1.0 - scale));
        let shift = given.or_else(|| own.shift(scale)).or(hung).unwrap_or(standard);
        let shares = Shares { upright, level, serif_length, serif_thickness };
        masters_cx.push(MasterCx { id: m.id.clone(), scale, shift, across, shares, heights, stem: stem_width::of_master(font, m) });
    }
    let derived_name = |base: &str| format!("{base}{suffix}");
    run_plans(s, &p, "Add Subscripts / Superscripts", plans, masters_cx, &derived_name, made)
}
