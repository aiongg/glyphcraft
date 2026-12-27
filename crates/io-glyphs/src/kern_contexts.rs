//! Contextual kerning in versions 2 and 3, which have no key for it: the font's user data has it under
//! `com.glyphcraft.kerning.contextual`, as the UFO writer keeps it in a font's lib. The value is a list with
//! one `{context = "A V | T"; values = {<master id> = -10;};}` per context, in the font's order.
//!
//! Reading takes the key out of the user data in every version, as another app can save a version 3 file as
//! version 4 with its user data. Contexts that version 4's own key gives count before it. A value in another form
//! stays user data, with a warning.

use std::borrow::Cow;
use std::sync::Arc;

use glyphcraft_model::{Font, KernContext};
use glyphcraft_plist::{Dict, Num, Number, Str, Value};

use crate::path_attributes::put;
use crate::{list, string};

pub(crate) const KEY: &str = "com.glyphcraft.kerning.contextual";

fn write(contexts: &[KernContext]) -> Value {
    let item = |c: &KernContext| {
        let number = |(master, v): &(String, f64)| Some((Str::new(master.as_str()), Value::Number(Number::float(*v)?)));
        let values: Dict = c.values.iter().filter_map(number).collect();
        Value::Dict([(Str::new("context"), string(&c.context)), (Str::new("values"), Value::Dict(values))].into_iter().collect())
    };
    list(contexts.iter().map(item).collect())
}

fn read(value: &Value) -> Option<Vec<KernContext>> {
    let item = |v: &Value| {
        let d = v.as_dict().filter(|d| d.len() == 2)?;
        let number = |(master, v): &(Str, Value)| Some((master.as_str().to_string(), v.as_num().map(Num::as_f64).filter(|v| v.is_finite())?));
        let values = d.get("values")?.as_dict()?.entries.iter().map(number).collect::<Option<_>>()?;
        Some(KernContext { context: d.get("context")?.as_str()?.to_string(), values })
    };
    value.as_array()?.items.iter().map(item).collect()
}

/// The document as `version` writes it.
pub(crate) fn with_key(mut font: Cow<'_, Font>, version: u32) -> Cow<'_, Font> {
    if version < 4 && !font.kerning.context.is_empty() {
        let value = write(&font.kerning.context);
        put(&mut Arc::make_mut(&mut font.to_mut().info).user_data, KEY, value);
    }
    font
}

/// Takes the contexts out of the user data of a document that was read.
pub(crate) fn take(font: &mut Font, warnings: &mut Vec<String>) {
    let Some(value) = font.info.user_data.get(KEY) else { return };
    let Some(contexts) = read(value) else {
        warnings.push(format!("the font: `{KEY}` does not hold contextual kerning and stays user data"));
        return;
    };
    Arc::make_mut(&mut font.info).user_data.0.entries.retain(|(k, _)| k.as_str() != KEY);
    if font.kerning.context.is_empty() && !contexts.is_empty() {
        Arc::make_mut(&mut font.kerning).context = contexts;
    }
}
