//! `glyph.listComponents`: the glyphs that only serve as parts of others, by kind, with how many glyphs of the font need each.
//!
//! - A part is a glyph whose name begins with `_` and that has no code point. An accent and an A that a Greek Alpha is made of
//!   are letters of their own and are not listed.
//! - A glyph needs a part when one of its layers uses it as a component, corner, cap, segment component or brush, itself or through
//!   the glyphs it is made of. An empty glyph needs what Create Composite would make it of. Parts that use a part don't count.
//! - A part belongs to characters when its name holds an ideograph or the code point of one (`_木`, `_part.uni6728`), or its script
//!   is Han.

use std::collections::{HashMap, HashSet};

use glyphcraft_components::compose::components_for;
use glyphcraft_components::{AttachmentIndex, ComponentIndex};
use glyphcraft_model::attach::{BRUSH_PREFIX, CAP_PREFIX, SEGMENT_PREFIX};
use glyphcraft_model::{Font, Glyph};
use serde_json::{Value, json};

use super::corner::CORNER_PREFIX;
use super::*;
use crate::params::Params;

const LIST: &str = "glyph.listComponents";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "glyph.listComponents",
        "List Components",
        [],
        None,
        "{order?: \"useful\" | \"name\" (default useful), kind?: \"shapes\" | \"serifs\" | \"strokeEnds\" | \"brushes\" | \"segments\" | \"characters\"} lists the glyphs that only serve as parts of others, those whose name begins with an underscore and that have no code point, grouped by kind: serifs (_corner.), strokeEnds (_cap.), brushes (_brush.), segments (_segment.), characters (parts of characters: an ideograph, or the code point of one, in the name after the underscore, or the script Han) and shapes (all others, such as _part.bowl). A kind with no glyph is left out. `neededBy` counts the glyphs of the font that need the part: that use it on any layer as a component, corner, cap, segment component or brush, themselves or through the glyphs they are made of, and the empty ones that would be composed of it; other parts are not counted. `useful` puts the most needed first, and those needed equally often by name → {order, groups: [{kind, glyphs: [{glyph, neededBy, drawn: bool}]}], total}",
        has_doc,
        list
    )]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Shapes,
    Serifs,
    StrokeEnds,
    Brushes,
    Segments,
    Characters,
}

impl Kind {
    const ALL: [Kind; 6] = [Kind::Shapes, Kind::Serifs, Kind::StrokeEnds, Kind::Brushes, Kind::Segments, Kind::Characters];

    fn key(self) -> &'static str {
        match self {
            Kind::Shapes => "shapes",
            Kind::Serifs => "serifs",
            Kind::StrokeEnds => "strokeEnds",
            Kind::Brushes => "brushes",
            Kind::Segments => "segments",
            Kind::Characters => "characters",
        }
    }
}

/// Whether `glyph` only serves as a part of others.
fn is_part(glyph: &Glyph) -> bool {
    glyph.name.len() > 1 && glyph.name.starts_with('_') && glyph.unicodes.is_empty()
}

/// Whether `c` is a character that components make up: an ideograph, a radical or a stroke.
fn is_ideographic(c: char) -> bool {
    matches!(u32::from(c), 0x2E80..=0x2FDF | 0x3007 | 0x31C0..=0x31EF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x2_0000..=0x3_FFFF)
}

/// Whether a piece of a glyph name between dots, hyphens and underscores names an ideograph: `木`, `uni6728` or `u2A6D6`.
fn names_ideograph(piece: &str) -> bool {
    let code = |digits: &str| {
        let fits = (4..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
        fits.then(|| u32::from_str_radix(digits, 16).ok().and_then(char::from_u32)).flatten()
    };
    piece.chars().any(is_ideographic) || piece.strip_prefix("uni").or_else(|| piece.strip_prefix('u')).and_then(code).is_some_and(is_ideographic)
}

fn kind_of(glyph: &Glyph, han: impl FnOnce() -> bool) -> Kind {
    let name = glyph.name.as_str();
    let starts = [(CORNER_PREFIX, Kind::Serifs), (CAP_PREFIX, Kind::StrokeEnds), (BRUSH_PREFIX, Kind::Brushes), (SEGMENT_PREFIX, Kind::Segments)];
    if let Some((_, kind)) = starts.iter().find(|(prefix, _)| name.starts_with(prefix)) {
        return *kind;
    }
    if name.split(['_', '.', '-']).any(names_ideograph) || han() { Kind::Characters } else { Kind::Shapes }
}

fn is_drawn(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|layer| !layer.shapes.is_empty())
}

