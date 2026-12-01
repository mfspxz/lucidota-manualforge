// Clause compiler (wave 3 task 3.5) — behavior pins for `mf compile`.
// Drives the compiled `mf` binary on fixture manuals and asserts on
// the compile report. The kernel-consumption half of acceptance (a)
// lives in kernel-proof/ (a separate crate, so mf stays zero-dep):
// there the emitted ConstraintLog is replayed by ref-guards itself
// and a violating operation is denied by predicate::eval.
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn mf() -> &'static str {
    env!("CARGO_BIN_EXE_mf")
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mf-compile-{}-{}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// Returns (success, stdout, compile-report.json, constraints.json).
fn compile(tag: &str, text: &str) -> (bool, String, String, String) {
    let d = scratch(tag);
    let f = d.join("MANUAL.md");
    fs::write(&f, text).unwrap();
    let out_dir = d.join("out");
    let out = Command::new(mf())
        .args(["compile", f.to_str().unwrap(), out_dir.to_str().unwrap()])
        .output()
        .unwrap();
    let report = fs::read_to_string(out_dir.join("compile-report.json"))
        .unwrap_or_else(|_| "<no report>".to_string());
    let constraints = fs::read_to_string(out_dir.join("constraints.json"))
        .unwrap_or_else(|_| "<no constraints>".to_string());
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        report,
        constraints,
    )
}

const META: &str = "@issuer: test\n@revision: 1\n@hash: 0000000000000000000000000000000000000000000000000000000000000000\n@status: active\n";

#[test]
fn clear_clauses_compile_to_constraints() {
    let text = format!(
        "@version: 1.0.0\n\n# 1 Fixture\n\n{meta}\nThe `mode` must not be `raw`.\n\nEvery request must record `routing_cost`.\n\nThe `level` must be at least 2.\n",
        meta = META
    );
    let (ok, _stdout, report, constraints) = compile("clear", &text);
    assert!(ok, "clean fixture must compile: {}", report);
    assert!(report.contains("\"compiled\":3"), "{}", report);
    assert!(report.contains("\"errors\":[]"), "{}", report);
    // one patch per constraint into the ConstraintLog
    assert_eq!(constraints.matches("\"op\":\"add\"").count(), 3, "{}", constraints);
    assert!(constraints.contains("\"target\":\"mode\""), "{}", constraints);
    assert!(constraints.contains("\"target\":\"routing_cost\""), "{}", constraints);
}

#[test]
fn precedence_type_rung_prohibition_beats_requirement() {
    // (b) same target, same scope/revision: the Prohibition wins by
    // the type rung; the losing Requirement is named in the report.
    let text = format!(
        "# 1 One\n\n{meta}@scope: guard/core\n\nThe `channel` must be `open`.\n\n# 2 Two\n\n{meta}@scope: guard/core\n\nThe `channel` must not be `open`.\n",
        meta = META
    );
    let (ok, _stdout, report, constraints) = compile("prec-type", &text);
    assert!(ok, "a precedence-resolved conflict still compiles: {}", report);
    assert!(report.contains("\"compiled\":1"), "{}", report);
    assert!(report.contains("\"conflicts_resolved\":1"), "{}", report);
    assert!(
        report.contains("type (Prohibition > Requirement > Acceptance)"),
        "{}",
        report
    );
    // the survivor is the prohibition (kind forbid), the loser was §1
    assert!(constraints.contains("\"kind\":\"forbid\""), "{}", constraints);
    assert!(report.contains("\"loser\":{\"section\":\"1\""), "{}", report);
}

#[test]
fn precedence_scope_rung_narrower_scope_wins() {
    // (b) same type, conflicting values: narrower scope wins.
    let text = format!(
        "# 1 One\n\n{meta}@scope: guard\n\nThe `level` must be `high`.\n\n# 2 Two\n\n{meta}@scope: guard/strict\n\nThe `level` must be `low`.\n",
        meta = META
    );
    let (ok, _stdout, report, constraints) = compile("prec-scope", &text);
    assert!(ok, "{}", report);
    assert!(report.contains("\"compiled\":1"), "{}", report);
    assert!(report.contains("scope (narrower wins)"), "{}", report);
    assert!(constraints.contains("\"low\""), "the narrower scope's value survives: {}", constraints);
    assert!(report.contains("\"loser\":{\"section\":\"1\""), "{}", report);
}

#[test]
fn unresolvable_conflict_is_a_compile_error_naming_both() {
    // (c) no metadata at all: type, scope and revision all tied, so
    // precedence cannot decide — compilation fails, both named.
    let text = "\
# 1 One

The `level` must be `high`.

# 2 Two

The `level` must be `low`.
";
    let (ok, stdout, report, _constraints) = compile("conflict-none", text);
    assert!(!ok, "unresolvable conflict must fail compilation: {}", report);
    assert!(report.contains("\"compiled\":1"), "the first constraint stands: {}", report);
    assert!(report.contains("precedence cannot resolve"), "{}", report);
    assert!(report.contains("`level` must be `high`"), "winner named: {}", report);
    assert!(report.contains("`level` must be `low`"), "loser named: {}", report);
    assert!(stdout.contains("COMPILE ERRORS 1"), "{}", stdout);
}

