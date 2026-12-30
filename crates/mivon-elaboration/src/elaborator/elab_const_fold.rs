use super::super::util::*;
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

// Const-folding utk ekspresi elaborasi.

impl Elaborator {
    pub(crate) fn try_fold_const(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
    ) -> Result<Option<IrExpr>, SimError> {
        // Bug #38: ekspresi ber-sinyal BUKAN konstanta. Lewati const-fold lebih
        // awal (walk ringan `contains_signal_ref`) supaya `const_eval` tidak
        // menelusuri seluruh subtree berulang di tiap level `elaborate_expr`
        // (total frame O(N^2) → stack overflow pada rantai operator panjang).
        // Semantik identik: fold ekspresi ber-sinyal selalu gagal (None).
        if super::super::util::contains_signal_ref(expr, signal_map) {
            return Ok(None);
        }
        let folded = match super::super::util::try_fold_const(expr, &self.param_vals) {
            Ok(f) => f,
            // Fuzz regress bug_4dcdecaac736 (kampanye parser, oracle O2):
            // div/mod-nol di const-fold dulu jadi Err hard → E9001 TANPA
            // lokasi (String const_eval tak membawa span; konversi SimError
            // di atas kehilangan posisi). Fold = OPTIMASI — kegagalannya
            // tidak boleh mematikan elaborasi ekspresi. §11.6.1: div/mod
            // dengan 0 hasil X di runtime; evaluator runtime (value.rs)
            // sudah menangani r==0 → X. Biarkan unfolded (None).
            Err(e)
                if e.contains("division by zero in constant expression")
                    || e.contains("modulo by zero in constant expression") =>
            {
                // Fold = optimasi: div/mod dgn 0 → hasil X di runtime
                // (value.rs menangani r==0 → X). Biarkan unfolded (None).
                return Ok(None);
            }
            Err(e) => return Err(SimError::Elaborate(e)),
        };
        if let Some(IrExpr::Const(lv)) = &folded {
            self.opt_stats
                .record_const_fold(format!("{:?}", expr), lv.to_u64() as i64);
        }
        Ok(folded)
    }

    //     Index `$` (elemen terakhir array, LRM 1800 §7.5)?
    pub(crate) fn is_dollar_index(index: &Expr) -> bool {
        matches!(index, Expr::Ident { name, .. } if name.as_str() == "$")
    }

    //     Ekspresi runtime `size-1` utk index `$` pada array dinamis/queue —
    //     ukuran hanya diketahui saat simulasi (MethodCall `size` di-resolve
    //     engine dari lebar aktual).
    pub(crate) fn dollar_last_index(sig_id: SignalId, width: usize) -> IrExpr {
        IrExpr::BinaryOp(
            BinaryIrOp::Sub,
            Box::new(IrExpr::MethodCall {
                obj: Box::new(IrExpr::Signal(sig_id, width)),
                method: Symbol::intern("size"),
                args: vec![],
                with_clause: None,
            }),
            Box::new(IrExpr::Const(LogicVec::from_u64(1, 32))),
        )
    }

    pub(crate) fn is_current_module_instance(&self, name: &Symbol) -> bool {
        let Some(cur) = self.current_module else {
            return false;
        };
        let items = self
            .design
            .modules
            .iter()
            .find(|m| m.name == cur)
            .map(|m| m.items.as_slice())
            .or_else(|| {
                self.design
                    .interfaces
                    .iter()
                    .find(|i| i.name == cur)
                    .map(|i| i.items.as_slice())
            });
        let Some(items) = items else {
            return false;
        };
        items
            .iter()
            .any(|item| matches!(item, ModuleItem::Instance(inst) if inst.instance_name == *name))
    }

    pub(crate) fn build_hier_name(obj: &Expr, field: &str) -> String {
        match obj {
            Expr::Ident { name: prefix, .. } => format!("{}.{}", prefix, field),
            Expr::MemberAccess {
                obj: inner,
                field: inner_field,
            } => {
                format!(
                    "{}.{}",
                    Self::build_hier_name(inner, inner_field.as_str()),
                    field
                )
            }
            _ => String::new(),
        }
    }

    //     Resolve lebar referensi hierarkis `inst.port` / `inst.sub.sig` /
    //     `inst.sub.port.field` (membaca port/signal instance dari module induk).
    //     Menelusuri rantai instance lewat AST module (`design.modules`) sampai
    //     module yang memuat signal leaf, lalu menuruni field struct tersisa.
    //     Untuk path 2-level, prioritas lebar dari EKSPRESI yang terhubung ke port
    //     itu (memakai parameter module saat ini, bukan default module anak).
    //     Mengembalikan None bila bukan referensi instance atau path tak ditemukan.
    pub(crate) fn resolve_hier_member_width(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Option<usize> {
        // Bongkar rantai `a.b.c` → [a, b, c]. Basis wajib Ident (nama instance).
        let mut segs: Vec<Symbol> = Vec::new();
        let mut cur = expr;
        loop {
            match cur {
                Expr::MemberAccess { obj, field } => {
                    segs.push(*field);
                    cur = obj.as_ref();
                }
                Expr::Ident { name, .. } => {
                    segs.push(*name);
                    break;
                }
                _ => return None,
            }
        }
        segs.reverse();
        if segs.len() < 2 {
            return None;
        }
        let cur_mod = self.current_module?;
        let inst0 = self.find_instance_in_module(cur_mod, segs[0])?;
        // Path 2-level: coba lebar dari ekspresi koneksi port (param saat ini).
        if segs.len() == 2 {
            for conn in &inst0.port_conns {
                if let PortConnection::Named { port, expr: cexpr } = conn {
                    if *port == segs[1] {
                        if let Ok(w) = compute_expr_width(
                            cexpr,
                            signal_map,
                            signals,
                            &self.param_vals,
                            &self.package_symbols,
                        ) {
                            if w > 0 {
                                return Some(w);
                            }
                        }
                    }
                }
            }
        }
        // Telusuri rantai: tiap segmen yang masih instance di module berjalan
        // digantikan module-nya; segmen pertama yang BUKAN instance = signal.
        let mut mod_name = inst0.module_name;
        let mut idx = 1;
        while idx < segs.len() {
            if let Some(inst) = self.find_instance_in_module(mod_name, segs[idx]) {
                mod_name = inst.module_name;
                idx += 1;
            } else {
                break;
            }
        }
        if idx >= segs.len() {
            return None;
        }
        let leaf_mod = self.modules.get(&mod_name)?;
        let sig = leaf_mod.signals.iter().find(|s| s.name == segs[idx])?;
        let mut width = sig.width.max(1);
        let mut fields: &[StructFieldInfo] = &sig.struct_fields;
        for &f in &segs[idx + 1..] {
            let fi = fields.iter().find(|x| x.name == f)?;
            width = fi.width.max(1);
            fields = &fi.sub_fields;
        }
        Some(width)
    }

    //     Cari deklarasi instance bernama `inst_name` di module/interface `mod_name`.
}
