use std::fmt;

/// Failure while loading or executing a Mach-O image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The input contained no bytes.
    EmptyInput,
    /// The file is not a thin, little-endian, 64-bit Mach-O image.
    UnsupportedContainer {
        /// The magic value read from the first four bytes, little-endian.
        magic: u32,
        /// A short description of the rejected container.
        description: &'static str,
    },
    /// The file ended before the complete Mach-O header was available.
    TruncatedHeader {
        /// Number of bytes required.
        needed: usize,
        /// Number of bytes available.
        available: usize,
    },
    /// The CPU type is not little-endian arm64.
    UnsupportedCpuType {
        /// The `cputype` value from the Mach-O header.
        cputype: u32,
    },
    /// The Mach-O is not an executable.
    UnsupportedFileType {
        /// The `filetype` value from the Mach-O header.
        filetype: u32,
    },
    /// A load command is malformed or does not fit its declared region.
    InvalidLoadCommand {
        /// Zero-based index of the load command.
        index: u32,
        /// File offset of the load command.
        offset: u64,
        /// Description of the problem.
        reason: &'static str,
    },
    /// The declared load-command region extends beyond the file.
    TruncatedLoadCommands {
        /// Declared end offset of the load-command region.
        declared_end: u64,
        /// Actual file length.
        file_len: u64,
    },
    /// A segment's declared file range extends beyond the file.
    TruncatedSegment {
        /// Segment name.
        name: String,
        /// Segment file offset.
        fileoff: u64,
        /// Segment file size.
        filesize: u64,
        /// Actual file length.
        file_len: u64,
    },
    /// A section's file or virtual range is invalid.
    InvalidSection {
        /// Segment name.
        segment: String,
        /// Section name.
        section: String,
        /// Description of the problem.
        reason: &'static str,
    },
    /// A required load command appeared more than once.
    DuplicateLoadCommand(&'static str),
    /// A required load command was not present.
    MissingLoadCommand(&'static str),
    /// More than one segment maps the loaded Mach-O header.
    AmbiguousHeaderMapping,
    /// The entry point's computed file offset is outside the file.
    EntryOutOfBounds {
        /// The computed file offset.
        entry: u64,
        /// Actual file length.
        file_len: u64,
    },
    /// The entry point's virtual address is not four-byte aligned.
    UnalignedEntry {
        /// The virtual displacement declared by `LC_MAIN`.
        entry: u64,
    },
    /// The entry point does not resolve to a file-backed executable segment.
    EntryNotExecutable {
        /// The virtual displacement declared by `LC_MAIN`.
        entry: u64,
    },
    /// The entry point is in an executable segment but outside all instruction sections.
    EntryOutsideInstructions {
        /// The resolved file offset.
        entry: u64,
    },
    /// The entry point has fewer than four bytes of text.
    TruncatedInstruction {
        /// File offset where an instruction should begin.
        offset: u64,
        /// End of the executable text.
        text_end: u64,
    },
    /// The instruction is outside the documented subset.
    UnsupportedInstruction {
        /// File offset of the instruction.
        offset: u64,
        /// The raw 32-bit instruction word.
        word: u32,
    },
    /// A Mach-O segment overlaps the reserved guest stack.
    StackOverlap,
    /// Two Mach-O segments overlap in guest virtual memory.
    SegmentOverlap { first: String, second: String },
    /// A control transfer targets an unaligned or unmapped instruction.
    InvalidBranch { offset: u64, address: u64 },
    /// Computing a guest address would underflow or overflow 64 bits.
    AddressOverflow {
        offset: u64,
        base: u64,
        displacement: i64,
    },
    /// The transfer does not fit entirely in a permitted guest memory region.
    InvalidMemoryAccess {
        offset: u64,
        address: u64,
        size: usize,
    },
    /// An SP-relative transfer requires a 16-byte-aligned SP.
    UnalignedStackPointer { offset: u64, sp: u64 },
    /// The instruction budget was exhausted before returning from the entry.
    StepLimitExceeded {
        /// The configured maximum number of instructions.
        limit: u64,
        /// File offset where execution stopped.
        offset: u64,
    },
    /// Execution reached the end of the text without executing `RET`.
    FellOffText {
        /// File offset where execution stopped.
        offset: u64,
        /// End of the executable text.
        text_end: u64,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::EmptyInput => f.write_str("input is empty"),
            Error::UnsupportedContainer { magic, description } => {
                write!(
                    f,
                    "unsupported Mach-O container: {description} (magic 0x{magic:08x})"
                )
            }
            Error::TruncatedHeader { needed, available } => {
                write!(
                    f,
                    "truncated Mach-O header: need {needed} bytes, found {available}"
                )
            }
            Error::UnsupportedCpuType { cputype } => {
                write!(
                    f,
                    "unsupported CPU type 0x{cputype:08x}: expected 64-bit arm64 (0x0100000c)"
                )
            }
            Error::UnsupportedFileType { filetype } => {
                write!(
                    f,
                    "unsupported Mach-O file type {filetype}: expected MH_EXECUTE (2)"
                )
            }
            Error::InvalidLoadCommand {
                index,
                offset,
                reason,
            } => {
                write!(
                    f,
                    "malformed load command {index} at file offset 0x{offset:x}: {reason}"
                )
            }
            Error::TruncatedLoadCommands {
                declared_end,
                file_len,
            } => {
                write!(
                    f,
                    "load commands end at 0x{declared_end:x}, beyond the {file_len}-byte file"
                )
            }
            Error::TruncatedSegment {
                name,
                fileoff,
                filesize,
                file_len,
            } => {
                write!(
                    f,
                    "segment `{name}` file range {fileoff}..{} exceeds the {file_len}-byte file",
                    fileoff.saturating_add(*filesize)
                )
            }
            Error::InvalidSection {
                segment,
                section,
                reason,
            } => write!(f, "section `{segment},{section}`: {reason}"),
            Error::DuplicateLoadCommand(name) => write!(f, "duplicate {name} load command"),
            Error::MissingLoadCommand(name) => write!(f, "missing {name} load command"),
            Error::AmbiguousHeaderMapping => f.write_str("multiple Mach-O segments map the loaded header"),
            Error::EntryOutOfBounds { entry, file_len } => {
                write!(
                    f,
                    "LC_MAIN entry file offset 0x{entry:x} is outside the {file_len}-byte file"
                )
            }
            Error::UnalignedEntry { entry } => {
                write!(
                    f,
                    "LC_MAIN entry displacement 0x{entry:x} resolves to an unaligned address"
                )
            }
            Error::EntryNotExecutable { entry } => {
                write!(
                    f,
                    "LC_MAIN entry displacement 0x{entry:x} does not resolve to a file-backed executable segment"
                )
            }
            Error::EntryOutsideInstructions { entry } => {
                write!(
                    f,
                    "LC_MAIN entry at file offset 0x{entry:x} is outside the instruction sections"
                )
            }
            Error::TruncatedInstruction { offset, text_end } => {
                write!(
					f,
					"truncated instruction at file offset 0x{offset:x}: text ends at 0x{text_end:x}"
				)
            }
            Error::UnsupportedInstruction { offset, word } => {
                write!(
                    f,
                    "unsupported arm64 instruction 0x{word:08x} at file offset 0x{offset:x}"
                )
            }
            Error::StackOverlap => f.write_str("Mach-O segment overlaps the reserved guest stack"),
            Error::SegmentOverlap { first, second } => write!(f, "Mach-O segments `{first}` and `{second}` overlap in guest virtual memory"),
            Error::InvalidBranch { offset, address } => write!(f, "invalid guest branch target 0x{address:x} at file offset 0x{offset:x}"),
            Error::AddressOverflow { offset, base, displacement } => write!(f, "guest address 0x{base:x} with displacement {displacement:+} overflows at file offset 0x{offset:x}"),
            Error::InvalidMemoryAccess { offset, address, size } => write!(f, "invalid {size}-byte memory access at guest address 0x{address:x} at file offset 0x{offset:x}"),
            Error::UnalignedStackPointer { offset, sp } => write!(f, "unaligned guest SP 0x{sp:x} at file offset 0x{offset:x}"),
            Error::StepLimitExceeded { limit, offset } => {
                write!(
                    f,
                    "instruction budget of {limit} exhausted at file offset 0x{offset:x}"
                )
            }
            Error::FellOffText { offset, text_end } => {
                write!(
					f,
					"execution fell off the end of the text at file offset 0x{offset:x} (text ends at 0x{text_end:x})"
				)
            }
        }
    }
}

impl std::error::Error for Error {}
