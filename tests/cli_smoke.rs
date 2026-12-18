use std::process::Command;

fn bin() -> String {
    env!("CARGO_BIN_EXE_agentops").to_string()
}

fn fixture(rel: &str) -> String {
    format!("{}/{}", env!("CARGO_MANIFEST_DIR"), rel)
}

#[test]
fn cli_list_transcript_fixture() {
    let out = Command::new(bin())
        .args([
            "list",
            "--source",
            "cursor-transcript",
            "--path",
            &fixture("tests/fixtures/transcript_mini.jsonl"),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("transcript_mini"));
    assert!(stdout.contains("cursor-transcript"));
}

#[test]
fn cli_flow_mermaid_transcript_fixture() {
    let out = Command::new(bin())
        .args([
            "flow",
            "transcript_mini",
            "--source",
            "cursor-transcript",
            "--path",
            &fixture("tests/fixtures/transcript_mini.jsonl"),
            "--format",
            "mermaid",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("flowchart TD"));
    assert!(stdout.contains("tool: Read"));
}

#[test]
fn cli_flow_html_transcript_fixture() {
    let out = Command::new(bin())
        .args([
            "flow",
            "transcript_mini",
            "--source",
            "cursor-transcript",
            "--path",
            &fixture("tests/fixtures/transcript_mini.jsonl"),
            "--format",
            "html",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("<!DOCTYPE html>"));
    assert!(stdout.contains("class=\"mermaid\""));
}