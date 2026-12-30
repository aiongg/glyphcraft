//! Composition (M6.3): the components a glyph name is built from, and a new composite glyph.
//!
//! Rows: `components.autoComposeOnAddGlyph`, `components.autoComposeNeedsAllParts`,
//! `components.preferMarkWithSameSuffix`, `components.preferCaseMarksForUppercase`,
//! `components.preferNarrowMarksForIJ`, `components.ijBuiltFromDotless`.
//!
//! Contract:
//! - [`components_for`] maps a name to its parts: the glyph database's decomposition (a custom
//!   glyph data file first, then the Unicode canonical decomposition,
//!   [`glyphcraft_glyphdata::GlyphData::canonical_decomposition`]) turned into glyph names, the
//!   name's suffix carried to the parts, the preferred-mark rules, and our own tables for what
//!   Unicode does not decompose (i, j, the Arabic letters with dots, ligatures by name parts).
//! - All or nothing: when a part is missing from the font the result is
//!   [`ComponentsError::MissingParts`] naming every missing part, and nothing is built.
//!   `Ok(None)` means no rule decomposes the name.
//! - [`twin_of`] names the letter of the same shape in another script, for a letter without parts.
//! - [`composite_glyph`] builds the glyph: one master layer per master holding the parts as
//!   components, aligned ([`crate::align`]). It does not add the glyph to the font.
//!
//! The rules, in the order they apply (`docs/spec/09-reusing-shapes.md` § 2.1):
//! 1. A custom glyph data record for the exact name with a `decompose` list is taken as written.
//! 2. The name splits into base and suffix (`agrave.sc` → `agrave`, `sc`). A custom record for
//!    the base, then our table (i and j), then the base's Unicode canonical decomposition, then
//!    our list of Arabic letters with dots ([`crate::dotted`]: the letter without dots differs by the form the suffix names),
//!    then the base's ligature parts (`f_f_l` → f, f, l) give the parts without the suffix. A letter and marks among
//!    those (`i_verticallineabovecomb`) are a decomposition for the rules below.
//! 3. The Unicode decomposition is expanded fully (U+01FA → A, ringcomb, acutecomb), except that
//!    a letter with a horn (U+01A0 Ohorn) stays whole when the font has it.
//! 4. Our exceptions: a name with `commaaccent` takes commaaccentcomb where Unicode has the
//!    cedilla, gcommaaccent takes commaturnedabovecomb, and dcaron, lcaron, Lcaron and tcaron
//!    prefer caroncomb.alt. The yeh with hamza (U+0626) takes the yeh without dots, as it is written:
//!    behDotless where another letter follows, alefMaksura elsewhere. Of all letters Unicode builds
//!    on a dotted one it is the only one that loses the dots, i and j aside.
//! 5. i and j followed by a mark above (combining class 230) become idotless and jdotless.
//! 6. Each part is resolved against the font (`part_in`): by its character, then by its usual
//!    names, so a font that calls U+0307 `uni0307` gives that glyph for dotaccentcomb and
//!    `uni0307.case` for dotaccentcomb.case. A name a person wrote (a glyph data file, a ligature's
//!    name, a recipe) is that glyph when the font has it. A base of a decomposition takes the suffix
//!    (`agrave.sc` needs `a.sc`); a part of a ligature takes it when the font has that glyph, and so does the base of a
//!    letter that stands alone (`beh-ar.isol`). A
//!    mark tries, in order: the suffixed mark, the `.case` mark for an uppercase composite, the
//!    `.i` and `.narrow` marks on a dotless i or j, the plain mark. A form that is not drawn yet is passed over for one
//!    that comes after it ([`crate::forms`]). Two marks in a row become their mark ligature
//!    (`circumflexcomb_gravecomb`) when the font has it drawn.
//!
//! Circled numbers and ready fractions are built from the figures instead (`figures.rs`); of the rules above only the
//! first, a glyph data file's parts, goes before that.

use std::collections::HashSet;

use glyphcraft_glyphdata::{Case, Category, Direction, GlyphData, MAX_DECOMPOSITION_DEPTH, code_point_name};
use glyphcraft_model::{Component, Font, Glyph, Layer, MAX_NAME_LEN, Shape, glyph_props};

