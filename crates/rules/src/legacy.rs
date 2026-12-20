//! Read older files and backups once into the same inline form used by new rules.
//! The original stays on disk until a normal revision-checked save backs it up.
use crate::{Rule, RuleProfile};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Deserializer, de::Error};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    name: String,
    reference_size: Option<[u32; 2]>,
    #[serde(default)]
    screens: Vec<Definition>,
    #[serde(default)]
    rules: Vec<Value>,
}

#[derive(Deserialize)]
struct Definition {
    id: String,
    check: Value,
}

impl<'de> Deserialize<'de> for RuleProfile {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        File::deserialize(d)?.inline().map_err(D::Error::custom)
    }
}

impl File {
    fn inline(self) -> Result<RuleProfile> {
        let mut defs = HashMap::new();
        for def in self.screens {
            ensure!(
                defs.insert(def.id, def.check).is_none(),
                "duplicate screen id"
            );
        }
        let mut migration = Migration {
            defs,
            remaining: 16384,
        };
        for id in migration.defs.keys().cloned().collect::<Vec<_>>() {
            migration.expand(&mut json!({"screen":{"id":id}}), 0)?;
        }
        let mut rules = Vec::new();
        for mut value in self.rules {
            let obj = value.as_object_mut().context("expected a rule")?;
            let gate = obj.remove("screen").unwrap_or_default();
            let when = obj.get_mut("when").context("rule needs checks")?;
            migration.expand(when, 0)?;
            if !gate.is_null() {
                let mut extra = json!({"screen":{"id":gate}});
                migration.expand(&mut extra, 0)?;
                // Keep unfinished checks nested so validation skips the rule
                // instead of allowing a click on the gate alone.
                let mut items = conjunction(when.take());
                items.extend(conjunction(extra));
                *when = Value::Object([("all".into(), Value::Array(items))].into());
            }
            if let Some(check) = value.pointer_mut("/then/waitUntil/check") {
                migration.expand(check, 0)?;
            }
            rules.push(serde_json::from_value::<Rule>(value)?);
        }
        Ok(RuleProfile {
            name: self.name,
            reference_size: self.reference_size,
            rules,
        })
    }
}

fn conjunction(mut check: Value) -> Vec<Value> {
    match check.get_mut("all").and_then(Value::as_array_mut) {
        Some(items) if !items.is_empty() => std::mem::take(items),
        _ => vec![check],
    }
}

struct Migration {
    defs: HashMap<String, Value>,
    // Bound expansion even for a small file with many repeated nested references.
    remaining: usize,
}

impl Migration {
    fn expand(&mut self, check: &mut Value, depth: usize) -> Result<()> {
        ensure!(depth < 48, "cyclic or deeply nested screen checks");
        if let Some(reference) = check.get("screen") {
            let id = reference["id"].as_str().context("missing screen id")?;
            ensure!(self.remaining > 0, "too many screen references");
            self.remaining -= 1;
            let mut copy = self
                .defs
                .get(id)
                .with_context(|| format!("unknown screen '{id}'"))?
                .clone();
            self.expand(&mut copy, depth + 1)?;
            // Screens were boolean only. Their IDs and search positions must
            // never override an explicit target or a first-match fallback.
            strip_targets(&mut copy);
            *check = copy;
        } else if let Some(inner) = check.get_mut("not") {
            self.expand(inner, depth + 1)?;
        } else {
            for key in ["all", "any"] {
                if let Some(children) = check.get_mut(key).and_then(Value::as_array_mut) {
                    for child in children {
                        self.expand(child, depth + 1)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn strip_targets(check: &mut Value) {
    for key in ["region", "template", "pixel"] {
        if let Some(fields) = check.get_mut(key).and_then(Value::as_object_mut) {
            fields.remove("id");
            if key != "pixel" {
                *check = json!({"not":{"not":check.take()}});
            }
            return;
        }
    }
    for key in ["all", "any"] {
        if let Some(children) = check.get_mut(key).and_then(Value::as_array_mut) {
            for child in children {
                strip_targets(child);
            }
        }
    }
}
