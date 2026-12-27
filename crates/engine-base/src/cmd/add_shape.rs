//! Part of `cmd::add_shape`: what more than one area uses of it.

use std::collections::HashSet;

use glyphcraft_model::Shape;
use serde_json::Value;

use super::*;
use crate::params::Params;

/// Which glyphs give up what is at the place: the parameter `replace`.
pub enum Replace {
    All(bool),
    These(HashSet<String>),
}

impl Replace {
    /// `glyphs` are the glyphs the command names.
    pub fn parse(p: &Params, glyphs: &[String]) -> Result<Replace> {
        match p.get("replace") {
            None => Ok(Replace::All(false)),
            Some(Value::Bool(all)) => Ok(Replace::All(*all)),
            Some(Value::Array(_)) => {
                let names: HashSet<String> = p.strings("replace")?.into_iter().map(str::to_string).collect();
                match names.iter().find(|name| !glyphs.contains(name)) {
                    Some(name) => Err(p.bad(format!("`replace`: `{name}` is not among `glyphs`"))),
                    None => Ok(Replace::These(names)),
                }
            }
            Some(_) => Err(p.bad("`replace` must be true, false or a list of glyph names")),
        }
    }

    pub fn takes(&self, glyph: &str) -> bool {
        match self {
            Replace::All(all) => *all,
            Replace::These(names) => names.contains(glyph),
        }
    }
}