use crate::{ComponentsError, MAX_COMPONENT_DEPTH, MAX_RECIPE_PARTS, align, dotted, figures, first_places, forms};

/// The combining class of the horn (U+031B): a letter that carries it stays a base.
const CCC_ATTACHED_ABOVE_RIGHT: u8 = 216;
/// The combining class of marks above, which take the dot off i and j.
const CCC_ABOVE: u8 = 230;

/// The yeh with hamza above, which has no dots though Unicode builds it on the yeh that has them.
const YEH_HAMZA: u32 = 0x0626;

/// The ending of the form an Arabic letter has when it stands alone, which is also that of the plain letter.
const ALONE: &str = "isol";

/// Letters of several scripts that have the same shape in nearly every design, the one the others are made from first.
/// Pairs that are often drawn apart (K and К, v and ν, u and υ) are not here.
const TWINS: &[&str] = &[
    "AΑА", "BΒВ", "CϹС", "EΕЕ", "HΗН", "IΙІӀ", "JЈ", "KΚ", "MΜМ", "NΝ", "OΟО", "PΡР", "QԚ", "SЅ", "TΤТ", "WԜ", "XΧХ", "YΥ", "ZΖ", "aа", "cϲс", "eе",
    "hһ", "iі", "jј", "oοо", "pр", "qԛ", "sѕ", "wԝ", "xх", "yу", "ƏӘ", "əә", "ÆӔ", "æӕ", "ΓГ", "ΠП", "μµ",
];

/// Where a part list came from; the suffix and mark-ligature rules differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A database or Unicode decomposition: one base, then marks.
    Decomposition,
    /// A ligature by its name parts: every part a base unless it is a mark.
    Ligature,
}

/// One component before it is resolved against the font: the names it may take, most preferred
/// first, without the composite's suffix.
#[derive(Clone, Debug)]
struct Slot {
    names: Vec<String>,
    mark: bool,
    /// A person wrote the names (a glyph data file, a ligature's name).
    written: bool,
    /// The one of `names` that a font without any of them lacks, where that is said.
    asked: Option<String>,
}

/// The glyph names `name` is composed of, base first; see the module doc.
pub fn components_for(font: &Font, data: &GlyphData, name: &str) -> Result<Option<Vec<String>>, ComponentsError> {
    parts_of(font, data, name, false)
}

/// The parts of `name` whether or not `font` has them: [`components_for`]'s choice where the font
/// has a part, the part's default name where it does not.
pub fn composition_of(font: &Font, data: &GlyphData, name: &str) -> Result<Option<Vec<String>>, ComponentsError> {
    parts_of(font, data, name, true)
}

/// The glyph of `font` that has the shape of `name` in another script: Latin o for the Cyrillic and the Greek o. For
/// a name with a suffix it is the one with the same suffix. Only a drawn glyph that is not itself made of `name` counts,
/// and one the letter is the model of only while `name` has nothing drawn.
pub fn twin_of(font: &Font, data: &GlyphData, name: &str) -> Option<String> {
    let (base, suffix) = data.split_suffix(name);
    let own: Vec<u32> = if suffix.is_none() { font.glyph(name).map(|g| g.unicodes.clone()).unwrap_or_default() } else { Vec::new() };
    let code = own.first().copied().or_else(|| data.lookup(base, &own).unicode.map(|u| u.value)).and_then(char::from_u32)?;
    let twins = TWINS.iter().find(|twins| twins.contains(code))?;
    let at = twins.chars().position(|c| c == code)?;
    let drawn = |g: &Glyph| g.layers.iter().any(|l| l.is_master_layer() && !l.shapes.is_empty());
    let begun = font.glyph(name).is_some_and(|g| drawn(g));
    twins.chars().enumerate().filter(|(i, _)| *i < at || (*i > at && !begun)).find_map(|(_, c)| {
        let glyph = font.glyphs.find_by_code(u32::from(c), |_| true)?;
        let twin = suffixed(&glyph.name, suffix);
        let fits = font.glyph(&twin).is_some_and(|g| drawn(g)) && path_to(font, &twin, name).is_none();
        fits.then_some(twin)
    })
}

