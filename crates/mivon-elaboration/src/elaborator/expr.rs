use super::super::util::*;
use super::Elaborator;
use super::BUILTIN_UVM_CLASSES;
use mivon_ast::types::{const_eval_simple, const_eval_with_params};
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::diagnostics::suggest::suggest_name;
use mivon_core::error::SimError;
use std::collections::HashMap;

use mivon_core::intern::Symbol;
use mivon_ir::*;

// Tanggung jawab elaborasi ekspresi dibagi per-tahap (lihat submodul).
// Fungsi pembantu bebas di sini dipakai oleh beberapa submodul lewat `super::`.

/// Lebar elemen terkecil dari sinyal packed berdasarkan dimensi unpacked.
pub(crate) fn sub_elem_width_from_packed(
    signals: &[mivon_ir::SignalInfo],
    sid: mivon_ir::SignalId,
    chunk_w: usize,
) -> Option<usize> {
    let sig = signals.get(sid)?;
    if sig.packed_dims.is_empty() {
        return None;
    }
    if chunk_w >= sig.width {
        return Some(sig.width / sig.packed_dims[0]);
    }
    let mut acc = 1usize;
    for (k, d) in sig.packed_dims.iter().enumerate() {
        acc *= *d;
        if acc * chunk_w == sig.width {
            if let Some(next) = sig.packed_dims.get(k + 1) {
                return Some(chunk_w / *next);
            }
            return Some(1);
        }
    }
    None
}

/// Nilai literal REAL pada ekspresi AST (`1.5`) — None bila bukan literal real.
pub(crate) fn real_literal(e: &Expr) -> Option<f64> {
    match e {
        Expr::Value(Value::Real(v)) => Some(*v),
        _ => None,
    }
}

/// Fold binary REAL literal+literal selama elaborasi (bug #6): evaluator biner
/// hanya kenal is_real utk operand SIGNAL; literal murni jatuh jalur integer
/// → NaN. Aritmetik → Const real 64-bit; relasional → Const bool 32-bit.
pub(crate) fn fold_binary_real(op: &mivon_ast::BinaryOp, a: f64, b: f64) -> Option<IrExpr> {
    use mivon_ast::BinaryOp as B;
    let real = |v: f64| IrExpr::Const(LogicVec::from_u64(v.to_bits(), 64));
    let int = |v: bool| IrExpr::Const(LogicVec::from_u64(v as u64, 32));
    match op {
        B::Add => Some(real(a + b)),
        B::Sub => Some(real(a - b)),
        B::Mul => Some(real(a * b)),
        B::Div => Some(real(a / b)),
        B::Mod => Some(real(a % b)),
        B::Power => Some(real(a.powf(b))),
        B::Lt => Some(int(a < b)),
        B::Le => Some(int(a <= b)),
        B::Gt => Some(int(a > b)),
        B::Ge => Some(int(a >= b)),
        B::Eq | B::CaseEq | B::EqWild => Some(int(a == b)),
        B::Neq | B::CaseNeq | B::NeqWild => Some(int(a != b)),
        _ => None,
    }
}
