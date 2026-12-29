//! VHDL Elaboration — Convert VHDL AST to IR.
//!
//! This module re-exports all public items from the `vdhl` submodules
//! for backward compatibility. The implementation is split across:
//! - `vdhl/elaborator.rs` — VhdlElaborator struct and top-level elaboration
//! - `vdhl/decl.rs` — Declarative item elaboration (signal, variable, constant, etc.)
//! - `vdhl/expr.rs` — Expression parsing and type width helpers
//! - `vdhl/statement.rs` — Statement elaboration (process, if, case, wait, etc.)

pub use super::vdhl::elaborator::{elaborate_vhdl, VhdlElaborator};
