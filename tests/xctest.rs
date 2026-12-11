#![cfg(unix)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Fixture(PathBuf);

impl Fixture {
    fn compile(label: &str, defines: &[&str]) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("xctest-{label}-{}", std::process::id()));
        let output = Command::new("bash")
            .arg("tests/fixtures/xctest/build.sh")
            .arg(&root)
            .args(defines)
            .env_remove("SDKROOT")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        Self(root)
    }
    fn suite(&self) -> PathBuf {
        self.0.join("Probe.xctest")
    }
    fn run(&self, args: &[&str], status: i32) -> String {
        // An empty search path proves simbox resolves all metadata and bindings itself.
        let output = Command::new(env!("CARGO_BIN_EXE_simbox"))
            .arg("test")
            .args(args)
            .arg(self.suite())
            .env("PATH", "")
            .env("SUMMIT", "999") // host environment must never leak into the guest
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        format!(
            "{}{}",
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap()
        )
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn passes_and_reports_guest_failure_without_losing_the_control_case() {
    if !common::llvm_available() {
        return;
    }
    let baseline = Fixture::compile("baseline", &[]);
    assert_eq!(
        baseline.run(&["--list"], 0),
        "GaugeTests.testReading\nGaugeTests.testControl\n"
    );
    let output = baseline.run(&[], 0);
    assert!(
        output.contains("PASS GaugeTests.testReading")
            && output.contains("PASS GaugeTests.testControl"),
        "{output}"
    );
    let changed = Fixture::compile("changed", &["-DSAMPLE=8"]);
    let base_bytes = fs::read(baseline.suite().join("Probe")).unwrap();
    let changed_bytes = fs::read(changed.suite().join("Probe")).unwrap();
    assert_eq!(
        &base_bytes[section(&base_bytes, b"__text")],
        &changed_bytes[section(&changed_bytes, b"__text")]
    );
    let output = changed.run(&[], 1);
    assert!(
        output.contains("FAIL GaugeTests.testReading")
            && output.contains("PASS GaugeTests.testControl"),
        "{output}"
    );
    assert_eq!(
        output
            .matches("Cases.m:35: reading out of range (expected=true)")
            .count(),
        1,
        "{output}"
    );
    assert!(
        output.contains("total=2 passed=1 failed=1 unsupported=0"),
        "{output}"
    );
    let negative = Fixture::compile("negative", &["-DSAMPLE=-1"]);
    let output = negative.run(&[], 1);
    assert!(
        output.contains("Cases.m:44: negative reading")
            && output.contains("total=2 passed=0 failed=2"),
        "{output}"
    );
}

#[test]
fn lists_only_direct_test_methods_from_stripped_chained_bundles() {
    if !common::llvm_available() {
        return;
    }
    let original = Fixture::compile("discovery", &["--chained"]);
    assert_eq!(
        original.run(&["--list"], 0),
        "CompassTests.testNorth\nCompassTests.testSouth\n"
    );
    assert_eq!(
        original.run(&[], 2),
        "UNSUPPORTED bundle: CompassTests.setUp outside test-only instance-method profile\n"
    );
    let renamed = Fixture::compile(
        "chained-renamed",
        &[
            "--chained",
            "-DCASE_CLASS=MeridianTests",
            "-DCASE_METHOD=testWest",
        ],
    );
    assert_eq!(
        renamed.run(&["--list"], 0),
        "MeridianTests.testWest\nMeridianTests.testSouth\n"
    );
    let unrelated = Fixture::compile("unrelated", &["--chained", "-DXCTestCase=DifferentBase"]);
    assert_eq!(
        unrelated.run(&["--list"], 2),
        "UNSUPPORTED bundle: requires direct XCTestCase subclass\n"
    );
}

#[test]
fn executes_arc_integer_assertions_with_an_isolated_guest_environment() {
    if !common::llvm_available() {
        return;
    }
    let suite = Fixture::compile("arc", &["--modern"]);
    for args in [&[][..], &["--env", "SUMMIT=17"], &["--env", "OTHER=999"]] {
        assert!(suite
            .run(args, 0)
            .contains("total=2 passed=2 failed=0 unsupported=0"));
    }
    check_altitude_failure(&suite, "SUMMIT=  -11m");
    assert!(suite
        .run(&["--env", "SUMMIT=2147483648"], 2)
        .contains("atoi outside signed int"));
    assert!(suite
        .run(&["--env", "SUMMIT=17", "--env", "SUMMIT=3"], 2)
        .contains("duplicate guest environment key"));

    // An unresolved handler on an untaken branch is inert. Reaching its
    // import stub must fail closed instead of swallowing the guest assertion.
    let executable = suite.suite().join("Probe");
    let mut image = fs::read(&executable).unwrap();
    let mut command = 32;
    while u32_at(&image, command) != 0x8000_0034 {
        command += u32_at(&image, command + 4) as usize;
    }
    let fixups = u32_at(&image, command + 8) as usize;
    let names = fixups + u32_at(&image, fixups + 12) as usize;
    let handler = b"__XCTFailureHandler\0";
    let at = image[names..]
        .windows(handler.len())
        .position(|name| name == handler)
        .unwrap();
    image[names + at] = b'Z';
    fs::write(executable, image).unwrap();
    assert!(suite.run(&[], 0).contains("total=2 passed=2"));
    assert!(suite
        .run(&["--env", "SUMMIT=0"], 2)
        .contains("total=2 passed=1 failed=0 unsupported=1"));
}

#[test]
fn rejects_a_second_arc_claim_even_after_reporting_the_guest_failure() {
    if !common::llvm_available() {
        return;
    }
    let suite = Fixture::compile("arc-ownership", &["--modern", "-DSECOND_CLAIM"]);
    let output = suite.run(&["--env", "SUMMIT=-11"], 2);
    assert!(output.contains("Altitude.m:31:"), "{output}");
    assert!(output.contains("repeated autorelease claim"), "{output}");
    assert!(
        output.contains("PASS AltitudeTests.testHorizon"),
        "{output}"
    );
    assert!(
        output.contains("total=2 passed=1 failed=0 unsupported=1"),
        "{output}"
    );
}

#[test]
fn executes_optimized_arc_integer_assertions() {
    if !common::llvm_available() {
        return;
    }
    for opt in ["-O1", "-Os"] {
        let suite = Fixture::compile(opt, &["--modern", opt]);
        let passed = suite.run(&["--env", "SUMMIT=17"], 0);
        assert!(passed.contains("PASS AltitudeTests.testSummit"), "{passed}");
        assert!(
            passed.contains("PASS AltitudeTests.testHorizon"),
            "{passed}"
        );
        assert!(
            passed.contains("total=2 passed=2 failed=0 unsupported=0"),
            "{passed}"
        );
        check_altitude_failure(&suite, "SUMMIT=-11");
    }
}

fn check_altitude_failure(suite: &Fixture, input: &str) {
    let failed = suite.run(&["--env", input], 1);
    let mut lines = failed.lines();
    let steps = lines
        .next()
        .unwrap()
        .strip_prefix("FAIL AltitudeTests.testSummit steps=")
        .unwrap()
        .parse::<u64>()
        .unwrap();
    let diagnostic = concat!(
        "  tests/fixtures/xctest/Altitude.m:31: ((altitude) equal to (target)) failed: ",
        r#"(\"-11\") is not equal to (\"17\") - check elevation"#,
    );
    assert_eq!(lines.next(), Some(diagnostic));
    assert!(lines
        .next()
        .unwrap()
        .starts_with("PASS AltitudeTests.testHorizon steps="));
    assert_eq!(
        lines.next(),
        Some("total=2 passed=1 failed=1 unsupported=0")
    );
    assert_eq!(lines.next(), None);

    // One step short of returning, the failure was recorded but the run is unsupported.
    let limited = suite.run(
        &["--env", input, "--max-steps", &(steps - 1).to_string()],
        2,
    );
    assert!(limited.contains("instruction budget"), "{limited}");
    assert!(limited.contains(diagnostic), "{limited}");
    assert!(
        limited.contains("PASS AltitudeTests.testHorizon")
            && limited.contains("total=2 passed=1 failed=0 unsupported=1"),
        "{limited}"
    );
}

#[test]
fn stores_word_pairs_at_their_encoded_width_without_changing_flags() {
    if !common::llvm_available() {
        return;
    }
    let suite = Fixture::compile("word-pair", &[]);
    let executable = suite.suite().join("Probe");
    let mut bytes = fs::read(&executable).unwrap();
    let text = section(&bytes, b"__text");
    let words = [
        0xd2d7_dde8, // MOVZ X8, #0xbeef, LSL #32
        0x9100_0508, // ADD X8, X8, #1
        0x7100_091f, // CMP W8, #2
        0x293f_7fe8, // STP W8, WZR, [SP, #-8]
        0x5400_0041, // B.NE .+8
        0x9a89_0108, // CSEL X8, X8, X9, EQ (unsupported)
        0xf85f_83e9, // LDUR X9, [SP, #-8]
        0xf100_053f, // CMP X9, #1
        0x5400_0040, // B.EQ .+8
        0x9a89_0108, // CSEL X8, X8, X9, EQ (unsupported)
        common::RET,
    ];
    for (index, word) in words.into_iter().enumerate() {
        common::write_u32(&mut bytes, text.start + index * 4, word);
    }
    fs::write(&executable, &bytes).unwrap();
    let output = suite.run(&[], 0);
    assert!(
        output.contains("total=2 passed=2 failed=0 unsupported=0"),
        "{output}"
    );

    for word in [
        0x293f_ffe8, // STP W8, WZR, [SP, #-4] crosses the stack end.
        0x2900_0020, // STP W0, W0, [X1] targets the image's selector.
    ] {
        common::write_u32(&mut bytes, text.start + 3 * 4, word);
        fs::write(&executable, &bytes).unwrap();
        let output = suite.run(&[], 2);
        assert!(
            output.contains("invalid 8-byte memory access")
                && output.contains("PASS GaugeTests.testControl")
                && output.contains("total=2 passed=1 failed=0 unsupported=1"),
            "{output}"
        );
    }
}

#[test]
fn compares_word_and_wide_operands_at_their_encoded_widths() {
    if !common::llvm_available() {
        return;
    }
    let equal = Fixture::compile(
        "compare-equal",
        &["-DREGISTER_SAMPLE=-7", "-DWIDE_SAMPLE=7UL"],
    );
    let output = equal.run(&[], 0);
    for method in [
        "testRegisterCompare",
        "testWideImmediateCompare",
        "testWideRegisterCompare",
        "testCompareEncodings",
        "testControl",
    ] {
        assert!(
            output.contains(&format!("PASS GaugeTests.{method}")),
            "{output}"
        );
    }
    assert!(
        output.contains("total=6 passed=6 failed=0 unsupported=0"),
        "{output}"
    );

    // The wide operands have the same low 32 bits as the reference value 7.
    let different = Fixture::compile(
        "compare-different",
        &["-DREGISTER_SAMPLE=-8", "-DWIDE_SAMPLE=0x100000007UL"],
    );
    let output = different.run(&[], 1);
    for (method, description) in [
        ("testRegisterCompare", "word registers differ"),
        (
            "testWideImmediateCompare",
            "wide register differs from immediate",
        ),
        ("testWideRegisterCompare", "wide registers differ"),
    ] {
        assert!(
            output.contains(&format!("FAIL GaugeTests.{method}")),
            "{output}"
        );
        assert!(output.contains(description), "{output}");
    }
    assert!(
        output.contains("PASS GaugeTests.testCompareEncodings"),
        "{output}"
    );
    assert!(output.contains("PASS GaugeTests.testControl"), "{output}");
    assert!(
        output.contains("total=6 passed=3 failed=3 unsupported=0"),
        "{output}"
    );
}

#[test]
fn rejects_invalid_compare_encodings_and_other_flag_consumers() {
    if !common::llvm_available() {
        return;
    }
    let suite = Fixture::compile("compare-rejected", &[]);
    let executable = suite.suite().join("Probe");
    let mut bytes = fs::read(&executable).unwrap();
    let text = section(&bytes, b"__text");
    common::write_u32(&mut bytes, text.start, 0x6b00_001f); // CMP W0, W0
    for word in [
        0x6b09_811f, // Unallocated W CMP with LSL #32
        0xebc9_011f, // Unallocated X CMP with shift type 3
        0xeb29_611f, // CMP X8, X9, UXTX (extended register)
        0xeb09_0108, // SUBS X8, X8, X9
        0x5400_002b, // B.LT
        0x9a89_0108, // CSEL X8, X8, X9, EQ
    ] {
        common::write_u32(&mut bytes, text.start + 4, word);
        fs::write(&executable, &bytes).unwrap();
        let output = suite.run(&[], 2);
        assert!(
            output.contains(&format!("unsupported arm64 instruction {word:#010x}"))
                && output.contains("PASS GaugeTests.testControl")
                && output.contains("total=2 passed=1 failed=0 unsupported=1"),
            "{output}"
        );
    }
}

#[test]
fn discovers_renamed_stripped_methods_and_enforces_per_method_budgets() {
    if !common::llvm_available() {
        return;
    }
    let suite = Fixture::compile(
        "renamed",
        &["-DCASE_CLASS=DialTests", "-DCASE_METHOD=testNeedle"],
    );
    let output = suite.run(&[], 0);
    assert!(
        output.contains("PASS DialTests.testNeedle")
            && output.contains("PASS DialTests.testControl"),
        "{output}"
    );
    let output = suite.run(&["--max-steps", "1"], 2);
    assert_eq!(
        output.matches("instruction budget of 1 exhausted").count(),
        2,
        "{output}"
    );
}

#[test]
fn rejects_unsupported_behavior_explicitly() {
    if !common::llvm_available() {
        return;
    }
    for (label, flag, expected) in [
        (
            "message",
            "-DEXTRA_MESSAGE",
            "unsupported selector unavailableOperation",
        ),
        ("spin", "-DSPIN", "instruction budget of 1024 exhausted"),
        ("setup", "-DSETUP", "GaugeTests.setUp outside test-only"),
    ] {
        let suite = Fixture::compile(label, &[flag]);
        let output = suite.run(&[], 2);
        assert!(output.contains(expected), "{output}");
        if label == "setup" {
            assert!(!output.contains("PASS "));
        } else {
            assert!(
                output.contains("total=2 passed=1 failed=0 unsupported=1"),
                "{output}"
            );
        }
    }
}

#[test]
fn rejects_unrecognized_imports_and_truncated_fixups_before_execution() {
    if !common::llvm_available() {
        return;
    }
    let suite = Fixture::compile("damaged", &[]);
    let executable = suite.suite().join("Probe");
    let mut bytes = fs::read(&executable).unwrap();
    let original = bytes.clone();
    let mut pos = 32;
    while u32_at(&bytes, pos) != 0x8000_0022 {
        pos += u32_at(&bytes, pos + 4) as usize;
    }
    let bind = u32_at(&bytes, pos + 16) as usize;
    let len = u32_at(&bytes, pos + 20) as usize;
    let name = b"__objc_empty_cache";
    let symbol = bytes[bind..bind + len]
        .windows(name.len())
        .position(|s| s == name)
        .unwrap();
    bytes[bind + symbol] = b'Z';
    fs::write(&executable, &bytes).unwrap();
    assert!(suite
        .run(&[], 2)
        .contains("unsupported import Z_objc_empty_cache"));

    bytes = original;
    let rebase = u32_at(&bytes, pos + 8) as usize;
    // REBASE_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB followed by an unterminated ULEB.
    bytes[rebase..rebase + 2].copy_from_slice(&[0x21, 0x80]);
    bytes[pos + 12..pos + 16].copy_from_slice(&2u32.to_le_bytes());
    fs::write(&executable, bytes).unwrap();
    assert!(suite.run(&[], 2).contains("truncated dyld opcode"));
}

fn u32_at(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

#[test]
fn rejects_invalid_method_targets_and_guest_writes_to_metadata() {
    if !common::llvm_available() {
        return;
    }
    let suite = Fixture::compile("protected", &[]);
    let executable = suite.suite().join("Probe");
    let original = fs::read(&executable).unwrap();
    let field = section(&original, b"__objc_methlist").start + 8 + 8;
    // Relative IMP field and implementation are in the same __TEXT mapping.
    let imp = field
        .checked_add_signed(u32_at(&original, field) as i32 as isize)
        .unwrap();
    let mut bytes = original.clone();
    bytes[imp..imp + 4].copy_from_slice(&0xb900_0020u32.to_le_bytes()); // str w0, [x1] (_cmd)
    fs::write(&executable, bytes).unwrap();
    let output = suite.run(&[], 2);
    assert!(
        output.contains("invalid 4-byte memory access")
            && output.contains("PASS GaugeTests.testControl"),
        "{output}"
    );
    let mut bytes = original;
    bytes[field..field + 4].copy_from_slice(&0i32.to_le_bytes()); // points into the method list
    fs::write(&executable, bytes).unwrap();
    let output = suite.run(&[], 2);
    assert!(
        output.contains("invalid method implementation") && !output.contains("PASS "),
        "{output}"
    );
}

#[test]
fn treats_undefined_flags_as_unsupported_and_keeps_diagnostics_on_one_line() {
    if !common::llvm_available() {
        return;
    }
    let suite = Fixture::compile("diagnostics", &["-DSAMPLE=8"]);
    let executable = suite.suite().join("Probe");
    let mut bytes = fs::read(&executable).unwrap();
    let text = section(&bytes, b"__text");
    let description = b"reading out of range";
    let at = bytes
        .windows(description.len())
        .position(|s| s == description)
        .unwrap();
    bytes[at + "reading".len()] = b'\n';
    fs::write(&executable, &bytes).unwrap();
    let failure = suite.run(&[], 1);
    assert!(failure.contains(r"reading\nout of range"));
    assert!(!failure.lines().any(|row| row.starts_with("out of range")));

    // B.EQ to the next instruction still consumes flags at method entry.
    bytes[text.start..text.start + 4].copy_from_slice(&0x5400_0020_u32.to_le_bytes());
    fs::write(executable, bytes).unwrap();
    let output = suite.run(&[], 2);
    assert!(
        output.contains("branch uses undefined condition flags"),
        "{output}"
    );
}

#[test]
fn rejects_runner_configuration_without_a_compiler() {
    let output = Command::new(env!("CARGO_BIN_EXE_simbox"))
        .args(["test", "Suite.xctestrun"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("expected an .xctest directory"));
}

// Inspect the compiler-built fixture independently of the loader under test.
fn section(bytes: &[u8], name: &[u8]) -> std::ops::Range<usize> {
    let mut command = 32;
    for _ in 0..u32_at(bytes, 16) {
        if u32_at(bytes, command) == 0x19 {
            for i in 0..u32_at(bytes, command + 64) as usize {
                let sec = command + 72 + i * 80;
                let key = bytes[sec..sec + 16].split(|&b| b == 0).next().unwrap();
                if key == name {
                    let off = u32_at(bytes, sec + 48) as usize;
                    let size =
                        u64::from_le_bytes(bytes[sec + 40..sec + 48].try_into().unwrap()) as usize;
                    return off..off + size;
                }
            }
        }
        command += u32_at(bytes, command + 4) as usize;
    }
    panic!("missing fixture section {name:?}")
}
