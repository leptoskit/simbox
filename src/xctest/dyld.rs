//! Classic LC_DYLD_INFO_ONLY pointer rebase, flat bind and lazy bind opcodes.
//! Slots are checked against their segment and section before each patch.
use std::ops::Range;

use crate::aarch64::signed_field;
use crate::macho::read_u32;

use super::image::{contains, overlaps, Image, SLIDE};
use super::{require, Result};

pub(super) const MAX_FIXUPS: usize = 65536;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Import {
    Message,
    Case,
    Metaclass,
    StringClass,
    Cache,
    Binder,
    NSString,
    NSValue,
    Getenv,
    Atoi,
    Description,
    Format,
    Handler,
    RetainAutoreleased,
    Release,
    StoreStrong,
    NSObjectMeta,
    AppClass,
    AllocInit,
    Opaque,
}

impl Import {
    fn resolve(name: &str, library: Option<&[u8]>) -> Result<Self> {
        let symbol = match name {
            "_objc_msgSend" => Self::Message,
            "_OBJC_CLASS_$_XCTestCase" => Self::Case,
            "_OBJC_METACLASS_$_XCTestCase" => Self::Metaclass,
            "___CFConstantStringClassReference" => Self::StringClass,
            "__objc_empty_cache" => Self::Cache,
            "dyld_stub_binder" => Self::Binder,
            "_OBJC_CLASS_$_XCUIApplication" if library.is_some() => Self::AppClass,
            "_objc_alloc_init" if library.is_some() => Self::AllocInit,
            _ => return Err(format!("unsupported import {name}")),
        };
        if let Some(library) = library {
            let expected = match symbol {
                Self::Case | Self::Metaclass | Self::AppClass => XCTEST,
                Self::StringClass => CF,
                Self::Binder => SYSTEM,
                _ => OBJC,
            };
            require(library == expected, "classic bind names the wrong library")?;
        }
        Ok(symbol)
    }
    // Synthetic addresses outside all guest mappings.
    pub fn callable(self) -> bool {
        matches!(
            self,
            Self::Message
                | Self::AllocInit
                | Self::Getenv
                | Self::Atoi
                | Self::Description
                | Self::Format
                | Self::Handler
                | Self::RetainAutoreleased
                | Self::Release
                | Self::StoreStrong
        )
    }

    pub fn token(self) -> u64 {
        0x4000_0000 + (self as u64) * 16
    }
}

const XCTEST: &[u8] = b"/System/Library/Frameworks/XCTest.framework/XCTest";
const CF: &[u8] = b"/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation";
const SYSTEM: &[u8] = b"/usr/lib/libSystem.B.dylib";
const OBJC: &[u8] = b"/usr/lib/libobjc.A.dylib";

pub(super) fn classic_library(name: &[u8]) -> bool {
    [XCTEST, CF, SYSTEM, OBJC].contains(&name)
}

pub(super) fn apply(
    image: &mut Image,
    bytes: &[u8],
    cmd: &[u8],
    function_starts: &Range<usize>,
    libraries: &[&[u8]],
) -> Result<()> {
    let range = |field| image.linkedit_range(cmd, field);
    let ranges = [
        range(8)?,
        range(16)?,
        range(24)?,
        range(32)?,
        range(40)?,
        function_starts.clone(),
    ];
    for (i, range) in ranges.iter().enumerate() {
        require(
            !ranges[..i].iter().any(|other| overlaps(range, other)),
            "overlapping __LINKEDIT metadata ranges",
        )?;
    }
    let [rebases, binds, weak_binds, lazy_binds, ..] = ranges;
    require(weak_binds.is_empty(), "weak binding unsupported")?;
    rebase(image, &bytes[rebases])?;
    bind(image, &bytes[binds], false, libraries)?;
    bind(image, &bytes[lazy_binds], true, libraries)?;
    require(
        image.rebases.iter().all(|addr| {
            !image.contains("__la_symbol_ptr", *addr, 8)
                || matches!(
                    image.imports.get(addr),
                    Some(Import::Message | Import::AllocInit)
                )
        }),
        "missing lazy message bind",
    )
}

