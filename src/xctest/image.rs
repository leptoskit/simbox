//! Checked file-backed sections and fixup metadata for a simulator MH_BUNDLE.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::macho::{check_platform, read_name, read_u32, read_u64};

use super::dyld;
use super::{chained, require, Purpose, Result};

pub(super) const SLIDE: u64 = 0x1000_0000;
/// Maximum on-disk size accepted for a test executable.
pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;

pub(super) struct Segment {
    pub name: String,
    pub vm: Range<u64>,
    pub file: Range<usize>,
}

pub(super) struct Section {
    pub vm: Range<u64>,
    pub file: Range<usize>,
}

pub(super) struct Image {
    pub purpose: Purpose,
    pub chained: bool,
    pub gates: BTreeMap<u64, dyld::Import>,
    pub bytes: Vec<u8>,
    pub segments: Vec<Segment>, // dyld opcodes index load-command order
    pub sections: BTreeMap<String, Section>,
    pub imports: BTreeMap<u64, dyld::Import>,
    pub rebases: BTreeSet<u64>,
    function_starts: Vec<u64>,
}

impl Image {
    pub fn load(bytes: &[u8], purpose: Purpose) -> Result<Self> {
        require(
            (32..=MAX_IMAGE_BYTES).contains(&bytes.len()),
            "invalid bundle image size",
        )?;
        require(
            read_u32(bytes, 0) == 0xfeed_facf
                && read_u32(bytes, 4) == 0x0100_000c
                && read_u32(bytes, 8) == 0
                && read_u32(bytes, 12) == 8,
            "expected thin arm64 MH_BUNDLE",
        )?;
        let end = 32u64 + u64::from(read_u32(bytes, 20));
        require(end <= bytes.len() as u64, "truncated load commands")?;
        let mut rest = &bytes[32..end as usize];
        let mut image = Self {
            purpose,
            chained: false,
            gates: BTreeMap::new(),
            bytes: bytes.to_vec(),
            sections: BTreeMap::new(),
            segments: Vec::new(),
            imports: BTreeMap::new(),
            rebases: BTreeSet::new(),
            function_starts: Vec::new(),
        };
        let mut segments = Vec::new();
        let mut modern_command = None;
        let mut simulator = false;
        let mut fixups = None;
        let mut libraries = Vec::new();
        let mut opaque_ranges = Vec::new();
        let mut function_starts = None;
        for _ in 0..read_u32(bytes, 16) {
            require(rest.len() >= 8, "truncated load command")?;
            let kind = read_u32(rest, 0);
            let size = read_u32(rest, 4) as usize;
            require(
                size >= 8 && size % 8 == 0 && size <= rest.len(),
                "invalid load command size",
            )?;
            let cmd = &rest[..size];
            match kind {
                0x19 => {
                    require(segments.len() < 4, "too many segments")?;
                    segments.push(cmd);
                }
                0x32 => {
                    require(!simulator, "duplicate platform")?;
                    check_platform(kind, cmd)
                        .unwrap()
                        .map_err(|e| e.to_string())?;
                    simulator = true;
                }
                0x8000_0022 => {
                    require(
                        size == 48 && fixups.replace(cmd).is_none(),
                        "invalid LC_DYLD_INFO_ONLY",
                    )?;
                }
                0x8000_0034 => {
                    require(
                        size == 16 && fixups.replace(cmd).is_none(),
                        "invalid or conflicting LC_DYLD_CHAINED_FIXUPS",
                    )?;
                }
                // Inspect only the declared dependency names. Never open them.
                0xc if size >= 24 => {
                    libraries.push(command_string(cmd, 24)?);
                }
                0x8000_001c if size >= 16 => {
                    modern_command = Some(kind);
                    command_string(cmd, 12)?;
                }
                0x2a if size == 16 => modern_command = Some(kind),
                // Exports and signature data are opaque to metadata discovery.
                0x8000_0033 | 0x1d if size == 16 => {
                    modern_command = Some(kind);
                    opaque_ranges.push(cmd);
                }
                // Symbol/debug tables don't participate in discovery or execution.
                2 if size == 24 => (),
                11 if size == 80 && read_u32(cmd, 68) == 0 && read_u32(cmd, 76) == 0 => (),
                0x1b if size == 24 => (),
                0x26 => {
                    require(
                        size == 16 && function_starts.replace(cmd).is_none(),
                        "invalid LC_FUNCTION_STARTS",
                    )?;
                }
                0x29 if size == 16 && read_u32(cmd, 12) == 0 => (),
                _ => return Err(format!("unsupported load command {kind:#x}")),
            }
            rest = &rest[size..];
        }
        require(
            rest.is_empty() && simulator,
            "expected complete iOS Simulator load commands",
        )?;
        let fixups = fixups.ok_or("missing dyld fixups")?;
        image.chained = read_u32(fixups, 0) == 0x8000_0034;
        if !image.chained && purpose == Purpose::Execute && !libraries.is_empty() {
            require(
                read_u32(bytes, 24) & 0x80 != 0,
                "expected two-level namespace",
            )?;
            require(
                libraries.iter().all(|lib| dyld::classic_library(lib)),
                "unsupported classic dylib",
            )?;
        }
        if !image.accepts_sdk_layout() {
            if let Some(kind) = modern_command {
                return Err(format!("unsupported load command {kind:#x}"));
            }
        }
        for cmd in segments {
            image.segment(cmd, end)?;
        }
        let starts =
            image.linkedit_range(function_starts.ok_or("missing LC_FUNCTION_STARTS")?, 8)?;
        if image.chained {
            let range = image.linkedit_range(fixups, 8)?;
            require(
                !overlaps(&range, &starts),
                "overlapping chained fixups and function starts",
            )?;
            for cmd in opaque_ranges {
                let opaque = image.linkedit_range(cmd, 8)?;
                require(
                    !overlaps(&range, &opaque) && !overlaps(&starts, &opaque),
                    "overlapping __LINKEDIT metadata ranges",
                )?;
            }
            chained::apply(&mut image, &bytes[range], &libraries)?;
        } else {
            dyld::apply(&mut image, bytes, fixups, &starts, &libraries)?;
        }
        image.function_starts = image.load_function_starts(&bytes[starts])?;
        Ok(image)
    }

