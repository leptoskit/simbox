use std::fmt;
use std::ops::Range;

use crate::interpreter::{STACK_BASE, STACK_END};
use crate::Error;

const MACH_HEADER_SIZE: usize = 32;
const MH_MAGIC_64: u32 = 0xfeed_facf;
const CPU_TYPE_ARM64: u32 = 0x0100_000c;
const MH_EXECUTE: u32 = 2;
const LC_SEGMENT_64: u32 = 0x19;
const LC_VERSION_MIN_MACOSX: u32 = 0x24;
const LC_VERSION_MIN_IPHONEOS: u32 = 0x25;
const LC_VERSION_MIN_TVOS: u32 = 0x2f;
const LC_VERSION_MIN_WATCHOS: u32 = 0x30;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_MAIN: u32 = 0x8000_0028;
const PLATFORM_IOS_SIMULATOR: u32 = 7;
const ENTRY_COMMAND_SIZE: usize = 24;
const SEGMENT_COMMAND_SIZE: usize = 72;
const SECTION_SIZE: usize = 80;
const VM_PROT_READ: u32 = 0x1;
const VM_PROT_EXECUTE: u32 = 0x4;
const SG_HIGHVM: u32 = 0x1;
const SECTION_TYPE: u32 = 0xff;
const S_REGULAR: u32 = 0;
const S_SYMBOL_STUBS: u32 = 0x8;
const S_ATTR_PURE_INSTRUCTIONS: u32 = 0x8000_0000;
const S_ATTR_SOME_INSTRUCTIONS: u32 = 0x0000_0400;

struct Segment {
    name: String,
    vm_range: Range<u64>,
    mapped_file_range: Range<usize>,
    readable: bool,
    executable: bool,
    instruction_sections: Option<Vec<Section>>,
}

struct Section {
    name: String,
    file_range: Range<usize>,
}

/// Why a Mach-O executable cannot be identified as an iOS Simulator build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimulatorTargetError {
    /// The image has no platform load command.
    MissingPlatform,
    /// A platform load command has an invalid size.
    MalformedPlatform,
    /// A load command declares a different Mach-O platform.
    UnsupportedPlatform(u32),
}

impl fmt::Display for SimulatorTargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPlatform => {
                f.write_str("iOS Simulator app bundles require an LC_BUILD_VERSION platform")
            }
            Self::MalformedPlatform => f.write_str("malformed Mach-O platform load command"),
            Self::UnsupportedPlatform(platform) => {
                let name = match platform {
                    1 => "macOS",
                    2 => "iOS device",
                    3 => "tvOS device",
                    4 => "watchOS device",
                    5 => "bridgeOS",
                    6 => "Mac Catalyst",
                    8 => "tvOS Simulator",
                    9 => "watchOS Simulator",
                    10 => "DriverKit",
                    11 => "visionOS device",
                    12 => "visionOS Simulator",
                    _ => "unknown",
                };
                write!(
                    f,
                    "unsupported Mach-O platform {name} ({platform}) for an iOS Simulator bundle"
                )
            }
        }
    }
}

impl std::error::Error for SimulatorTargetError {}

/// A validated, thin, little-endian arm64 Mach-O executable.
///
/// Loading resolves `LC_MAIN` to a file offset inside an executable segment
/// and narrows the executable text to the containing instruction section when
/// section metadata is available. The image bytes are borrowed and never
/// mapped or executed by the host.
pub struct Program<'a> {
    bytes: &'a [u8],
    segments: Vec<Segment>,
    entry_offset: usize,
    text_start: usize,
    text_address: u64,
    text_end: usize,
    segment_name: String,
    section_name: Option<String>,
    simulator_target: Result<(), SimulatorTargetError>,
}

