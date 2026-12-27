//! Part of `cmd::project`: what more than one area uses of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_fontinfo::target;
use glyphcraft_model::{Font, Instance};
use serde_json::{Map, json};

use super::*;
use crate::EngineError;
use crate::params::Params;
use crate::project::ProjectData;

/// A file-path parameter, made absolute.
pub fn path_param(p: &Params, key: &str) -> Result<PathBuf> {
    let text = p.str(key)?;
    glyphcraft_format::project::check_path(&format!("`{key}`"), text).map_err(|m| p.bad(m))?;
    Ok(crate::project::absolute(Path::new(text)))
}

pub fn with_project(s: &Session, i: usize, mut result: Map<String, Value>) -> Result<Value> {
    result.insert("project".into(), s.project_at(i)?.summary());
    Ok(Value::Object(result))
}

/// A warning when instances have coordinates on more axes than `font` has: they are kept, and those past the font's
/// axes are not used.
pub fn axis_warning(font: &Font, instances: &[Instance]) -> Option<String> {
    let longer: Vec<&str> = instances.iter().filter(|i| i.location.len() > font.axes.len()).map(target::instance_name).collect();
    let (first, more) = (longer.first()?, longer.len().saturating_sub(1));
    let who = if more == 0 { format!("the instance {first} has") } else { format!("the instance {first} and {more} more have") };
    Some(format!("{who} coordinates on more axes than the linked font ({}); check the Axes Coordinates", font.axes.len()))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn open_project(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("project.open", v)?;
    let path = path_param(&p, "path")?;
    if let Ok(i) = s.find_project(Some(&json!(path.to_string_lossy()))) {
        let data = ProjectData::clone(&s.project_at(i)?.data);
        s.update_project(i, data, None)?;
        let mut out = Map::new();
        out.insert("alreadyOpen".into(), json!(true));
        out.insert("warnings".into(), json!([]));
        return with_project(s, i, out);
    }
    let stored = crate::project::read_file(&path)?;
    let mut data = crate::project::from_stored(stored, Some(&path));
    let mut warnings = Vec::new();
    let font = match &data.font {
        Some(font_path) => match crate::project::read_font(font_path) {
            Ok((font, mut w)) => {
                warnings.append(&mut w);
                warnings.extend(crate::project::adopt_axes(&mut data, &font));
                warnings.extend(axis_warning(&font, &data.instances));
                Some(Arc::new(font))
            }
            Err(e) => {
                warnings.push(e.to_string());
                None
            }
        },
        None => None,
    };
    let i = s.push_project(data, Some(path), font)?;
    let mut out = Map::new();
    out.insert("alreadyOpen".into(), json!(false));
    out.insert("warnings".into(), json!(warnings));
    with_project(s, i, out)
}

#[cfg(target_arch = "wasm32")]
pub(super) fn open_project(_: &mut Session, _: &Value) -> Result<Value> {
    Err(EngineError::Unsupported("opening a project file in the browser".into()))
}
