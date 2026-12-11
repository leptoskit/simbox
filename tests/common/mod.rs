#![allow(dead_code)]

use std::io;
use std::ops::Range;
use std::path::Path;
use std::process::Command;

pub const HEADER_SIZE: usize = 32;
pub const ENTRY_OFFSET: usize = 0x100;
pub const CODE_OFFSET: usize = 0x100;
pub const NCMDS_OFFSET: usize = 16;
pub const SIZEOFCMDS_OFFSET: usize = 20;
pub const CPUTYPE_OFFSET: usize = 4;
pub const FILETYPE_OFFSET: usize = 12;
pub const SEGMENT_COMMAND_OFFSET: usize = 32;
pub const SEGMENT_VMADDR_OFFSET: usize = SEGMENT_COMMAND_OFFSET + 24;
pub const SEGMENT_FILESIZE_OFFSET: usize = SEGMENT_COMMAND_OFFSET + 48;
pub const SEGMENT_INITPROT_OFFSET: usize = SEGMENT_COMMAND_OFFSET + 60;
pub const SECTION_OFFSET: usize = SEGMENT_COMMAND_OFFSET + 72;
pub const SECTION_FILEOFF_OFFSET: usize = SECTION_OFFSET + 48;
pub const SECOND_CODE_OFFSET: usize = 0x4040;
pub const SECOND_ENTRY_DISPLACEMENT: u64 = 0x8040;
pub const SECOND_SEGMENT_VMSIZE_OFFSET: usize = SEGMENT_COMMAND_OFFSET + 2 * 72 + 32;

const TEXT_VMADDR: u64 = 0x1_0000_0000;

pub const MOVZ_W0_5: u32 = 0x5280_00a0;
pub const ADD_W0_37: u32 = 0x1100_9400;
pub const RET: u32 = 0xd65f_03c0;

pub fn llvm_available() -> bool {
    // Nix sandboxes without LLVM still run the synthetic tests.
    for tool in ["clang", "ld64.lld"] {
        match Command::new(tool).arg("--version").output() {
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                eprintln!("skipping compiled C fixture: {tool} is unavailable");
                return false;
            }
            result => assert!(result.unwrap().status.success(), "{tool} --version failed"),
        }
    }
    true
}

