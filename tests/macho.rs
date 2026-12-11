mod common;

use common::executable;
use common::executable_without_section;
use common::write_u32;
use common::write_u64;
use common::ADD_W0_37;
use common::CODE_OFFSET;
use common::CPUTYPE_OFFSET;
use common::ENTRY_OFFSET;
use common::FILETYPE_OFFSET;
use common::HEADER_SIZE;
use common::MOVZ_W0_5;
use common::NCMDS_OFFSET;
use common::RET;
use common::SECTION_FILEOFF_OFFSET;
use common::SEGMENT_FILESIZE_OFFSET;
use common::SEGMENT_INITPROT_OFFSET;
use common::SIZEOFCMDS_OFFSET;
use simbox::Error;
use simbox::Instruction;
use simbox::Program;
use simbox::RunOptions;
use simbox::Width;

#[test]
fn executes_movz_add_ret() {
    let image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    let program = Program::load(&image.bytes).unwrap();

    assert_eq!(program.entry_offset(), ENTRY_OFFSET);
    assert_eq!(program.segment_name(), "__TEXT");
    assert_eq!(program.section_name(), Some("__text"));
    assert_eq!(program.instruction_slots(), 3);

    let execution = program.execute().unwrap();
    assert_eq!(execution.return_value, 42);
    assert_eq!(execution.steps, 3);
    assert_eq!(execution.entry_offset, ENTRY_OFFSET);
    assert_eq!(execution.text_end, CODE_OFFSET + 12);
}

#[test]
fn traces_each_executed_instruction() {
    let image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    let program = Program::load(&image.bytes).unwrap();
    let mut trace = Vec::new();

    let execution = program
        .execute_with(RunOptions::default(), |step| trace.push(step))
        .unwrap();

    assert_eq!(execution.return_value, 42);
    assert_eq!(trace.len(), 3);
    assert_eq!(
        trace[0],
        simbox::Step {
            offset: ENTRY_OFFSET,
            instruction: Instruction::Movz {
                width: Width::W32,
                rd: 0,
                imm16: 5,
                shift: 0,
            },
        }
    );
    assert_eq!(trace[1].offset, ENTRY_OFFSET + 4);
    assert_eq!(trace[2].offset, ENTRY_OFFSET + 8);
    assert_eq!(trace[2].instruction, Instruction::Ret);
}

#[test]
fn executes_shifted_32_bit_immediates() {
    let image = executable(&[0x52a2_4680, 0x1115_9c00, RET]);
    let execution = Program::load(&image.bytes).unwrap().execute().unwrap();
    assert_eq!(execution.return_value, 0x1234_0567);
}

#[test]
fn executes_64_bit_registers() {
    let image = executable(&[0xd2c0_0021, 0x9100_0420, RET]);
    let execution = Program::load(&image.bytes).unwrap().execute().unwrap();
    assert_eq!(execution.return_value, 0x1_0000_0001);
}

#[test]
fn wraps_and_zero_extends_32_bit_addition() {
    let image = executable(&[0x52bf_ffe0, 0x117f_fc00, RET]);
    let execution = Program::load(&image.bytes).unwrap().execute().unwrap();
    assert_eq!(execution.return_value, 0x00fe_f000);
}

#[test]
fn applies_add_immediate_shift() {
    let image = executable(&[0x5280_0020, 0x1140_0400, RET]);
    let execution = Program::load(&image.bytes).unwrap().execute().unwrap();
    assert_eq!(execution.return_value, 4097);
}

#[test]
fn executes_segment_without_section_metadata() {
    let image = executable_without_section(&[MOVZ_W0_5, ADD_W0_37, RET], 0);
    let program = Program::load(&image.bytes).unwrap();
    assert_eq!(program.section_name(), None);
    assert_eq!(program.execute().unwrap().return_value, 42);
}

