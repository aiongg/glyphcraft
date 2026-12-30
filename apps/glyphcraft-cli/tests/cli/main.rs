//! Integration tests of the command line tool.
//!
//! One test binary for the crate: each file beside this one is a module, so the crate links
//! once. Run one module with `cargo test -p glyphcraft-cli --test cli <module>::`.

mod autohint;
mod bench;
mod check;
mod commands;
mod compile;
mod control;
mod convert;
mod convert_designspace;
mod dehint;
mod dump;
mod failures;
mod features;
mod file_tools;
mod global;
mod global_options;
mod info;
mod inputs_outputs;
mod inspect;
mod mcp;
mod merge;
mod oracle;
mod outlines;
mod proof;
mod run;
mod settings;
mod sources;
mod stems;
mod subset;
mod tables;
mod variations;
