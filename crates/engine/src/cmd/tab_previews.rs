//! The preview settings of an Edit View tab: what its Preview Area and its Preview Panel draw the line in, Invert, Flip,
//! Blur, the sideways shift and Always Center Active Glyph. `preview.line` and `preview.render` take each parameter
//! that is left out from them while the tab shows ([`from_showing_tab`]).

use std::collections::BTreeMap;

use glyphcraft_fontinfo::target;
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use super::preview::{MAX_BLUR, MAX_RENDER_GLYPHS};
use super::preview_line::{instance_key, is_static};
use super::tabs::{current_tab, preview_json};
use super::*;
use crate::edit_tabs::{Preview, PreviewSettings, Shows, edited_glyph};
use crate::params::Params;
use crate::prelude::*;
use crate::text_session::WritingDirection;

/// Farthest a preview line is shifted sideways, in screen points.
const MAX_OFFSET: f64 = 1.0e6;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "preview.setInstance",
            "Preview Instance",
            [],
            None,
            "{target?: \"area\" | \"panel\" (default area), instance: name | index | \"master\" | \"all\" | \"location\", location?: {axis tag: internal value} (with \"location\": where; axes not named stand at the origin master)} choose what the tab's preview draws: a static instance (by name, `#n` or index from 0), interpolated as its static instance would be; \"master\" (the dash) for the current master, following each master switch; \"all\" for the edited glyph once per visible instance; \"location\" for a location of its own (in a window, the one view.setLocation sets). An instance of one of these names is given by index → {shows, instance?, location?, invert, flip, blur, offset, alwaysCenter}",
            has_doc,
            set_instance
        ),
        cmd!(
            "preview.showAllInstances",
            "Show All Instances",
            [],
            None,
            "{target?: \"area\" | \"panel\" (default area)} draw the edited glyph once for every static instance whose eye is on (preview.toggleInstanceVisibility), side by side, instead of the text → {shows, invert, flip, blur, offset, alwaysCenter}",
            has_doc,
            |s, v| change(s, v, "preview.showAllInstances", |_, _, settings| {
                settings.shows = Shows::All;
                Ok(())
            })
        ),
        cmd!(
            "preview.invert",
            "Invert",
            [],
            None,
            "{target?: \"area\" | \"panel\" (default area), on?: bool} light text on a dark ground instead of dark on light (omitted: toggle) → {shows, instance?, location?, invert, flip, blur, offset, alwaysCenter}",
            has_doc,
            |s, v| change(s, v, "preview.invert", |p, _, settings| flip_flag(p, &mut settings.invert))
        ),
        cmd!(
            "preview.flip",
            "Flip",
            [],
            None,
            "{target?: \"area\" | \"panel\" (default area), on?: bool} draw the preview upside down (omitted: toggle) → {shows, instance?, location?, invert, flip, blur, offset, alwaysCenter}",
            has_doc,
            |s, v| change(s, v, "preview.flip", |p, _, settings| flip_flag(p, &mut settings.flip))
        ),
        cmd!(
            "preview.setBlur",
            "Blur",
            [],
            None,
            "{target?: \"area\" | \"panel\" (default area), amount: points} blur the preview by `amount` screen points, held to 0..10; 0 is sharp → {shows, instance?, location?, invert, flip, blur, offset, alwaysCenter}",
            has_doc,
            |s, v| change(s, v, "preview.setBlur", |p, _, settings| {
                settings.blur = finite(p, "amount")?.ok_or_else(|| p.bad("give `amount` (screen points, 0 to 10)"))?.clamp(0.0, MAX_BLUR);
                Ok(())
            })
        ),
        cmd!(
            "preview.alwaysCenterActiveGlyph",
            "Always Center Active Glyph",
            [],
            None,
            "{target?: \"area\" | \"panel\" (default area), on?: bool} on: the edited glyph stays in the middle of the preview; off: the text keeps flush with the left edge (right edge for right-to-left text) where it fits, and fills the width where it does not (omitted: toggle) → {shows, instance?, location?, invert, flip, blur, offset, alwaysCenter}",
            has_doc,
            |s, v| change(s, v, "preview.alwaysCenterActiveGlyph", |p, _, settings| flip_flag(p, &mut settings.always_center))
        ),
        cmd!(
            "preview.setOffset",
            "Scroll Preview",
            [],
            None,
            "{target?: \"area\" | \"panel\" (default area), x?: points, dx?: points} shift the preview line sideways to `x` screen points from where it would sit, or by `dx` more → {shows, instance?, location?, invert, flip, blur, offset, alwaysCenter}",
            has_doc,
            |s, v| change(s, v, "preview.setOffset", |p, _, settings| {
                let x = match (finite(p, "x")?, finite(p, "dx")?) {
                    (Some(_), Some(_)) => return Err(p.bad("give `x` or `dx`, not both")),
                    (Some(x), None) => x,
                    (None, Some(dx)) => settings.offset + dx,
                    (None, None) => return Err(p.bad("give `x` or `dx` (screen points)")),
                };
                settings.offset = x.clamp(-MAX_OFFSET, MAX_OFFSET);
                Ok(())
            })
        ),
    ]
}

