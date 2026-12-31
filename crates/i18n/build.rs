//! Embeds the translation catalogs of this repository (`i18n/locales`) and, from a local checkout of craft-i18n in
//! `CRAFT_I18N_DIR`, the texts the Craft apps share. Without the checkout a shared text shows in English.
//! `CRAFT_I18N_REQUIRED=1` makes a missing one an error, for releases.

/// The name of the app's catalogs: `i18n/locales/<locale>/glyphcraft.tsv`.
const CATALOG: &str = "glyphcraft";
/// The catalogs of this repository, from the package's folder. Their rows win over the shared ones.
const OWN: &str = "../../i18n/locales";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // A source package leaves an empty folder out.
    let mut own = craft_i18n_build::Catalogs::new(CATALOG);
    if std::path::Path::new(OWN).is_dir() {
        own = own.app_dir(OWN);
    }
    if let Err(e) = own.write("craft_i18n.rs") {
        println!("cargo::error={e}");
    }
}
