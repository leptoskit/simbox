mod common;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::process::{self};

use common::executable;
use common::ADD_W0_37;
use common::MOVZ_W0_5;
use common::RET;

fn temp_path(name: &str) -> PathBuf {
    env::temp_dir().join(format!("simbox-cli-{name}-{}.macho", process::id()))
}

#[test]
fn runs_fixture_and_traces_instructions() {
    let image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    let path = temp_path("trace");
    fs::write(&path, &image.bytes).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_simbox"))
        .arg("--trace")
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("entry 0x100 in __TEXT,__text (text ends 0x10c)"));
    assert!(stdout.contains("0x100  movz w0, #0x5"));
    assert!(stdout.contains("0x104  add w0, w0, #0x25"));
    assert!(stdout.contains("0x108  ret"));
    assert!(stdout.contains("3 steps; x0 = 42 (0x2a)"));
}

#[test]
fn reports_load_failure_on_stderr() {
    let path = temp_path("bad");
    fs::write(&path, b"not a mach-o").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_simbox"))
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unsupported Mach-O container: not a Mach-O image"));
}

#[test]
fn capture_help_lists_its_own_arguments() {
    let output = Command::new(env!("CARGO_BIN_EXE_simbox"))
        .args(["capture", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("--tap <X,Y>"));
    assert!(stdout.contains("--orientation <MODE>"));
    assert!(stdout.contains("landscape-left, or landscape-right"));
    assert!(!stdout.contains("--max-steps"));
}

#[cfg(target_os = "linux")]
#[test]
fn capture_rejects_invalid_arguments_before_launch() {
    for (args, expected) in [
        (vec!["--trace"], "unknown option `--trace`"),
        (vec!["--tap", "1,-1"], "two nonnegative integers"),
        (
            vec!["--tap", "320,0"],
            "outside the selected 320x480 window",
        ),
        (
            vec!["--device", "ipad", "--tap", "0,1024"],
            "outside the selected 768x1024 window",
        ),
        (
            vec!["--orientation", "landscape"],
            "--orientation must be portrait, landscape-left, or landscape-right",
        ),
        (
            vec!["--tap", "0,320", "--orientation", "landscape-left"],
            "outside the selected 480x320 window",
        ),
        (
            vec![
                "--device",
                "ipad",
                "--orientation",
                "landscape-right",
                "--tap",
                "1024,0",
            ],
            "outside the selected 1024x768 window",
        ),
        (vec!["--timeout", "121"], "between 1 and 120 seconds"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_simbox"))
            .arg("capture")
            .args(args)
            .args(["-o", "out.png", "Test.app"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(expected), "{stderr}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn capture_rejects_an_existing_output_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Test.app");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("Info.plist"), b"").unwrap();
    let png = dir.path().join("out.png");
    fs::write(&png, b"existing output").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_simbox"))
        .args(["capture", "--touchhle", "/missing/touchHLE", "-o"])
        .arg(&png)
        .arg(app)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("output already exists"));
    assert_eq!(fs::read(png).unwrap(), b"existing output");
}
