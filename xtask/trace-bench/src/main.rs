//! `cargo xtask trace-bench [--out DIR] [--folder DIR] [--pages DIR] [--fonts DIR] [--only letters|pages|changes|boxes|model]`
//!
//! Letters drawn from the craft fonts, clean and as an old rough print (blur, spread, tilt,
//! grain, stains and specks from a fixed seed), traced by the tracer of Filter > Trace Image and
//! by `glyphcraft-scan`, and measured against the true outline. One process per example. Writes
//! `sheet.png` (today's, new, true) into the out folder. With `--folder`, the PNG scans in that
//! folder are traced too (a name ending in `-h123` states a type height of 123 pixels); they have
//! no true outline, and nothing of them is kept in the repository.
//!
//! Then whole pages (see [`pages`]): how many letters are found and named right with nothing typed,
//! with six lines typed and with all of it. `--pages` adds the scans of a folder, each with its text
//! in a `.txt` of the same name (`hand…` is handwriting, `…greek…` Greek). A `.box` of the same name holds
//! boxes drawn by a person, one a line: `x0 y0 x1 y1 [name]` in pixels of the scan.
//!
//! Then what a person changes on a page (see [`changes`]), each with its time, and the outlines of
//! letters cut out of the scans of `--pages`, `letters-NAME.png`.
//!
//! Only when asked for (see [`boxes`]): names and boxes of every page, compared with all fonts, with those of a release and with none.
//!
//! Distances and widths are units of a letter whose capitals are 700 high.

mod boxes;
mod changes;
mod draw;
mod measure;
mod model;
mod pages;
mod sheet;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use glyphcraft_geom::{Affine, BezPath, Point, Shape};
use glyphcraft_pathops::trace as old;
use glyphcraft_scan::Picture;
use glyphcraft_scan::average::{Example, average};
use glyphcraft_scan::outline::{Scale, Settings, trace};

const CAP: f64 = 700.0;
/// Paper around a drawn letter, in units.
const MARGIN: f64 = 90.0;

const SERIF: &str = "source-serif-4/SourceSerif4-Regular.ttf";
const MERRI: &str = "merriweather/Merriweather-Regular.ttf";
const TIMES: &str = "liberation-serif/LiberationSerif-Regular.ttf";
const SANS: &str = "inter/Inter-Regular.ttf";

const LETTERS: [(&str, char); 12] = [
    (SERIF, 'n'),
    (SERIF, 'a'),
    (SERIF, 'e'),
    (SERIF, 'R'),
    (SERIF, 'g'),
    (MERRI, 'H'),
    (MERRI, 'S'),
    (MERRI, 'o'),
    (TIMES, 'E'),
    (TIMES, 'm'),
    (TIMES, 'Q'),
    (SANS, 'k'),
];

#[derive(Clone, Copy)]
enum Mode {
    Clean,
    Print,
    Small,
    /// Eight small prints averaged, beside one of them.
    Eight,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Clean => "clean",
            Mode::Print => "print",
            Mode::Small => "small",
            Mode::Eight => "eight",
        }
    }

    /// The height of the capitals in pixels.
    fn type_px(self) -> f64 {
        match self {
            Mode::Clean => 300.0,
            Mode::Print => 140.0,
            Mode::Small | Mode::Eight => 45.0,
        }
    }
}

fn examples() -> Vec<(&'static str, char, Mode)> {
    let mut out = Vec::new();
    for mode in [Mode::Print, Mode::Clean, Mode::Small] {
        out.extend(LETTERS.iter().map(|&(font, c)| (font, c, mode)));
    }
    out.extend([(SERIF, 'e', Mode::Eight), (SERIF, 'a', Mode::Eight), (TIMES, 'm', Mode::Eight), (MERRI, 'H', Mode::Eight)]);
    out
}

