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
        /// Destination register number, with 31 denoting SP.
        rd: u8,
        /// First source register number, with 31 denoting SP.
        rn: u8,
        /// The 12-bit immediate.
        imm12: u16,
        /// Left shift amount in bits.
        shift: u8,
    },
    /// 64-bit SUB immediate. Register 31 denotes SP in both operands.
    SubImmediate {
        rd: u8,
        rn: u8,
        imm12: u16,
        shift: u8,
    },
    /// ADRP with a signed displacement in 4 KiB pages from the instruction's page.
    AddressPage { rd: u8, pages: i32 },
    /// BL with a signed PC-relative byte displacement.
    BranchLink { displacement: i32 },
    /// CBZ on a W register with a signed PC-relative byte displacement.
    CompareBranchZero { rt: u8, displacement: i32 },
    /// 32-bit LDR or STR with an unsigned scaled immediate (decoded to bytes).
    WordTransfer {
        load: bool,
        rt: u8,
        rn: u8,
        offset: u16,
    },
    /// 64-bit LDP or STP, signed offset in bytes, without writeback.
    PairTransfer {
        load: bool,
        rt: u8,
        rt2: u8,
        rn: u8,
        offset: i16,
    },
    /// `RET` using the link register, `X30`.
    Ret,
}

impl Instruction {
    /// Decodes one instruction word, returning `None` outside the supported subset.
    // Let the interpreter consume the decoded fields without a call on every step.
    #[inline(always)]
    pub fn decode(word: u32) -> Option<Self> {
        let sf = word & 0x8000_0000 != 0;
        let width = if sf { Width::X64 } else { Width::W32 };

        let rd = (word & 31) as u8;
        let rn = ((word >> 5) & 31) as u8;

        if word & 0x7f80_0000 == 0x5280_0000 {
            let hw = ((word >> 21) & 0x3) as u8;
            if !sf && hw > 1 {
                return None;
            }
            return Some(Instruction::Movz {
                width,
                rd,
                imm16: ((word >> 5) & 0xffff) as u16,
                shift: hw * 16,
            });
        }

        let imm12 = ((word >> 10) & 0xfff) as u16;
        let shift = (((word >> 22) & 1) as u8) * 12;
        if word & 0x7f80_0000 == 0x1100_0000 {
            return Some(Self::AddImmediate {
                width,
                rd,
                rn,
                imm12,
                shift,
            });
        }
        if word & 0xff80_0000 == 0xd100_0000 {
            return Some(Self::SubImmediate {
                rd,
                rn,
                imm12,
                shift,
            });
        }
        if word & 0x9f00_0000 == 0x9000_0000 {
            let immhi = (word >> 5) & 0x7ffff;
            let immlo = (word >> 29) & 3;
            return Some(Self::AddressPage {
                rd,
                pages: signed_field((immhi << 2) | immlo, 21),
            });
        }
        if word >> 26 == 0b100101 {
            return Some(Self::BranchLink {
                displacement: signed_field(word, 26) * 4,
            });
        }
        if word >> 24 == 0x34 {
            return Some(Self::CompareBranchZero {
                rt: rd,
                displacement: signed_field(word >> 5, 19) * 4,
            });
        }
        let load = word & (1 << 22) != 0;
        if word & 0xff80_0000 == 0xb900_0000 {
            return Some(Self::WordTransfer {
                load,
                rt: rd,
                rn,
                offset: imm12 * 4,
            });
        }
        if word & 0xff80_0000 == 0xa900_0000 {
            let rt2 = ((word >> 10) & 31) as u8;
            // Loading both results into the same register is constrained unpredictable.
            if load && rd == rt2 {
                return None;
            }
            return Some(Self::PairTransfer {
                load,
                rt: rd,
                rt2,
                rn,
                offset: signed_field(word >> 15, 7) as i16 * 8,
            });
        }

        if word == 0xd65f_03c0 {
            return Some(Instruction::Ret);
        }

        None
    }
}

