//! End-to-end tests of the `pyrafx` binary against the committed fixtures.

use std::path::PathBuf;
use std::process::Command;

fn pyrafx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_pyrafx"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root resolves")
}

fn fixture(rel: &str) -> PathBuf {
    repo_root().join(rel)
}

#[test]
fn validate_accepts_demo_show() {
    let out = pyrafx()
        .args(["validate"])
        .arg(fixture("examples/demo.pyra"))
        .output()
        .expect("run pyrafx");
    assert!(
        out.status.code() == Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("0 error(s)"));
}

#[test]
fn validate_rejects_unknown_reference_with_exit_1() {
    let out = pyrafx()
        .args(["validate"])
        .arg(fixture("fixtures/invalid/unknown-ref.pyra"))
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("E002"));
}

#[test]
fn validate_rejects_channel_collision_with_exit_1() {
    let out = pyrafx()
        .args(["validate"])
        .arg(fixture("fixtures/invalid/dup-channel.pyra"))
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("E005"));
}

#[test]
fn validate_rejects_bad_version_with_exit_2() {
    let out = pyrafx()
        .args(["validate"])
        .arg(fixture("fixtures/invalid/bad-version.pyra"))
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unsupported format version"));
}

#[test]
fn validate_rejects_malformed_json_with_exit_2() {
    let out = pyrafx()
        .args(["validate"])
        .arg(fixture("fixtures/invalid/not-json.pyra"))
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn validate_missing_file_is_exit_2() {
    let out = pyrafx()
        .args(["validate", "/nonexistent/show.pyra"])
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read"));
}

#[test]
fn validate_json_report_shape() {
    let out = pyrafx()
        .args(["validate", "--json"])
        .arg(fixture("fixtures/invalid/dup-channel.pyra"))
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("report is JSON");
    assert_eq!(report["diagnostics"][0]["code"], "E005");
    assert_eq!(report["diagnostics"][0]["severity"], "error");
}

#[test]
fn validate_warns_on_rapid_shells_but_exits_0() {
    let out = pyrafx()
        .args(["validate"])
        .arg(fixture("fixtures/valid/rapid-shells.pyra"))
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("W004"), "stdout: {stdout}");
    assert!(stdout.contains("0 error(s), 1 warning(s)"));
}

#[test]
fn inspect_summarizes_demo_show() {
    let out = pyrafx()
        .args(["inspect"])
        .arg(fixture("examples/demo.pyra"))
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Show:"));
    assert!(stdout.contains("Cues:"));
}

#[test]
fn inspect_json_mode() {
    let out = pyrafx()
        .args(["inspect", "--json"])
        .arg(fixture("examples/demo.pyra"))
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(0));
    let summary: serde_json::Value = serde_json::from_slice(&out.stdout).expect("summary is JSON");
    assert_eq!(summary["format_version"], "0.1");
    assert!(summary["cues"].as_u64().unwrap() >= 1);
}

#[test]
fn schema_output_is_valid_json_with_title_fields() {
    let out = pyrafx().args(["schema"]).output().expect("run pyrafx");
    assert_eq!(out.status.code(), Some(0));
    let schema: serde_json::Value = serde_json::from_slice(&out.stdout).expect("schema is JSON");
    let text = schema.to_string();
    assert!(text.contains("format_version"));
    assert!(text.contains("channel_assignments"));
}

#[test]
fn canonicalize_is_idempotent_on_demo() {
    let first = pyrafx()
        .args(["canonicalize"])
        .arg(fixture("examples/demo.pyra"))
        .output()
        .expect("run pyrafx");
    assert_eq!(first.status.code(), Some(0));

    let tmp = std::env::temp_dir().join("pyrafx-cli-test-canonical.pyra");
    std::fs::write(&tmp, &first.stdout).expect("write tmp");
    let second = pyrafx()
        .args(["canonicalize"])
        .arg(&tmp)
        .output()
        .expect("run pyrafx");
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(first.stdout, second.stdout, "canonical form is a fixpoint");
}

#[test]
fn canonicalize_matches_committed_demo_bytes() {
    // Golden test: examples/demo.pyra is already in canonical form.
    let out = pyrafx()
        .args(["canonicalize"])
        .arg(fixture("examples/demo.pyra"))
        .output()
        .expect("run pyrafx");
    let committed = std::fs::read(fixture("examples/demo.pyra")).expect("read demo");
    assert_eq!(
        out.stdout, committed,
        "examples/demo.pyra is not canonical; run `pyrafx canonicalize examples/demo.pyra --output examples/demo.pyra`"
    );
}

#[test]
fn canonicalize_write_output() {
    let tmp = std::env::temp_dir().join("pyrafx-cli-test-out.pyra");
    let out = pyrafx()
        .args(["canonicalize"])
        .arg(fixture("fixtures/valid/minimal.pyra"))
        .args(["--output"])
        .arg(&tmp)
        .output()
        .expect("run pyrafx");
    assert_eq!(out.status.code(), Some(0));
    let written = std::fs::read_to_string(&tmp).expect("read output");
    let _ = std::fs::remove_file(&tmp);
    assert!(written.ends_with("}\n"));
    assert!(written.contains("\"format_version\": \"0.1\""));
}
