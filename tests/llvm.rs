use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::process::{self};

use simbox::Program;

fn tool_available(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn temp_dir() -> PathBuf {
    env::temp_dir().join(format!("simbox-llvm-{}", process::id()))
}

#[test]
fn runs_real_llvm_cross_linked_executable() {
    if !tool_available("clang") || !tool_available("ld64.lld") {
        eprintln!("skipping: clang and ld64.lld are required for the Mach-O fixture");
        return;
    }

    let dir = temp_dir();
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let source = dir.join("movz_add_ret.s");
    let binary = dir.join("movz_add_ret");
    fs::write(&source, include_str!("fixtures/movz_add_ret.s")).unwrap();

    let output = Command::new("clang")
        .args([
            "--target=arm64-apple-macos11",
            "-fuse-ld=lld",
            "-nostdlib",
            "-Wl,-e,_main",
            "-Wl,-platform_version,macos,11.0,11.0",
        ])
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "clang failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let bytes = fs::read(&binary).unwrap();
    let program = Program::load(&bytes).unwrap();
    assert_eq!(program.segment_name(), "__TEXT");
    assert_eq!(program.section_name(), Some("__text"));

    let execution = program.execute().unwrap();
    assert_eq!(execution.return_value, 42);
    assert_eq!(execution.steps, 3);

    let _ = fs::remove_dir_all(&dir);
}
