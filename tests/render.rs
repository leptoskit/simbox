#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output};

use tempfile::tempdir;

fn cli(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_simbox"));
    command
        .current_dir(dir)
        .args(["render", "--output", "frames", "guest"]);
    command
}

fn failure(output: Output, code: i32, expected: &str) {
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{error}");
    assert!(error.contains(expected), "{error}");
}

fn guest(dir: &Path, platform: u32) {
    let mut image = common::executable(&[common::RET]);
    let cmd = image.main_command_offset + 24;
    common::write_u32(&mut image.bytes, common::NCMDS_OFFSET, 3);
    common::write_u32(
        &mut image.bytes,
        common::SIZEOFCMDS_OFFSET,
        (cmd + 24 - 32) as u32,
    );
    common::write_u32(&mut image.bytes, cmd, 0x32); // LC_BUILD_VERSION
    common::write_u32(&mut image.bytes, cmd + 4, 24);
    common::write_u32(&mut image.bytes, cmd + 8, platform);
    fs::write(dir.join("guest"), image.bytes).unwrap();
}

fn provider(dir: &Path, script: &str) {
    let path = dir.join("provider");
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn validates_profile_and_framebuffer_coordinates_before_opening_guest() {
    let dir = tempdir().unwrap();
    for (args, code, message) in [
        (vec!["--profile", "0x852@3"], 2, "expected --profile"),
        (vec!["--profile", "2048x2048@4"], 2, "expected --profile"),
        (
            vec!["--profile", "393x852@3", "--tap", "-1,0"],
            2,
            "nonnegative",
        ),
        (
            vec!["--tap", "1179,0", "--profile", "393x852@3"],
            2,
            "outside 1179x2556",
        ),
        (
            vec!["--profile", "393x852@3", "--tap", "0,2556"],
            2,
            "outside 1179x2556",
        ),
        (
            vec!["--profile", "393x852@3", "--tap", "1178,2555"],
            1,
            "cannot open guest",
        ),
    ] {
        failure(cli(dir.path()).args(args).output().unwrap(), code, message);
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn preserves_existing_outputs_including_dangling_links() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("frames");
    fs::write(&path, "keep").unwrap();
    let run = || {
        cli(dir.path())
            .args(["--profile", "1x1@1"])
            .output()
            .unwrap()
    };
    failure(run(), 1, "output already exists");
    assert_eq!(fs::read(&path).unwrap(), b"keep");
    fs::remove_file(&path).unwrap();
    symlink("missing", &path).unwrap();
    failure(run(), 1, "output already exists");
    assert_eq!(fs::read_link(path).unwrap(), Path::new("missing"));
}

#[test]
fn rejects_device_images_before_launch_and_cleans_incomplete_capture() {
    let dir = tempdir().unwrap();
    let run = || {
        cli(dir.path())
            .args(["--profile", "2x3@1", "--provider", "./provider"])
            .output()
            .unwrap()
    };
    guest(dir.path(), 2);
    failure(run(), 1, "iOS device");
    guest(dir.path(), 7);
    provider(dir.path(), "printf 'partial' >000.png");
    failure(run(), 1, "PNG header");
    provider(dir.path(), "ln -s /dev/zero 000.png");
    failure(run(), 1, "open 000.png");
    provider(dir.path(), "mkfifo 000.png");
    failure(run(), 1, "must be a regular file");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn stops_provider_group_and_discards_frames_on_error() {
    let dir = tempdir().unwrap();
    guest(dir.path(), 7);
    // An escaped worker would keep the stderr pipe open, write the marker, and then exit.
    provider(
        dir.path(),
        r#"(sleep 1; touch "$MARKER") &
printf partial >000.png
exit 9"#,
    );
    let marker = dir.path().join("survived");
    let output = cli(dir.path())
        .env("MARKER", &marker)
        .args(["--profile", "2x3@1", "--provider", "./provider"])
        .output()
        .unwrap();
    failure(output, 1, "exit status: 9");
    assert!(!marker.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}
