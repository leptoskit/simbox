use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::{
    ffi::OsStrExt,
    fs::{symlink, FileExt, PermissionsExt},
    process::CommandExt,
};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{kill_process_group, waitid, Pid, Signal, WaitId, WaitIdOptions};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use tempfile::{tempfile, NamedTempFile};

use super::Options;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const POLL: Duration = Duration::from_millis(25);
const LOG_TAIL_BYTES: u64 = 8192;

pub(super) fn run(options: Options) -> Result<()> {
    let app = directory(&options.app, "app bundle")?;
    if app.extension() != Some(OsStr::new("app")) || !app.join("Info.plist").is_file() {
        return Err(format!(
            "`{}` must be a .app directory containing Info.plist",
            app.display()
        )
        .into());
    }
    if app.to_str().is_none() {
        return Err("touchHLE requires a UTF-8 app bundle path".into());
    }
    let output_parent = options
        .output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let output_name = options
        .output
        .file_name()
        .ok_or("--output must name a file")?;
    let output_parent = directory(output_parent, "output directory")?;
    let output = output_parent.join(output_name);
    match fs::symlink_metadata(&output) {
        Ok(_) => return Err(format!("output already exists: `{}`", output.display()).into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }

    let resources = directory(&options.resources, "touchHLE resource directory")?;
    let touchhle = if options.touchhle.as_os_str().as_bytes().contains(&b'/') {
        env::current_dir()?.join(&options.touchhle)
    } else {
        options.touchhle.clone()
    };
    let budget = Budget::new(options.timeout)?;
    let png = NamedTempFile::new_in(&output_parent)
        .map_err(|error| format!("cannot stage PNG in `{}`: {error}", output_parent.display()))?;
    let work = tempfile::Builder::new()
        .prefix("simbox-capture-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let work_dir = work.path().canonicalize()?;
    stage_resources(&resources, &work_dir)?;

    let auth = work_dir.join("Xauthority");
    write_xauthority(&auth)?;
    let response = tempfile()?;
    let server_log = tempfile()?;
    let screen = "1024x1100x24";
    let mut xserver = Process::spawn(
        Command::new("Xvfb")
            .stdin(Stdio::null())
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                screen,
                "-nolisten",
                "tcp",
                "-auth",
            ])
            .arg(&auth)
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .stdout(response.try_clone()?)
            .stderr(server_log.try_clone()?),
        "Xvfb",
    )?;
    let display = display_number(&mut xserver, &response, &budget)
        .map_err(|error| with_log(error, "Xvfb", &server_log))?;

    let mut session = Session {
        display,
        auth,
        budget,
        xserver,
    };
    let runtime_log = tempfile()?;
    let mut command = session.command(&touchhle);
    command
        .current_dir(&work_dir)
        .env("SDL_VIDEODRIVER", "x11")
        .env("SDL_VIDEO_X11_FORCE_EGL", "1")
        .env("LIBGL_ALWAYS_SOFTWARE", "1")
        .env("ALSOFT_DRIVERS", "null")
        .arg(app)
        .arg(options.device.argument())
        .args(options.orientation.argument())
        .args(["--scale-hack=1", "--gles1=gles1_on_gl2"])
        .stdout(runtime_log.try_clone()?)
        .stderr(runtime_log.try_clone()?);
    if let Some(library_path) = &options.library_path {
        command.env("LD_LIBRARY_PATH", library_path);
    }
    let mut runtime = Process::spawn(&mut command, "touchHLE")?;
    let capture = session.capture(&mut runtime, &options, png.as_file());
    capture.map_err(|error| {
        with_log(
            with_log(error, "Xvfb", &server_log),
            "touchHLE",
            &runtime_log,
        )
    })?;

    // Publish only a complete image, atomically and without replacing any file.
    fs::hard_link(png.path(), &output)
        .map_err(|error| format!("cannot publish PNG `{}`: {error}", output.display()))?;
    println!("Captured {}", output.display());
    Ok(())
}

fn directory(path: &Path, kind: &str) -> Result<PathBuf> {
    let absolute = path
        .canonicalize()
        .map_err(|error| format!("cannot open {kind} `{}`: {error}", path.display()))?;
    if !absolute.is_dir() {
        return Err(format!("{} is not a directory: `{}`", kind, path.display()).into());
    }
    Ok(absolute)
}

