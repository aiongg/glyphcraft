//! Embeds the translation catalogs of this repository (`i18n/locales`), and from local checkouts what is optional: the
//! texts the Craft apps share, from craft-i18n in `CRAFT_I18N_DIR`, and the interface faces of craft-fonts, from
//! `CRAFT_FONTS_DIR`. Without the first, a shared text shows in English; without the second, craft's and the system's fonts
//! draw the window. `CRAFT_I18N_REQUIRED=1` and `CRAFT_FONTS_REQUIRED=1` make a missing checkout an error, for releases.

/// The name of the app's catalogs: `i18n/locales/<locale>/glyphcraft.tsv`.
const CATALOG: &str = "glyphcraft";
/// The catalogs of this repository, from the package's folder. Their rows win over the shared ones.
const OWN: &str = "../../i18n/locales";

/// The scripts of the window's languages that ship with a face. Chinese and Japanese come from the system: a face for them
/// is large, and craft-fonts has none that is made for an interface.
const SCRIPTS: [&str; 3] = ["Arab", "Deva", "Hebr"];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if let Err(e) = craft_i18n_build::Catalogs::new(CATALOG).app_dir(OWN).write("craft_i18n.rs") {
        println!("cargo::error={e}");
    }
    if let Err(e) = craft_fonts_build::Embed::new().scripts(&SCRIPTS).write("craft_fonts.rs") {
        println!("cargo::error={e}");
    }
}