fn rebase(image: &mut Image, mut data: &[u8]) -> Result<()> {
    let mut cursor = Cursor::default();
    let mut terminated = data.is_empty();
    let mut pointer = false;
    while !data.is_empty() {
        let op = pop(&mut data)?;
        let imm = u64::from(op & 15);
        let (count, skip) = match op >> 4 {
            0 if op == 0 && data.iter().all(|&b| b == 0) => {
                terminated = true;
                break;
            }
            1 if imm == 1 => {
                pointer = true;
                continue;
            }
            2 => {
                cursor.set(image, imm, uleb(&mut data)?)?;
                continue;
            }
            3 if imm == 0 => {
                cursor.advance(forward_delta(uleb(&mut data)?)?)?;
                continue;
            }
            4 => {
                cursor.advance((8 * imm) as i64)?;
                continue;
            }
            5 => (imm, 0),
            6 if imm == 0 => (uleb(&mut data)?, 0),
            7 if imm == 0 => (1, uleb(&mut data)?),
            8 if imm == 0 => (uleb(&mut data)?, uleb(&mut data)?),
            _ => return Err(format!("unsupported dyld rebase opcode {op:#x}")),
        };
        require(
            pointer && count > 0 && count <= (MAX_FIXUPS - image.rebases.len()) as u64,
            "invalid rebase type or count",
        )?;
        let step = forward_delta(skip)?
            .checked_add(8)
            .ok_or("dyld offset overflow")?;
        for _ in 0..count {
            let addr = cursor.slot(image)?;
            require(image.rebases.insert(addr), "duplicate rebase slot")?;
            let value = image
                .word(addr)?
                .checked_add(SLIDE)
                .ok_or("invalid rebase")?;
            require(
                image.offset(value, 1).is_some(),
                "rebase target outside sections",
            )?;
            patch(image, addr, value)?;
            cursor.advance(step)?;
        }
    }
    require(terminated, "unterminated rebase stream")
}

fn forward_delta(bytes: u64) -> Result<i64> {
    i64::try_from(bytes).map_err(|_| "dyld offset overflow".into())
}

#[derive(Default)]
struct Cursor {
    segment: Option<usize>,
    offset: u64,
}

impl Cursor {
    fn set(&mut self, image: &Image, index: u64, offset: u64) -> Result<()> {
        let segment = image
            .segments
            .get(index as usize)
            .ok_or("invalid dyld segment index")?;
        require(
            matches!(segment.name.as_str(), "__DATA" | "__DATA_CONST")
                && offset <= segment.vm.end - segment.vm.start,
            "invalid dyld segment or offset",
        )?;
        self.segment = Some(index as usize);
        self.offset = offset;
        Ok(())
    }
    fn advance(&mut self, bytes: i64) -> Result<()> {
        require(self.segment.is_some(), "missing dyld segment")?;
        self.offset = self
            .offset
            .checked_add_signed(bytes)
            .ok_or("dyld offset overflow")?;
        Ok(())
    }
    fn slot(&self, image: &Image) -> Result<u64> {
        let seg = &image.segments[self.segment.ok_or("missing dyld segment")?];
        let addr = seg
            .vm
            .start
            .checked_add(self.offset)
            .ok_or("dyld address overflow")?;
        require(
            addr % 8 == 0 && contains(&seg.vm, addr, 8),
            "invalid dyld pointer slot",
        )?;
        Ok(addr)
    }
}

