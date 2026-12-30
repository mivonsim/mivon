use super::super::SimulationEngine;

use mivon_core::error::SimError;

use mivon_core::Symbol;

use mivon_ir::*;

use std::collections::HashMap;

// JIT expression width + pemanggilan fungsi module.

impl SimulationEngine {
    pub(crate) fn compute_jit_expr_width(&self, expr: &IrExpr) -> usize {
        match expr {
            IrExpr::Const(lv) => lv.width,
            IrExpr::FillLit(_) => 1,
            IrExpr::Signal(_, w) => *w,
            IrExpr::BinaryOp(op, lhs, rhs) => {
                let lw = self.compute_jit_expr_width(lhs);
                let rw = self.compute_jit_expr_width(rhs);
                match op {
                    BinaryIrOp::Eq
                    | BinaryIrOp::Neq
                    | BinaryIrOp::CaseEq
                    | BinaryIrOp::CaseNeq
                    | BinaryIrOp::Lt
                    | BinaryIrOp::Le
                    | BinaryIrOp::Gt
                    | BinaryIrOp::Ge
                    | BinaryIrOp::EqWild
                    | BinaryIrOp::NeqWild => 1,
                    _ => lw.max(rw),
                }
            }
            IrExpr::UnaryOp(_, inner) => self.compute_jit_expr_width(inner),
            IrExpr::Cond(_, t, f) => {
                let tw = self.compute_jit_expr_width(t);
                let fw = self.compute_jit_expr_width(f);
                tw.max(fw)
            }
            IrExpr::Signed(inner) => self.compute_jit_expr_width(inner),
            _ => 64, // Complex expression types: default to 64-bit
        }
    }

