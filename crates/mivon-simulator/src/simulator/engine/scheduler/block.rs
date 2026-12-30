use super::super::SequenceAttempt;
use super::super::SimulationEngine;
use crate::simulator::engine::engine_utils::{evaluate_string_method, is_mutating_string_method};
use crate::simulator::types::*;
use crate::simulator::util::*;
use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;
use mivon_core::Symbol;
use mivon_ir::*;
use rand::Rng;

/// Cap iterasi loop AST (method/task context) untuk mencegah hang ketika loop
/// berisi blocking event (`@(...)`) yang tidak memajukan waktu simulasi.
const AST_LOOP_ITER_CAP: u64 = 100_000;

/// GUARD `#0` churn (BUG FIX fuZZ; requirement eksekusi <10s, ideal <1s):
/// jumlah `#0`-zero-delay SAMA-WAKTU per time step sebelum abort InfiniteDelta.
/// 4096 × ~400µs (debug, dgn kloning body) ≈ <2s — jauh di bawah delta-limit
/// 100k yang baru kena setelah puluhan detik debug. `#0` tunggal (reset idiom)
/// tidak pernah mendekati cap ini.
pub(super) const ZERO_DELAY_EVENT_CAP: u64 = 4096;


#[path = "block_disable.rs"]
mod block_disable;
#[path = "block_fork.rs"]
mod block_fork;
#[path = "block_ast_fork.rs"]
mod block_ast_fork;
#[path = "block_stmt.rs"]
mod block_stmt;
#[path = "block_uvm.rs"]
mod block_uvm;
