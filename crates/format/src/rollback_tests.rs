use super::*;
use crate::{output, write_atomic};

thread_local! {
    /// Stands for a disk that gives no file a second name.
    pub(super) static NO_SECOND_NAMES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// An empty folder for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-rollback-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes past the journal, as another program does.
fn other(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn write(path: &Path, text: &str) {
    write_atomic(path, text.as_bytes()).unwrap();
}

/// Everything under `dir`: a file's mode and text, where a link leads. Originals kept beside a path are left out, a
/// folder with everything in it.
fn listing(dir: &Path) -> BTreeMap<PathBuf, String> {
    let Stamp::Tree(all) = tree(dir).unwrap() else { return BTreeMap::from([(PathBuf::new(), text(dir))]) };
    let shown = |rel: PathBuf, at: Stamp| match at {
        Stamp::Link(target) => (rel, format!("-> {}", target.file_name().unwrap().to_string_lossy())),
        Stamp::File { .. } => {
            let text = text(&dir.join(&rel));
            (rel, text)
        }
        _ => (rel, "folder".into()),
    };
    let kept = |rel: &Path| rel.iter().any(|name| name.to_string_lossy().ends_with(".old"));
    all.into_iter().filter(|(rel, _)| !kept(rel)).map(|(rel, at)| shown(rel, at)).collect()
}

fn text(path: &Path) -> String {
    format!("{} {}", mode(path), std::fs::read_to_string(path).unwrap())
}

#[cfg(unix)]
fn mode(path: &Path) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    format!("{:o}", std::fs::metadata(path).unwrap().permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn mode(_: &Path) -> String {
    String::new()
}

/// What every case starts from.
fn set_up(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    for (rel, text) in [
        ("plain.txt", "plain"),
        ("shared.fea", "shared"),
        ("a.ufo/metainfo.plist", "meta"),
        ("a.ufo/lib.plist", "lib"),
        ("a.ufo/glyphs/a.glif", "one"),
        ("a.ufo/glyphs/b.glif", "two"),
        ("a.ufo/glyphs.back/x.glif", "back"),
    ] {
        other(&dir.join(rel), text);
    }
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        std::fs::set_permissions(dir.join("a.ufo/lib.plist"), std::fs::Permissions::from_mode(0o600)).unwrap();
        symlink(dir.join("shared.fea"), dir.join("a.ufo/features.fea")).unwrap();
        symlink(dir.join("a.ufo"), dir.join("link.ufo")).unwrap();
    }
}

/// Stages a UFO with one glyph whose text is `text` and puts it in the place of `target`.
fn swap(target: &Path, text: &str) {
    let temp = target.with_file_name(".staged.tmp");
    other(&temp.join("glyphs/a.glif"), text);
    output::put(&temp, target).unwrap();
}

type Step = fn(&Path);

struct Case {
    name: &'static str,
    /// What the run does, with what others do between its steps.
    run: Step,
    /// What the start becomes once the run is taken back.
    others: Step,
    /// The paths that are left and named; each with whether its original is kept.
    left: &'static [(&'static str, bool)],
}

const NOTHING: Step = |_| {};

