//! A dialog built from its spec and what it is given: the fields, the values it opens with, the targets, and how
//! values become the command's parameters. `dialog.describe`, `dialog.check` and `dialog.params` build one per request;
//! an open dialog (`super::session`) keeps one.

use serde_json::{Map, Value, json};

use super::fields::{self, Field, Kind, lock_key};
use super::spec::{DialogSpec, Fields, Mode, Shaped, Tab};
use crate::Session;

/// A dialog as it opens.
#[derive(Clone, Debug)]
pub struct Built {
    pub id: String,
    pub spec: DialogSpec,
    /// The tabs, when the dialog is one tab of several, and the position of this one.
    pub tabs: Option<(&'static [Tab], usize)>,
    pub fields: Vec<Field>,
    /// Each field's value, by key.
    pub values: Map<String, Value>,
    /// What the command acts on (glyph, glyphs, layer, points…): the given parameters that are no field's.
    pub targets: Map<String, Value>,
    /// How the field values become the command's parameters, for a dialog whose fields are shaped.
    pub shaped: Option<Shaped>,
    /// The fields the dialog fills from the parameters ([`super::spec::Annotate`]): shown, never sent.
    pub annotated: Vec<String>,
    /// The window title.
    pub title: String,
    /// The fields that must be given a value.
    pub required: Vec<String>,
}

/// The tabs of a dialog and the position of the one shown.
pub type ShownTab = (&'static [Tab], usize);

/// What is wrong with a dialog's values: the field it is about (`None`: the dialog's own), and the message.
pub type FieldErrors = Vec<(Option<String>, String)>;

/// The spec `id` names and its tabs; a dialog with tabs gives the tab `tab` (its id, its dialog's id or its position;
/// the first when `None`).
pub fn resolve(spec: DialogSpec, tab: Option<&Value>) -> Result<(DialogSpec, Option<ShownTab>), String> {
    let Fields::Tabs(list) = spec.fields else {
        return Ok((spec, super::tab_of(spec.id)));
    };
    let at = match tab {
        None | Some(Value::Null) => 0,
        Some(tab) => tab_at(list, spec.title, tab)?,
    };
    let tab = list.get(at).ok_or_else(|| format!("`{}` has no tabs", spec.title))?;
    Ok((tab.dialog, Some((list, at))))
}

/// The position of `tab` (a tab's id, its dialog's id or its position) in `list`, the tabs of the dialog `title`.
pub fn tab_at(list: &[Tab], title: &str, tab: &Value) -> Result<usize, String> {
    match tab {
        Value::String(name) => list
            .iter()
            .position(|t| t.id == name.as_str() || t.dialog.id == name.as_str())
            .ok_or_else(|| format!("`{title}` has no tab `{name}`; its tabs are {}", tab_names(list))),
        v => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n < list.len())
            .ok_or_else(|| format!("`tab` must be a tab id or a position below {}", list.len())),
    }
}

fn tab_names(list: &[Tab]) -> String {
    list.iter().map(|t| t.id).collect::<Vec<_>>().join(", ")
}

/// Builds the dialog `spec` on the parameters `given` (targets and field values in the command's shape). A field keyed
/// `master` opens on `master` unless `given` sets it.
pub fn build(
    session: &mut Session,
    spec: DialogSpec,
    tabs: Option<(&'static [Tab], usize)>,
    given: &Map<String, Value>,
    master: Option<&str>,
) -> Result<Built, String> {
    let mut shaped = None;
    let mut given = given.clone();
    crate::doc_ref::settle(session, spec.command, &mut given)?;
    let mut title = None;
    let mut required = Vec::new();
    let fields = match spec.fields {
        Fields::Filter => fields::filter_fields(&super::filter_entry(spec.command).ok_or_else(|| format!("`{}` is not a filter", spec.command))?)?,
        Fields::Fixed(list) => list(session),
        Fields::Targeted(list) => list(session, &given)?,
        Fields::TargetedShaped(list, params) => {
            shaped = Some(Shaped { fields: |_| Vec::new(), given: |_, given| Ok(given.clone()), params, link: |_, _| {} });
            list(session, &given)?
        }
        Fields::Made(make, params) => {
            shaped = Some(Shaped { fields: |_| Vec::new(), given: |_, given| Ok(given.clone()), params, link: |_, _| {} });
            let made = make(session, &given)?;
            title = made.title;
            required = made.required;
            made.fields
        }
        Fields::Shaped(s) => {
            shaped = Some(s);
            given = (s.given)(session, &given)?;
            (s.fields)(session)
        }
        Fields::Tabs(list) => return Err(format!("`{}` has tabs: name one of them ({})", spec.title, tab_names(list))),
    };
    if fields.len() > fields::MAX_FIELDS {
        return Err(format!("a dialog has at most {} fields", fields::MAX_FIELDS));
    }
    let mut values = fields::initial_values(&fields, &given)?;
    let targets: Map<String, Value> = given.iter().filter(|(k, _)| !values.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    super::filters::first_values(session, spec.command, &given, &targets, &mut values);
    if !given.contains_key("master")
        && let Some(master) = master
        && let Some(field) = fields.iter().find(|f| f.key == "master")
        && let Ok(v) = field.check(&json!(master))
    {
        values.insert("master".into(), v);
    }
    let title = title.unwrap_or_else(|| spec.title.to_string());
    let mut built = Built { id: super::id_of(&spec), spec, tabs, fields, values, targets, shaped, annotated: Vec::new(), title, required };
    built.link("");
    built.annotate(session);
    Ok(built)
}

impl Built {
    /// The field `key`, or why there is none.
    pub fn field(&self, key: &str) -> Result<&Field, String> {
        self.fields.iter().find(|f| f.key == key).ok_or_else(|| {
            let keys: Vec<&str> = self.fields.iter().map(|f| f.key.as_str()).collect();
            format!("the dialog has no field `{key}`; its fields are {}", keys.join(", "))
        })
    }

    /// Brings linked fields in step after field `changed` took a value (empty when the dialog opens), and gives every
    /// field whose lock is closed the value of the field it is the same as.
    pub fn link(&mut self, changed: &str) {
        if let Some(s) = &self.shaped {
            (s.link)(&mut self.values, changed);
        }
        for f in &self.fields {
            let Some(other) = &f.same_as else { continue };
            let locked = self.values.get(&lock_key(&f.key)).and_then(Value::as_bool).unwrap_or(false);
            if locked && let Some(value) = self.values.get(other).cloned() {
                self.values.insert(f.key.clone(), value);
            }
        }
    }

    /// Fills the fields that show what OK will do.
    pub fn annotate(&mut self, session: &Session) {
        if let Some(annotate) = self.spec.annotate {
            let shown = annotate(session, &Value::Object(self.params_on(&self.targets)));
            for key in shown.keys() {
                if !self.annotated.contains(key) {
                    self.annotated.push(key.clone());
                }
            }
            self.values.extend(shown);
        }
    }

    /// Checks `changes` (field key → value) and takes those that fit; linked fields follow, `changed` first when
    /// given, else each changed key in turn. → the errors, as `(key, text)`; a key of `None` is the dialog's own.
    pub fn apply(&mut self, session: &Session, changes: &Map<String, Value>, changed: Option<&str>) -> FieldErrors {
        let mut errors = Vec::new();
        let mut taken = Vec::new();
        for (key, raw) in changes {
            match self.settled(session, key, raw).and_then(|raw| self.field(key)?.check(&raw)) {
                Ok(v) => {
                    self.values.insert(key.clone(), v);
                    taken.push(key.clone());
                }
                Err(e) => errors.push((Some(key.clone()), e)),
            }
        }
        match changed {
            Some(key) => self.link(key),
            None if taken.is_empty() => self.link(""),
            None => taken.iter().for_each(|key| self.link(key)),
        }
        self.annotate(session);
        if let Some(validate) = self.spec.validate {
            errors.extend(validate(&self.values).into_iter().map(|(key, text)| (Some(key.to_string()), text)));
        }
        for key in &self.required {
            if self.values.get(key).is_none_or(Value::is_null) && !errors.iter().any(|(k, _)| k.as_deref() == Some(key)) {
                let label = self.fields.iter().find(|f| &f.key == key).map_or(key.as_str(), |f| f.label.as_str());
                errors.push((Some(key.clone()), format!("`{key}`: {label} is required")));
            }
        }
        if self.needs_targets() {
            errors.push((None, format!("{}: select a glyph first", self.title)));
        }
        errors
    }

    /// `raw` for the field `key`, with the open fonts it names as references.
    pub(super) fn settled(&self, session: &Session, key: &str, raw: &Value) -> Result<Value, String> {
        let mut one = Map::from_iter([(key.to_string(), raw.clone())]);
        crate::doc_ref::settle(session, self.spec.command, &mut one)?;
        Ok(one.remove(key).unwrap_or(Value::Null))
    }

    /// A previewing dialog with nothing to act on. A module's dialog is given the module's id, which names no glyph.
    pub fn needs_targets(&self) -> bool {
        if self.spec.mode != Mode::Preview {
            return false;
        }
        if self.spec.command == "plugin.runFilter" {
            return !self.targets.contains_key("glyph") && !self.targets.contains_key("glyphs");
        }
        self.targets.is_empty()
    }

    /// The command [`Built::run`] names.
    pub fn runs(&self) -> &'static str {
        if self.spec.through.is_empty() { self.spec.command } else { self.spec.through }
    }

    /// The third button, while the dialog has the field it answers.
    pub fn third(&self) -> Option<super::spec::Third> {
        self.spec.third.filter(|t| self.fields.iter().any(|f| f.key == t.key))
    }

    /// The caption of the third button.
    fn third_caption(&self) -> Option<&str> {
        let third = self.third()?;
        if !third.caption.is_empty() {
            return Some(third.caption);
        }
        match &self.fields.iter().find(|f| f.key == third.key)?.kind {
            Kind::Choice { choices, labels } => labels.get(choices.iter().position(|choice| choice == third.value)?).map(String::as_str),
            _ => None,
        }
    }

    /// What `button` (`ok` or the third button's id) answers: the field and the value it gives it, when the dialog has
    /// a third button.
    pub fn answer(&self, button: &str) -> Result<Option<(&'static str, &'static str)>, String> {
        match self.third() {
            Some(t) if button == t.id => Ok(Some((t.key, t.value))),
            Some(t) if button == "ok" => Ok(Some((t.key, t.ok))),
            None if button == "ok" => Ok(None),
            third => Err(format!("`button` must be \"ok\"{}", third.map(|t| format!(" or \"{}\"", t.id)).unwrap_or_default())),
        }
    }

    /// The command's parameters on `targets`: the targets and every field's value (shaped, when the fields are). An
    /// empty folder or file field is left out, and so are a list that only shows its rows and the lock of a field tied to
    /// another.
    pub fn params_on(&self, targets: &Map<String, Value>) -> Map<String, Value> {
        let values: Map<String, Value> = self
            .values
            .iter()
            .filter(|(k, v)| !self.fields.iter().any(|f| f.key == **k && (f.only_shows() || f.is_empty_path(v))))
            .filter(|(k, _)| !self.fields.iter().any(|f| f.same_as.is_some() && lock_key(&f.key) == **k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut m = targets.clone();
        m.extend(match &self.shaped {
            Some(s) => (s.params)(&values),
            None => values,
        });
        m
    }

    /// What OK runs: the command on the targets, or with `also` (more sets of targets, such as glyphs of a text
    /// selection shown in several layers) one `command.batch` that runs it on each set as one step.
    pub fn run(&self, also: &[Map<String, Value>]) -> Value {
        if also.is_empty() {
            return json!({"command": self.runs(), "params": self.params_on(&self.targets)});
        }
        let label = crate::step_names::label(self.spec.command, &Value::Object(self.params_on(&self.targets))).unwrap_or(self.spec.title);
        let steps: Vec<Value> = std::iter::once(&self.targets)
            .chain(also)
            .map(|targets| json!({"command": self.spec.command, "params": self.params_on(targets)}))
            .collect();
        json!({"command": "command.batch", "params": {"label": label, "steps": steps}})
    }

    /// The fields with nowhere to write yet: a folder or a file to write with no path.
    pub fn needs_destination(&self) -> Vec<&str> {
        self.fields.iter().filter(|f| self.values.get(&f.key).is_some_and(|v| f.needs_destination(v))).map(|f| f.key.as_str()).collect()
    }

    /// The `dialog.describe` reply.
    pub fn describe(&self) -> Value {
        let spec = &self.spec;
        let third = self.third();
        let [ok, cancel] = spec.buttons;
        let ok = third.and_then(|t| t.ok_caption).unwrap_or(ok);
        let caption = |text: &str, common: &str| if text.is_empty() { common.to_string() } else { text.to_string() };
        let fields: Vec<Value> = self
            .fields
            .iter()
            .map(|f| {
                let mut m = f.describe();
                for lock in spec.locks {
                    if lock.lock == f.key {
                        m.insert("links".into(), json!(lock.fields));
                    }
                    if lock.fields.contains(&f.key.as_str()) {
                        m.insert("lockedWith".into(), json!(lock.lock));
                    }
                }
                if self.required.contains(&f.key) {
                    m.insert("required".into(), json!(true));
                }
                if self.annotated.contains(&f.key) {
                    m.insert("readOnly".into(), json!(true));
                }
                Value::Object(m)
            })
            .collect();
        let mut out = Map::new();
        out.insert("id".into(), json!(self.id));
        out.insert("title".into(), json!(self.title));
        out.insert("command".into(), json!(spec.command));
        if !spec.through.is_empty() {
            out.insert("through".into(), json!(spec.through));
        }
        out.insert("mode".into(), json!(spec.mode.word()));
        out.insert("buttons".into(), json!({"ok": caption(ok, "OK"), "cancel": caption(cancel, "Cancel")}));
        if !spec.message.is_empty() {
            out.insert("message".into(), json!(spec.message));
        }
        if let Some(t) = third {
            out.insert(
                "third".into(),
                json!({"id": t.id, "caption": self.third_caption().unwrap_or(t.id), "key": t.key, "ok": t.ok, "value": t.value}),
            );
        }
        let actions: Vec<Value> = spec.actions.iter().map(|a| json!({"id": a.id, "label": a.label, "command": a.command})).collect();
        out.insert("actions".into(), Value::Array(actions));
        if let Some((list, at)) = self.tabs {
            let tabs: Vec<Value> = list.iter().map(|t| json!({"id": t.id, "label": t.label, "dialog": t.dialog.id})).collect();
            out.insert("tabs".into(), json!({"active": at, "list": tabs}));
        }
        out.insert("fields".into(), Value::Array(fields));
        out.insert("values".into(), Value::Object(self.values.clone()));
        out.insert("targets".into(), Value::Object(self.targets.clone()));
        out.insert("needsDestination".into(), json!(self.needs_destination()));
        out.insert("needsTargets".into(), json!(self.needs_targets()));
        Value::Object(out)
    }
}
