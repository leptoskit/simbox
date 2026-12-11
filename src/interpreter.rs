use crate::Error;
use crate::Instruction;
use crate::Program;
use crate::Width;

const STACK_SIZE: usize = 64 * 1024;
pub(crate) const STACK_BASE: u64 = 0x0000_7fff_0000_0000;
pub(crate) const STACK_END: u64 = STACK_BASE + STACK_SIZE as u64;

/// Limits applied while interpreting a guest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunOptions {
    /// Maximum number of guest instructions to execute before failing.
    pub max_steps: u64,
}

impl RunOptions {
    /// The default instruction budget.
    pub const DEFAULT_MAX_STEPS: u64 = 1024;
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            max_steps: Self::DEFAULT_MAX_STEPS,
        }
    }
}

/// The observable result of a successful guest run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Execution {
    /// The value of `X0` when the guest executed `RET`.
    pub return_value: u64,
    /// Number of instructions executed, including `RET`.
    pub steps: u64,
    /// File offset of the entry point.
    pub entry_offset: usize,
    /// Exclusive file offset where the executable text ends.
    pub text_end: usize,
}

/// One executed instruction, reported in order through a trace callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// File offset of the instruction.
    pub offset: usize,
    /// The decoded instruction.
    pub instruction: Instruction,
}

impl Program<'_> {
    /// Executes the guest with the default [`RunOptions`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] for unsupported instructions, truncated text,
    /// invalid control flow or memory access, and exhausted instruction budgets.
    pub fn execute(&self) -> Result<Execution, Error> {
        self.execute_with(RunOptions::default(), |_| {})
    }

    /// Executes the guest, reporting each instruction to `observe` before it runs.
    ///
    /// Each run starts with fresh registers and a zero-filled private guest stack.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] for unsupported instructions, truncated text,
    /// invalid control flow or memory access, and exhausted instruction budgets.
    pub fn execute_with<F>(&self, options: RunOptions, mut observe: F) -> Result<Execution, Error>
    where
        F: FnMut(Step),
    {
        // Slot 31 holds SP for base/immediate operands. Data operands naming 31 use ZR.
        let mut registers = [0u64; 32];
        registers[31] = STACK_END;
        // Zero normally identifies the outer return. Keep real text at VA zero callable.
        let exit_address = if self.branch_offset(0).is_some() {
            u64::MAX
        } else {
            0
        };
        registers[30] = exit_address;
        let mut stack = vec![0u8; STACK_SIZE];
        let mut pc = self.entry_offset();
        let mut steps = 0u64;

        loop {
            if steps == options.max_steps {
                return Err(Error::StepLimitExceeded {
                    limit: options.max_steps,
                    offset: pc as u64,
                });
            }

            if pc >= self.text_end() {
                return Err(Error::FellOffText {
                    offset: pc as u64,
                    text_end: self.text_end() as u64,
                });
            }
            if self.text_end() - pc < 4 {
                return Err(Error::TruncatedInstruction {
                    offset: pc as u64,
                    text_end: self.text_end() as u64,
                });
            }

            let word = u32::from_le_bytes([
                self.bytes()[pc],
                self.bytes()[pc + 1],
                self.bytes()[pc + 2],
                self.bytes()[pc + 3],
            ]);
            let instruction = Instruction::decode(word).ok_or(Error::UnsupportedInstruction {
                offset: pc as u64,
                word,
            })?;

            observe(Step {
                offset: pc,
                instruction,
            });
            steps += 1;

            let guest_pc = self.guest_pc(pc);
            let branch = |address| {
                self.branch_offset(address).ok_or(Error::InvalidBranch {
                    offset: pc as u64,
                    address,
                })
            };
            let mut next = pc + 4;
            match instruction {
                Instruction::Movz {
                    width,
                    rd,
                    imm16,
                    shift,
                } => {
                    let value = u64::from(imm16) << shift;
                    write_data(&mut registers, rd, narrow(width, value));
                }
                Instruction::AddImmediate {
                    width,
                    rd,
                    rn,
                    imm12,
                    shift,
                } => {
                    let sum = registers[usize::from(rn)].wrapping_add(u64::from(imm12) << shift);
                    registers[usize::from(rd)] = narrow(width, sum);
                }
                Instruction::SubImmediate {
                    rd,
                    rn,
                    imm12,
                    shift,
                } => {
                    registers[usize::from(rd)] =
                        registers[usize::from(rn)].wrapping_sub(u64::from(imm12) << shift);
                }
                Instruction::AddressPage { rd, pages } => {
                    let page = guest_pc & !0xfff;
                    let address = offset_address(page, i64::from(pages) << 12, pc)?;
                    write_data(&mut registers, rd, address);
                }
                Instruction::BranchLink { displacement } => {
                    next = branch(guest_pc.wrapping_add_signed(i64::from(displacement)))?;
                    registers[30] = guest_pc + 4;
                }
                Instruction::CompareBranchZero { rt, displacement } => {
                    if read_data(&registers, rt) as u32 == 0 {
                        next = branch(guest_pc.wrapping_add_signed(i64::from(displacement)))?;
                    }
                }
                Instruction::WordTransfer {
                    load,
                    rt,
                    rn,
                    offset,
                } => {
                    let address = transfer_address(&registers, rn, i64::from(offset), pc)?;
                    let invalid = Error::InvalidMemoryAccess {
                        offset: pc as u64,
                        address,
                        size: 4,
                    };
                    let stack_word = stack_access::<4>(&mut stack, address);
                    if load {
                        let word = stack_word
                            .as_deref()
                            .or_else(|| self.read_file_word(address))
                            .ok_or(invalid)?;
                        write_data(&mut registers, rt, u64::from(u32::from_le_bytes(*word)));
                    } else {
                        let word = stack_word.ok_or(invalid)?;
                        *word = (read_data(&registers, rt) as u32).to_le_bytes();
                    }
                }
                Instruction::PairTransfer {
                    load,
                    rt,
                    rt2,
                    rn,
                    offset,
                } => {
                    let address = transfer_address(&registers, rn, i64::from(offset), pc)?;
                    let pair = stack_access::<16>(&mut stack, address).ok_or(
                        Error::InvalidMemoryAccess {
                            offset: pc as u64,
                            address,
                            size: 16,
                        },
                    )?;
                    if load {
                        let bits = u128::from_le_bytes(*pair);
                        write_data(&mut registers, rt, bits as u64);
                        write_data(&mut registers, rt2, (bits >> 64) as u64);
                    } else {
                        let low = u128::from(read_data(&registers, rt));
                        let high = u128::from(read_data(&registers, rt2));
                        *pair = (low | (high << 64)).to_le_bytes();
                    }
                }
                Instruction::Ret if registers[30] != exit_address => next = branch(registers[30])?,
                Instruction::Ret => {
                    return Ok(Execution {
                        return_value: registers[0],
                        steps,
                        entry_offset: self.entry_offset(),
                        text_end: self.text_end(),
                    });
                }
            }

            pc = next;
        }
    }
}

