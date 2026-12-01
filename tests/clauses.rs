// Typed clause extraction (wave 3 task 3.4) — behavior pins for the
// deterministic signal extractor. Drives the compiled `mf` binary on
// fixture documents and asserts on the JSON it emits. The measured
// precision/recall against the hand-labeled corpus lives in
// clauses-eval/ (labels.tsv + score.py + RESULTS.md); these tests pin
// the typing rules, they do not re-measure them.
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn mf() -> &'static str {
    env!("CARGO_BIN_EXE_mf")
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mf-clauses-{}-{}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn clauses_json(tag: &str, file_name: &str, text: &str) -> String {
    let d = scratch(tag);
    let f = d.join(file_name);
    fs::write(&f, text).unwrap();
    let out = Command::new(mf())
        .args(["clauses", f.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "mf clauses failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// The clause object for a span fragment, as a JSON substring window.
fn clause_of<'a>(json: &'a str, span_fragment: &str) -> &'a str {
    let pos = json
        .find(span_fragment)
        .unwrap_or_else(|| panic!("span {:?} not in output: {}", span_fragment, json));
    let start = json[..pos].rfind('{').unwrap();
    let end = json[pos..].find('}').unwrap() + pos;
    &json[start..=end]
}

const MANUAL: &str = "\
@version: 1.0.0

# 1 Fixture

@issuer: test
@revision: 1
@hash: 0000000000000000000000000000000000000000000000000000000000000000
@status: active

A grant is a token issued by the host.

The dispatcher must verify the packet before any work runs.

The wire must not credit a failed write.

No grant may issue except under a registered principal, and every grant must expire.

Verdict: Packets are bound to their lane. [evidence: scenario 09]

UNVERIFIED: Obligations persist alongside reservations — no named evidence; not asserted.

A lease is a grant that must never be edited in place.

See the appendix.
";

#[test]
fn each_type_fires_on_its_fixture() {
    let j = clauses_json("types", "MANUAL.md", MANUAL);
    let cases: [(&str, &str); 7] = [
        ("A grant is a token", "\"type\":\"Definition\""),
        ("must verify the packet", "\"type\":\"Requirement\""),
        ("must not credit", "\"type\":\"Prohibition\""),
        ("except under a registered principal", "\"type\":\"Exception\""),
        ("Packets are bound to their lane", "\"type\":\"Claim\""),
        ("must never be edited", "\"type\":\"CONFLICT\""),
        ("See the appendix", "\"type\":\"UNCLASSIFIED\""),
    ];
    for (span, ty) in cases {
        let c = clause_of(&j, span);
        assert!(c.contains(ty), "span {:?}: want {} in clause {}", span, ty, c);
    }
    // signals are reported, not hidden
    let c = clause_of(&j, "must verify the packet");
    assert!(c.contains("req:must"), "signals missing in {}", c);
    let c = clause_of(&j, "Packets are bound to their lane");
    assert!(c.contains("marker:verdict"), "signals missing in {}", c);
}

#[test]
fn unverified_notes_assert_nothing() {
    let j = clauses_json("unverified", "MANUAL.md", MANUAL);
    let c = clause_of(&j, "Obligations persist alongside");
    assert!(c.contains("\"type\":\"UNCLASSIFIED\""), "{}", c);
    assert!(c.contains("marker:unverified"), "{}", c);
}

#[test]
fn spans_are_verbatim_with_address_and_line() {
    let j = clauses_json("verbatim", "MANUAL.md", MANUAL);
    let c = clause_of(&j, "A grant is a token issued by the host.");
    assert!(c.contains("\"section\":\"1\""), "{}", c);
    assert!(c.contains("\"line\":10"), "{}", c);
    assert!(
        c.contains("\"span\":\"A grant is a token issued by the host.\""),
        "{}",
        c
    );
}

#[test]
fn procedure_and_acceptance_shapes() {
    let doc = "\
# Spec

## 2.1 Stages

CLARIFY → REPLAY → PACKET

Acceptance: the suite passes when every frozen verdict reproduces.

The port is done when `epistemic_authority_tests` passes.
";
    let j = clauses_json("proc-acc", "SPEC.md", doc);
    let c = clause_of(&j, "CLARIFY");
    assert!(c.contains("\"type\":\"Procedure\""), "{}", c);
    // dotted headings make any document manual-mode: the address is
    // the section id, exactly as in a MANUAL.md
    assert!(c.contains("\"section\":\"2.1\""), "{}", c);
    let c = clause_of(&j, "the suite passes when");
    assert!(c.contains("\"type\":\"Acceptance\""), "{}", c);
    let c = clause_of(&j, "epistemic_authority_tests");
    assert!(c.contains("\"type\":\"Acceptance\""), "{}", c);
    assert!(c.contains("acc:test-ref"), "{}", c);
}

#[test]
fn citation_placeholder_is_not_a_citation() {
    // "[evidence: ...]" mentioned as syntax must not type the unit Claim;
    // the sentence legislates the citation rule — a Requirement.
    let doc = "\
# 1 Rules

@issuer: test
@revision: 1
@hash: 0000000000000000000000000000000000000000000000000000000000000000
@status: active

A verdict line must name its evidence inline in an [evidence: ...] citation.
";
    let j = clauses_json("placeholder", "MANUAL.md", doc);
    let c = clause_of(&j, "must name its evidence");
    assert!(c.contains("\"type\":\"Requirement\""), "{}", c);
    assert!(!c.contains("marker:evidence"), "{}", c);
}

#[test]
fn code_fences_are_not_prose() {
    let doc = "\
# Spec

## 1.1 Text

The gate evaluates the packet.

```text
You must delete everything now.
```

The gate records the outcome.
";
    let j = clauses_json("fence", "SPEC.md", doc);
    assert!(!j.contains("delete everything"), "fence leaked: {}", j);
    assert!(j.contains("The gate evaluates the packet."), "{}", j);
}
