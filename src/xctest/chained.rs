//! Checked decoding of 64-bit dyld chained pointers in simulator bundles.
use std::ops::Range;

use crate::macho::{read_u32, read_u64};

use super::dyld::{patch, Import, MAX_FIXUPS};
use super::image::{contains, overlaps, Image, SLIDE};
use super::{require, Result};

pub(super) fn apply(image: &mut Image, data: &[u8], libraries: &[&[u8]]) -> Result<()> {
    require(data.len() >= 28, "truncated chained fixups header")?;
    require(
        read_u32(data, 0) == 0 && read_u32(data, 20) == 1 && read_u32(data, 24) == 0,
        "requires chained fixups version 0, plain imports and uncompressed symbols",
    )?;
    let starts = read_u32(data, 4) as usize;
    let imports = read_u32(data, 8) as usize;
    let symbols = read_u32(data, 12) as usize;
    let count = read_u32(data, 16) as usize;
    require(
        starts >= 28
            && starts <= imports
            && imports <= symbols
            && symbols <= data.len()
            && count <= MAX_FIXUPS
            && count <= (symbols - imports) / 4,
        "invalid chained fixup table ranges",
    )?;
    let bindings = data[imports..imports + 4 * count]
        .chunks_exact(4)
        .map(|entry| binding(read_u32(entry, 0), &data[symbols..], libraries))
        .collect::<Result<Vec<_>>>()?;

    let starts = &data[starts..imports];
    let segments = image.segments.len();
    let header = 4 + 4 * segments;
    require(
        starts.len() >= header && read_u32(starts, 0) as usize == segments,
        "invalid chained segment starts table",
    )?;
    let base = image
        .segments
        .iter()
        .find(|s| s.name == "__TEXT")
        .ok_or("missing __TEXT")?
        .vm
        .start;
    let mut records = Vec::new();
    for index in 0..segments {
        let offset = read_u32(starts, 4 + 4 * index) as usize;
        if offset == 0 {
            continue;
        }
        let record = starts
            .get(offset..)
            .ok_or("invalid chained segment record offset")?;
        require(
            offset >= header && record.len() >= 22,
            "truncated chained segment record",
        )?;
        let size = read_u32(record, 0) as usize;
        let pages = usize::from(u16_at(record, 20));
        require(
            size <= record.len() && size == 22 + 2 * pages,
            "unsupported chained page starts table",
        )?;
        let range = offset..offset + size;
        require(
            !records.iter().any(|r| overlaps(&range, r)),
            "overlapping chained segment records",
        )?;
        records.push(range);

        walk_segment(image, index, base, &record[..size], &bindings)?;
    }
    Ok(())
}

fn binding(import: u32, names: &[u8], libraries: &[&[u8]]) -> Result<Import> {
    let ordinal = (import & 0xff) as usize;
    let library = match ordinal {
        0xfe => None, // flat lookup in the SDK-free fixture
        1..=0xf0 => Some(
            *libraries
                .get(ordinal - 1)
                .ok_or("invalid chained import library ordinal")?,
        ),
        _ => return Err("unsupported chained import library ordinal".into()),
    };
    let name = names
        .get((import >> 9) as usize..)
        .ok_or("invalid chained symbol offset")?;
    let end = name
        .iter()
        .take(1025)
        .position(|&b| b == 0)
        .ok_or("invalid chained import name")?;
    require(end > 0, "empty chained import name")?;
    // Flat lookup is used by SDK-free bundles. Two-level imports must name
    // the actual provider before they acquire its modeled behavior.
    let provider = |expected: &[u8]| library.map_or(true, |name| name == expected);
    let xctest = provider(b"@rpath/XCTest.framework/XCTest");
    let objc = provider(b"/usr/lib/libobjc.A.dylib");
    let system = provider(b"/usr/lib/libSystem.B.dylib");
    let foundation = provider(b"/System/Library/Frameworks/Foundation.framework/Foundation");
    let cf = provider(b"/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation");
    Ok(match &name[..end] {
        _ if import & 0x100 != 0 => Import::Opaque,
        b"_OBJC_CLASS_$_XCTestCase" if xctest => Import::Case,
        b"_OBJC_METACLASS_$_XCTestCase" if xctest => Import::Metaclass,
        b"_OBJC_METACLASS_$_NSObject" if objc => Import::NSObjectMeta,
        b"__objc_empty_cache" if objc => Import::Cache,
        b"_objc_msgSend" if objc => Import::Message,
        b"_objc_retainAutoreleasedReturnValue" if objc => Import::RetainAutoreleased,
        b"_objc_release" if objc => Import::Release,
        b"_objc_storeStrong" if objc => Import::StoreStrong,
        b"_getenv" if system => Import::Getenv,
        b"_atoi" if system => Import::Atoi,
        b"__XCTDescriptionForValue" if xctest => Import::Description,
        b"__XCTFailureFormat" if xctest => Import::Format,
        b"__XCTFailureHandler" if xctest => Import::Handler,
        b"_OBJC_CLASS_$_NSString" if foundation => Import::NSString,
        b"_OBJC_CLASS_$_NSValue" if foundation => Import::NSValue,
        b"___CFConstantStringClassReference" if cf => Import::StringClass,
        _ => Import::Opaque,
    })
}

