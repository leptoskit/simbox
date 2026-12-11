//! Connect the XCTest guest's synchronous calls to a private native window.
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt::Display;
use std::fs::Permissions;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Stdio;
use std::thread;
use std::time::Duration;

use simbox::xctest::{Application, Window};

use super::linux::{Budget, Process};
use super::render::{guest_bytes, provider_command, Profile};

pub(crate) struct NativeApp {
    bytes: Vec<u8>,
    profile: Profile,
    budget: Budget,
}

impl NativeApp {
    pub fn new(path: &Path, profile: Profile) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            bytes: guest_bytes(path)?,
            profile,
            budget: Budget::new(Duration::from_secs(30))?,
        })
    }

    fn start(&self) -> Result<Session, Box<dyn Error>> {
        self.budget.check("launching UI test app")?;
        let scratch = tempfile::Builder::new()
            .prefix(".simbox-ui.")
            .permissions(Permissions::from_mode(0o700))
            .tempdir()?;
        let (socket, child_socket) = UnixStream::pair()?;
        socket.set_nonblocking(true)?;
        // A bounded kernel buffer holds native diagnostics until an error.
        // A noisy provider is subject to the same absolute deadline.
        let (diagnostics, child_stderr) = UnixStream::pair()?;
        diagnostics.set_nonblocking(true)?;
        let process = Process::spawn(
            provider_command(Path::new("simbox-arm64-ui"))?
                .arg("--session")
                .args(self.profile.arguments())
                .arg(self.bytes.len().to_string())
                .stdin(Stdio::from(OwnedFd::from(child_socket)))
                .stdout(Stdio::null())
                .stderr(Stdio::from(OwnedFd::from(child_stderr)))
                .current_dir(scratch.path()),
            "ARM64 UI provider",
        )?;
        let mut session = Session {
            process,
            socket,
            diagnostics,
            budget: self.budget.clone(),
            buttons: Vec::new(),
            taps: 0,
            _scratch: scratch,
        };
        if let Err(error) = session.send(&self.bytes).and_then(|()| session.snapshot()) {
            return Err(session.error(error).into());
        }
        Ok(session)
    }
}

impl Application for NativeApp {
    fn launch(&self) -> Result<Box<dyn Window>, String> {
        self.start()
            .map(|session| Box::new(session) as Box<dyn Window>)
            .map_err(|e| e.to_string())
    }
}

struct Session {
    // Reap the group before removing its working directory, including on error.
    process: Process,
    socket: UnixStream,
    diagnostics: UnixStream,
    budget: Budget,
    buttons: Vec<(u64, String)>,
    taps: u8,
    _scratch: tempfile::TempDir,
}

impl Session {
    fn error(&self, error: impl Display) -> String {
        let mut bytes = [0; 1024];
        match (&self.diagnostics).read(&mut bytes) {
            Ok(n) if n > 0 => format!(
                "{error}: {}",
                String::from_utf8_lossy(&bytes[..n]).trim_end()
            ),
            _ => error.to_string(),
        }
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), Box<dyn Error>> {
        transfer(&self.budget, &mut self.process, bytes.len(), |pos| {
            self.socket.write(&bytes[pos..])
        })
    }

    fn receive(&mut self, bytes: &mut [u8]) -> Result<(), Box<dyn Error>> {
        transfer(&self.budget, &mut self.process, bytes.len(), |pos| {
            self.socket.read(&mut bytes[pos..])
        })
    }

    fn snapshot(&mut self) -> Result<(), Box<dyn Error>> {
        self.buttons.clear();
        let mut ids = BTreeSet::new();
        loop {
            let mut raw = [0; 8];
            self.receive(&mut raw)?;
            let id = u64::from_le_bytes(raw);
            if id == 0 {
                return Ok(());
            }
            if ids.len() >= 192 || !ids.insert(id) {
                return Err("invalid or excessive UI button records".into());
            }
            let mut size = [0];
            self.receive(&mut size)?;
            if size[0] >= 160 {
                return Err("oversized button label".into());
            }
            let mut label = vec![0; size[0] as usize];
            self.receive(&mut label)?;
            if !label.is_ascii() || label.contains(&0) {
                return Err("invalid button label".into());
            }
            self.buttons.push((id, String::from_utf8(label)?));
        }
    }
}

// Check the absolute deadline even if the peer sends only one byte at a time.
fn transfer(
    budget: &Budget,
    process: &mut Process,
    len: usize,
    mut operation: impl FnMut(usize) -> io::Result<usize>,
) -> Result<(), Box<dyn Error>> {
    let mut pos = 0;
    while pos < len {
        budget.check("exchanging UI provider data")?;
        match operation(pos) {
            Ok(0) => return Err("UI provider closed the session prematurely".into()),
            Ok(n) => pos += n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if let Some(status) = process.status()? {
                    return Err(format!("UI provider exited during session with {status}").into());
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

impl Window for Session {
    fn buttons(&self) -> &[(u64, String)] {
        &self.buttons
    }

    fn tap(&mut self, id: u64) -> Result<(), String> {
        if self.taps == 16 {
            return Err("UI test tap limit (16)".into());
        }
        self.taps += 1;
        self.send(&id.to_le_bytes())
            .and_then(|()| self.snapshot())
            .map_err(|e| self.error(e))
    }

    fn finish(mut self: Box<Self>) -> Result<(), String> {
        self.socket
            .shutdown(Shutdown::Write)
            .map_err(|e| self.error(e))?;
        loop {
            self.budget
                .check("finishing UI provider")
                .map_err(|e| self.error(e))?;
            if let Some(status) = self.process.status().map_err(|e| e.to_string())? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(self.error(format!("UI provider exited with {status}")))
                };
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}