fn parts_of(font: &Font, data: &GlyphData, name: &str, lenient: bool) -> Result<Option<Vec<String>>, ComponentsError> {
    if name.is_empty() {
        return Ok(None);
    }
    check_name(name)?;
    if let Some(parts) = custom_decomposition(data, name)? {
        let parts: Vec<String> = parts.into_iter().map(|p| written_part_in(font, data, &p, name).unwrap_or(p)).collect();
        let missing: Vec<String> = dedup(parts.iter().filter(|p| font.glyph(p).is_none()).cloned().collect());
        if !lenient && !missing.is_empty() {
            return Err(ComponentsError::MissingParts { glyph: name.to_string(), missing });
        }
        return refuse_self(name, parts).map(Some);
    }
    // Before the ligature parts: `one_zero.circled` is the number 10 in one circle.
    if let Some((built, base, suffix)) = figures::stands_for(font, data, name)
        && (suffix.is_none() || custom_decomposition(data, base)?.is_none())
    {
        return figures::parts(font, data, name, suffix, built, lenient).map(Some);
    }
    let (base, suffix) = data.split_suffix(name);
    let Some((kind, slots)) = raw_slots(font, data, name, base, suffix)? else {
        return Ok(None);
    };
    resolve(font, data, name, base, suffix, kind, slots, lenient).map(Some)
}

/// A new glyph `name` holding `parts` as components on a master layer of every master, aligned. A mark that meets no
/// anchor stands where another letter of the same parts has it ([`crate::first_places`]).
/// Every part must exist in `font` ([`ComponentsError::MissingParts`] otherwise); the code
/// points come from the glyph database.
///
/// When `font` already has a glyph called `name`, the result is that glyph with its master
/// layers' shapes replaced; its anchors, other layers and metadata stay (Create Composite).
pub fn composite_glyph(font: &Font, data: &GlyphData, name: &str, parts: &[String]) -> Result<Glyph, ComponentsError> {
    composite_glyph_among(&first_places::Pairs::of(font), data, name, parts)
}

/// [`composite_glyph`] in the font of `pairs`, for a command that builds many letters.
pub fn composite_glyph_among(pairs: &first_places::Pairs, data: &GlyphData, name: &str, parts: &[String]) -> Result<Glyph, ComponentsError> {
    let font = pairs.font;
    check_name(name)?;
    if parts.is_empty() {
        return Err(ComponentsError::BadRecipe(format!("`{name}` needs at least one component")));
    }
    if parts.len() > MAX_RECIPE_PARTS {
        return Err(ComponentsError::LimitExceeded { what: "components in one composite", limit: MAX_RECIPE_PARTS });
    }
    let missing = dedup(parts.iter().filter(|p| font.glyph(p).is_none()).cloned().collect());
    if !missing.is_empty() {
        return Err(ComponentsError::MissingParts { glyph: name.to_string(), missing });
    }
    for part in parts {
        if let Some(path) = path_to(font, part, name) {
            let mut cycle = vec![name.to_string()];
            cycle.extend(path);
            return Err(ComponentsError::Cycle(cycle));
        }
    }
    let marks: Vec<bool> = parts.iter().enumerate().map(|(i, p)| i > 0 && is_mark(font, data, p)).collect();
    let mut glyph = match font.glyph(name) {
        Some(existing) => (**existing).clone(),
        None => {
            let mut g = Glyph::new(name);
            let (_, suffix) = data.split_suffix(name);
            if suffix.is_none()
                && let Some(cp) = data.lookup(name, &[]).unicode.map(|u| u.value)
                && !font.glyphs.as_arcs().iter().any(|other| other.unicodes.contains(&cp))
            {
                g.unicodes = vec![cp];
            }
            g
        }
    };
    take_class(font, data, &mut glyph, parts);
    if figures::in_a_circle(font, data, name, parts) {
        return figures::circle_around(font, glyph, parts);
    }
    for master in font.masters.iter() {
        // Bases side by side, each mark over the base before it; alignment then places them.
        let mut shapes = Vec::with_capacity(parts.len());
        let (mut advance, mut base_x) = (0.0_f64, 0.0_f64);
        for (part, mark) in parts.iter().zip(&marks) {
            if *mark {
                shapes.push(Shape::Component(Component::new(part.as_str(), base_x, 0.0)));
            } else {
                base_x = advance;
                shapes.push(Shape::Component(Component::new(part.as_str(), base_x, 0.0)));
                let width = font.glyph(part).and_then(|g| g.layer(&master.id)).map_or(0.0, |l| l.width);
                if width.is_finite() {
                    advance += width;
                }
            }
        }
        match glyph.layer_mut(&master.id) {
            Some(layer) => {
                layer.shapes = shapes;
                layer.width = advance;
            }
            None => {
                let mut layer = Layer::new(master.id.as_str(), advance);
                layer.shapes = shapes;
                glyph.layers.push(layer);
            }
        }
    }
    first_places::as_in_other_letters(pairs, data, align_new_glyph(font, data, glyph)?, parts, &marks)
}

