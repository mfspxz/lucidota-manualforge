//! End-to-end acceptance (task 3.5 item a): compile a fixture manual
//! with a clear Prohibition with the real `mf` binary, feed the
//! emitted ConstraintLog to the real ref-guards kernel, and show a
//! violating operation denied and a compliant one allowed.
use kernel_proof::{denied_by, load_constraints};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const FIXTURE: &str = "\
@version: 1.0.0

# 1 Fixture

@issuer: test
@revision: 1
@hash: 0000000000000000000000000000000000000000000000000000000000000000
@status: active

The `mode` must not be `raw`.

Every request must record `routing_cost`.

The `level` must be at least 2.
";

fn mf_bin() -> PathBuf {
    if let Ok(p) = std::env::var("MF_BIN") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/debug/mf")
}

fn compile_fixture() -> Vec<serde_json::Value> {
    let mf = mf_bin();
    assert!(
        mf.exists(),
        "mf binary not found at {} — build manualforge first (cargo build in ~/workspace/manualforge) or set MF_BIN",
        mf.display()
    );
    let dir = std::env::temp_dir().join(format!("mf-kernel-proof-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let manual = dir.join("MANUAL.md");
    fs::write(&manual, FIXTURE).unwrap();
    let out_dir = dir.join("compiled");
    let out = Command::new(&mf)
        .args(["compile", manual.to_str().unwrap(), out_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "mf compile failed: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let doc: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("constraints.json")).unwrap())
            .unwrap();
    load_constraints(&doc).expect("kernel must replay the compiled ConstraintLog")
}

#[test]
fn compiled_prohibition_denies_violating_op_and_allows_compliant() {
    let constraints = compile_fixture();
    assert_eq!(constraints.len(), 3, "fixture compiles to 3 constraints: {constraints:?}");

    // the Prohibition: `mode` must not be `raw`
    let violating = json!({"mode": "raw", "routing_cost": 1, "level": 5});
    assert_eq!(
        denied_by(&constraints, &violating).unwrap().as_deref(),
        Some("K001"),
        "an operation with mode=raw must be denied by the compiled prohibition"
    );
    // the presence Requirement: every request must record `routing_cost`
    let no_cost = json!({"mode": "checked", "level": 5});
    assert_eq!(
        denied_by(&constraints, &no_cost).unwrap().as_deref(),
        Some("K002")
    );
    // the threshold Requirement: `level` must be at least 2
    let low = json!({"mode": "checked", "routing_cost": 1, "level": 1});
    assert_eq!(
        denied_by(&constraints, &low).unwrap().as_deref(),
        Some("K003")
    );
    // a compliant operation passes every compiled clause
    let compliant = json!({"mode": "checked", "routing_cost": 3, "level": 2});
    assert_eq!(
        denied_by(&constraints, &compliant).unwrap(),
        None,
        "a compliant operation must be allowed"
    );
}
