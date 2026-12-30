use super::super::SimulationEngine;
use crate::simulator::engine::eval::expr::signed_raw_operand;
use crate::simulator::packed::PackedLogicVec;
use crate::simulator::packed_eval::{eval_binary_packed, eval_unary_packed, is_packable_binary_op};
use crate::simulator::util::value::is_signed_expr;

use crate::simulator::value::*;

use mivon_core::error::SimError;

use mivon_ir::*;

// Evaluasi operator biner/unary + lebar elemen metode array.

impl SimulationEngine {
    pub(crate) fn evaluate_expr_impl(&mut self, expr: &IrExpr) -> Result<LogicVec, SimError> {
        match expr {
            IrExpr::BinaryOp(op, lhs, rhs) => self.eval_binary_op(op, lhs, rhs),
            IrExpr::UnaryOp(op, inner) => self.eval_unary_op(op, inner),
            _ => self.evaluate_expr_deep(expr),
        }
    }

    /// Lebar ELEMEN hasil sebuah method array, bila hasilnya berupa queue/
    /// dynamic array. Dipakai untuk mendukung method BERTAUT pada hasil
    /// temporer (`q.unique().size()`, `q.find(...).sum()`): hasil method dalam
    /// disimpan ke slot scratch dgn lebar elemen ini agar
    /// `evaluate_array_method` bisa dipanggil ulang (ia membaca receiver via
    /// `read_signal`). `None` bila receiver bukan queue atau hasilnya skalar
    /// (mis. `size`/`sum`/`min` → bukan queue, tak bisa di-chain sbg array).
    pub(crate) fn array_method_result_elem_width(&self, expr: &IrExpr) -> Option<usize> {
        match expr {
            IrExpr::Signal(id, _) => {
                let s = self.design.top.signals.get(*id)?;
                if s.is_queue || s.is_dynamic {
                    Some(s.elem_width)
                } else {
                    None
                }
            }
            IrExpr::MethodCall { obj, method, .. } => {
                let rw = self.array_method_result_elem_width(obj)?;
                match method.as_str() {
                    // Locator yang mengembalikan queue dgn elemen sama dgn
                    // receiver (LRM §7.12.1). `sort`/`rsort`/`reverse`/`shuffle`
                    // TIDAK termasuk — method ordering mengembalikan void
                    // (in-place, §7.12.2), jadi `q.sort().size()` bukan SV valid.
                    "find" | "find_first" | "find_last" | "unique" => Some(rw),
                    // Mengembalikan queue INDEKS 32-bit.
                    "find_index" | "find_first_index" | "find_last_index" | "unique_index" => {
                        Some(32)
                    }
                    // Hasil skalar / void → tak bisa di-chain sbg array.
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Body arm `IrExpr::UnaryOp` — dipindah dari `evaluate_expr_deep`
    /// (bug #37) agar frame dispatcher `evaluate_expr_impl` tetap kecil.
    #[inline(never)]
    pub(crate) fn eval_unary_op(
        &mut self,
        op: &UnaryIrOp,
        inner: &IrExpr,
    ) -> Result<LogicVec, SimError> {
        let val = self.evaluate_expr(inner)?;
        // Deteksi real rekursif (sinyal real, `$itor(...)`, cast real,
        // dll) — PRA-FIX hanya `IrExpr::Signal` langsung sehingga
        // `-($itor(2))` diperlakukan sebagai aritmetika integer.
        let inner_is_real =
            crate::simulator::util::ir_expr_is_real(inner, &self.design.top.signals);
        if inner_is_real {
            let a = f64::from_bits(val.to_u64());
            let result = match op {
                UnaryIrOp::Minus => -a,
                UnaryIrOp::Plus => a,
                _ => return Ok(eval_unary(op.clone(), &val)),
            };
            return Ok(LogicVec::from_u64(result.to_bits(), 64));
        }
        // Try packed eval first (SIMD-ready bitmask ops)
        if self.use_packed_eval {
            let packed = PackedLogicVec::from_logicvec(&val);
            if let Some(packed_result) = eval_unary_packed(op, &packed) {
                let result = packed_result.to_logicvec();
                return Ok(result);
            }
        }
        // Try JIT for non-real unary operations
        if let Some(ref mut jit) = self.jit_evaluator {
            if let Some(result) = jit.eval_unary(op, &val) {
                return Ok(result);
            }
        }
        Ok(eval_unary(op.clone(), &val))
    }

    /// Body arm `IrExpr::BinaryOp` — dipindah dari `evaluate_expr_deep`
    /// (bug #37) agar frame dispatcher `evaluate_expr_impl` tetap kecil.
    #[inline(never)]
    pub(crate) fn eval_binary_op(
        &mut self,
        op: &BinaryIrOp,
        lhs: &IrExpr,
        rhs: &IrExpr,
    ) -> Result<LogicVec, SimError> {
        let lval = self.evaluate_expr(lhs)?;
        let rval = self.evaluate_expr(rhs)?;
        if std::env::var("MIVON_DBG_PS").is_ok() {
            fn tag(e: &IrExpr) -> &'static str {
                match e {
                    IrExpr::Signed(_) => "Signed",
                    IrExpr::Cast { .. } => "Cast",
                    IrExpr::Const(_) => "Const",
                    IrExpr::Signal(..) => "Signal",
                    IrExpr::BinaryOp(..) => "BinOp",
                    _ => "Other",
                }
            }
            eprintln!(
                        "[DBG-BIN] op={:?} l={:x}({}b) r={:x}({}b) ls={} rs={} lnode={} rnode={} lxz={} rxz={}",
                        op, lval.to_u64(), lval.width, rval.to_u64(), rval.width,
                        is_signed_expr(lhs, &self.design.top.signals),
                        is_signed_expr(rhs, &self.design.top.signals),
                        tag(lhs), tag(rhs),
                        lval.bits.iter().any(|b| matches!(b, LogicVal::X | LogicVal::Z)),
                        rval.bits.iter().any(|b| matches!(b, LogicVal::X | LogicVal::Z)),
                    );
        }
        let lhs_is_real = crate::simulator::util::ir_expr_is_real(lhs, &self.design.top.signals);
        let rhs_is_real = crate::simulator::util::ir_expr_is_real(rhs, &self.design.top.signals);
        if lhs_is_real || rhs_is_real {
            let a = f64::from_bits(lval.to_u64());
            let b = f64::from_bits(rval.to_u64());
            let result = match op {
                BinaryIrOp::Add => a + b,
                BinaryIrOp::Sub => a - b,
                BinaryIrOp::Mul => a * b,
                BinaryIrOp::Div => a / b,
                BinaryIrOp::Mod => a % b,
                BinaryIrOp::Power => a.powf(b),
                BinaryIrOp::Lt => return Ok(LogicVec::from_u64(if a < b { 1 } else { 0 }, 32)),
                BinaryIrOp::Le => return Ok(LogicVec::from_u64(if a <= b { 1 } else { 0 }, 32)),
                BinaryIrOp::Gt => return Ok(LogicVec::from_u64(if a > b { 1 } else { 0 }, 32)),
                BinaryIrOp::Ge => return Ok(LogicVec::from_u64(if a >= b { 1 } else { 0 }, 32)),
                BinaryIrOp::Eq => return Ok(LogicVec::from_u64(if a == b { 1 } else { 0 }, 32)),
                BinaryIrOp::Neq => return Ok(LogicVec::from_u64(if a != b { 1 } else { 0 }, 32)),
                _ => return Ok(eval_binary(op.clone(), &lval, &rval)),
            };
            Ok(LogicVec::from_u64(result.to_bits(), 64))
        } else if matches!(
            op,
            BinaryIrOp::Add
                | BinaryIrOp::Sub
                | BinaryIrOp::Mul
                | BinaryIrOp::Eq
                | BinaryIrOp::Neq
                | BinaryIrOp::CaseEq
                | BinaryIrOp::CaseNeq
                | BinaryIrOp::Lt
                | BinaryIrOp::Le
                | BinaryIrOp::Gt
                | BinaryIrOp::Ge
        ) && (is_signed_expr(lhs, &self.design.top.signals)
            && is_signed_expr(rhs, &self.design.top.signals))
        {
            // LRM §11.8.2 any-unsigned: perbandingan & ARITMETIK
            // dilakukan SIGNED hanya bila KEDUA operand signed
            // (mis. `logic [1:0] m = 3; m > 2` → 3 > 2 = 1, bukan
            // sign-extend 2-bit 11 → -1 > 2 = 0). eval_binary_signed
            // men-sign-extend operan ke lebar umum: `-8'sd4 + 1`
            // (lebar campur) harus -3, bukan 253 (probe q07 — dulu
            // Add/Sub/Mul jatuh ke eval_binary zero-extend).
            // Eq/CaseEq ikut (sign-extend operan ke lebar umum):
            // `int X = -2; X === -2` salah bila zero-extend
            // (0xFFFFFFFFFFFFFFFE vs 0x00000000FFFFFFFE — probe p12f).
            Ok(eval_binary_signed(op.clone(), &lval, &rval))
        } else if matches!(op, BinaryIrOp::Div | BinaryIrOp::Mod)
            && (is_signed_expr(lhs, &self.design.top.signals)
                && is_signed_expr(rhs, &self.design.top.signals))
        {
            // Div/Mod signed: operand sinyal mungkin SUDAH zero-extend ke
            // lebar konteks saat evaluate (bug #7: 8-bit -4 → 0x000000FC
            // → 252). Clip ke lebar ASLI signal agar eval_binary_signed
            // melakukan sign-extend yang benar.
            let lv_c = signed_raw_operand(lhs, &lval, &self.design.top.signals);
            let rv_c = signed_raw_operand(rhs, &rval, &self.design.top.signals);
            Ok(eval_binary_signed(op.clone(), &lv_c, &rv_c))
        } else if matches!(op, BinaryIrOp::Sshr) {
            // `>>>` (IEEE 1800 §11.4.10): ARITHMETIC bila lhs signed,
            // LOGICAL bila unsigned. eval_sshr_signed memakai lebar
            // ASLI lhs — extend_to selalu zero-extend sehingga Sshr
            // lama kehilangan sign bit (signed [7:0] -128 >>> 2 = 0x20
            // padahal harusnya 0xE0).
            if is_signed_expr(lhs, &self.design.top.signals) {
                Ok(eval_sshr_signed(&lval, &rval))
            } else {
                Ok(eval_binary(BinaryIrOp::Shr, &lval, &rval))
            }
        } else {
            // Try packed eval first (SIMD-ready bitmask ops for bitwise ops only)
            if self.use_packed_eval && is_packable_binary_op(op) {
                let packed_lhs = PackedLogicVec::from_logicvec(&lval);
                let packed_rhs = PackedLogicVec::from_logicvec(&rval);
                if let Some(packed_result) = eval_binary_packed(op, &packed_lhs, &packed_rhs) {
                    let result = packed_result.to_logicvec();
                    return Ok(result);
                }
            }
            // Try JIT for non-real binary operations (but not shifts/comparisons - JIT uses max width which is wrong for shifts, and signed comparison for all comparisons)
            let is_shift = matches!(
                op,
                BinaryIrOp::Shl | BinaryIrOp::Shr | BinaryIrOp::Sshl | BinaryIrOp::Sshr
            );
            let is_comparison = matches!(
                op,
                BinaryIrOp::Lt | BinaryIrOp::Le | BinaryIrOp::Gt | BinaryIrOp::Ge
            );
            if !is_shift && !is_comparison {
                if let Some(ref mut jit) = self.jit_evaluator {
                    if let Some(result) = jit.eval_binary(op, &lval, &rval) {
                        return Ok(result);
                    }
                }
            }
            Ok(eval_binary(op.clone(), &lval, &rval))
        }
    }
}
