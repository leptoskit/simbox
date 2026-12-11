mod common;

use common::{
    executable_in_second_segment, executable_without_section, write_u32, write_u64, Image,
    ENTRY_OFFSET, RET, SECOND_CODE_OFFSET, SEGMENT_COMMAND_OFFSET, SEGMENT_VMADDR_OFFSET,
};
use simbox::{Error, Program};

const TEXT_COMMAND: usize = SEGMENT_COMMAND_OFFSET + 72;
const CODE_COMMAND: usize = TEXT_COMMAND + 72;
const DATA_OFFSET: usize = 0x3ffc;
const DATA_ADDRESS: u64 = 0x1_0000_3ffc;
const ADRP_X8_BACK_FIVE_PAGES: u32 = 0xf0ff_ffc8;
const LDR_W0_LAST_WORD: u32 = 0xb94f_fd00; // ldr w0, [x8, #4092]
const STR_W0_LAST_WORD: u32 = 0xb90f_fd00; // str w0, [x8, #4092]

fn lookup_image(transfer: u32) -> Image {
    let mut image = executable_in_second_segment(&[ADRP_X8_BACK_FIVE_PAGES, transfer, RET]);
    write_u32(&mut image.bytes, TEXT_COMMAND + 60, 1); // read-only initial protection
    write_u32(&mut image.bytes, DATA_OFFSET, 0xfedc_ba98);
    image
}

fn run(image: &Image) -> Result<u64, Error> {
    Ok(Program::load(&image.bytes)?.execute()?.return_value)
}

#[test]
fn loads_last_file_backed_word_in_a_separate_read_only_segment() {
    assert_eq!(run(&lookup_image(LDR_W0_LAST_WORD)), Ok(0xfedc_ba98));
}

#[test]
fn loads_through_a_segment_with_a_nonzero_file_offset() {
    let mut image = executable_in_second_segment(&[
        0xb000_0008, // adrp x8, #4096
        0xb940_0100, // ldr w0, [x8]
        RET,
    ]);
    image.bytes.resize(0x5004, 0);
    write_u64(&mut image.bytes, CODE_COMMAND + 48, 0x1004);
    write_u32(&mut image.bytes, 0x5000, 0x1234_5678);
    assert_eq!(run(&image), Ok(0x1234_5678));
}

#[test]
fn rejects_reads_without_permission_or_complete_vm_and_file_backing() {
    let mut unreadable = lookup_image(LDR_W0_LAST_WORD);
    // maxprot stays readable; initprot controls access.
    write_u32(&mut unreadable.bytes, TEXT_COMMAND + 60, 4);
    let invalid = Err(Error::InvalidMemoryAccess {
        offset: (SECOND_CODE_OFFSET + 4) as u64,
        address: DATA_ADDRESS,
        size: 4,
    });
    assert_eq!(run(&unreadable), invalid);

    for (field, bound) in [
        (48, DATA_OFFSET),     // fully unbacked virtual tail
        (48, DATA_OFFSET + 2), // partially backed
        (32, DATA_OFFSET + 2), // bytes exist past the segment's VM range
    ] {
        let mut image = lookup_image(LDR_W0_LAST_WORD);
        write_u64(&mut image.bytes, TEXT_COMMAND + field, bound as u64);
        assert_eq!(run(&image), invalid);
    }
}

#[test]
fn rejects_a_word_split_between_adjacent_readable_segments() {
    let mut image = executable_in_second_segment(&[
        0xf0ff_ffe8, // adrp x8, #-4096
        0x913f_f908, // add x8, x8, #4094
        0xb940_0100, // ldr w0, [x8]
        RET,
    ]);
    write_u64(&mut image.bytes, CODE_COMMAND + 24, 0x1_0000_4000);
    image.set_entry(0x4040);

    assert_eq!(
        run(&image),
        Err(Error::InvalidMemoryAccess {
            offset: (SECOND_CODE_OFFSET + 8) as u64,
            address: DATA_ADDRESS + 2,
            size: 4,
        })
    );
}

#[test]
fn rejects_image_stores_even_with_write_permission() {
    for protection in [1, 3] {
        let mut image = lookup_image(STR_W0_LAST_WORD);
        write_u32(&mut image.bytes, TEXT_COMMAND + 56, protection);
        write_u32(&mut image.bytes, TEXT_COMMAND + 60, protection);
        assert_eq!(
            run(&image),
            Err(Error::InvalidMemoryAccess {
                offset: (SECOND_CODE_OFFSET + 4) as u64,
                address: DATA_ADDRESS,
                size: 4,
            })
        );
    }
}

#[test]
fn rejects_wrapping_guest_address_calculations() {
    let mut image = executable_without_section(&[0xf0ff_ffe8, RET], 0); // adrp x8, #-4096
    write_u64(&mut image.bytes, SEGMENT_VMADDR_OFFSET, 0);
    assert_eq!(
        run(&image),
        Err(Error::AddressOverflow {
            offset: ENTRY_OFFSET as u64,
            base: 0,
            displacement: -4096,
        })
    );

    let image = executable_without_section(
        &[
            0xd100_0508, // sub x8, x8, #1
            0xb940_0500, // ldr w0, [x8, #4]
            RET,
        ],
        0,
    );
    assert_eq!(
        run(&image),
        Err(Error::AddressOverflow {
            offset: (ENTRY_OFFSET + 4) as u64,
            base: u64::MAX,
            displacement: 4,
        })
    );
}

#[test]
fn rejects_conflicting_segment_mappings() {
    let mut image = lookup_image(LDR_W0_LAST_WORD);
    write_u64(&mut image.bytes, TEXT_COMMAND + 32, 0x8001);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::SegmentOverlap {
            first: "__TEXT".into(),
            second: "__MORE".into(),
        }
    );

    let mut image = lookup_image(LDR_W0_LAST_WORD);
    write_u64(&mut image.bytes, CODE_COMMAND + 40, 0);
    write_u64(&mut image.bytes, CODE_COMMAND + 48, 0x4000);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::AmbiguousHeaderMapping
    );
}

#[test]
fn rejects_segments_that_map_the_file_to_the_high_end_of_the_vm_range() {
    let mut image = lookup_image(LDR_W0_LAST_WORD);
    write_u32(&mut image.bytes, TEXT_COMMAND + 68, 1);
    assert!(matches!(
        Program::load(&image.bytes),
        Err(Error::InvalidLoadCommand {
            reason: "high virtual memory segment mappings are unsupported",
            ..
        }),
    ));
}
