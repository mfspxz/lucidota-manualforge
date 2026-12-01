// Test floor for ManualForge — pins the behavior that existed BEFORE the
// section-metadata change (wave 3 task 3.1), plus the new behavior's CLI
// surface. Drives the compiled `mf` binary in scratch directories.
// std-only, like mf itself.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn mf() -> &'static str {
    env!("CARGO_BIN_EXE_mf")
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mf-test-{}-{}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(mf())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn run_stdin(dir: &Path, args: &[&str], input: &str) -> Output {
    use std::io::Write;
    let mut child = Command::new(mf())
        .args(args)
        .current_dir(dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

const FIXTURE: &str = "\
# 1 Overview

Root section. Details in → 1.1 and → 2.

## 1.1 Detail

Child body citing → 2.

# 2 Second

Second root-level part.
";

// ---------- floor: pre-metadata behavior that must not move ----------

#[test]
fn floor_own_manual_check_passes() {
    let o = run(&repo(), &["check"]);
    assert!(o.status.success(), "mf check failed on its own manual: {}", stdout(&o));
    assert!(stdout(&o).contains("law holds: 25 sections"), "got: {}", stdout(&o));
}

#[test]
fn floor_own_manual_graph_json_byte_identical() {
    let d = scratch("floor-graph");
    fs::copy(repo().join("MANUAL.md"), d.join("MANUAL.md")).unwrap();
    let o = run(&d, &["build"]);
    assert!(o.status.success(), "build failed: {}", stdout(&o));
    let built = fs::read(d.join("manual/graph.json")).unwrap();
    let committed = fs::read(repo().join("manual/graph.json")).unwrap();
    assert_eq!(built, committed, "graph.json must reproduce byte-identical");
}

#[test]
fn floor_fixture_build_shape() {
    let d = scratch("floor-fixture");
    fs::write(d.join("MANUAL.md"), FIXTURE).unwrap();
    let o = run(&d, &["check"]);
    assert!(o.status.success(), "fixture check failed: {}", stdout(&o));
    let o = run(&d, &["build"]);
    assert!(o.status.success());
    let secs = fs::read_to_string(d.join("manual/sections.json")).unwrap();
    assert!(secs.contains("\"id\":\"1.1\""), "sections.json: {}", secs);
    assert!(secs.contains("\"parent\":\"1\""), "sections.json: {}", secs);
    assert!(secs.contains("\"xrefs\":[\"1.1\",\"2\"]"), "sections.json: {}", secs);
    let graph = fs::read_to_string(d.join("manual/graph.json")).unwrap();
    assert!(graph.contains("\"kind\":\"child\"") && graph.contains("\"kind\":\"see\""));
}

#[test]
fn floor_check_rejects_dangling_xref() {
    let d = scratch("floor-dangling");
    fs::write(d.join("MANUAL.md"), "# 1 Root\n\nSee → 9.9 for nothing.\n").unwrap();
    let o = run(&d, &["check"]);
    assert!(!o.status.success(), "dangling xref must fail check");
    assert!(stdout(&o).contains("VIOLATION"), "got: {}", stdout(&o));
}

// ---------- legacy / migration discipline ----------

#[test]
fn legacy_manual_flagged_unmigrated_not_failed() {
    let d = scratch("legacy-flag");
    fs::write(d.join("MANUAL.md"), FIXTURE).unwrap();
    let o = run(&d, &["check"]);
    assert!(o.status.success(), "legacy manual must still pass check: {}", stdout(&o));
    assert!(
        stdout(&o).contains("UNMIGRATED"),
        "legacy manual must be flagged un-migrated, got: {}",
        stdout(&o)
    );
    // outputs mark metadata + version absent, never defaulted
    let o = run(&d, &["build"]);
    assert!(o.status.success());
    let secs = fs::read_to_string(d.join("manual/sections.json")).unwrap();
    assert!(secs.contains("\"version\":null"), "version must be null, got: {}", secs);
    assert!(!secs.contains("0.1.0"), "hardcoded version leaked: {}", secs);
}

#[test]
fn version_comes_from_source_preamble() {
    let d = scratch("version-src");
    let text = format!("@version: 2.5.1\n\n{}", FIXTURE);
    fs::write(d.join("MANUAL.md"), &text).unwrap();
    let o = run(&d, &["build"]);
    assert!(o.status.success(), "build failed: {}", stdout(&o));
    let secs = fs::read_to_string(d.join("manual/sections.json")).unwrap();
    assert!(secs.contains("\"version\":\"2.5.1\""), "got: {}", secs);
    // MCP initialize reports the loaded manual's version
    let o = run_stdin(&d, &["mcp"], "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n");
    let s = stdout(&o);
    assert!(s.contains("\"version\":\"2.5.1\""), "mcp initialize: {}", s);
    assert!(!s.contains("0.1.0"), "hardcoded version leaked via MCP: {}", s);
}

#[test]
fn broken_revision_chain_fails_check_naming_section() {
    // revision 2 whose predecessor link was edited after the hash was sealed:
    // declared hash (all zeros here — any fixed value) cannot match the
    // recomputed record hash, so check must refuse and name the section.
    let d = scratch("broken-chain");
    let text = "\
# 1 Overview

Root.

## 1.1 Detail

@issuer: tester
@revision: 2
@prev: 0000000000000000000000000000000000000000000000000000000000000000
@hash: 1111111111111111111111111111111111111111111111111111111111111111
@status: active

Body of the detail section.
";
    fs::write(d.join("MANUAL.md"), text).unwrap();
    let o = run(&d, &["check"]);
    assert!(!o.status.success(), "broken chain must fail check");
    let s = stdout(&o);
    assert!(s.contains("1.1"), "violation must name the section, got: {}", s);
    assert!(s.contains("hash"), "violation must cite the hash chain, got: {}", s);
}

// ---------- wave 3 task 3.3: signing + verify-at-load ----------

fn run_env(dir: &Path, args: &[&str], envs: &[(&str, &Path)]) -> Output {
    let mut c = Command::new(mf());
    c.args(args).current_dir(dir);
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

/// Throwaway test key: fixed 32-byte seed, hex — clearly NOT the estate
/// key (which is operator-held and never read by these tests).
fn test_key(dir: &Path) -> PathBuf {
    let p = dir.join("TESTKEY");
    fs::write(&p, "07".repeat(32)).unwrap();
    p
}

struct Signed {
    dir: PathBuf,
    pubkey: PathBuf,
    release: PathBuf,
    manifest: PathBuf,
    sign_out: String,
}

fn sign_fixture(tag: &str) -> Signed {
    let d = scratch(tag);
    fs::write(d.join("MANUAL.md"), FIXTURE).unwrap();
    fs::write(d.join("capability-manifest.json"), "{\"capabilities\":[]}").unwrap();
    let key = test_key(&d);
    let pubkey = d.join("TESTPUB");
    let manifest = d.join("wsig-manifest.jsonl");
    let o = run_env(
        &d,
        &[
            "sign",
            "--key",
            key.to_str().unwrap(),
            "--manifest",
            "capability-manifest.json",
            "--pubkey-out",
            pubkey.to_str().unwrap(),
        ],
        &[("WSIG_MANIFEST", &manifest)],
    );
    assert!(o.status.success(), "mf sign failed: {} {}", stdout(&o), stderr(&o));
    let release = d.join("MANUAL.md.release.json");
    Signed {
        dir: d,
        pubkey,
        release,
        manifest,
        sign_out: stdout(&o),
    }
}

#[test]
fn sign_then_check_verifies_and_records_release() {
    let s = sign_fixture("sign-verify");
    // sidecar in estate format
    let sig = fs::read_to_string(s.dir.join("MANUAL.md.sig")).unwrap();
    assert!(sig.starts_with("wsig1:"), "sig line: {}", sig);
    assert_eq!(sig.trim().split(':').count(), 3);
    // wsign manifest recorded both signatures (manual + release record)
    let man = fs::read_to_string(&s.manifest).unwrap();
    assert_eq!(man.lines().count(), 2, "manifest: {}", man);
    assert!(man.contains("\"key_id\""), "manifest line: {}", man);
    assert!(man.contains("MANUAL.md.release.json"), "manifest: {}", man);
    // release record: a signed file carrying both digests, genesis-chained
    let rel = fs::read_to_string(&s.release).unwrap();
    assert!(rel.contains("\"kind\":\"manual_release\""), "record: {}", rel);
    assert!(rel.contains("\"prev_release_sha256\":null"), "record: {}", rel);
    let manual_sha = s
        .sign_out
        .find("sha256 ")
        .map(|i| &s.sign_out[i + 7..i + 7 + 64])
        .expect("sign prints the manual sha256");
    assert!(rel.contains(manual_sha), "record lacks manual digest: {}", rel);
    let manifest_sha = s
        .sign_out
        .lines()
        .find_map(|l| l.trim().strip_prefix("capability manifest sha256 "))
        .expect("sign prints the manifest sha256");
    assert!(rel.contains(manifest_sha), "record lacks manifest digest: {}", rel);
    // the release record is itself signed, and mf verify proves it
    assert!(s.dir.join("MANUAL.md.release.json.sig").exists());
    let o = run_env(
        &s.dir,
        &["verify", "MANUAL.md.release.json"],
        &[("WSIG_PUBKEY", &s.pubkey)],
    );
    assert!(o.status.success(), "release record must verify: {}", stderr(&o));
    // verify-at-load: check passes and reports the verified signature
    let o = run_env(&s.dir, &["check"], &[("WSIG_PUBKEY", &s.pubkey)]);
    assert!(o.status.success(), "check failed: {} {}", stdout(&o), stderr(&o));
    assert!(
        stdout(&o).contains("SIGNATURE: verified wsig1"),
        "check output: {}",
        stdout(&o)
    );
    // and the standalone verify surface agrees
    let o = run_env(&s.dir, &["verify", "MANUAL.md"], &[("WSIG_PUBKEY", &s.pubkey)]);
    assert!(o.status.success(), "mf verify failed: {}", stderr(&o));
    assert!(stdout(&o).contains("wsign verify OK"), "got: {}", stdout(&o));
}

#[test]
fn tampered_manual_refused_at_load() {
    let s = sign_fixture("sign-tamper");
    // flip content after signing (the AUDIT shape I12 names)
    let text = fs::read_to_string(s.dir.join("MANUAL.md")).unwrap();
    fs::write(s.dir.join("MANUAL.md"), text.replace("Root section", "Root section, edited")).unwrap();
    for args in [&["check"][..], &["build"][..]] {
        let o = run_env(&s.dir, args, &[("WSIG_PUBKEY", &s.pubkey)]);
        assert!(!o.status.success(), "tampered manual must be refused by {:?}", args);
        assert!(
            stderr(&o).contains("SIGNATURE INVALID"),
            "refusal must name the signature failure, got stderr: {}",
            stderr(&o)
        );
    }
    // MCP load refuses too
    let o = run_stdin_env(&s.dir, &["mcp"], "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n", &[("WSIG_PUBKEY", &s.pubkey)]);
    assert!(!o.status.success(), "tampered manual must be refused at MCP load");
    assert!(stderr(&o).contains("SIGNATURE INVALID"), "got: {}", stderr(&o));
}

#[test]
fn unsigned_manual_loads_flagged_unsigned() {
    let d = scratch("unsigned-flag");
    fs::write(d.join("MANUAL.md"), FIXTURE).unwrap();
    let o = run(&d, &["check"]);
    assert!(o.status.success(), "unsigned manual must still load: {}", stdout(&o));
    assert!(
        stdout(&o).contains("UNSIGNED"),
        "unsigned manual must be flagged, got: {}",
        stdout(&o)
    );
}

#[test]
fn second_sign_chains_release_records() {
    let s = sign_fixture("sign-chain");
    let first_rel_sha = s
        .sign_out
        .lines()
        .find_map(|l| l.trim().strip_prefix("release record sha256 "))
        .expect("sign prints the release record sha256")
        .to_string();
    // edit + re-sign: the new release record names the first one's hash
    let text = fs::read_to_string(s.dir.join("MANUAL.md")).unwrap();
    fs::write(s.dir.join("MANUAL.md"), format!("{}\n", text)).unwrap();
    let key = s.dir.join("TESTKEY");
    let o = run_env(
        &s.dir,
        &["sign", "--key", key.to_str().unwrap()],
        &[("WSIG_MANIFEST", &s.manifest)],
    );
    assert!(o.status.success(), "second sign failed: {}", stderr(&o));
    // no --manifest this time: the digest is recorded as null, never invented
    assert!(stdout(&o).contains("recorded as null"), "got: {}", stdout(&o));
    let rel = fs::read_to_string(&s.release).unwrap();
    assert!(
        rel.contains(&format!("\"prev_release_sha256\":\"{}\"", first_rel_sha)),
        "second record must chain the first: {}",
        rel
    );
    assert!(rel.contains("\"manifest_sha256\":null"), "record: {}", rel);
    // wsign manifest recorded both signings (manual + release record, twice)
    let man = fs::read_to_string(&s.manifest).unwrap();
    assert_eq!(man.lines().count(), 4, "manifest: {}", man);
}

#[test]
fn pl_differential_if_available() {
    // Cross-implementation proof: mf's std-only Ed25519 must agree with
    // the estate's ed25519-dalek tooling (`pl wsign`) in BOTH directions.
    let home = std::env::var("HOME").unwrap_or_default();
    let pl = PathBuf::from(home).join("workspace/proof-ledger/pl");
    if !pl.exists() {
        eprintln!("pl binary not present — differential skipped");
        return;
    }
    let d = scratch("pl-diff");
    let key = test_key(&d);
    let pubkey = d.join("TESTPUB");
    let manifest = d.join("wsig-manifest.jsonl");
    fs::write(d.join("data.txt"), "cross-check artifact\n").unwrap();
    // mf signs → pl verifies
    let o = run_env(
        &d,
        &["sign", "data.txt", "--key", key.to_str().unwrap(), "--pubkey-out", pubkey.to_str().unwrap()],
        &[("WSIG_MANIFEST", &manifest)],
    );
    assert!(o.status.success(), "mf sign failed: {}", stderr(&o));
    let o = Command::new(&pl)
        .args([
            "wsign",
            "op=verify",
            &format!("file={}", d.join("data.txt").display()),
            &format!("pubkey={}", pubkey.display()),
        ])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "pl refused an mf signature: {} {}",
        stdout(&o),
        stderr(&o)
    );
    // pl signs → mf verifies
    fs::write(d.join("data2.txt"), "reverse cross-check\n").unwrap();
    let man2 = d.join("wsig-manifest2.jsonl");
    let o = Command::new(&pl)
        .args([
            "wsign",
            "op=sign",
            &format!("file={}", d.join("data2.txt").display()),
            "desc=differential",
        ])
        .env("WSIG_KEY", &key)
        .env("WSIG_MANIFEST", &man2)
        .output()
        .unwrap();
    assert!(o.status.success(), "pl sign failed: {} {}", stdout(&o), stderr(&o));
    let o = run_env(&d, &["verify", "data2.txt"], &[("WSIG_PUBKEY", &pubkey)]);
    assert!(
        o.status.success(),
        "mf refused a pl signature: {} {}",
        stdout(&o),
        stderr(&o)
    );
    assert!(stdout(&o).contains("wsign verify OK"), "got: {}", stdout(&o));
}

fn run_stdin_env(dir: &Path, args: &[&str], input: &str, envs: &[(&str, &Path)]) -> Output {
    use std::io::Write;
    let mut c = Command::new(mf());
    c.args(args)
        .current_dir(dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in envs {
        c.env(k, v);
    }
    let mut child = c.spawn().unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}
