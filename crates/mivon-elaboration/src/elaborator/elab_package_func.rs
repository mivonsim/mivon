use super::super::util::*;
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

impl Elaborator {
    pub(crate) fn elaborate_package_func_call(
        &self,
        name: &str,
        args: &[Expr],
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
        line: usize,
        col: usize,
    ) -> Result<IrExpr, SimError> {
        let (pkg_name, func_name) = name.split_once("::").ok_or_else(|| {
            self.elab_diag_at(
                DiagCode::ModuleNotFound,
                format!("invalid function name '{}'", name),
                line,
                col,
            )
        })?;
        self.elaborate_package_func(pkg_name, func_name, args, signal_map, signals, line, col)
    }

    /// Kumpulkan set import aktif: import $unit (`design.unit_imports`) + import
    /// di body module saat ini (`ModuleItem::Import`). Dipakai oleh resolusi
    /// plain-name package (fungsi & konstanta/array).
    // Pemanggilan fungsi package (pkg::func).

    pub(crate) fn try_array_param_bits(&self, arg: &Expr) -> Option<usize> {
        let candidates: Vec<(Symbol, Symbol)> = match arg {
            Expr::ScopedIdent { package, item, .. } => vec![(*package, *item)],
            Expr::Ident { name, .. } => {
                let mut out = Vec::new();
                for (package, import_item) in self.collect_import_sets() {
                    let Some(pkg_items) = self.package_symbols.get(&package) else {
                        continue;
                    };
                    let matched = if import_item.as_str() == "*" {
                        matches!(pkg_items.get(name), Some(PackageItem::Param(_)))
                    } else {
                        import_item == *name
                            && matches!(pkg_items.get(name), Some(PackageItem::Param(_)))
                    };
                    if matched {
                        out.push((package, *name));
                    }
                }
                out
            }
            _ => return None,
        };

        for (package, item) in candidates {
            let qname = Symbol::intern(&format!("{}::{}", package.as_str(), item.as_str()));
            let Some(elems) = self.pkg_const_arrays.get(&qname) else {
                continue;
            };
            if elems.is_empty() {
                continue;
            }
            let Some(pkg_items) = self.package_symbols.get(&package) else {
                continue;
            };
            let elem_width: usize = match pkg_items.get(&item) {
                Some(PackageItem::Param(p)) => {
                    if let Some((msb, lsb)) = &p.range {
                        match (
                            const_eval_with_params(msb, &self.param_vals),
                            const_eval_with_params(lsb, &self.param_vals),
                        ) {
                            (Ok(m), Ok(l)) => m.abs_diff(l) as usize + 1,
                            _ => p.dtype.as_ref().map(|d| d.width()).unwrap_or(32),
                        }
                    } else {
                        p.dtype.as_ref().map(|d| d.width()).unwrap_or(32)
                    }
                }
                _ => continue,
            };
            return Some(elem_width * elems.len());
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn elaborate_package_func(
        &self,
        pkg_name: &str,
        func_name: &str,
        args: &[Expr],
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
        line: usize,
        col: usize,
    ) -> Result<IrExpr, SimError> {
        let func = match self
            .package_symbols
            .get(&Symbol::intern(pkg_name))
            .and_then(|items| items.get(&Symbol::intern(func_name)))
            .and_then(|item| {
                if let PackageItem::Function(f) = item {
                    Some(f)
                } else {
                    None
                }
            }) {
            Some(f) => f,
            None => {
                // Fungsi package yang tidak ditemukan (mis.
                // `cip_base_pkg::get_rand_lc_tx_val` — helper UVM dari package
                // yang tidak tersedia di design) → warning + stub DpiCall
                // (engine return 0). Perbaikan global: elaborasi tetap lanjut,
                // bukan skip modul.
                self.elab_warn_at(
                    DiagCode::ModuleNotFound,
                    format!(
                        "function '{}' not found in package '{}' — treated as external DPI stub (returns 0)",
                        func_name, pkg_name
                    ),
                    line,
                    col,
                );
                let ir_args: Result<Vec<IrExpr>, SimError> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect();
                return Ok(IrExpr::DpiCall {
                    name: Symbol::intern(&format!("{}::{}", pkg_name, func_name)),
                    args: ir_args?,
                    return_width: 32,
                });
            }
        };

        // Cari return expression top-level — hanya untuk inlining trivial.
        // Body non-trivial (case/if/loop/lokal) TIDAK lagi error di sini:
        // turun ke pemanggilan runtime agar statement body dieksekusi di
        // engine (mis. ariane_pkg::op_is_branch/is_rd_fpr di branch_unit —
        // sebelumnya E3001 mematikan seluruh modul).
        let ret_expr = func.stmts.iter().find_map(|s| {
            if let Stmt::Return(Some(e)) = s {
                Some(e.clone())
            } else {
                None
            }
        });

        // Function body hanya boleh inline bila berisi TEPAT satu statement
        // `return <expr>;`. Fungsi dengan assignment/lokal/loop/case (mis.
        // mubi4_and yang menulis `out[k]` dalam loop) tidak bisa di-inline
        // sederhana — pakai pemanggilan runtime agar statement body
        // dieksekusi di engine.
        let body_is_trivial =
            func.stmts.len() == 1 && matches!(func.stmts.first(), Some(Stmt::Return(_)));
        if !body_is_trivial {
            let ir_args: Result<Vec<IrExpr>, SimError> = args
                .iter()
                .map(|a| self.elaborate_expr(a, signal_map, signals))
                .collect();
            let qualified = Symbol::intern(&format!("{}::{}", pkg_name, func_name));
            return Ok(IrExpr::FuncCall {
                func_name: qualified,
                args: ir_args?,
            });
        }

        // Trivial = satu Return: ret_expr pasti ada.
        let ret_expr = ret_expr.ok_or_else(|| {
            self.elab_diag_at(
                DiagCode::ModuleNotFound,
                format!(
                    "function '{}::{}' has no return expression",
                    pkg_name, func_name
                ),
                line,
                col,
            )
        })?;

        // Substitute formal parameters with actual arguments
        let mut result = *ret_expr;

        // First: resolve package-scoped identifiers (e.g. MuBi4True → constant value)
        let pkg_symbols = self.package_symbols.get(&Symbol::intern(pkg_name));
        if let Some(items) = pkg_symbols {
            // Collect all enum member names and their values from typedefs
            let mut enum_member_values: HashMap<Symbol, Expr> = HashMap::new();
            for item in items.values() {
                if let PackageItem::Typedef(td) = item {
                    if let DataType::EnumType { members, .. } = &td.dtype {
                        for (member_name, member_expr) in members {
                            if let Some(expr) = member_expr {
                                enum_member_values.insert(*member_name, expr.clone());
                            }
                        }
                    }
                }
            }
            for (item_name, item) in items {
                if let PackageItem::Param(p) = item {
                    if let Some(expr) = &p.default {
                        result = Self::substitute_ident_in_expr(
                            result,
                            item_name.as_str(),
                            expr.clone(),
                        );
                    }
                }
            }
            // Substitute enum member names with their constant values
            for (member_name, member_value) in &enum_member_values {
                result = Self::substitute_ident_in_expr(
                    result,
                    member_name.as_str(),
                    member_value.clone(),
                );
            }
        }

        // Then: substitute formal parameters with actual arguments
        for (i, param) in func.ports.iter().enumerate() {
            if let Some(arg) = args.get(i) {
                result = Self::substitute_ident_in_expr(result, param.name.as_str(), arg.clone());
            }
        }

        // Resolve fungsi saudara plain-name di body inline dari package asal
        // (mis. `mubi4_and` di dalam `mubi4_and_hi`), bukan hanya dari import
        // module. Disimpan di Cell sementara lalu di-restore.
        let prev_inline_pkg = self.inline_func_pkg.get();
        self.inline_func_pkg.set(Some(Symbol::intern(pkg_name)));
        let elaborated = self.elaborate_expr(&result, signal_map, signals);
        self.inline_func_pkg.set(prev_inline_pkg);
        elaborated
    }
}
