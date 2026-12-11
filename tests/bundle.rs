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
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("bundle-{name}-{}", std::process::id()));
        let path = root.join("Guest.app");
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
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(message), "{stderr}");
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
