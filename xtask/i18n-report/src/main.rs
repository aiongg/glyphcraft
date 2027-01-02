//! `cargo xtask i18n-report`: every English text the app can show, for the catalogs in `i18n/locales`
//! (docs/decisions/0011-interface-languages.md, "The list of texts").
//!
//! The texts come from the sources of the crates the app is built from ([`sources`]) and from the tables it has at run
//! time ([`tables`]): those of the engine, which `--tables` names a file of, and the feature list that names the menus, panels,
//! windows and dialogs. The report never fails: a missing translation shows in English and stops nothing.

#[path = "../../../crates/i18n/src/english.rs"]
mod english;
mod known;
/// The feature list as the window reads it; the names in it are all this package needs.
#[path = "../../../crates/kit/src/list.rs"]
#[allow(dead_code)]
mod list;
mod sources;
mod tables;
mod template;
mod test_language;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use craft_i18n::{catalog, plural_forms};
use glyphcraft_features_check::layers;
use serde_json::Value;

use english::ValueKind;
use known::Known;
use sources::{Context, How, Kind, Why};
use tables::Tables;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap_or(Path::new(".")).to_path_buf()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run(&root(), &args.iter().map(String::as_str).collect::<Vec<_>>());
}

/// The app's catalog in the folder of a language.
const CATALOG: &str = "glyphcraft.tsv";
/// The package whose dependencies the texts are read from.
const APP: &str = "glyphcraft";
/// The catalogs of this repository, a folder per language.
const OWN: &str = "i18n/locales";
/// The checkout of craft-i18n with the shared texts, where `--dir` names none. The build of the app reads it too.
const CATALOGS_VARIABLE: &str = "CRAFT_I18N_DIR";
/// Where the lists go without `--out`.
const OUT: &str = "target/i18n-report";
/// The most threads that read sources.
const MAX_THREADS: usize = 8;
/// syn goes as deep as the code it reads.
const STACK_BYTES: usize = 64 << 20;
/// The most places the list gives for one text.
const PLACES: usize = 3;

/// A row of the list.
#[derive(Clone, Debug)]
pub struct Entry {
    kind: Kind,
    context: Context,
    /// The second column, not yet escaped.
    source: String,
    /// `file:line`, or the row of a table.
    places: Vec<String>,
}

impl Context {
    /// The first column of a catalog.
    fn column(&self) -> &str {
        match self {
            Context::Plain(context) => context,
            Context::Plural => "@plural",
            Context::Message => "@msg",
            Context::MessagePlural => "@msgplural",
        }
    }
}

impl How {
    fn named(self) -> &'static str {
        match self {
            How::Untranslated => "untranslated",
            How::Unsorted => "unsorted",
            How::Value => "value",
        }
    }
}

/// A text without a row.
struct Without {
    why: String,
    text: String,
    place: String,
}

/// A text a crate of the window draws without a lookup.
struct Drawn {
    krate: String,
    how: How,
    text: String,
    place: String,
}

pub struct List {
    entries: Vec<Entry>,
    without: Vec<Without>,
    drawn: Vec<Drawn>,
    /// The ids of the commands of the engine.
    commands: BTreeSet<String>,
}

#[derive(Default)]
struct Options {
    tables: Option<PathBuf>,
    out: Option<PathBuf>,
    catalogs: Option<PathBuf>,
    test_languages: Vec<(String, PathBuf)>,
}