/// Each kind of path, written by the run or not, changed by others or not.
const CASES: &[Case] = &[
    Case { name: "an existing file", run: |d| write(&d.join("plain.txt"), "changed"), others: NOTHING, left: &[] },
    Case {
        name: "an existing file, twice, and removed",
        run: |d| {
            write(&d.join("a.ufo/lib.plist"), "changed");
            write(&d.join("a.ufo/lib.plist"), "changed again");
            output::remove_file(&d.join("a.ufo/lib.plist")).unwrap();
        },
        others: NOTHING,
        left: &[],
    },
    Case {
        name: "a new file in new folders",
        run: |d| {
            output::create_dir_all(&d.join("out/deep")).unwrap();
            write(&d.join("out/deep/new.txt"), "new");
        },
        others: NOTHING,
        left: &[],
    },
    Case {
        name: "files in a folder beside those of others",
        run: |d| {
            write(&d.join("a.ufo/glyphs/a.glif"), "changed");
            write(&d.join("a.ufo/glyphs/c.glif"), "new");
            other(&d.join("a.ufo/glyphs/b.glif"), "drawn by others");
            other(&d.join("a.ufo/glyphs/others.glif"), "added by others");
            std::fs::remove_file(d.join("a.ufo/metainfo.plist")).unwrap();
        },
        others: |d| {
            other(&d.join("a.ufo/glyphs/b.glif"), "drawn by others");
            other(&d.join("a.ufo/glyphs/others.glif"), "added by others");
            std::fs::remove_file(d.join("a.ufo/metainfo.plist")).unwrap();
        },
        left: &[],
    },
    Case {
        name: "a file changed by others after the run wrote it",
        run: |d| {
            write(&d.join("plain.txt"), "changed");
            other(&d.join("plain.txt"), "drawn by others");
        },
        others: |d| other(&d.join("plain.txt"), "drawn by others"),
        left: &[("plain.txt", true)],
    },
    Case {
        name: "a file changed by others between two writes of the run",
        run: |d| {
            write(&d.join("plain.txt"), "changed");
            other(&d.join("plain.txt"), "drawn by others");
            write(&d.join("plain.txt"), "changed again");
        },
        others: |d| other(&d.join("plain.txt"), "drawn by others"),
        left: &[("plain.txt", true)],
    },
    Case {
        name: "a file others put where the run removed one",
        run: |d| {
            output::remove_file(&d.join("plain.txt")).unwrap();
            other(&d.join("plain.txt"), "drawn by others");
        },
        others: |d| other(&d.join("plain.txt"), "drawn by others"),
        left: &[("plain.txt", true)],
    },
    Case {
        name: "a file of the run that others removed",
        run: |d| {
            write(&d.join("plain.txt"), "changed");
            write(&d.join("new.txt"), "new");
            std::fs::remove_file(d.join("plain.txt")).unwrap();
            std::fs::remove_file(d.join("new.txt")).unwrap();
        },
        others: NOTHING,
        left: &[],
    },
    Case {
        name: "a new folder others use too",
        run: |d| {
            output::create_dir_all(&d.join("out/deep")).unwrap();
            write(&d.join("out/deep/new.txt"), "new");
            other(&d.join("out/others.txt"), "added by others");
        },
        others: |d| other(&d.join("out/others.txt"), "added by others"),
        left: &[("out", false)],
    },
    Case {
        name: "a removed file and its folder",
        run: |d| {
            output::remove_file(&d.join("a.ufo/glyphs.back/x.glif")).unwrap();
            output::remove_dir(&d.join("a.ufo/glyphs.back")).unwrap();
            output::remove_dir(&d.join("empty")).unwrap();
        },
        others: NOTHING,
        left: &[],
    },
    Case { name: "a moved file", run: |d| output::rename(&d.join("plain.txt"), &d.join("empty/moved.txt")).unwrap(), others: NOTHING, left: &[] },
    Case {
        name: "a folder replaced twice, with a file written before, between and after",
        run: |d| {
            write(&d.join("a.ufo/glyphs/a.glif"), "changed");
            swap(&d.join("a.ufo"), "first");
            write(&d.join("a.ufo/glyphs/a.glif"), "changed again");
            write(&d.join("a.ufo/new.plist"), "new");
            swap(&d.join("a.ufo"), "second");
            write(&d.join("a.ufo/glyphs/a.glif"), "at last");
        },
        others: NOTHING,
        left: &[],
    },
    Case { name: "a new folder put in place", run: |d| swap(&d.join("b.ufo"), "new"), others: NOTHING, left: &[] },
    Case {
        name: "a replaced folder others added to",
        run: |d| {
            swap(&d.join("a.ufo"), "new");
            other(&d.join("a.ufo/others.txt"), "added by others");
        },
        others: |d| {
            std::fs::remove_dir_all(d.join("a.ufo")).unwrap();
            other(&d.join("a.ufo/glyphs/a.glif"), "new");
            other(&d.join("a.ufo/others.txt"), "added by others");
        },
        left: &[("a.ufo", true)],
    },
    Case {
        name: "a part of the run that failed on its own",
        run: |d| {
            write(&d.join("plain.txt"), "changed");
            write(&d.join("a.ufo/lib.plist"), "changed");
            for text in ["one", "two"] {
                let failed = atomic(|| {
                    write(&d.join("plain.txt"), text);
                    swap(&d.join("a.ufo"), text);
                    Err::<(), &str>("stop")
                });
                assert_eq!(failed, Err(("stop", Vec::new())));
            }
        },
        others: NOTHING,
        left: &[],
    },
    Case {
        name: "a move that fails",
        run: |d| {
            write(&d.join("plain.txt"), "changed");
            assert!(output::put(&d.join("no such file"), &d.join("plain.txt")).is_err());
            assert!(output::remove_dir(&d.join("a.ufo")).is_err());
            assert!(output::create_dir(&d.join("a.ufo")).is_err());
        },
        others: NOTHING,
        left: &[],
    },
    #[cfg(unix)]
    Case {
        name: "files written through links",
        run: |d| {
            write(&d.join("link.ufo/features.fea"), "changed");
            write(&d.join("shared.fea"), "changed again");
            write(&d.join("link.ufo/lib.plist"), "changed");
            write(&d.join("a.ufo/lib.plist"), "changed again");
        },
        others: NOTHING,
        left: &[],
    },
    #[cfg(unix)]
    Case {
        name: "links replaced and removed",
        run: |d| {
            output::remove_file(&d.join("a.ufo/features.fea")).unwrap();
            write(&d.join("a.ufo/features.fea"), "own");
            swap(&d.join("link.ufo"), "new");
        },
        others: NOTHING,
        left: &[],
    },
];

