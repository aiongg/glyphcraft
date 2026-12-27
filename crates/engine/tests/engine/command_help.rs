//! The help text of commands: `spec/help.toml`, `commands.help`, the listings that carry it and More Info's panels.

use glyphcraft_engine::window_commands::{self, WINDOW_COMMANDS};
use glyphcraft_engine::{Session, command_specs, help};
use serde_json::{Value, json};
