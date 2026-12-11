use std::time::{Duration, Instant};

use crate::aarch64::signed_field;
use crate::interpreter::{read_data, stack_access, transfer_address, write_data, Cpu, Flow};
use crate::Instruction;

use super::{require, Image, Import, Method, Result};

const INSTANCE: u64 = 0x3000_0000;
const RETURN: u64 = 0x5000_0000;
const FAILURE: &str = "recordFailureWithDescription:inFile:atLine:expected:";

pub(super) fn execute(
    image: &Image,
    method: &Method<'_>,
    budget: u64,
    failures: &mut Vec<String>,
) -> Result<u64> {
    let deadline = Instant::now() + Duration::from_millis(250);
    let mut cpu = Cpu::new(RETURN);
    cpu.registers[0] = INSTANCE;
    cpu.registers[1] = method.sel;
    let mut pc = method.imp;
    // AAPCS64 leaves the condition flags unspecified at a public call boundary.
    let mut equal = None;
    for steps in 1..=budget {
        require(Instant::now() < deadline, "wall-clock limit (250 ms)")?;
        let flow = if pc == Import::Message.token() {
            let r = &cpu.registers;
            require(r[0] == INSTANCE, "unsupported message receiver")?;
            let selector = image.string(r[1], &["__objc_methname"])?;
            require(
                selector == FAILURE,
                &format!("unsupported selector {selector}"),
            )?;
            let desc = image.literal(r[2])?;
            let file = image.literal(r[3])?;
            failures.push(format!(
                "{file}:{}: {desc} (expected={})",
                r[4],
                r[5] as u8 != 0
            ));
            equal = None;
            Flow::Return(r[30])
        } else {
            if pc % 4 != 0 || !(image.contains("__text", pc, 4) || image.contains("__stubs", pc, 4))
            {
                return Err(format!("invalid guest code address {pc:#x}"));
            }
            let off = image.offset(pc, 4).ok_or("invalid instruction offset")?;
            let word = crate::macho::read_u32(&image.bytes, off);
            if let Some(instruction) = Instruction::decode(word) {
                cpu.step(instruction, pc, off, |addr| image.read(addr))
                    .map_err(|e| e.to_string())?
            } else {
                extra(&mut cpu, image, method, pc, off, word, &mut equal)?
            }
        };
        pc = match flow {
            Flow::Return(RETURN) => return Ok(steps),
            Flow::Next => pc + 4,
            Flow::Branch(addr) | Flow::Return(addr) => addr,
        };
    }
    Err(format!("instruction budget of {budget} exhausted"))
}

