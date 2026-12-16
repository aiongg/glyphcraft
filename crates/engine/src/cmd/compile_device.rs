//! `font.compile`'s `deviceTables` parameter: the `hdmx`, `LTSH` and `VDMX` tables computed from
//! the font's TrueType programs (`glyphcraft_compile::device_tables`).

use serde_json::Value;

use glyphcraft_compile::device_tables::{DeviceTableOptions, MAX_PPEM};

use crate::params::Params;
use crate::{EngineError, Result};

/// The keys of a `deviceTables` object.
const KEYS: [&str; 2] = ["tables", "hdmxSizes"];

/// `deviceTables`: `true` for all three tables with the default `hdmx` sizes, or
/// `{tables?: ["hdmx"|"LTSH"|"VDMX"], hdmxSizes?: [ppem]}`; `false` or absent for none.
pub(super) fn read(p: &Params) -> Result<Option<DeviceTableOptions>> {
    let group = match p.get("deviceTables") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => return Ok(None),
        Some(Value::Bool(true)) => return Ok(Some(DeviceTableOptions::default())),
        Some(Value::Object(group)) => group,
        Some(_) => return Err(p.bad("`deviceTables` is true, false or {tables?, hdmxSizes?}")),
    };
    if let Some(key) = group.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(EngineError::Unsupported(format!("`deviceTables.{key}`")));
    }
    let mut options = DeviceTableOptions::default();
    if let Some(v) = group.get("tables").filter(|v| !v.is_null()) {
        let list = v.as_array().ok_or_else(|| p.bad("`deviceTables.tables` is a list of hdmx, LTSH and VDMX"))?;
        options.hdmx = false;
        options.ltsh = false;
        options.vdmx = false;
        for item in list {
            match item.as_str() {
                Some("hdmx") => options.hdmx = true,
                Some("LTSH") => options.ltsh = true,
                Some("VDMX") => options.vdmx = true,
                _ => return Err(p.bad(format!("`deviceTables.tables` takes hdmx, LTSH and VDMX, not {item}"))),
            }
        }
        if !(options.hdmx || options.ltsh || options.vdmx) {
            return Err(p.bad("`deviceTables.tables` names no table"));
        }
    }
    if let Some(v) = group.get("hdmxSizes").filter(|v| !v.is_null()) {
        let list = v.as_array().ok_or_else(|| p.bad(format!("`deviceTables.hdmxSizes` is a list of pixel sizes from 1 to {MAX_PPEM}")))?;
        if list.is_empty() {
            return Err(p.bad("`deviceTables.hdmxSizes` is empty"));
        }
        let mut sizes = Vec::with_capacity(list.len().min(usize::from(MAX_PPEM)));
        for item in list {
            let size = item
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| *n >= 1)
                .ok_or_else(|| p.bad(format!("`deviceTables.hdmxSizes`: {item} is not a pixel size from 1 to {MAX_PPEM}")))?;
            if !sizes.contains(&size) {
                sizes.push(size);
            }
        }
        if !options.hdmx {
            return Err(p.bad("`deviceTables.hdmxSizes` needs hdmx in `deviceTables.tables`"));
        }
        options.hdmx_sizes = Some(sizes);
    }
    Ok(Some(options))
}
