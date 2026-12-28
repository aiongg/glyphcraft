//! Embeds the two faces the window is written in, Source Sans 3 Regular and Semibold, from the checkout of craft-fonts that
//! `CRAFT_FONTS_DIR` names. Without one the build warns and the window is written in craft's own face. `craft-fonts-build` offers only the faces
//! of craft-fonts' main manifest, where the ones for Latin don't stand.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const FOLDER: &str = "CRAFT_FONTS_DIR";
const REQUIRED: &str = "CRAFT_FONTS_REQUIRED";
const FACES: [&str; 2] = ["fonts/source-sans-3/SourceSans3-Regular.ttf", "fonts/source-sans-3/SourceSans3-Semibold.ttf"];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed={FOLDER}");
    println!("cargo::rerun-if-env-changed={REQUIRED}");
    let folder = std::env::var_os(FOLDER).filter(|folder| !folder.is_empty()).map(PathBuf::from);
    let faces = folder.as_deref().and_then(faces);
    if faces.is_none() {
        let missing =
            format!("the window is written in Inter, not in Source Sans 3: set {FOLDER} to a checkout of craft-fonts with {}", FACES.join(" and "));
        if std::env::var(REQUIRED).is_ok_and(|required| required == "1") {
            println!("cargo::error={missing}");
        } else {
            println!("cargo::warning={missing}");
        }
    }
    let Some(out) = std::env::var_os("OUT_DIR") else {
        println!("cargo::error=OUT_DIR is not set");
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&out).join("faces.rs"), faces.unwrap_or_else(|| "None".to_owned())) {
        println!("cargo::error=faces.rs: {error}");
    }
}

/// The expression with the bytes of both faces, `None` when one is missing.
fn faces(folder: &Path) -> Option<String> {
    let mut written = "Some([".to_owned();
    for face in FACES {
        let path = folder.join(face);
        println!("cargo::rerun-if-changed={}", path.display());
        let path = path.canonicalize().ok().filter(|path| path.is_file())?;
        write!(written, "include_bytes!({:?}), ", path.to_str()?).ok()?;
    }
    Some(written + "])")
}
