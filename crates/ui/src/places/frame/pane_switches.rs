//! The panes on and off: all at once (the button in the bar, `\\`, Window › Palette), one by one (View › Left Pane and
//! Right Pane), the second place (View › Split Window), and the window back to how it starts (View › Reset Window).
//!
//! Hiding all of them leaves each pane as it is, so they come back alike. What is asked for always shows: a pane that is
//! turned on while all are hidden comes back alone, the second place with the panels of Edit where Edit stands first, and
//! turning all on with none open opens the ones the place has.

use serde_json::{Value, json};

use super::Places;
use super::arrange::{Arrangement, Beside, Pane, SlotSetup};
use crate::app::GlyphCraftApp;
use crate::places::edit::frame::Dock;
use crate::places::{edit, glyphs};
use crate::shell::dock;

impl SlotSetup {
    fn pane(&mut self, left: bool) -> &mut Pane {
        if left { &mut self.left } else { &mut self.right }
    }
}

impl Places {
    /// Whether the menus' pane rows are for the second place: it has the keys, and it shows.
    fn panes_of_second(&self) -> bool {
        self.on_second && self.second.is_some() && !self.window.bare
    }

    /// Whether the place that has the keys has a pane at the left (`left`) or the right.
    pub fn has_pane(&self, left: bool) -> bool {
        let second = self.second.as_ref().filter(|_| self.panes_of_second());
        if second.is_none() && self.docks() {
            // Edit has panels in their place, each with a row of its own.
            return false;
        }
        let slot = second.unwrap_or(&self.first);
        if left { slot.parts.left } else { slot.parts.right }
    }

    /// Whether the pane at the left (`left`) or the right of the place that has the keys shows.
    pub fn pane_shows(&self, left: bool) -> bool {
        let setup = self.window.second.as_ref().filter(|_| self.panes_of_second()).unwrap_or(&self.window.first);
        let pane = if left { setup.left } else { setup.right };
        pane.open && self.has_pane(left) && !self.window.bare
    }

    /// Shows or hides one pane of the place that has the keys; without `on`, the other of what it is.
    pub fn show_pane(&mut self, left: bool, on: Option<bool>) -> Result<(), String> {
        if !self.has_pane(left) {
            return Err("this place has no pane there".into());
        }
        let on = on.unwrap_or(!self.pane_shows(left));
        if self.window.bare {
            if on {
                self.window.bare = false;
                self.window.first.left.open = false;
                self.window.first.right.open = false;
                self.window.first.pane(left).open = true;
            }
            return Ok(());
        }
        let second = self.panes_of_second();
        let setup = self.window.second.as_mut().filter(|_| second).unwrap_or(&mut self.window.first);
        setup.pane(left).open = on;
        Ok(())
    }

    /// Whether a second place shows beside the first.
    pub fn is_split(&self) -> bool {
        self.two()
    }

    /// Shows the second place or takes it away; without `on`, the other of what is, and a `place` that is named shows,
    /// unless `on` is false. The place that stands there stays unless another is named. New beside another place, Edit opens the
    /// glyph that was picked there.
    pub fn split(&mut self, app: &mut GlyphCraftApp, place: Option<&'static str>, on: Option<bool>) -> Result<(), String> {
        if self.doc.is_none() {
            return Err("open a font first".into());
        }
        if !on.unwrap_or(place.is_some() || !self.is_split()) {
            if self.second.is_some() {
                self.settle(app);
                self.beside(app, None);
            }
            return Ok(());
        }
        if self.window.bare {
            self.window.bare = false;
            self.window.first.left.open = false;
            self.window.first.right.open = false;
        }
        let new = self.second.is_none();
        let usual = if self.first.place == glyphs::DEF.id { edit::DEF.id } else { glyphs::DEF.id };
        let Some(place) = place.or(new.then_some(usual)) else { return Ok(()) };
        if new {
            self.beside(app, Some((place, Beside::Right)));
        }
        let picked = new && place == edit::DEF.id && self.desk(&app.view.state, false).is_some_and(glyphcraft_window::Desk::picked);
        let at = if picked { json!({ "glyph": &*self.glyph_of(&app.view.state, false), "fit": false }) } else { Value::Null };
        self.go(app, true, place, &at);
        Ok(())
    }

    /// Whether there is something the button that hides all panes would hide.
    pub fn panes_show(&self) -> bool {
        let (first, parts) = (&self.window.first, self.first.parts);
        let open = if self.docks() { self.dock.any() } else { (parts.left && first.left.open) || (parts.right && first.right.open) };
        !self.window.bare && (open || self.second.is_some())
    }

    /// Whether only the middle and the row at the bottom show: the panels are hidden, and that row has the button that brings
    /// everything back.
    pub(in crate::places) fn strips(&self) -> bool {
        self.window.bare && super::foot_of(self).is_some()
    }

    /// Shows or hides all panes and the second place; without `on`, the other of what is.
    pub fn show_panes(&mut self, on: Option<bool>) {
        let on = on.unwrap_or(!self.panes_show());
        self.window.bare = !on;
        if !on {
            // The second place goes too, and with it what it had of the keyboard.
            self.on_second = false;
        }
        if on && self.docks() {
            if !self.dock.any() {
                self.dock.take(None);
            }
        } else if on && !self.panes_show() {
            self.window.first.left.open = true;
            self.window.first.right.open = true;
        }
    }

    /// Puts the window back to how it starts. The place that shows stays, with its letter and weight.
    pub fn reset(&mut self, app: &mut GlyphCraftApp) {
        self.settle(app);
        let first = SlotSetup { place: self.first.place.to_string(), ..SlotSetup::default() };
        self.arrange(app, Arrangement { first, ..Arrangement::default() });
        self.panels.dock = dock::default_workspace();
        app.view.workspace = dock::bare_workspace();
        self.dock = Dock::default();
        app.view.palette.hidden.clear();
    }

    /// Takes the arrangement kept under `name`.
    pub fn take_setup(&mut self, app: &mut GlyphCraftApp, name: &str) {
        if let Some(window) = self.setups.find(name) {
            self.settle(app);
            self.arrange(app, window);
        }
    }
}