/// With second names for the originals and, on a disk without them, with originals in memory and, past the limit,
/// copied.
#[test]
fn undo_takes_back_what_the_run_did_and_nothing_else() {
    let base = scratch("cases");
    let (dir, expected) = (base.join("run"), base.join("expected"));
    for (none, limit) in [(false, MAX_BACKUP_BYTES), (true, MAX_BACKUP_BYTES), (true, 0)] {
        NO_SECOND_NAMES.set(none);
        for case in CASES {
            let name = format!("{}, no second names: {none}, {limit} bytes in memory", case.name);
            set_up(&dir);
            let (_, left) = atomic_within(limit, || {
                (case.run)(&dir);
                Err::<(), ()>(())
            })
            .unwrap_err();
            set_up(&expected);
            (case.others)(&expected);
            assert_eq!(listing(&dir), listing(&expected), "{name}");
            let named: Vec<(&Path, bool)> = left.iter().map(|l| (l.path.strip_prefix(&dir).unwrap(), l.kept.is_some())).collect();
            let wanted: Vec<(&Path, bool)> = case.left.iter().map(|(path, kept)| (Path::new(*path), *kept)).collect();
            assert_eq!(named, wanted, "{name}");
            set_up(&expected);
            for l in &left {
                if let Some(kept) = &l.kept {
                    let original = listing(&expected.join(l.path.strip_prefix(&dir).unwrap()));
                    assert_eq!(listing(kept).into_values().collect::<Vec<_>>(), original.into_values().collect::<Vec<_>>(), "{name}");
                }
            }
            let others = tree(&dir).unwrap();
            let Stamp::Tree(all) = others else { panic!() };
            let kept = all.keys().filter(|rel| rel.components().count() == 1 && rel.to_string_lossy().ends_with(".old")).count();
            assert_eq!(kept, left.iter().filter(|l| l.kept.is_some()).count(), "{name}: only originals that are needed stay");
        }
    }
    NO_SECOND_NAMES.set(false);
    std::fs::remove_dir_all(&base).unwrap();
}