impl<'a> Program<'a> {
    /// Parses and validates an in-memory Mach-O executable.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] for unsupported containers, CPU types, or file
    /// types, malformed or truncated load commands, missing `LC_MAIN`, invalid
    /// entry offsets, and unusable instruction sections.
    pub fn load(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.is_empty() {
            return Err(Error::EmptyInput);
        }
        if bytes.len() < 4 {
            return Err(Error::TruncatedHeader {
                needed: 4,
                available: bytes.len(),
            });
        }

        let magic = read_u32(bytes, 0);
        match magic {
            MH_MAGIC_64 => {}
            0xfeed_face => {
                return Err(unsupported_container(
                    magic,
                    "32-bit little-endian Mach-O is not supported",
                ));
            }
            0xcefa_edfe => {
                return Err(unsupported_container(
                    magic,
                    "32-bit big-endian Mach-O is not supported",
                ));
            }
            0xcffa_edfe => {
                return Err(unsupported_container(
                    magic,
                    "64-bit big-endian Mach-O is not supported",
                ));
            }
            0xcafe_babe | 0xbeba_feca | 0xcafe_babf | 0xbfba_feca => {
                return Err(unsupported_container(
                    magic,
                    "fat/universal Mach-O is not supported",
                ));
            }
            _ => return Err(unsupported_container(magic, "not a Mach-O image")),
        }

        if bytes.len() < MACH_HEADER_SIZE {
            return Err(Error::TruncatedHeader {
                needed: MACH_HEADER_SIZE,
                available: bytes.len(),
            });
        }

        let cputype = read_u32(bytes, 4);
        let filetype = read_u32(bytes, 12);
        let ncmds = read_u32(bytes, 16);
        let sizeofcmds = read_u32(bytes, 20) as usize;

        if cputype != CPU_TYPE_ARM64 {
            return Err(Error::UnsupportedCpuType { cputype });
        }
        if filetype != MH_EXECUTE {
            return Err(Error::UnsupportedFileType { filetype });
        }

        let commands_end = match MACH_HEADER_SIZE.checked_add(sizeofcmds) {
            Some(end) if end <= bytes.len() => end,
            _ => {
                return Err(Error::TruncatedLoadCommands {
                    declared_end: MACH_HEADER_SIZE.saturating_add(sizeofcmds) as u64,
                    file_len: bytes.len() as u64,
                });
            }
        };

        let mut segments = Vec::new();
        let mut entry = None;
        let mut simulator_target = None;
        let mut offset = MACH_HEADER_SIZE;

        for index in 0..ncmds {
            match offset.checked_add(8) {
                Some(end) if end <= commands_end => {}
                _ => {
                    return Err(Error::InvalidLoadCommand {
                        index,
                        offset: offset as u64,
                        reason: "truncated command header",
                    });
                }
            }

            let cmd = read_u32(bytes, offset);
            let cmdsize = read_u32(bytes, offset + 4) as usize;

            if cmdsize < 8 {
                return Err(Error::InvalidLoadCommand {
                    index,
                    offset: offset as u64,
                    reason: "cmdsize is smaller than 8",
                });
            }
            if cmdsize % 8 != 0 {
                return Err(Error::InvalidLoadCommand {
                    index,
                    offset: offset as u64,
                    reason: "cmdsize is not a multiple of 8",
                });
            }

            let end = match offset.checked_add(cmdsize) {
                Some(end) if end <= commands_end => end,
                _ => {
                    return Err(Error::InvalidLoadCommand {
                        index,
                        offset: offset as u64,
                        reason: "command extends beyond sizeofcmds",
                    });
                }
            };

            match cmd {
                LC_SEGMENT_64 => segments.push(parse_segment(bytes, offset, cmdsize, index)?),
                LC_MAIN => {
                    if cmdsize != ENTRY_COMMAND_SIZE {
                        return Err(Error::InvalidLoadCommand {
                            index,
                            offset: offset as u64,
                            reason: "LC_MAIN cmdsize must be 24 bytes",
                        });
                    }
                    if entry.is_some() {
                        return Err(Error::DuplicateLoadCommand("LC_MAIN"));
                    }
                    entry = Some(read_u64(bytes, offset + 8));
                }
                _ => {
                    if let Some(target) = check_platform(cmd, &bytes[offset..end]) {
                        simulator_target = Some(simulator_target.unwrap_or(Ok(())).and(target));
                    }
                }
            }

            offset = end;
        }

        if offset != commands_end {
            return Err(Error::InvalidLoadCommand {
                index: ncmds,
                offset: offset as u64,
                reason: "load command sizes do not match sizeofcmds",
            });
        }

        let entry = entry.ok_or(Error::MissingLoadCommand("LC_MAIN"))?;
        segments.retain(|segment| !segment.vm_range.is_empty());
        segments.sort_unstable_by_key(|segment| segment.vm_range.start);
        for pair in segments.windows(2) {
            if pair[0].vm_range.end > pair[1].vm_range.start {
                return Err(Error::SegmentOverlap {
                    first: pair[0].name.clone(),
                    second: pair[1].name.clone(),
                });
            }
        }
        if segments
            .iter()
            .any(|segment| segment.vm_range.start < STACK_END && segment.vm_range.end > STACK_BASE)
        {
            return Err(Error::StackOverlap);
        }

        // LC_MAIN is relative to the loaded header at file offset zero.
        let mut headers = segments.iter().filter(|segment| {
            segment.name != "__PAGEZERO"
                && segment.mapped_file_range.start == 0
                && segment.mapped_file_range.end >= commands_end
        });
        let header_segment = headers.next().ok_or(Error::EntryNotExecutable { entry })?;
        if headers.next().is_some() {
            return Err(Error::AmbiguousHeaderMapping);
        }
        let entry_address = header_segment
            .vm_range
            .start
            .checked_add(entry)
            .ok_or(Error::EntryNotExecutable { entry })?;

        let segment = segments
            .iter()
            .find(|segment| {
                segment.executable
                    && segment.name != "__PAGEZERO"
                    && segment.vm_range.contains(&entry_address)
            })
            .ok_or(Error::EntryNotExecutable { entry })?;
        let displacement = entry_address - segment.vm_range.start;
        let entry_fileoff = (segment.mapped_file_range.start as u64)
            .checked_add(displacement)
            .ok_or(Error::EntryNotExecutable { entry })?;
        let file_len = bytes.len() as u64;
        if entry_fileoff >= file_len {
            return Err(Error::EntryOutOfBounds {
                entry: entry_fileoff,
                file_len,
            });
        }
        let entry_offset = entry_fileoff as usize;
        if !segment.mapped_file_range.contains(&entry_offset) {
            return Err(Error::EntryNotExecutable { entry });
        }
        if entry_address % 4 != 0 {
            return Err(Error::UnalignedEntry { entry });
        }

        let (text, section_name) = match &segment.instruction_sections {
            Some(sections) => {
                let section = sections
                    .iter()
                    .find(|section| section.file_range.contains(&entry_offset))
                    .ok_or(Error::EntryOutsideInstructions {
                        entry: entry_fileoff,
                    })?;
                (section.file_range.clone(), Some(section.name.clone()))
            }
            None => (segment.mapped_file_range.clone(), None),
        };

        let text_end = text.end;
        if text_end - entry_offset < 4 {
            return Err(Error::TruncatedInstruction {
                offset: entry_fileoff,
                text_end: text_end as u64,
            });
        }

        Ok(Program {
            bytes,
            entry_offset,
            text_start: text.start,
            text_address: entry_address - (entry_offset - text.start) as u64,
            text_end,
            segment_name: segment.name.clone(),
            section_name,
            simulator_target: simulator_target
                .unwrap_or(Err(SimulatorTargetError::MissingPlatform)),
            segments,
        })
    }

