use std::time::{Duration, Instant};

use crate::aarch64::signed_field;
use crate::interpreter::{read_data, stack_access, transfer_address, write_data, Cpu, Flow};
use crate::{Error, Instruction};

use super::runtime::{Environment, Runtime, INSTANCE, LABEL_BASE};
use super::{require, Application, Image, Method, MethodResult, Result};

const RETURN: u64 = 0x5000_0000;

pub(super) fn execute(
    image: &Image,
    method: &Method<'_>,
    budget: u64,
    env: &Environment,
    app: Option<&dyn Application>,
    failures: &mut Vec<String>,
) -> MethodResult<u64> {
    let mut runtime = Runtime::new(app);
    // The native session also has a deadline covering blocking provider operations.
    let timeout = if app.is_some() {
        Duration::from_secs(30)
    } else {
        Duration::from_millis(250)
    };
    let result = interpret(image, method, budget, env, failures, &mut runtime, timeout);
    runtime.close()?;
    result
}

fn interpret(
    image: &Image,
    method: &Method<'_>,
    budget: u64,
    env: &Environment,
    failures: &mut Vec<String>,
    runtime: &mut Runtime<'_>,
    timeout: Duration,
) -> MethodResult<u64> {
    let deadline = Instant::now() + timeout;
    let mut cpu = Cpu::new(RETURN);
    cpu.registers[0] = INSTANCE;
    cpu.registers[1] = method.sel;
    let mut pc = method.imp;
    // AAPCS64 leaves the condition flags unspecified at a public call boundary.
    let mut equal = None;
    for steps in 1..=budget {
        require(Instant::now() < deadline, "method wall-clock limit")?;
        let flow = if let Some(import) = image.gates.get(&pc) {
            runtime.dispatch(*import, &mut cpu, image, env, failures)?;
            equal = None;
            Flow::Return(cpu.registers[30])
        } else {
            if pc % 4 != 0
                || !(image.contains("__text", pc, 4)
                    || image.contains("__stubs", pc, 4)
                    || image.contains("__objc_stubs", pc, 4))
            {
                return Err(format!("invalid guest code address {pc:#x}").into());
            }
            let memory = Memory {
                image,
                env,
                isa: method.isa.to_le_bytes(),
                labels: &runtime.label_bytes,
            };
            let off = image.offset(pc, 4).ok_or("invalid instruction offset")?;
            let word = crate::macho::read_u32(&image.bytes, off);
            if let Some(instruction) = Instruction::decode(word) {
                cpu.step(instruction, pc, off, |addr| memory.read(addr))
                    .map_err(|e| e.to_string())?
            } else {
                extra(&mut cpu, &memory, pc, off, word, &mut equal)?
            }
        };
        pc = match flow {
            Flow::Return(RETURN) => {
                runtime.finish(&cpu)?;
                return Ok(steps);
            }
            Flow::Next => pc + 4,
            Flow::Branch(addr) | Flow::Return(addr) => addr,
        };
    }
    Err(format!("instruction budget of {budget} exhausted").into())
}

struct Memory<'a> {
    image: &'a Image,
    env: &'a Environment,
    isa: [u8; 8],
    labels: &'a [u8],
}

impl Memory<'_> {
    fn read<const N: usize>(&self, addr: u64) -> Option<&[u8; N]> {
        if (INSTANCE..INSTANCE + 8).contains(&addr) {
            return self.isa[(addr - INSTANCE) as usize..]
                .get(..N)?
                .try_into()
                .ok();
        }
        if let Some(index) = addr.checked_sub(LABEL_BASE) {
            return self
                .labels
                .get(usize::try_from(index).ok()?..)?
                .get(..N)?
                .try_into()
                .ok();
        }
        self.image.guest_read(addr).or_else(|| self.env.read(addr))
    }

    fn load<const N: usize>(&self, stack: &mut [u8], addr: u64) -> Result<[u8; N]> {
        self.read(addr)
            .copied()
            .or_else(|| stack_access(stack, addr).map(|v| *v))
            .ok_or_else(|| format!("invalid guest load at {addr:#x}"))
    }
    fn transfer<const N: usize>(&self, cpu: &mut Cpu, rt: u8, addr: u64, load: bool) -> Result<()> {
        if load {
            let mut value = [0; 8];
            value[..N].copy_from_slice(&self.load::<N>(&mut cpu.stack, addr)?);
            write_data(&mut cpu.registers, rt, u64::from_le_bytes(value));
        } else {
            let value = read_data(&cpu.registers, rt).to_le_bytes();
            stack_access::<N>(&mut cpu.stack, addr)
                .ok_or_else(|| format!("invalid guest store at {addr:#x}"))?
                .copy_from_slice(&value[..N]);
        }
        Ok(())
    }
}

