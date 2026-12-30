//! Exercise the public command line against the library.
#![cfg(feature = "cli")]

use std::io::Write;
use std::process::{Command, Stdio};
use structural_fingerprint::structural::{Manifest, hex_digest, raw_digest};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_structural-fingerprint"))
}

#[test]
fn stream_and_path_agree_with_manifest() {
    let input = b">a\nAA\n";
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), input).unwrap();
    let result = cli()
        .args(["manifest", "--format", "fasta"])
        .arg(file.path())
        .output()
        .unwrap();
    assert!(result.status.success());
    let manifest = Manifest::read(result.stdout.as_slice()).unwrap();
    let mut child = cli()
        .args(["digest", "-f", "fasta", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    assert_eq!(
        result.stdout,
        format!("{}\n", hex_digest(&manifest.root_digest)).as_bytes()
    );
    let result = cli().arg("raw").arg(file.path()).output().unwrap();
    assert!(result.status.success());
    let digest = raw_digest(input.as_slice()).unwrap();
    assert_eq!(
        result.stdout,
        format!("{}\n", hex_digest(&digest)).as_bytes()
    );
}

#[test]
fn compare_distinguishes_equality_changes_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = |name: &str, data: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        let result = cli()
            .args(["manifest", "-f", "json"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(result.status.success());
        std::fs::write(&path, result.stdout).unwrap();
        path
    };
    let before = manifest("before", r#"{"a":1}"#);
    let after = manifest("after", r#"{"a":2}"#);
    let compare = |candidate: &std::path::Path| {
        cli()
            .arg("compare")
            .arg(&before)
            .arg(candidate)
            .output()
            .unwrap()
    };
    let result = compare(&before);
    assert!(result.status.success());
    assert_eq!(result.stdout, b"[]\n");
    let result = compare(&after);
    assert_eq!(result.status.code(), Some(1));
    let changes: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(changes[0]["kind"], "Modified");
    std::fs::write(&after, "invalid").unwrap();
    let result = compare(&after);
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(result.stdout.as_slice(), b"");
    assert_ne!(result.stderr.as_slice(), b"");
}

#[test]
fn unsupported_modes_fail_without_a_digest() {
    let result = cli()
        .args(["digest", "-f", "json", "-m", "read-multiset", "-"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(result.stdout.as_slice(), b"");
    assert_ne!(result.stderr.as_slice(), b"");
}
