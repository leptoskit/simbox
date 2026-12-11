use crate::Error;
use crate::Instruction;
use crate::Program;
use crate::Width;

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
    /// exhausted instruction budgets, or fallthrough without `RET`.
    pub fn execute(&self) -> Result<Execution, Error> {
        self.execute_with(RunOptions::default(), |_| {})
    }

    /// Executes the guest, reporting each instruction to `observe` before it runs.
    ///
    /// Register state never leaves the interpreter, and guest bytes are only
    /// read as little-endian instruction words.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] for unsupported instructions, truncated text,
    /// exhausted instruction budgets, or fallthrough without `RET`.
    pub fn execute_with<F>(&self, options: RunOptions, mut observe: F) -> Result<Execution, Error>
    where
        F: FnMut(Step),
    {
        let mut registers = [0u64; 31];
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

            match instruction {
                Instruction::Movz {
                    width,
                    rd,
                    imm16,
                    shift,
                } => {
                    let value = u64::from(imm16) << shift;
                    write_register(&mut registers, width, rd, value);
                }
                Instruction::AddImmediate {
                    width,
                    rd,
                    rn,
                    imm12,
                    shift,
                } => {
                    let left = read_register(&registers, rn);
                    let right = u64::from(imm12) << shift;
                    let sum = match width {
                        Width::W32 => u64::from((left as u32).wrapping_add(right as u32)),
                        Width::X64 => left.wrapping_add(right),
                    };
                    write_register(&mut registers, width, rd, sum);
                }
                Instruction::Ret => {
                    return Ok(Execution {
                        return_value: registers[0],
                        steps,
                        entry_offset: self.entry_offset(),
                        text_end: self.text_end(),
                    });
                }
            }

            pc += 4;
        }
    }
}

fn read_register(registers: &[u64; 31], index: u8) -> u64 {
    if index == 31 {
        0
    } else {
        registers[usize::from(index)]
    }
}

fn write_register(registers: &mut [u64; 31], width: Width, index: u8, value: u64) {
    if index == 31 {
        return;
    }
    registers[usize::from(index)] = match width {
        Width::W32 => value & 0xffff_ffff,
        Width::X64 => value,
    };
}
