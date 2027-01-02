//! The window of the app. It shows what the app's [`Registry`] holds and knows none of it by name: a new panel, dialog or
//! menu row changes nothing here (`docs/window.md`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`app`] | the app loop: a frame is drawn, then what the parts asked for is carried out |
//! | `window` | what one window remembers, and its frame |
//! | `title`, `bar`, `tabs`, `tools` | the fixed parts, from top to bottom |
//! | `dock` | the panels, the icon column and the page between them; the workspaces |
//! | `workspaces` | arrangements of the panels under a name, and what was moved in each |
//! | `kept` | panels, workspaces, open fonts and tabs from one run to the next |
//! | `menus` | the menu bar and context menus from the list |
//! | `keys` | the keys of the rows, and those a person gave them in Settings |
//! | `native` | the menu bar of a Mac |
//! | `rows` | the menu rows the shell carries out itself |
//! | `surfaces` | windows and dialogs |
//! | `dialog` | the frame of every dialog and question |
//! | `windows` | a window for each font, and more of the same one |
//! | `start`, `recent` | the window without a font, and the fonts opened last |
//! | `folder` | where all of it is kept from one run to the next |
//! | `services`, `watch` | settings, copies of unsaved work, files another program changes |
//! | `faults` | what the window does when a part, a step or the window itself has a fault |
//! | `crash` | the question about a report after a crash |
//! | `files`, `asking`, `closing` | opening and saving, and what is asked before |
//! | `agents` | agents the person lets into the window |
//! | `control` | the control channel: screenshots, clicks and keys from outside |
//! | `watching` | the pointer, the keys and the caption for a person who watches what comes over it |
#![forbid(unsafe_code)]

mod agents;
mod apart;
pub mod app;
mod asides;
mod asking;
mod bar;
mod closing;
mod commanded;
mod control;
mod crash;
mod dialog;
mod dock;
mod drawing_clip;
mod faces;
mod faults;
mod files;
mod finishing;
mod fit;
mod folder;
mod help;
mod help_words;
mod kept;
mod keys;
mod menus;
mod narrow;
mod native;
mod opening;
mod pastes;
mod presses;
mod pulled;
mod recent;
mod rows;
mod saving;
mod services;
mod start;
mod surfaces;
mod tabs;
mod themes;
mod title;
mod tools;
mod undo;
mod watch;
mod watching;
mod window;
mod windows;
mod working;
mod workspaces;

pub use app::{Options, run};
pub use glyphcraft_kit::Registry;
pub use glyphcraft_kit::tongue::Extra;
