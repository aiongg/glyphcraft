//! Window › Workspace › Save Workspace (`dialog.saveWorkspace`): asks for the name to keep the arrangement of the window
//! with places under. `places.arrange` without parameters opens it.

use super::fields::Field;
use super::spec::{DialogSpec, Fields};
use crate::places::frame::arrange::MAX_NAME;

pub const SAVE: &str = "dialog.saveWorkspace";

pub const SPECS: &[DialogSpec] = &[DialogSpec::new(
    SAVE,
    "Save Workspace",
    "places.arrange",
    Fields::Fixed(|_| vec![Field::text("saveAs", "Name", MAX_NAME, "The name of the workspace")]),
)
.run_on_ok()
.buttons("Save", "")
.message("Keeps which panels are open, where they stand and how large they are. A workspace of the same name is replaced.")];
