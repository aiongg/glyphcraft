//! What a renderer draws the two document views with, headless (`appearance.resolve`): the light or dark colour set,
//! Always use Light Mode, and the master's background parameters.

use serde_json::{Map, Value, json};

use super::font_view_rows::master_id;
use super::*;
use crate::color::export::master_color;
use crate::color::palette::Rgba;
use crate::params::Params;
use crate::settings::{COLOR_PREFIX, color_ids};

/// The master custom parameters that colour the Edit View canvas while their master is the one shown.
const BACKGROUND: &str = "Master Background Color";
const BACKGROUND_DARK: &str = "Master Background Color Dark";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "appearance.resolve",
        "Resolve Appearance",
        [],
        None,
        "{view: \"fontView\"|\"editView\", dark?: bool (the system is in dark mode; default false), master?: ref (the master shown; default the first)} how a view is drawn → {dark (false under Always use Light Mode for that view), colors: {item: \"#rrggbb\"|\"#rrggbbaa\"} (that appearance's set), canvas (colors.canvas, under the master's Master Background Color or its Dark form in Edit View), handleSize: \"small\"|\"regular\"|\"large\", guideOpacity: {metricLines, zones, localGuides, globalGuides, hintBands} (percent)}",
        always,
        resolve
    )]
}

fn resolve(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("appearance.resolve", v)?;
    let (light_setting, edit_view) = match p.str("view")? {
        "fontView" => ("appearance.alwaysLightModeFontView", false),
        "editView" => ("appearance.alwaysLightModeEditView", true),
        _ => return Err(p.bad("`view` must be \"fontView\" or \"editView\"")),
    };
    let dark = p.bool_or("dark", false)? && !s.settings().get_bool(light_setting).unwrap_or(false);
    // Without a document there is no master to read, unless one was named.
    let background = match s.font() {
        Ok(font) => {
            let id = master_id(&p, font)?;
            let name = if dark { BACKGROUND_DARK } else { BACKGROUND };
            font.masters.iter().find(|m| m.id == id).and_then(|m| m.params.get(name)).and_then(master_color)
        }
        Err(e) if p.get("master").is_some() => return Err(e),
        Err(_) => None,
    };

    let settings = s.settings();
    let mode = if dark { ".dark" } else { ".light" };
    let colors: Map<String, Value> = color_ids()
        .filter_map(|id| {
            let item = id.strip_prefix(COLOR_PREFIX)?.strip_suffix(mode)?;
            let value = settings.get(id).ok()?;
            Some((item.to_string(), json!(value.as_str()?.to_ascii_lowercase())))
        })
        .collect();
    let base = colors.get("canvas").and_then(Value::as_str).unwrap_or_default();
    let canvas = match (background, Rgba::parse_hex(base)) {
        (Some(over), Some(under)) if edit_view => hex(composite(over, under)),
        _ => base.to_string(),
    };
    Ok(json!({
        "dark": dark,
        "colors": colors,
        "canvas": canvas,
        "handleSize": settings.get("appearance.handleSize").unwrap_or(Value::Null),
        "guideOpacity": settings.guide_opacities(),
    }))
}

/// `over` painted on `under`, neither premultiplied.
fn composite(over: Rgba, under: Rgba) -> Rgba {
    let (a, b) = (u32::from(over.a), u32::from(under.a));
    // Alpha and channels in units of 1/255², so whole numbers stay exact.
    let kept = b * (255 - a);
    let total = a * 255 + kept;
    let channel = |o: u8, u: u8| {
        let sum = u32::from(o) * a * 255 + u32::from(u) * kept;
        u8::try_from((sum + total / 2).checked_div(total).unwrap_or(0)).unwrap_or(u8::MAX)
    };
    Rgba {
        r: channel(over.r, under.r),
        g: channel(over.g, under.g),
        b: channel(over.b, under.b),
        a: u8::try_from((total + 127) / 255).unwrap_or(u8::MAX),
    }
}

/// `#rrggbb`, with the alpha appended when the colour is not opaque.
fn hex(c: Rgba) -> String {
    let rgb = format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b);
    if c.a == u8::MAX { rgb } else { format!("{rgb}{:02x}", c.a) }
}
