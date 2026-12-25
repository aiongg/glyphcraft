//! The texts of the Macro Panel's editor: which one is in it, and those one left without saving them.
//!
//! The editor is one for the whole window, whatever panels show it, so this stands beside its text in [`ConsoleState`].
//! No text that a file lacks goes away because another one takes its place in the editor: [`ConsoleState::choose`] and
//! [`ConsoleState::open_text`] put it aside, and only [`ConsoleState::drop_text`] takes it away. What the scripts folder
//! lacks is kept over a restart too: [`ConsoleState::note_texts`] gives it to `user_store`, and
//! [`ConsoleState::take_texts`] takes it back.

use glyphcraft_engine::file_access::{self, Reader, Scope};
use glyphcraft_engine::macros::Macro;
use serde_json::{Value, json};

use super::console::ConsoleState;
use crate::shell::macro_editor::MAX_EDITOR_BYTES;

/// Most texts that wait beside the one in the editor.
pub const MAX_WAITING: usize = 99;

/// The key that says of a kept text that an agent wrote it.
const BY_AGENT: &str = "byAgent";

/// What a text belongs to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Which {
    /// No script of the folder. Such texts are counted from 1.
    Loose(usize),
    /// The script at this path in the scripts folder. The folder may have lost it.
    Script(String),
}

impl Default for Which {
    fn default() -> Self {
        Which::Loose(1)
    }
}

/// A text that is not in the editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub which: Which,
    text: String,
    pub header: Macro,
    /// A file outside of the scripts folder has it like this.
    filed: bool,
}

type Parts<'a> = (&'a Which, &'a str, &'a Macro, bool);

impl Waiting {
    fn parts(&self) -> Parts<'_> {
        (&self.which, &self.text, &self.header, self.filed)
    }

    fn write(&self, in_editor: bool) -> Value {
        let mut out = json!({ "text": self.text, "header": self.header.to_json(), "filed": self.filed, "inEditor": in_editor });
        let (key, value) = match &self.which {
            Which::Loose(n) => ("loose", json!(n)),
            Which::Script(path) => ("script", json!(path)),
        };
        if let Some(map) = out.as_object_mut() {
            map.insert(key.into(), value);
        }
        out
    }

    /// Reads what [`Waiting::write`] gave, and whether it was in the editor. Only the text must be there: a header that
    /// cannot be read costs what it says, and a text that belongs to nothing is loose.
    fn read(value: &Value) -> Option<(Waiting, bool)> {
        let text = value.get("text")?.as_str().filter(|text| text.len() <= MAX_EDITOR_BYTES)?;
        let mut header = value.get("header").and_then(|header| Macro::from_value(header).ok()).unwrap_or_default();
        header.steps.clear();
        let which = match value.get("script").and_then(Value::as_str).filter(|path| !path.is_empty()) {
            Some(path) => Which::Script(path.to_string()),
            None => {
                let n = value.get("loose").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
                Which::Loose(n.filter(|n| (1..=MAX_WAITING + 1).contains(n)).unwrap_or(1))
            }
        };
        let is = |key: &str| value.get(key).and_then(Value::as_bool) == Some(true);
        Some((Waiting { which, text: text.to_string(), header, filed: is("filed") }, is("inEditor")))
    }
}

/// What the editor's text belongs to, and the texts that wait.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptTexts {
    on: Which,
    /// The text in the editor as its file has it: of a script the one in the folder, of a loose text the file it was
    /// opened from or written to. Empty without one.
    saved: String,
    /// None of them is the one in the editor, and no two belong to the same.
    waiting: Vec<Waiting>,
    /// What [`ConsoleState::note_texts`] gave last.
    noted: Vec<Waiting>,
    /// The texts that confined requests put into the editor, and who. One is the person's once they change it: it is another
    /// text then.
    lent: Vec<(String, Reader)>,
}

impl ScriptTexts {
    pub fn on(&self) -> &Which {
        &self.on
    }

    pub fn waiting(&self) -> &[Waiting] {
        &self.waiting
    }

    pub fn waits(&self, which: &Which) -> bool {
        self.waiting.iter().any(|text| text.which == *which)
    }

