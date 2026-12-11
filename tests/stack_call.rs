mod common;

use common::{executable, executable_in_second_segment, Image, ENTRY_OFFSET, RET};
use simbox::{Error, Instruction, Program, RunOptions};
use std::{fs, io, process::Command};

const STACK_END: u64 = 0x7fff_0001_0000;

fn run(words: &[u32]) -> Result<u64, Error> {
    Ok(Program::load(&executable(words).bytes)?
        .execute()?
        .return_value)
}

#[test]
fn llvm_compiled_c_calls_helper_and_branches_on_stack_data() {
    // As with the assembly fixture, the Rust suite also runs in packages without LLVM.
    for tool in ["clang", "ld64.lld"] {
        match Command::new(tool).arg("--version").output() {
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                eprintln!("skipping compiled C fixture: {tool} is unavailable");
                return;
            }
            result => assert!(result.unwrap().status.success(), "{tool} --version failed"),
        }
    }
    let out = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stack-call-{}", std::process::id()));
    fs::create_dir_all(&out).unwrap();
    let binary = out.join("guest");

    for (input, expected, expected_stores) in [(5, 13, 2), (0, 1, 1)] {
        let output = Command::new("clang")
            .args([
                "--target=arm64-apple-ios14.0-simulator",
                "-O1",
                "-fomit-frame-pointer",
                "-ffreestanding",
                "-fno-stack-protector",
                "-nostdlib",
                "-fuse-ld=lld",
                "-Wl,-e,_guest_entry",
                "-Wl,-platform_version,ios-simulator,14.0,14.0",
            ])
            .arg(format!("-DINPUT={input}"))
            .args(["tests/fixtures/stack_call.c", "-o"])
            .arg(&binary)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let bytes = fs::read(&binary).unwrap();
        let program = Program::load(&bytes).unwrap();
        let mut trace = Vec::new();
        let result = program
            .execute_with(RunOptions::default(), |s| trace.push(s.instruction))
            .unwrap();
        assert_eq!(result.return_value, expected);
        assert_eq!(result.steps as usize, trace.len());
        assert!(trace
            .iter()
            .any(|i| matches!(i, Instruction::BranchLink { .. })));
        assert!(trace
            .iter()
            .any(|i| matches!(i, Instruction::CompareBranchZero { .. })));
        assert!(trace
            .iter()
            .any(|i| matches!(i, Instruction::WordTransfer { load: true, .. })));
        assert_eq!(
            trace
                .iter()
                .filter(|i| matches!(i, Instruction::WordTransfer { load: false, .. }))
                .count(),
            expected_stores
        );
        assert_eq!(trace.iter().filter(|i| **i == Instruction::Ret).count(), 2);
    }
    fs::remove_dir_all(out).unwrap();
}

#[test]
fn link_register_is_the_next_guest_virtual_address() {
    let image = executable_in_second_segment(&[
        0xa93f_7bfd, // stp x29, x30, [sp, #-16]
        0x9400_0003, // bl helper
        0xa97f_7bfd, // ldp x29, x30, [sp, #-16]
        RET,
        0x9100_03c0, // helper: add x0, x30, #0
        RET,
    ]);
    let mut offsets = Vec::new();
    let result = Program::load(&image.bytes)
        .unwrap()
        .execute_with(RunOptions::default(), |s| offsets.push(s.offset))
        .unwrap();
    assert_eq!(result.return_value, 0x1_0000_8048);
    assert_eq!(offsets, [0x4040, 0x4044, 0x4050, 0x4054, 0x4048, 0x404c]);
}

#[test]
fn taken_branches_require_a_complete_aligned_instruction_in_text() {
    let start = 0x1_0000_0100;
    for (words, offset, address) in [
        (vec![0x97ff_ffff], 0, start - 4), // BL just before __text
        (vec![0x3400_0020], 0, start + 4), // CBZ just after __text
        (vec![0xd280_007e, RET], 4, 3),    // RET to an unaligned X30
    ] {
        assert_eq!(
            run(&words),
            Err(Error::InvalidBranch {
                offset: (ENTRY_OFFSET + offset) as u64,
                address,
            })
        );
    }
    let Image { bytes, .. } = common::executable_without_section(&[0x9400_0001], 2);
    assert!(matches!(
        Program::load(&bytes).unwrap().execute(),
        Err(Error::InvalidBranch { .. })
    ));
}