// Additional encodings for compiler-generated logic and the ARM64 message stub.
// Keep them private to this ABI so the freestanding decoder retains its contract.
fn extra(
    cpu: &mut Cpu,
    memory: &Memory<'_>,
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
                u64::from(u32::from_le_bytes(memory.load(&mut cpu.stack, addr)?))
            } else {
                u64::from_le_bytes(memory.load(&mut cpu.stack, addr)?)
            };
            write_data(r, rd, value);
        }
        // LDUR/STUR byte, W and X, and unsigned-offset STR X and LDRB/STRB.
        w if matches!(w & 0xffa0_0c00, 0x3800_0000 | 0xb800_0000 | 0xf800_0000)
            || w & 0xffc0_0000 == 0xf900_0000
            || w & 0xff80_0000 == 0x3900_0000 =>
        {
            let size = 1 << (w >> 30);
            let delta = if w & (1 << 24) == 0 {
                i64::from(signed_field(w >> 12, 9))
            } else {
                i64::from((w >> 10) & 0xfff) * size
            };
            let addr = transfer_address(r, rn, delta, off).map_err(|e| e.to_string())?;
            let load = w & (1 << 22) != 0;
            match size {
                1 => memory.transfer::<1>(cpu, rd, addr, load)?,
                4 => memory.transfer::<4>(cpu, rd, addr, load)?,
                _ => memory.transfer::<8>(cpu, rd, addr, load)?,
            }
        }
        w if w & 0xffe0_0c00 == 0x3840_0400 => {
            // LDRB Wt, [Xn|SP], #simm9. Reject constrained-unpredictable overlap.
            require(rn == 31 || rn != rd, "overlapping byte load and writeback")?;
            let addr = transfer_address(r, rn, 0, off).map_err(|e| e.to_string())?;
            let next = addr.wrapping_add_signed(i64::from(signed_field(w >> 12, 9)));
            memory.transfer::<1>(cpu, rd, addr, true)?;
            cpu.registers[usize::from(rn)] = next;
        }
        w if w & 0xffff_ffe0 == 0x1a9f_17e0 => {
            // CSET Wd, EQ (CSINC Wd, WZR, WZR, NE).
            write_data(
                r,
                rd,
                u64::from(equal.ok_or("CSET uses undefined condition flags")?),
            );
        }
        // AND Wd, Wn, #1 (32-bit logical immediate with immr=imms=0).
        w if w & 0xffff_fc00 == 0x1200_0000 => {
            r[usize::from(rd)] = read_data(r, rn) & 1; // Rd=31 names WSP.
        }
        w if w & 0x7f80_001f == 0x7100_001f => {
            // CMP Wn/WSP or Xn/SP, immediate. Rn = 31 reads the stack pointer.
            let imm = ((w >> 10) & 4095) << (((w >> 22) & 1) * 12);
            *equal = Some(compare_equal(w, r[usize::from(rn)], u64::from(imm)));
        }
        w if w & 0x7f20_001f == 0x6b00_001f || w & 0xff20_0000 == 0x6b00_0000 => {
            // Shifted SUBS Wd, Wn, Wm and CMP W/X (Rd = ZR).
            let rm = ((w >> 16) & 31) as u8;
            let rhs = shift_compare_operand(w, read_data(r, rm)).ok_or_else(unsupported)?;
            let lhs = read_data(r, rn);
            *equal = Some(compare_equal(w, lhs, rhs));
            write_data(r, rd, u64::from((lhs as u32).wrapping_sub(rhs as u32)));
        }
        w if w & 0xff00_001e == 0x5400_0000 => {
            // B.EQ, B.NE
            if equal.ok_or("branch uses undefined condition flags")? != (w & 1 != 0) {
                flow = Flow::Branch(rel(w >> 5, 19));
            }
        }
        w if w >> 26 == 0b000101 => flow = Flow::Branch(rel(w, 26)), // B
        w if w & 0xffff_fc1f == 0xd61f_0000 => flow = Flow::Branch(read_data(r, rn)), // BR
        w if w & 0xffff_fc1f == 0xd63f_0000 => {
            // BLR Xn
            flow = Flow::Branch(read_data(r, rn));
            r[30] = pc + 4;
        }
        w if w >> 24 == 0xb4 => {
            if read_data(r, rd) == 0 {
                flow = Flow::Branch(rel(w >> 5, 19));
            }
        }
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
        w if w & 0xffc0_0000 == 0x2900_0000 => {
            // STP Wt, Wt2, [Xn|SP, #imm]: signed scaled offset, no writeback.
            let delta = i64::from(signed_field(w >> 15, 7)) * 4;
            let address = transfer_address(r, rn, delta, off).map_err(|e| e.to_string())?;
            let pair = stack_access::<8>(&mut cpu.stack, address).ok_or_else(|| {
                Error::InvalidMemoryAccess {
                    offset: off as u64,
                    address,
                    size: 8,
                }
                .to_string()
            })?;
            let rt2 = ((w >> 10) & 31) as u8;
            let low = u64::from(read_data(r, rd) as u32);
            let high = u64::from(read_data(r, rt2) as u32);
            *pair = (low | (high << 32)).to_le_bytes();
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
            cpu.step(pair, pc, off, |addr| memory.read(addr))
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