    /// The first loose text that does not wait.
    fn free(&self) -> Which {
        (1..=self.waiting.len()).map(Which::Loose).find(|which| !self.waits(which)).unwrap_or(Which::Loose(self.waiting.len() + 1))
    }
}

impl ConsoleState {
    /// The one this thread works for put the text into the editor.
    pub fn lend_text(&mut self) {
        let here = Reader::here();
        if !here.is_free() {
            self.lend_text_of(here);
        }
    }

    /// `reader` put the text into the editor that is there now.
    pub fn lend_text_of(&mut self, reader: Reader) {
        let (editor, waiting) = (&self.editor, &self.scripts.waiting);
        self.scripts.lent.retain(|(text, _)| text != editor && waiting.iter().any(|one| one.text == *text));
        if !editor.trim().is_empty() {
            self.scripts.lent.push((editor.clone(), reader));
        }
    }

    /// With whose rights the one this thread works for runs or saves the text in the editor.
    pub fn rights_of_text(&self) -> Scope {
        let given = self.scripts.lent.iter().find(|(text, _)| *text == self.editor).filter(|_| Reader::here().is_free());
        given.map_or_else(file_access::scope, |(_, reader)| reader.scope())
    }

    /// Whether the scripts folder lacks what is in the editor.
    pub fn unsaved(&self) -> bool {
        match self.scripts.on {
            Which::Loose(_) => !self.editor.is_empty(),
            Which::Script(_) => self.editor != self.scripts.saved,
        }
    }

    /// Whether a file outside of the scripts folder has the loose text in the editor.
    fn filed(&self) -> bool {
        matches!(self.scripts.on, Which::Loose(_)) && !self.editor.is_empty() && self.editor == self.scripts.saved
    }

