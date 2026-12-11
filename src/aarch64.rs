use std::fmt;

/// Register width selected by the `sf` bit of an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// 32-bit W registers. Results are zero-extended into the X register.
    W32,
    /// 64-bit X registers.
    X64,
}

impl Width {
    /// Returns the register width in bits.
    pub fn bits(self) -> u32 {
        match self {
            Width::W32 => 32,
            Width::X64 => 64,
        }
    }
}

/// An instruction in the bounded guest subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instruction {
    /// `MOVZ` with a 16-bit immediate shifted by 0, 16, 32, or 48 bits.
    Movz {
        /// Register width.
        width: Width,
        /// Destination register number, 0 through 31.
        rd: u8,
        /// The 16-bit immediate.
        imm16: u16,
        /// Left shift amount in bits.
        shift: u8,
    },
    /// `ADD` with an unsigned 12-bit immediate shifted by 0 or 12 bits.
    AddImmediate {
        /// Register width.
        width: Width,
        /// Destination register number, 0 through 30.
        rd: u8,
        /// First source register number, 0 through 30.
        rn: u8,
        /// The 12-bit immediate.
        imm12: u16,
        /// Left shift amount in bits.
        shift: u8,
    },
    /// `RET` using the link register, `X30`.
    Ret,
}

impl Instruction {
    /// Decodes one instruction word, returning `None` outside the supported subset.
    ///
    /// The decoder accepts only `MOVZ` (32-bit and 64-bit), `ADD` immediate
    /// (32-bit and 64-bit, excluding forms that name the stack pointer), and
    /// the canonical `RET X30` encoding. Every other word is rejected.
    pub fn decode(word: u32) -> Option<Self> {
        let sf = word & 0x8000_0000 != 0;
        let width = if sf { Width::X64 } else { Width::W32 };

        if word & 0x7f80_0000 == 0x5280_0000 {
            let hw = ((word >> 21) & 0x3) as u8;
            if !sf && hw > 1 {
                return None;
            }
            return Some(Instruction::Movz {
                width,
                rd: (word & 0x1f) as u8,
                imm16: ((word >> 5) & 0xffff) as u16,
                shift: hw * 16,
            });
        }

        if word & 0x7f80_0000 == 0x1100_0000 {
            let rd = (word & 0x1f) as u8;
            let rn = ((word >> 5) & 0x1f) as u8;
            if rd == 31 || rn == 31 {
                return None;
            }
            return Some(Instruction::AddImmediate {
                width,
                rd,
                rn,
                imm12: ((word >> 10) & 0xfff) as u16,
                shift: (((word >> 22) & 1) as u8) * 12,
            });
        }

        if word == 0xd65f_03c0 {
            return Some(Instruction::Ret);
        }

        None
    }
}

impl fmt::Display for Instruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Instruction::Movz {
                width,
                rd,
                imm16,
                shift,
            } => {
                f.write_str("movz ")?;
                write_reg(f, width, rd)?;
                write!(f, ", #{imm16:#x}")?;
                if shift != 0 {
                    write!(f, ", lsl #{shift}")?;
                }
                Ok(())
            }
            Instruction::AddImmediate {
                width,
                rd,
                rn,
                imm12,
                shift,
            } => {
                f.write_str("add ")?;
                write_reg(f, width, rd)?;
                f.write_str(", ")?;
                write_reg(f, width, rn)?;
                write!(f, ", #{imm12:#x}")?;
                if shift != 0 {
                    write!(f, ", lsl #{shift}")?;
                }
                Ok(())
            }
            Instruction::Ret => f.write_str("ret"),
        }
    }
}

fn write_reg(f: &mut fmt::Formatter<'_>, width: Width, index: u8) -> fmt::Result {
    match width {
        Width::W32 => {
            if index == 31 {
                f.write_str("wzr")
            } else {
                write!(f, "w{index}")
            }
        }
        Width::X64 => {
            if index == 31 {
                f.write_str("xzr")
            } else {
                write!(f, "x{index}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Instruction;
    use super::Width;

    #[test]
    fn decodes_movz_w0() {
        assert_eq!(
            Instruction::decode(0x5280_00a0),
            Some(Instruction::Movz {
                width: Width::W32,
                rd: 0,
                imm16: 5,
                shift: 0,
            })
        );
    }

    #[test]
    fn decodes_movz_w_shifted() {
        assert_eq!(
            Instruction::decode(0x52a2_4680),
            Some(Instruction::Movz {
                width: Width::W32,
                rd: 0,
                imm16: 0x1234,
                shift: 16,
            })
        );
    }

    #[test]
    fn decodes_movz_x_shifted() {
        assert_eq!(
            Instruction::decode(0xd2ff_ffe0),
            Some(Instruction::Movz {
                width: Width::X64,
                rd: 0,
                imm16: 0xffff,
                shift: 48,
            })
        );
    }

    #[test]
    fn decodes_add_immediate() {
        assert_eq!(
            Instruction::decode(0x1100_9400),
            Some(Instruction::AddImmediate {
                width: Width::W32,
                rd: 0,
                rn: 0,
                imm12: 0x25,
                shift: 0,
            })
        );
    }

    #[test]
    fn decodes_add_immediate_with_shift() {
        assert_eq!(
            Instruction::decode(0x1140_0400),
            Some(Instruction::AddImmediate {
                width: Width::W32,
                rd: 0,
                rn: 0,
                imm12: 1,
                shift: 12,
            })
        );
    }

    #[test]
    fn decodes_ret() {
        assert_eq!(Instruction::decode(0xd65f_03c0), Some(Instruction::Ret));
    }

    #[test]
    fn rejects_unallocated_movz_w_shift() {
        assert_eq!(Instruction::decode(0x52c0_0000), None);
        assert_eq!(Instruction::decode(0x52e0_0000), None);
    }

    #[test]
    fn rejects_movn_subtract_and_conditional_forms() {
        assert_eq!(Instruction::decode(0x1280_0000), None);
        assert_eq!(Instruction::decode(0x5100_0400), None);
        assert_eq!(Instruction::decode(0xb100_0400), None);
        assert_eq!(Instruction::decode(0x5400_0000), None);
    }

    #[test]
    fn rejects_stack_pointer_add_forms() {
        assert_eq!(Instruction::decode(0x9100_07e0), None);
        assert_eq!(Instruction::decode(0x1100_07e0), None);
    }

    #[test]
    fn formats_instructions() {
        let movz = Instruction::Movz {
            width: Width::W32,
            rd: 0,
            imm16: 5,
            shift: 0,
        };
        let add = Instruction::AddImmediate {
            width: Width::X64,
            rd: 2,
            rn: 1,
            imm12: 1,
            shift: 12,
        };
        assert_eq!(movz.to_string(), "movz w0, #0x5");
        assert_eq!(add.to_string(), "add x2, x1, #0x1, lsl #12");
        assert_eq!(Instruction::Ret.to_string(), "ret");
    }
}
