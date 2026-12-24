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
pub mod language_list;
pub mod params;
pub mod params_doc;
pub mod sample_strings;
pub mod settings;
pub mod word_lists;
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
    /// A file could not be written, or an operation on files was refused.
    #[error("{0}")]
    Io(String),
    /// An input could not be read or is not a supported format: the command line's exit status 3
    /// (`cli.global.exitCodes`).
    #[error("{0}")]
    Input(String),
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
    /// Whether an input could not be read or is not a supported format. Only the decompiler reads
    /// and never writes, so its errors count as they are.
    pub fn is_input(&self) -> bool {
        matches!(self, EngineError::Input(_) | EngineError::Decompile(_))
    }

    /// Whether a tool whose part has not landed refused: a failed run, not an unreadable input.
    pub fn is_not_built(&self) -> bool {
        matches!(self, EngineError::Tables(glyphcraft_tables::TablesError::NotBuilt(_)))
    }

    /// This error as met while reading an input: what a file, format or table error says becomes
    /// an [`EngineError::Input`] with the same message. Other errors stay, and so does a table
    /// error about the options (a face the file does not have) or about a tool not built yet: the
    /// input itself is readable.
    #[must_use]
    pub fn reading(self) -> Self {
        match self {
            EngineError::Io(message) => EngineError::Input(message),
            e @ EngineError::Tables(glyphcraft_tables::TablesError::BadOptions(_) | glyphcraft_tables::TablesError::NotBuilt(_)) => e,
            e @ (EngineError::Format(_) | EngineError::Glyphs(_) | EngineError::Ufo(_) | EngineError::Decompile(_) | EngineError::Tables(_)) => {
                EngineError::Input(e.to_string())
            }
            other => other,
        }
    }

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
