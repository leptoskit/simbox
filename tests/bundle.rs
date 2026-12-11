#![cfg(unix)]

mod common;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use plist::Value;

const EXECUTABLE: &str = "Stack & Call";

struct Bundle {
    root: PathBuf,
    path: PathBuf,
}

impl Bundle {
    fn new(name: &str) -> Self {
        Self::with_extension(name, "app")
    }

    fn with_extension(name: &str, extension: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("bundle-{name}-{}", std::process::id()));
        let path = root.join("Guest").with_extension(extension);
        fs::create_dir_all(&path).unwrap();
        Self { root, path }
    }

    fn info(&self) -> PathBuf {
        self.path.join("Info.plist")
    }

    fn executable(&self) -> PathBuf {
        self.path.join(EXECUTABLE)
    }

    fn launch(&self, args: &[&str]) -> Output {
        launch(&self.path, args)
    }

    fn assert_test_error(&self, message: &str) {
        assert_diagnostic(self.launch(&["test"]), 2, message);
    }

    fn assert_test_manifest(&self, manifest: Value, message: &str) {
        manifest.to_file_xml(self.info()).unwrap();
        self.assert_test_error(message);
        manifest.to_file_binary(self.info()).unwrap();
        self.assert_test_error(message);
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn launch(path: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_simbox"))
        .args(args)
        .arg(path)
        .output()
        .unwrap()
}

fn info(executable: Value) -> Value {
    Value::Dictionary(
        [("CFBundleExecutable".to_string(), executable)]
            .into_iter()
            .collect(),
    )
}

fn assert_failure(output: Output, message: &str) {
    assert_diagnostic(output, 1, message);
}

fn assert_diagnostic(output: Output, code: i32, message: &str) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(message), "{stderr}");
}

