//! Save as Template in the menu of Proof (`dialog.saveProofTemplate`): asks for the name to keep the settings of the proof
//! under. `places.proofTemplate` without a name opens it.

use super::fields::Field;
use super::spec::{DialogSpec, Fields};
use crate::places::proof::templates::{COMMAND, KEEP, MAX_NAME};

pub const SAVE: &str = "dialog.saveProofTemplate";

pub const SPECS: &[DialogSpec] =
    &[DialogSpec::new(SAVE, "Save as Template", COMMAND, Fields::Fixed(|_| vec![Field::text(KEEP, "Name", MAX_NAME, "The name of the template")]))
        .run_on_ok()
        .buttons("Save", "")
        .message("Keeps the settings of Proof on this computer, for every font. A template of the same name is replaced.")];
