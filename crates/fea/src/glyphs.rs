//! The glyph order the code's glyph names resolve against.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;

use crate::{Diagnostic, GlyphId16, MAX_GLYPHS, Severity};

/// The compiled font's glyphs by name, in glyph-id order: a name's index is its glyph id
/// (`.notdef` first). Names are the source's glyph names, which the feature code uses; the
/// compiler maps them to production names afterwards.
///
/// Code may also name a glyph by its CID in a CID-keyed font ([`GlyphOrder::with_cids`]) or by
/// its production name ([`GlyphOrder::with_production_names`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphOrder {
    names: Vec<String>,
    ids: HashMap<String, u16>,
    /// CID → glyph id; empty unless the font is CID-keyed.
    cids: BTreeMap<u16, u16>,
    /// Production name → glyph id, for names no glyph has as its own.
    aliases: HashMap<String, u16>,
    /// The source's glyphs that this font is made without, each name once and none of a glyph above.
    left_out: Vec<LeftOutGlyph>,
    /// What the code may call them.
    left_out_names: HashSet<String>,
    /// CID → name of those glyphs.
    left_out_cids: BTreeMap<u16, String>,
}

/// A glyph of the source that the font is made without ([`GlyphOrder::with_left_out`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeftOutGlyph {
    pub name: String,
    pub production_name: Option<String>,
    pub cid: Option<u32>,
}

impl GlyphOrder {
    /// Refused: more than [`MAX_GLYPHS`] names, or a name given twice.
    pub fn new(names: Vec<String>) -> Result<Self, Diagnostic> {
        if names.len() > MAX_GLYPHS {
            return Err(Diagnostic::request(Severity::Error, format!("the font has more than {MAX_GLYPHS} glyphs")));
        }
        let mut ids = HashMap::with_capacity(names.len());
        for (i, name) in names.iter().enumerate() {
            let id = u16::try_from(i).map_err(|_| Diagnostic::request(Severity::Error, format!("the font has more than {MAX_GLYPHS} glyphs")))?;
            if ids.insert(name.clone(), id).is_some() {
                return Err(Diagnostic::request(Severity::Error, format!("the glyph order names `{name}` twice")));
            }
        }
        Ok(Self { names, ids, ..Self::default() })
    }