    /// F35: eksekusi function module-level (recursive, tidak di-inline) secara
    /// runtime. Helper BERSAMA untuk jalur IR (`IrExpr::FuncCall` di sini) dan
    /// jalur AST (`Expr::FuncCall` di eval/ast.rs) — pemanggilan REKURSIF di
    /// dalam body function dieksekusi via AST eval (`evaluate_ast_block_with_delay_fork`),
    /// jadi jalur AST juga harus mengenali module function. Sebelumnya jalur
    /// AST fallback → RT9003 "unknown function" → hasil 0 (bug siluman).
    /// Body function dieksekusi via AST (bukan IR) agar `return`/local tetap
    /// bekerja — pola yang sama dengan class method runtime.
    pub(crate) fn execute_module_function_call(
        &mut self,
        func_name: &Symbol,
        arg_vals: &[LogicVec],
    ) -> Result<LogicVec, SimError> {
        let name = func_name;
        // Check recursion depth
        let depth = self.recursion_depth.get(name).copied().unwrap_or(0);
        if depth >= self.max_recursion_depth {
            return Err(self.diag_error(
                mivon_core::diagnostics::DiagCode::InternalError,
                format!(
                    "recursion depth exceeded for function '{}' (max {})",
                    name, self.max_recursion_depth
                ),
            ));
        }
        self.recursion_depth.insert(*name, depth + 1);

        // Find the function declaration
        let func = self
            .design
            .module_functions
            .get(name)
            .cloned()
            .ok_or_else(|| {
                self.diag_error(
                    mivon_core::diagnostics::DiagCode::DpiError,
                    format!("function '{}' not found for runtime call", name),
                )
            })?;

        // Compute return width from function declaration
        let ret_width = if let Some(er) = &func.range {
            if let (Ok(msb), Ok(lsb)) = (
                mivon_ast::types::const_eval_simple(&er.msb),
                mivon_ast::types::const_eval_simple(&er.lsb),
            ) {
                let msb = msb as usize;
                let lsb = lsb as usize;
                if msb >= lsb {
                    msb - lsb + 1
                } else {
                    lsb - msb + 1
                }
            } else {
                1
            }
        } else {
            match &func.return_type {
                Some(dt) => match dt.as_ref() {
                    mivon_ast::types::DataType::Void => 0,
                    mivon_ast::types::DataType::Byte => 8,
                    mivon_ast::types::DataType::Shortint => 16,
                    mivon_ast::types::DataType::Int | mivon_ast::types::DataType::Integer => 32,
                    mivon_ast::types::DataType::Longint => 64,
                    mivon_ast::types::DataType::Time => 64,
                    _ => 1,
                },
                None => 1,
            }
        };

        // Create new local scope
        let depth_idx = self.method_locals.len();
        let mut locals = HashMap::new();

        // F35: pre-insert nama function sebagai lokal agar LHS `fact = expr`
        // (gaya non-ANSI) menulis tanpa RT0001. `__func_ret` TIDAK pre-insert
        // — hanya Stmt::Return yang menulis ke `__func_ret` via set_local.
        // Tanpa pre-insert `__func_ret`, get_local("__func_ret") = None (fallback
        // ke name) untuk non-ANSI; untuk ANSI `return expr`, set_local membuat
        // entry baru di frame (set_local selalu insert).
        if ret_width > 0 {
            locals.insert(*name, LogicVec::new(ret_width.max(1)));
        }

        // Bind arguments to port names
        for (i, arg_val) in arg_vals.iter().enumerate() {
            if let Some(port) = func.ports.get(i) {
                locals.insert(port.name, arg_val.clone());
            }
        }

        // Seed konstanta package (enum member, parameter) sebagai lokal agar
        // body fungsi yang mereferensikan nama plain (mis. label `EQ`/`FMUL`
        // di `unique case inside` ariane_pkg) ter-resolve saat runtime.
        // Hanya paket fungsi ini (`pkg::func` → `pkg::*`), tanpa menimpa
        // port/arg (or_insert). Sebelumnya: warning NullHandle + 0 (siluman).
        if let Some((pkg, _)) = func_name.as_str().split_once("::") {
            let prefix = format!("{}::", pkg);
            for (k, v) in &self.design.pkg_scoped_consts {
                if let Some(rest) = k.as_str().strip_prefix(&prefix) {
                    if !rest.contains([':', '.', '[']) {
                        locals
                            .entry(Symbol::intern(rest))
                            .or_insert_with(|| LogicVec::from_u64(*v as u64, 64));
                    }
                }
            }
        }

        // Initialize internal variables. Automatic: X setiap call (initializer
        // ditangani jalur inline; runtime path hanya untuk function recursive
        // / ber-static yang tidak di-inline). Static (IEEE 1800 §6.21):
        // inisialisasi SEKALI di store persisten `static_locals`, nilai
        // dipertahankan antar pemanggilan function/task yang sama.
        let mut static_init_jobs: Vec<(Symbol, usize)> = Vec::new();
        for decl in &func.decls {
            for var in &decl.names {
                if locals.contains_key(&var.name) {
                    continue;
                }
                let width = if let Some(r) = &var.range {
                    r.width()
                } else {
                    1
                };
                if var.is_static {
                    let key = (*name, var.name);
                    if let Some(existing) = self.static_locals.get(&key) {
                        locals.insert(var.name, existing.clone());
                    } else {
                        locals.insert(var.name, LogicVec::new(width));
                        static_init_jobs.push((var.name, width));
                    }
                } else {
                    locals.insert(var.name, LogicVec::new(width));
                }
            }
        }

        self.method_locals.push(locals);

        // Evaluasi initializer static lokal PERTAMA KALI (frame sudah aktif
        // agar ekspresi init bisa membaca argumen/port via get_local).
        for (var_name, width) in static_init_jobs {
            let mut init_val = LogicVec::new(width);
            for decl in &func.decls {
                if let Some(var) = decl.names.iter().find(|v| v.name == var_name) {
                    if let Some(init_expr) = &var.expr {
                        if let Ok(v) = self.evaluate_ast_expr(init_expr) {
                            init_val = v;
                        }
                    }
                    break;
                }
            }
            self.static_locals
                .insert((*name, var_name), init_val.clone());
            self.set_local(var_name.as_str(), init_val);
        }

        // Save and set current_method so Stmt::Return stores into method_locals
        let saved_method = self.current_method.take();
        self.current_method = Some(Symbol::intern("__func_ret"));

        // F35 review: simpan hasil body — state di-restore di SEMUA jalur
        // (sukses ATAU error). Sebelumnya `?` mempropagasi error sebelum
        // truncate/restore → frame method_locals + recursion_depth bocor dan
        // pemanggilan function berikutnya membaca frame stale (get_local
        // shadow argumen).
        let body_result = self.evaluate_ast_block_with_delay_fork(&func.stmts, None);

        // F35: `return` di body function menandai ast_return_pending utk
        // stop-blok lintas nested. Clear di sini (wrapper terluar) agar flag
        // tidak bocor ke evaluasi blok lain setelah function selesai.
        self.ast_return_pending = false;
        self.current_method = saved_method;

        // Simpan nilai static lokal saat ini kembali ke store persisten
        // (body bisa mengubah static var; nilai harus survive truncate frame).
        for decl in &func.decls {
            for var in &decl.names {
                if var.is_static {
                    if let Some(v) = self.get_local(var.name.as_str()) {
                        self.static_locals.insert((*name, var.name), v);
                    }
                }
            }
        }

        // Read return value from method_locals. `__func_ret` di-set oleh
        // Stmt::Return (gaya ANSI `return expr`); `name` di-set oleh LHS
        // `fact = expr` (gaya non-ANSI). Baca `__func_ret` DULU: `name`
        // selalu di-pre-insert sebagai 0 (slot return), jadi get_local(name)
        // short-circuit or_else dan menutupi nilai `__func_ret` yang asli —
        // itulah kenapa function gaya ANSI selalu return 0 (F35 fix 2).
        // Untuk non-ANSI `__func_ret` tidak pernah ada → fallback ke name.
        // PENTING: baca SEBELUM truncate frame (frame masih berisi nilai
        // return yang ditulis body).
        let return_val = if ret_width > 0 {
            self.get_local("__func_ret")
                .or_else(|| self.get_local(name.as_str()))
                .unwrap_or_else(|| LogicVec::new(ret_width))
        } else {
            LogicVec::new(0)
        };

        // Restore scope + depth di SEMUA jalur (sukses ATAU error).
        self.method_locals.truncate(depth_idx);
        self.recursion_depth.insert(*name, depth);

        body_result?;

        Ok(return_val)
    }
}