fn options(args: &[&str]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match *arg {
            "--tables" => options.tables = Some(value()?.into()),
            "--out" => options.out = Some(value()?.into()),
            "--dir" => options.catalogs = Some(value()?.into()),
            "--test-language" => {
                let given = value()?;
                let (code, file) =
                    given.split_once('=').filter(|(code, file)| !code.is_empty() && !file.is_empty()).ok_or("--test-language takes CODE=FILE")?;
                options.test_languages.push((code.to_ascii_lowercase(), file.into()));
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(options)
}

/// Makes the lists and prints a summary. What goes wrong is printed, too: nothing waits for a translation.
fn run(root: &Path, args: &[&str]) {
    match std::panic::catch_unwind(|| report(root, args)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => println!("i18n-report: no report: {e}"),
        Err(_) => println!("i18n-report: no report: it stopped in the middle, for the reason above"),
    }
}

fn report(root: &Path, args: &[&str]) -> Result<(), String> {
    let options = options(args)?;
    let tables = options.tables.ok_or("--tables FILE is missing: `glyphcraft-cli i18n-tables FILE` writes it")?;
    let list = List::read(root, &crates(&layers::metadata(root)?, APP)?, &Tables::read(&tables)?);
    let out = options.out.unwrap_or_else(|| root.join(OUT));
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let write = |path: &Path, text: &str| std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()));
    write(&out.join(CATALOG), &list.catalog())?;
    write(&out.join("without-a-row.tsv"), &list.left())?;
    write(&out.join("drawn-as-it-is.tsv"), &list.drawn())?;
    write(&out.join("placeholders.tsv"), &list.placeholders())?;
    for (code, file) in &options.test_languages {
        write(file, &test_language::catalog(&list.entries, code))?;
        println!("i18n-report: test language {code}: {}", file.display());
    }
    print!("{}", list.summary());
    print!("{}", list.drawn_by_crate());
    let shared = options.catalogs.or_else(|| std::env::var_os(CATALOGS_VARIABLE).filter(|dir| !dir.is_empty()).map(PathBuf::from));
    if shared.is_none() {
        println!("  without the shared texts (--dir or {CATALOGS_VARIABLE} names a checkout of craft-i18n)");
    }
    let missing = out.join("missing");
    std::fs::create_dir_all(&missing).map_err(|e| format!("{}: {e}", missing.display()))?;
    let folders: Vec<PathBuf> = std::iter::once(root.join(OWN)).chain(shared.map(|dir| dir.join("locales"))).collect();
    print!("{}", list.languages(&folders, &|code, text| write(&missing.join(format!("{code}.tsv")), text))?);
    println!("  written to {}", out.display());
    Ok(())
}

/// A crate of the workspace: its package and its folder.
type Crate = (String, PathBuf);

/// The workspace crates `app` is built from, and itself.
fn crates(metadata: &Value, app: &str) -> Result<Vec<Crate>, String> {
    let packages = metadata.get("packages").and_then(Value::as_array).ok_or("cargo metadata: no packages")?;
    let by_name: BTreeMap<&str, &Value> = packages.iter().filter_map(|p| Some((p.get("name")?.as_str()?, p))).collect();
    let mut found = BTreeSet::new();
    let mut open = vec![app];
    while let Some(name) = open.pop() {
        let Some(package) = by_name.get(name).filter(|_| !found.contains(name)) else { continue };
        found.insert(name);
        let dependencies = package.get("dependencies").and_then(Value::as_array).into_iter().flatten();
        // A dependency of the app itself has no kind; the others are of its tests and its build.
        open.extend(dependencies.filter(|d| d.get("kind").is_none_or(Value::is_null)).filter_map(|d| d.get("name")?.as_str()));
    }
    let folder = |name: &str| by_name.get(name)?.get("manifest_path")?.as_str().and_then(|path| Path::new(path).parent()).map(Path::to_path_buf);
    Ok(found.into_iter().filter_map(|name| Some((name.to_owned(), folder(name)?))).collect())
}

/// A source file.
struct Source {
    krate: String,
    path: PathBuf,
    /// Below the crate's `src`.
    inner: String,
}

/// Whether the package `krate` draws a part of the window.
fn is_window(krate: &str) -> bool {
    let toolkit_free = layers::UI_FREE.contains(&layers::short_name(krate));
    !toolkit_free && layers::classify(krate) == Some(layers::Class::Layer(layers::UI_MIN_LAYER))
}

/// Files of the engine whose literals the window shows as names: what the window Tables calls the fields of a font file.
const SHOWN_AS_NAMES: &[&str] = &["cmd/table_view/"];

fn source_files(crates: &[Crate]) -> Vec<Source> {
    let mut out = Vec::new();
    for (krate, folder) in crates {
        let src = folder.join("src");
        let mut open = vec![src.clone()];
        while let Some(path) = open.pop() {
            if path.is_dir() {
                open.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|entry| entry.path()));
                continue;
            }
            let Some(inner) = path.strip_prefix(&src).ok().map(|inner| inner.to_string_lossy().replace('\\', "/")) else { continue };
            if inner.ends_with(".rs") && !is_test_file(&inner) {
                out.push(Source { krate: krate.clone(), path, inner });
            }
        }
    }
    out.sort_by(|a, b| (&a.krate, &a.inner).cmp(&(&b.krate, &b.inner)));
    out
}

