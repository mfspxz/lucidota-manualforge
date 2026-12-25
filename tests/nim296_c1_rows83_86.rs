//! NIM-296 C1 rows83-86 adjudication pins (P247/P248/P075/P131).
//! Row86 prompt claimed no cmd_clauses definition — DISPROVEN now:
//! dispatch + cmd_clauses exist and run. Row85: unsigned verify
//! must not pass (negative control). Rows83/84: law/gen surface
//! present in usage.
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn mf() -> &'static str { env!("CARGO_BIN_EXE_mf") }
fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mf-nim296-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn row86_clauses_runs_on_markdown() {
    let d = scratch("clauses");
    let p = d.join("doc.md");
    fs::write(&p, "# Policy\n\nThe system must refuse unsigned manuals.\n").unwrap();
    let o = Command::new(mf()).arg("clauses").arg(&p).current_dir(&d).output().unwrap();
    assert!(o.status.success(), "clauses failed: {}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(!out.trim().is_empty(), "clauses output empty");
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn row85_unsigned_verify_does_not_pass() {
    let d = scratch("verify");
    let p = d.join("MANUAL.md");
    fs::write(&p, "# Manual\n").unwrap();
    let o = Command::new(mf()).arg("verify").arg(&p).current_dir(&d).output().unwrap();
    assert!(!o.status.success(), "unsigned manual verified — caller-asserted authority defect");
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn rows83_84_usage_surface() {
    let o = Command::new(mf()).output().unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    for needle in ["mf check", "mf gen-organism", "mf sign", "mf clauses"] {
        assert!(text.contains(needle), "usage missing {needle}");
    }
}
