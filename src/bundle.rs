use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Cursor, Read};
use std::path::Path;

use plist::stream::{Event, OwnedEvent, Reader};
use plist::Value;
use rustix::fs::{open, openat, Mode, OFlags};

const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_MANIFEST_EVENTS: usize = 4096;
const MAX_MANIFEST_DECODED_BYTES: usize = 512 * 1024;
const MAX_MANIFEST_DEPTH: usize = 32;

pub(super) fn read(path: &Path, test: bool) -> Result<Vec<u8>, String> {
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
    let executable = if test {
        let data = read_limited(plist, MAX_MANIFEST_BYTES).map_err(|e| e.to_string())?;
        let manifest = ManifestEvents::new(data)
            .read_manifest()
            .map_err(|error| format!("cannot parse `{}`: {error}", plist_path.display()))?;
        if manifest.package_type.as_deref() != Some("BNDL") {
            return Err("expected CFBundlePackageType BNDL".into());
        }
        manifest.executable
    } else {
        Value::from_reader(plist)
            .map_err(|error| format!("cannot parse `{}`: {error}", plist_path.display()))?
            .as_dictionary()
            .and_then(|dict| dict.get("CFBundleExecutable"))
            .and_then(Value::as_string)
            .map(str::to_owned)
    }
    .ok_or_else(|| {
        format!(
            "`{}` must contain a CFBundleExecutable string",
            plist_path.display()
        )
    })?;

    if executable.is_empty()
        || matches!(executable.as_str(), "." | "..")
        || executable.contains(['/', '\\', '\0'])
    {
        return Err(format!(
            "CFBundleExecutable in `{}` must be a single file name",
            plist_path.display()
        ));
    }

    open_regular(&directory, &executable)
        .and_then(|mut file| {
            if test {
                return read_limited(file, simbox::xctest::MAX_IMAGE_BYTES);
            }
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            Ok(bytes)
        })
        .map_err(|error| {
            format!(
                "cannot read bundle executable `{}`: {error}",
                path.join(executable).display()
            )
        })
}

#[derive(Default)]
struct TestManifest {
    package_type: Option<String>,
    executable: Option<String>,
}

struct ManifestEvents {
    reader: Reader<Cursor<Vec<u8>>>,
    remaining_events: usize,
    remaining_bytes: usize,
}

impl ManifestEvents {
    fn new(data: Vec<u8>) -> Self {
        Self {
            reader: Reader::new(Cursor::new(data)),
            remaining_events: MAX_MANIFEST_EVENTS,
            remaining_bytes: MAX_MANIFEST_DECODED_BYTES,
        }
    }

    fn read_manifest(&mut self) -> Result<TestManifest, String> {
        let mut manifest = TestManifest::default();
        match self.next_required()? {
            Event::StartDictionary(_) => {
                while let Some((key, value)) = self.next_entry()? {
                    let field = match key.as_ref() {
                        "CFBundlePackageType" => Some(&mut manifest.package_type),
                        "CFBundleExecutable" => Some(&mut manifest.executable),
                        _ => None,
                    };
                    match (field, value) {
                        (Some(field), Event::String(value)) => *field = Some(value.into_owned()),
                        (field, value) => {
                            // The last occurrence wins, including when its value is not a string.
                            if let Some(field) = field {
                                *field = None;
                            }
                            self.skip_value(value, 1)?;
                        }
                    }
                }
            }
            value => self.skip_value(value, 0)?,
        }
        if self.next()?.is_some() {
            return Err("unexpected value after root".into());
        }
        Ok(manifest)
    }

    fn next(&mut self) -> Result<Option<OwnedEvent>, String> {
        let Some(event) = self.reader.next().transpose().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        const EVENT_LIMIT: &str = "Info.plist exceeds traversal event limit";
        self.remaining_events = self.remaining_events.checked_sub(1).ok_or(EVENT_LIMIT)?;

        // Binary collection starts report their lengths. Every child takes at least one event,
        // and a dictionary entry includes both a key and a value.
        let (decoded_bytes, minimum_remaining_events) = match &event {
            Event::String(value) => (value.len(), 0),
            Event::Data(value) => (value.len(), 0),
            Event::StartArray(Some(len)) => (0, len.saturating_add(1)),
            Event::StartDictionary(Some(len)) => (0, len.saturating_mul(2).saturating_add(1)),
            _ => (0, 0),
        };
        if minimum_remaining_events > self.remaining_events as u64 {
            return Err(EVENT_LIMIT.into());
        }
        self.remaining_bytes = self
            .remaining_bytes
            .checked_sub(decoded_bytes)
            .ok_or("Info.plist exceeds decoded data limit")?;
        Ok(Some(event))
    }

    fn next_required(&mut self) -> Result<OwnedEvent, String> {
        self.next()?
            .ok_or_else(|| "unexpected end of Info.plist".into())
    }

    fn next_entry(&mut self) -> Result<Option<(Cow<'static, str>, OwnedEvent)>, String> {
        match self.next_required()? {
            Event::EndCollection => Ok(None),
            Event::String(key) => Ok(Some((key, self.next_required()?))),
            _ => Err("expected an Info.plist dictionary key".into()),
        }
    }

    fn skip_value(&mut self, value: OwnedEvent, parent_depth: usize) -> Result<(), String> {
        match value {
            Event::StartArray(_) | Event::StartDictionary(_)
                if parent_depth == MAX_MANIFEST_DEPTH =>
            {
                return Err("Info.plist exceeds collection nesting limit".into());
            }
            Event::StartArray(_) => loop {
                match self.next_required()? {
                    Event::EndCollection => break,
                    value => self.skip_value(value, parent_depth + 1)?,
                }
            },
            Event::StartDictionary(_) => {
                while let Some((_, value)) = self.next_entry()? {
                    self.skip_value(value, parent_depth + 1)?;
                }
            }
            Event::EndCollection => return Err("expected an Info.plist dictionary value".into()),
            _ => {}
        }
        Ok(())
    }
}

fn read_limited(file: File, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bundle member exceeds size limit",
        ));
    }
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