// Additional encodings for compiler-generated logic and the ARM64 message stub.
// Keep them private to this ABI so the freestanding decoder retains its contract.
fn extra(
    cpu: &mut Cpu,
    image: &Image,
    method: &Method<'_>,
    pc: u64,
    off: usize,
    word: u32,
    equal: &mut Option<bool>,
) -> Result<Flow> {
    let rd = (word & 31) as u8;
    let rn = ((word >> 5) & 31) as u8;
    let rel = |value, bits| pc.wrapping_add_signed(i64::from(signed_field(value, bits)) * 4);
    let unsupported = || format!("unsupported arm64 instruction {word:#010x} at {pc:#x}");
    let r = &mut cpu.registers;
    let mut flow = Flow::Next;
    match word {
        0xd503_201f => (), // NOP
        w if w & 0x9f00_0000 == 0x1000_0000 => {
            // ADR
            let imm = (((w >> 5) & 0x7ffff) << 2) | ((w >> 29) & 3);
            write_data(
                r,
                rd,
                pc.wrapping_add_signed(i64::from(signed_field(imm, 21))),
            );
        }
        w if matches!(w >> 24, 0x18 | 0x58) || w & 0xffc0_0000 == 0xf940_0000 => {
            // LDR literal W/X, or LDR X with unsigned scaled immediate.
            let addr = if w >> 24 == 0xf9 {
                transfer_address(r, rn, i64::from((w >> 10) & 4095) * 8, off)
                    .map_err(|e| e.to_string())?
            } else {
                rel(w >> 5, 19)
            };
            let value = if w >> 24 == 0x18 {
                image
                    .read(addr)
                    .copied()
                    .or_else(|| stack_access(&mut cpu.stack, addr).map(|v| *v))
                    .map(|v| u64::from(u32::from_le_bytes(v)))
            } else if addr == INSTANCE {
                Some(method.isa)
            } else {
                image
                    .read(addr)
                    .copied()
                    .or_else(|| stack_access(&mut cpu.stack, addr).map(|v| *v))
                    .map(u64::from_le_bytes)
            }
            .ok_or_else(|| format!("invalid guest load at {addr:#x}"))?;
            write_data(r, rd, value);
        }
        w if w & 0x7f80_001f == 0x7100_001f => {
            // CMP Wn/WSP or Xn/SP, immediate. Rn = 31 reads the stack pointer.
            let imm = ((w >> 10) & 4095) << (((w >> 22) & 1) * 12);
            *equal = Some(compare_equal(w, r[usize::from(rn)], u64::from(imm)));
        }
        w if w & 0x7f20_001f == 0x6b00_001f => {
            // CMP Wn, Wm or Xn, Xm (shifted register). Rn/Rm = 31 reads zero.
            let rm = ((w >> 16) & 31) as u8;
            let rhs = shift_compare_operand(w, read_data(r, rm)).ok_or_else(unsupported)?;
            *equal = Some(compare_equal(w, read_data(r, rn), rhs));
        }
        w if w & 0xff00_001e == 0x5400_0000 => {
            // B.EQ, B.NE
            if equal.ok_or("branch uses undefined condition flags")? != (w & 1 != 0) {
                flow = Flow::Branch(rel(w >> 5, 19));
            }
        }
        w if w >> 26 == 0b000101 => flow = Flow::Branch(rel(w, 26)), // B
        w if w & 0xffff_fc1f == 0xd61f_0000 => flow = Flow::Branch(read_data(r, rn)), // BR
        w if w >> 24 == 0x35 => {
            // CBNZ Wt
            if read_data(r, rd) as u32 != 0 {
                flow = Flow::Branch(rel(w >> 5, 19));
            }
        }
        w if w & 0x7e00_0000 == 0x3600_0000 => {
            // TBZ/TBNZ
            let bit = ((w >> 26) & 32) | ((w >> 19) & 31);
            if (read_data(r, rd) & (1 << bit) != 0) == (w & (1 << 24) != 0) {
                flow = Flow::Branch(rel(w >> 5, 14));
            }
        }
        w if w & 0xffe0_ffe0 == 0xaa00_03e0 => {
            // MOV Xd, Xm (ORR Xd, XZR, Xm)
            let value = read_data(r, ((w >> 16) & 31) as u8);
            write_data(r, rd, value);
        }
        w if rn == 31 && matches!(w & 0xffc0_0000, 0xa980_0000 | 0xa8c0_0000) => {
            // Stack prologue STP pre-index and epilogue LDP post-index. Reuse
            // the checked pair transfer and commit SP only after it succeeds.
            let load = w & (1 << 22) != 0;
            let rt2 = ((w >> 10) & 31) as u8;
            require(!load || rd != rt2, "overlapping pair load")?;
            let delta = (signed_field(w >> 15, 7) * 8) as i16;
            let sp = transfer_address(r, 31, i64::from(delta), off).map_err(|e| e.to_string())?;
            let pair = Instruction::PairTransfer {
                load,
                rt: rd,
                rt2,
                rn,
                offset: if load { 0 } else { delta },
            };
            cpu.step(pair, pc, off, |addr| image.read(addr))
                .map_err(|e| e.to_string())?;
            cpu.registers[31] = sp;
        }
        _ => return Err(unsupported()),
    }
    Ok(flow)
}

// SUBS to the zero register sets Z when subtraction at the operand width yields zero.
fn compare_equal(word: u32, lhs: u64, rhs: u64) -> bool {
    if word >> 31 == 0 {
        lhs as u32 == rhs as u32
    } else {
        lhs == rhs
    }
}

fn shift_compare_operand(word: u32, value: u64) -> Option<u64> {
    let shift = (word >> 22) & 3;
    let amount = (word >> 10) & 63;
    // Checked W shifts reject imm6[5]. Shift type 3 is unallocated.
    match (word >> 31, shift) {
        (0, 0) => (value as u32).checked_shl(amount).map(u64::from),
        (0, 1) => (value as u32).checked_shr(amount).map(u64::from),
        (0, 2) => (value as i32)
            .checked_shr(amount)
            .map(|v| u64::from(v as u32)),
        (1, 0) => Some(value << amount),
        (1, 1) => Some(value >> amount),
        (1, 2) => Some(((value as i64) >> amount) as u64),
        _ => None,
    }
}
