//! The font information one export reads, worked out without drawing a glyph: what the levels
//! (font, masters, export) leave after interpolation, after a variable font setting took the
//! font's place, and after merging. It runs the code the compile runs, so an answer about an
//! export's parameters (`font.customParameters.effective`) cannot differ from the export.
//!
//! Rows: `fontInfo.customParameters.precedence`, `fontInfo.customParameters.masterInterpolation`,
//! `variableFontSetting.wholeFontParameters`.

use glyphcraft_model::{Font, GlyphTable, Kerning, Resolved, Target};

use crate::{CompileError, Options, instance_source, needs_instance_font, var};

/// One font an export writes.
#[derive(Clone, Debug, PartialEq)]
pub enum Build {
    /// A master or a static instance.
    Static(Target),
    /// The variable font of a setting (an index into `Font::instances`); `None` for the whole
    /// designspace.
    Variable(Option<usize>),
}

/// The information of one build. Neither font holds glyphs or kerning.
#[derive(Clone, Debug)]
pub struct Information {
    /// The font the compile resolves: interpolated for an instance between masters, and with the
    /// setting's parameters in place of the font's for a variable font. Stages that read a
    /// parameter from the font or from its master directly read it here.
    pub font: Font,
    /// `font` with its levels merged; [`Resolved::master`] is the master that counts (the origin
    /// master when the masters are interpolated, and for a variable font).
    pub resolved: Resolved,
    /// The masters were interpolated for a static instance.
    pub interpolated: bool,
}

impl Information {
    /// The information `build` of `font` reads. An error is one the export itself meets.
    pub fn of(font: &Font, build: &Build) -> Result<Self, CompileError> {
        let mut bare = font.clone();
        bare.glyphs = GlyphTable::from_glyphs(Vec::new());
        bare.kerning = std::sync::Arc::new(Kerning::default());
        match build {
            Build::Static(target) => {
                // Asked of the whole font: a glyph can be the reason to interpolate.
                let index = needs_instance_font(font, target);
                if let Some(index) = index {
                    bare = instance_source(&bare, index, &Options::default(), &mut Vec::new())?;
                }
                let resolved = bare.resolve(target)?;
                Ok(Self { font: bare, resolved, interpolated: index.is_some() })
            }
            Build::Variable(setting) => {
                let bare = var::setting_font(&bare, *setting).into_owned();
                let designspace = var::variable_designspace(&bare, *setting)?;
                let origin = designspace.origin().map(|m| m.id.clone()).ok_or(CompileError::NotYetImplemented("a designspace without an origin"))?;
                let resolved = bare.resolve(&Target::Master(origin))?;
                Ok(Self { font: bare, resolved, interpolated: false })
            }
        }
    }
}