pub fn link_stack_call(binary: &Path, input: u32, simulator: bool) {
    let (target, platform) = if simulator {
        ("arm64-apple-ios14.0-simulator", "ios-simulator")
    } else {
        ("arm64-apple-ios14.0", "ios")
    };
    let output = Command::new("clang")
        .env_remove("SDKROOT")
        .arg(format!("--target={target}"))
        .args([
            "-O1",
            "-fomit-frame-pointer",
            "-ffreestanding",
            "-fno-stack-protector",
            "-nostdlib",
            "-fuse-ld=lld",
            "-Wl,-e,_guest_entry",
        ])
        .arg(format!("-Wl,-platform_version,{platform},14.0,14.0"))
        .arg(format!("-DINPUT={input}"))
        .args(["tests/fixtures/stack_call.c", "-o"])
        .arg(binary)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{binary:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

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

pub fn executable_in_second_segment(instructions: &[u32]) -> Image {
    let pagezero = SEGMENT_COMMAND_OFFSET;
    let text = pagezero + 72;
    let second = text + 72;
    let main_command_offset = second + 72;
    let file_len = SECOND_CODE_OFFSET + instructions.len() * 4;
    let mut bytes = vec![0; file_len];

    write_header(&mut bytes, 4, 3 * 72 + 24);
    write_segment(
        &mut bytes,
        pagezero,
        "__PAGEZERO",
        0..TEXT_VMADDR,
        0..0,
        0,
        0,
    );
    write_segment(
        &mut bytes,
        text,
        "__TEXT",
        TEXT_VMADDR..TEXT_VMADDR + 0x4000,
        0..0x4000,
        5,
        0,
    );
    write_segment(
        &mut bytes,
        second,
        "__MORE",
        TEXT_VMADDR + 0x8000..TEXT_VMADDR + 0xc000,
        0x4000..file_len,
        5,
        0,
    );
    write_main(&mut bytes, main_command_offset, SECOND_ENTRY_DISPLACEMENT);
    write_instructions(&mut bytes, SECOND_CODE_OFFSET, instructions);

    Image {
        bytes,
        main_command_offset,
    }
}

fn build(instructions: &[u32], with_section: bool, trailing_bytes: usize) -> Image {
    let code_len = instructions.len() * 4;
    let file_len = CODE_OFFSET + code_len + trailing_bytes;
    let mut bytes = vec![0u8; file_len];
    let segment_cmdsize = 72 + if with_section { 80 } else { 0 };
    write_header(&mut bytes, 2, (segment_cmdsize + 24) as u32);
    write_segment(
        &mut bytes,
        SEGMENT_COMMAND_OFFSET,
        "__TEXT",
        TEXT_VMADDR..TEXT_VMADDR + 0x4000,
        0..file_len,
        5,
        u32::from(with_section),
    );

    let main_command_offset = SEGMENT_COMMAND_OFFSET + segment_cmdsize;
    if with_section {
        let section = SECTION_OFFSET;
        write_name(&mut bytes, section, "__text");
        write_name(&mut bytes, section + 16, "__TEXT");
        write_u64(&mut bytes, section + 32, TEXT_VMADDR + CODE_OFFSET as u64);
        write_u64(&mut bytes, section + 40, code_len as u64);
        write_u32(&mut bytes, section + 48, CODE_OFFSET as u32);
        write_u32(&mut bytes, section + 52, 2);
        write_u32(&mut bytes, section + 64, 0x8000_0400);
    }

    write_main(&mut bytes, main_command_offset, ENTRY_OFFSET as u64);
    write_instructions(&mut bytes, CODE_OFFSET, instructions);

    Image {
        bytes,
        main_command_offset,
    }
}

fn write_header(bytes: &mut [u8], ncmds: u32, sizeofcmds: u32) {
    write_u32(bytes, 0, 0xfeed_facf);
    write_u32(bytes, CPUTYPE_OFFSET, 0x0100_000c);
    write_u32(bytes, FILETYPE_OFFSET, 2);
    write_u32(bytes, NCMDS_OFFSET, ncmds);
    write_u32(bytes, SIZEOFCMDS_OFFSET, sizeofcmds);
}

fn write_segment(
    bytes: &mut [u8],
    offset: usize,
    name: &str,
    vm_range: Range<u64>,
    file_range: Range<usize>,
    protection: u32,
    nsects: u32,
) {
    write_u32(bytes, offset, 0x19);
    write_u32(bytes, offset + 4, 72 + 80 * nsects);
    write_name(bytes, offset + 8, name);
    write_u64(bytes, offset + 24, vm_range.start);
    write_u64(bytes, offset + 32, vm_range.end - vm_range.start);
    write_u64(bytes, offset + 40, file_range.start as u64);
    write_u64(bytes, offset + 48, file_range.len() as u64);
    write_u32(bytes, offset + 56, protection);
    write_u32(bytes, offset + 60, protection);
    write_u32(bytes, offset + 64, nsects);
}

fn write_main(bytes: &mut [u8], offset: usize, entry: u64) {
    write_u32(bytes, offset, 0x8000_0028);
    write_u32(bytes, offset + 4, 24);
    write_u64(bytes, offset + 8, entry);
}

fn write_instructions(bytes: &mut [u8], offset: usize, instructions: &[u32]) {
    for (index, word) in instructions.iter().enumerate() {
        write_u32(bytes, offset + index * 4, *word);
    }
}

pub fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

pub fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

pub fn write_name(bytes: &mut [u8], offset: usize, name: &str) {
    let raw = name.as_bytes();
    bytes[offset..offset + raw.len()].copy_from_slice(raw);
}
