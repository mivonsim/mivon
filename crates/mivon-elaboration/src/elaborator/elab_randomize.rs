use super::super::util::*;
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

// Randomize/bind + array method.

impl Elaborator {
    pub(crate) fn bind_randomize_with(
        &self,
        obj: &Expr,
        method: &Symbol,
        with_clause: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Expr {
        if method.as_str() != "randomize" {
            return with_clause.clone();
        }
        let class_name = match obj {
            Expr::Ident { name, .. } => signal_map
                .get(name)
                .and_then(|sid| signals.get(*sid))
                .and_then(|info| info.class_name),
            _ => None,
        };
        let Some(class_name) = class_name else {
            return with_clause.clone();
        };
        let fields = self.class_field_names(class_name);
        if fields.is_empty() {
            return with_clause.clone();
        }
        let obj_owned = obj.clone();
        self.bind_with_fields(with_clause, &obj_owned, &fields, signal_map)
    }

    //     Metode array yang menerima `with (expr)` dengan iterator implisit
    //     `item` (LRM 1800 §7.12.1): locator (`find*`), reduction (`sum`/
    //     `product`/`and`/`or`/`xor`), ordering (`min`/`max`/`unique`/
    //     `unique_index`/`sort`/`rsort`).
    pub(crate) fn is_array_with_method(name: &str) -> bool {
        matches!(
            name,
            "find"
                | "find_first"
                | "find_last"
                | "find_index"
                | "find_first_index"
                | "find_last_index"
                | "sum"
                | "product"
                | "and"
                | "or"
                | "xor"
                | "min"
                | "max"
                | "unique"
                | "unique_index"
                | "sort"
                | "rsort"
        )
    }

    //     Elaborate `with` clause sebuah MethodCall.
    //     - `randomize`: field class di-bind ke receiver (`bind_randomize_with`).
    //     - method array (`find`/`sum`/`sort`/…): iterator `item` di-bind ke local
    //       runtime — `with_item_bound` membuat `item` jadi `HierRef("item")`
    //       yang di-resolve evaluator dari `method_locals` (LRM 1800 §7.12.1).
    //     - metode lain: elaborate apa adanya (perilaku lama).
    pub(crate) fn elaborate_with_clause(
        &self,
        obj: &Expr,
        method: &Symbol,
        with_clause: Option<&Expr>,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Result<Option<Box<IrExpr>>, SimError> {
        let Some(wc) = with_clause else {
            return Ok(None);
        };
        if method.as_str() == "randomize" {
            let bound = self.bind_randomize_with(obj, method, wc, signal_map, signals);
            return Ok(Some(Box::new(
                self.elaborate_expr(&bound, signal_map, signals)?,
            )));
        }
        if Self::is_array_with_method(method.as_str()) {
            let saved = self.with_item_bound.get();
            // Field struct tipe ELEMEN receiver (mendukung `with (item.x)`).
            let fields = self.with_item_element_fields(obj, signal_map, signals);
            let saved_fields = self.with_item_fields.replace(fields);
            self.with_item_bound.set(true);
            let r = self.elaborate_expr(wc, signal_map, signals);
            self.with_item_bound.set(saved);
            self.with_item_fields.replace(saved_fields);
            return Ok(Some(Box::new(r?)));
        }
        Ok(Some(Box::new(
            self.elaborate_expr(wc, signal_map, signals)?,
        )))
    }

    //     Field struct dari TIPE ELEMEN receiver sebuah array manipulation method
    //     (`q.find with (item.x > 3)`, LRM 1800 §7.12.1). Hanya bila receiver
    //     adalah identifier yang menunjuk signal queue/dynamic-array yang elemennya
    //     struct packed (maka `SignalInfo.struct_fields` = field elemen). Selain
    //     itu kembalikan kosong (`with (item …)` utuh seperti sebelumnya).
    pub(crate) fn with_item_element_fields(
        &self,
        obj: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Vec<StructFieldInfo> {
        if let Expr::Ident { name, .. } = obj {
            if let Some(&sid) = signal_map.get(name) {
                if let Some(info) = signals.get(sid) {
                    return info.struct_fields.clone();
                }
            }
        }
        Vec::new()
    }

    //     Lebar ELEMEN hasil sebuah method array (bila hasilnya queue/dynamic
    //     array). Dipakai untuk `q.unique()[i]` / `q.find with (…)[a:b]`:
    //     indeks pada hasil method = indeks ELEMEN (potong `elem_width` bit),
    //     bukan bit tunggal (LRM 1800 §7.12.1). `None` bila receiver bukan queue
    //     atau hasil method skalar/void (ordering §7.12.2).
    pub(crate) fn array_method_result_elem_width(
        &self,
        expr: &IrExpr,
        signals: &[SignalInfo],
    ) -> Option<usize> {
        match expr {
            IrExpr::Signal(id, _) => {
                let s = signals.get(*id)?;
                if s.is_queue || s.is_dynamic {
                    Some(s.elem_width)
                } else {
                    None
                }
            }
            IrExpr::MethodCall { obj, method, .. } => {
                let rw = self.array_method_result_elem_width(obj, signals)?;
                match method.as_str() {
                    "find" | "find_first" | "find_last" | "unique" => Some(rw),
                    "find_index" | "find_first_index" | "find_last_index" | "unique_index" => {
                        Some(32)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    //     Kumpulkan nama field data sebuah class AST + rantai `extends` (parent
    //     duluan, child boleh override — sejajar merge runtime di
    //     elaborator/classes.rs). Guard siklus + batas depth 16.
    pub(crate) fn class_field_names(
        &self,
        class_name: Symbol,
    ) -> std::collections::HashSet<Symbol> {
        let mut out = std::collections::HashSet::new();
        let mut seen = std::collections::HashSet::new();
        let mut cur = Some(class_name);
        let mut depth = 0;
        while let Some(cn) = cur {
            if !seen.insert(cn) || depth >= 16 {
                break;
            }
            depth += 1;
            // Samakan dgn merged_rand_fields: `extends pkg::B` di-strip ke `B`.
            let key = cn.as_str().split("::").last().unwrap_or(cn.as_str());
            let Some(decl) = self.design.classes.iter().find(|c| c.name.as_str() == key) else {
                break;
            };
            for m in &decl.members {
                if let mivon_ast::types::ClassMember::Decl(d) = m {
                    for v in &d.names {
                        out.insert(v.name);
                    }
                }
            }
            cur = decl.extends;
        }
        out
    }

    //     Rewrite rekursif Ident field → MemberAccess{obj, field} (lihat
    //     bind_randomize_with). Bentuk constraint umum di-cover; sisanya
    //     di-clone apa adanya (perilaku lama).
    pub(crate) fn bind_with_fields(
        &self,
        expr: &Expr,
        obj: &Expr,
        fields: &std::collections::HashSet<Symbol>,
        signal_map: &HashMap<Symbol, SignalId>,
    ) -> Expr {
        match expr {
            Expr::Ident { name, .. } => {
                if fields.contains(name)
                    && !signal_map.contains_key(name)
                    && !self.param_vals.contains_key(name)
                    && !self.pkg_param_ctx.contains_key(name)
                    && !self.let_decls.contains_key(name)
                {
                    Expr::MemberAccess {
                        obj: Box::new(obj.clone()),
                        field: *name,
                    }
                } else {
                    expr.clone()
                }
            }
            Expr::BinaryOp { op, lhs, rhs } => Expr::BinaryOp {
                op: op.clone(),
                lhs: Box::new(self.bind_with_fields(lhs, obj, fields, signal_map)),
                rhs: Box::new(self.bind_with_fields(rhs, obj, fields, signal_map)),
            },
            Expr::UnaryOp { op, expr: inner } => Expr::UnaryOp {
                op: op.clone(),
                expr: Box::new(self.bind_with_fields(inner, obj, fields, signal_map)),
            },
            Expr::Paren(inner) => Expr::Paren(Box::new(
                self.bind_with_fields(inner, obj, fields, signal_map),
            )),
            Expr::TernaryOp {
                cond,
                true_expr,
                false_expr,
            } => Expr::TernaryOp {
                cond: Box::new(self.bind_with_fields(cond, obj, fields, signal_map)),
                true_expr: Box::new(self.bind_with_fields(true_expr, obj, fields, signal_map)),
                false_expr: Box::new(self.bind_with_fields(false_expr, obj, fields, signal_map)),
            },
            Expr::Concat(items) => Expr::Concat(
                items
                    .iter()
                    .map(|e| self.bind_with_fields(e, obj, fields, signal_map))
                    .collect(),
            ),
            Expr::RangeSelect { expr: b, msb, lsb } => Expr::RangeSelect {
                expr: Box::new(self.bind_with_fields(b, obj, fields, signal_map)),
                msb: Box::new(self.bind_with_fields(msb, obj, fields, signal_map)),
                lsb: Box::new(self.bind_with_fields(lsb, obj, fields, signal_map)),
            },
            Expr::BitSelect { expr: b, index } => Expr::BitSelect {
                expr: Box::new(self.bind_with_fields(b, obj, fields, signal_map)),
                index: Box::new(self.bind_with_fields(index, obj, fields, signal_map)),
            },
            Expr::Cast { dtype, expr: inner } => Expr::Cast {
                dtype: *dtype,
                expr: Box::new(self.bind_with_fields(inner, obj, fields, signal_map)),
            },
            Expr::Inside {
                expr: inner,
                range_list,
            } => Expr::Inside {
                expr: Box::new(self.bind_with_fields(inner, obj, fields, signal_map)),
                range_list: range_list
                    .iter()
                    .map(|e| self.bind_with_fields(e, obj, fields, signal_map))
                    .collect(),
            },
            Expr::FuncCall {
                name,
                args,
                line,
                col,
            } => Expr::FuncCall {
                name: *name,
                args: args
                    .iter()
                    .map(|a| self.bind_with_fields(a, obj, fields, signal_map))
                    .collect(),
                line: *line,
                col: *col,
            },
            // MethodCall bersarang: obj+args ikut scope luar; with-block
            // dalamnya milik receiver lain — biarkan (perilaku lama).
            Expr::MethodCall {
                obj: inner_obj,
                method,
                args,
                with_clause,
            } => Expr::MethodCall {
                obj: Box::new(self.bind_with_fields(inner_obj, obj, fields, signal_map)),
                method: *method,
                args: args
                    .iter()
                    .map(|a| self.bind_with_fields(a, obj, fields, signal_map))
                    .collect(),
                with_clause: with_clause.clone(),
            },
            _ => expr.clone(),
        }
    }

    pub(crate) fn elaborate_expr_tail(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Result<IrExpr, SimError> {
        match expr {
            Expr::FuncCall {
                name,
                args,
                line,
                col,
                ..
            } if name.starts_with("$") => {
                self.elaborate_sys_func_call(name, args, line, col, signal_map, signals)
            }
            _ => self.elaborate_expr_rest(expr, signal_map, signals),
        }
    }

    //     Elaborasi pemanggilan fungsi sistem (`$display`, `$clog2`, ...).
    //     Dipisah agar bingkai stack tiap fungsi tetap kecil — bingkai versi
    //     monolitik ~163 KB pada build debug membuat rekursi ekspresi bersarang
    //     melebihi stack thread 2 MB (stack overflow, metamorphic fuzz).
}