    pub fn accepts_sdk_layout(&self) -> bool {
        self.chained || self.purpose == Purpose::List
    }

    fn load_function_starts(&self, data: &[u8]) -> Result<Vec<u64>> {
        let text_base = self
            .segments
            .iter()
            .find(|s| s.name == "__TEXT")
            .ok_or("missing __TEXT")?
            .vm
            .start;
        decode_function_starts(data, text_base, &self.section("__text")?.vm)
            .map_err(|error| format!("invalid LC_FUNCTION_STARTS: {error}"))
    }

    pub fn is_function_start(&self, addr: u64) -> bool {
        self.function_starts.binary_search(&addr).is_ok()
    }

    pub fn linkedit_range(&self, cmd: &[u8], field: usize) -> Result<Range<usize>> {
        let link = &self
            .segments
            .iter()
            .find(|s| s.name == "__LINKEDIT")
            .ok_or("missing __LINKEDIT")?
            .file;
        let pos = read_u32(cmd, field) as usize;
        let size = read_u32(cmd, field + 4) as usize;
        if size == 0 {
            return Ok(0..0);
        }
        let end = pos
            .checked_add(size)
            .ok_or("overflowing __LINKEDIT range")?;
        require(
            pos >= link.start && end <= link.end,
            "metadata range outside __LINKEDIT",
        )?;
        Ok(pos..end)
    }

