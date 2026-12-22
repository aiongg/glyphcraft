//! GlyphCraft engine core (L5): the parts of the engine that need no session. The engine error
//! type, command parameters ([`params`]), the parser of their docs ([`params_doc`]), the user's settings ([`settings`]), the clock edits
//! are stamped with ([`clock`]), the panic guard every command runs under ([`guard`]) and the progress
//! and cancellation of a request ([`work`]).
//! `glyphcraft-engine` re-exports each of them at the same path.
#![forbid(unsafe_code)]

pub mod clock;
pub mod crash;
pub mod field_text;
pub mod guard;
pub mod params;
pub mod params_doc;
pub mod sample_strings;
pub mod settings;
pub mod work;

pub use clock::Clock;
use glyphcraft_model::Glyph;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("unknown command `{0}`")]
    UnknownCommand(String),
    #[error("the command tables are not installed")]
    NotInstalled,
    #[error("`{0}` is not available: {1}")]
    Disabled(String, String),
    #[error("{command}: {message}")]
    BadParams { command: String, message: String },
    #[error("glyph `{0}` is locked: unlock it to change it")]
    Locked(String),
    #[error("{0}")]
    Interaction(String),
    #[error("no document open")]
    NoDocument,
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Model(#[from] glyphcraft_model::ModelError),
    #[error(transparent)]
    Format(#[from] glyphcraft_format::FormatError),
    #[error(transparent)]
    Compile(glyphcraft_compile::CompileError),
    #[error(transparent)]
    Glyphs(#[from] glyphcraft_io_glyphs::GlyphsError),
    #[error(transparent)]
    Ufo(#[from] glyphcraft_io_ufo::UfoError),
    #[error(transparent)]
    Decompile(#[from] glyphcraft_decompile::DecompileError),
    #[error(transparent)]
    Settings(#[from] settings::SettingsError),
    #[error(transparent)]
    Tables(#[from] glyphcraft_tables::TablesError),
    #[error(transparent)]
    Proof(#[from] glyphcraft_proof::ProofError),
    #[error("{0}")]
    Io(String),
    #[error("not supported yet: {0}")]
    Unsupported(String),
    /// A command stopped by several problems at once. `message` is for a reader; `data` lists
    /// every problem for a caller that shows them one by one (`file.exportCheck` has the shape).
    #[error("{message}")]
    Problems { message: String, data: Box<serde_json::Value> },
    #[error("internal error (please report it): {0}")]
    Internal(String),
}

impl EngineError {
    /// What the error lists beside its message, when it lists anything.
    pub fn data(&self) -> Option<&serde_json::Value> {
        match self {
            EngineError::Problems { data, .. } => Some(data),
            _ => None,
        }
    }
}

impl From<glyphcraft_compile::CompileError> for EngineError {
    fn from(e: glyphcraft_compile::CompileError) -> Self {
        match e {
            glyphcraft_compile::CompileError::Cancelled => EngineError::Cancelled,
            e => EngineError::Compile(e),
        }
    }
}

pub type Result<T> = std::result::Result<T, EngineError>;

/// Refuses a locked glyph (decision 0004 item 7). Every editing command goes through it, by way
/// of [`params::Targets::edit_layer`] or directly; the engine's `Session::edit` enforces the
/// same rule on whatever a command changes.
pub fn check_unlocked(glyph: &Glyph) -> Result<()> {
    if glyph.info.locked { Err(EngineError::Locked(glyph.name.clone())) } else { Ok(()) }
}