/// A file put back has its date again, whichever way its original was kept.
#[test]
fn a_file_put_back_has_its_date() {
    let dir = scratch("date");
    let path = dir.join("plain.txt");
    let date = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    for (none, limit) in [(false, MAX_BACKUP_BYTES), (true, MAX_BACKUP_BYTES), (true, 0)] {
        // Also one that was written with what it held.
        for text in ["changed", "original"] {
            other(&path, "original");
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(date).unwrap();
            NO_SECOND_NAMES.set(none);
            let run = atomic_within(limit, || {
                write(&path, text);
                Err::<(), ()>(())
            });
            NO_SECOND_NAMES.set(false);
            let name = format!("{text}, no second names: {none}, {limit} bytes in memory");
            assert_eq!(run, Err(((), Vec::new())), "{name}");
            assert_eq!(std::fs::read(&path).unwrap(), b"original", "{name}");
            assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), date, "{name}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Whatever stops the undo, an original is at its place or at the path that is named.
#[cfg(unix)]
#[test]
fn an_original_is_at_its_place_or_at_the_path_that_is_named() {
    use std::os::unix::fs::PermissionsExt as _;
    let set_mode = |path: &Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    let base = scratch("stopped");
    let (folder, file) = (base.join("fonts"), base.join("fonts/plain.txt"));
    let (ufo, glyph) = (base.join("fonts/a.ufo"), base.join("fonts/a.ufo/glyphs/a.glif"));
    // The original: a small file, one past the limit, a folder. What is made read-only once the run is through.
    for (what, limit, whole) in [("small", MAX_BACKUP_BYTES, false), ("large", 0, false), ("folder", MAX_BACKUP_BYTES, true)] {
        let (path, inside) = if whole { (&ufo, &glyph) } else { (&file, &file) };
        for stopped in [None, Some(path), Some(&folder)] {
            for none in [false, true] {
                let name = format!("{what}, read-only: {stopped:?}, no second names: {none}");
                other(inside, "original");
                NO_SECOND_NAMES.set(none);
                let ((), journal) = collect_within(limit, || if whole { swap(&ufo, "changed") } else { write(&file, "changed") });
                NO_SECOND_NAMES.set(false);
                let mode = stopped.map(|path| (path, std::fs::metadata(path).unwrap().permissions()));
                if let Some(path) = stopped {
                    set_mode(path, if path.is_dir() { 0o555 } else { 0o444 });
                }
                let left = journal.undo();
                if let Some((path, mode)) = mode {
                    std::fs::set_permissions(path, mode).unwrap();
                }
                let at = |original: &Path| {
                    let within = inside.strip_prefix(path).unwrap();
                    let file = if within.as_os_str().is_empty() { original.to_path_buf() } else { original.join(within) };
                    std::fs::read_to_string(file).ok()
                };
                match left.as_slice() {
                    [] => assert_eq!(at(path).as_deref(), Some("original"), "{name}"),
                    [Left { kept: Some(kept), .. }] => {
                        assert_eq!(at(kept).as_deref(), Some("original"), "{name}: {}", kept.display());
                        if kept.is_dir() { std::fs::remove_dir_all(kept).unwrap() } else { std::fs::remove_file(kept).unwrap() }
                    }
                    _ => panic!("{name}: {left:?}"),
                }
                std::fs::remove_dir_all(&folder).unwrap();
            }
        }
    }
    std::fs::remove_dir_all(&base).unwrap();
}

/// A run that succeeds leaves what it wrote and no originals; one around it can still take all of it back.
#[test]
fn a_finished_run_leaves_nothing_behind_and_is_taken_back_by_the_one_around_it() {
    let dir = scratch("finished");
    let run = || {
        atomic_within(0, || {
            write(&dir.join("plain.txt"), "changed");
            write(&dir.join("a.ufo/lib.plist"), "changed");
            write(&dir.join("a.ufo/glyphs.back/x.glif"), "changed");
            swap(&dir.join("a.ufo"), "new");
            Ok::<(), ()>(())
        })
    };
    set_up(&dir);
    let before = listing(&dir);
    let (done, journal) = collect(run);
    assert_eq!(done, Ok(()));
    assert!(!journal.is_empty());
    assert_eq!(journal.undo(), Vec::new());
    assert_eq!(listing(&dir), before);

    assert_eq!(run(), Ok(()));
    let left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(!left.iter().any(|name| name.ends_with(".old") || name.ends_with(".tmp")), "{left:?}");
    write_atomic(&dir.join("empty/in.txt"), b"one").unwrap();
    assert_eq!(atomic(|| write_atomic(&dir.join("empty/in.txt"), b"two")).map_err(|_| ()), Ok(()));
    assert_eq!(std::fs::read_dir(dir.join("empty")).unwrap().count(), 1);
    assert_eq!(std::fs::read(dir.join("a.ufo/glyphs/a.glif")).unwrap(), b"new");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What cannot be put back is named with a copy of its original, and the rest is put back all the same.
#[cfg(unix)]
#[test]
fn one_path_that_cannot_be_put_back_does_not_stop_the_others() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = scratch("one-fails");
    set_up(&dir);
    let glyphs = dir.join("a.ufo/glyphs");
    let ((), journal) = collect(|| {
        write(&glyphs.join("a.glif"), "changed");
        write(&dir.join("a.ufo/lib.plist"), "changed");
        std::fs::set_permissions(&glyphs, std::fs::Permissions::from_mode(0o555)).unwrap();
    });
    let bound = std::fs::write(glyphs.join("probe"), b"").is_err();
    let left = journal.undo();
    std::fs::set_permissions(&glyphs, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(std::fs::read(dir.join("a.ufo/lib.plist")).unwrap(), b"lib");
    // Root may write any folder.
    if bound {
        let [Left { path, kept: Some(kept) }] = left.as_slice() else { panic!("{left:?}") };
        assert_eq!(*path, glyphs.join("a.glif"));
        assert_eq!(std::fs::read(path).unwrap(), b"changed", "what is there stays whole");
        assert_eq!(std::fs::read(kept).unwrap(), b"one");
        assert!(names(&left).contains(&format!("a.glif (the original is {})", kept.display())), "{}", names(&left));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What is there cannot be looked at, so it is not taken for nothing and not changed.
#[test]
fn a_change_whose_original_cannot_be_kept_is_refused() {
    let dir = scratch("refused");
    let mut ran = false;
    let long = dir.join("x".repeat(5_000));
    let ((), journal) = collect(|| {
        assert!(changing(&long, false, || ran = true).is_err());
    });
    assert!(!ran);
    assert!(journal.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_is_kept_outside_collect() {
    let dir = scratch("outside");
    write(&dir.join("a"), "one");
    let ((), journal) = collect(|| {});
    assert!(journal.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
