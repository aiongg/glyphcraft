//! Part of `cmd::font`: what more than one area uses of it.

use glyphcraft_geom::Shape as _;

use super::glyph_selector::{Rules, names_in};
use super::*;
use crate::params::Params;

/// The names the glyph list `key` picks out of any of `fonts`. An item that names nothing in a
/// font is not an error there: it may name a glyph of another font (`source.diff` compares two).
/// `None` when the list is not given.
pub fn selected_names(p: &Params, key: &str, fonts: &[&glyphcraft_model::Font]) -> Result<Option<std::collections::BTreeSet<String>>> {
    let Some(list) = p.opt_strings(key)? else { return Ok(None) };
    let mut names = std::collections::BTreeSet::new();
    for font in fonts {
        let (picked, _) = names_in(font, &list, Rules::WARN).map_err(|why| p.bad(format!("`{key}`: {why}")))?;
        names.extend(picked);
    }
    Ok(Some(names))
}