fn narrow(width: Width, value: u64) -> u64 {
    match width {
        Width::W32 => u64::from(value as u32),
        Width::X64 => value,
    }
}

fn read_data(registers: &[u64; 32], index: u8) -> u64 {
    if index == 31 {
        0
    } else {
        registers[usize::from(index)]
    }
}

fn write_data(registers: &mut [u64; 32], index: u8, value: u64) {
    if index != 31 {
        registers[usize::from(index)] = value;
    }
}

fn transfer_address(
    registers: &[u64; 32],
    rn: u8,
    displacement: i64,
    pc: usize,
) -> Result<u64, Error> {
    let base = registers[usize::from(rn)];
    if rn == 31 && base % 16 != 0 {
        return Err(Error::UnalignedStackPointer {
            offset: pc as u64,
            sp: base,
        });
    }
    offset_address(base, displacement, pc)
}

fn offset_address(base: u64, displacement: i64, pc: usize) -> Result<u64, Error> {
    base.checked_add_signed(displacement)
        .ok_or(Error::AddressOverflow {
            offset: pc as u64,
            base,
            displacement,
        })
}

fn stack_access<const N: usize>(stack: &mut [u8], address: u64) -> Option<&mut [u8; N]> {
    // Check the full transfer, including both words of a pair, before host indexing.
    let start = usize::try_from(address.checked_sub(STACK_BASE)?).ok()?;
    stack.get_mut(start..)?.get_mut(..N)?.try_into().ok()
}
