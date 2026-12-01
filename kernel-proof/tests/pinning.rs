//! Policy-version pinning (wave 3 task 3.6) — the bridge proof that the
//! digest `mf compile` emits and the digest the ref-guards kernel seals
//! into packet preimages are ONE byte specification, and that packets
//! live and die by it:
//!
//! * the composed-organism manual's compiled set (the honest empty set)
//!   digests to the kernel's GENESIS clause set, and mf's report field
//!   agrees with the kernel's recomputation over the real files;
//! * a non-empty fixture set digests differently; a packet minted under
//!   it verifies pinned to it and fails under genesis with the distinct
//!   `ClauseSetMismatch` — and one flipped predicate byte moves the
//!   digest and invalidates the packet the same way.
use ref_guards::packet::{
    clause_set_digest, genesis_clause_set_digest, AuthorityClass, ControlPacket, Effect,
    PacketError, PacketKey,
};
use ref_guards::resource::Op;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn mf_bin() -> PathBuf {
    if let Ok(p) = std::env::var("MF_BIN") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/debug/mf")
}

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

fn report_digest(report: &str) -> String {
    report
        .split("\"clause_set_digest\":\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap_or_else(|| panic!("report carries no clause_set_digest: {report}"))
        .to_string()
}

/// Compile the fixture with the real mf binary; return
/// (constraints bytes, predicates bytes, report digest).
fn compile_fixture() -> (Vec<u8>, Vec<u8>, String) {
    let mf = mf_bin();
    assert!(
        mf.exists(),
        "mf binary not found at {} — build manualforge first or set MF_BIN",
        mf.display()
    );
    let dir = std::env::temp_dir().join(format!("mf-pinning-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let manual = dir.join("MANUAL.md");
    fs::write(&manual, FIXTURE).unwrap();
    let out_dir = dir.join("compiled");
    let out = Command::new(&mf)
        .args(["compile", manual.to_str().unwrap(), out_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "mf compile failed: {}", String::from_utf8_lossy(&out.stdout));
    let report = fs::read_to_string(out_dir.join("compile-report.json")).unwrap();
    (
        fs::read(out_dir.join("constraints.json")).unwrap(),
        fs::read(out_dir.join("predicates.json")).unwrap(),
        report_digest(&report),
    )
}

fn mint_under(set: &str) -> ControlPacket {
    let key = PacketKey::from_secret(&[7u8; 32]);
    let grant = key.issue_grant("op", AuthorityClass::Operator, 3600, 0).unwrap();
    let op = Op::Write { path: "/data/x".into(), bytes: 1, digest: "d".into() };
    ControlPacket::mint_pinned(
        &key,
        &grant,
        "lane",
        "act",
        Effect::ReceiptWrite,
        AuthorityClass::Operator,
        &ref_guards::packet::op_digest("act", Effect::ReceiptWrite, &op),
        None,
        Some(600),
        0,
        set,
    )
    .unwrap()
}

fn key() -> PacketKey {
    PacketKey::from_secret(&[7u8; 32])
}

#[test]
fn organism_compiled_set_is_the_kernel_genesis_set() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../manuals/composed-organism/compiled");
    let c = fs::read(dir.join("constraints.json")).unwrap();
    let p = fs::read(dir.join("predicates.json")).unwrap();
    let report = fs::read_to_string(dir.join("compile-report.json")).unwrap();
    // The kernel's canonical empty artifacts ARE mf's real output bytes.
    assert_eq!(c, ref_guards::packet::EMPTY_CONSTRAINTS_JSON);
    assert_eq!(p, ref_guards::packet::EMPTY_PREDICATES_JSON);
    // Three computations, one digest: kernel framing over the files,
    // kernel genesis, and the field mf wrote into its own report.
    assert_eq!(clause_set_digest(&c, &p), genesis_clause_set_digest());
    assert_eq!(report_digest(&report), genesis_clause_set_digest());
}

#[test]
fn fixture_set_packets_verify_under_it_and_fail_under_genesis() {
    let (c, p, digest) = compile_fixture();
    // mf's report field == the kernel's recomputation over the artifacts.
    assert_eq!(digest, clause_set_digest(&c, &p));
    assert_ne!(digest, genesis_clause_set_digest());

    let packet = mint_under(&digest);
    assert_eq!(packet.clause_set, digest);
    assert_eq!(packet.verify_pinned(&key(), 0, Some(&digest)), Ok(()));
    // Rotated to genesis (or genesis rotated to it): distinct mismatch.
    assert_eq!(
        packet.verify_pinned(&key(), 0, Some(&genesis_clause_set_digest())),
        Err(PacketError::ClauseSetMismatch)
    );
    // One flipped predicate byte = a different policy set = the packet dies.
    let mut p2 = p.clone();
    p2[2] ^= 1;
    let rotated = clause_set_digest(&c, &p2);
    assert_ne!(rotated, digest);
    assert_eq!(
        packet.verify_pinned(&key(), 0, Some(&rotated)),
        Err(PacketError::ClauseSetMismatch)
    );
}
