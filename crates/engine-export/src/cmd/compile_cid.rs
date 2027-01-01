//! The CID-keyed parameters of `font.compile` (M12.41; `glyphcraft_compile::cid`): the CMap files
//! named by `cidCmap`, `cidCmapV` and `cidMacCmap`, read here, and the Macintosh `cmap` ids. The compile
//! crate parses the files and uses them only when the font is CID-keyed. The Unicode Variation
//! Sequences file `uvsFile` is read here too and serves every font, and `cff.cidKeyed` (makeotf's
//! `-cn`) makes a font without a character collection CID-keyed.

use glyphcraft_compile::Options;
use glyphcraft_compile::cid::{CidOptions, MAX_CMAP_BYTES};
use glyphcraft_model::cid::Ros;
use serde_json::Value;

use crate::Result;
use crate::params::Params;

/// Fills `options.cid` from the parameters.
pub(super) fn read(p: &Params, options: &mut Options) -> Result<()> {
    let file = |key: &str| -> Result<Option<Vec<u8>>> {
        let Some(path) = p.opt_str(key)? else { return Ok(None) };
        let input = super::file_io::read_input_up_to(std::path::Path::new(path), MAX_CMAP_BYTES)?;
        if input.bytes.len() > MAX_CMAP_BYTES {
            return Err(p.bad(format!("`{key}`: {path} is larger than {MAX_CMAP_BYTES} bytes")));
        }
        Ok(Some(input.bytes))
    };
    let id = |key: &str| -> Result<Option<u16>> { Ok(p.opt_int(key, 0, 32_767)?.and_then(|v| u16::try_from(v).ok())) };
    options.cid = CidOptions {
        unicode_cmap: file("cidCmap")?,
        vertical_cmap: file("cidCmapV")?,
        mac_cmap: file("cidMacCmap")?,
        mac_script: id("cidMacScript")?,
        mac_language: id("cidMacLanguage")?,
        uvs: file("uvsFile")?,
        convert: cid_keyed(p)?,
        fontinfo: None,
        keys: keys(p)?,
    };
    Ok(())
}

/// `cidKeys`: `false` writes glyph names, whatever character list the font has.
pub(super) fn keys(p: &Params) -> Result<Option<bool>> {
    p.get("cidKeys").filter(|v| !v.is_null()).map(|_| p.bool_or("cidKeys", true)).transpose()
}

/// The registry of the Identity ordering, as CID-keyed fonts write it.
const IDENTITY_REGISTRY: &str = "Adobe"; // brand-ok: the CFF registry value

/// `cff.cidKeyed`: `true` is the Identity ordering, supplement 0, a string names the collection as
/// REGISTRY-ORDERING-SUPPLEMENT; `false` or `null` leaves the font as it is.
fn cid_keyed(p: &Params) -> Result<Option<Ros>> {
    let Some(group) = p.opt_object("cff")? else { return Ok(None) };
    match group.get("cidKeyed") {
        None | Some(Value::Null | Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(Ros { registry: IDENTITY_REGISTRY.into(), ordering: "Identity".into(), supplement: 0 })),
        Some(Value::String(text)) => Ros::parse(text).map(Some).ok_or_else(|| {
            p.bad(format!(
                "`cff.cidKeyed` `{text}` is not REGISTRY-ORDERING-SUPPLEMENT (letters, digits or `_` in the first two parts, joined by hyphens, the last a number up to {})",
                glyphcraft_model::cid::MAX_SUPPLEMENT
            ))
        }),
        Some(_) => Err(p.bad("`cff.cidKeyed` must be true, false or REGISTRY-ORDERING-SUPPLEMENT")),
    }
}