#[test]
fn rejects_unsupported_instruction_with_offset() {
    let image = executable(&[MOVZ_W0_5, 0x0000_0000, RET]);
    let program = Program::load(&image.bytes).unwrap();
    assert_eq!(
        program.execute().unwrap_err(),
        Error::UnsupportedInstruction {
            offset: (ENTRY_OFFSET + 4) as u64,
            word: 0,
        }
    );
}

#[test]
fn rejects_move_not() {
    let image = executable(&[0x1280_0000, RET]);
    let program = Program::load(&image.bytes).unwrap();
    assert_eq!(
        program.execute().unwrap_err(),
        Error::UnsupportedInstruction {
            offset: ENTRY_OFFSET as u64,
            word: 0x1280_0000,
        }
    );
}

#[test]
fn rejects_fallthrough_without_ret() {
    let image = executable(&[MOVZ_W0_5, ADD_W0_37]);
    let program = Program::load(&image.bytes).unwrap();
    assert_eq!(
        program.execute().unwrap_err(),
        Error::FellOffText {
            offset: (ENTRY_OFFSET + 8) as u64,
            text_end: (CODE_OFFSET + 8) as u64,
        }
    );
}

#[test]
fn rejects_partial_instruction_at_end_of_text() {
    let image = executable_without_section(&[MOVZ_W0_5, ADD_W0_37], 2);
    let program = Program::load(&image.bytes).unwrap();
    assert_eq!(
        program.execute().unwrap_err(),
        Error::TruncatedInstruction {
            offset: (ENTRY_OFFSET + 8) as u64,
            text_end: (CODE_OFFSET + 10) as u64,
        }
    );
}

#[test]
fn reports_instruction_budget() {
    let image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    let program = Program::load(&image.bytes).unwrap();
    assert_eq!(
        program
            .execute_with(RunOptions { max_steps: 2 }, |_| {})
            .unwrap_err(),
        Error::StepLimitExceeded {
            limit: 2,
            offset: (ENTRY_OFFSET + 8) as u64,
        }
    );
}

#[test]
fn rejects_empty_input() {
    assert_eq!(Program::load(&[]).unwrap_err(), Error::EmptyInput);
}

#[test]
fn rejects_partial_magic() {
    assert_eq!(
        Program::load(&[0xcf, 0xfa, 0xed]).unwrap_err(),
        Error::TruncatedHeader {
            needed: 4,
            available: 3,
        }
    );
}

#[test]
fn rejects_unknown_magic() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    image.bytes[..4].copy_from_slice(&0x1234_5678u32.to_le_bytes());
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::UnsupportedContainer {
            magic: 0x1234_5678,
            description: "not a Mach-O image",
        }
    );
}

#[test]
fn rejects_fat_binary() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    image.bytes[..4].copy_from_slice(&[0xca, 0xfe, 0xba, 0xbe]);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::UnsupportedContainer {
            magic: 0xbeba_feca,
            description: "fat/universal Mach-O is not supported",
        }
    );
}

#[test]
fn rejects_32_bit_macho() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    image.bytes[..4].copy_from_slice(&[0xce, 0xfa, 0xed, 0xfe]);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::UnsupportedContainer {
            magic: 0xfeed_face,
            description: "32-bit little-endian Mach-O is not supported",
        }
    );
}

#[test]
fn rejects_big_endian_macho() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    image.bytes[..4].copy_from_slice(&[0xfe, 0xed, 0xfa, 0xcf]);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::UnsupportedContainer {
            magic: 0xcffa_edfe,
            description: "64-bit big-endian Mach-O is not supported",
        }
    );
}

#[test]
fn rejects_truncated_header() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    image.bytes.truncate(16);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::TruncatedHeader {
            needed: HEADER_SIZE,
            available: 16,
        }
    );
}

#[test]
fn rejects_non_arm64_cpu() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    write_u32(&mut image.bytes, CPUTYPE_OFFSET, 0x0100_0007);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::UnsupportedCpuType {
            cputype: 0x0100_0007,
        }
    );
}

