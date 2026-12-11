use std::env;
use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use rustix::fs::{renameat_with, RenameFlags, CWD};
use rustix::io::Errno;

const HELP: &str = "Build an ARM64 iOS Simulator test bundle on Linux without an Apple SDK.

Usage: simbox build-test <SOURCE.m> --output <New.xctest> [-DNAME[=VALUE] ...]

Options:
  --output <New.xctest>  destination bundle, which must not exist
  -DNAME[=VALUE]         define a preprocessor macro, repeatable
  -h, --help             print this help

Tools: clang and Mach-O ld64.lld with -objc_relative_method_lists.
Set CLANG or LD64_LLD to select a tool executable.
";

const HEADER: &[u8] = include_bytes!("build_test/include/XCTest/XCTest.h");
const INFO_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>Tests</string>
    <key>CFBundlePackageType</key><string>BNDL</string>
</dict>
</plist>
"#;

struct Options {
    source: PathBuf,
    output: PathBuf,
    defines: Vec<OsString>,
}

pub fn main(args: impl Iterator<Item = OsString>) -> i32 {
    match parse_args(args) {
        Ok(Some(options)) => match build(options) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("simbox build-test: {error}");
                1
            }
        },
        Ok(None) => {
            print!("{HELP}");
            0
        }
        Err(error) => {
            eprintln!("simbox build-test: {error}\n\n{HELP}");
            2
        }
    }
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<Option<Options>, String> {
    let mut source = None;
    let mut output = None;
    let mut defines = Vec::new();
    let mut positional_only = false;

    while let Some(arg) = args.next() {
        let flag = if positional_only { b"" } else { arg.as_bytes() };
        match flag {
            b"-h" | b"--help" => return Ok(None),
            b"--" => positional_only = true,
            b"--output" => {
                if output.is_some() {
                    return Err("more than one --output supplied".into());
                }
                output = Some(PathBuf::from(
                    args.next().ok_or("--output requires a path")?,
                ));
            }
            [b'-', b'D', b'@', ..] => return Err("macro names cannot start with '@'".into()),
            [b'-', b'D', _, ..] => defines.push(arg),
            flag if flag.starts_with(b"-") => return Err(format!("unknown option {arg:?}")),
            _ => {
                if source.is_some() {
                    return Err("more than one source file supplied".into());
                }
                source = Some(PathBuf::from(arg));
            }
        }
    }

    let source = source.ok_or("missing source path")?;
    if !source.extension().is_some_and(|ext| ext == "m") {
        return Err("expected an Objective-C .m source file".into());
    }
    // Clang forwards the bare basename to cc1, where a leading '@' is
    // interpreted as a response file even if the source argument was escaped.
    if source
        .file_name()
        .is_some_and(|name| name.as_bytes().starts_with(b"@"))
    {
        return Err("Clang source filenames cannot start with '@'".into());
    }
    let output = output.ok_or("missing --output")?;
    if !output.extension().is_some_and(|ext| ext == "xctest") {
        return Err("expected an .xctest output path".into());
    }
    Ok(Some(Options {
        source,
        output,
        defines,
    }))
}

fn build(options: Options) -> Result<(), String> {
    let output = &options.output;
    let already_exists = || format!("output already exists: {}", output.display());
    match fs::symlink_metadata(output) {
        Ok(_) => return Err(already_exists()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("inspect output {}: {error}", output.display())),
    }
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("create output parent {}: {error}", parent.display()))?;
    let stage = tempfile::Builder::new()
        .prefix(".simbox-xctest.")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .map_err(|error| format!("create staging directory: {error}"))?;
    let include = stage.path().join("XCTest");
    let bundle = stage.path().join("bundle");
    fs::create_dir(&include)
        .and_then(|()| fs::write(include.join("XCTest.h"), HEADER))
        .map_err(|error| format!("stage XCTest header: {error}"))?;
    fs::create_dir(&bundle).map_err(|error| format!("stage test bundle: {error}"))?;
    let object = stage.path().join("Tests.o");
    let executable = bundle.join("Tests");

    // Keep relative source spellings for __FILE__. Protect filenames that Clang would
    // interpret as options or response files, even after the `--` argument.
    let source = match options.source.as_os_str().as_bytes().first() {
        Some(b'@' | b'-') => Path::new(".").join(options.source),
        _ => options.source,
    };
    run_tool(
        tool("CLANG", "clang")
            .env("TMPDIR", stage.path())
            .args([
                "-target",
                "arm64-apple-ios15.0-simulator",
                "-nostdinc",
                "-std=gnu2x",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-Os",
                "-fno-objc-arc",
                "-fno-objc-exceptions",
                "-fno-stack-protector",
                "-I",
            ])
            .arg(stage.path())
            .args(options.defines)
            .args(["-c", "-o"])
            .arg(&object)
            .arg("--")
            .arg(source),
    )?;
    run_tool(
        tool("LD64_LLD", "ld64.lld")
            .env("TMPDIR", stage.path())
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
                "-o",
            ])
            .arg(executable)
            .arg(object),
    )?;
    fs::write(bundle.join("Info.plist"), INFO_PLIST)
        .map_err(|error| format!("write Info.plist: {error}"))?;
    // Publish both bundle files at once, including if another build targeted this path.
    renameat_with(CWD, &bundle, CWD, output, RenameFlags::NOREPLACE).map_err(|error| {
        if error == Errno::EXIST {
            already_exists()
        } else {
            format!("publish {}: {error}", output.display())
        }
    })
}

fn tool(environment: &str, default: &str) -> Command {
    let executable = env::var_os(environment)
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| OsString::from(default));
    Command::new(executable)
}

fn run_tool(command: &mut Command) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|error| format!("start {:?}: {error}", command.get_program()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{:?} failed with {status}", command.get_program()))
    }
}
