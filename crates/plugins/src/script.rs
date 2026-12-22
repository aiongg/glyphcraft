//! Script modules (ABI version 2): a script reads a summary of the font, asks for the layers it
//! needs and returns command steps. It never touches the document: the engine checks the steps
//! against what the user allowed and runs them as one transaction. Rows: `script.scope`,
//! `extensions.sandboxCapabilities`.
//!
//! A run is at most [`MAX_SCRIPT_ROUNDS`] calls of `fc_run`. Each call gets
//! `{"round": n, "font": FontSummary, "layers": [LayerInput, …]}` with every layer handed over so
//! far (`n` counts from 1), and the parameters. It returns one of
//! - `{"layers": [{"glyph": name, "layer"?: id}, …]}`: asks for these layers and is called again;
//!   without `layer`, every master layer of the glyph;
//! - `{"steps": [{"command": id, "params"?: {…}}, …]}`: ends the run; no steps change nothing;
//! - `{"error": "message"}`: fails the run.
//!
//! Each may carry `log`, a list of lines. Every call is a fresh instance, so a script finds its
//! way by the round number and the layers it has.
//!
//! Limits: every call has a module's own instruction, memory, depth and output limits; the calls
//! of a run share one wall-clock budget ([`crate::Limits::wall_time_ms`]) and
//! [`MAX_SCRIPT_INPUT_BYTES`] of input; an output holds at most [`MAX_SCRIPT_ITEMS`] steps or
//! requests, and its steps' parameters at most [`MAX_SCRIPT_VALUES`] JSON values. A step's command
//! must be one the manifest lists in `commands`.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use crate::capped::{Uncounted, capped_opt, charge_values, with_budget};
use crate::error::{MAX_LOG_LINE_CHARS, MAX_LOG_LINES};
pub use crate::error::{MAX_SCRIPT_INPUT_BYTES, MAX_SCRIPT_ITEMS, MAX_SCRIPT_ROUNDS, MAX_SCRIPT_VALUES};
use crate::layer_json::{LayerInput, cut, log_lines};
use crate::{Error, Limits, Plugin, Result};

/// What a script is told about the font before it asks for layers.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontSummary {
    pub family_name: String,
    pub units_per_em: u16,
    pub axes: Vec<AxisSummary>,
    pub masters: Vec<MasterSummary>,
    /// In glyph order.
    pub glyphs: Vec<GlyphSummary>,
    pub selection: Selection,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AxisSummary {
    pub tag: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct MasterSummary {
    pub id: String,
    pub name: String,
    /// Design coordinates, parallel to the axes.
    pub location: Vec<f64>,
    /// The plain metric positions by kind, as in [`LayerInput::metrics`].
    pub metrics: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlyphSummary {
    pub name: String,
    pub unicodes: Vec<u32>,
    pub export: bool,
    pub locked: bool,
    /// The effective properties: stored on the glyph, else from the glyph data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub case: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
}

/// What the caller has selected.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Selection {
    pub glyphs: Vec<String>,
    /// Layer ids, or one of `active`, `visible` and `masters`; `null` when none were given.
    pub layers: Value,
}

/// One request for layers.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
pub struct LayerRequest {
    pub glyph: String,
    /// A layer id; `None` asks for every master layer.
    #[serde(default)]
    pub layer: Option<String>,
}

/// One command a script wants run.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ScriptStep {
    pub command: String,
    /// The command's parameters.
    #[serde(default)]
    pub params: Map<String, Value>,
}

/// What a finished script returned.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptOutput {
    pub steps: Vec<ScriptStep>,
    /// The log lines of every round, at most [`MAX_LOG_LINES`] in all.
    pub log: Vec<String>,
    /// How many calls the run took.
    pub rounds: usize,
}

/// One call's output.
#[derive(Debug, PartialEq)]
enum Reply {
    Steps(Vec<ScriptStep>),
    Layers(Vec<LayerRequest>),
}

#[derive(Deserialize)]
struct Out<'a> {
    #[serde(default)]
    error: Option<String>,
    #[serde(default, borrow, deserialize_with = "capped_opt")]
    steps: Option<Vec<&'a RawValue>>,
    #[serde(default, deserialize_with = "capped_opt")]
    layers: Option<Vec<LayerRequest>>,
    #[serde(default, deserialize_with = "log_lines")]
    log: Vec<String>,
}

