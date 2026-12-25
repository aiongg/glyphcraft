//! The UFO 3 TrueType instruction keys (`public.truetype.instructions`) and the model's imported
//! TrueType hinting (`hinting.tt.import.glyphPrograms`).
//!
//! Written from the UFO 3 specification (`lib.plist` and GLIF `lib` public keys) and from the way
//! ufo2ft's instruction compiler (MIT) and fontTools' `HashPointPen` (MIT) read them; see
//! `NOTICE`.
//!
//! | UFO | Model |
//! |---|---|
//! | GLIF lib `public.truetype.instructions`: `assembly`, `formatVersion` `"1"`, `id` | the layer's imported glyph program ([`glyphcraft_hinting::imported`]), its fingerprint taken on read |
//! | `lib.plist` `public.truetype.instructions`: `controlValue` | the master's cvt Table parameter, every index from 0 to the largest (a missing one is 0) |
//! | … `controlValueProgram`, `fontProgram` | the master's prep Table Assembly and fpgm Table Assembly parameters |
//! | … `maxFunctionDefs`, `maxInstructionDefs`, `maxStackElements`, `maxStorage`, `maxTwilightPoints`, `maxZones` (and `maxSizeOfInstructions`, kept only) | the master's user data [`MAXP_KEY`]: the compiler writes at least these values to `maxp` |
//!
//! **The glyph id.** A glyph program belongs to one outline, named by `id`: the `HashPointPen`
//! digest of the TrueType glyph (its advance, each point's type and position, and each
//! component's base glyph drawn in place with the component's transform), or the SHA-512 of that
//! text once it is 128 characters or longer. A TrueType compiler reverses a source's contours, so
//! the glyph `id` names may have the points of the outline beside it as they are or turned round
//! ([`glyphcraft_model::Path::turn`]). The reader takes a program when `id` is the digest of
//! either, and keeps which one the program numbers; any other stays user data, written back as it
//! was, and the reader says why. The writer writes a program
//! only while it still belongs to its layer's outline ([`ImportedProgram::Current`]) and the
//! layer is one a TrueType glyph can be made of point for point: closed quadratic contours, or
//! components alone. Any other program stays in the layer's user data, under GlyphCraft's keys.
//!
//! **Reading is checked by writing**, as in [`crate::libkeys`]: a value is typed only when the
//! writer gives it back. A value read from disk that says the same as the writer's (other key
//! order, a sparse `controlValue`) is written as it was read.
//!
//! The component flags of the specification (`public.truetype.overlap`,
//! `public.truetype.roundOffsetToGrid` and `public.truetype.useMyMetrics` in `public.objectLibs`)
//! and a glyph's `public.truetype.overlap` stay user data, written back as they were read.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use glyphcraft_hinting::imported::{ImportedProgram, imported_program, numbered, numbers_turned, set_numbers_turned};
use glyphcraft_hinting::settings::{CVT_TABLE, FPGM_TABLE_ASSEMBLY, IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY, PREP_TABLE_ASSEMBLY};
use glyphcraft_hinting::{MAX_CONTROL_TEXT, MAX_CVT_ENTRIES};
use glyphcraft_model::{Family, Font, Layer, Master, NodeKind, Params, Shape};
use glyphcraft_plist::{Dict, Num, Number, Str, Value};

use crate::glyphkeys::ORIGINAL_WIDTH;

/// The key, in a GLIF lib and in `lib.plist`.
pub(crate) const INSTRUCTIONS: &str = "public.truetype.instructions";
/// A master's user-data key of the `maxp` values its UFO states (a dictionary of the names in
/// [`MAXP_NAMES`] to whole numbers). The compiler reads the same key (`crates/compile/src/tt_hints.rs`).
pub const MAXP_KEY: &str = "com.glyphcraft.ttMaxp";
const FORMAT_VERSION: &str = "1";
const ASSEMBLY: &str = "assembly";
const VERSION: &str = "formatVersion";
const ID: &str = "id";
const CONTROL_VALUE: &str = "controlValue";
const CONTROL_VALUE_PROGRAM: &str = "controlValueProgram";
const FONT_PROGRAM: &str = "fontProgram";
/// The `maxp` names the font dictionary may hold; the compilers work out `maxSizeOfInstructions`
/// from the glyph programs, so it is only kept.
pub const MAXP_NAMES: [&str; 7] =
    ["maxFunctionDefs", "maxInstructionDefs", "maxSizeOfInstructions", "maxStackElements", "maxStorage", "maxTwilightPoints", "maxZones"];
