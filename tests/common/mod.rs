#![allow(dead_code)]

pub const HEADER_SIZE: usize = 32;
pub const ENTRY_OFFSET: usize = 0x100;
pub const CODE_OFFSET: usize = 0x100;
pub const NCMDS_OFFSET: usize = 16;
pub const SIZEOFCMDS_OFFSET: usize = 20;
pub const CPUTYPE_OFFSET: usize = 4;
pub const FILETYPE_OFFSET: usize = 12;
pub const SEGMENT_COMMAND_OFFSET: usize = 32;
pub const SEGMENT_FILESIZE_OFFSET: usize = SEGMENT_COMMAND_OFFSET + 48;
pub const SEGMENT_INITPROT_OFFSET: usize = SEGMENT_COMMAND_OFFSET + 60;
pub const SECTION_OFFSET: usize = SEGMENT_COMMAND_OFFSET + 72;
pub const SECTION_FILEOFF_OFFSET: usize = SECTION_OFFSET + 48;

pub const MOVZ_W0_5: u32 = 0x5280_00a0;
pub const ADD_W0_37: u32 = 0x1100_9400;
pub const RET: u32 = 0xd65f_03c0;

pub struct Image {
    pub bytes: Vec<u8>,
    pub main_command_offset: usize,
}

impl Image {
    pub fn set_entry(&mut self, entry: u64) {
        write_u64(&mut self.bytes, self.main_command_offset + 8, entry);
    }
}

pub fn executable(instructions: &[u32]) -> Image {
    build(instructions, true, 0)
}

pub fn executable_without_section(instructions: &[u32], trailing_bytes: usize) -> Image {
    build(instructions, false, trailing_bytes)
}

fn build(instructions: &[u32], with_section: bool, trailing_bytes: usize) -> Image {
    let code_len = instructions.len() * 4;
    let file_len = CODE_OFFSET + code_len + trailing_bytes;
    let mut bytes = vec![0u8; file_len];
    let segment_cmdsize = 72 + if with_section { 80 } else { 0 };
    let sizeofcmds = segment_cmdsize + 24;

    write_u32(&mut bytes, 0, 0xfeed_facf);
    write_u32(&mut bytes, CPUTYPE_OFFSET, 0x0100_000c);
    write_u32(&mut bytes, FILETYPE_OFFSET, 2);
    write_u32(&mut bytes, NCMDS_OFFSET, 2);
    write_u32(&mut bytes, SIZEOFCMDS_OFFSET, sizeofcmds as u32);

    let segment = SEGMENT_COMMAND_OFFSET;
    write_u32(&mut bytes, segment, 0x19);
    write_u32(&mut bytes, segment + 4, segment_cmdsize as u32);
    write_name(&mut bytes, segment + 8, "__TEXT");
    write_u64(&mut bytes, segment + 24, 0x1_0000_0000);
    write_u64(&mut bytes, segment + 32, 0x4000);
    write_u64(&mut bytes, segment + 40, 0);
    write_u64(&mut bytes, segment + 48, file_len as u64);
    write_u32(&mut bytes, segment + 56, 5);
    write_u32(&mut bytes, segment + 60, 5);
    write_u32(&mut bytes, segment + 64, u32::from(with_section));

    let main_command_offset = segment + segment_cmdsize;
    if with_section {
        let section = SECTION_OFFSET;
        write_name(&mut bytes, section, "__text");
        write_name(&mut bytes, section + 16, "__TEXT");
        write_u64(&mut bytes, section + 32, 0x1_0000_0000 + CODE_OFFSET as u64);
        write_u64(&mut bytes, section + 40, code_len as u64);
        write_u32(&mut bytes, section + 48, CODE_OFFSET as u32);
        write_u32(&mut bytes, section + 52, 2);
        write_u32(&mut bytes, section + 64, 0x8000_0400);
    }

    write_u32(&mut bytes, main_command_offset, 0x8000_0028);
    write_u32(&mut bytes, main_command_offset + 4, 24);
    write_u64(&mut bytes, main_command_offset + 8, ENTRY_OFFSET as u64);

    for (index, word) in instructions.iter().enumerate() {
        write_u32(&mut bytes, CODE_OFFSET + index * 4, *word);
    }

    Image {
        bytes,
        main_command_offset,
    }
}

pub fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

pub fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_name(bytes: &mut [u8], offset: usize, name: &str) {
    let raw = name.as_bytes();
    bytes[offset..offset + raw.len()].copy_from_slice(raw);
}
