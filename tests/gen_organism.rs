// Wave 3 task 3.2 — the Tier-1 organism generator, driven through the
// compiled `mf` binary: deterministic generation, `mf check` passing on
// the generated manual, citation stripping failing check by name, and
// the `mf index` metadata fix. std-only, like mf itself.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn mf() -> &'static str {
    env!("CARGO_BIN_EXE_mf")
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mf-gen-{}-{}", std::process::id(), tag));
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

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .unwrap()
}

fn generate(tag: &str) -> PathBuf {
    let root = workspace_root();
    let out = scratch(tag);
    let o = run(
        &out,
        &[
            "gen-organism",
            root.to_str().unwrap(),
            out.to_str().unwrap(),
            "2026-12-01",
        ],
    );
    assert!(o.status.success(), "gen-organism failed: {}", stdout(&o));
    out
}

#[test]
fn gen_organism_cli_deterministic_and_check_passes() {
    let out1 = generate("gen1");
    let out2 = generate("gen2");
    let a = fs::read(out1.join("MANUAL.md")).unwrap();
    let b = fs::read(out2.join("MANUAL.md")).unwrap();
    assert_eq!(a, b, "CLI generation must be byte-identical across runs");
    for f in ["manual/graph.json", "manual/sections.json", "manual/index.html"] {
        assert!(out1.join(f).exists(), "missing built view {}", f);
    }
    let o = run(&out1, &["check"]);
    assert!(o.status.success(), "check failed: {}", stdout(&o));
    assert!(!stdout(&o).contains("VIOLATION"), "{}", stdout(&o));
}

#[test]
fn stripped_citation_fails_check_naming_section() {
    let out = generate("gen-tamper-src");
    let text = fs::read_to_string(out.join("MANUAL.md")).unwrap();
    // Strip the citation from the first Verdict line (in section 1.2).
    let v = text.find("Verdict:").expect("a verdict claim exists");
    let start = text[v..]
        .find("[evidence:")
        .map(|i| v + i)
        .expect("the verdict claim is cited");
    let end = text[start..]
        .find(']')
        .map(|i| start + i + 1)
        .unwrap();
    let tampered = format!("{}{}", &text[..start], &text[end..]);
    let dir = scratch("tampered");
    fs::write(dir.join("MANUAL.md"), &tampered).unwrap();
    let o = run(&dir, &["check"]);
    assert!(!o.status.success(), "a citation-stripped manual must fail check");
    let out_s = stdout(&o);
    assert!(
        out_s.contains("verdict claim without named evidence"),
        "the citation rule must fire: {}",
        out_s
    );
    assert!(
        out_s.contains("1.2"),
        "the violation must name its section: {}",
        out_s
    );
}

#[test]
fn index_carries_section_metadata() {
    let gen_dir = generate("gen-idx-src");
    // Lay out a repos root the way `mf index` scans it: <root>/<repo>/MANUAL.md.
    let repos = scratch("repos");
    let repo_dir = repos.join("composed-organism");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::copy(gen_dir.join("MANUAL.md"), repo_dir.join("MANUAL.md")).unwrap();
    let idx_dir = scratch("idx");
    let o = run(&idx_dir, &["index", repos.to_str().unwrap()]);
    assert!(o.status.success(), "index failed: {}", stdout(&o));
    let index = fs::read_to_string(idx_dir.join("index.json")).unwrap();
    assert!(index.contains("\"meta\""), "index output must carry section metadata");
    assert!(
        index.contains("\"issuer\":\"manualforge/gen-organism\""),
        "index metadata must be the section's own: {}",
        &index[..index.len().min(600)]
    );
}
