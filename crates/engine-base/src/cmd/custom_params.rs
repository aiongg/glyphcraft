//! Part of `cmd::custom_params`: what more than one area uses of it.

use glyphcraft_fontinfo::Scope;
use glyphcraft_model::Font;

use super::*;

pub fn where_(scope: Scope, font: &Font, i: usize) -> String {
    match scope {
        Scope::Font => "the font".into(),
        Scope::Master => font.masters.get(i).map_or_else(|| format!("master #{i}"), |m| format!("master `{}`", font.master_label(m))),
        Scope::Instance => font.instances.get(i).map_or_else(|| format!("instance #{i}"), |m| format!("instance `{}`", m.name)),
    }
}
