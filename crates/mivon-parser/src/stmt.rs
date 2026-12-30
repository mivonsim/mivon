//! ──────────────────────────────────────────────────────────────────────────────
//! CATATAN: File ini adalah bagian dari pemisahan parser.rs (SRP Refactoring).
//! Tanggung jawab: Parsing statement-level constructs.
//!
//! Fungsi:
//!   - parse_stmt_block()           — parsing begin...end block
//!   - parse_immediate_assertion()  — parsing assert/assume/cover/expect
//!   - parse_clocking_event()       — parsing @(posedge clk) event
//!   - parse_wait_order()          — parsing wait_order(...)
//!   - parse_covergroup()          — parsing covergroup ... endgroup
//!   - parse_dpi_import()          — parsing DPI-C import/export
//!   - skip_dpi_range()            — skip DPI range [N]
//!   - try_parse_dpi_type()        — try parse DPI type
//!   - parse_stmt()                — parsing generic statement (dispatcher)
//!   - parse_if_stmt()             — parsing if/else
//!   - parse_case_stmt()           — parsing case/casex/casez
//!   - parse_for_stmt()            — parsing for loop
//!   - parse_foreach_stmt()        — parsing foreach loop
//!   - parse_while_stmt()          — parsing while loop
//!   - parse_forever_stmt()        — parsing forever loop
//!   - parse_repeat_stmt()         — parsing repeat loop
//!   - parse_fork_join()           — parsing fork...join/join_any/join_none
//!   - parse_syscall()             — parsing $system calls
//!
//! ──────────────────────────────────────────────────────────────────────────────

use super::Parser;
use crate::lexer::*;
use mivon_ast::types::const_eval_simple;
use mivon_ast::*;

use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;

mod decl_misc;
mod sva;

/// Helper: cek apakah expression adalah lvalue yang valid.
fn is_valid_lvalue(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Ident { .. }
            | Expr::BitSelect { .. }
            | Expr::RangeSelect { .. }
            | Expr::PartSelect { .. }
            | Expr::Concat(_)
            | Expr::MemberAccess { .. }
    )
}


#[path = "stmt_block.rs"]
mod stmt_block;
#[path = "stmt_misc.rs"]
mod stmt_misc;
#[path = "stmt_impl.rs"]
mod stmt_impl;
#[path = "stmt_control.rs"]
mod stmt_control;
#[path = "stmt_syscall.rs"]
mod stmt_syscall;
