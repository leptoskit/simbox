use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Permissions};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use rustix::fs::{open, renameat_with, Mode, OFlags, RenameFlags, CWD};
use simbox::Program;

const HELP: &str =
    "Render a thin ARM64 iOS Simulator executable using the optional Linux UI provider.

Usage: simbox render --profile <WxH@S> --output <NEW-DIR> [OPTIONS] <MACHO>

  --profile <WxH@S>  width and height in points, integer display scale (e.g. 393x852@3)
  --output <DIR>     create a new directory containing 000.png and trace.jsonl
  --tap <X,Y>        tap at framebuffer pixels from the top left, in order (up to 16)
                     each tap adds the next numbered PNG, starting at 001.png
  --provider <EXE>   provider executable (default: simbox-arm64-ui on PATH)
  -h, --help         print this help

Build the optional provider from providers/arm64-ui. See docs/arm64-ui.md.
";

#[derive(Clone, Copy)]
pub(crate) struct Profile {
    width: u32,
    height: u32,
    scale: u32,
}

impl Profile {
    pub(crate) fn parse(value: &OsStr) -> Result<Self, String> {
        let fields = value.to_str().and_then(|text| {
            let (width, rest) = text.split_once('x')?;
            let (height, scale) = rest.split_once('@')?;
            Some(Self {
                width: width.parse().ok()?,
                height: height.parse().ok()?,
                scale: scale.parse().ok()?,
            })
        });
        const USAGE: &str = "expected --profile WxH@S (1..2048 points per axis, scale 1..4, at most 8388608 pixels)";
        fields
            .filter(|p| {
                (1..=2048).contains(&p.width)
                    && (1..=2048).contains(&p.height)
                    && (1..=4).contains(&p.scale)
                    && p.width * p.height * p.scale * p.scale <= 8 * 1024 * 1024
            })
            .ok_or_else(|| USAGE.into())
    }

    pub(super) fn arguments(self) -> [String; 3] {
        [self.width, self.height, self.scale].map(|v| v.to_string())
    }

    fn pixels(self) -> (u32, u32) {
        (self.width * self.scale, self.height * self.scale)
    }
}

struct Options {
    guest: PathBuf,
    output: PathBuf,
    profile: Profile,
    taps: Vec<(u32, u32)>,
    provider: PathBuf,
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Option<Options>, String> {
    let mut guest = None;
    let mut output = None;
    let mut profile = None;
    let mut provider = None;
    let mut taps = Vec::new();
    let mut positional = false;
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("{arg:?} requires a value"))
        };
        match if positional { None } else { arg.to_str() } {
            Some("-h" | "--help") => return Ok(None),
            Some("--") => positional = true,
            Some("--output") if output.is_none() => output = Some(PathBuf::from(value()?)),
            Some("--profile") if profile.is_none() => profile = Some(Profile::parse(&value()?)?),
            Some("--provider") if provider.is_none() => provider = Some(PathBuf::from(value()?)),
            Some("--tap") => {
                if taps.len() == 16 {
                    return Err("at most 16 taps are supported".into());
                }
                taps.push(
                    value()?
                        .to_str()
                        .and_then(|s| s.split_once(','))
                        .and_then(|(x, y)| Some((x.parse::<u32>().ok()?, y.parse::<u32>().ok()?)))
                        .ok_or("expected two nonnegative framebuffer coordinates as X,Y")?,
                );
            }
            Some(flag) if flag.starts_with('-') => {
                return Err(format!("unknown or repeated option {flag}"))
            }
            _ if guest.is_some() => return Err("expected one guest executable".into()),
            _ => guest = Some(PathBuf::from(arg)),
        }
    }
    let profile = profile.ok_or("missing --profile")?;
    let (width, height) = profile.pixels();
    for &(x, y) in &taps {
        if x >= width || y >= height {
            return Err(format!("tap {x},{y} outside {width}x{height} framebuffer"));
        }
    }
    Ok(Some(Options {
        guest: guest.ok_or("missing guest executable")?,
        output: output.ok_or("missing --output")?,
        profile,
        taps,
        provider: provider.unwrap_or_else(|| "simbox-arm64-ui".into()),
    }))
}

