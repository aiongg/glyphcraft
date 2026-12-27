#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use glyphcraft_model::{Axis, Font, Keyed, Layer, Master};

use super::{Found, NAME, Plan, complete, write};
use crate::io::{SaveFormat, UfoFiles, folder_as_is, open, save};

/// In a child of a test: after how many steps of a save the process ends.
const STOP: &str = "GLYPHCRAFT_TEST_STOP_AFTER";
/// In such a child: where it saves.
const TO: &str = "GLYPHCRAFT_TEST_SAVE_TO";
const KILLED: i32 = 86;

pub(super) fn step() {
    static STEPS: AtomicUsize = AtomicUsize::new(0);
    let Some(stop) = std::env::var(STOP).ok().and_then(|n| n.parse().ok()) else { return };
    if STEPS.fetch_add(1, Ordering::Relaxed) == stop {
        // Nothing is put back, as after a kill.
        std::process::exit(KILLED);
    }
}

/// Two masters, whose letters are `width` and `width + 50` wide.
fn font(width: f64, letters: &[&str]) -> Font {
    let mut font = Font::new("Halted");
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let master =
        |id: &str, name: &str, at: f64| Master { id: id.into(), name: name.into(), location: Keyed::as_read(vec![at]), ..Default::default() };
    font.masters = Arc::new(vec![master("m01", "Regular", 400.0), master("m02", "Bold", 700.0)]);
    font.glyphs.retain(|_| false);
    for (letter, code) in letters.iter().zip(0x41..) {
        font.add_glyph(letter, vec![code], width).unwrap();
        font.glyph_mut(letter).unwrap().layers = vec![Layer::new("m01", width), Layer::new("m02", width + 50.0)];
    }
    font
}

/// The letters of the font at `path` with their widths in each master, and what the reading says.
fn widths(path: &Path) -> Option<(BTreeMap<String, Vec<f64>>, Vec<String>)> {
    let (font, warnings) = open(path, None).ok()?;
    let of = |glyph: &glyphcraft_model::Glyph| font.masters.iter().filter_map(|m| glyph.layer(&m.id)).map(|layer| layer.width).collect();
    Some((font.glyphs.iter().map(|glyph| (glyph.name.clone(), of(glyph))).collect(), warnings))
}

/// Everything in the folder, hidden files too.
fn all_files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let (mut out, mut folders) = (BTreeMap::new(), vec![dir.to_path_buf()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            if entry.path().is_dir() {
                folders.push(entry.path());
            } else {
                out.insert(entry.path().strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(entry.path()).unwrap());
            }
        }
    }
    out
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-folder-save-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The process is killed before every single step of a save, of a new font and over an old one: opened again, the font is
/// the one before the save or the one after it, and the next save leaves the same files as one that was never stopped.
#[test]
fn a_save_that_is_killed_anywhere_leaves_one_whole_font() {
    let (old, new) = (font(500.0, &["A", "B", "C", "D"]), font(620.0, &["A", "B", "C", "E"]));
    if let Some(path) = std::env::var_os(TO).map(PathBuf::from) {
        save(&new, &path, SaveFormat::of_path(&path).unwrap()).unwrap();
        return;
    }
    for name in ["Font.ufo", "Font.glyphspackage", "Font.designspace"] {
        let format = SaveFormat::of_path(Path::new(name)).unwrap();
        let clean = folder("clean");
        // The files a save finds are kept as they are when their contents are the same: also saved twice.
        save(&old, &clean.join(name), format).unwrap();
        let before = widths(&clean.join(name)).unwrap();
        save(&new, &clean.join(name), format).unwrap();
        let after = widths(&clean.join(name)).unwrap();
        assert_ne!(before, after);
        for over_old in [true, false] {
            let mut counted = false;
            for stop in 0.. {
                let case = format!("{name}, over an old one: {over_old}, stopped after {stop} steps");
                let dir = folder("killed");
                let path = dir.join(name);
                if over_old {
                    save(&old, &path, format).unwrap();
                }
                let child = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "folder_save::tests::a_save_that_is_killed_anywhere_leaves_one_whole_font"])
                    .envs([(TO, path.as_os_str()), (STOP, std::ffi::OsStr::new(&stop.to_string()))])
                    .output()
                    .unwrap();
                let killed = child.status.code() == Some(KILLED);
                assert!(killed || child.status.success(), "{case}: {}", String::from_utf8_lossy(&child.stdout));
                match widths(&path) {
                    Some((letters, _)) if letters == after.0 => counted = true,
                    // Once a save counts, it stays so.
                    there => assert!(!counted && there.map(|(letters, _)| letters) == over_old.then(|| before.0.clone()), "{case}: neither font"),
                }
                save(&new, &path, format).unwrap_or_else(|e| panic!("{case}: the next save: {e}"));
                assert_eq!(widths(&path).unwrap(), after, "{case}: after the next save");
                let names =
                    |dir: &Path| all_files(dir).into_keys().filter(|file| !file.to_string_lossy().ends_with(".craft_tmp")).collect::<Vec<_>>();
                assert_eq!(names(&dir), names(&clean), "{case}: the files after the next save");
                std::fs::remove_dir_all(&dir).unwrap();
                if !killed {
                    assert!(stop > 4, "{case}: the save has more steps than that");
                    break;
                }
            }
            assert!(counted);
        }
        std::fs::remove_dir_all(&clean).unwrap();
    }
}

/// A person puts an older state back after the save was stopped: what is there counts, and the reading says so.
#[test]
fn a_record_of_a_folder_that_was_changed_since_is_not_followed() {
    let dir = folder("changed");
    let files = |text: &str| -> UfoFiles { ["a.glif", "b.glif"].map(|name| (format!("glyphs/{name}"), text.as_bytes().to_vec())).into() };
    let (old, new) = (files("old"), files("new"));
    let put = |files: &UfoFiles| write(&mut [Plan::new(&dir, false, files, |_| false, |_| false).unwrap()], None).unwrap();
    put(&old);
    let mut plan = Plan::new(&dir, false, &new, |_| false, |_| false).unwrap();
    super::write_records(std::slice::from_mut(&mut plan), None).unwrap();

    let read = || {
        let mut there = folder_as_is(&dir).unwrap();
        let found = complete(&dir, &mut there);
        (found, there)
    };
    assert_eq!(read(), (Found::Completed, new.clone()));
    std::fs::write(dir.join("glyphs/a.glif"), "new").unwrap();
    assert_eq!(read(), (Found::Completed, new.clone()), "halfway");
    std::fs::write(dir.join("glyphs/b.glif"), "by hand").unwrap();
    let (found, there) = read();
    assert_eq!((found, there["glyphs/b.glif"].as_slice()), (Found::Changed, b"by hand".as_slice()));
    // Damaged, it says nothing.
    let record = std::fs::read(dir.join(NAME)).unwrap();
    std::fs::write(dir.join(NAME), &record[..record.len() - 1]).unwrap();
    assert_eq!(read().0, Found::Ended);
    put(&old);
    assert_eq!((read(), dir.join(NAME).exists()), ((Found::Ended, old), false));
    std::fs::remove_dir_all(&dir).unwrap();
}