/// `glyph` with its master layers aligned in a copy of `font` that holds it.
fn align_new_glyph(font: &Font, data: &GlyphData, glyph: Glyph) -> Result<Glyph, ComponentsError> {
    let name = glyph.name.clone();
    let mut scratch = font.clone();
    if scratch.glyphs.get(&name).is_some() {
        if let Some(mut slot) = scratch.glyphs.get_mut(&name) {
            *slot = glyph;
        }
    } else {
        scratch.glyphs.push(glyph);
    }
    let mut aligned: Vec<Layer> = Vec::new();
    for master in font.masters.iter() {
        if let Some(layer) = align::align_layer(&scratch, data, &name, &master.id)? {
            aligned.push(layer);
        }
    }
    let mut out = scratch.glyphs.get(&name).map(|g| (**g).clone()).ok_or_else(|| ComponentsError::MissingGlyph(name.clone()))?;
    for layer in aligned {
        if let Some(slot) = out.layers.iter_mut().find(|l| l.id == layer.id) {
            *slot = layer;
        }
    }
    Ok(out)
}

/// The chain of glyphs from `from` to a component that names `target`, following components on
/// every layer; `None` when there is none. Visits each glyph once, at most
/// [`MAX_COMPONENT_DEPTH`] deep.
pub fn path_to(font: &Font, from: &str, target: &str) -> Option<Vec<String>> {
    fn walk(font: &Font, at: &str, target: &str, depth: usize, seen: &mut HashSet<String>, path: &mut Vec<String>) -> bool {
        if depth > MAX_COMPONENT_DEPTH || !seen.insert(at.to_string()) {
            return false;
        }
        path.push(at.to_string());
        if at == target {
            return true;
        }
        if let Some(g) = font.glyph(at) {
            for layer in &g.layers {
                for shape in &layer.shapes {
                    if let Shape::Component(c) = shape
                        && walk(font, &c.glyph, target, depth + 1, seen, path)
                    {
                        return true;
                    }
                }
            }
        }
        path.pop();
        false
    }
    let mut path = Vec::new();
    walk(font, from, target, 0, &mut HashSet::new(), &mut path).then_some(path)
}

fn check_name(name: &str) -> Result<(), ComponentsError> {
    if name.len() > MAX_NAME_LEN {
        return Err(ComponentsError::LimitExceeded { what: "bytes in a glyph name", limit: MAX_NAME_LEN });
    }
    Ok(())
}

fn refuse_self(name: &str, parts: Vec<String>) -> Result<Vec<String>, ComponentsError> {
    if parts.iter().any(|p| p == name) {
        return Err(ComponentsError::Cycle(vec![name.to_string(), name.to_string()]));
    }
    Ok(parts)
}

fn dedup(names: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    names.into_iter().filter(|n| seen.insert(n.clone())).collect()
}

/// The `decompose` list of a custom glyph data record named `name`, when it has a non-empty one.
fn custom_decomposition(data: &GlyphData, name: &str) -> Result<Option<Vec<String>>, ComponentsError> {
    let Some(list) = data.record(name).and_then(|r| r.decompose) else {
        return Ok(None);
    };
    let mut parts = Vec::new();
    for part in list.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if parts.len() == MAX_RECIPE_PARTS {
            return Err(ComponentsError::LimitExceeded { what: "components in one composite", limit: MAX_RECIPE_PARTS });
        }
        check_name(part)?;
        parts.push(part.to_string());
    }
    Ok((!parts.is_empty()).then_some(parts))
}

