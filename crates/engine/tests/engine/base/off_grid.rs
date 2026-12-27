//! `cmd::off_grid` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine_base::cmd::off_grid::TAKES;

#[test]
fn the_list_is_sorted_and_names_commands_that_exist() {
    assert!(TAKES.is_sorted());
    for id in TAKES {
        assert!(glyphcraft_engine::cmd::find_command(id).is_some(), "{id}");
    }
}