/// Parses one call's output; `commands` is what the manifest lists.
fn parse(bytes: &[u8], commands: &[String]) -> Result<(Reply, Vec<String>)> {
    let (out, over) = with_budget(MAX_SCRIPT_ITEMS, || serde_json::from_slice::<Out>(bytes));
    if over {
        return Err(Error::Output(format!("more than {MAX_SCRIPT_ITEMS} steps or layer requests")));
    }
    let out = out.map_err(|e| Error::Output(cut(&e.to_string(), MAX_LOG_LINE_CHARS)))?;
    if let Some(e) = out.error {
        return Err(Error::Failed(cut(&e, MAX_LOG_LINE_CHARS)));
    }
    let reply = match (out.steps, out.layers) {
        (Some(steps), None) => Reply::Steps(read_steps(&steps, commands)?),
        (None, Some(layers)) => Reply::Layers(layers),
        _ => return Err(Error::Output("a script returns either `steps` or `layers`".into())),
    };
    Ok((reply, out.log))
}

/// The steps, built only once their values are counted. Every step names a command of `commands`.
fn read_steps(raw: &[&RawValue], commands: &[String]) -> Result<Vec<ScriptStep>> {
    let listed: HashSet<&str> = commands.iter().map(String::as_str).collect();
    let mut left = MAX_SCRIPT_VALUES;
    for r in raw {
        charge_values(r, &mut left).map_err(|e| match e {
            Uncounted::TooMany => Error::Output(format!("the steps hold more than {MAX_SCRIPT_VALUES} JSON values")),
            Uncounted::TooDeep(e) => Error::Output(format!("the steps nest too deeply: {e}")),
        })?;
    }
    raw.iter()
        .enumerate()
        .map(|(i, r)| {
            let step = serde_json::from_str::<ScriptStep>(r.get())
                .map_err(|e| Error::Output(format!("step {}: {}", i + 1, cut(&e.to_string(), MAX_LOG_LINE_CHARS))))?;
            if !listed.contains(step.command.as_str()) {
                return Err(Error::Output(format!(
                    "step {} runs {:?}, which the manifest's `commands` does not list",
                    i + 1,
                    cut(&step.command, 64)
                )));
            }
            Ok(step)
        })
        .collect()
}

/// What is left of a run's wall-clock budget. The web build has no monotonic clock in `std`, so
/// the instruction budget of each call and the number of rounds bound a run there.
struct Clock {
    budget: u64,
    #[cfg(not(target_arch = "wasm32"))]
    start: std::time::Instant,
}

impl Clock {
    fn new(budget: u64) -> Self {
        Self {
            budget,
            #[cfg(not(target_arch = "wasm32"))]
            start: std::time::Instant::now(),
        }
    }

    fn left(&self) -> Result<u64> {
        #[cfg(not(target_arch = "wasm32"))]
        let used = u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX);
        #[cfg(target_arch = "wasm32")]
        let used = 0;
        self.budget.checked_sub(used).filter(|left| *left > 0).ok_or_else(|| Error::Limit("time budget".into()))
    }
}

/// The JSON of the layers handed over so far, comma-separated, and which they are.
#[derive(Default)]
struct Handed {
    json: Vec<u8>,
    ids: HashSet<(String, String)>,
    asked: HashSet<LayerRequest>,
}

impl Handed {
    /// Adds the layers not handed over yet; whether there were any. `room` is how many bytes the
    /// list may grow to.
    fn add(&mut self, layers: Vec<LayerInput>, room: usize) -> Result<bool> {
        let mut added = false;
        for input in layers {
            let id = input.layer.get("id").and_then(Value::as_str).unwrap_or_default();
            if !self.ids.insert((input.glyph.clone(), id.to_string())) {
                continue;
            }
            if !self.json.is_empty() {
                self.json.push(b',');
            }
            self.json.extend(input.to_json()?);
            if self.json.len() > room {
                return Err(over_input());
            }
            added = true;
        }
        Ok(added)
    }
}

fn over_input() -> Error {
    Error::Limit(format!("input budget ({MAX_SCRIPT_INPUT_BYTES} bytes over all rounds)"))
}

