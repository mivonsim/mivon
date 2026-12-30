use super::super::util::*;
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

// Cari instance dan lebar port dari hint.

impl Elaborator {
    pub(crate) fn find_instance_in_module(
        &self,
        mod_name: Symbol,
        inst_name: Symbol,
    ) -> Option<&ModuleInstance> {
        let items = self
            .design
            .modules
            .iter()
            .find(|m| m.name == mod_name)
            .map(|m| m.items.as_slice())
            .or_else(|| {
                self.design
                    .interfaces
                    .iter()
                    .find(|i| i.name == mod_name)
                    .map(|i| i.items.as_slice())
            })?;
        items.iter().find_map(|item| match item {
            ModuleItem::Instance(i) if i.instance_name == inst_name => Some(i),
            _ => None,
        })
    }

    //     Lebar port module ANAK dari hint koneksi `inst.port` (mis.
    //     `instr_tracer_i.ld_valid`). Dipakai sebagai fallback terakhir saat lebar
    //     ekspresi koneksi tak bisa dihitung — mis. referensi hierarkis dalam
    //     (`ex_stage_i.lsu_i.i_load_unit.req_port_o.tag_valid`) yang leaf-nya
    //     bertipe TYPE PARAMETER (default `logic`) sehingga struct-field default
    //     elaboration module anak tak memuat field aslinya. Memakai parameter
    //     module SAAT INI (`self.param_vals`) — binding `.CVA6Cfg(CVA6Cfg)` membuat
    //     parameter anak sepadan dengan induk.
    pub(crate) fn child_port_width_from_hint(
        &self,
        hint_name: &str,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Option<usize> {
        let (inst_name, port_name) = hint_name.rsplit_once('.')?;
        let cur = self.current_module?;
        let inst = self.find_instance_in_module(cur, Symbol::intern(inst_name))?;
        let target = self
            .module_idx
            .get(&inst.module_name)
            .and_then(|&i| self.design.modules.get(i))?;
        let port = target
            .ports
            .iter()
            .find(|p| p.name == Symbol::intern(port_name))?;
        self.port_width_aware(port, &self.param_vals, signal_map, signals)
            .ok()
            .filter(|w| *w > 0)
    }

    //     Dispatcher tipis (bug #38): BinaryOp/UnaryOp diarahkan ke helper kecil
    //     `elaborate_binary`/`elaborate_unary` supaya bingkai di jalur rekursi
    //     rantai operator tetap kecil; sisanya ke `elaborate_expr_deep`. Sebelumnya
    //     seluruh arm ada di satu fungsi → bingkai besar bertumpuk tiap level →
    //     rantai `&&` >=~17 operan menabrak stack (test thread 2 MiB).
    pub(crate) fn elaborate_expr(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Result<IrExpr, SimError> {
        // Statistik cache pipeline (db.md "10. expression/"): jumlah evaluasi
        // ekspresi. Dihitung di DISPATCHER (satu-satunya pintu masuk) agar SETIAP
        // sub-ekspresi — termasuk BinaryOp/UnaryOp yang dirutekan ke helper —
        // tetap tercatat persis seperti sebelum pemecahan (bug #38).
        self.opt_stats.record_expr_eval();
        match expr {
            Expr::BinaryOp { op, lhs, rhs } => {
                self.elaborate_binary(expr, op, lhs, rhs, signal_map, signals)
            }
            Expr::UnaryOp { op, expr: inner } => {
                self.elaborate_unary(expr, op, inner, signal_map, signals)
            }
            _ => self.elaborate_expr_deep(expr, signal_map, signals),
        }
    }

    //     BinaryOp (bug #38): body arm identik; dipisah agar bingkainya kecil di
    //     jalur rekursi rantai operator (pola fix #37).
}