/// The number at `key`, refused when it is not finite.
fn finite(p: &Params, key: &str) -> Result<Option<f64>> {
    match p.opt_f64(key)? {
        Some(n) if !n.is_finite() => Err(p.bad(format!("`{key}` must be a finite number"))),
        n => Ok(n),
    }
}

/// Which preview the parameter `key` names; the Preview Area when it is left out.
fn which(p: &Params, key: &str) -> Result<Preview> {
    match p.opt_str(key)? {
        None | Some("area") => Ok(Preview::Area),
        Some("panel") => Ok(Preview::Panel),
        Some(other) => Err(p.bad(format!("`{key}` must be \"area\" or \"panel\", got \"{}\"", other.chars().take(16).collect::<String>()))),
    }
}

/// Changes the settings `target` names in the tab that shows (while Font View shows, the tab shown last) and reports
/// them.
fn change(s: &mut Session, v: &Value, id: &'static str, change: impl FnOnce(&Params, &Font, &mut PreviewSettings) -> Result<()>) -> Result<Value> {
    let p = Params::new(id, v)?;
    let preview = which(&p, "target")?;
    let tab = current_tab(s, &p)?;
    let font = s.doc()?.font.clone();
    s.change_tabs(|tabs| {
        let settings = tabs.tab_mut(tab).ok_or_else(|| p.bad("the tab is gone"))?.preview_mut(preview);
        change(&p, &font, settings)?;
        Ok(preview_json(settings))
    })
}

fn flip_flag(p: &Params, flag: &mut bool) -> Result<()> {
    *flag = p.bool_or("on", !*flag)?;
    Ok(())
}

fn set_instance(s: &mut Session, v: &Value) -> Result<Value> {
    change(s, v, "preview.setInstance", |p, font, settings| {
        let given = p.get("instance").ok_or_else(|| p.bad("give `instance`: a name, an index, \"master\", \"all\" or \"location\""))?;
        if p.get("location").is_some() && given != "location" {
            return Err(p.bad("`location` goes with `instance: \"location\"`"));
        }
        settings.shows = match given.as_str() {
            Some("master") => Shows::Master,
            Some("all") => Shows::All,
            Some("location") => Shows::Location(location(p, font)?),
            _ => {
                let at = target::parse(given).and_then(|r| target::instance(font, &r)).map_err(|e| p.bad(format!("`instance`: {e}")))?;
                if !is_static(font, at) {
                    return Err(p.bad(format!("`{}` is a variable font setting; the preview shows static instances", instance_key(font, at))));
                }
                Shows::Instance(instance_key(font, at))
            }
        };
        Ok(())
    })
}

/// The location `location` gives, by axis tag.
fn location(p: &Params, font: &Font) -> Result<BTreeMap<String, f64>> {
    if font.axes.is_empty() {
        return Err(p.bad("the font has no axes: there is no location to show"));
    }
    let mut out = BTreeMap::new();
    for (tag, value) in p.opt_object("location")?.into_iter().flatten() {
        if !font.axes.iter().any(|a| a.tag == *tag) {
            return Err(p.bad(format!("`location`: the font has no axis `{}`", tag.chars().take(16).collect::<String>())));
        }
        let value = value.as_f64().filter(|n| n.is_finite()).ok_or_else(|| p.bad(format!("`location.{tag}` must be a finite number")))?;
        out.insert(tag.clone(), value);
    }
    Ok(out)
}

/// The parameters that say what a preview's line is drawn in.
const PLACE: &[&str] = &["master", "instance", "location", "target", "layer", "layers"];

/// Whether the parameters of `preview.line` or `preview.render` leave the text or what it is drawn in to the tab that shows
/// ([`CommandSpec::showing_tab`]). With both given only the look (`invert`, `flip`, `blur`) can be left out.
pub(super) fn leaves_out(params: &Value) -> bool {
    let given = |keys: &[&str]| keys.iter().any(|key| params.get(*key).is_some_and(|value| !value.is_null()));
    !given(&["text", "glyphs", "layer"]) || !given(PLACE)
}

