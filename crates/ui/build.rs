//! Embeds the translation catalogs of this repository (`i18n/locales`), and from local checkouts what is optional: the
//! texts the Craft apps share, from craft-i18n in `CRAFT_I18N_DIR`, and craft-fonts' faces from `CRAFT_FONTS_DIR`, with the
//! Chinese and Japanese interface faces cut to the characters the catalogs use. Without the first, a shared text shows in
//! English; without the second, craft's and the system's fonts draw the window. `CRAFT_I18N_REQUIRED=1` and
//! `CRAFT_FONTS_REQUIRED=1` make a missing checkout an error, for releases.

/// The name of the app's catalogs: `i18n/locales/<locale>/glyphcraft.tsv`.
const CATALOG: &str = "glyphcraft";
/// The catalogs of this repository, from the package's folder. Their rows win over the shared ones.
const OWN: &str = "../../i18n/locales";

/// The scripts of the window's languages that craft's own face lacks. A checkout of craft-fonts without an interface face for
/// Chinese or Japanese (role `ui` in its manifest) gives a warning, and the system's font draws that language.
const SCRIPTS: [&str; 6] = ["Arab", "Deva", "Hans", "Hant", "Hebr", "Jpan"];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // A source package leaves an empty folder out.
    let mut own = craft_i18n_build::Catalogs::new(CATALOG);
    if std::path::Path::new(OWN).is_dir() {
        own = own.app_dir(OWN);
    }
    let locales = match own.write("craft_i18n.rs") {
        Ok(locales) => locales,
        Err(e) => {
            println!("cargo::error={e}");
            Vec::new()
        }
    };
    let catalogs: Vec<std::path::PathBuf> = locales.iter().flat_map(|l| l.files()).map(Into::into).collect();
    let offered = |face: &craft_fonts_build::ManifestEntry| face.scripts.iter().any(|script| SCRIPTS.contains(&script.as_str()));
    if let Err(e) = craft_fonts_build::Embed::new().subset_to(catalogs).filter(offered).write("craft_fonts.rs") {
        println!("cargo::error={e}");
    }
}
