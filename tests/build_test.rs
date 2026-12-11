#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output};

const SOURCE: &str = "Reading Tests.m";
const EXAMPLE: &str = include_str!("../examples/ReadingTests.m");

fn simbox(work: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_simbox"));
    command
        .current_dir(work)
        .env_remove("CLANG")
        .env_remove("LD64_LLD")
        .env_remove("SDKROOT");
    command
}

fn build(work: &Path, bundle: &str) -> Command {
    let mut command = simbox(work);
    command.args(["build-test", SOURCE, "--output", bundle]);
    command
}

fn assert_status(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_no_staging_dirs(parent: &Path) {
    assert!(fs::read_dir(parent).unwrap().all(|entry| !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".simbox-xctest.")));
}

#[test]
fn advertises_source_build_without_llvm() {
    let work = tempfile::tempdir().unwrap();
    for (args, expected) in [
        (&["--help"][..], "On Linux: simbox build-test <SOURCE.m>"),
        (&["build-test", "--help"][..], "-DNAME[=VALUE]"),
    ] {
        let output = simbox(work.path())
            .args(args)
            .env("PATH", "")
            .output()
            .unwrap();
        assert_status(&output, 0);
        assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
    }
    let output = simbox(work.path())
        .args(["build-test", SOURCE, "--output", "Invalid.app"])
        .env("PATH", "")
        .output()
        .unwrap();
    assert_status(&output, 2);
    assert!(String::from_utf8_lossy(&output.stderr).contains("expected an .xctest output path"));

    let output = simbox(work.path())
        .args([
            "build-test",
            "./@Reading Tests.m",
            "--output",
            "Invalid.xctest",
        ])
        .env("PATH", "")
        .output()
        .unwrap();
    assert_status(&output, 2);
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("Clang source filenames cannot start with '@'"));
}

#[test]
fn compiles_local_source_and_runs_ordered_assertions_without_llvm() {
    if !common::llvm_available() {
        return;
    }
    let work = tempfile::tempdir().unwrap();
    fs::write(work.path().join(SOURCE), EXAMPLE).unwrap();
    for (path, flags, status) in [
        ("Build Products/Seven.xctest", &[][..], 0),
        ("Build Products/Eight.xctest", &["-DREADING=8"][..], 1),
    ] {
        let output = build(work.path(), path).args(flags).output().unwrap();
        assert_status(&output, 0);
        let mut files: Vec<_> = fs::read_dir(work.path().join(path))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        files.sort();
        assert_eq!(files, ["Info.plist", "Tests"]);
        let output = simbox(work.path())
            .args(["test", path])
            .env("PATH", "")
            .output()
            .unwrap();
        assert_status(&output, status);
        assert!(output.stderr.is_empty());
        let stdout = String::from_utf8(output.stdout).unwrap();
        let lines: Vec<_> = stdout.lines().collect();
        if status == 0 {
            assert_eq!(lines.len(), 3, "{stdout}");
            assert!(lines[0].starts_with("PASS ReadingTests.testReading"));
            assert!(lines[1].starts_with("PASS ReadingTests.testControl"));
            assert_eq!(lines[2], "total=2 passed=2 failed=0 unsupported=0");
        } else {
            // The final two assertions in the example fail if either side of the
            // equality runs more or less than once, even after a recorded failure.
            assert_eq!(lines.len(), 6, "{stdout}");
            assert!(lines[0].starts_with("FAIL ReadingTests.testReading"));
            assert_eq!(
                lines[1..4],
                [
                    "  Reading Tests.m:19: the sampled reading must be seven (expected=true)",
                    "  Reading Tests.m:20: truth check ran after equality (expected=true)",
                    "  Reading Tests.m:21: XCTAssertFalse failed (expected=true)",
                ]
            );
            assert!(lines[4].starts_with("PASS ReadingTests.testControl"));
            assert_eq!(lines[5], "total=2 passed=1 failed=1 unsupported=0");
        }
    }
    assert_no_staging_dirs(&work.path().join("Build Products"));
}

