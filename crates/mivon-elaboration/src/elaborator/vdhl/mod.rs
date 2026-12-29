//! VHDL Elaboration submodules.
//! Split from vhdl.rs per AGENTS.md convention: 1 file = 1 responsibility.

pub mod decl;
pub mod elaborator;
pub mod expr;
pub mod statement;

// Re-export public API
pub use elaborator::{elaborate_vhdl, VhdlElaborator};
