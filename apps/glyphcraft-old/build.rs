//! Windows only: embed the app icon and version info (VERSIONINFO) into `glyphcraft.exe`.
//!
//! On every other target this does nothing. A missing resource compiler is a warning, so a cross-compile from macOS
//! or Linux still links, and an error with `GLYPHCRAFT_REQUIRE_WINRES=1`, which release builds set.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/app-icon/glyphcraft.ico");
    println!("cargo:rerun-if-env-changed=GLYPHCRAFT_REQUIRE_WINRES");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../assets/app-icon/glyphcraft.ico")
        .set("ProductName", "GlyphCraft")
        .set("FileDescription", "GlyphCraft font editor")
        .set("LegalCopyright", "Copyright (c) the GlyphCraft authors. MIT OR Apache-2.0.")
        .set("OriginalFilename", "glyphcraft.exe")
        .set("InternalName", "glyphcraft");
    if let Err(e) = res.compile() {
        let kind = if std::env::var("GLYPHCRAFT_REQUIRE_WINRES").as_deref() == Ok("1") { "error" } else { "warning" };
        println!("cargo::{kind}=glyphcraft.exe built without icon/version resources: {e}");
    }
}