/// The master parameters the font dictionary holds.
const PARAMS: [&str; 3] = [CVT_TABLE, PREP_TABLE_ASSEMBLY, FPGM_TABLE_ASSEMBLY];
/// The layer user-data keys a written glyph dictionary stands for.
const GLYPH_DATA: [&str; 2] = [IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY];
/// Components followed into their base glyphs for the id.
const MAX_COMPONENT_DEPTH: usize = 32;
/// Longest id text built before it is hashed; a deeper or wider component tree gets no id.
const MAX_ID_TEXT: usize = 1 << 22;
/// At or above this length, the id is the SHA-512 of its text (`HashPointPen.hash`).
const HASH_FROM: usize = 128;
/// Glyphs a read warning names one by one.
const MAX_NAMED: usize = 20;

fn string(s: &str) -> Value {
    Value::String(Str::new(s))
}

fn int(i: i64) -> Value {
    Value::Number(Number::int(i))
}

fn whole(v: &Value) -> Option<i64> {
    match v.as_num()? {
        Num::Int(i) => Some(i),
        Num::Float(_) => None,
    }
}

/// Checks an assembly text: within the parameter limit, and it assembles.
fn check_assembly(text: &str, what: &str) -> Result<(), String> {
    if text.len() > MAX_CONTROL_TEXT {
        return Err(format!("its {what} is longer than {MAX_CONTROL_TEXT} bytes"));
    }
    glyphcraft_ttasm::assemble(text).map(|_| ()).map_err(|e| format!("its {what} cannot be assembled ({e})"))
}

// ── glyphs ─────────────────────────────────────────────────────────────────────────────────────

/// A glyph dictionary's assembly and id.
struct GlyphProgram<'a> {
    assembly: &'a str,
    id: &'a str,
}

fn glyph_program(v: &Value) -> Result<GlyphProgram<'_>, String> {
    let d = v.as_dict().ok_or("it is not a dictionary")?;
    if let Some((k, _)) = d.entries.iter().find(|(k, _)| ![ASSEMBLY, VERSION, ID].contains(&k.as_str())) {
        return Err(format!("it has a key `{}` the format does not define", k.as_str()));
    }
    if d.get(VERSION).and_then(Value::as_str) != Some(FORMAT_VERSION) {
        return Err(format!("its formatVersion is not \"{FORMAT_VERSION}\""));
    }
    let assembly = d.get(ASSEMBLY).and_then(Value::as_str).ok_or("it has no assembly text")?;
    let id = d.get(ID).and_then(Value::as_str).ok_or("it has no id")?;
    if assembly.len() > MAX_CONTROL_TEXT {
        return Err(format!("its assembly is longer than {MAX_CONTROL_TEXT} bytes"));
    }
    let bytes = glyphcraft_ttasm::assemble(assembly).map_err(|e| format!("its assembly cannot be assembled ({e})"))?;
    if bytes.len() > glyphcraft_ttasm::MAX_GLYPH_PROGRAM_BYTES {
        return Err(format!("its program is longer than {} bytes", glyphcraft_ttasm::MAX_GLYPH_PROGRAM_BYTES));
    }
    Ok(GlyphProgram { assembly, id })
}

/// The assembly of a GLIF's `public.truetype.instructions`, or why it cannot be taken. Whether
/// its id names the outline is checked by writing ([`glyph_to_ufo`]).
pub(crate) fn glyph_to_model(v: &Value) -> Result<String, String> {
    glyph_program(v).map(|p| p.assembly.to_string())
}