    /// Makes the font CID-keyed, with `cids` giving glyphs (by name) their CIDs: `\\101` in the
    /// code is then the glyph with CID 101, and `.notdef` is CID 0. Names the font lacks and CIDs
    /// over 65535 are left out; the first glyph of a CID and the first CID of a glyph win.
    pub fn with_cids<'a>(mut self, cids: impl IntoIterator<Item = (&'a str, u32)>) -> Self {
        let mut given = HashSet::new();
        for (name, cid) in std::iter::once((".notdef", 0)).chain(cids) {
            let (Some(&id), Ok(cid)) = (self.ids.get(name), u16::try_from(cid)) else { continue };
            if !self.cids.contains_key(&cid) && given.insert(id) {
                self.cids.insert(cid, id);
            }
        }
        self
    }

    /// Takes the CIDs from names of the form `cid00101`, which compilers give the glyphs of a
    /// compiled CID-keyed font. Without such a name the order is unchanged.
    pub fn with_cids_from_names(self) -> Self {
        let cids: Vec<(String, u32)> = self
            .names
            .iter()
            .filter_map(|name| {
                let digits = name.strip_prefix("cid").filter(|d| d.len() == 5 && d.bytes().all(|b| b.is_ascii_digit()))?;
                Some((name.clone(), digits.parse().ok()?))
            })
            .collect();
        if cids.is_empty() {
            return self;
        }
        self.with_cids(cids.iter().map(|(name, cid)| (name.as_str(), *cid)))
    }

    /// Lets the code name a glyph by its production name too: `names` gives (name, production
    /// name). A glyph's own name wins over another glyph's production name; of two glyphs with
    /// one production name, the first in `names` has it.
    pub fn with_production_names<'a>(mut self, names: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        for (name, production) in names {
            if let Some(&id) = self.ids.get(name)
                && !self.ids.contains_key(production)
            {
                self.aliases.entry(production.to_string()).or_insert(id);
            }
        }
        self
    }

    /// Tells which glyphs of the source the font is made without. The code may name them: it is compiled
    /// with them ([`Self::with_all`]), and then they go from the tables (`cut.rs`). They are not among
    /// [`Self::names`], and [`Self::len`] does not count them.
    ///
    /// Given last. A name that a glyph of the font has is that glyph's; else a left-out glyph's own name
    /// wins over a production name, as it does in a font with all glyphs.
    pub fn with_left_out(mut self, glyphs: impl IntoIterator<Item = LeftOutGlyph>) -> Self {
        let known = self.left_out.len();
        for glyph in glyphs {
            if !self.has_name(&glyph.name) && self.left_out_names.insert(glyph.name.clone()) {
                self.aliases.remove(&glyph.name);
                self.left_out.push(glyph);
            }
        }
        for glyph in self.left_out.iter().skip(known) {
            if let Some(cid) = glyph.cid.and_then(|cid| u16::try_from(cid).ok()).filter(|cid| !self.cids.contains_key(cid)) {
                self.left_out_cids.entry(cid).or_insert_with(|| glyph.name.clone());
            }
            if let Some(name) = glyph.production_name.as_ref().filter(|name| self.id(name).is_none()) {
                self.left_out_names.insert(name.clone());
            }
        }
        self
    }

    /// The order the code is compiled with: the glyphs the font is made without stand behind its own, so
    /// that the ids of [`Self::len`] and above are theirs. `None` when there are none, or when they are
    /// more than fit in glyph ids beside the font's own.
    pub(crate) fn with_all(&self) -> Option<Self> {
        if self.left_out.is_empty() || self.names.len().saturating_add(self.left_out.len()) > MAX_GLYPHS {
            return None;
        }
        let names = self.names.iter().chain(self.left_out.iter().map(|glyph| &glyph.name)).cloned().collect();
        let mut all = Self { cids: self.cids.clone(), aliases: self.aliases.clone(), ..Self::new(names).ok()? };
        for (cid, name) in &self.left_out_cids {
            if let Some(&id) = all.ids.get(name) {
                all.cids.entry(*cid).or_insert(id);
            }
        }
        let productions = self.left_out.iter().filter_map(|glyph| Some((glyph.name.as_str(), glyph.production_name.as_deref()?)));
        Some(all.with_production_names(productions))
    }

    /// Whether the source has glyphs the font is made without.
    pub(crate) fn leaves_out(&self) -> bool {
        !self.left_out.is_empty()
    }

    /// Whether `name` stands for a glyph the font is made without.
    pub(crate) fn is_left_out(&self, name: &str) -> bool {
        self.left_out_names.contains(name)
    }

    /// Whether a glyph of the font or of its source is called `name`.
    pub(crate) fn knows(&self, name: &str) -> bool {
        self.has_name(name) || self.is_left_out(name)
    }

    /// The glyph `name` stands for, as its own name or as its production name.
    pub fn id(&self, name: &str) -> Option<GlyphId16> {
        self.ids.get(name).or_else(|| self.aliases.get(name)).map(|&id| GlyphId16::new(id))
    }

    /// Whether a glyph of the font is called `name`, by its own name.
    pub fn has_name(&self, name: &str) -> bool {
        self.ids.contains_key(name)
    }

    /// The names of the glyphs with a CID in `cids`, in CID order, those the font is made without
    /// among them.
    pub(crate) fn cid_names(&self, cids: RangeInclusive<u16>) -> impl Iterator<Item = &str> {
        let own = self.cids.range(cids.clone()).filter_map(|(cid, &id)| Some((*cid, self.name(GlyphId16::new(id))?)));
        let mut names: Vec<(u16, &str)> = own.chain(self.left_out_cids.range(cids).map(|(cid, name)| (*cid, name.as_str()))).collect();
        names.sort_by_key(|(cid, _)| *cid);
        names.into_iter().map(|(_, name)| name)
    }

    /// The name of the glyph whose production name is `name`, when no glyph is called `name`.
    pub(crate) fn alias(&self, name: &str) -> Option<&str> {
        self.aliases.get(name).and_then(|&id| self.name(GlyphId16::new(id)))
    }

    pub(crate) fn alias_names(&self) -> impl Iterator<Item = &str> {
        self.aliases.keys().map(String::as_str)
    }

    pub(crate) fn has_aliases(&self) -> bool {
        !self.aliases.is_empty()
    }

    /// Whether the font is CID-keyed.
    pub(crate) fn is_cid_keyed(&self) -> bool {
        !self.cids.is_empty()
    }

    /// The name of the glyph with `cid`, also of one the font is made without.
    pub(crate) fn cid_name(&self, cid: u16) -> Option<&str> {
        let own = self.cids.get(&cid).and_then(|&id| self.name(GlyphId16::new(id)));
        own.or_else(|| self.left_out_cids.get(&cid).map(String::as_str))
    }

    pub fn name(&self, id: GlyphId16) -> Option<&str> {
        self.names.get(usize::from(id.to_u16())).map(String::as_str)
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}
