#![forbid(unsafe_code)]

//! An interpreter for a bounded arm64 Mach-O instruction subset.
//!
//! Execution starts at `LC_MAIN` with a private, zero-filled 64 KiB stack at
//! guest addresses `0x7fff_0000_0000..0x7fff_0001_0000`. SP starts at its
//! aligned upper bound. General registers start at zero except X30, which holds
//! the outer return address. BL writes the next guest virtual address to X30.
//! RET through the outer return address finishes execution with the value in X0.
//!
//! Instruction fetch and branches stay in the entry's file-backed instruction
//! section (or executable segment when there are no sections). The 32-bit LDR
//! can also read file-backed bytes from readable segments. Each load fits
//! entirely within the stack or a single segment mapping. Stores and pair
//! transfers use the stack. Memory transfers are little-endian and SP-relative
//! accesses require 16-byte alignment of SP. Each run has an instruction budget.
//! See [`Instruction`] for the accepted encodings. The host never executes guest
//! code. The freestanding ABI provides no process arguments or system services.

mod aarch64;
mod error;
mod interpreter;
mod macho;

pub use aarch64::Instruction;
pub use aarch64::Width;
pub use error::Error;
pub use interpreter::Execution;
pub use interpreter::RunOptions;
pub use interpreter::Step;
pub use macho::Program;
pub use macho::SimulatorTargetError;

#[cfg(unix)]
pub mod xctest;