/// `name` with `.suffix` appended, or `name` itself.
pub(crate) fn suffixed(name: &str, suffix: Option<&str>) -> String {
    match suffix {
        Some(s) => format!("{name}.{s}"),
        None => name.to_string(),
    }
}

/// Gives `glyph`, built of `parts` of `font`, the category, subcategory, script, case and direction of its base: the first
/// part that is no mark, or the first of marks alone. Only a glyph whose category nobody knows gets them, and what it
/// stores stays. A helper glyph (`_…`) has none by its name.
pub fn take_class(font: &Font, data: &GlyphData, glyph: &mut Glyph, parts: &[String]) {
    if glyph.name.starts_with('_') {
        return;
    }
    let own = glyph_props(glyph, data, false);
    if own.category.value.is_some() {
        return;
    }
    let base = parts.iter().find(|part| !is_mark(font, data, part)).or(parts.first());
    let Some(base) = base.and_then(|part| font.glyph(part)) else { return };
    let from = glyph_props(base, data, false);
    if from.category.value.is_none() {
        return;
    }
    let ltr = |direction: &Option<String>| direction.as_deref() == Some(Direction::Ltr.as_str());
    if glyph.info.direction.is_none() && ltr(&own.direction.value) && !ltr(&from.direction.value) {
        glyph.info.direction = from.direction.value;
    }
    let info = &mut *glyph.info;
    info.category = from.category.value;
    for (stored, known, given) in [
        (&mut info.sub_category, own.sub_category.value, from.sub_category.value),
        (&mut info.script, own.script.value, from.script.value),
        (&mut info.case, own.case.value, from.case.value),
    ] {
        if stored.is_none() && known.is_none() {
            *stored = given;
        }
    }
}

/// The glyph's category: stored in the font, else from the glyph database.
pub(crate) fn category_of(font: &Font, data: &GlyphData, name: &str) -> Option<Category> {
    match font.glyph(name) {
        Some(g) => match g.info.category.as_deref() {
            Some(stored) => Category::parse(stored),
            None => data.lookup(name, &g.unicodes).category.map(|c| c.value),
        },
        None => data.lookup(name, &[]).category.map(|c| c.value),
    }
}

/// The glyph's case: stored in the font, else from the glyph database.
pub(crate) fn case_of(font: &Font, data: &GlyphData, name: &str) -> Option<Case> {
    match font.glyph(name) {
        Some(g) => match g.info.case.as_deref() {
            Some(stored) => Case::parse(stored),
            None => data.lookup(name, &g.unicodes).case.map(|c| c.value),
        },
        None => data.lookup(name, &[]).case.map(|c| c.value),
    }
}

/// Whether the glyph takes the `.case` form of a mark: a capital, also a form of one, and no small capital.
pub fn is_capital(font: &Font, data: &GlyphData, name: &str) -> bool {
    case_of(font, data, name) == Some(Case::Upper)
}

/// [`is_capital`] for a glyph that is there already: one whose case nobody knows, as a ligature with an accent on each
/// part, is a capital when every letter it is built of is one.
pub fn stands_as_capital(font: &Font, data: &GlyphData, glyph: &Glyph) -> bool {
    if let Some(case) = case_of(font, data, &glyph.name) {
        return case == Case::Upper;
    }
    let layers = glyph.layers.iter().filter(|l| !l.is_backup_layer());
    let parts = layers.flat_map(|l| &l.shapes).filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.as_str()) } else { None });
    let mut letters = parts.filter(|part| !is_mark(font, data, part)).peekable();
    letters.peek().is_some() && letters.all(|part| is_capital(font, data, part))
}

/// Whether the glyph is a mark, by the category stored in the font, else by the glyph database.
pub fn is_mark(font: &Font, data: &GlyphData, name: &str) -> bool {
    category_of(font, data, name) == Some(Category::Mark)
}