/// Which query asks [`from_showing_tab`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Asks {
    Line,
    Render,
}

/// The parameters of `preview.line` or `preview.render` with what they leave out taken from the showing Edit View tab,
/// and the warnings that gives. Without a showing tab they stay as they are. `settings` names the tab's preview.
///
/// - Neither `text` nor `glyphs` (nor a render's `layer`): the tab's text, with its direction, features and Localized
///   Forms, each unless given.
/// - No `master`, `instance`, `location` and no line `target` (nor a render's layers): what the tab's preview shows.
/// - A render's `invert`, `flip` and `blur`.
///
/// The tab of a window is there only while the window hands it over ([`Session::lend_tab`]); without it the call is refused
/// when it [`leaves_out`] the text or the place, and else has its own look or the plain one.
pub(super) fn from_showing_tab(s: &Session, id: &'static str, v: &Value, asks: Asks) -> Result<(Value, Vec<String>)> {
    let p = Params::new(id, v)?;
    let preview = which(&p, "settings")?;
    let mut warnings = Vec::new();
    let given = |key: &str| p.get(key).is_some();
    if s.tabs_are_the_windows() && !leaves_out(v) {
        return Ok((v.clone(), warnings));
    }
    let Some(name) = s.shown_tab(id)? else { return Ok((v.clone(), warnings)) };
    let (Some(tab), font) = (s.edit_tab(&name), s.font()?) else { return Ok((v.clone(), warnings)) };
    let settings = tab.preview(preview);
    let mut out = v.as_object().cloned().unwrap_or_default();

    let own_place = PLACE.iter().any(|key| given(key));
    if !own_place {
        place(font, tab.current_master(font).map(|m| m.id.as_str()), &settings.shows, asks, &mut out, &mut warnings);
    }
    let all = out.get("target").and_then(Value::as_str) == Some("all");
    if let Some(text) = s.text_session(&name).filter(|_| !given("text") && !given("glyphs") && !given("layer")) {
        let glyphs: Vec<&str> = if all {
            edited_glyph(text).into_iter().collect()
        } else {
            (0..text.text.len()).filter_map(|i| text.text.item_glyph(i)).filter(|g| font.glyph(g).is_some()).take(MAX_RENDER_GLYPHS).collect()
        };
        out.insert("glyphs".into(), json!(glyphs));
        let mut fill = |key: &str, value: Value| {
            if !given(key) {
                out.insert(key.into(), value);
            }
        };
        fill("direction", json!(if text.direction == WritingDirection::Rtl { "rtl" } else { "ltr" }));
        if !all {
            fill("features", json!(text.features.active));
            if text.features.localized && !given("script") && !given("language") {
                fill("script", json!(text.features.script.as_deref().unwrap_or("DFLT")));
                fill("language", json!(text.features.language.as_deref().unwrap_or("dflt")));
            }
        }
    }
    if asks == Asks::Render {
        for (key, value) in [("invert", json!(settings.invert)), ("flip", json!(settings.flip)), ("blur", json!(settings.blur))] {
            if !given(key) {
                out.insert(key.into(), value);
            }
        }
    }
    Ok((Value::Object(out), warnings))
}

/// Puts what `shows` says into the parameters `out`: the master `master` when an instance or a location is gone.
fn place(font: &Font, master: Option<&str>, shows: &Shows, asks: Asks, out: &mut Map<String, Value>, warnings: &mut Vec<String>) {
    match shows {
        Shows::Instance(name) => {
            let found = target::parse(&json!(name)).and_then(|r| target::instance(font, &r)).ok().filter(|at| is_static(font, *at));
            if let Some(at) = found {
                out.insert("instance".into(), json!(at));
                return;
            }
            warnings.push(format!("the font no longer has the instance `{name}`: the current master is shown"));
        }
        Shows::Location(at) if !font.axes.is_empty() => {
            // An axis removed since keeps nothing.
            let kept: Map<String, Value> =
                at.iter().filter(|(tag, _)| font.axes.iter().any(|a| a.tag == **tag)).map(|(tag, value)| (tag.clone(), json!(value))).collect();
            out.insert("location".into(), Value::Object(kept));
            return;
        }
        Shows::All if asks == Asks::Line => {
            out.insert("target".into(), json!("all"));
        }
        Shows::All => warnings.push("all instances side by side are drawn from preview.line: the current master is shown".into()),
        Shows::Master | Shows::Location(_) => {}
    }
    if let Some(master) = master {
        out.insert("master".into(), json!(master));
    }
}
