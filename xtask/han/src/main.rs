//! `cargo run -p glyphcraft-han-data -- <step> <folder>`: the data files about Han characters, and the character lists of CID fonts.

use std::path::Path;
use std::process::ExitCode;

mod cid_lists;
mod han_parts;
mod han_places;
mod han_readings;
mod han_sets;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent) else {
        eprintln!("the repository isn't where this was built");
        return ExitCode::FAILURE;
    };
    let result = match args.first().map(String::as_str) {
        Some("han-sets") => han_sets::run(root, &rest),
        Some("han-readings") => han_readings::run(root, &rest),
        Some("han-parts") => han_parts::run(root, &rest),
        Some("han-places") => han_places::run(root, &rest),
        Some("cid-lists") => cid_lists::run(root, &rest),
        _ => Err("usage: han-sets | han-readings | han-parts | han-places | cid-lists <folder>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