struct Args {
    out: PathBuf,
    fonts: PathBuf,
    folder: Option<PathBuf>,
    pages: Option<PathBuf>,
    only: Option<String>,
    one: Option<usize>,
    scan: Option<PathBuf>,
    page: Option<usize>,
    page_scan: Option<PathBuf>,
    /// `page` for the changes on a page, `damaged` for pages without letters, or a scan whose letters are traced.
    changes: Option<PathBuf>,
    /// The number of a drawn page, or a scan.
    boxes: Option<String>,
    model: Option<PathBuf>,
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        out: PathBuf::from("target/trace-bench"),
        fonts: std::env::var_os("CRAFT_FONTS_DIR").map_or_else(|| PathBuf::from("../craft-fonts"), PathBuf::from),
        folder: None,
        pages: None,
        only: None,
        one: None,
        scan: None,
        page: None,
        page_scan: None,
        changes: None,
        boxes: None,
        model: None,
    };
    let mut rest = std::env::args().skip(1);
    while let Some(flag) = rest.next() {
        let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--out" => a.out = value.into(),
            "--fonts" => a.fonts = value.into(),
            "--folder" => a.folder = Some(value.into()),
            "--one" => a.one = Some(value.parse().map_err(|_| "--one needs a number")?),
            "--pages" => a.pages = Some(value.into()),
            "--only" => a.only = Some(value),
            "--page" => a.page = Some(value.parse().map_err(|_| "--page needs a number")?),
            "--page-scan" => a.page_scan = Some(value.into()),
            "--changes" => a.changes = Some(value.into()),
            "--boxes" => a.boxes = Some(value),
            "--model" => a.model = Some(value.into()),
            "--scan" => a.scan = Some(value.into()),
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    Ok(a)
}

/// The tracer of Filter > Trace Image with its defaults, in units.
fn today(picture: &Picture, scale: &Scale) -> Result<Vec<BezPath>, String> {
    let bitmap = old::Bitmap::from_darkness(picture.width(), picture.height(), picture.ink().to_vec()).map_err(|e| e.to_string())?;
    let paths = old::trace(&bitmap, &old::TraceOptions::default()).map_err(|e| e.to_string())?;
    let per = scale.type_units / scale.type_px;
    let place = Affine::scale(per) * Affine::translate((-scale.origin.x, -scale.origin.y));
    Ok(paths.into_iter().map(|p| place * p).collect())
}

fn new(picture: &Picture, scale: &Scale) -> Result<Vec<BezPath>, String> {
    Ok(trace(picture, scale, &Settings::default(), &|| false).map_err(|e| e.to_string())?.paths)
}

/// The frame of a drawn letter: its size in pixels and the scale.
fn frame(truth: &[BezPath], type_px: f64) -> (u32, u32, Scale) {
    let bounds = truth.iter().map(Shape::bounding_box).reduce(|a, b| a.union(b)).unwrap_or_default();
    let px = type_px / CAP;
    let size = |units: f64| ((units + 2.0 * MARGIN) * px).ceil() as u32;
    let origin = Point::new((MARGIN - bounds.x0) * px, (MARGIN - bounds.y0) * px);
    (size(bounds.width()), size(bounds.height()), Scale { type_px, type_units: CAP, origin })
}

/// One example: a row of the sheet and a line of numbers.
fn example(a: &Args, i: usize) -> Result<(), String> {
    let (font, c, mode) = *examples().get(i).ok_or("no such example")?;
    let truth = draw::letter(&a.fonts.join("fonts").join(font), c, CAP)?;
    let (w, h, scale) = frame(&truth, mode.type_px());
    let seed = i as u64 * 977 + 13;
    let rough = !matches!(mode, Mode::Clean);
    let picture = draw::picture(&truth, w, h, &scale, rough.then_some(seed))?;
    let mut columns = Vec::new();
    if matches!(mode, Mode::Eight) {
        let prints: Vec<Picture> = (0..8).map(|k| draw::picture(&truth, w, h, &scale, Some(seed + k))).collect::<Result<_, _>>()?;
        let examples: Vec<Example> = prints.iter().map(|picture| Example { picture, anchor: scale.origin, cut: false }).collect();
        let mean = average(&examples, scale.type_px, &|| false).map_err(|e| e.to_string())?;
        // The anchor in the average is where the origin of every print went.
        let of_mean = Scale { type_px: mean.type_px, type_units: CAP, origin: mean.anchor };
        let one = prints.first().ok_or("no print")?;
        columns.push(("one print", one.clone(), scale, new(one, &scale)?));
        columns.push(("eight averaged", mean.picture.clone(), of_mean, new(&mean.picture, &of_mean)?));
    } else {
        columns.push(("today", picture.clone(), scale, today(&picture, &scale)?));
        columns.push(("new", picture.clone(), scale, new(&picture, &scale)?));
    }
    columns.push(("true", picture.clone(), scale, truth.clone()));
    let numbers: Vec<measure::Numbers> = columns.iter().map(|(_, _, _, paths)| measure::numbers(paths, &truth)).collect();
    let font_path = a.fonts.join("fonts").join(SANS);
    let tiles: Vec<image::RgbImage> = columns
        .iter()
        .zip(&numbers)
        .map(|((title, picture, scale, paths), n)| {
            sheet::tile(&font_path, &format!("{title}: {c} {}", mode.name()), &n.short(), picture, scale, paths, &truth)
        })
        .collect::<Result<_, _>>()?;
    sheet::beside(&tiles).save(a.out.join(format!("row-{i}.png"))).map_err(|e| e.to_string())?;
    for n in &numbers {
        print!("{}\t", n.tsv());
    }
    println!();
    Ok(())
}