fn walk_segment(
    image: &mut Image,
    index: usize,
    base: u64,
    record: &[u8],
    bindings: &[Import],
) -> Result<()> {
    let pages = usize::from(u16_at(record, 20));
    let page_size = u64::from(u16_at(record, 4));
    let format = u16_at(record, 6);
    require(
        matches!(format, 2 | 6),
        "unsupported chained pointer format",
    )?;
    require(
        matches!(page_size, 4096 | 16384) && read_u32(record, 16) == 0,
        "unsupported chained page layout",
    )?;
    let segment = &image.segments[index];
    let vm = segment.vm.clone();
    require(
        matches!(segment.name.as_str(), "__DATA" | "__DATA_CONST")
            && base.checked_add(read_u64(record, 8)) == Some(vm.start)
            && pages as u64 <= (vm.end - vm.start).div_ceil(page_size),
        "invalid chained segment mapping",
    )?;
    // PTR_64 stores preferred VM addresses. PTR_64_OFFSET stores image offsets.
    let target_base = if format == 2 { SLIDE } else { base };
    for page in 0..pages {
        let first = u16_at(record, 22 + 2 * page);
        if first == 0xffff {
            continue;
        }
        require(first & 0x8000 == 0, "multiple chains per page unsupported")?;
        let start = vm.start + page as u64 * page_size;
        let bounds = start..vm.end.min(start + page_size);
        walk_page(
            image,
            bounds,
            start + u64::from(first),
            target_base,
            bindings,
        )?;
    }
    Ok(())
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn walk_page(
    image: &mut Image,
    page: Range<u64>,
    mut addr: u64,
    base: u64,
    bindings: &[Import],
) -> Result<()> {
    loop {
        require(
            addr % 8 == 0 && contains(&page, addr, 8),
            "chained pointer outside aligned page slot",
        )?;
        require(
            image.rebases.len() + image.imports.len() < MAX_FIXUPS,
            "too many chained fixups",
        )?;
        let raw = image.word(addr)?;
        let next = (raw >> 51) & 0xfff;
        let payload = raw & ((1 << 51) - 1);
        if raw >> 63 == 0 {
            require(
                payload >> 36 == 0,
                "unsupported high or reserved chained rebase bits",
            )?;
            let target = base + payload;
            require(
                image.offset(target, 1).is_some(),
                "chained rebase target outside sections",
            )?;
            image.rebases.insert(addr);
            patch(image, addr, target)?;
        } else {
            require(
                payload >> 24 == 0,
                "unsupported chained bind addend or reserved bits",
            )?;
            let symbol = bindings
                .get(payload as usize)
                .ok_or("invalid chained bind ordinal")?;
            if image.purpose == super::Purpose::Execute {
                let section = match symbol {
                    Import::Case | Import::Metaclass | Import::NSObjectMeta | Import::Cache => {
                        "__objc_data"
                    }
                    Import::NSValue | Import::NSString => "__objc_classrefs",
                    Import::StringClass => "__cfstring",
                    _ => "__got",
                };
                require(
                    image.contains(section, addr, 8),
                    "invalid chained bind section",
                )?;
                if symbol.callable() {
                    image.gates.insert(symbol.token(), *symbol);
                }
                patch(image, addr, symbol.token())?;
            }
            image.imports.insert(addr, *symbol);
        }
        if next == 0 {
            return Ok(());
        }
        addr += next * 4;
    }
}

#[cfg(test)]
mod tests {
    use super::{binding, Import};

    #[test]
    fn binds_case_identity_to_its_declared_library() {
        let libraries: &[&[u8]] = &[
            b"/usr/lib/libobjc.A.dylib",
            b"@rpath/XCTest.framework/XCTest",
        ];
        let name = b"_OBJC_CLASS_$_XCTestCase\0";
        assert!(binding(2, name, libraries).unwrap() == Import::Case);
        assert!(binding(1, name, libraries).unwrap() == Import::Opaque);
        assert!(binding(0x102, name, libraries).unwrap() == Import::Opaque);
        assert!(binding(3, name, libraries).is_err());
    }
}
