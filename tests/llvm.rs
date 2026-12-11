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

#[test]
fn independently_linked_globals_change_the_cli_result() {
    if !tool_available("clang") || !tool_available("ld64.lld") {
        eprintln!("skipping: clang and ld64.lld are required for the global data fixture");
        return;
    }

    let dir = temp_dir().with_extension("globals");
    fs::create_dir_all(&dir).unwrap();
    let mut previous_text = None;

    for (value, expected) in [(37, 42), (91, 96)] {
        let binary = dir.join(format!("guest-{value}"));
        let output = Command::new("clang")
            .args([
                "--target=arm64-apple-ios14.0-simulator",
                "-O1",
                "-ffreestanding",
                "-fno-stack-protector",
                "-nostdlib",
                "-fuse-ld=lld",
                "-Wl,-e,_guest_entry,-platform_version,ios-simulator,14.0,14.0",
                // Keep the page-relative load instead of relaxing it to NOP + LDR literal.
                "-Wl,-ignore_optimization_hints",
            ])
            .arg(format!("-DLOOKUP_VALUE={value}"))
            .args([
                "tests/fixtures/global_lookup.c",
                "tests/fixtures/global_lookup_data.c",
                "-o",
            ])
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
        let text = &bytes[program.entry_offset()..program.text_end()];
        if let Some(previous) = &previous_text {
            assert_eq!(previous, text);
        }
        previous_text = Some(text.to_vec());
        assert_eq!(program.execute().unwrap().return_value, expected);

        let output = Command::new(env!("CARGO_BIN_EXE_simbox"))
            .arg("--trace")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "simbox failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("  adrp "), "{stdout}");
        assert!(stdout.contains("  ldr w"), "{stdout}");
        assert!(
            stdout.contains(&format!("4 steps; x0 = {expected} (")),
            "{stdout}"
        );
    }

    fs::remove_dir_all(dir).unwrap();
}
