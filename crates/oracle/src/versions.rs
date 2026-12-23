//! Which build of a reference compiler a run compares with.
//!
//! GlyphCraft's readers follow the tests of fontc and glyphsLib at the commits pinned in
//! `xtask/corpus.toml`, and both name a development build as they name the release before it. So
//! the commit is read from what the installer left beside the tool: Cargo's `.crates.toml`, or
//! the `direct_url.json` of a Python package.

use std::path::Path;
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::tools::Oracle;

/// The corpus pins.
const PINS: &str = include_str!("../../../xtask/corpus.toml");
/// The packages whose versions decide what fontmake writes.
const PYTHON_PACKAGES: [&str; 4] = ["fontmake", "glyphslib", "ufo2ft", "fonttools"];
/// Most bytes read of an installer's record.
const MAX_RECORD: u64 = 4 << 20;
/// Most entries looked at in a folder.
const MAX_ENTRIES: usize = 10_000;

/// One program or library a reference build runs.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Component {
    pub name: String,
    /// As the installer or the tool names it.
    pub version: Option<String>,
    /// The commit it was installed from; none for a published release or an unknown build.
    pub commit: Option<String>,
    /// The commit `xtask/corpus.toml` pins, for a component it pins.
    pub pinned: Option<String>,
}

impl Component {
    fn new(name: &str) -> Self {
        Component { name: name.into(), version: None, commit: None, pinned: pin(name) }
    }

    /// `name version (commit)`.
    fn label(&self) -> String {
        let version = self.version.as_deref().unwrap_or("of unknown version");
        match &self.commit {
            Some(c) => format!("{} {version} ({})", self.name, short(c)),
            None => format!("{} {version}", self.name),
        }
    }
}

/// The reference compiler of a run.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tool {
    pub components: Vec<Component>,
    /// One for each component that is not known to be the build `xtask/corpus.toml` pins.
    pub warnings: Vec<String>,
}

impl Tool {
    /// The components on one line.
    pub fn label(&self) -> String {
        self.components.iter().map(Component::label).collect::<Vec<_>>().join(", ")
    }
}

/// What is known of the build at `tool`, a path [`crate::tools::locate`] found.
pub fn describe(oracle: Oracle, tool: &Path) -> Tool {
    // An installer may put a link to the tool on `PATH`.
    let real = std::fs::canonicalize(tool).unwrap_or_else(|_| tool.to_path_buf());
    let components = match oracle {
        Oracle::Fontc => vec![fontc(&real)],
        Oracle::Fontmake => python(&real),
    };
    let warnings = components.iter().filter_map(warning).collect();
    Tool { components, warnings }
}

fn warning(c: &Component) -> Option<String> {
    let pinned = c.pinned.as_deref()?;
    if c.commit.as_deref() == Some(pinned) {
        return None;
    }
    let what = if c.commit.is_some() { "is not" } else { "is not known to be" };
    Some(format!("{} {what} the build xtask/corpus.toml pins ({}); differences may be the reference's age", c.label(), short(pinned)))
}

fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

/// The commit the corpus list pins for `name`, when it names a component of [`PYTHON_PACKAGES`]
/// whose sources our readers follow, or fontc.
fn pin(name: &str) -> Option<String> {
    if !matches!(name, "fontc" | "glyphslib") {
        return None;
    }
    let table: toml::Table = toml::from_str(PINS).ok()?;
    let rows = table.get("corpus")?.as_array()?;
    let row = rows.iter().find(|r| r.get("name").and_then(|n| n.as_str()) == Some(name))?;
    row.get("commit")?.as_str().map(str::to_string)
}

fn fontc(tool: &Path) -> Component {
    let mut c = Component::new("fontc");
    let record = tool.parent().and_then(Path::parent).and_then(|root| read(&root.join(".crates.toml")));
    if let Some((version, commit)) = record.as_deref().and_then(|text| cargo_install(text, "fontc")) {
        c.version = Some(version);
        c.commit = commit;
        return c;
    }
    let printed = Command::new(tool).arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).output();
    c.version = printed.ok().filter(|o| o.status.success()).and_then(|o| {
        let text = String::from_utf8_lossy(&o.stdout);
        text.lines().next()?.split_whitespace().nth(1).map(str::to_string)
    });
    c
}