    fn segment(&mut self, cmd: &[u8], header_end: u64) -> Result<()> {
        require(
            cmd.len() >= 72 && cmd.len() as u64 == 72 + 80 * u64::from(read_u32(cmd, 64)),
            "invalid section table",
        )?;
        let name = read_name(cmd, 8);
        let va = read_u64(cmd, 24);
        let size = read_u64(cmd, 32);
        let off = read_u64(cmd, 40);
        let stored = read_u64(cmd, 48);
        require(
            size > 0
                && va % 4096 == 0
                && va.checked_add(size).is_some_and(|v| v <= 8 << 20)
                && stored <= size
                && off
                    .checked_add(stored)
                    .is_some_and(|v| v <= self.bytes.len() as u64),
            "unsupported segment range",
        )?;
        let prot = read_u32(cmd, 60);
        require(
            match name.as_str() {
                "__TEXT" => prot == 5 && off == 0 && stored >= header_end,
                "__DATA_CONST" => matches!(prot, 1 | 3),
                "__DATA" => prot == 3,
                "__LINKEDIT" => prot == 1 && cmd.len() == 72,
                _ => false,
            } && read_u32(cmd, 68) & !0x10 == 0,
            "unsupported segment or protections",
        )?;
        let vm = SLIDE + va..SLIDE + va + size;
        let file = off as usize..(off + stored) as usize;
        require(
            !self
                .segments
                .iter()
                .any(|s| s.name == name || overlaps(&s.vm, &vm) || overlaps(&s.file, &file)),
            "overlapping or duplicate segment",
        )?;
        for sec in cmd[72..].chunks_exact(80) {
            let key = read_name(sec, 0);
            let addr = read_u64(sec, 32);
            let len = read_u64(sec, 40);
            let pos = u64::from(read_u32(sec, 48));
            let align = 1u64.checked_shl(read_u32(sec, 52));
            let flags = read_u32(sec, 64);
            require(
                read_name(sec, 16) == name
                    && addr >= va
                    && pos >= off
                    && addr - va == pos - off
                    && pos >= header_end
                    && pos.checked_add(len).is_some_and(|v| v <= off + stored)
                    && align.is_some_and(|align| addr % align == 0 && pos % align == 0)
                    && read_u32(sec, 60) == 0,
                "invalid file-backed section",
            )?;
            // Section types matter even for familiar names: zero-fill and initializer
            // sections, for example, have different loading semantics.
            let (segment, section_type) = match key.as_str() {
                "__objc_stubs" | "__gcc_except_tab" if self.accepts_sdk_layout() => ("__TEXT", 0),
                "__objc_classrefs" => ("__DATA", 0),
                "__text" | "__stub_helper" => ("__TEXT", 0),
                "__stubs" => ("__TEXT", 8),
                "__cstring" | "__objc_methname" | "__objc_classname" | "__objc_methtype" => {
                    ("__TEXT", 2)
                }
                "__objc_methlist" | "__unwind_info" => ("__TEXT", 0),
                "__got" => ("__DATA_CONST", 6),
                "__cfstring" | "__objc_classlist" | "__objc_imageinfo" => ("__DATA_CONST", 0),
                "__la_symbol_ptr" => ("__DATA", 7),
                "__objc_selrefs" => ("__DATA", 5),
                "__data" | "__objc_const" | "__objc_data" => ("__DATA", 0),
                _ => return Err(format!("unsupported section {name},{key}")),
            };
            require(
                name == segment && flags & 0xff == section_type,
                "invalid section type or segment",
            )?;
            if matches!(
                key.as_str(),
                "__text" | "__stubs" | "__stub_helper" | "__objc_stubs"
            ) {
                require(
                    addr % 4 == 0 && len % 4 == 0 && flags & 0x8000_0400 != 0,
                    "invalid instruction section",
                )?;
            }
            let vm = SLIDE + addr..SLIDE + addr + len;
            require(
                !self.sections.values().any(|s| overlaps(&s.vm, &vm)),
                "overlapping sections",
            )?;
            let section = Section {
                vm,
                file: pos as usize..(pos + len) as usize,
            };
            require(
                self.sections.insert(key, section).is_none(),
                "duplicate section",
            )?;
        }
        self.segments.push(Segment { name, vm, file });
        Ok(())
    }

    pub fn section(&self, name: &str) -> Result<&Section> {
        self.sections
            .get(name)
            .ok_or_else(|| format!("missing {name}"))
    }

    pub fn contains(&self, name: &str, addr: u64, size: u64) -> bool {
        self.sections
            .get(name)
            .is_some_and(|s| contains(&s.vm, addr, size))
    }