/// The names a glyph of `font` may have that stands for `name` in the composite `composite`, `name` being one the glyph
/// database gives, with or without suffixes: the name of the glyph with the character, then the database's name, the
/// name by the code point and the production name, each with `name`'s suffix.
fn names_in(font: &Font, data: &GlyphData, name: &str, composite: &str) -> Vec<String> {
    let (base, suffix) = data.split_suffix(name);
    let info = data.lookup(base, &[]);
    let mut names = vec![base.to_string()];
    let code = info.unicode.map(|u| u.value);
    names.extend(code.map(code_point_name));
    names.push(info.production_name.value);
    // A glyph that is no mark would stand beside the letter instead of on it.
    let mark = info.category.is_some_and(|c| c.value == Category::Mark);
    let own = code.and_then(|code| {
        let stands = |g: &Glyph| g.unicodes.contains(&code) && g.name != composite && (!mark || is_mark(font, data, &g.name));
        let named = names.iter().find(|n| font.glyph(n).is_some_and(|g| stands(g))).cloned();
        named.or_else(|| font.glyphs.find_by_code(code, stands).map(|g| g.name.clone()))
    });
    let mut out: Vec<String> = own.into_iter().chain(names).map(|n| suffixed(&n, suffix)).collect();
    // A name the database splits otherwise than the font means it.
    out.push(name.to_string());
    dedup(out)
}

/// The glyph of `font` that stands for `name`, a name the glyph database gives, in the composite `composite`: the one
/// with the character, else one with a usual name of it.
pub(crate) fn part_in(font: &Font, data: &GlyphData, name: &str, composite: &str) -> Option<String> {
    names_in(font, data, name, composite).into_iter().find(|n| font.glyph(n).is_some())
}

/// [`part_in`] for a name a person wrote: the glyph of that very name comes first.
pub fn written_part_in(font: &Font, data: &GlyphData, name: &str, composite: &str) -> Option<String> {
    if font.glyph(name).is_some() { Some(name.to_string()) } else { part_in(font, data, name, composite) }
}

/// The code point the glyph database gives a mark's name without its suffix.
fn mark_code_point(data: &GlyphData, name: &str) -> Option<u32> {
    let (base, _) = data.split_suffix(name);
    data.lookup(base, &[]).unicode.map(|u| u.value)
}

/// The parts before resolution, or `None` when no rule decomposes the name.
fn raw_slots(font: &Font, data: &GlyphData, name: &str, base: &str, suffix: Option<&str>) -> Result<Option<(Kind, Vec<Slot>)>, ComponentsError> {
    let slots = |names: Vec<String>, written: bool| -> Vec<Slot> {
        names.into_iter().map(|n| Slot { names: vec![n], mark: false, written, asked: None }).collect()
    };
    if suffix.is_some()
        && let Some(parts) = custom_decomposition(data, base)?
    {
        return Ok(Some((Kind::Decomposition, slots(parts, true))));
    }
    if let Some(dotless) = match base {
        "i" => Some("idotless"),
        "j" => Some("jdotless"),
        _ => None,
    } {
        // A suffixed i or j (a small capital, say) has no dot to take off unless the font has
        // the suffixed dotless letter.
        if suffix.is_none() || part_in(font, data, &suffixed(dotless, suffix), name).is_some() {
            return Ok(Some((Kind::Decomposition, slots(vec![dotless.to_string(), "dotaccentcomb".to_string()], false))));
        }
        return Ok(None);
    }
    let own: Vec<u32> = if suffix.is_none() { font.glyph(name).map(|g| g.unicodes.clone()).unwrap_or_default() } else { Vec::new() };
    let code = data.lookup(base, &own).unicode.map(|u| u.value);
    if let Some(cp) = code
        && let Some(cps) = expand(font, data, cp, (name, suffix), 0)
    {
        let mut parts = slots(cps.iter().map(|c| data.nice_name(*c)).collect(), false);
        exceptions(cp, (base, suffix), &mut parts);
        return Ok(Some((Kind::Decomposition, parts)));
    }
    if let Some(parts) = code.and_then(|cp| dotted::letter_and_marks(cp, suffix)) {
        let slot = |part: dotted::Part| {
            // A glyph that is no mark would stand beside the letter instead of on it.
            let other = dotted::other_name(&part.asked).filter(|n| is_mark(font, data, n)).map(String::from);
            Slot { names: part.names.into_iter().chain(other).collect(), mark: false, written: false, asked: Some(part.asked) }
        };
        return Ok(Some((Kind::Decomposition, parts.into_iter().map(slot).collect())));
    }
    if base.contains('_')
        && !base.starts_with('_')
        && let Some(parts) = data.split_ligature(base)
        && parts.len() >= 2
        && parts.iter().all(|p| !p.is_empty())
    {
        if parts.len() > MAX_RECIPE_PARTS {
            return Err(ComponentsError::LimitExceeded { what: "components in one composite", limit: MAX_RECIPE_PARTS });
        }
        for p in &parts {
            check_name(p)?;
        }
        // A letter and its marks are composed as an accented letter is: the dot of an i gives way, a capital takes the marks
        // made for capitals.
        let marked = !is_mark(font, data, parts.first().map_or("", String::as_str)) && parts.iter().skip(1).all(|p| is_mark(font, data, p));
        return Ok(Some((if marked { Kind::Decomposition } else { Kind::Ligature }, slots(parts, true))));
    }
    Ok(None)
}

