#![forbid(unsafe_code)]

//! A bounded interpreter for a tiny, documented arm64 Mach-O instruction subset.
//!
//! The library parses a thin, little-endian arm64 executable, resolves
//! `LC_MAIN` into an executable text segment, and interprets guest
//! instructions over a private register file. Guest bytes are never mapped or
//! executed by the host.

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
