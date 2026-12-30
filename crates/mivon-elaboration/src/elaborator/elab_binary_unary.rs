use super::super::util::*;
use super::expr::{fold_binary_real, real_literal};
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

// Elaborasi ekspresi biner dan unary.

impl Elaborator {
    pub(crate) fn elaborate_binary(
        &self,
        expr: &Expr,
        op: &BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Result<IrExpr, SimError> {
        if let Some(folded) = self.try_fold_const(expr, signal_map)? {
            return Ok(folded);
        }
        // REAL literal fold: `1.5 + 2.25` — eval biner hanya kenal
        // is_real utk operand SIGNAL; literal+literal jatuh jalur int
        // → NaN. Fold real di sini (bug #6).
        if let (Some(a), Some(b)) = (real_literal(lhs), real_literal(rhs)) {
            if let Some(v) = fold_binary_real(op, a, b) {
                return Ok(v);
            }
        }
        let lhs_expr = self.elaborate_expr(lhs, signal_map, signals)?;
        let rhs_expr = self.elaborate_expr(rhs, signal_map, signals)?;
        let ir_op = map_binary_op(op)?;
        Ok(IrExpr::BinaryOp(
            ir_op,
            Box::new(lhs_expr),
            Box::new(rhs_expr),
        ))
    }

    //     UnaryOp (bug #38): body arm identik; dipisah agar bingkai kecil.
    #[inline(never)]
    pub(crate) fn elaborate_unary(
        &self,
        expr: &Expr,
        op: &UnaryOp,
        inner: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Result<IrExpr, SimError> {
        if let Some(folded) = self.try_fold_const(expr, signal_map)? {
            return Ok(folded);
        }
        let inner_expr = self.elaborate_expr(inner, signal_map, signals)?;
        let ir_op = map_unary_op(op)?;
        Ok(IrExpr::UnaryOp(ir_op, Box::new(inner_expr)))
    }
}