/// The full canonical decomposition of `cp`, keeping a first code point that carries a horn
/// whole when the font has its glyph. `composite` is the name being composed and its suffix.
fn expand(font: &Font, data: &GlyphData, cp: u32, composite: (&str, Option<&str>), depth: usize) -> Option<Vec<u32>> {
    let d = data.canonical_decomposition(cp)?;
    let (first, rest) = d.split_first()?;
    let mut out = match data.canonical_decomposition(*first) {
        Some(inner) => {
            let horn = inner.iter().skip(1).any(|m| data.canonical_combining_class(*m) == CCC_ATTACHED_ABOVE_RIGHT);
            let whole = || part_in(font, data, &suffixed(&data.nice_name(*first), composite.1), composite.0).is_some();
            if (horn && whole()) || depth + 1 >= MAX_DECOMPOSITION_DEPTH {
                vec![*first]
            } else {
                expand(font, data, *first, composite, depth + 1).unwrap_or_else(|| vec![*first])
            }
        }
        None => vec![*first],
    };
    for c in rest {
        out.extend(data.full_canonical_decomposition(*c).unwrap_or_else(|| vec![*c]));
    }
    Some(out)
}

/// Our exceptions to the Unicode decomposition (rule 4 of the module doc).
fn exceptions(cp: u32, (base, suffix): (&str, Option<&str>), slots: &mut [Slot]) {
    if cp == YEH_HAMZA
        && let Some(yeh) = slots.first_mut()
    {
        let undotted = if dotted::followed(suffix) { ["behDotless-ar", "alefMaksura-ar"] } else { ["alefMaksura-ar", "yehFarsi-ar"] };
        yeh.names = undotted.map(String::from).to_vec();
    }
    for slot in slots.iter_mut().skip(1) {
        let Some(first) = slot.names.first().cloned() else { continue };
        if first == "cedillacomb" && base.contains("commaaccent") {
            slot.names = vec![if base == "gcommaaccent" { "commaturnedabovecomb" } else { "commaaccentcomb" }.to_string()];
        } else if first == "caroncomb" && matches!(base, "dcaron" | "lcaron" | "Lcaron" | "tcaron") {
            slot.names = vec!["caroncomb.alt".to_string(), "caroncomb".to_string()];
        }
    }
}

