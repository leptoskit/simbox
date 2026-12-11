use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use plist::Value;
use rustix::fs::{open, openat, Mode, OFlags};

pub(super) fn read(path: &Path) -> Result<Vec<u8>, String> {
    let directory = open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| format!("cannot open bundle `{}`: {error}", path.display()))?;

    let info = "Info.plist";
    let plist_path = path.join(info);
    let plist = open_regular(&directory, info)
        .map_err(|error| format!("cannot read `{}`: {error}", plist_path.display()))?;
    let plist = Value::from_reader(plist)
        .map_err(|error| format!("cannot parse `{}`: {error}", plist_path.display()))?;
    let executable = plist
        .as_dictionary()
        .and_then(|dict| dict.get("CFBundleExecutable"))
        .and_then(Value::as_string)
        .ok_or_else(|| {
            format!(
                "`{}` must contain a CFBundleExecutable string",
                plist_path.display()
            )
        })?;

    if executable.is_empty()
        || matches!(executable, "." | "..")
        || executable.contains(['/', '\\', '\0'])
    {
        return Err(format!(
            "CFBundleExecutable in `{}` must be a single file name",
            plist_path.display()
        ));
    }

    let mut bytes = Vec::new();
    open_regular(&directory, executable)
        .and_then(|mut file| file.read_to_end(&mut bytes))
        .map_err(|error| {
            format!(
                "cannot read bundle executable `{}`: {error}",
                path.join(executable).display()
            )
        })?;
    Ok(bytes)
}

fn open_regular(directory: &rustix::fd::OwnedFd, name: &str) -> io::Result<File> {
    // Open relative to the held directory so a path replacement cannot redirect
    // the lookup. Nonblocking mode also keeps a FIFO from blocking the type check.
    let fd = openat(
        directory,
        name,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY,
        Mode::empty(),
    )?;
    let file = File::from(fd);
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected a regular file",
        ));
    }
    Ok(file)
}
