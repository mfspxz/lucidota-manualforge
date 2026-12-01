//! The consumer half of the clause compiler contract: take the
//! ConstraintLog document `mf compile` emits, replay it with the
//! kernel's own ConstraintLog, and decide operations with the
//! kernel's own predicate evaluator.
//!
//! Decision rule: an operation (a JSON document describing the
//! proposed state) is DENIED by the first constraint whose
//! predicate convicts it — a `forbid` constraint whose predicate
//! evaluates truthy, or a `require` constraint whose predicate
//! evaluates falsy. Predicate evaluation errors deny (fail closed,
//! the kernel's own discipline).

use ref_guards::predicate::{eval, truthy};
use ref_guards::replay::ConstraintLog;
use serde_json::Value;

/// Replay a compiled ConstraintLog document to its constraint list.
pub fn load_constraints(log_doc: &Value) -> Result<Vec<Value>, String> {
    let base = log_doc.get("base").cloned().ok_or("missing base")?;
    let patches = log_doc.get("log").and_then(|v| v.as_array()).ok_or("missing log")?;
    let mut log = ConstraintLog { base, log: vec![] };
    for patch in patches {
        log.append(patch.clone())?;
    }
    let state = log.replay()?;
    state
        .get("constraints")
        .and_then(|v| v.as_array())
        .cloned()
        .ok_or_else(|| "replayed state has no constraints array".to_string())
}

/// Decide an operation against compiled constraints. Returns the id
/// of the denying constraint, or None when the operation complies.
pub fn denied_by(constraints: &[Value], op: &Value) -> Result<Option<String>, String> {
    for k in constraints {
        let id = k.get("id").and_then(|v| v.as_str()).unwrap_or("?").to_string();
        let kind = k.get("kind").and_then(|v| v.as_str()).ok_or("constraint missing kind")?;
        let pred = k.get("predicate").ok_or("constraint missing predicate")?;
        let holds = match eval(pred, op) {
            Ok(v) => truthy(&v),
            Err(_) => return Ok(Some(id)), // fail closed, as the kernel does
        };
        let denied = match kind {
            "forbid" => holds,
            "require" => !holds,
            other => return Err(format!("unknown constraint kind {other}")),
        };
        if denied {
            return Ok(Some(id));
        }
    }
    Ok(None)
}