/// Which glyphs use which, drawn or not.
struct Users<'f> {
    components: ComponentIndex,
    attachments: AttachmentIndex,
    /// The empty glyphs that would be composed of a glyph.
    planned: HashMap<String, Vec<&'f str>>,
}

impl Users<'_> {
    /// How many glyphs that are no parts themselves need `part`.
    fn count(&self, font: &Font, part: &str) -> usize {
        let mut found: HashSet<&str> = HashSet::new();
        let mut open = vec![part];
        while let Some(name) = open.pop() {
            let drawn = self.components.direct_users(name).iter().map(String::as_str);
            let attached = self.attachments.direct_users(name).iter().map(|user| user.glyph.as_str());
            let planned = self.planned.get(name).into_iter().flatten().copied();
            for user in drawn.chain(attached).chain(planned) {
                if found.insert(user) {
                    open.push(user);
                }
            }
        }
        found.iter().filter(|name| font.glyph(name).is_some_and(|glyph| !is_part(glyph))).count()
    }
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(LIST, v)?;
    let by_name = match p.opt_str("order")? {
        None | Some("useful") => false,
        Some("name") => true,
        Some(other) => return Err(p.bad(format!("`order` must be useful or name, got \"{other}\""))),
    };
    let only = match p.opt_str("kind")? {
        None => None,
        Some(key) => Some(
            Kind::ALL
                .into_iter()
                .find(|kind| kind.key() == key)
                .ok_or_else(|| p.bad(format!("`kind` must be one of {}, got \"{key}\"", Kind::ALL.map(Kind::key).join(", "))))?,
        ),
    };
    let data = s.glyph_data()?;
    let font = s.font()?;
    let parts: Vec<(&Glyph, Kind)> = font
        .glyphs
        .iter()
        .filter(|glyph| is_part(glyph))
        .map(|glyph| {
            let han = || {
                let own = glyph.info.script.clone();
                own.or_else(|| data.lookup(&glyph.name, &[]).script.map(|script| script.value)).as_deref() == Some("han")
            };
            (glyph.as_ref(), kind_of(glyph, han))
        })
        .filter(|(_, kind)| only.is_none_or(|only| only == *kind))
        .collect();
    let mut rows: Vec<(&Glyph, Kind, usize)> = Vec::with_capacity(parts.len());
    if !parts.is_empty() {
        let mut planned: HashMap<String, Vec<&str>> = HashMap::new();
        for glyph in font.glyphs.iter().filter(|glyph| !is_part(glyph) && !is_drawn(glyph)) {
            crate::work::check()?;
            // A glyph nothing is known of, or one that would be made of itself, needs nothing.
            for part in components_for(font, &data, &glyph.name).ok().flatten().unwrap_or_default() {
                planned.entry(part).or_default().push(glyph.name.as_str());
            }
        }
        let users = Users { components: ComponentIndex::new(font), attachments: AttachmentIndex::new(font), planned };
        for (glyph, kind) in parts {
            crate::work::check()?;
            rows.push((glyph, kind, users.count(font, &glyph.name)));
        }
    }
    rows.sort_by(|a, b| {
        let useful = if by_name { std::cmp::Ordering::Equal } else { b.2.cmp(&a.2) };
        useful.then_with(|| a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase())).then_with(|| a.0.name.cmp(&b.0.name))
    });
    let groups: Vec<Value> = Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            let row = |(glyph, _, needed): &(&Glyph, Kind, usize)| json!({"glyph": glyph.name, "neededBy": needed, "drawn": is_drawn(glyph)});
            let glyphs: Vec<Value> = rows.iter().filter(|(_, own, _)| *own == kind).map(row).collect();
            (!glyphs.is_empty()).then(|| json!({"kind": kind.key(), "glyphs": glyphs}))
        })
        .collect();
    Ok(json!({"order": if by_name { "name" } else { "useful" }, "groups": groups, "total": rows.len()}))
}
