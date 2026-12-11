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
