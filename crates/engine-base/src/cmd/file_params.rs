//! What a command declares about the files it touches: the parameters that hold paths, and
//! whether it writes to disk. The automation roots (`crate::file_access`) and the MCP server's
//! `--read-only` read these declarations, so every parameter a command reads a path from must be
//! declared here.

use serde::Serialize;

/// Whether a command reads or writes the file a parameter names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileAccess {
    Read,
    Write,
}

/// How a parameter's value holds its paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileForm {
    /// A path, or a list of paths.
    Path,
    /// Table items: `"TAG"` (no file), `"TAG=FILE"` (several comma-separated in one string), or
    /// `{tag, file?, from?: {font}}`, where `file` and `from.font` are paths. A list or one item.
    Tables,
    /// An open document's title, path or reference; anything else is a file read from disk. A list or one.
    Document,
    /// A path, or the data given inline as a list of objects, which hold no path.
    PathOrInline,
}

/// One parameter that holds a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FileParam {
    pub name: &'static str,
    pub access: FileAccess,
    pub form: FileForm,
    /// Values of the parameter that are not paths (`"nice"` for a list of names).
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub keywords: &'static [&'static str],
    /// A relative path is relative to the active document's folder (to the working directory
    /// for a document never saved), as the command reads it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_document: bool,
}

impl FileParam {
    /// A parameter naming a file or folder the command reads.
    pub const fn read(name: &'static str) -> Self {
        Self { name, access: FileAccess::Read, form: FileForm::Path, keywords: &[], from_document: false }
    }

    /// A parameter naming a file or folder the command writes (or stores as a place to write).
    pub const fn write(name: &'static str) -> Self {
        Self { name, access: FileAccess::Write, form: FileForm::Path, keywords: &[], from_document: false }
    }

    /// Sets [`FileParam::form`] to [`FileForm::Tables`].
    pub const fn tables(mut self) -> Self {
        self.form = FileForm::Tables;
        self
    }

    /// Sets [`FileParam::form`] to [`FileForm::Document`].
    pub const fn document(mut self) -> Self {
        self.form = FileForm::Document;
        self
    }

    /// Sets [`FileParam::form`] to [`FileForm::PathOrInline`].
    pub const fn or_inline(mut self) -> Self {
        self.form = FileForm::PathOrInline;
        self
    }

    /// Sets [`FileParam::from_document`].
    pub const fn from_document(mut self) -> Self {
        self.from_document = true;
        self
    }

    /// Sets [`FileParam::keywords`].
    pub const fn keywords(mut self, keywords: &'static [&'static str]) -> Self {
        self.keywords = keywords;
        self
    }
}