    /// Checks that the image declares an iOS Simulator build platform.
    ///
    /// # Errors
    /// Returns an error when platform metadata is absent, malformed, or declares
    /// an unsupported platform. Raw Mach-O execution does not require this check.
    pub fn require_ios_simulator(&self) -> Result<(), SimulatorTargetError> {
        self.simulator_target
    }

    /// Returns the entry point as a file offset.
    pub fn entry_offset(&self) -> usize {
        self.entry_offset
    }

    /// Returns the exclusive end of the executable text as a file offset.
    pub fn text_end(&self) -> usize {
        self.text_end
    }

    /// Returns the executable segment containing the entry point.
    pub fn segment_name(&self) -> &str {
        &self.segment_name
    }

    /// Returns the instruction section containing the entry point, when present.
    pub fn section_name(&self) -> Option<&str> {
        self.section_name.as_deref()
    }

    /// Returns the number of four-byte instruction slots from the entry to the end of text.
    pub fn instruction_slots(&self) -> usize {
        (self.text_end - self.entry_offset) / 4
    }

    pub(crate) fn guest_pc(&self, offset: usize) -> u64 {
        self.text_address + (offset - self.text_start) as u64
    }

    pub(crate) fn branch_offset(&self, address: u64) -> Option<usize> {
        if address % 4 != 0 {
            return None;
        }
        let delta = usize::try_from(address.checked_sub(self.text_address)?).ok()?;
        let offset = self.text_start.checked_add(delta)?;
        (offset.checked_add(4)? <= self.text_end).then_some(offset)
    }