/// A scan from the folder: today's and the new outline, no truth.
fn scan(a: &Args, i: usize, path: &Path) -> Result<(), String> {
    let gray = image::open(path).map_err(|e| e.to_string())?.to_luma8();
    let ink: Vec<u8> = gray.as_raw().iter().map(|&v| 255 - v).collect();
    let picture = Picture::new(gray.width(), gray.height(), ink).map_err(|e| e.to_string())?;
    let name = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let type_px = name.rsplit_once("-h").and_then(|(_, n)| n.parse().ok()).unwrap_or(f64::from(picture.height()) * 0.8);
    let scale = Scale { type_px, type_units: CAP, origin: Point::ZERO };
    let font_path = a.fonts.join("fonts").join(SANS);
    let mut tiles = Vec::new();
    for (title, paths) in [("today", today(&picture, &scale)?), ("new", new(&picture, &scale)?)] {
        let n = measure::numbers(&paths, &[]);
        tiles.push(sheet::tile(
            &font_path,
            &format!("{title}: {name}"),
            &format!("{} nodes, {} extremes missing", n.nodes, n.missing),
            &picture,
            &scale,
            &paths,
            &[],
        )?);
        print!("{}\t", n.tsv());
    }
    println!();
    sheet::beside(&tiles).save(a.out.join(format!("row-{i}.png"))).map_err(|e| e.to_string())
}

fn scans(folder: Option<&Path>) -> Vec<PathBuf> {
    let Some(folder) = folder else { return Vec::new() };
    let mut out: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .collect();
    out.sort();
    out
}

/// Every page in a process of its own, all at once.
fn read_pages(a: &Args) -> Result<(), String> {
    let own = (0..pages::SETS.len()).map(|i| ("--page", i.to_string()));
    let scans = pages::scans(a.pages.as_deref()).into_iter().map(|p| ("--page-scan", p.display().to_string()));
    at_once(a, own.chain(scans).collect())
}

/// The changes alone on the machine, for their times; then the letters of every scan.
fn change_pages(a: &Args) -> Result<(), String> {
    at_once(a, vec![("--changes", "page".to_string())])?;
    at_once(
        a,
        std::iter::once("damaged".to_string())
            .chain(pages::scans(a.pages.as_deref()).into_iter().map(|p| p.display().to_string()))
            .map(|p| ("--changes", p))
            .collect(),
    )
}

