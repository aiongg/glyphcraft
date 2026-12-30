//! Where the fonts for every script are. `cargo fonts` uses this file too.

use std::path::PathBuf;

/// The folder of a person's own build, where `cargo fonts` puts them.
pub fn own() -> Option<PathBuf> {
    let from = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        return from("LOCALAPPDATA").map(|folder| folder.join("GlyphCraft Fonts"));
    }
    let home = from("HOME");
    if cfg!(target_os = "macos") {
        return home.map(|home| home.join("Library/Application Support/GlyphCraft Fonts"));
    }
    let data = from("XDG_DATA_HOME").filter(|folder| folder.is_absolute()).or_else(|| home.map(|home| home.join(".local/share")));
    data.map(|folder| folder.join("glyphcraft-fonts"))
}
