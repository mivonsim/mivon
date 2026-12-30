use super::super::SimulationEngine;
use crate::simulator::util::value::is_signed_expr;
use crate::simulator::value::*;
use mivon_core::error::SimError;
use mivon_ir::*;
use rand::Rng;

// Evaluasi RHS assign + konteks ekspresi.

impl SimulationEngine {
    pub(crate) fn eval_assign_rhs(
        &mut self,
        expr: &IrExpr,
        lhs: &IrLValue,
    ) -> Result<LogicVec, SimError> {
        if let IrExpr::FillLit(v) = expr {
            let w = self.get_lvalue_width(lhs);
            Ok(LogicVec::fill(*v, w))
        } else if is_signed_expr(expr, &self.design.top.signals) {
            // RHS signed (LRM §11.8.2): assignment ke LHS lebih lebar harus
            // SIGN-extend. Dulu hanya cabang `IrExpr::Signed(inner)` top-level
            // — `-8'sd3` (UnaryOp Minus atas literal signed) terlewat sehingga
            // zero-extend: -3 jadi 253 (probe p12i). Generalisasi via
            // is_signed_expr menangani unary/binary/signal/ternary signed.
            let mut val = self.evaluate_expr(expr)?;
            // LHS queue/dynamic array SELURUHNYA (`q = …`): LEBAR LHS tidak
            // tetap (didefinisikan oleh RHS) — JANGAN sign-extend ke
            // `get_lvalue_width` (lebar STORAGE saat ini), karena itu
            // menumbuhkan kembali slice KOSONG (`r = q[5:9]` → elemen nol).
            // HANYA `IrLValue::Signal` (bukan elemen `q[i]`/slice `q[a:b]`
            // yang lebarnya tetap) — kalau tidak, sign-extension elemen
            // (`q[0] = -8'sd3`) hilang. LHS fixed-width tetap di-extend.
            let lhs_dyn = matches!(lhs, IrLValue::Signal(..))
                && self
                    .signal_id_from_lvalue(lhs)
                    .and_then(|id| self.design.top.signals.get(id))
                    .map(|s| s.is_queue || s.is_dynamic)
                    .unwrap_or(false);
            let target_w = self.get_lvalue_width(lhs);
            if !lhs_dyn && val.width < target_w {
                let msb = val.bits.last().copied().unwrap_or(LogicVal::Zero);
                val.bits.resize(target_w, msb);
                val.width = target_w;
            }
            Ok(val)
        } else if let IrExpr::NewCall { class_name, args } = expr {
            if class_name.is_empty() && !args.is_empty() {
                let size_val = self.evaluate_expr(&args[0])?;
                let size = size_val.to_u64() as usize;
                if let Some(sig_id) = self.signal_id_from_lvalue(lhs) {
                    let elem_width = self
                        .design
                        .top
                        .signals
                        .get(sig_id)
                        .map(|s| s.elem_width)
                        .unwrap_or(1);
                    let mut out = LogicVec::fill(LogicVal::X, size * elem_width);
                    // `new[N](old)` — salin min(old,new) elemen pertama
                    // (elemen 0 di bit rendah; LRM 1800 §7.5.2.1).
                    if let Some(src) = args.get(1) {
                        let old = self.evaluate_expr(src)?;
                        let n = old.bits.len().min(out.bits.len());
                        out.bits[..n].copy_from_slice(&old.bits[..n]);
                    }
                    Ok(out)
                } else {
                    self.evaluate_expr(expr)
                }
            } else {
                self.evaluate_expr(expr)
            }
        } else {
            // Verilog context-width (IEEE 1800-2017 §11.6): width ekspresi RHS
            // = max(width LHS, self-determined). Kritis untuk SHIFT — tanpa
            // ini `(a[31:12]) << 12` dievaluasi dalam 20-bit operand dan semua
            // bit high terbuang (kasus nyata: picorv32
            // `decoded_imm <= mem_rdata_q[31:12] << 12` menghasilkan 0).
            let target_w = self.get_lvalue_width(lhs);
            self.evaluate_expr_ctx(expr, target_w)
        }
    }