fn is_test_file(inner: &str) -> bool {
    inner.trim_end_matches(".rs").split('/').any(|part| part == "tests" || part == "testing" || part.ends_with("_tests") || part.ends_with("_test"))
}

/// Runs `read` over the parsed `files`, several at a time. A file that does not parse is named and passed over.
fn each<T: Send>(files: &[Source], read: impl Fn(&Source, &syn::File) -> T + Sync) -> Vec<(usize, T)> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(files.len()));
    let work = || {
        while let Some((at, source)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|at| Some((at, files.get(at)?))) {
            match std::fs::read_to_string(&source.path).map_err(|e| e.to_string()).and_then(|text| syn::parse_file(&text).map_err(|e| e.to_string()))
            {
                Ok(file) => {
                    let result = read(source, &file);
                    done.lock().unwrap_or_else(PoisonError::into_inner).push((at, result));
                }
                Err(e) => println!("i18n-report: {}: {e}", source.path.display()),
            }
            // The texts of all files read so far stay in memory otherwise. No span lives on here.
            proc_macro2::extra::invalidate_current_thread_spans();
        }
    };
    std::thread::scope(|scope| {
        let threads = std::thread::available_parallelism().map_or(1, usize::from).min(MAX_THREADS);
        for _ in 0..threads {
            if let Err(e) = std::thread::Builder::new().stack_size(STACK_BYTES).spawn_scoped(scope, work) {
                println!("i18n-report: {e}");
            }
        }
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_by_key(|(at, _)| *at);
    done
}

/// The files a `mod` for tests only names, below the `src` of the file `inner`, without `.rs`.
fn test_modules(inner: &str, file: &syn::File) -> Vec<String> {
    let folder = inner.rsplit_once('/').map_or("", |(folder, _)| folder);
    let stem = inner.trim_end_matches(".rs");
    let own = if stem == "lib" || stem == "main" || stem == "mod" || stem.ends_with("/mod") { folder } else { stem };
    let below = |folder: &str, name: &str| if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
    let of_tests = file.items.iter().filter_map(|item| match item {
        syn::Item::Mod(m) if m.content.is_none() && known::is_test(&m.attrs) => Some(m),
        _ => None,
    });
    of_tests
        .map(|m| {
            let named = m.attrs.iter().find(|a| a.path().is_ident("path")).and_then(|a| match &a.meta {
                syn::Meta::NameValue(syn::MetaNameValue { value: syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(path), .. }), .. }) => {
                    Some(path.value())
                }
                _ => None,
            });
            named.map_or_else(|| below(own, &m.ident.to_string()), |path| below(folder, path.trim_end_matches(".rs")))
        })
        .collect()
}

/// What rows that a translation serves together share. A finished message is compared with the templates, whatever their placeholders
/// are called; a text of the window is looked up as it stands in the code, so each has a row of its own.
fn key(column: &str, source: &str) -> String {
    if column.starts_with("@msg") { shape(source) } else { source.to_owned() }
}

/// What two rows with the same English share, whatever their placeholders are called.
fn shape(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut inside = false;
    for c in source.chars() {
        match c {
            '{' => inside = true,
            '}' if inside => {
                inside = false;
                out.push('\u{1}');
            }
            _ if inside => {}
            c => out.push(c),
        }
    }
    out
}

/// The placeholders of `source`.
fn placeholders(source: &str) -> Vec<&str> {
    let mut rest = source;
    let mut out = Vec::new();
    while let Some((_, after)) = rest.split_once('{') {
        if let Some(after) = after.strip_prefix('{') {
            rest = after;
            continue;
        }
        let Some((name, after)) = after.split_once('}') else { break };
        out.push(name);
        rest = after;
    }
    out
}