#[test]
fn below_bar_clauses_are_uncompiled_never_constraints() {
    // (d) a weak-signal "prohibition" (pro:never — a descriptive
    // invariant per clauses-eval) and a signal-conflicted clause:
    // both listed uncompiled with reasons, neither compiles, and
    // compilation itself succeeds (they are not errors).
    let text = format!(
        "# 1 Fixture\n\n{meta}\nSecrets, clocks, grants and resource policy live here at the host layer, never in run data.\n\nA lease is a grant that must never be edited in place.\n",
        meta = META
    );
    let (ok, _stdout, report, constraints) = compile("below-bar", &text);
    assert!(ok, "below-bar clauses are uncompiled, not errors: {}", report);
    assert!(report.contains("\"compiled\":0"), "{}", report);
    assert!(report.contains("\"errors\":[]"), "{}", report);
    assert!(report.contains("below trust bar"), "{}", report);
    assert!(report.contains("competing strong signals"), "{}", report);
    assert!(constraints.contains("\"log\":[]"), "no constraint may be emitted: {}", constraints);
}

// -- (3.6) clause-set digest: pins the EXECUTABLE policy, not the prose --

/// Full compile returning the raw artifact bytes + the digest the
/// report carries.
fn compile_full(tag: &str, text: &str) -> (Vec<u8>, Vec<u8>, String) {
    let d = scratch(tag);
    let f = d.join("MANUAL.md");
    fs::write(&f, text).unwrap();
    let out_dir = d.join("out");
    let out = Command::new(mf())
        .args(["compile", f.to_str().unwrap(), out_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "fixture must compile: {}", String::from_utf8_lossy(&out.stdout));
    let report = fs::read_to_string(out_dir.join("compile-report.json")).unwrap();
    let digest = report
        .split("\"clause_set_digest\":\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap_or_else(|| panic!("report carries no clause_set_digest: {report}"))
        .to_string();
    assert_eq!(digest.len(), 64, "digest must be a SHA-256 hex: {digest}");
    assert!(digest.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    (
        fs::read(out_dir.join("constraints.json")).unwrap(),
        fs::read(out_dir.join("predicates.json")).unwrap(),
        digest,
    )
}

const PIN_FIXTURE: &str = "\
@version: 1.0.0

# 1 Fixture

@issuer: test
@revision: 1
@hash: 0000000000000000000000000000000000000000000000000000000000000000
@status: active

The `mode` must not be `raw`.

Every request must record `routing_cost`.

The `level` must be at least 2.

This fixture exists to pin behaviour.
";

#[test]
fn prose_only_edit_keeps_artifacts_and_digest_identical() {
    // (3.6b) pinning binds the compiled policy, not the document: a
    // prose-only edit recompiles to byte-identical artifacts and the
    // SAME clause-set digest — packets minted under it stay valid.
    let (c1, p1, d1) = compile_full("pin-prose-a", PIN_FIXTURE);
    let edited = PIN_FIXTURE.replace(
        "This fixture exists to pin behaviour.",
        "This fixture exists to pin behaviour, and this sentence is new prose.",
    );
    let (c2, p2, d2) = compile_full("pin-prose-b", &edited);
    assert_eq!(c1, c2, "constraints.json must be byte-identical after a prose-only edit");
    assert_eq!(p1, p2, "predicates.json must be byte-identical after a prose-only edit");
    assert_eq!(d1, d2, "the clause-set digest must not move for prose");
}

#[test]
fn one_predicate_change_moves_the_digest() {
    // (3.6c, artifact half) a single changed threshold changes
    // predicates.json, and the digest must change with it — packets
    // minted under the old set are invalidated by the new digest.
    let (c1, p1, d1) = compile_full("pin-pred-a", PIN_FIXTURE);
    let edited = PIN_FIXTURE.replace("at least 2.", "at least 3.");
    let (c2, p2, d2) = compile_full("pin-pred-b", &edited);
    assert_ne!(p1, p2, "the threshold change must land in predicates.json");
    assert_ne!(c1, c2, "the threshold change must land in constraints.json");
    assert_ne!(d1, d2, "one predicate change must change the clause-set digest");
}

#[test]
fn organism_manual_compiles_to_the_production_policy_set() {
    // (e) the real composed-organism manual. Sun Eater priority 1
    // (2026-12-01) closed the genesis/empty-set defect this test
    // previously pinned (156 clauses, 0 compiled, 5 unresolved-
    // ambiguity errors): the generator now emits section 9,
    // Production policy — clauses generated from canonical source
    // facts (JournalRecord digest fields, ControlPacket's
    // clause_set field, ScenarioWork's forbidden-field list) in the
    // compiler's deterministic grammar — and the five descriptive
    // sentences the extractor mis-typed as Requirements were
    // reworded in the generator, so compilation is clean. The trust
    // bar did not move. Counts pinned: the manual is frozen; a
    // change here is a deliberate event, not drift.
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("manuals/composed-organism/MANUAL.md");
    let d = scratch("organism");
    let out_dir = d.join("out");
    let out = Command::new(mf())
        .args(["compile", path.to_str().unwrap(), out_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "the production manual must compile cleanly");
    let report = fs::read_to_string(out_dir.join("compile-report.json")).unwrap();
    assert!(report.contains("\"clauses\":173"), "{}", report);
    assert!(report.contains("\"compiled\":11"), "{}", report);
    assert!(report.contains("\"uncompiled\":162"), "{}", report);
    assert!(report.contains("\"errors\":0"), "{}", report);
    assert_eq!(report.matches("unresolved ambiguity").count(), 0);
    // the compiled set is section 9's, and only section 9's
    assert!(report.contains("\"target\":\"clause_set\""), "{}", report);
    assert!(report.contains("\"target\":\"state_digest\""), "{}", report);
    assert!(report.contains("\"target\":\"grant\""), "{}", report);
}