    /// The text in the editor, when something would be lost with it.
    fn in_editor(&self) -> Option<Parts<'_>> {
        let some = match self.scripts.on {
            Which::Loose(_) => !self.editor.trim().is_empty(),
            Which::Script(_) => self.editor != self.scripts.saved,
        };
        some.then_some((&self.scripts.on, self.editor.as_str(), &self.editor_macro, self.filed()))
    }

    /// Every text that would be lost, that of the editor first.
    fn every_text(&self) -> impl Iterator<Item = Parts<'_>> {
        self.in_editor().into_iter().chain(self.scripts.waiting.iter().map(Waiting::parts))
    }

    /// The texts of [`ConsoleState::every_text`] in the order they are kept in: first those no file has, so that one a
    /// file has never takes their room.
    fn unkept(&self) -> impl Iterator<Item = Parts<'_>> {
        self.every_text().filter(|(.., filed)| !filed).chain(self.every_text().filter(|(.., filed)| *filed))
    }

    /// Has the text in the editor wait, when something would be lost with it. What is in the editor then is to be replaced.
    fn put_aside(&mut self) {
        let left = self.in_editor().map(own);
        self.scripts.waiting.extend(left);
    }

    /// Puts the text of `which` into the editor: the one that waits, else that of its file, `file`. The one that was there
    /// waits. When there is no room for it nothing changes.
    pub fn choose(&mut self, which: &Which, file: (String, Macro)) -> Result<(), String> {
        if self.scripts.on == *which {
            return Ok(());
        }
        let waits = self.scripts.waits(which);
        if !waits && self.in_editor().is_some() && self.scripts.waiting.len() >= MAX_WAITING {
            return Err(full());
        }
        self.put_aside();
        let (mut comes, stays): (Vec<_>, Vec<_>) = std::mem::take(&mut self.scripts.waiting).into_iter().partition(|text| text.which == *which);
        self.scripts.waiting = stays;
        self.scripts.on = which.clone();
        let (saved, header) = file;
        match comes.pop() {
            Some(text) => {
                self.scripts.saved = if text.filed { text.text.clone() } else { saved };
                self.editor = text.text;
                self.editor_macro = text.header;
            }
            None => {
                self.editor.clone_from(&saved);
                self.scripts.saved = saved;
                self.editor_macro = header;
            }
        }
        Ok(())
    }

    /// Puts the text of a file outside of the scripts folder into the editor, as a loose text. The one that was there waits.
    /// Texts that are as their files have them make room for it. When there is no room nothing changes.
    pub fn open_text(&mut self, text: String, header: Macro) -> Result<(), String> {
        let aside = self.in_editor().is_some_and(|(.., filed)| !filed);
        if aside && self.scripts.waiting.iter().filter(|text| !text.filed).count() >= MAX_WAITING {
            return Err(full());
        }
        self.scripts.waiting.retain(|text| !text.filed);
        if aside {
            self.put_aside();
        }
        self.scripts.on = self.scripts.free();
        self.scripts.saved.clone_from(&text);
        self.editor = text;
        self.editor_macro = header;
        Ok(())
    }

    /// Takes the text in the editor away for good. The editor then has an empty loose text.
    pub fn drop_text(&mut self) {
        self.editor.clear();
        self.editor_macro = Macro::default();
        self.scripts.saved.clear();
        self.scripts.on = self.scripts.free();
    }

    /// The script in the editor is no longer in the folder. A text that was as its file had it goes too; one that was
    /// changed stays, and no file has it from here on.
    pub fn lost_file(&mut self) {
        if self.editor == self.scripts.saved {
            self.drop_text();
        } else {
            self.scripts.saved.clear();
        }
    }

    /// The text in the editor was written to its file.
    pub fn wrote_file(&mut self) {
        self.scripts.saved.clone_from(&self.editor);
    }

    /// The texts to keep over a restart, when they changed since the last call: what [`ConsoleState::take_texts`] takes.
    pub fn note_texts(&mut self) -> Option<Value> {
        if self.unkept().eq(self.scripts.noted.iter().map(Waiting::parts)) {
            return None;
        }
        let noted: Vec<Waiting> = self.unkept().map(own).collect();
        let written = self.written(&noted);
        self.scripts.noted = noted;
        Some(Value::Array(written))
    }

    fn written(&self, texts: &[Waiting]) -> Vec<Value> {
        let agents = |text: &Waiting| self.scripts.lent.iter().any(|(lent, _)| *lent == text.text);
        let write = |text: &Waiting| {
            let mut out = text.write(text.which == self.scripts.on);
            if let Some(map) = out.as_object_mut().filter(|_| agents(text)) {
                map.insert(BY_AGENT.into(), json!(true));
            }
            out
        };
        texts.iter().map(write).collect()
    }

    /// The texts a restart loses, where `fitting` says which of all the texts [`ConsoleState::note_texts`] gives are kept. One
    /// that a file has is not lost.
    pub fn lost_texts(&self, fitting: impl FnOnce(&[Value]) -> Vec<bool>) -> Vec<Waiting> {
        let all: Vec<Waiting> = self.unkept().map(own).collect();
        let stays = fitting(&self.written(&all));
        all.into_iter().zip(stays).filter(|(text, stays)| !stays && !text.filed).map(|(text, _)| text).collect()
    }

    /// Takes the texts of the last run back, as the window opens: a loose text that was in the editor stands there again,
    /// and the others wait. One that cannot be read costs only itself.
    pub fn take_texts(&mut self, kept: &Value) {
        // Which folders the agent had is not kept.
        let agents = kept.as_array().into_iter().flatten().filter(|text| text.get(BY_AGENT).and_then(Value::as_bool) == Some(true));
        let texts = agents.filter_map(|text| text.get("text")?.as_str()).take(MAX_WAITING + 1);
        self.scripts.lent.extend(texts.filter_map(|text| Some((text.to_string(), crate::dialogs::lent::nobody()?))));
        let mut before = None;
        for (mut text, in_editor) in kept.as_array().into_iter().flatten().filter_map(Waiting::read).take(MAX_WAITING + 1) {
            if self.scripts.waits(&text.which) {
                text.which = self.scripts.free();
            }
            if in_editor && matches!(text.which, Which::Loose(_)) {
                before = Some(text.which.clone());
            }
            self.scripts.waiting.push(text);
        }
        // The empty text the editor begins with is none of them.
        self.drop_text();
        if let Some(which) = before
            && let Err(why) = self.choose(&which, Default::default())
        {
            log::warn!("{why}");
        }
        self.scripts.noted = self.unkept().map(own).collect();
    }
}