fn stage_resources(resources: &Path, work: &Path) -> Result<()> {
    for name in [
        "touchHLE_default_options.txt",
        "touchHLE_fonts",
        "touchHLE_dylibs",
    ] {
        let source = resources.join(name);
        match fs::metadata(&source) {
            Ok(_) => symlink(source, work.join(name))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn write_xauthority(path: &Path) -> Result<()> {
    let mut cookie = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut cookie)?;
    let mut file = File::create(path)?;
    // FamilyWild and empty address/display fields allow Xvfb to pick a display.
    file.write_all(&[0xff, 0xff, 0, 0, 0, 0, 0, 18])?;
    file.write_all(b"MIT-MAGIC-COOKIE-1")?;
    file.write_all(&[0, 16])?;
    file.write_all(&cookie)?;
    Ok(())
}

fn display_number(server: &mut Process, response: &File, budget: &Budget) -> Result<String> {
    loop {
        budget.check("starting Xvfb")?;
        server.check_running()?;
        let reply = read_tail(response)?;
        if let Some(number) = reply.strip_suffix('\n') {
            return Ok(format!(":{}", number.parse::<u16>()?));
        }
        thread::sleep(POLL);
    }
}

#[derive(Clone)]
pub(super) struct Budget {
    deadline: Instant,
    interrupted: Arc<AtomicBool>,
}

impl Budget {
    pub(super) fn new(timeout: Duration) -> Result<Self> {
        let interrupted = Arc::new(AtomicBool::new(false));
        for signal in [SIGINT, SIGTERM, SIGHUP] {
            signal_hook::flag::register(signal, Arc::clone(&interrupted))?;
        }
        Ok(Self {
            deadline: Instant::now() + timeout,
            interrupted,
        })
    }

    pub(super) fn check(&self, stage: &str) -> Result<()> {
        if self.interrupted.load(Ordering::Relaxed) {
            return Err(format!("interrupted while {stage}").into());
        }
        if Instant::now() >= self.deadline {
            return Err(format!("timed out while {stage}").into());
        }
        Ok(())
    }
}

pub(super) struct Process {
    child: Child,
    name: &'static str,
    group: Option<Pid>,
}

impl Process {
    pub(super) fn spawn(command: &mut Command, name: &'static str) -> Result<Self> {
        let child = command
            .process_group(0)
            .spawn()
            .map_err(|error| format!("cannot start {name}: {error}"))?;
        let group = Pid::from_raw(child.id() as i32);
        Ok(Self { child, name, group })
    }

    pub(super) fn status(&mut self) -> Result<Option<ExitStatus>> {
        if let Some(group) = self.group {
            // Check before reaping so the process group ID cannot be reused before cleanup.
            let options = WaitIdOptions::NOHANG | WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
            if waitid(WaitId::Pid(group), options)?.is_none() {
                return Ok(None);
            }
            self.stop_group(Signal::KILL);
            self.group = None;
        }
        Ok(Some(self.child.wait()?))
    }

    fn check_running(&mut self) -> Result<()> {
        if let Some(status) = self.status()? {
            return Err(format!("{} exited before capture completed ({status})", self.name).into());
        }
        Ok(())
    }

    fn stop_group(&self, signal: Signal) {
        if let Some(group) = self.group {
            let _ = kill_process_group(group, signal);
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.group.is_none() {
            return;
        }
        // Give Xvfb time to remove its socket and lockfile on termination.
        self.stop_group(Signal::TERM);
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if !matches!(self.status(), Ok(None)) {
                break;
            }
            thread::sleep(POLL);
        }
        self.stop_group(Signal::KILL);
        let _ = self.child.wait();
    }
}

struct Session {
    display: String,
    auth: PathBuf,
    budget: Budget,
    xserver: Process,
}

impl Session {
    fn command(&self, tool: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(tool);
        command
            .stdin(Stdio::null())
            .env("DISPLAY", &self.display)
            .env("XAUTHORITY", &self.auth)
            .env("LC_ALL", "C");
        command
    }

    fn check(&mut self, runtime: &mut Process, stage: &str) -> Result<()> {
        runtime.check_running()?;
        self.xserver.check_running()?;
        self.budget.check(stage)
    }

    fn run_tool(
        &mut self,
        runtime: &mut Process,
        command: &mut Command,
        name: &'static str,
        stage: &str,
    ) -> Result<ExitStatus> {
        self.check(runtime, stage)?;
        let mut tool = Process::spawn(command, name)?;
        loop {
            self.check(runtime, stage)?;
            if let Some(status) = tool.status()? {
                return Ok(status);
            }
            thread::sleep(POLL);
        }
    }

    fn xdotool(
        &mut self,
        runtime: &mut Process,
        arguments: &[&str],
        stage: &str,
    ) -> Result<(ExitStatus, String)> {
        let stdout = tempfile()?;
        let stderr = tempfile()?;
        let status = self.run_tool(
            runtime,
            self.command("xdotool")
                .args(arguments)
                .stdout(stdout.try_clone()?)
                .stderr(stderr.try_clone()?),
            "xdotool",
            stage,
        )?;
        let errors = read_tail(&stderr)?;
        if !status.success() && (status.code() != Some(1) || !errors.trim().is_empty()) {
            return Err(
                format!("xdotool failed while {stage} ({status}): {}", errors.trim()).into(),
            );
        }
        Ok((status, read_tail(&stdout)?))
    }

    fn window(&mut self, runtime: &mut Process, size: (u32, u32)) -> Result<String> {
        let stage = format!("finding a visible {}x{} touchHLE window", size.0, size.1);
        let pid = runtime.child.id().to_string();
        loop {
            let (_, windows) = self.xdotool(
                runtime,
                &["search", "--onlyvisible", "--pid", &pid, "--maxdepth", "1"],
                &stage,
            )?;
            let mut matching = None;
            for window in windows.lines() {
                if !self.has_size(runtime, window, size, &stage)? {
                    continue;
                }
                if matching.replace(window).is_some() {
                    return Err(format!(
                        "touchHLE opened multiple visible {}x{} windows",
                        size.0, size.1
                    )
                    .into());
                }
            }
            if let Some(window) = matching {
                return Ok(window.to_string());
            }
            thread::sleep(POLL);
        }
    }

    fn has_size(
        &mut self,
        runtime: &mut Process,
        window: &str,
        size: (u32, u32),
        stage: &str,
    ) -> Result<bool> {
        let (_, info) = self.xdotool(runtime, &["getwindowgeometry", "--shell", window], stage)?;
        let dimension = |key| {
            info.lines()
                .find_map(|line| line.strip_prefix(key)?.parse::<u32>().ok())
        };
        Ok(dimension("WIDTH=") == Some(size.0) && dimension("HEIGHT=") == Some(size.1))
    }

    fn settle(&mut self, runtime: &mut Process, duration: Duration) -> Result<()> {
        let until = Instant::now() + duration;
        loop {
            self.check(runtime, "waiting for the app to render")?;
            let remaining = until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            thread::sleep(remaining.min(POLL));
        }
    }

    fn capture(&mut self, runtime: &mut Process, options: &Options, png: &File) -> Result<()> {
        let size = options.device.size(options.orientation);
        let window = self.window(runtime, size)?;
        self.settle(runtime, options.settle)?;
        for (x, y) in &options.taps {
            let stage = "sending a tap";
            if !self.has_size(runtime, &window, size, stage)? {
                return Err("touchHLE window geometry changed before a tap".into());
            }
            let (status, _) = self.xdotool(
                runtime,
                &[
                    "mousemove",
                    "--window",
                    &window,
                    &x.to_string(),
                    &y.to_string(),
                    "mousedown",
                    "1",
                    "sleep",
                    "0.14",
                    "mouseup",
                    "1",
                ],
                stage,
            )?;
            if !status.success() {
                return Err("xdotool failed to send a tap".into());
            }
            self.settle(runtime, options.settle)?;
        }

        let stage = "reading the touchHLE window";
        if !self.has_size(runtime, &window, size, stage)? {
            return Err("touchHLE window geometry changed before capture".into());
        }
        let log = tempfile()?;
        let status = self.run_tool(
            runtime,
            self.command("import")
                .args(["-window", &window, "png:-"])
                .stdout(png.try_clone()?)
                .stderr(log.try_clone()?),
            "import (ImageMagick)",
            stage,
        )?;
        if !status.success() {
            return Err(with_log(
                format!("ImageMagick import failed ({status})").into(),
                "ImageMagick",
                &log,
            ));
        }
        verify_png(png, size)?;
        self.check(runtime, stage)
    }
}

pub(super) fn verify_png(mut png: &File, size: (u32, u32)) -> Result<()> {
    png.seek(SeekFrom::Start(0))?;
    let mut header = [0; 24];
    png.read_exact(&mut header)
        .map_err(|error| format!("cannot read captured PNG header: {error}"))?;
    if &header[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"
        || header[16..20] != size.0.to_be_bytes()
        || header[20..24] != size.1.to_be_bytes()
    {
        return Err(format!("capture did not produce a {}x{} PNG", size.0, size.1).into());
    }
    png.seek(SeekFrom::End(-12))?;
    let mut end = [0; 12];
    png.read_exact(&mut end)?;
    if &end != b"\0\0\0\0IEND\xae\x42\x60\x82" {
        return Err("captured PNG is incomplete".into());
    }
    Ok(())
}

/// Supervise the headless renderer with the same deadline and group cleanup as window capture.
pub(super) fn run_provider(command: &mut Command) -> Result<()> {
    let budget = Budget::new(Duration::from_secs(30))?;
    let mut process = Process::spawn(command, "ARM64 UI provider")?;
    loop {
        budget.check("rendering guest UI")?;
        if let Some(status) = process.status()? {
            if !status.success() {
                return Err(format!("ARM64 UI provider exited with {status}").into());
            }
            return Ok(());
        }
        thread::sleep(POLL);
    }
}

fn read_tail(file: &File) -> io::Result<String> {
    let len = file.metadata()?.len();
    let count = len.min(LOG_TAIL_BYTES);
    let mut bytes = vec![0; count as usize];
    file.read_exact_at(&mut bytes, len - count)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn with_log(error: Box<dyn Error>, tool: &str, log: &File) -> Box<dyn Error> {
    match read_tail(log) {
        Ok(tail) if !tail.trim().is_empty() => {
            format!("{error}\n{tool} output:\n{}", tail.trim()).into()
        }
        _ => error,
    }
}