/// The parts resolved against the font; see rules 5 and 6 of the module doc.
#[allow(clippy::too_many_arguments)]
fn resolve(
    font: &Font,
    data: &GlyphData,
    name: &str,
    base: &str,
    suffix: Option<&str>,
    kind: Kind,
    mut slots: Vec<Slot>,
    lenient: bool,
) -> Result<Vec<String>, ComponentsError> {
    for (i, slot) in slots.iter_mut().enumerate() {
        let plain = slot.asked.as_ref().or(slot.names.last()).map(String::as_str).unwrap_or_default();
        slot.mark = !(kind == Kind::Decomposition && i == 0) && is_mark(font, data, plain);
    }
    // Rule 5: the dot of i and j gives way to a mark above.
    let mut dotted_fallback = None;
    if kind == Kind::Decomposition
        && let Some(first) = slots.first().and_then(|s| s.names.first()).cloned()
        && let Some(dotless) = match first.as_str() {
            "i" => Some("idotless"),
            "j" => Some("jdotless"),
            _ => None,
        }
        && slots.iter().skip(1).any(|s| {
            s.mark && s.names.last().and_then(|n| mark_code_point(data, n)).is_some_and(|cp| data.canonical_combining_class(cp) == CCC_ABOVE)
        })
    {
        if let Some(s) = slots.first_mut() {
            s.names = vec![dotless.to_string()];
        }
        dotted_fallback = Some(first);
    }
    let narrow = kind == Kind::Decomposition && slots.first().and_then(|s| s.names.first()).is_some_and(|n| n == "idotless" || n == "jdotless");
    // The glyph data gives no case to a name joined from a letter and its marks.
    let of_letter = || base.contains('_') && slots.first().and_then(|s| s.names.first()).is_some_and(|n| is_capital(font, data, n));
    let upper = is_capital(font, data, base) || (kind == Kind::Decomposition && of_letter());
    let mark_candidates = |names: &[String]| -> Vec<String> {
        let mut out = Vec::new();
        for n in names {
            if let Some(s) = suffix {
                out.push(format!("{n}.{s}"));
            }
            if upper {
                out.push(format!("{n}.case"));
            }
            if narrow {
                out.push(format!("{n}.i"));
                out.push(format!("{n}.narrow"));
            }
            out.push(n.clone());
        }
        dedup(out)
    };
    let there = |candidates: &[String], written: bool| -> Vec<String> {
        let find = if written { written_part_in } else { part_in };
        candidates.iter().filter_map(|c| find(font, data, c, name)).collect()
    };
    let pick = |slot: &Slot, candidates: &[String]| {
        let found = there(candidates, slot.written);
        if slot.mark { forms::usable(font, found) } else { found.into_iter().next() }
    };

    let mut parts = Vec::with_capacity(slots.len());
    let mut missing = Vec::new();
    let mut i = 0;
    while let Some(slot) = slots.get(i) {
        if kind == Kind::Decomposition
            && slot.mark
            && let Some(next) = slots.get(i + 1).filter(|s| s.mark)
        {
            let called = |s: &Slot| -> Vec<String> { dedup(s.names.iter().flat_map(|n| names_in(font, data, n, name)).collect()) };
            let (first, second) = (called(slot), called(next));
            let joined: Vec<String> = first.iter().flat_map(|a| second.iter().map(move |b| format!("{a}_{b}"))).collect();
            // One without a drawing is not used while the two are there.
            let single = pick(next, &mark_candidates(&next.names)).and_then(|_| pick(slot, &mark_candidates(&slot.names)));
            let fits = |pair: &String| single.as_ref().is_none_or(|single| forms::stands_in(font, pair, single));
            if let Some(found) = there(&mark_candidates(&joined), true).into_iter().find(fits) {
                parts.push(found);
                i += 2;
                continue;
            }
        }
        let (candidates, report) = if slot.mark {
            let c = mark_candidates(&slot.names);
            let report = slot.asked.as_ref().or(slot.names.last()).cloned().unwrap_or_default();
            (c, report)
        } else {
            let mut c: Vec<String> = Vec::new();
            for n in &slot.names {
                c.push(suffixed(n, suffix));
                if (kind == Kind::Ligature && suffix.is_some()) || suffix == Some(ALONE) {
                    c.push(n.clone());
                }
            }
            if i == 0
                && suffix.is_some()
                && let Some(dotted) = &dotted_fallback
            {
                c.push(suffixed(dotted, suffix));
            }
            let report = match &slot.asked {
                Some(asked) => suffixed(asked, suffix.filter(|s| *s != ALONE)),
                None => c.first().cloned().unwrap_or_default(),
            };
            (dedup(c), report)
        };
        match pick(slot, &candidates) {
            Some(found) => parts.push(found),
            // A mark's first name is the preferred one (caroncomb.alt); its last is what to report.
            None if lenient && slot.mark && slot.asked.is_none() => parts.push(slot.names.first().cloned().unwrap_or(report)),
            None if lenient => parts.push(report),
            None => missing.push(report),
        }
        i += 1;
    }
    let missing = dedup(missing);
    if !missing.is_empty() {
        return Err(ComponentsError::MissingParts { glyph: name.to_string(), missing });
    }
    refuse_self(name, parts)
}