#[test]
fn reports_missing_tools_and_cleans_up_the_stage() {
    let work = tempfile::tempdir().unwrap();
    let bundle = "Missing.xctest";
    fs::write(work.path().join(SOURCE), EXAMPLE).unwrap();
    let output = build(work.path(), bundle).env("PATH", "").output().unwrap();
    assert_status(&output, 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("start \"clang\""));
    assert!(!work.path().join(bundle).exists());
    assert_no_staging_dirs(work.path());

    if common::llvm_available() {
        let missing_linker = work.path().join("absent-ld64.lld");
        let output = build(work.path(), bundle)
            .env("LD64_LLD", &missing_linker)
            .output()
            .unwrap();
        assert_status(&output, 1);
        assert!(String::from_utf8_lossy(&output.stderr).contains("absent-ld64.lld"));
        assert!(!work.path().join(bundle).exists());
        assert_no_staging_dirs(work.path());
    }
}

#[test]
fn reports_compiler_and_linker_diagnostics_without_publishing() {
    if !common::llvm_available() {
        return;
    }
    let work = tempfile::tempdir().unwrap();
    let source = work.path().join(SOURCE);
    let bundle = "Invalid.xctest";
    fs::write(
        &source,
        "#import <XCTest/XCTest.h>\n#error source diagnostic from Clang\n",
    )
    .unwrap();
    let output = build(work.path(), bundle).output().unwrap();
    assert_status(&output, 1);
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("Reading Tests.m:2:2: error: source diagnostic from Clang"));
    assert!(!work.path().join(bundle).exists());
    assert_no_staging_dirs(work.path());

    fs::write(&source, EXAMPLE).unwrap();
    let linker = work.path().join("Broken linker");
    fs::write(
        &linker,
        "#!/bin/sh\nexec ld64.lld -simbox-invalid-linker-option \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(&linker, fs::Permissions::from_mode(0o700)).unwrap();
    let output = build(work.path(), bundle)
        .env("LD64_LLD", &linker)
        .output()
        .unwrap();
    assert_status(&output, 1);
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("ld64.lld: error: unknown argument '-simbox-invalid-linker-option'"));
    assert!(!work.path().join(bundle).exists());
    assert_no_staging_dirs(work.path());
}

#[test]
fn preserves_preexisting_files_and_dangling_symlinks() {
    let work = tempfile::tempdir().unwrap();
    let file = work.path().join("Existing.xctest");
    let link = work.path().join("Dangling.xctest");
    fs::write(&file, "existing contents").unwrap();
    symlink("absent", &link).unwrap();
    for bundle in ["Existing.xctest", "Dangling.xctest"] {
        let output = build(work.path(), bundle).env("PATH", "").output().unwrap();
        assert_status(&output, 1);
        assert!(String::from_utf8_lossy(&output.stderr).contains("output already exists"));
    }
    assert_eq!(fs::read_to_string(file).unwrap(), "existing contents");
    assert_eq!(fs::read_link(link).unwrap(), Path::new("absent"));
    assert_no_staging_dirs(work.path());
}

#[test]
fn preserves_an_empty_destination_created_during_the_build() {
    if !common::llvm_available() {
        return;
    }
    let work = tempfile::tempdir().unwrap();
    let bundle = "Raced.xctest";
    fs::write(work.path().join(SOURCE), EXAMPLE).unwrap();
    let linker = work.path().join("Racing linker");
    // Create an empty directory before returning from the real linker. An
    // ordinary rename would replace it after the initial existence check.
    fs::write(
        &linker,
        "#!/bin/sh\nld64.lld \"$@\" && mkdir -- Raced.xctest\n",
    )
    .unwrap();
    fs::set_permissions(&linker, fs::Permissions::from_mode(0o700)).unwrap();
    let output = build(work.path(), bundle)
        .env("LD64_LLD", &linker)
        .output()
        .unwrap();
    assert_status(&output, 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("output already exists"));
    assert_eq!(fs::read_dir(work.path().join(bundle)).unwrap().count(), 0);
    assert_no_staging_dirs(work.path());
}