    /// Evaluasi expression dengan width konteks assignment. Hanya shift yang
    /// butuh perlakuan khusus (operand di-extend ke ctx_width sebelum digeser);
    /// node lain dievaluasi normal.
    pub(crate) fn evaluate_expr_ctx(
        &mut self,
        expr: &IrExpr,
        ctx_width: usize,
    ) -> Result<LogicVec, SimError> {
        if let IrExpr::BinaryOp(op, l, r) = expr {
            if matches!(
                op,
                BinaryIrOp::Shl | BinaryIrOp::Shr | BinaryIrOp::Sshl | BinaryIrOp::Sshr
            ) {
                let mut lv = self.evaluate_expr(l)?;
                if lv.width < ctx_width {
                    // >>> (Sshr) arithmetic HANYA untuk operand signed
                    // (extend sign bit); unsigned → zero-extend (>>> = logical,
                    // IEEE 1800-2017 §11.4.10). Shl/Shr/Sshl selalu zero.
                    let sign_fill = matches!(op, BinaryIrOp::Sshr)
                        && is_signed_expr(l, &self.design.top.signals);
                    let fill = if sign_fill {
                        lv.bits.last().copied().unwrap_or(LogicVal::Zero)
                    } else {
                        LogicVal::Zero
                    };
                    lv.bits.resize(ctx_width, fill);
                    lv.width = ctx_width;
                }
                let rv = self.evaluate_expr(r)?;
                // Dispatch >>> identik dengan jalur evaluate_expr_impl:
                // signed → arithmetic (eval_sshr_signed), unsigned → logical.
                if *op == BinaryIrOp::Sshr {
                    if is_signed_expr(l, &self.design.top.signals) {
                        return Ok(eval_sshr_signed(&lv, &rv));
                    }
                    return Ok(eval_binary(BinaryIrOp::Shr, &lv, &rv));
                }
                return Ok(eval_binary(op.clone(), &lv, &rv));
            }
        }
        self.evaluate_expr(expr)
    }

    /// Argumen fungsi matematika real: nilai f64 dari ekspresi — bit-pattern
    /// bila bertipe real, integer (signed) bila bukan (LRM 1800 §20.8 argumen
    /// boleh integer).
    pub(crate) fn eval_sysfunc_real_arg(&mut self, arg: &IrExpr) -> Result<f64, SimError> {
        let v = self.evaluate_expr(arg)?;
        if crate::simulator::util::ir_expr_is_real(arg, &self.design.top.signals) {
            Ok(f64::from_bits(v.to_u64()))
        } else {
            Ok(v.to_i64() as f64)
        }
    }

    pub(crate) fn evaluate_expr(&mut self, expr: &IrExpr) -> Result<LogicVec, SimError> {
        self.expr_recursion_depth += 1;
        if self.expr_recursion_depth > 4096 {
            self.expr_recursion_depth = 0;
            return Err(self.diag_error(mivon_core::diagnostics::DiagCode::InternalError, "expression recursion depth exceeded (possible infinite recursion in expression evaluation)"));
        }

        // ── Expression-level JIT: try to compile + evaluate entire IrExpr tree ──
        // Hanya untuk simple expression trees (Const/Signal/BinaryOp/UnaryOp/Cond)
        // dengan sinyal 2-state (no X/Z) dan ≤8 unique signal references.
        // Jika JIT gagal, fallback ke evaluate_expr_impl recursive descent.
        //
        // STEP 1: Pre-check — apakah expression JIT-compatible?
        // (Gunakan collect_signal_ids sebagai pre-check murah sebelum build signal_values)
        if self.use_jit_expression {
            #[cfg_attr(not(feature = "jit"), allow(unused_mut))]
            let mut sig_ids = Vec::new();
            #[cfg(feature = "jit")]
            let is_compatible = crate::simulator::jit_eval::collect_signal_ids(expr, &mut sig_ids);
            #[cfg(not(feature = "jit"))]
            let is_compatible = false;
            if is_compatible && !sig_ids.is_empty() && sig_ids.len() <= 8 {
                // Compute result_width FIRST to avoid borrow conflict with jit_evaluator
                let result_width = self.compute_jit_expr_width(expr);

                if let Some(ref mut jit) = self.jit_evaluator {
                    if jit.is_available() {
                        // STEP 2: Build signal_values hanya untuk sinyal yang direferensi
                        let n_sigs = self.state.signals.len();
                        let mut all_clean = true;
                        for &sid in &sig_ids {
                            if sid < n_sigs {
                                let sig = self.state.read_signal(sid);
                                if sig
                                    .bits
                                    .iter()
                                    .any(|b| matches!(b, LogicVal::X | LogicVal::Z))
                                {
                                    all_clean = false;
                                    break;
                                }
                            } else {
                                all_clean = false;
                                break;
                            }
                        }

                        if all_clean {
                            // STEP 3: Build full signal_values array (eval_expression expects
                            // array indexed by global signal ID)
                            let mut signal_values: Vec<u64> = Vec::with_capacity(n_sigs);
                            for i in 0..n_sigs {
                                signal_values.push(self.state.read_signal(i).to_u64());
                            }

                            let jit_result =
                                jit.eval_expression(expr, &signal_values, result_width);
                            if let Some(result) = jit_result {
                                self.expr_recursion_depth =
                                    self.expr_recursion_depth.saturating_sub(1);
                                return Ok(result);
                            }
                        }
                    }
                }
            }
        }

        let result = self.evaluate_expr_impl(expr);
        self.expr_recursion_depth = self.expr_recursion_depth.saturating_sub(1);
        result
    }
}