    pub fn offset(&self, addr: u64, size: usize) -> Option<usize> {
        let s = self
            .sections
            .values()
            .find(|s| contains(&s.vm, addr, size as u64))?;
        Some(s.file.start + (addr - s.vm.start) as usize)
    }

    pub fn read<const N: usize>(&self, addr: u64) -> Option<&[u8; N]> {
        let off = self.offset(addr, N)?;
        self.bytes[off..off + N].try_into().ok()
    }

    // Opaque bindings may occur on dormant unwind paths. Their values have
    // no guest semantics, including for partial or unaligned loads.
    pub fn guest_read<const N: usize>(&self, addr: u64) -> Option<&[u8; N]> {
        let bytes = self.read(addr)?;
        if self.chained
            && self
                .imports
                .range(addr.saturating_sub(7)..addr + N as u64)
                .any(|(_, import)| *import == dyld::Import::Opaque)
        {
            return None;
        }
        Some(bytes)
    }

    pub fn word(&self, addr: u64) -> Result<u64> {
        Ok(u64::from_le_bytes(
            *self.read(addr).ok_or("invalid pointer field")?,
        ))
    }

    pub fn rebased_pointer(&self, addr: u64) -> Result<u64> {
        require(self.rebases.contains(&addr), "missing pointer rebase")?;
        self.word(addr)
    }

    pub fn string(&self, addr: u64, sections: &[&str]) -> Result<&str> {
        let s = sections
            .iter()
            .filter_map(|n| self.sections.get(*n))
            .find(|s| s.vm.contains(&addr))
            .ok_or("string outside supported section")?;
        let off = s.file.start + (addr - s.vm.start) as usize;
        let bytes = &self.bytes[off..s.file.end.min(off + 1025)];
        let len = bytes
            .iter()
            .position(|&b| b == 0)
            .ok_or("unterminated or long string")?;
        require(bytes[..len].is_ascii(), "non-ASCII string")?;
        std::str::from_utf8(&bytes[..len]).map_err(|e| e.to_string())
    }
}

fn command_string(cmd: &[u8], minimum: usize) -> Result<&[u8]> {
    let start = read_u32(cmd, 8) as usize;
    let data = cmd
        .get(start..)
        .ok_or("invalid load command string offset")?;
    let end = data
        .iter()
        .position(|&b| b == 0)
        .ok_or("unterminated load command string")?;
    require(start >= minimum && end > 0, "invalid load command string")?;
    Ok(&data[..end])
}

fn decode_function_starts(mut data: &[u8], mut addr: u64, text: &Range<u64>) -> Result<Vec<u64>> {
    let mut starts = Vec::new();
    loop {
        let delta = dyld::uleb(&mut data)?;
        if delta == 0 {
            require(
                !starts.is_empty() && data.iter().all(|&byte| byte == 0),
                "empty table or invalid padding",
            )?;
            return Ok(starts);
        }
        addr = addr
            .checked_add(delta)
            .ok_or("function start address overflow")?;
        require(
            addr % 4 == 0 && contains(text, addr, 4),
            "function start outside aligned __text",
        )?;
        starts.push(addr);
    }
}

pub(super) fn overlaps<T: Ord>(a: &Range<T>, b: &Range<T>) -> bool {
    !a.is_empty() && !b.is_empty() && a.start < b.end && b.start < a.end
}

pub(super) fn contains(range: &Range<u64>, addr: u64, size: u64) -> bool {
    size > 0 && range.start <= addr && addr.checked_add(size).is_some_and(|end| end <= range.end)
}

#[cfg(test)]
mod tests {
    use super::decode_function_starts;

    #[test]
    fn function_start_deltas_use_segment_base_and_zero_padding() {
        let text = 0x120..0x130;
        assert_eq!(
            decode_function_starts(&[0x20, 8, 0, 0], 0x100, &text).unwrap(),
            [0x120, 0x128]
        );
        for bytes in [
            &[0][..],
            &[0x20],
            &[0x20, 0, 8],
            &[0x20, 2, 0],
            &[0x20, 0x10, 0],
        ] {
            assert!(decode_function_starts(bytes, 0x100, &text).is_err());
        }
    }
}