    pub(crate) fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub(crate) fn read_file_word(&self, address: u64) -> Option<&[u8; 4]> {
        let index = self
            .segments
            .partition_point(|segment| segment.vm_range.start <= address);
        let segment = self.segments.get(index.checked_sub(1)?)?;
        if !segment.readable {
            return None;
        }
        let delta = usize::try_from(address.checked_sub(segment.vm_range.start)?).ok()?;
        // This range already intersects the segment's virtual and file-backed lengths.
        self.bytes
            .get(segment.mapped_file_range.clone())?
            .get(delta..)?
            .get(..4)?
            .try_into()
            .ok()
    }
}

pub(crate) fn check_platform(cmd: u32, command: &[u8]) -> Option<Result<(), SimulatorTargetError>> {
    use SimulatorTargetError::{MalformedPlatform, UnsupportedPlatform};

    let platform = match cmd {
        LC_BUILD_VERSION => {
            // The 24-byte header is followed by one 8-byte record per tool.
            if command.len() < 24
                || command.len() as u64 != 24 + u64::from(read_u32(command, 20)) * 8
            {
                return Some(Err(MalformedPlatform));
            }
            read_u32(command, 8)
        }
        // These legacy commands predate the ARM64 iOS Simulator target.
        LC_VERSION_MIN_MACOSX
        | LC_VERSION_MIN_IPHONEOS
        | LC_VERSION_MIN_TVOS
        | LC_VERSION_MIN_WATCHOS => {
            if command.len() != 16 {
                return Some(Err(MalformedPlatform));
            }
            match cmd {
                LC_VERSION_MIN_MACOSX => 1,
                LC_VERSION_MIN_IPHONEOS => 2,
                LC_VERSION_MIN_TVOS => 3,
                _ => 4,
            }
        }
        _ => return None,
    };

    Some(if platform == PLATFORM_IOS_SIMULATOR {
        Ok(())
    } else {
        Err(UnsupportedPlatform(platform))
    })
}

impl fmt::Debug for Program<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Program")
            .field("entry_offset", &self.entry_offset)
            .field("text_end", &self.text_end)
            .field("segment_name", &self.segment_name)
            .field("section_name", &self.section_name)
            .finish()
    }
}