/// Whether `source` names a parameter of a request, as `` `points` must be a list `` does: such a message answers a
/// request, and a person rarely sees it. `commands` are the ids of all commands, which are no parameters.
fn names_a_parameter(source: &str, commands: &BTreeSet<String>) -> bool {
    let is_name = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_lowercase())
            && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '[' | ']' | ':' | ' '))
            && !commands.contains(part)
    };
    source.split('`').skip(1).step_by(2).any(is_name)
}

impl List {
    /// The texts of `crates`, and those of the `tables`.
    fn read(root: &Path, crates: &[Crate], tables: &Tables) -> List {
        let mut files = source_files(crates);
        let mut known = Known::default();
        let mut of_tests = Vec::new();
        for (at, (one, tests)) in each(&files, |source, file| {
            let mut known = Known::default();
            known.read(&source.krate, file);
            (known, test_modules(&source.inner, file))
        }) {
            known.merge(one);
            if let Some(source) = files.get(at) {
                of_tests.extend(tests.into_iter().map(|test| (source.krate.clone(), test)));
            }
        }
        files.retain(|source| {
            let stem = source.inner.trim_end_matches(".rs");
            !of_tests.iter().any(|(krate, test)| {
                *krate == source.krate && stem.strip_prefix(test.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
        });

        let mut rows = Rows::default();
        let mut in_english: HashSet<String> = HashSet::new();
        let mut words = Vec::new();
        let mut drawn = Vec::new();
        for (at, texts) in each(&files, |source, file| {
            let window = is_window(&source.krate) || SHOWN_AS_NAMES.iter().any(|folder| source.inner.starts_with(folder));
            sources::read(&source.krate, file, &known, window)
        }) {
            let Some(source) = files.get(at) else { continue };
            let file = source.path.strip_prefix(root).unwrap_or(&source.path).to_string_lossy().replace('\\', "/");
            in_english.extend(texts.in_english);
            drawn.extend(texts.drawn.into_iter().map(|one| Drawn {
                krate: source.krate.clone(),
                how: one.how,
                text: one.text,
                place: format!("{file}:{}", one.line),
            }));
            for found in texts.found {
                let place = format!("{file}:{}", found.line);
                if found.kind == Kind::Word {
                    words.push((found.item.clone(), found.context.clone(), found.source.clone(), place.clone()));
                }
                rows.add(found.kind, found.context, found.source, place);
            }
            for left in texts.left {
                let why = match left.why {
                    Why::TwoCounts => "two counts in one sentence",
                    Why::ManyWays => "too many wordings",
                    Why::Fragment => "a piece of a sentence",
                };
                rows.without.push(Without { why: why.into(), text: left.text, place: format!("{file}:{}", left.line) });
            }
        }
        for name in tables.all_names() {
            rows.add(Kind::Name, Context::Plain(String::new()), name.text, name.place);
        }
        // A word the app writes into a message in English comes back as a part of the message.
        for (item, context, source, place) in words {
            // `{a} and {b}` would fit the names of files and styles.
            if english::own_words(&source) == 0 {
                continue;
            }
            let context = match context {
                Context::Plural => Context::MessagePlural,
                Context::Plain(_) if !placeholders(&source).is_empty() => Context::Message,
                _ => continue,
            };
            if in_english.contains(&item) {
                rows.add(Kind::Word, context, source, place);
            }
        }
        List { drawn, commands: tables.commands.clone(), ..rows.finish() }
    }

    /// The list as a catalog without translations.
    fn catalog(&self) -> String {
        let mut out = String::from(
            "# Every English text of GlyphCraft, by cargo xtask i18n-report. The third column is for the translation;\n\
             # leave a row out rather than empty. Above each row: what it is, and where it stands.\n\
             #   names a parameter  it answers a request, and a person rarely sees it\n\
             #   perhaps a name     it reads like one, but the report cannot tell that the window draws it\n\
             # Columns, separated by a TAB:  context <TAB> English source text <TAB> translation\n\n",
        );
        for entry in &self.entries {
            let kind = match entry.kind {
                Kind::Word => "word",
                Kind::Name => "name",
                Kind::Error => "error",
                Kind::Message => "message",
                Kind::Perhaps => "perhaps a name",
            };
            let parameter = if entry.is_message() && names_a_parameter(&entry.source, &self.commands) { ", names a parameter" } else { "" };
            let more = entry.places.len().checked_sub(PLACES).filter(|more| *more > 0).map(|more| format!(", {more} more")).unwrap_or_default();
            let places = entry.places.iter().take(PLACES).map(|place| place.replace(['\n', '\t'], " ")).collect::<Vec<_>>().join(", ");
            let _ = writeln!(out, "# {kind}{parameter}: {places}{more}");
            let _ = writeln!(out, "{}\t{}\t", entry.context.column(), catalog::escape(&entry.source));
        }
        out
    }

    fn left(&self) -> String {
        let mut out = String::from("# Texts without a row: why <TAB> text <TAB> place\n");
        for Without { why, text, place } in &self.without {
            let _ = writeln!(out, "{why}\t{}\t{place}", catalog::escape(text));
        }
        out
    }

    fn drawn(&self) -> String {
        let mut out = String::from(
            "# Texts a crate of the window draws without a lookup: what <TAB> text, or the code that gives it <TAB> place\n\
             #   untranslated  written in the code: it shows in English in every language\n\
             #   unsorted      unsorted(..): nobody has said yet whether it is a text of the app or a name\n\
             #   value         it may be looked up where it is made, or be a name out of the font\n",
        );
        for how in [How::Untranslated, How::Unsorted, How::Value] {
            for Drawn { text, place, .. } in self.drawn.iter().filter(|one| one.how == how) {
                let _ = writeln!(out, "{}\t{}\t{place}", how.named(), catalog::escape(text));
            }
        }
        out
    }

    /// How many of them each crate has.
    fn drawn_by_crate(&self) -> String {
        let mut crates: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
        for one in &self.drawn {
            let [untranslated, unsorted, value] = crates.entry(one.krate.trim_start_matches("glyphcraft-")).or_default();
            *match one.how {
                How::Untranslated => untranslated,
                How::Unsorted => unsorted,
                How::Value => value,
            } += 1;
        }
        let mut out = String::from("  drawn without a lookup (untranslated, unsorted, values to look at), by crate:\n");
        for (krate, [untranslated, unsorted, value]) in crates {
            let _ = writeln!(out, "    {krate}: {untranslated}, {unsorted}, {value}");
        }
        out
    }

    /// The placeholders `tongue::KINDS` does not know, whose values stay as they are: how many rows have each, and one.
    fn kindless(&self) -> Vec<(&str, usize, &str)> {
        let mut found: BTreeMap<&str, (usize, &str)> = BTreeMap::new();
        for entry in self.entries.iter().filter(|entry| entry.is_message()) {
            let kindless = placeholders(&entry.source).into_iter().filter(|name| english::kind(&entry.source, name) == ValueKind::Kept);
            let names: BTreeSet<&str> = kindless.map(|name| name.trim_end_matches(|c: char| c.is_ascii_digit())).collect();
            for name in names {
                found.entry(name).or_insert((0, &entry.source)).0 += 1;
            }
        }
        let mut found: Vec<_> = found.into_iter().map(|(name, (count, example))| (name, count, example)).collect();
        found.sort_by_key(|(name, count, _)| (std::cmp::Reverse(*count), *name));
        found
    }

    fn placeholders(&self) -> String {
        let mut out = String::from("# Placeholders without a kind in tongue::KINDS: name <TAB> rows <TAB> one of them\n");
        for (name, count, example) in self.kindless() {
            let _ = writeln!(out, "{name}\t{count}\t{}", catalog::escape(example));
        }
        out
    }

    fn summary(&self) -> String {
        let count = |test: &dyn Fn(&Entry) -> bool| self.entries.iter().filter(|entry| test(entry)).count();
        let mut out = format!("i18n-report: {} texts\n", self.entries.len());
        for (name, kind) in [
            ("words of the window", Kind::Word),
            ("names from tables", Kind::Name),
            ("errors", Kind::Error),
            ("messages", Kind::Message),
            ("perhaps names", Kind::Perhaps),
        ] {
            let _ = writeln!(out, "  {name}: {}", count(&|e| e.kind == kind));
        }
        let _ = writeln!(out, "  with both sentences of a count: {}", count(&|e| matches!(e.context, Context::Plural | Context::MessagePlural)));
        let _ = writeln!(
            out,
            "  messages that name a parameter of a request: {}",
            count(&|e| e.is_message() && names_a_parameter(&e.source, &self.commands))
        );
        let kindless = self.kindless();
        let first: Vec<&str> = kindless.iter().take(12).map(|(name, ..)| *name).collect();
        let _ = writeln!(out, "  placeholders without a kind: {} ({} …)", kindless.len(), first.join(", "));
        let mut left: BTreeMap<&str, usize> = BTreeMap::new();
        for without in &self.without {
            *left.entry(&without.why).or_default() += 1;
        }
        for (why, count) in left {
            let _ = writeln!(out, "  without a row, {why}: {count}");
        }
        out
    }

    /// What each language in `folders` lacks, each with a folder per language: `write` takes the rows by the code of the
    /// language. The languages with a catalog for GlyphCraft are named, the others only counted.
    fn languages(&self, folders: &[PathBuf], write: &dyn Fn(&str, &str) -> Result<(), String>) -> Result<String, String> {
        let mut codes = std::collections::BTreeSet::new();
        for folder in folders {
            let found = match std::fs::read_dir(folder) {
                Ok(found) => found.flatten(),
                Err(e) => {
                    println!("i18n-report: {}: {e}", folder.display());
                    continue;
                }
            };
            codes.extend(found.filter(|entry| entry.path().is_dir()).map(|entry| entry.file_name().to_string_lossy().into_owned()));
        }
        let mut out = String::new();
        let mut others = Vec::new();
        for code in &codes {
            let base = parent(code);
            let rows = Translated::read(
                std::iter::once(code.as_str()).chain(base).flat_map(|code| folders.iter().map(move |folder| (code, folder.join(code)))),
            );
            let missing: Vec<&Entry> = self.entries.iter().filter(|entry| !rows.has(entry)).collect();
            let mut text = format!("# The texts of GlyphCraft without a translation in {code}: context <TAB> English source text <TAB>\n");
            for entry in &missing {
                let _ = writeln!(text, "{}\t{}\t", entry.context.column(), catalog::escape(&entry.source));
            }
            write(code, &text)?;
            if folders.iter().any(|folder| folder.join(code).join(CATALOG).is_file()) {
                let _ = writeln!(out, "  {code}: {} of {} missing", missing.len(), self.entries.len());
            } else {
                others.push(missing.len());
            }
        }
        if let (Some(least), Some(most)) = (others.iter().min(), others.iter().max()) {
            let _ =
                writeln!(out, "  {} languages without a catalog for GlyphCraft: {least} to {most} of {} missing", others.len(), self.entries.len());
        }
        Ok(out)
    }
}

/// The language whose rows stand for those `code` lacks, as craft has it: `pt` for `pt-br`, `es` for `es-419` and `zh-hant` for
/// `zh-hant-hk`, but none for the script of `zh-hant`.
fn parent(code: &str) -> Option<&str> {
    let (parent, region) = code.rsplit_once('-')?;
    let letters = region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic());
    let digits = region.len() == 3 && region.bytes().all(|b| b.is_ascii_digit());
    (letters || digits).then_some(parent)
}

impl Entry {
    fn is_message(&self) -> bool {
        matches!(self.context, Context::Message | Context::MessagePlural)
    }
}

/// The rows of a language.
struct Translated(HashSet<(String, String)>);

impl Translated {
    fn read(folders: impl Iterator<Item = (impl AsRef<str>, PathBuf)>) -> Translated {
        let mut rows = HashSet::new();
        for (code, folder) in folders {
            for name in ["common.tsv", CATALOG] {
                let Ok(text) = std::fs::read_to_string(folder.join(name)) else { continue };
                let (found, _) = catalog::parse(&text, plural_forms(code.as_ref()));
                rows.extend(found.into_iter().map(|row| (key(&row.context, &row.source), row.context)).map(|(key, context)| (context, key)));
            }
        }
        Translated(rows)
    }

    fn has(&self, entry: &Entry) -> bool {
        let source = key(entry.context.column(), &entry.source);
        let has = |context: &str, source: &str| self.0.contains(&(context.to_owned(), source.to_owned()));
        has(entry.context.column(), &source)
            || match &entry.context {
                Context::Plain(_) => has("", &source) || (entry.kind == Kind::Name && has("", &format!("{source}…"))),
                Context::Message => placeholders(&entry.source).is_empty() && has("", &source),
                Context::Plural | Context::MessagePlural => false,
            }
    }
}

/// Rows with the same English but other placeholders, while the list is made.
#[derive(Default)]
struct Rows {
    /// By the context and the [`key`]: each source with its places.
    rows: BTreeMap<(Context, String), Vec<Entry>>,
    without: Vec<Without>,
}

impl Rows {
    fn add(&mut self, kind: Kind, context: Context, source: String, place: String) {
        let forms = if matches!(context, Context::Plural | Context::MessagePlural) { 2 } else { 1 };
        let row = format!("{}\t{}\t{}", context.column(), catalog::escape(&source), catalog::escape(&source));
        if let Err(e) = catalog::parse_row(&row, forms) {
            self.without.push(Without { why: format!("no row can hold it ({e})"), text: source, place });
            return;
        }
        let key = key(context.column(), &source);
        let alike = self.rows.entry((context.clone(), key)).or_default();
        match alike.iter_mut().find(|entry| entry.source == source) {
            Some(entry) => {
                entry.kind = entry.kind.min(kind);
                entry.places.push(place);
            }
            None => alike.push(Entry { kind, context, source, places: vec![place] }),
        }
    }

    fn finish(mut self) -> List {
        // `Tongue::message` finds a whole message among the names, too: one row is enough.
        let plain = |shape: &str| (Context::Plain(String::new()), shape.to_owned());
        let doubled: Vec<(Context, String)> = self
            .rows
            .keys()
            .filter(|(context, shape)| *context == Context::Message && !shape.contains('\u{1}') && self.rows.contains_key(&plain(shape)))
            .cloned()
            .collect();
        for key in doubled {
            let messages = self.rows.remove(&key).unwrap_or_default();
            if let Some(entry) = self.rows.get_mut(&plain(&key.1)).and_then(|entries| entries.first_mut()) {
                for message in messages {
                    // A message is more than what only looks like a name.
                    entry.kind = entry.kind.min(message.kind);
                    entry.places.extend(message.places);
                }
            }
        }
        let mut entries: Vec<Entry> = self
            .rows
            .into_values()
            .filter_map(|alike| {
                // Of several names for the values of one text, the one most places have stands in the list.
                let kind = alike.iter().map(|entry| entry.kind).min()?;
                let mut alike = alike;
                alike.sort_by_key(|entry| std::cmp::Reverse(entry.places.len()));
                let mut places: Vec<String> = alike.iter().flat_map(|entry| entry.places.iter().cloned()).collect();
                let mut seen = HashSet::new();
                places.retain(|place| seen.insert(place.clone()));
                alike.into_iter().next().map(|entry| Entry { kind, places, ..entry })
            })
            .collect();
        entries.sort_by_cached_key(|entry| {
            let place = entry.places.first().cloned().unwrap_or_default();
            let (file, line) =
                place.rsplit_once(':').and_then(|(file, line)| Some((file.to_owned(), line.parse::<usize>().ok()?))).unwrap_or((place, 0));
            // A crate has the name of its folder, with `-` for `_`.
            let folder = file.strip_prefix("crates/").and_then(|rest| rest.split('/').next()).map(|folder| folder.replace('_', "-"));
            let of_window = folder.is_some_and(|folder| is_window(&folder));
            let layer =
                if of_window { 0 } else { ["apps/", "crates/engine"].iter().position(|start| file.starts_with(start)).map_or(3, |at| at + 1) };
            (entry.kind.min(Kind::Error), layer, file, line, entry.source.clone())
        });
        self.without.sort_by(|a, b| (&a.why, &a.place).cmp(&(&b.why, &b.place)));
        List { entries, without: self.without, drawn: Vec::new(), commands: BTreeSet::new() }
    }
}

/// The rows of a list by their English, for the tests.
#[cfg(test)]
fn by_source(list: &List) -> std::collections::HashMap<&str, &Entry> {
    list.entries.iter().map(|entry| (entry.source.as_str(), entry)).collect()
}