// Pass the exact bytes checked by Simbox to the separate process, even if
// another build replaces the executable while a capture is in progress.
pub(super) fn guest_bytes(path: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    const MAX_IMAGE: u64 = 4 * 1024 * 1024;
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY,
        Mode::empty(),
    )
    .map_err(|error| format!("cannot open guest {}: {error}", path.display()))?;
    let input = File::from(fd);
    if !input.metadata()?.is_file() {
        return Err("guest must be a regular file".into());
    }
    let mut bytes = Vec::new();
    input.take(MAX_IMAGE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_IMAGE {
        return Err("guest exceeds the 4 MiB image limit".into());
    }
    Program::load(&bytes)?.require_ios_simulator()?;
    Ok(bytes)
}

fn guest_input(path: &Path) -> Result<File, Box<dyn Error>> {
    let bytes = guest_bytes(path)?;
    let mut copy = tempfile::tempfile()?;
    copy.write_all(&bytes)?;
    copy.rewind()?;
    Ok(copy)
}

pub(super) fn provider_command(program: &Path) -> Result<Command, Box<dyn Error>> {
    let mut command = if program.components().count() > 1 {
        Command::new(program.canonicalize()?)
    } else {
        Command::new(program)
    };
    // Both provider modes change into a private directory before exec.
    if let Some(path) = env::var_os("PATH") {
        if env::split_paths(&path).any(|dir| dir.is_relative()) {
            let cwd = env::current_dir()?;
            command.env(
                "PATH",
                env::join_paths(env::split_paths(&path).map(|dir| cwd.join(dir)))?,
            );
        }
    }
    Ok(command)
}

fn render(options: Options) -> Result<(), Box<dyn Error>> {
    match fs::symlink_metadata(&options.output) {
        Ok(_) => return Err(format!("output already exists: {}", options.output.display()).into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let input = guest_input(&options.guest)?;
    let parent = options
        .output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stage = tempfile::Builder::new()
        .prefix(".simbox-render.")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    let frames = stage.path().join("frames");
    fs::DirBuilder::new().mode(0o700).create(&frames)?;
    let trace = File::create(frames.join("trace.jsonl"))?;
    let profile = options.profile;
    let mut command = provider_command(&options.provider)?;
    command
        .current_dir(&frames)
        .stdin(input)
        .stdout(trace)
        .args(profile.arguments());
    for &(x, y) in &options.taps {
        command.arg(x.to_string()).arg(y.to_string());
    }
    super::linux::run_provider(&mut command)?;
    for index in 0..=options.taps.len() {
        let name = format!("{index:03}.png");
        let fd = open(
            frames.join(&name),
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(|error| format!("open {name}: {error}"))?;
        let png = File::from(fd);
        if !png.metadata()?.is_file() {
            return Err(format!("{name} must be a regular file").into());
        }
        super::linux::verify_png(&png, profile.pixels())?;
    }
    renameat_with(CWD, frames, CWD, &options.output, RenameFlags::NOREPLACE)
        .map_err(|error| format!("publish {}: {error}", options.output.display()))?;
    println!(
        "Captured {} frame(s) in {}",
        options.taps.len() + 1,
        options.output.display()
    );
    Ok(())
}

pub(crate) fn main(args: impl Iterator<Item = OsString>) -> i32 {
    match parse(args) {
        Ok(Some(options)) => match render(options) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("simbox render: {error}");
                1
            }
        },
        Ok(None) => {
            print!("{HELP}");
            0
        }
        Err(error) => {
            eprintln!("simbox render: {error}\n\n{HELP}");
            2
        }
    }
}