fn parse_segment(
    bytes: &[u8],
    offset: usize,
    cmdsize: usize,
    index: u32,
) -> Result<Segment, Error> {
    if cmdsize < SEGMENT_COMMAND_SIZE {
        return Err(Error::InvalidLoadCommand {
            index,
            offset: offset as u64,
            reason: "LC_SEGMENT_64 is shorter than 72 bytes",
        });
    }

    let name = read_name(bytes, offset + 8);
    let vmaddr = read_u64(bytes, offset + 24);
    let vmsize = read_u64(bytes, offset + 32);
    let fileoff = read_u64(bytes, offset + 40);
    let filesize = read_u64(bytes, offset + 48);
    let initprot = read_u32(bytes, offset + 60);
    let nsects = read_u32(bytes, offset + 64);
    let flags = read_u32(bytes, offset + 68);

    let section_table_size = (nsects as usize)
        .checked_mul(SECTION_SIZE)
        .and_then(|size| size.checked_add(SEGMENT_COMMAND_SIZE));
    if section_table_size != Some(cmdsize) {
        return Err(Error::InvalidLoadCommand {
            index,
            offset: offset as u64,
            reason: "cmdsize must match the LC_SEGMENT_64 header and section table",
        });
    }
    if flags & SG_HIGHVM != 0 {
        return Err(Error::InvalidLoadCommand {
            index,
            offset: offset as u64,
            reason: "high virtual memory segment mappings are unsupported",
        });
    }

    let vm_end = vmaddr
        .checked_add(vmsize)
        .ok_or(Error::InvalidLoadCommand {
            index,
            offset: offset as u64,
            reason: "segment virtual range overflows",
        })?;

    let file_len = bytes.len() as u64;
    let segment_end = fileoff
        .checked_add(filesize)
        .ok_or_else(|| Error::TruncatedSegment {
            name: name.clone(),
            fileoff,
            filesize,
            file_len,
        })?;
    if segment_end > file_len {
        return Err(Error::TruncatedSegment {
            name,
            fileoff,
            filesize,
            file_len,
        });
    }

    let mapped_file_end = fileoff + filesize.min(vmsize);
    let mut instruction_sections = Vec::new();

    for section_index in 0..nsects as usize {
        let section_offset = offset + SEGMENT_COMMAND_SIZE + section_index * SECTION_SIZE;
        let flags = read_u32(bytes, section_offset + 64);
        let section_type = flags & SECTION_TYPE;
        let has_instructions = flags & (S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS) != 0;
        if !(matches!(section_type, S_REGULAR | S_SYMBOL_STUBS) && has_instructions) {
            continue;
        }

        let sectname = read_name(bytes, section_offset);
        let section_addr = read_u64(bytes, section_offset + 32);
        let section_size = read_u64(bytes, section_offset + 40);
        let section_fileoff = u64::from(read_u32(bytes, section_offset + 48));

        if section_fileoff % 4 != 0 || section_size % 4 != 0 {
            return Err(Error::InvalidSection {
                segment: name,
                section: sectname,
                reason: "file offset and size must be four-byte aligned",
            });
        }

        let section_end =
            section_fileoff
                .checked_add(section_size)
                .ok_or_else(|| Error::InvalidSection {
                    segment: name.clone(),
                    section: sectname.clone(),
                    reason: "file range overflows",
                })?;

        if section_end > file_len {
            return Err(Error::InvalidSection {
                segment: name,
                section: sectname,
                reason: "file range exceeds the image",
            });
        }
        if section_fileoff < fileoff || section_end > segment_end {
            return Err(Error::InvalidSection {
                segment: name,
                section: sectname,
                reason: "file range is outside its segment",
            });
        }
        if section_addr.checked_sub(vmaddr) != Some(section_fileoff - fileoff)
            || section_end > mapped_file_end
        {
            return Err(Error::InvalidSection {
                segment: name,
                section: sectname,
                reason: "virtual range does not match its segment mapping",
            });
        }

        instruction_sections.push(Section {
            name: sectname,
            file_range: section_fileoff as usize..section_end as usize,
        });
    }

    Ok(Segment {
        readable: name != "__PAGEZERO" && initprot & VM_PROT_READ != 0,
        name,
        vm_range: vmaddr..vm_end,
        mapped_file_range: fileoff as usize..mapped_file_end as usize,
        executable: initprot & VM_PROT_EXECUTE != 0,
        instruction_sections: (nsects != 0).then_some(instruction_sections),
    })
}

fn unsupported_container(magic: u32, description: &'static str) -> Error {
    Error::UnsupportedContainer { magic, description }
}

pub(crate) fn read_name(bytes: &[u8], offset: usize) -> String {
    let raw = &bytes[offset..offset + 16];
    let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).into_owned()
}

pub(crate) fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    let mut raw = [0u8; 4];
    raw.copy_from_slice(&bytes[offset..offset + 4]);
    u32::from_le_bytes(raw)
}

pub(crate) fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(raw)
}