#[test]
fn rejects_non_executable_file_type() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    write_u32(&mut image.bytes, FILETYPE_OFFSET, 6);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::UnsupportedFileType { filetype: 6 }
    );
}

#[test]
fn rejects_truncated_load_commands() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    let commands_end = HEADER_SIZE + 176;
    image.bytes.truncate(commands_end - 1);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::TruncatedLoadCommands {
            declared_end: commands_end as u64,
            file_len: (commands_end - 1) as u64,
        }
    );
}

#[test]
fn rejects_short_load_command_size() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    let offset = image.main_command_offset;
    write_u32(&mut image.bytes, offset + 4, 4);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::InvalidLoadCommand {
            index: 1,
            offset: offset as u64,
            reason: "cmdsize is smaller than 8",
        }
    );
}

#[test]
fn rejects_short_main_command() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    let offset = image.main_command_offset;
    write_u32(&mut image.bytes, offset + 4, 16);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::InvalidLoadCommand {
            index: 1,
            offset: offset as u64,
            reason: "LC_MAIN is shorter than 24 bytes",
        }
    );
}

#[test]
fn rejects_command_count_past_command_region() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    write_u32(&mut image.bytes, NCMDS_OFFSET, 3);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::InvalidLoadCommand {
            index: 2,
            offset: (HEADER_SIZE + 176) as u64,
            reason: "truncated command header",
        }
    );
}

#[test]
fn rejects_missing_main_command() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    write_u32(&mut image.bytes, image.main_command_offset, 0x1234_5678);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::MissingLoadCommand("LC_MAIN")
    );
}

#[test]
fn rejects_segment_past_end_of_file() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    let file_len = image.bytes.len() as u64;
    write_u64(&mut image.bytes, SEGMENT_FILESIZE_OFFSET, file_len + 1);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::TruncatedSegment {
            name: "__TEXT".to_string(),
            fileoff: 0,
            filesize: file_len + 1,
            file_len,
        }
    );
}

#[test]
fn rejects_section_outside_segment() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    write_u32(&mut image.bytes, SECTION_FILEOFF_OFFSET, 0x1000);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::InvalidSection {
            segment: "__TEXT".to_string(),
            section: "__text".to_string(),
            reason: "file range exceeds the image",
        }
    );
}

#[test]
fn rejects_entry_past_end_of_file() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    let file_len = image.bytes.len() as u64;
    image.set_entry(file_len);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::EntryOutOfBounds {
            entry: file_len,
            file_len,
        }
    );
}

#[test]
fn rejects_unaligned_entry() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    image.set_entry((ENTRY_OFFSET + 2) as u64);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::UnalignedEntry {
            entry: (ENTRY_OFFSET + 2) as u64,
        }
    );
}

#[test]
fn rejects_entry_outside_executable_segment() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    write_u32(&mut image.bytes, SEGMENT_INITPROT_OFFSET, 1);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::EntryNotExecutable {
            entry: ENTRY_OFFSET as u64,
        }
    );
}

#[test]
fn rejects_entry_outside_instruction_section() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    image.set_entry(0x80);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::EntryOutsideInstructions { entry: 0x80 }
    );
}

#[test]
fn rejects_entry_with_no_complete_instruction() {
    let image = executable_without_section(&[], 2);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::TruncatedInstruction {
            offset: ENTRY_OFFSET as u64,
            text_end: (ENTRY_OFFSET + 2) as u64,
        }
    );
}

#[test]
fn rejects_command_sizes_that_do_not_fill_region() {
    let mut image = executable(&[MOVZ_W0_5, ADD_W0_37, RET]);
    write_u32(&mut image.bytes, SIZEOFCMDS_OFFSET, 184);
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::InvalidLoadCommand {
            index: 2,
            offset: (HEADER_SIZE + 176) as u64,
            reason: "load command sizes do not match sizeofcmds",
        }
    );
}
