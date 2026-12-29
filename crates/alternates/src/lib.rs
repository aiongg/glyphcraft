//! 22.2.18 Contextual Alternates: every rule of `calt` in one window. A rule is a row of columns, Left, Changes and Right,
//! and it is stored as feature code only (`docs/spec/12-feature-code.md` § 14).
#![forbid(unsafe_code)]

mod change;
mod changes;
mod column;
mod draw;
mod list;
mod model;
mod past;
mod picker;
mod window;
mod words;

use glyphcraft_kit::PartDef;

pub const PARTS: &[PartDef] = &[PartDef::new("22.2.18", || Box::<window::Alternates>::default())];