#[test]
fn backward_branch_loop_consumes_one_step_per_instruction() {
    let words = [0x5280_00a0, 0x34ff_ffff]; // movz w0, #5; cbz wzr, .-4
    let image = executable(&words);
    let program = Program::load(&image.bytes).unwrap();
    let mut offsets = Vec::new();
    let err = program
        .execute_with(RunOptions { max_steps: 3 }, |s| offsets.push(s.offset))
        .unwrap_err();
    assert_eq!(offsets, [ENTRY_OFFSET, ENTRY_OFFSET + 4, ENTRY_OFFSET]);
    assert_eq!(
        err,
        Error::StepLimitExceeded {
            limit: 3,
            offset: (ENTRY_OFFSET + 4) as u64
        }
    );
}

#[test]
fn w_registers_zero_register_and_sp_have_distinct_semantics() {
    assert_eq!(
        run(&[
            0xd2c0_0020, // movz x0, #1, lsl #32
            0x3400_0040, // cbz w0, .+8 (ignores high half)
            0,
            RET,
        ]),
        Ok(1 << 32)
    );
    assert_eq!(
        run(&[
            0xd280_013f, // movz xzr, #9 (discard)
            0x9100_03e0, // add x0, sp, #0
            RET,
        ]),
        Ok(STACK_END)
    );
    assert_eq!(
        run(&[
            0x1100_03e0, // add w0, wsp, #0
            0x1100_081f, // add wsp, w0, #2
            0x9100_03e0, // add x0, sp, #0
            RET,
        ]),
        Ok(0x1_0002)
    );
}

#[test]
fn pair_offsets_and_word_loads_share_little_endian_stack_bytes() {
    assert_eq!(
        run(&[
            0xd2d5_79a8, // movz x8, #0xabcd, lsl #32
            0xa93f_7fe8, // stp x8, xzr, [sp, #-16]
            0xa97f_07e0, // ldp x0, x1, [sp, #-16]
            0xd100_43ff, // sub sp, sp, #16
            0xb940_07e0, // ldr w0, [sp, #4] (clears upper half)
            RET,
        ]),
        Ok(0xabcd)
    );
}

#[test]
fn every_byte_of_each_transfer_must_be_inside_the_guest_stack() {
    for (words, address, size) in [
        (vec![0xb940_03ff], STACK_END, 4), // ldr wzr, [sp] still accesses memory
        (vec![0xd100_0fe0, 0xb900_0000], STACK_END - 3, 4), // str crossing upper bound
        (
            vec![0xd140_43e0, 0xd100_0400, 0xb940_0000],
            STACK_END - 65537,
            4,
        ),
        (vec![0xa93f_fbfd], STACK_END - 8, 16), // second half of STP outside
        (vec![0xa97f_fbfd], STACK_END - 8, 16), // second half of LDP outside
        (vec![0xb940_0000], 0, 4),              // null data pointer
    ] {
        assert_eq!(
            run(&words),
            Err(Error::InvalidMemoryAccess {
                offset: (ENTRY_OFFSET + (words.len() - 1) * 4) as u64,
                address,
                size,
            })
        );
    }
    assert_eq!(
        run(&[0xd100_07ff, 0xb940_03ff]),
        Err(Error::UnalignedStackPointer {
            offset: (ENTRY_OFFSET + 4) as u64,
            sp: STACK_END - 1,
        })
    );
}

#[test]
fn rejects_image_with_virtual_segment_overlapping_reserved_stack() {
    let mut image = common::executable_without_section(&[RET], 0);
    common::write_u64(
        &mut image.bytes,
        common::SEGMENT_VMADDR_OFFSET,
        STACK_END - 16,
    );
    assert_eq!(
        Program::load(&image.bytes).unwrap_err(),
        Error::StackOverlap
    );
}
