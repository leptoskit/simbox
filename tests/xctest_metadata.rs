#![cfg(unix)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct FixtureDir(PathBuf);

impl FixtureDir {
    fn compile(label: &str, flags: &[&str]) -> Self {
        let root = Self(
            Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("xctest-metadata-{label}-{}", std::process::id())),
        );
        let build = Command::new("bash")
            .arg("tests/fixtures/xctest/build.sh")
            .arg(&root.0)
            .args(flags)
            .env_remove("SDKROOT")
            .output()
            .unwrap();
        assert!(build.status.success(), "{build:?}");
        root
    }

    fn image(&self) -> Vec<u8> {
        fs::read(self.0.join("Probe.xctest/Probe")).unwrap()
    }
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn discovers_a_stripped_test_and_requires_linker_function_starts() {
    if !common::llvm_available() {
        return;
    }
    let root = FixtureDir::compile(
        "wanted",
        &["-DCASE_CLASS=WantedTests", "-DCASE_METHOD=testWanted"],
    );

    let mut report = Vec::new();
    assert_eq!(simbox::xctest::run(&root.image(), 1024, &mut report), Ok(0));
    let report = String::from_utf8(report).unwrap();
    assert!(report.contains("PASS WantedTests.testWanted"), "{report}");

    let executable = root.0.join("NoFunctionStarts");
    let link = Command::new("ld64.lld")
        .args([
            "-arch",
            "arm64",
            "-platform_version",
            "ios-simulator",
            "15.0",
            "15.0",
            "-bundle",
            "-undefined",
            "dynamic_lookup",
            "-no_fixup_chains",
            "-no_adhoc_codesign",
            "-objc_relative_method_lists",
            "-x",
            "-no_function_starts",
            "-o",
        ])
        .arg(&executable)
        .arg(root.0.join("Cases.o"))
        .output()
        .unwrap();
    assert!(link.status.success(), "{link:?}");

    let mut report = Vec::new();
    let image = fs::read(executable).unwrap();
    let err = simbox::xctest::run(&image, 1024, &mut report).unwrap_err();
    assert_eq!(err, "missing LC_FUNCTION_STARTS");
    assert!(report.is_empty(), "{report:?}");
}

#[test]
fn rejects_hidden_objective_c_class_flags_before_emitting_results() {
    if !common::llvm_available() {
        return;
    }
    let root = FixtureDir::compile("hidden", &["-fvisibility=hidden"]);
    let mut report = Vec::new();
    let err = simbox::xctest::run(&root.image(), 1024, &mut report).unwrap_err();
    assert_eq!(err, "unsupported class_ro_t flags or reserved field");
    assert!(report.is_empty(), "{report:?}");
}

#[test]
fn decodes_image_offsets_and_rejects_unsupported_chained_layouts() {
    if !common::llvm_available() {
        return;
    }
    let root = FixtureDir::compile("chains", &["--chained"]);
    let mut image = root.image();
    let word = |bytes: &[u8], at: usize| {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
    };
    let mut cmd = 32;
    while word(&image, cmd) != 0x8000_0034 {
        cmd += word(&image, cmd + 4);
    }
    let header = word(&image, cmd + 8);
    let starts = header + word(&image, header + 4);
    let records: Vec<_> = (0..word(&image, starts))
        .map(|index| word(&image, starts + 4 + 4 * index))
        .filter(|&offset| offset != 0)
        .map(|offset| starts + offset)
        .collect();
    // With a preferred __TEXT base of zero, LLD's PTR_64 targets are also
    // valid PTR_64_OFFSET targets. Exercise the Xcode encoding on Linux CI.
    for &record in &records {
        image[record + 6..record + 8].copy_from_slice(&6u16.to_le_bytes());
    }
    let mut names = Vec::new();
    simbox::xctest::list(&image, &mut names).unwrap();
    assert_eq!(names, b"CompassTests.testNorth\nCompassTests.testSouth\n");

    for (at, value, expected) in [
        (records[0] + 6, 1u16, "unsupported chained pointer format"),
        (
            records[0] + 22,
            0x4000,
            "chained pointer outside aligned page slot",
        ),
        (
            header + 20,
            2,
            "requires chained fixups version 0, plain imports and uncompressed symbols",
        ),
    ] {
        let mut changed = image.clone();
        changed[at..at + 2].copy_from_slice(&value.to_le_bytes());
        let mut names = Vec::new();
        assert_eq!(
            simbox::xctest::list(&changed, &mut names).unwrap_err(),
            expected
        );
        assert!(names.is_empty());
    }
}