pub(super) fn patch(image: &mut Image, addr: u64, value: u64) -> Result<()> {
    let pos = image.offset(addr, 8).ok_or("fixup outside section")?;
    image.bytes[pos..pos + 8].copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn bind(image: &mut Image, mut data: &[u8], lazy: bool, libraries: &[&[u8]]) -> Result<()> {
    let mut cursor = Cursor::default();
    let mut namespace = None;
    let mut pointer = lazy;
    let mut import = None;
    let length = data.len();
    let mut record = 0;
    let mut bound = false;
    while !data.is_empty() {
        let offset = length - data.len();
        let op = pop(&mut data)?;
        require(!lazy || !bound || op == 0, "invalid lazy bind record")?;
        let imm = u64::from(op & 15);
        let skip = match op {
            0 if !lazy || offset == record => {
                return require(data.iter().all(|&b| b == 0), "invalid bind stream padding");
            }
            0 => {
                require(bound, "empty lazy bind record")?;
                cursor = Cursor::default();
                namespace = None;
                import = None;
                pointer = true;
                bound = false;
                record = length - data.len();
                continue;
            }
            0x11..=0x1f => {
                let library = libraries
                    .get(imm as usize - 1)
                    .ok_or("invalid classic library ordinal")?;
                namespace = Some(Some(*library));
                continue;
            }
            0x3e if libraries.is_empty() || image.purpose == super::Purpose::List => {
                namespace = Some(None);
                continue;
            } // BIND_SPECIAL_DYLIB_FLAT_LOOKUP
            0x40 => {
                let len = data
                    .iter()
                    .take(256)
                    .position(|&b| b == 0)
                    .ok_or("invalid bind symbol")?;
                let name = std::str::from_utf8(&data[..len]).map_err(|e| e.to_string())?;
                import = Some(name);
                data = &data[len + 1..];
                continue;
            }
            0x51 => {
                pointer = true;
                continue;
            }
            0x70..=0x7f => {
                cursor.set(image, imm, uleb(&mut data)?)?;
                continue;
            }
            0x80 if !lazy => {
                // LLD encodes backward bind displacements as two's-complement ULEB.
                cursor.advance(uleb(&mut data)? as i64)?;
                continue;
            }
            0x90 => 0,
            0xa0 if !lazy => uleb(&mut data)? as i64,
            0xb0..=0xbf if !lazy => (imm * 8) as i64,
            _ => return Err(format!("unsupported dyld bind opcode {op:#x}")),
        };
        require(pointer, "unsupported dyld bind type or namespace")?;
        let addr = cursor.slot(image)?;
        let symbol = Import::resolve(
            import.ok_or("missing bind symbol")?,
            namespace.ok_or("missing bind namespace")?,
        )?;
        let section = if lazy {
            require(
                matches!(symbol, Import::Message | Import::AllocInit),
                "invalid lazy message bind record",
            )?;
            "__la_symbol_ptr"
        } else {
            match symbol {
                Import::Message | Import::AllocInit | Import::Binder => "__got",
                Import::AppClass => "__objc_classrefs",
                Import::StringClass => "__cfstring",
                _ => "__objc_data",
            }
        };
        require(
            image.contains(section, addr, 8)
                && image.imports.len() < MAX_FIXUPS
                && !image.imports.contains_key(&addr),
            "invalid or duplicate bind slot",
        )?;
        if lazy {
            verify_lazy_rebase(image, addr, record as u32)?;
        } else {
            require(
                !image.rebases.contains(&addr),
                "conflicting rebase and bind slot",
            )?;
        }
        image.imports.insert(addr, symbol);
        if symbol.callable() {
            image.gates.insert(symbol.token(), symbol);
        }
        patch(image, addr, symbol.token())?;
        cursor.advance(skip.checked_add(8).ok_or("dyld offset overflow")?)?;
        bound = true;
    }
    require(record == length, "unterminated bind stream")
}

fn verify_lazy_rebase(image: &Image, slot: u64, record: u32) -> Result<()> {
    // A classic ARM64 lazy pointer initially names its stub helper entry.
    // The entry loads the lazy bind record offset and jumps to the common header.
    let entry = image.rebased_pointer(slot)?;
    let header = image.section("__stub_helper")?.vm.start;
    require(
        image.contains("__stub_helper", entry, 12)
            && entry >= header + 24
            && (entry - header - 24) % 12 == 0,
        "invalid lazy rebase target",
    )?;
    let helper: &[u8; 12] = image.read(entry).ok_or("invalid lazy stub helper")?;
    let load = read_u32(helper, 0);
    let branch = read_u32(helper, 4);
    let offset = read_u32(helper, 8);
    require(
        load == 0x1800_0050
            && branch >> 26 == 0b000101
            && (entry + 4).checked_add_signed(i64::from(signed_field(branch, 26)) * 4)
                == Some(header)
            && offset == record,
        "lazy rebase does not identify its bind record",
    )
}

fn pop(data: &mut &[u8]) -> Result<u8> {
    let (first, rest) = data.split_first().ok_or("truncated dyld opcode")?;
    *data = rest;
    Ok(*first)
}

pub(super) fn uleb(data: &mut &[u8]) -> Result<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = pop(data)?;
        require(shift < 63 || byte <= 1, "overflowing ULEB128")?;
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            require(shift == 0 || byte != 0, "noncanonical ULEB128")?;
            return Ok(value);
        }
    }
    Err("overflowing ULEB128".into())
}

#[cfg(test)]
mod tests {
    use super::{uleb, Cursor};

    #[test]
    fn bind_displacements_allow_backward_movement_without_wraparound() {
        let mut encoded = &[0xf0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1][..];
        let delta = uleb(&mut encoded).unwrap() as i64;
        assert_eq!(delta, -16);
        let mut cursor = Cursor {
            segment: Some(0),
            offset: 24,
        };
        cursor.advance(delta).unwrap();
        assert_eq!(cursor.offset, 8);
        assert!(cursor.advance(delta).is_err());
    }
}