fn own((which, text, header, filed): Parts<'_>) -> Waiting {
    Waiting { which: which.clone(), text: text.to_string(), header: header.clone(), filed }
}

fn full() -> String {
    format!("{MAX_WAITING} scripts wait to be saved: save or delete one of them first")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::places::frame::work::scripts_fitting;

    /// What was kept comes from a file: each entry that has a text gives it, whatever else is wrong with it.
    #[test]
    fn an_entry_that_cannot_be_read_costs_only_itself() {
        let mut console = ConsoleState::default();
        console.take_texts(&json!([
            7,
            { "text": 7 },
            { "text": "a" },
            { "text": "b", "loose": 1, "header": 7 },
            { "text": "c", "script": "x.fcmacro", "inEditor": true },
            { "text": "d", "script": "x.fcmacro" },
            { "text": "e", "loose": 1e99, "inEditor": true },
        ]));
        assert_eq!(console.editor, "e");
        assert_eq!(console.note_texts(), None, "nothing changed");
        let waiting: Vec<Which> = console.scripts.waiting().iter().map(|text| text.which.clone()).collect();
        let mut texts = vec![console.editor.clone()];
        for which in &waiting {
            console.choose(which, Default::default()).unwrap();
            texts.push(console.editor.clone());
        }
        texts.sort();
        assert_eq!(texts, ["a", "b", "c", "d", "e"]);

        let kept = console.note_texts().unwrap();
        let mut again = ConsoleState::default();
        again.take_texts(&kept);
        assert_eq!(again.note_texts(), None);
        assert_eq!(again.scripts.waiting().len(), 4);
        let mut nothing = ConsoleState::default();
        nothing.take_texts(&json!("nothing"));
        assert_eq!(nothing, ConsoleState::default());
    }

    /// Whose a text is outlives another one in the editor and a restart, and ends with the first change.
    #[test]
    fn a_text_of_an_agents_stays_the_agents_until_it_is_changed() {
        let roots = file_access::AutomationRoots::for_agents(None, None, None).unwrap();
        let mut console = ConsoleState::default();
        file_access::confine(Some(&roots), || {
            console.editor = "agent".into();
            console.lend_text();
        });
        assert!(console.rights_of_text().is_request());
        console.open_text("person".into(), Macro::default()).unwrap();
        assert!(!console.rights_of_text().is_request());

        let mut again = ConsoleState::default();
        again.take_texts(&console.note_texts().unwrap());
        for mut console in [console, again] {
            console.choose(&Which::Loose(1), Default::default()).unwrap();
            assert_eq!(console.editor, "agent");
            assert!(console.rights_of_text().is_request());
            console.editor.push('!');
            assert!(!console.rights_of_text().is_request());
        }
    }

    #[test]
    fn a_text_that_has_no_room_to_wait_stays_in_the_editor() {
        let mut console = ConsoleState::default();
        for n in 0..=MAX_WAITING {
            console.editor = format!("text {n}");
            let opened = console.open_text("file".into(), Macro::default());
            assert_eq!(opened.is_ok(), n < MAX_WAITING, "{n}");
        }
        assert_eq!(console.editor, format!("text {MAX_WAITING}"));
        assert!(console.choose(&Which::Script("x.fcmacro".into()), Default::default()).is_err());
        assert_eq!((console.editor, console.scripts.waiting.len()), (format!("text {MAX_WAITING}"), MAX_WAITING));
    }

    /// The text in the editor is in a file, so the one that is nowhere else gets the room first.
    #[test]
    fn a_text_a_file_has_takes_no_room_from_one_that_none_has() {
        let mut console = ConsoleState { editor: "a".repeat(100 * 1024), ..Default::default() };
        console.open_text("b".repeat(200 * 1024), Macro::default()).unwrap();
        assert!(console.lost_texts(scripts_fitting).is_empty());
        let kept = console.note_texts().unwrap();
        assert_eq!(kept[0]["text"].as_str().map(str::len), Some(100 * 1024));
    }
}