// Sign-extend the low instruction field before scaling it to a byte offset.
pub(crate) fn signed_field(value: u32, bits: u32) -> i32 {
    ((value << (32 - bits)) as i32) >> (32 - bits)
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
                write_immediate_operands(f, width, rd, rn, imm12, shift)
            }
            Instruction::SubImmediate {
                rd,
                rn,
                imm12,
                shift,
            } => {
                f.write_str("sub ")?;
                write_immediate_operands(f, Width::X64, rd, rn, imm12, shift)
            }
            Instruction::AddressPage { rd, pages } => {
                f.write_str("adrp ")?;
                write_reg(f, Width::X64, rd)?;
                write!(f, ", #{}", i64::from(pages) << 12)
            }
            Instruction::BranchLink { displacement } => write!(f, "bl .{displacement:+}"),
            Instruction::CompareBranchZero { rt, displacement } => {
                f.write_str("cbz ")?;
                write_reg(f, Width::W32, rt)?;
                write!(f, ", .{displacement:+}")
            }
            Instruction::WordTransfer {
                load,
                rt,
                rn,
                offset,
            } => {
                f.write_str(if load { "ldr " } else { "str " })?;
                write_reg(f, Width::W32, rt)?;
                write_address(f, rn, i32::from(offset))
            }
            Instruction::PairTransfer {
                load,
                rt,
                rt2,
                rn,
                offset,
            } => {
                f.write_str(if load { "ldp " } else { "stp " })?;
                write_reg(f, Width::X64, rt)?;
                f.write_str(", ")?;
                write_reg(f, Width::X64, rt2)?;
                write_address(f, rn, i32::from(offset))
            }
            Instruction::Ret => f.write_str("ret"),
        }
    }
}

fn write_immediate_operands(
    f: &mut fmt::Formatter<'_>,
    width: Width,
    rd: u8,
    rn: u8,
    imm12: u16,
    shift: u8,
) -> fmt::Result {
    write_base(f, width, rd)?;
    f.write_str(", ")?;
    write_base(f, width, rn)?;
    write!(f, ", #{imm12:#x}")?;
    if shift != 0 {
        write!(f, ", lsl #{shift}")?;
    }
    Ok(())
}

fn write_address(f: &mut fmt::Formatter<'_>, rn: u8, offset: i32) -> fmt::Result {
    f.write_str(", [")?;
    write_base(f, Width::X64, rn)?;
    if offset != 0 {
        write!(f, ", #{offset}")?;
    }
    f.write_str("]")
}

fn write_base(f: &mut fmt::Formatter<'_>, width: Width, index: u8) -> fmt::Result {
    if index == 31 {
        f.write_str(if width == Width::X64 { "sp" } else { "wsp" })
    } else {
        write_reg(f, width, index)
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
    fn decodes_and_formats_adrp_signed_page_displacement() {
        assert_eq!(
            Instruction::decode(0xd000_0008),
            Some(Instruction::AddressPage { rd: 8, pages: 2 })
        );
        let negative = Instruction::decode(0xf0ff_ffc8).unwrap();
        assert_eq!(negative, Instruction::AddressPage { rd: 8, pages: -5 });
        assert_eq!(negative.to_string(), "adrp x8, #-20480");
    }

    #[test]
    fn rejects_unallocated_movz_w_shift() {
        assert_eq!(Instruction::decode(0x52c0_0000), None);
        assert_eq!(Instruction::decode(0x52e0_0000), None);
    }

    #[test]
    fn rejects_movn_sub_w_flag_setting_add_and_conditional_branch() {
        assert_eq!(Instruction::decode(0x1280_0000), None);
        assert_eq!(Instruction::decode(0x5100_0400), None);
        assert_eq!(Instruction::decode(0xb100_0400), None);
        assert_eq!(Instruction::decode(0x5400_0000), None);
    }

    #[test]
    fn formats_stack_pointer_add_forms() {
        assert_eq!(
            Instruction::decode(0x9100_07e0).unwrap().to_string(),
            "add x0, sp, #0x1"
        );
        assert_eq!(
            Instruction::decode(0x1100_07e0).unwrap().to_string(),
            "add w0, wsp, #0x1"
        );
    }

    #[test]
    fn rejects_nearby_unsupported_branch_and_memory_forms() {
        for word in [
            0x1000_0000, // ADR
            0x1800_0000, // LDR literal
            0x1400_0000, // B
            0x3500_0000, // CBNZ W0
            0xb400_0000, // CBZ X0
            0xb980_0000, // LDRSW
            0xf940_0000, // LDR X0
            0xa9bf_7bfd, // STP pre-index
            0xa8c1_7bfd, // LDP post-index
            0xa940_0000, // LDP X0, X0 (overlapping destinations)
        ] {
            assert_eq!(Instruction::decode(word), None, "accepted {word:#010x}");
        }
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
