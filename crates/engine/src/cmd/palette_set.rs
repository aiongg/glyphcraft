//! What a palette is called and which backgrounds it is for.
//!
//! Row: `colorPalette.setPalette`.
//!
//! The `Color Palettes` value takes the version 4 form, the only one that records either
//! (`palette::store_info`); the palette commands keep that form afterwards.

use std::sync::Arc;

use glyphcraft_color::palette::{self, COLOR_PALETTES_PARAM, MAX_NAME_CHARS, PaletteInfo};
use glyphcraft_model::ModelError;
use serde_json::{Value, json};

use super::palette::{current, index, owner};
use super::*;
use crate::EngineError;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "colorPalette.setPalette",
        "Set Palette",
        [],
        None,
        "{palette: number, name?: string (at most 256 characters; empty: no name), background?: \"any\"|\"light\"|\"dark\", master?: id} name a palette and say which backgrounds it is meant for; give `name`, `background` or both. CPAL version 1 writes them as the palette's label and type; `any` leaves the type out. The Color Palettes value takes the dictionary form that records this. With `master`, that master's own palettes (made from the font's when it has none) → {palette, name: string|null, background}",
        has_doc,
        set_palette
    )]
}

fn set_palette(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("colorPalette.setPalette", raw)?;
    let font = s.font()?;
    let master = owner(&p, font)?;
    let (stored, palettes) = current(&p, font, master.as_deref())?;
    let which = index(&p, "palette")?.ok_or_else(|| p.bad("`palette` is required"))?;
    let count = palettes.palettes().len();
    if which >= count {
        return Err(p.bad(format!("there is no palette {which}; the font has {count}, counted from 0")));
    }
    let (name, background) = (p.opt_str("name")?, p.opt_str("background")?);
    if name.is_none() && background.is_none() {
        return Err(p.bad("give `name`, `background` or both"));
    }
    let before = stored.map(palette::palette_info).unwrap_or_default().into_iter().nth(which).unwrap_or_default();
    let mut info: PaletteInfo = before.clone();
    if let Some(name) = name {
        let name = name.trim();
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(p.bad(format!("`name` holds at most {MAX_NAME_CHARS} characters")));
        }
        info.name = (!name.is_empty()).then(|| name.to_string());
    }
    if let Some(background) = background {
        (info.light, info.dark) = match background {
            "any" => (false, false),
            "light" => (true, false),
            "dark" => (false, true),
            other => return Err(p.bad(format!("`background` is any, light or dark, not `{other}`"))),
        };
    }
    let reply = json!({
        "palette": which,
        "name": info.name,
        "background": match (info.light, info.dark) {
            (true, false) => "light",
            (false, true) => "dark",
            _ => "any",
        },
    });
    if info == before {
        return Ok(reply);
    }
    let value = palette::store_info(stored, &palettes, which, &info);
    s.edit("Set Palette", |font| {
        match master.as_deref() {
            None => Arc::make_mut(&mut font.info).params.set(COLOR_PALETTES_PARAM, value),
            Some(id) => {
                let m = Arc::make_mut(&mut font.masters)
                    .iter_mut()
                    .find(|m| m.id == id)
                    .ok_or_else(|| EngineError::Model(ModelError::NoSuchMaster(id.to_string())))?;
                m.params.set(COLOR_PALETTES_PARAM, value);
            }
        }
        Ok(())
    })?;
    Ok(reply)
}