/// The `public.truetype.instructions` of a GLIF: the layer's imported program while it belongs
/// to the outline and the layer has an id. `kept` is the value read from disk, written as it was
/// while it says the same. `width` is the advance the file states, which the id names.
pub(crate) fn glyph_to_ufo(font: &Font, layer: &Layer, width: f64, kept: Option<&Value>) -> Option<Value> {
    let ImportedProgram::Current(assembly) = imported_program(layer) else { return None };
    let id = outline_id_at(font, layer, width, numbers_turned(layer))?;
    if let Some(k) = kept
        && glyph_program(k).is_ok_and(|p| p.assembly == assembly && p.id == id)
    {
        return Some(k.without_spellings());
    }
    let mut d = Dict::new();
    d.insert(ASSEMBLY, string(assembly));
    d.insert(VERSION, string(FORMAT_VERSION));
    d.insert(ID, string(&id));
    Some(Value::Dict(d))
}

/// Sets which way round a program just read from `v` numbers the nodes of `layer`: turned round when
/// only that outline has the id `v` states. `width` is the advance the file states.
pub(crate) fn number_by_id(font: &Font, layer: &mut Layer, width: f64, v: &Value) {
    let Some(id) = v.as_dict().and_then(|d| d.get(ID)).and_then(Value::as_str) else { return };
    let names = |turned| outline_id_at(font, layer, width, turned).as_deref() == Some(id);
    if !names(false) && names(true) {
        set_numbers_turned(layer, true);
    }
}

/// Whether the GLIF lib writer leaves layer user-data key `key` out: `keys`, the lib entries the
/// writer makes, hold the program it stands for.
pub(crate) fn folded_glyph_key(key: &str, keys: &BTreeMap<String, Value>) -> bool {
    GLYPH_DATA.contains(&key) && keys.contains_key(INSTRUCTIONS)
}

/// Warnings about the glyph programs and font programs a read left as user data, with the reason.
pub(crate) fn read_warnings(font: &Font) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for g in font.glyphs.iter() {
        for l in &g.layers {
            let Some(v) = l.info.user_data.get(INSTRUCTIONS) else { continue };
            let reason = match glyph_program(v) {
                Err(e) => e,
                Ok(p) if [false, true].iter().all(|t| outline_id_at(font, l, file_width(l), *t).as_deref() != Some(p.id)) => {
                    "its id does not match the outline".to_string()
                }
                Ok(_) => "the outline cannot be written as a TrueType glyph point for point".to_string(),
            };
            found.push(format!("`{}` ({reason})", g.name));
        }
    }
    for m in font.masters.iter() {
        if let Some(Err(reason)) = m.user_data.get(INSTRUCTIONS).map(font_programs) {
            found.push(format!("the font programs of master `{}` ({reason})", font.master_label(m)));
        }
    }
    listed(found).map(|list| format!("this TrueType hinting was kept as it is but will not be compiled: {list}")).into_iter().collect()
}

/// The items separated by commas, the first [`MAX_NAMED`] of them and how many more there are;
/// `None` for none.
pub(crate) fn listed(mut found: Vec<String>) -> Option<String> {
    if found.is_empty() {
        return None;
    }
    let more = found.len().saturating_sub(MAX_NAMED);
    found.truncate(MAX_NAMED);
    let mut list = found.join(", ");
    if more > 0 {
        let _ = write!(list, " and {more} more");
    }
    Some(list)
}

/// The advance the GLIF a layer was read from states: 0 for a non-spacing mark whose width is in
/// the lib ([`crate::glyphkeys`]).
fn file_width(l: &Layer) -> f64 {
    let kept = l.extra.get(Family::Ufo, "lib").and_then(Value::as_dict);
    let typed = kept.is_some_and(|d| d.get(ORIGINAL_WIDTH).is_some()) && l.info.user_data.get(ORIGINAL_WIDTH).is_none();
    if typed { 0.0 } else { l.width }
}

/// The `HashPointPen` id of the TrueType glyph the layer makes, or `None` when the layer is not
/// one a TrueType glyph is made of point for point. The points are the nodes as they are.
pub fn outline_id(font: &Font, layer: &Layer) -> Option<String> {
    outline_id_at(font, layer, layer.width, false)
}