/// The version of `package` in a `.crates.toml`, and its commit when it was installed from git.
/// A key there is `name version (source)`, the source of a git install ending in `#commit`.
fn cargo_install(text: &str, package: &str) -> Option<(String, Option<String>)> {
    let table: toml::Table = toml::from_str(text).ok()?;
    table.get("v1")?.as_table()?.keys().find_map(|key| {
        let mut parts = key.splitn(3, ' ');
        if parts.next() != Some(package) {
            return None;
        }
        let version = parts.next()?.to_string();
        let source = parts.next().unwrap_or_default().trim_matches(|c| c == '(' || c == ')');
        let commit = source.strip_prefix("git+").and_then(|s| s.rsplit_once('#')).map(|(_, c)| c.to_string());
        Some((version, commit))
    })
}

/// The packages of the environment whose `bin` folder holds `tool`.
fn python(tool: &Path) -> Vec<Component> {
    let mut out: Vec<Component> = PYTHON_PACKAGES.iter().map(|n| Component::new(n)).collect();
    let Some(lib) = tool.parent().and_then(Path::parent).map(|root| root.join("lib")) else { return out };
    let folders = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().take(MAX_ENTRIES).map(|e| e.path()).collect::<Vec<_>>();
    for info in folders(&lib).iter().flat_map(|python| folders(&python.join("site-packages"))) {
        // `glyphslib-6.15.0.dist-info`
        let stem = info.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".dist-info"));
        let Some((name, version)) = stem.and_then(|s| s.split_once('-')) else { continue };
        let Some(c) = out.iter_mut().find(|c| c.name.eq_ignore_ascii_case(name)) else { continue };
        c.version = Some(version.to_string());
        c.commit = read(&info.join("direct_url.json")).and_then(|text| {
            let url: serde_json::Value = serde_json::from_str(&text).ok()?;
            url.get("vcs_info")?.get("commit_id")?.as_str().map(str::to_string)
        });
    }
    out
}

/// A file's text, when it is there and not too long.
fn read(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(MAX_RECORD).read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::{cargo_install, describe, pin};
    use crate::tools::Oracle;

    #[test]
    fn the_commit_of_an_install_is_compared_with_the_pin() {
        let pinned = pin("fontc").unwrap();
        let git = format!("[v1]\n\"fontc 1.0.0 (git+https://github.com/googlefonts/fontc?rev={pinned}#{pinned})\" = [\"fontc\"]\n");
        assert_eq!(cargo_install(&git, "fontc"), Some(("1.0.0".into(), Some(pinned.clone()))));
        let release = "[v1]\n\"fontc 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)\" = [\"fontc\"]\n";
        assert_eq!(cargo_install(release, "fontc"), Some(("1.0.0".into(), None)));

        let root = std::env::temp_dir().join(format!("glyphcraft-versions-{}", std::process::id()));
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let tool = root.join("bin/fontc");
        std::fs::write(&tool, "").unwrap();
        let warnings = |record: &str| {
            std::fs::write(root.join(".crates.toml"), record).unwrap();
            describe(Oracle::Fontc, &tool).warnings.len()
        };
        assert_eq!((warnings(&git), warnings(release), warnings(&git.replace(&pinned, "0123456789"))), (0, 1, 1));

        let info = root.join("lib/python3.12/site-packages/glyphslib-6.99.0.dist-info");
        std::fs::create_dir_all(&info).unwrap();
        let commit = pin("glyphslib").unwrap();
        std::fs::write(info.join("direct_url.json"), format!("{{\"url\":\"x\",\"vcs_info\":{{\"vcs\":\"git\",\"commit_id\":\"{commit}\"}}}}"))
            .unwrap();
        let fontmake = describe(Oracle::Fontmake, &root.join("bin/fontmake"));
        assert!(fontmake.warnings.is_empty(), "{fontmake:?}");
        assert!(fontmake.label().contains(&format!("glyphslib 6.99.0 ({})", commit.get(..7).unwrap())), "{}", fontmake.label());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
