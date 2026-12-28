//! Which masters a change is for: the one in view, by its name, or all of them, with the yellow sign at the end of the row
//! when something is not as it should be.

use egui::Ui;

use super::{Tabs, warning};

/// The longest name of a master that is shown whole.
const LONGEST: usize = 20;

pub struct Masters<'a> {
    this: &'a str,
    all: bool,
    sign: Option<&'a str>,
}

impl<'a> Masters<'a> {
    pub fn new(this: &'a str, all: bool) -> Masters<'a> {
        Masters { this, all, sign: None }
    }

    /// The yellow sign, with what is wrong under the pointer.
    pub fn sign(self, what: Option<&'a str>) -> Masters<'a> {
        Masters { sign: what, ..self }
    }

    /// Gives `true` when *All* was taken, `false` when the one master was.
    pub fn show(self, ui: &mut Ui) -> Option<bool> {
        let this = if self.this.chars().count() > LONGEST {
            format!("{}…", self.this.chars().take(LONGEST).collect::<String>())
        } else {
            self.this.to_owned()
        };
        let taken = Tabs::new("Masters", &[&this, "All"], usize::from(self.all)).fitted().show(ui);
        if let Some(what) = self.sign {
            warning(ui, what);
        }
        taken.map(|at| at == 1)
    }
}