/// [`outline_id`] for a file that states the advance `width`, with every path turned round when
/// `turned`, those of the glyphs its components draw included.
fn outline_id_at(font: &Font, layer: &Layer, width: f64, turned: bool) -> Option<String> {
    let mut text = format!("w{}", round(width)?);
    draw(font, layer, turned, &mut text, 0)?;
    Some(hashed(text))
}

/// An id's text, or its SHA-512 in hexadecimal from [`HASH_FROM`] characters.
pub(crate) fn hashed(text: String) -> String {
    if text.len() < HASH_FROM {
        return text;
    }
    use sha2::Digest as _;
    let digest = sha2::Sha512::digest(text.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// A coordinate as the TrueType glyph holds it, rounded half up.
fn round(v: f64) -> Option<i64> {
    let r = (v + 0.5).floor();
    (r.is_finite() && r.abs() <= 65_536.0).then_some(r as i64)
}

/// Appends what `HashPointPen` records for the layer's glyph.
fn draw(font: &Font, layer: &Layer, turned: bool, out: &mut String, depth: usize) -> Option<()> {
    if depth > MAX_COMPONENT_DEPTH || out.len() > MAX_ID_TEXT {
        return None;
    }
    let paths = layer.shapes.iter().any(|s| matches!(s, Shape::Path(_)));
    let components = layer.shapes.iter().any(|s| matches!(s, Shape::Component(_)));
    // A glyph with both is decomposed by the compilers, which changes its points.
    if paths && components {
        return None;
    }
    for shape in &layer.shapes {
        match shape {
            Shape::Path(p) => {
                if !p.closed || p.nodes.iter().any(|n| n.kind == NodeKind::Curve) {
                    return None;
                }
                // The nodes are where the file has them: a path without cubic curves has no
                // super-smooth node that the outline passes at another place.
                let p = numbered(p, turned);
                // An on-curve point after an off-curve one ends a quadratic segment (`q`), any
                // other a line (`l`); the first looks back to the last.
                let mut after_off = p.nodes.last().is_some_and(|n| n.kind == NodeKind::OffCurve);
                for n in &p.nodes {
                    let kind = match (n.kind == NodeKind::OffCurve, after_off) {
                        (true, _) => 'o',
                        (false, true) => 'q',
                        (false, false) => 'l',
                    };
                    after_off = n.kind == NodeKind::OffCurve;
                    let _ = write!(out, "{kind}{}{:+}", round(n.x)?, round(n.y)?);
                }
                out.push('|');
            }
            Shape::Component(c) => {
                let base = font.glyph(&c.glyph)?.layer(&layer.master)?;
                out.push('[');
                draw(font, base, turned, out, depth + 1)?;
                let [xx, xy, yx, yy, dx, dy] = c.affine().as_coeffs();
                let (dx, dy) = (round(dx)?, round(dy)?);
                // The 2×2 part as `F2Dot14` stores it (no negative zero); Python prints the identity as
                // integers.
                let scale = [xx, xy, yx, yy].map(|v| (v * 16384.0).round() / 16384.0 + 0.0);
                out.push('(');
                if scale == [1.0, 0.0, 0.0, 1.0] {
                    out.push_str("+1+0+0+1");
                } else {
                    for v in scale {
                        if !(-2.0..2.0).contains(&v) {
                            return None;
                        }
                        out.push_str(&python_float(v));
                    }
                }
                let _ = write!(out, "{dx:+}{dy:+})]");
            }
            // An image has no points; a shape kept unread may have some.
            Shape::Image(_) => {}
            Shape::Raw(_) => return None,
        }
        if out.len() > MAX_ID_TEXT {
            return None;
        }
    }
    Some(())
}

/// `f"{v:+}"` of a Python float: the shortest text that reads back, `.0` on whole numbers, an
/// exponent of at least two digits below 1e-4.
fn python_float(v: f64) -> String {
    let sign = if v.is_sign_negative() { '-' } else { '+' };
    let a = v.abs();
    let body = if a.fract() == 0.0 {
        format!("{a:.1}")
    } else if a < 1e-4 {
        let e = format!("{a:e}");
        match e.split_once('e') {
            Some((m, x)) => {
                let (s, digits) = x.strip_prefix('-').map_or(("+", x), |d| ("-", d));
                format!("{m}e{s}{digits:0>2}")
            }
            None => e,
        }
    } else {
        format!("{a}")
    };
    format!("{sign}{body}")
}

// ── the font ───────────────────────────────────────────────────────────────────────────────────

/// What a `lib.plist`'s `public.truetype.instructions` says.
#[derive(Debug, Default, PartialEq)]
struct FontPrograms {
    cvt: Option<Vec<i64>>,
    prep: Option<String>,
    fpgm: Option<String>,
    maxp: Vec<(&'static str, i64)>,
}

fn font_programs(v: &Value) -> Result<FontPrograms, String> {
    let d = v.as_dict().ok_or("it is not a dictionary")?;
    let mut out = FontPrograms::default();
    let mut version = false;
    for (k, v) in &d.entries {
        match k.as_str() {
            VERSION => version = v.as_str() == Some(FORMAT_VERSION),
            CONTROL_VALUE => {
                let cv = v.as_dict().ok_or("its controlValue is not a dictionary")?;
                if cv.len() > MAX_CVT_ENTRIES {
                    return Err(format!("its controlValue has more than {MAX_CVT_ENTRIES} entries"));
                }
                let mut values = Vec::new();
                for (i, x) in &cv.entries {
                    let i = i.as_str().parse::<usize>().ok().filter(|i| *i < MAX_CVT_ENTRIES).ok_or("a controlValue index is not a cvt index")?;
                    let x = whole(x).filter(|x| i16::try_from(*x).is_ok()).ok_or("a controlValue is not a whole number from -32768 to 32767")?;
                    if values.len() <= i {
                        values.resize(i + 1, 0);
                    }
                    if let Some(slot) = values.get_mut(i) {
                        *slot = x;
                    }
                }
                out.cvt = Some(values);
            }
            CONTROL_VALUE_PROGRAM | FONT_PROGRAM => {
                let text = v.as_str().ok_or("a program is not text")?;
                check_assembly(text, k.as_str())?;
                if k.as_str() == FONT_PROGRAM {
                    out.fpgm = Some(text.to_string());
                } else {
                    out.prep = Some(text.to_string());
                }
            }
            other => {
                let name = MAXP_NAMES.iter().find(|n| **n == other).ok_or_else(|| format!("it has a key `{other}` the format does not define"))?;
                let x = whole(v).filter(|x| u16::try_from(*x).is_ok()).ok_or_else(|| format!("its {name} is not a whole number from 0 to 65535"))?;
                out.maxp.push((name, x));
            }
        }
    }
    if !version {
        return Err(format!("its formatVersion is not \"{FORMAT_VERSION}\""));
    }
    out.maxp.sort_unstable();
    Ok(out)
}

/// The cvt Table parameter's values: text of whole numbers separated by commas or spaces
/// (brackets allowed), or a list.
fn cvt_values(v: &Value) -> Option<Vec<i64>> {
    let items: Vec<i64> = match v {
        Value::Array(a) => a.items.iter().map(whole).collect::<Option<_>>()?,
        Value::String(s) => s
            .as_str()
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '[' | ']' | '{' | '}'))
            .filter(|t| !t.is_empty())
            .map(|t| t.parse::<i64>().ok())
            .collect::<Option<_>>()?,
        _ => return None,
    };
    (items.len() <= MAX_CVT_ENTRIES && items.iter().all(|x| i16::try_from(*x).is_ok())).then_some(items)
}

/// What the master holds of the font dictionary; `None` when it holds nothing or a value the
/// dictionary cannot hold.
fn master_programs(m: &Master) -> Option<FontPrograms> {
    let text = |name: &str| -> Option<Option<String>> {
        match m.params.get(name) {
            None => Some(None),
            Some(v) => v.as_str().map(|t| Some(t.to_string())),
        }
    };
    let cvt = match m.params.get(CVT_TABLE) {
        None => None,
        Some(v) => Some(cvt_values(v)?),
    };
    let mut maxp = Vec::new();
    if let Some(d) = m.user_data.get(MAXP_KEY) {
        let d = d.as_dict()?;
        for (k, v) in &d.entries {
            let name = MAXP_NAMES.iter().find(|n| **n == k.as_str())?;
            maxp.push((*name, whole(v).filter(|x| u16::try_from(*x).is_ok())?));
        }
    }
    maxp.sort_unstable();
    let p = FontPrograms { cvt, prep: text(PREP_TABLE_ASSEMBLY)?, fpgm: text(FPGM_TABLE_ASSEMBLY)?, maxp };
    (p != FontPrograms::default()).then_some(p)
}

/// Whether the master's TrueType parameters and `maxp` values go to `public.truetype.instructions`
/// of a UFO whose `lib.plist` as read is `kept`: they do unless that file held them as
/// glyphsLib's master parameters, the user data has a dictionary the reader could not use (which
/// is written as it is), or the reader could not use the one they make.
pub(crate) fn writes_font_key(m: &Master, kept: &HashMap<&str, &Value>, master_param_prefix: &str) -> bool {
    m.user_data.get(INSTRUCTIONS).is_none_or(|v| font_programs(v).is_ok())
        && font_to_ufo(m, None).is_some_and(|v| font_programs(&v).is_ok())
        && !PARAMS.iter().any(|n| kept.contains_key(format!("{master_param_prefix}{n}").as_str()))
}

/// The master's parameters without those [`font_to_ufo`] writes.
pub(crate) fn without_folded(params: &Params) -> Params {
    let mut p = params.clone();
    p.0.retain(|x| !PARAMS.contains(&x.name.as_str()));
    p
}

/// Whether the `lib.plist` writer leaves master user-data key `key` out, `keys` being the lib
/// entries it makes.
pub(crate) fn folded_master_key<V>(key: &str, keys: &BTreeMap<String, V>) -> bool {
    key == MAXP_KEY && keys.contains_key(INSTRUCTIONS)
}

/// The master's `public.truetype.instructions`; `kept` is the value read from disk, written as
/// it was while it says the same.
pub(crate) fn font_to_ufo(m: &Master, kept: Option<&Value>) -> Option<Value> {
    let p = master_programs(m)?;
    if let Some(k) = kept
        && font_programs(k).is_ok_and(|r| r == p)
    {
        return Some(k.without_spellings());
    }
    // Keys in plistlib's sorted order.
    let mut entries: Vec<(String, Value)> = Vec::new();
    if let Some(cvt) = &p.cvt {
        let mut cv: Vec<(String, i64)> = cvt.iter().enumerate().map(|(i, x)| (i.to_string(), *x)).collect();
        cv.sort();
        entries.push((CONTROL_VALUE.into(), Value::Dict(cv.into_iter().map(|(i, x)| (Str::from(i), int(x))).collect())));
    }
    if let Some(t) = &p.prep {
        entries.push((CONTROL_VALUE_PROGRAM.into(), string(t)));
    }
    if let Some(t) = &p.fpgm {
        entries.push((FONT_PROGRAM.into(), string(t)));
    }
    entries.push((VERSION.into(), string(FORMAT_VERSION)));
    entries.extend(p.maxp.iter().map(|(n, x)| ((*n).to_string(), int(*x))));
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut d = Dict::new();
    for (k, v) in entries {
        d.insert(k, v);
    }
    Some(Value::Dict(d))
}

/// Puts a `lib.plist`'s `public.truetype.instructions` on the master; `None` (and nothing
/// changed) when it cannot be read.
pub(crate) fn font_to_model(v: &Value, m: &mut Master) -> Option<()> {
    let p = font_programs(v).ok()?;
    if let Some(cvt) = &p.cvt {
        let text = cvt.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
        m.params.set(CVT_TABLE, string(&text));
    }
    for (name, t) in [(PREP_TABLE_ASSEMBLY, &p.prep), (FPGM_TABLE_ASSEMBLY, &p.fpgm)] {
        if let Some(t) = t {
            m.params.set(name, string(t));
        }
    }
    if !p.maxp.is_empty() {
        let mut d = Dict::new();
        for (n, x) in &p.maxp {
            d.insert(*n, int(*x));
        }
        m.user_data.0.insert(MAXP_KEY, Value::Dict(d));
    }
    Some(())
}

#[cfg(test)]
#[path = "ttkeys_tests.rs"]
mod tests;