fn at_once(a: &Args, parts: Vec<(&str, String)>) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let children: Vec<_> = parts
        .into_iter()
        .map(|(flag, value)| {
            let mut command = Command::new(&me);
            command.arg(flag).arg(&value).arg("--out").arg(&a.out).arg("--fonts").arg(&a.fonts);
            command.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())
        })
        .collect::<Result<_, _>>()?;
    for child in children {
        let done = child.wait_with_output().map_err(|e| e.to_string())?;
        print!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr));
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let a = args()?;
    if let Some(i) = a.one {
        return match &a.scan {
            Some(path) => scan(&a, i, path),
            None => example(&a, i),
        };
    }
    let fonts = a.fonts.join("fonts");
    if let Some(i) = a.page {
        return pages::page(i, &a.out, &fonts);
    }
    if let Some(path) = &a.page_scan {
        return pages::scan(path, &a.out, &fonts);
    }
    if let Some(path) = &a.model {
        return model::scan(path, &fonts);
    }
    if let Some(what) = &a.boxes {
        return match what.parse() {
            Ok(i) => boxes::page(i, &a.out, &fonts),
            Err(_) => boxes::scan(Path::new(what), &a.out, &fonts),
        };
    }
    if let Some(what) = &a.changes {
        return match what.to_str() {
            Some("page") => changes::changes(&fonts),
            Some("damaged") => changes::damaged(&fonts),
            _ => changes::letters(what, &a.out, &fonts),
        };
    }
    std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
    let only = |part: &str| a.only.as_deref().is_none_or(|o| o == part);
    if only("pages") {
        read_pages(&a)?;
    }
    if only("changes") {
        change_pages(&a)?;
    }
    if a.only.as_deref() == Some("model") {
        let scans = pages::scans(a.pages.as_deref()).into_iter().map(|p| ("--model", p.display().to_string()));
        at_once(&a, scans.collect())?;
    }
    if a.only.as_deref() == Some("boxes") {
        let scans = pages::scans(a.pages.as_deref()).into_iter().map(|p| p.display().to_string());
        at_once(&a, (0..pages::SETS.len()).map(|i| i.to_string()).chain(scans).map(|what| ("--boxes", what)).collect())?;
    }
    if !only("letters") {
        return Ok(());
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let extra = scans(a.folder.as_deref());
    let all = examples();
    let total = all.len() + extra.len();
    let at_once = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let mut lines = Vec::new();
    for group in (0..total).collect::<Vec<_>>().chunks(at_once) {
        let children: Vec<_> = group
            .iter()
            .map(|&i| {
                let mut command = Command::new(&me);
                command.arg("--one").arg(i.to_string()).arg("--out").arg(&a.out).arg("--fonts").arg(&a.fonts);
                if let Some(path) = i.checked_sub(all.len()).and_then(|k| extra.get(k)) {
                    command.arg("--scan").arg(path);
                }
                command.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())
            })
            .collect::<Result<_, _>>()?;
        for (&i, child) in group.iter().zip(children) {
            let done = child.wait_with_output().map_err(|e| e.to_string())?;
            if !done.status.success() {
                return Err(format!("example {i} failed: {}", String::from_utf8_lossy(&done.stderr)));
            }
            lines.push(String::from_utf8_lossy(&done.stdout).trim().to_string());
        }
    }
    measure::report(&all.iter().map(|&(_, c, mode)| (c, mode.name())).collect::<Vec<_>>(), &lines);
    // Two sheets: the old rough prints with the averages, and the clean and small ones.
    let pick = |wanted: &dyn Fn(usize) -> bool| -> Result<Vec<image::RgbImage>, String> {
        (0..total)
            .filter(|&i| wanted(i))
            .map(|i| image::open(a.out.join(format!("row-{i}.png"))).map(|p| p.to_rgb8()).map_err(|e| e.to_string()))
            .collect()
    };
    let is = |i: usize, names: &[&str]| all.get(i).is_some_and(|(_, _, m)| names.contains(&m.name()));
    let save = |name: &str, rows: Vec<image::RgbImage>| {
        if rows.is_empty() { Ok(()) } else { sheet::below(&rows).save(a.out.join(name)).map_err(|e| e.to_string()) }
    };
    save("sheet.png", pick(&|i| is(i, &["print", "eight"]))?)?;
    save("sheet-clean.png", pick(&|i| is(i, &["clean"]))?)?;
    save("sheet-small.png", pick(&|i| is(i, &["small"]))?)?;
    save("sheet-scans.png", pick(&|i| i >= all.len())?)?;
    println!("sheets in {}", a.out.display());
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("trace-bench: {e}");
            ExitCode::FAILURE
        }
    }
}