/// Runs the script `plugin` on `font` with the resolved parameters `params`. `layers` gives the
/// layers of one request and fails for a glyph or layer that does not exist; its error ends the
/// run. Nothing but the module's own instance changes.
pub fn run<E: From<Error>>(
    plugin: &Plugin,
    limits: &Limits,
    params: &Map<String, Value>,
    font: &FontSummary,
    mut layers: impl FnMut(&LayerRequest) -> std::result::Result<Vec<LayerInput>, E>,
) -> std::result::Result<ScriptOutput, E> {
    let encode = |r: serde_json::Result<Vec<u8>>| r.map_err(|e| Error::Output(format!("script input: {e}")));
    let clock = Clock::new(limits.wall_time_ms);
    let font = encode(serde_json::to_vec(font))?;
    let params = encode(serde_json::to_vec(params))?;
    let mut input_left = MAX_SCRIPT_INPUT_BYTES;
    let mut handed = Handed::default();
    let mut log: Vec<String> = Vec::new();
    for round in 1..=MAX_SCRIPT_ROUNDS {
        let mut input = format!("{{\"round\":{round},\"font\":").into_bytes();
        input.extend_from_slice(&font);
        input.extend_from_slice(b",\"layers\":[");
        input.extend_from_slice(&handed.json);
        input.extend_from_slice(b"]}");
        input_left = input_left.checked_sub(input.len()).ok_or_else(over_input)?;
        let limits = Limits { wall_time_ms: clock.left()?, ..limits.clone() };
        let bytes = plugin.call_limited(&input, &params, &limits)?;
        drop(input);
        let (reply, lines) = parse(&bytes, &plugin.manifest().commands)?;
        log.extend(lines.into_iter().take(MAX_LOG_LINES.saturating_sub(log.len())));
        let wanted = match reply {
            Reply::Steps(steps) => return Ok(ScriptOutput { steps, log, rounds: round }),
            Reply::Layers(wanted) => wanted,
        };
        let mut added = false;
        for want in wanted {
            if handed.asked.contains(&want) {
                continue;
            }
            clock.left()?;
            // The next call takes the whole list again.
            added |= handed.add(layers(&want)?, input_left)?;
            handed.asked.insert(want);
        }
        if !added {
            return Err(Error::Output(format!("round {round} asks for no layer the script does not have already")).into());
        }
    }
    Err(Error::Limit(format!("rounds ({MAX_SCRIPT_ROUNDS}); it kept asking for layers")).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wat;

    fn load(text: &str) -> Plugin {
        Plugin::load(&::wat::parse_str(text).unwrap(), Limits::default()).unwrap()
    }

    fn font(names: &[&str]) -> FontSummary {
        let glyphs = names.iter().map(|n| GlyphSummary { name: (*n).into(), ..GlyphSummary::default() }).collect();
        FontSummary { family_name: "Test".into(), units_per_em: 1000, glyphs, ..FontSummary::default() }
    }

    fn layer(glyph: &str, id: &str, width: u32) -> LayerInput {
        LayerInput {
            glyph: glyph.into(),
            unicodes: Vec::new(),
            layer: serde_json::json!({ "id": id, "width": width }),
            metrics: BTreeMap::new(),
            selection: Vec::new(),
            scale: None,
            active: false,
        }
    }

    fn run_with(p: &Plugin, limits: &Limits, f: impl FnMut(&LayerRequest) -> Result<Vec<LayerInput>>) -> Result<ScriptOutput> {
        run(p, limits, &Map::new(), &font(&["A", "a", "b", "space"]), f)
    }

    fn no_layers(_: &LayerRequest) -> Result<Vec<LayerInput>> {
        Err(Error::Output("no layer was expected".into()))
    }

    /// A script that asks for the layers of a new glyph (`A`, `B`…) in every round.
    fn greedy() -> Plugin {
        let run = r#"(i32.store8 (i32.const 65557) (i32.add (i32.const 64) (i32.wrap_i64 (call $num (i32.add (local.get $in) (i32.const 9))))))
            (call $pack (i32.const 65536) (i32.const 26))"#;
        let data = format!(r#"(data (i32.const 65536) "{}")"#, wat::string(r#"{"layers":[{"glyph":"A"}]}"#));
        let extra = format!("{data}{}", wat::HELPERS);
        load(&wat::module_abi(2, &wat::script_manifest("org.test.greedy", &[]), run, &extra, 2))
    }

    #[test]
    fn a_script_reads_the_glyph_list_and_returns_steps() {
        let out = run_with(&load(&wat::small_caps_script("org.test.sc")), &Limits::default(), no_layers).unwrap();
        assert_eq!(out.rounds, 1);
        let named: Vec<_> = out.steps.iter().map(|s| (s.command.as_str(), s.params["name"].as_str().unwrap())).collect();
        assert_eq!(named, [("glyph.newGlyph", "a.sc"), ("glyph.newGlyph", "b.sc")]);
    }

    #[test]
    fn a_script_gets_the_layers_it_asked_for_in_the_next_round() {
        let mut asked = Vec::new();
        let out = run_with(&load(&wat::double_width_script("org.test.wide")), &Limits::default(), |want| {
            asked.push(want.clone());
            Ok(vec![layer("a", "m01", 321)])
        })
        .unwrap();
        assert_eq!(asked, [LayerRequest { glyph: "a".into(), layer: None }]);
        assert_eq!(out.rounds, 2);
        assert_eq!(out.steps[0].params["value"], 642);
    }

    #[test]
    fn rounds_input_and_time_are_shared_by_the_whole_run() {
        let greedy = greedy();
        let mut calls = 0;
        let e = run_with(&greedy, &Limits::default(), |want| {
            calls += 1;
            Ok(vec![layer(&want.glyph, "m01", 1)])
        });
        assert!(matches!(&e, Err(Error::Limit(m)) if m.starts_with("rounds")), "{e:?}");
        assert_eq!(calls, MAX_SCRIPT_ROUNDS);

        // Each layer fits; the rounds together do not.
        let wide = "x".repeat(MAX_SCRIPT_INPUT_BYTES / 8);
        let e = run_with(&greedy, &Limits::default(), |want| {
            let mut l = layer(&want.glyph, "m01", 1);
            l.layer["note"] = wide.clone().into();
            Ok(vec![l])
        });
        assert!(matches!(&e, Err(Error::Limit(m)) if m.starts_with("input budget")), "{e:?}");

        let brief = Limits { wall_time_ms: 40, ..Limits::default() };
        let e = run_with(&greedy, &brief, |want| {
            std::thread::sleep(std::time::Duration::from_millis(15));
            Ok(vec![layer(&want.glyph, "m01", 1)])
        });
        assert_eq!(e, Err(Error::Limit("time budget".into())));
    }

    #[test]
    fn outputs_that_break_a_rule_are_refused() {
        let commands = ["glyph.newGlyph".to_string()];
        let step = r#"{"command":"glyph.newGlyph"}"#;
        let list = |key: &str, item: &str, n: usize| format!(r#"{{"{key}":[{}]}}"#, vec![item; n].join(","));
        let deep = format!(r#"{{"steps":[{{"command":"glyph.newGlyph","params":{{"x":{}1{}}}}}]}}"#, "[".repeat(200), "]".repeat(200));
        let values = format!(r#"{{"steps":[{{"command":"glyph.newGlyph","params":{{"x":[0{}]}}}}]}}"#, ",0".repeat(MAX_SCRIPT_VALUES));
        let cases = [
            (r#"{"log":["hi"]}"#.to_string(), "either"),
            (r#"{"steps":[],"layers":[]}"#.to_string(), "either"),
            (r#"{"steps":[{"command":"file.save"}]}"#.to_string(), "step 1 runs \"file.save\""),
            (format!(r#"{{"steps":[{step},{{"params":{{}}}}]}}"#), "step 2"),
            (r#"{"steps":[{"command":"glyph.newGlyph","params":[1]}]}"#.to_string(), "step 1"),
            (list("steps", step, MAX_SCRIPT_ITEMS + 1), "more than"),
            (list("layers", r#"{"glyph":"a"}"#, MAX_SCRIPT_ITEMS + 1), "more than"),
            (values, "JSON values"),
            (deep, "recursion"),
            ("[]".to_string(), ""),
        ];
        for (text, why) in cases {
            let shown = cut(&text, 80);
            match parse(text.as_bytes(), &commands) {
                Err(Error::Output(m)) => assert!(m.contains(why), "{shown}: {m}"),
                other => panic!("{shown}: {other:?}"),
            }
        }
        assert_eq!(parse(br#"{"error":"no"}"#, &commands), Err(Error::Failed("no".into())));
        assert_eq!(parse(br#"{"steps":[]}"#, &commands), Ok((Reply::Steps(Vec::new()), Vec::new())));
        // Asking again for what it has makes no progress.
        let stuck = load(&wat::script_returning("org.test.stuck", &[], r#"{"layers":[{"glyph":"a"}]}"#));
        let e = run_with(&stuck, &Limits::default(), |_| Ok(vec![layer("a", "m01", 1)]));
        assert!(matches!(&e, Err(Error::Output(m)) if m.contains("round 2")), "{e:?}");
    }

    #[test]
    fn scripts_need_abi_version_2_and_other_kinds_run_under_either() {
        let man = wat::script_manifest("org.test.old", &["glyph.newGlyph"]);
        let v1 = Plugin::load(&::wat::parse_str(wat::module_abi(1, &man, wat::ECHO, "", 1)).unwrap(), Limits::default());
        assert!(matches!(&v1, Err(Error::Abi(m)) if m.contains("version 2")), "{v1:?}");
        for abi in [1, 2] {
            load(&wat::module_abi(abi, &wat::manifest("org.test.any", "filter", "{}"), wat::ECHO, "", 1));
        }
    }
}
