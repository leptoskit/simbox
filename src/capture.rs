#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) mod render;
#[cfg(target_os = "linux")]
pub(crate) mod ui;

const HELP: &str = "Capture a window from a legacy iOS app using touchHLE on Linux.

Usage: simbox capture [OPTIONS] --output <PNG> <APP>

Options:
  -o, --output <PNG>          destination file, which must not exist
      --touchhle <PATH>       touchHLE executable (default: touchHLE on PATH)
      --resources <DIR>       touchHLE resource directory (default: current directory)
      --library-path <PATHS>  override LD_LIBRARY_PATH for touchHLE
      --device <FAMILY>       iphone (default) or ipad
      --orientation <MODE>    portrait (default), landscape-left, or landscape-right
      --tap <X,Y>             tap window coordinates from the top left, repeatable
      --settle-ms <N>         wait after window discovery and each tap (default: 2000)
      --timeout <SECS>        total capture deadline (default: 30, maximum: 120)
  -h, --help                  print this help

Window sizes (portrait / landscape): iphone 320x480 / 480x320,
ipad 768x1024 / 1024x768.
";

#[cfg(target_os = "linux")]
use std::{ffi::OsString, path::PathBuf, time::Duration};

#[cfg(target_os = "linux")]
pub fn main(args: impl Iterator<Item = OsString>) -> i32 {
    match parse_args(args) {
        Ok(Some(options)) => match linux::run(options) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("simbox capture: {error}");
                1
            }
        },
        Ok(None) => {
            print!("{HELP}");
            0
        }
        Err(error) => {
            eprintln!("simbox capture: {error}\n\n{HELP}");
            2
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn main(mut args: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    if args.any(|arg| arg == "-h" || arg == "--help") {
        print!("{HELP}");
        return 0;
    }
    eprintln!("simbox capture: this command requires Linux");
    1
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
enum Device {
    IPhone,
    IPad,
}

#[cfg(target_os = "linux")]
impl Device {
    fn argument(self) -> &'static str {
        match self {
            Self::IPhone => "--device-family=iphone",
            Self::IPad => "--device-family=ipad",
        }
    }

    fn size(self, orientation: Orientation) -> (u32, u32) {
        let (width, height) = match self {
            Self::IPhone => (320, 480),
            Self::IPad => (768, 1024),
        };
        match orientation {
            Orientation::Portrait => (width, height),
            Orientation::LandscapeLeft | Orientation::LandscapeRight => (height, width),
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
enum Orientation {
    Portrait,
    LandscapeLeft,
    LandscapeRight,
}

#[cfg(target_os = "linux")]
impl Orientation {
    fn argument(self) -> Option<&'static str> {
        match self {
            Self::Portrait => None, // touchHLE uses portrait by default.
            Self::LandscapeLeft => Some("--landscape-left"),
            Self::LandscapeRight => Some("--landscape-right"),
        }
    }
}

#[cfg(target_os = "linux")]
struct Options {
    app: PathBuf,
    output: PathBuf,
    touchhle: PathBuf,
    resources: PathBuf,
    library_path: Option<OsString>,
    device: Device,
    orientation: Orientation,
    taps: Vec<(u32, u32)>,
    settle: Duration,
    timeout: Duration,
}

#[cfg(target_os = "linux")]
fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<Option<Options>, String> {
    let mut app = None;
    let mut output = None;
    let mut touchhle = PathBuf::from("touchHLE");
    let mut resources = PathBuf::from(".");
    let mut library_path = None;
    let mut device = Device::IPhone;
    let mut orientation = Orientation::Portrait;
    let mut taps = Vec::new();
    let mut settle = Duration::from_secs(2);
    let mut timeout = Duration::from_secs(30);
    let mut positional_only = false;

    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("{} requires a value", arg.to_string_lossy()))
        };
        let arg_text = if positional_only { None } else { arg.to_str() };
        match arg_text {
            Some("-h" | "--help") => return Ok(None),
            Some("--") => positional_only = true,
            Some("-o" | "--output") => output = Some(PathBuf::from(value()?)),
            Some("--touchhle") => touchhle = value()?.into(),
            Some("--resources") => resources = value()?.into(),
            Some("--library-path") => library_path = Some(value()?),
            Some("--device") => {
                device = match value()?.to_str() {
                    Some("iphone") => Device::IPhone,
                    Some("ipad") => Device::IPad,
                    _ => return Err("--device must be iphone or ipad".into()),
                };
            }
            Some("--orientation") => {
                orientation =
                    match value()?.to_str() {
                        Some("portrait") => Orientation::Portrait,
                        Some("landscape-left") => Orientation::LandscapeLeft,
                        Some("landscape-right") => Orientation::LandscapeRight,
                        _ => return Err(
                            "--orientation must be portrait, landscape-left, or landscape-right"
                                .into(),
                        ),
                    };
            }
            Some("--tap") => {
                taps.push(
                    value()?
                        .to_str()
                        .and_then(|text| text.split_once(','))
                        .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
                        .ok_or("--tap requires two nonnegative integers as X,Y")?,
                );
            }
            Some("--settle-ms") => {
                let ms = value()?.to_str().and_then(|text| text.parse().ok());
                settle =
                    Duration::from_millis(ms.ok_or("--settle-ms requires a nonnegative integer")?);
            }
            Some("--timeout") => {
                let seconds = value()?.to_str().and_then(|text| text.parse().ok());
                let seconds = seconds.filter(|n| (1..=120).contains(n));
                timeout = Duration::from_secs(
                    seconds.ok_or("--timeout must be between 1 and 120 seconds")?,
                );
            }
            Some(text) if text.starts_with('-') => return Err(format!("unknown option `{text}`")),
            _ if app.is_some() => return Err("more than one app bundle supplied".into()),
            _ => app = Some(PathBuf::from(arg)),
        }
    }

    let app = app.ok_or("missing .app bundle argument")?;
    let output = output.ok_or("missing --output <PNG>")?;
    if settle >= timeout {
        return Err("--settle-ms must be shorter than --timeout".into());
    }
    let (width, height) = device.size(orientation);
    for &(x, y) in &taps {
        if x >= width || y >= height {
            return Err(format!(
                "tap {x},{y} is outside the selected {width}x{height} window"
            ));
        }
    }
    Ok(Some(Options {
        app,
        output,
        touchhle,
        resources,
        library_path,
        device,
        orientation,
        taps,
        settle,
        timeout,
    }))
}