fn test_info(metadata: Value) -> Value {
    Value::Dictionary(
        [
            ("CFBundlePackageType", Value::from("BNDL")),
            ("CFBundleExecutable", Value::from(EXECUTABLE)),
            ("Metadata", metadata),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect(),
    )
}

#[test]
fn xctest_reads_root_fields_and_guards_bundle_members() {
    let bundle = Bundle::with_extension("test-members", "xctest");
    fs::write(bundle.executable(), []).unwrap();
    bundle.assert_test_manifest(
        test_info(Value::Array(vec![info(Value::from("Nested executable"))])),
        "invalid bundle image size",
    );

    let outside = bundle.root.join("Outside");
    fs::rename(bundle.executable(), &outside).unwrap();
    symlink(&outside, bundle.executable()).unwrap();
    bundle.assert_test_error("cannot read bundle executable");

    let outside_info = bundle.root.join("Outside.plist");
    fs::rename(bundle.info(), &outside_info).unwrap();
    symlink(&outside_info, bundle.info()).unwrap();
    bundle.assert_test_error("cannot read `");
}

#[test]
fn xctest_validates_root_dictionary_fields_and_values() {
    let bundle = Bundle::with_extension("test-fields", "xctest");
    let required = "<key>CFBundlePackageType</key><string>BNDL</string>\
                    <key>CFBundleExecutable</key><string>Stack &amp; Call</string>";
    for (body, diagnostic) in [
        (
            format!("<array><dict>{required}</dict></array>"),
            "expected CFBundlePackageType BNDL",
        ),
        (
            format!("<dict>{required}<key>CFBundlePackageType</key><string>APPL</string></dict>"),
            "expected CFBundlePackageType BNDL",
        ),
        (
            format!("<dict>{required}<key>CFBundleExecutable</key><array/></dict>"),
            "must contain a CFBundleExecutable string",
        ),
        (
            format!("<dict>{required}<key>Metadata</key><dict><key>Missing</key></dict></dict>"),
            "expected an Info.plist dictionary value",
        ),
        (
            format!("<dict>{required}<key>Metadata</key><dict><integer>7</integer><true/></dict></dict>"),
            "expected an Info.plist dictionary key",
        ),
        (
            format!("<dict>{required}</dict><array/>"),
            "unexpected value after root",
        ),
    ] {
        fs::write(bundle.info(), format!("<plist>{body}</plist>")).unwrap();
        bundle.assert_test_error(diagnostic);
    }
}

#[test]
fn xctest_bounds_manifest_events_and_nesting() {
    let bundle = Bundle::with_extension("test-traversal", "xctest");
    let array = |len| Value::Array((0..len).map(|n: i64| Value::Integer(n.into())).collect());
    // The root and its fields contribute nine events besides the array elements.
    bundle.assert_test_manifest(test_info(array(4087)), "cannot read bundle executable");
    bundle.assert_test_manifest(test_info(array(4088)), "exceeds traversal event limit");

    let nested =
        |depth| (0..depth).fold(Value::Boolean(true), |value, _| Value::Array(vec![value]));
    bundle.assert_test_manifest(test_info(nested(31)), "cannot read bundle executable");
    bundle.assert_test_manifest(test_info(nested(32)), "exceeds collection nesting limit");
}

#[test]
fn xctest_bounds_total_decoded_manifest_data() {
    let bundle = Bundle::with_extension("test-decoded", "xctest");
    let data_size = 512 * 1024
        - ("CFBundlePackageType".len()
            + "BNDL".len()
            + "CFBundleExecutable".len()
            + EXECUTABLE.len()
            + "Metadata".len());
    bundle.assert_test_manifest(
        test_info(Value::Data(vec![0; data_size])),
        "cannot read bundle executable",
    );
    bundle.assert_test_manifest(
        test_info(Value::Data(vec![0; data_size + 1])),
        "exceeds decoded data limit",
    );
}

#[test]
fn launches_real_sdk_free_llvm_bundle_with_xml_and_binary_plists() {
    if !common::llvm_available() {
        return;
    }
    let bundle = Bundle::new("llvm");
    common::link_stack_call(&bundle.executable(), 5, true);
    fs::write(
        bundle.info(),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
  <dict>
    <key>CFBundleExecutable</key><string>Stack &amp; Call</string>
    <key>CFBundleIdentifier</key><string>org.simbox.stack-call</string>
    <key>CFBundlePackageType</key><string>APPL</string>
  </dict>
</plist>
"#,
    )
    .unwrap();

    let xml_run = bundle.launch(&["--trace"]);
    assert_eq!(xml_run.status.code(), Some(0), "{xml_run:?}");
    let stdout = String::from_utf8(xml_run.stdout).unwrap();
    assert!(stdout.contains("in __TEXT,__text"), "{stdout}");
    assert!(stdout.contains("  bl "), "{stdout}");
    assert!(stdout.contains("steps; x0 = 13 (0xd)"), "{stdout}");

    info(Value::String(EXECUTABLE.to_string()))
        .to_file_binary(bundle.info())
        .unwrap();
    let binary_run = bundle.launch(&["--trace"]);
    assert_eq!(binary_run.status.code(), Some(0), "{binary_run:?}");
    assert_eq!(binary_run.stdout, stdout.as_bytes());

    assert_failure(
        bundle.launch(&["--max-steps", "1"]),
        "instruction budget of 1 exhausted",
    );

    // Cross-link the same source for a device. Only bundle mode checks the platform.
    common::link_stack_call(&bundle.executable(), 5, false);
    assert_failure(bundle.launch(&[]), "unsupported Mach-O platform iOS device");
    let raw = launch(&bundle.executable(), &[]);
    assert_eq!(raw.status.code(), Some(0), "{raw:?}");
    assert!(String::from_utf8(raw.stdout).unwrap().contains("x0 = 13"));
}

#[test]
fn rejects_missing_malformed_and_unsafe_bundle_members() {
    let bundle = Bundle::new("members");
    assert_failure(bundle.launch(&[]), "Info.plist");

    fs::write(bundle.info(), "invalid plist").unwrap();
    assert_failure(bundle.launch(&[]), "cannot parse");

    Value::Dictionary(plist::Dictionary::new())
        .to_file_xml(bundle.info())
        .unwrap();
    assert_failure(
        bundle.launch(&[]),
        "must contain a CFBundleExecutable string",
    );
    info(Value::Boolean(true))
        .to_file_xml(bundle.info())
        .unwrap();
    assert_failure(
        bundle.launch(&[]),
        "must contain a CFBundleExecutable string",
    );

    for name in [
        "",
        ".",
        "..",
        "../Outside",
        "/Outside",
        "sub/Guest",
        "sub\\Guest",
    ] {
        info(Value::String(name.to_string()))
            .to_file_xml(bundle.info())
            .unwrap();
        assert_failure(bundle.launch(&[]), "must be a single file name");
    }

    info(Value::String(EXECUTABLE.to_string()))
        .to_file_xml(bundle.info())
        .unwrap();
    assert_failure(bundle.launch(&[]), "cannot read bundle executable");
    fs::create_dir(bundle.executable()).unwrap();
    assert_failure(bundle.launch(&[]), "expected a regular file");
    fs::remove_dir(bundle.executable()).unwrap();

    let outside = bundle.root.join("Outside");
    fs::write(&outside, common::executable(&[common::RET]).bytes).unwrap();
    symlink(outside, bundle.executable()).unwrap();
    let link_run = bundle.launch(&[]);
    assert!(link_run.stdout.is_empty(), "{link_run:?}");
    assert_failure(link_run, "cannot read bundle executable");
}

#[test]
fn requires_positive_macho_platform_only_for_bundle_directories() {
    let bundle = Bundle::new("platform");
    info(Value::String(EXECUTABLE.to_string()))
        .to_file_xml(bundle.info())
        .unwrap();
    let fixture = common::executable(&[common::RET]);
    let platform_command = fixture.main_command_offset + 24;
    let commands_size = platform_command - common::HEADER_SIZE;
    let mut image = fixture.bytes;
    fs::write(bundle.executable(), &image).unwrap();
    assert_failure(bundle.launch(&[]), "require an LC_BUILD_VERSION platform");

    let raw = bundle.root.join("Raw.app");
    fs::write(&raw, &image).unwrap();
    assert_eq!(launch(&raw, &[]).status.code(), Some(0));

    // Add a macOS LC_BUILD_VERSION in the gap before the fixture's code.
    common::write_u32(&mut image, common::NCMDS_OFFSET, 3);
    common::write_u32(
        &mut image,
        common::SIZEOFCMDS_OFFSET,
        (commands_size + 24) as u32,
    );
    common::write_u32(&mut image, platform_command, 0x32);
    common::write_u32(&mut image, platform_command + 4, 24);
    common::write_u32(&mut image, platform_command + 8, 1);
    fs::write(bundle.executable(), &image).unwrap();
    assert_failure(bundle.launch(&[]), "unsupported Mach-O platform macOS");

    // A simulator declaration permits launch, unless its tool table is truncated.
    common::write_u32(&mut image, platform_command + 8, 7);
    fs::write(bundle.executable(), &image).unwrap();
    assert_eq!(bundle.launch(&[]).status.code(), Some(0));

    common::write_u32(&mut image, platform_command + 20, 1);
    fs::write(bundle.executable(), &image).unwrap();
    assert_failure(bundle.launch(&[]), "malformed Mach-O platform load command");
    fs::write(&raw, &image).unwrap();
    assert_eq!(launch(&raw, &[]).status.code(), Some(0));
}
