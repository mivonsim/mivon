use super::super::util::*;
use super::stmt::{expr_is_real_ty, is_real_type_name, strip_parens};
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

// Sisa elaborate_expr_rest (member, index, cast, dll).

impl Elaborator {
    pub(crate) fn elaborate_expr_rest(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Result<IrExpr, SimError> {
        match expr {
            Expr::FuncCall { name, args, .. } if name == "new" => {
                let ir_args: Result<Vec<IrExpr>, SimError> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect();
                Ok(IrExpr::NewCall {
                    class_name: Symbol::intern(""),
                    args: ir_args?,
                })
            }
            Expr::String(s) => Ok(IrExpr::String(s.clone())),
            Expr::MethodCall {
                obj,
                method,
                args,
                with_clause,
            } => {
                // F36: receiver berupa instance (interface instance seperti
                // `clk_if.set_period_ps(...)`) — tidak terdaftar sebagai signal
                // karena instance interface di-flatten sebagai sub-module.
                // Emit MethodCall dengan obj HierRef(inst); engine resolve dan
                // no-op bila instance tidak punya method signal.
                if let Expr::Ident { name, .. } = obj.as_ref() {
                    if self.is_current_module_instance(name) {
                        let ir_args: Result<Vec<IrExpr>, SimError> = args
                            .iter()
                            .map(|a| self.elaborate_expr(a, signal_map, signals))
                            .collect();
                        let ir_with = self.elaborate_with_clause(
                            obj,
                            method,
                            with_clause.as_deref(),
                            signal_map,
                            signals,
                        )?;
                        return Ok(IrExpr::MethodCall {
                            obj: Box::new(IrExpr::HierRef(*name)),
                            method: *method,
                            args: ir_args?,
                            with_clause: ir_with,
                        });
                    }
                }
                let ir_obj = self.elaborate_expr(obj, signal_map, signals)?;
                let ir_args: Result<Vec<IrExpr>, SimError> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect();
                let ir_with = self.elaborate_with_clause(
                    obj,
                    method,
                    with_clause.as_deref(),
                    signal_map,
                    signals,
                )?;
                Ok(IrExpr::MethodCall {
                    obj: Box::new(ir_obj),
                    method: *method,
                    args: ir_args?,
                    with_clause: ir_with,
                })
            }
            Expr::MemberAccess { obj, field } => {
                // Fold struct-param member access to constant when flattened key
                // exists in param_vals (mis. `CVA6Cfg.ASID_WIDTH` → 16).
                // Tanpa ini rvalue `param.field` jadi IrExpr::MemberAccess
                // runtime pada Const(0) → nilai salah (X/0).
                let base_key = (|| -> Option<String> {
                    match obj.as_ref() {
                        Expr::Ident { name, .. } => Some(name.as_str().to_string()),
                        Expr::ScopedIdent { package, item, .. } => {
                            Some(format!("{}::{}", package.as_str(), item.as_str()))
                        }
                        Expr::BitSelect { expr: inner, index } => {
                            if let Expr::Ident { name, .. } = inner.as_ref() {
                                let idx = const_eval_with_params(index, &self.param_vals).ok()?;
                                Some(format!("{}[{}]", name.as_str(), idx))
                            } else {
                                None
                            }
                        }
                        _ => None,
                    }
                })();
                if let Some(bk) = base_key {
                    let key = format!("{}.{}", bk, field.as_str());
                    let key_sym = Symbol::intern(&key);
                    if let Some(&val) = self.param_vals.get(&key_sym) {
                        let width = self.param_widths.get(&key_sym).copied().unwrap_or(64);
                        let signed = self.param_is_signed.contains(&key_sym);
                        return Ok(super::sign::const_or_signed(
                            LogicVec::from_u64(val as u64, width),
                            signed,
                        ));
                    }
                }
                // Try to resolve as hierarchical signal reference first
                let hier_name = Self::build_hier_name(obj, field.as_str());
                if !hier_name.is_empty() {
                    if let Some(&sig_id) = signal_map.get(&Symbol::intern(&hier_name)) {
                        return Ok(IrExpr::Signal(sig_id, 0));
                    }
                }
                // Nested struct member access (`hw2reg.phy_status.init_wip.de`):
                // resolve offset PENUH via chain (konsisten dgn lvalue path).
                // Tanpa ini `a.b.c` rvalue jadi MemberAccess { obj:
                // RangeSelect(...) } yang runtime salah di-interpretasi sebagai
                // object handle (E9001 object id OOB → sim hang di time 0).
                if let Some((base_name, chain)) =
                    Self::collect_member_chain(obj, *field, &self.param_vals)
                {
                    if let Some(&base_sid) = signal_map.get(&Symbol::intern(&base_name)) {
                        if let Some((msb, lsb)) =
                            self.resolve_struct_chain(base_sid, &chain, signals)
                        {
                            let sel = IrExpr::RangeSelect(base_sid, msb, lsb);
                            // Field bertipe signed (`int a;`) dibaca signed
                            // (LRM 1800 §6.24.1) — tanpa ini `%0d` dari
                            // `s.a = -5` tercetak 4294967291.
                            return Ok(
                                if self.struct_chain_leaf_signed(base_sid, &chain, signals) {
                                    IrExpr::Signed(Box::new(sel))
                                } else {
                                    sel
                                },
                            );
                        }
                    }
                }
                // Try struct/union member access: resolve obj signal, check struct_fields
                match self.elaborate_expr(obj, signal_map, signals) {
                    Ok(IrExpr::Signal(sig_id, _)) => {
                        let sig_info = &signals[sig_id];
                        // F27: port interface (`bus_if b` — iface_type di-set,
                        // class_name None; vif variabel pakai class_name) →
                        // field diakses via hier path `b.clk` yang di-resolve
                        // engine via hier_signal_map setelah flatten. Bukan
                        // VirtualIfaceAccess (itu untuk vif yang di-bind runtime).
                        if sig_info.iface_type.is_some()
                            && sig_info.class_name.is_none()
                            && !hier_name.is_empty()
                        {
                            return Ok(IrExpr::HierRef(Symbol::intern(&hier_name)));
                        }
                        // Check if this is a virtual interface variable
                        if let Some(ref iface_type) = sig_info.iface_type {
                            // Look up the interface definition to find field width
                            let field_width = if let Some(iface) = self
                                .design
                                .interfaces
                                .iter()
                                .find(|i| i.name == *iface_type)
                            {
                                if let Some(d) = iface
                                    .decls
                                    .iter()
                                    .find(|d| d.names.iter().any(|n| n.name == *field))
                                {
                                    let var = d.names.iter().find(|n| n.name == *field).unwrap();
                                    var.resolved_width(&HashMap::new()).unwrap_or(1)
                                } else {
                                    1
                                }
                            } else {
                                1
                            };
                            return Ok(IrExpr::VirtualIfaceAccess {
                                vif_name: sig_info.name,
                                field: *field,
                                field_width,
                            });
                        }
                        if !sig_info.struct_fields.is_empty() {
                            if let Some(f) =
                                sig_info.struct_fields.iter().find(|f| f.name == *field)
                            {
                                let lsb = f.offset;
                                let msb = f.offset + f.width - 1;
                                let sel = IrExpr::RangeSelect(sig_id, lsb, msb);
                                // Field bertipe signed (`int y;`, `byte b;`)
                                // harus dibaca signed (LRM 1800 §6.24.1) —
                                // tanpa ini `$display("%0d", s.y)` utk
                                // `s.y = -5` tercetak 4294967291.
                                return Ok(if f.is_signed {
                                    IrExpr::Signed(Box::new(sel))
                                } else {
                                    sel
                                });
                            }
                            // Field tidak ditemukan di struct — mungkin struct dari package
                            // yang belum fully resolved. Emit warning dan fallback ke
                            // MemberAccess runtime agar elaborasi tidak gagal.
                            let (fl, fc) = expr_location(obj);
                            self.elab_warn_at(
                                DiagCode::ModuleNotFound,
                                format!(
                                    "field '{}' not found in struct type (width {})",
                                    field, sig_info.width
                                ),
                                fl,
                                fc,
                            );
                            return Ok(IrExpr::MemberAccess {
                                obj: Box::new(IrExpr::Signal(sig_id, 0)),
                                field: *field,
                            });
                        }
                        Ok(IrExpr::MemberAccess {
                            obj: Box::new(IrExpr::Signal(sig_id, 0)),
                            field: *field,
                        })
                    }
                    Ok(IrExpr::HierRef(base_name)) => {
                        // `with (item.x)`: iterator `item` di-bind evaluator
                        // sebagai local (HierRef("item")). Bila elemen receiver
                        // adalah struct packed (`with_item_fields` di-set di
                        // elaborate_with_clause), ubah `item.x` →
                        // ExprRangeSelect(HierRef("item"), msb, lsb) yang memotong
                        // bit sesuai offset field (LRM 1800 §7.12.1). Tanpa ini
                        // `item.x` jadi HierRef("item.x") → RT0001 (tak ada sinyal).
                        if base_name.as_str() == "item" {
                            let fields = self.with_item_fields.borrow();
                            if let Some(f) = fields.iter().find(|f| f.name == *field) {
                                let lsb = f.offset;
                                let msb = f.offset + f.width - 1;
                                let sel = IrExpr::ExprRangeSelect(
                                    Box::new(IrExpr::HierRef(base_name)),
                                    msb,
                                    lsb,
                                );
                                return Ok(if f.is_signed {
                                    IrExpr::Signed(Box::new(sel))
                                } else {
                                    sel
                                });
                            }
                        }
                        // Nested hier: inner already returned HierRef("u1.u"),
                        // combine with field → HierRef("u1.u.v").
                        let combined = format!("{}.{}", base_name.as_str(), field.as_str());
                        Ok(IrExpr::HierRef(Symbol::intern(&combined)))
                    }
                    Ok(ir_obj) => Ok(IrExpr::MemberAccess {
                        obj: Box::new(ir_obj),
                        field: *field,
                    }),
                    Err(_) => {
                        // If obj can't be elaborated (e.g., instance name), emit a HierRef
                        // that the engine can resolve at runtime using the flattened signal list.
                        // Guard: `build_hier_name` kembali "" utk obj non-Ident/MemberAccess
                        // (mis. `arr[i].field`, `ns[0].field` dgn indeks tak-resolved) →
                        // emit `HierRef("")` → engine kalah `signal '' not found` (RT0001
                        // nama KOSONG — diagnostic tak berguna, ditemukan mivon-fuzz dari
                        // concat `tl_h_i[i].a_source[...]` opentitan). Fallback ke nama
                        // field agar pesan error memuat sinyal yang sebenarnya.
                        if hier_name.is_empty() {
                            return Ok(IrExpr::HierRef(*field));
                        }
                        Ok(IrExpr::HierRef(Symbol::intern(&hier_name)))
                    }
                }
            }
            Expr::Null => Ok(IrExpr::Const(LogicVec::from_u64(0, 64))),
            Expr::Inside {
                expr: inner,
                range_list,
            } => {
                let inner_ir = self.elaborate_expr(inner, signal_map, signals)?;
                let mut list_ir = Vec::with_capacity(range_list.len());
                for item in range_list {
                    // Range inside `{[a:b]}` — parser menyisipkan RangeSelect
                    // dengan base literal 0 sebagai penanda rentang. Untuk
                    // operan runtime, emit IrExpr::InsideRange agar engine
                    // memeriksa `lo <= val <= hi` (bukan bit-slice).
                    if let Expr::RangeSelect {
                        expr: base,
                        msb,
                        lsb,
                    } = item
                    {
                        if matches!(base.as_ref(), Expr::Value(Value::Decimal(0))) {
                            // `inside {[a:b]}`: a adalah batas BAWAH, b batas atas
                            // (sintaks range inside, bukan bit-slice). Parser
                            // menyimpan msb=a, lsb=b.
                            let lo = self.elaborate_expr(msb, signal_map, signals)?;
                            let hi = self.elaborate_expr(lsb, signal_map, signals)?;
                            list_ir.push(IrExpr::InsideRange {
                                expr: Box::new(inner_ir.clone()),
                                lo: Box::new(lo),
                                hi: Box::new(hi),
                            });
                            continue;
                        }
                    }
                    list_ir.push(self.elaborate_expr(item, signal_map, signals)?);
                }
                Ok(IrExpr::Inside {
                    expr: Box::new(inner_ir),
                    list: list_ir,
                })
            }
            Expr::StreamingConcat {
                op,
                slice_size,
                slices,
            } => {
                let mut ir_slices = Vec::new();
                for sl in slices {
                    ir_slices.push(self.elaborate_expr(sl, signal_map, signals)?);
                }
                // Posisi: chain slices pertama (ident paling dalam) — lihat
                // expr_location; (0,0) → fallback nama di find_name_in_source.
                let (l, c) = expr_location(expr);
                let ir_slice_size = if let Some(ss) = slice_size {
                    match const_eval_params(ss, &self.param_vals) {
                        Ok(v) if v > 0 => Some(v as usize),
                        Ok(_) => {
                            return Err(self.elab_diag_at(
                                DiagCode::ParamMismatch,
                                "streaming slice_size must be > 0",
                                l,
                                c,
                            ))
                        }
                        Err(_) => {
                            return Err(self.elab_diag_at(
                                DiagCode::ParamMismatch,
                                "slice_size must be a constant expression",
                                l,
                                c,
                            ))
                        }
                    }
                } else {
                    None
                };
                Ok(IrExpr::StreamingConcat {
                    op: op.clone(),
                    slice_size: ir_slice_size,
                    slices: ir_slices,
                })
            }
            Expr::Dist { expr: inner, items } => {
                let inner_ir = self.elaborate_expr(inner, signal_map, signals)?;
                let ir_items = items
                    .iter()
                    .map(|di| match di {
                        mivon_ast::DistItem::Value(e, mivon_ast::DistWeight::Item(w)) => {
                            let ev = self
                                .elaborate_expr(e, signal_map, signals)
                                .unwrap_or(IrExpr::Const(LogicVec::from_u64(0, 32)));
                            let lo = if let IrExpr::Const(ref lv) = ev {
                                Some(lv.to_u64() as i64)
                            } else {
                                None
                            };
                            mivon_ir::IrDistItem {
                                range_lo: lo,
                                range_hi: lo,
                                weight_type: mivon_ir::DistWeightType::Item,
                                weight: *w as i64,
                            }
                        }
                        mivon_ast::DistItem::Value(e, mivon_ast::DistWeight::Range(w)) => {
                            let ev = self
                                .elaborate_expr(e, signal_map, signals)
                                .unwrap_or(IrExpr::Const(LogicVec::from_u64(0, 32)));
                            let lo = if let IrExpr::Const(ref lv) = ev {
                                Some(lv.to_u64() as i64)
                            } else {
                                None
                            };
                            mivon_ir::IrDistItem {
                                range_lo: lo,
                                range_hi: lo,
                                weight_type: mivon_ir::DistWeightType::Range,
                                weight: *w as i64,
                            }
                        }
                        mivon_ast::DistItem::Range(lo, hi, mivon_ast::DistWeight::Item(w)) => {
                            let lo_v = const_eval_with_params(lo, &self.param_vals).ok();
                            let hi_v = const_eval_with_params(hi, &self.param_vals).ok();
                            mivon_ir::IrDistItem {
                                range_lo: lo_v,
                                range_hi: hi_v,
                                weight_type: mivon_ir::DistWeightType::Item,
                                weight: *w as i64,
                            }
                        }
                        mivon_ast::DistItem::Range(lo, hi, mivon_ast::DistWeight::Range(w)) => {
                            let lo_v = const_eval_with_params(lo, &self.param_vals).ok();
                            let hi_v = const_eval_with_params(hi, &self.param_vals).ok();
                            mivon_ir::IrDistItem {
                                range_lo: lo_v,
                                range_hi: hi_v,
                                weight_type: mivon_ir::DistWeightType::Range,
                                weight: *w as i64,
                            }
                        }
                    })
                    .collect::<Vec<_>>();
                Ok(IrExpr::Dist {
                    expr: Box::new(inner_ir),
                    items: ir_items,
                })
            }
            Expr::Cast { dtype, expr: inner } => {
                let inner_ir = self.elaborate_expr(inner, signal_map, signals)?;
                let cast_width = match parse_type_spec_str(dtype.as_str()) {
                    Some(dt) => self.resolve_type_width(&dt).unwrap_or(1),
                    // Identifier (parameter/typedef package) — resolve width
                    // agar runtime tidak resize ke 1 bit (data loss). Mis.
                    // `MuBi4Width'(x)` dari `import prim_mubi_pkg::*`.
                    None => self.resolve_cast_name_width(dtype.as_str()).unwrap_or(1),
                };
                // ── Cast real↔integer (LRM 1800 §6.24) ──
                // IR `Cast` hanya menyimpan LEBAR (tidak ada info tipe), sehingga
                // konversi real↔int tak bisa-INFER di runtime: `int'(3.99)`
                // sebelumnya memotong bit-pattern f64 (515396076, bukan 4).
                // Rantai lewat sysfunc: real→`$rtoi` (bulat, ties away from
                // zero), int→`$itor` (f64 64-bit). Constant real di-fold di sini.
                let target_is_real = is_real_type_name(dtype.as_str());
                let inner_is_real = expr_is_real_ty(inner, signal_map, signals);
                if target_is_real && !inner_is_real {
                    return Ok(IrExpr::SysFunc {
                        name: Symbol::intern("$itor"),
                        args: vec![inner_ir],
                        line: 0,
                        col: 0,
                    });
                }
                if !target_is_real && inner_is_real {
                    if let Expr::Value(Value::Real(f)) = strip_parens(inner) {
                        // Constant real → bulat saat elaborasi ( Deterministik ).
                        return Ok(IrExpr::Const(LogicVec::from_u64(
                            if f.is_finite() {
                                f.round() as i64 as u64
                            } else {
                                0
                            },
                            cast_width.max(32),
                        )));
                    }
                    return Ok(IrExpr::SysFunc {
                        name: Symbol::intern("$rtoi"),
                        args: vec![inner_ir],
                        line: 0,
                        col: 0,
                    });
                }
                Ok(IrExpr::Cast {
                    width: cast_width,
                    expr: Box::new(inner_ir),
                })
            }
            // Cast dengan width dari ekspresi: `size'(expr)` (mis. `$clog2(N)'(x)`).
            Expr::CastWidth { width, expr: inner } => {
                let inner_ir = self.elaborate_expr(inner, signal_map, signals)?;
                let cast_width = match const_eval_with_params(width, &self.param_vals) {
                    Ok(w) => (w.max(1)) as usize,
                    Err(_) => {
                        // Width tidak konstanta-folding — fallback 1-bit agar runtime
                        // tidak crash; elaborasi width ekspresi tetap dilakukan agar
                        // referensi signal/param valid.
                        let _ = self.elaborate_expr(width, signal_map, signals);
                        1
                    }
                };
                Ok(IrExpr::Cast {
                    width: cast_width,
                    expr: Box::new(inner_ir),
                })
            }
            Expr::FuncCall {
                name,
                args,
                line,
                col,
                ..
            } if name.starts_with("process::") => {
                let ir_args: Result<Vec<IrExpr>, SimError> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect();
                Ok(IrExpr::SysFunc {
                    name: *name,
                    args: ir_args?,
                    line: *line,
                    col: *col,
                })
            }
            Expr::FuncCall { name, args, .. }
                if name.ends_with("::new")
                    && (self
                        .design
                        .classes
                        .iter()
                        .any(|c| *name == format!("{}::new", c.name))
                        || BUILTIN_UVM_CLASSES
                            .iter()
                            .any(|c| *name == format!("{}::new", c))
                        || name.contains("#")) =>
            {
                let raw_name = name.strip_suffix("::new").unwrap().to_string();
                let class_name = if let Some(hash_pos) = raw_name.find('#') {
                    let base = &raw_name[..hash_pos];
                    let type_spec = &raw_name[hash_pos + 1..];
                    let specialized = format!("{}__param_{}", base, type_spec.replace(',', "_"));
                    let exists_in_design =
                        self.design.classes.iter().any(|c| c.name == specialized);
                    let exists_in_spec = self
                        .specialized_classes
                        .borrow()
                        .iter()
                        .any(|c| c.name == specialized);
                    if !exists_in_design && !exists_in_spec {
                        let orig = self.design.classes.iter().find(|c| c.name == base).cloned();
                        if let Some(mut spec) = orig {
                            let tp_name = spec.type_params.first().map(|tp| tp.name);
                            spec.name = Symbol::intern(&specialized);
                            if let Some(ref param_name) = tp_name {
                                let type_dt = parse_type_spec_str(type_spec);
                                if let Some(ref dt) = type_dt {
                                    spec = substitute_class_types(spec, param_name.as_str(), dt);
                                }
                            }
                            self.specialized_classes.borrow_mut().push(spec);
                        }
                    }
                    Symbol::intern(&specialized)
                } else if BUILTIN_UVM_CLASSES.contains(&raw_name.as_str()) {
                    // VERIF-20 t3: alias OVM — kelas sintetis hanya __uvm_*.
                    // ovm_x → __uvm_x agar seluruh dispatch UVM dipakai ulang
                    // (__ovm_x hanya dikenali untuk object/component).
                    match raw_name.strip_prefix("ovm_") {
                        Some(rest) => Symbol::intern(&format!("__uvm_{}", rest)),
                        None => Symbol::intern(&format!("__{}", raw_name)),
                    }
                } else {
                    Symbol::intern(&raw_name)
                };
                let ir_args: Result<Vec<IrExpr>, SimError> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect();
                Ok(IrExpr::NewCall {
                    class_name,
                    args: ir_args?,
                })
            }
            Expr::FuncCall {
                name,
                args,
                line,
                col,
                ..
            } if name == "uvm_factory::set_type_override_by_type"
                || name == "ovm_factory::set_type_override_by_type" =>
            {
                let ir_args: Result<Vec<IrExpr>, SimError> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect();
                Ok(IrExpr::SysFunc {
                    name: *name,
                    args: ir_args?,
                    line: *line,
                    col: *col,
                })
            }
            Expr::FuncCall {
                name,
                args,
                line,
                col,
                ..
            } if name == "uvm_config_db::set"
                || name == "uvm_config_db::get"
                || name == "uvm_resource_db::set"
                || name == "uvm_resource_db::get"
                || name == "uvm_resource_db::exists"
                || name == "uvm_resource_db::read_by_name"
                || name == "uvm_resource_db::write_by_name"
                || name == "uvm_cmdline_processor::get"
                || name == "uvm_root::get"
                || name == "uvm_root::get_top"
                || name == "uvm_root::run_test"
                || name == "uvm_tr_database::get_db"
                || name == "uvm_tr_database::get_stream"
                || name == "uvm_tr_database::get_tr_count"
                || name == "uvm_tr_database::set_stream" =>
            {
                let ir_args: Result<Vec<IrExpr>, SimError> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect();
                // Use SysFunc variant for engine dispatch
                Ok(IrExpr::SysFunc {
                    name: *name,
                    args: ir_args?,
                    line: *line,
                    col: *col,
                })
            }
            Expr::FuncCall {
                name,
                args,
                line,
                col,
            } if name != "new" && name.contains("::") => {
                let fl = if *line > 0 {
                    *line
                } else {
                    expr_location(expr).0
                };
                let fc = if *col > 0 {
                    *col
                } else {
                    expr_location(expr).1
                };
                self.elaborate_package_func_call(name.as_str(), args, signal_map, signals, fl, fc)
            }
            Expr::FuncCall {
                name,
                args,
                line,
                col,
                ..
            } if name == "run_test" => {
                // F18: run_test → IrExpr::SysFunc — dispatch engine menciptakan
                // objek test & menjalankan fase UVM (run_uvm_test). Jalur
                // statement terpisah di stmt.rs (IrStmt::SysCall).
                let ir_args: Result<Vec<IrExpr>, SimError> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect();
                Ok(IrExpr::SysFunc {
                    name: *name,
                    args: ir_args?,
                    line: *line,
                    col: *col,
                })
            }
            Expr::FuncCall { name, args, .. } if name != "new" => {
                // LANG-40: panggilan `let name(args)` — substitusi parameter
                // formal dengan argumen, lalu elaborate body.
                if let Some(ld) = self.let_decls.get(name) {
                    if !ld.params.is_empty() && ld.params.len() == args.len() {
                        let map: HashMap<Symbol, &Expr> = ld
                            .params
                            .iter()
                            .zip(args.iter())
                            .map(|(p, a)| (*p, a))
                            .collect();
                        let body =
                            mivon_ast::inline_util::substitute_let_args(ld.expr.clone(), &map);
                        return self.elaborate_expr(&body, signal_map, signals);
                    }
                }
                if std::env::var("DBG_PKG").is_ok() && name.as_str() == "aes_circ_byte_shift" {
                    let func_exists = self.design.modules.iter().any(|m| {
                        m.items
                            .iter()
                            .any(|mi| matches!(mi, ModuleItem::Func(fd) if fd.name == *name))
                    });
                    eprintln!(
                        "DBG-PKG: aes_circ_byte_shift module={:?} func_exists={} import_sets={:?}",
                        self.current_module,
                        func_exists,
                        self.collect_import_sets()
                            .iter()
                            .map(|(p, i)| format!("{}::{}", p.as_str(), i.as_str()))
                            .collect::<Vec<_>>()
                    );
                }
                let is_dpi = self.dpi_import_names.contains(name);
                if is_dpi {
                    let ir_args: Result<Vec<IrExpr>, SimError> = args
                        .iter()
                        .map(|a| self.elaborate_expr(a, signal_map, signals))
                        .collect();
                    let return_width = self
                        .design
                        .modules
                        .iter()
                        .flat_map(|m| m.items.iter())
                        .filter_map(|item| {
                            if let ModuleItem::DpiImport(d) = item {
                                Some(d)
                            } else {
                                None
                            }
                        })
                        .find(|d| d.name == *name)
                        .and_then(|d| d.return_type.as_ref())
                        .map(|dt| dt.width())
                        .unwrap_or(32);
                    Ok(IrExpr::DpiCall {
                        name: *name,
                        args: ir_args?,
                        return_width,
                    })
                } else {
                    // Check if this is a module-level function (recursive, not inlined)
                    let func_exists = self.design.modules.iter().any(|m| {
                        m.items
                            .iter()
                            .any(|mi| matches!(mi, ModuleItem::Func(fd) if fd.name == *name))
                    });
                    if std::env::var("DBG_FNF").is_ok() && name.as_str() == "countSetBits" {
                        let names: Vec<String> = self
                            .design
                            .modules
                            .iter()
                            .flat_map(|m| m.items.iter())
                            .filter_map(|mi| match mi {
                                ModuleItem::Func(fd) => Some(fd.name.as_str().to_string()),
                                _ => None,
                            })
                            .filter(|n| n.contains("count"))
                            .collect();
                        eprintln!(
                            "[DBG-FNF] name={} cur_mod={:?} n_modules={} func_exists={} count_funcs={:?}",
                            name,
                            self.current_module.map(|s| s.as_str()),
                            self.design.modules.len(),
                            func_exists,
                            names
                        );
                    }
                    if func_exists {
                        let ir_args: Result<Vec<IrExpr>, SimError> = args
                            .iter()
                            .map(|a| self.elaborate_expr(a, signal_map, signals))
                            .collect();
                        return Ok(IrExpr::FuncCall {
                            func_name: *name,
                            args: ir_args?,
                        });
                    }
                    // Plain-name package function via import (pkg::* / pkg::item)
                    let (fl, fc) = expr_location(expr);
                    if let Some(ir) = self.elaborate_imported_package_func_call(
                        name.as_str(),
                        args,
                        signal_map,
                        signals,
                        fl,
                        fc,
                    )? {
                        return Ok(ir);
                    }
                    // Fungsi eksternal/DPI yang TIDAK terdaftar (mis.
                    // `riscv_cosim_step`/`otbn_model_*` dari .svh yang tidak
                    // ter-include, fungsi UVM helper) → warning + stub
                    // DpiCall (engine return 0) agar elaborasi tidak gagal.
                    // Perbaikan global: fungsi C eksternal tidak bisa
                    // dieksekusi mivon — degrade ke stub dengan warning
                    // eksplisit, bukan hard error yang mematikan modul.
                    // HANYA bila design mendeklarasikan DPI import (konteks
                    // C eksternal nyata); tanpa DPI import, function tak
                    // dikenal tetap hard error (E3001) — regresi test
                    // `test_elab_err_func_not_found_*`.
                    if !self.design_has_dpi_imports() {
                        return Err(self.elab_diag_at(
                            DiagCode::ModuleNotFound,
                            format!("function '{}' not found", name),
                            expr_location(expr).0,
                            expr_location(expr).1,
                        ));
                    }
                    self.elab_warn_at(
                        DiagCode::ModuleNotFound,
                        format!(
                            "function '{}' not found (not a DPI import) — treated as external DPI stub (returns 0)",
                            name
                        ),
                        expr_location(expr).0,
                        expr_location(expr).1,
                    );
                    let ir_args: Result<Vec<IrExpr>, SimError> = args
                        .iter()
                        .map(|a| self.elaborate_expr(a, signal_map, signals))
                        .collect();
                    Ok(IrExpr::DpiCall {
                        name: *name,
                        args: ir_args?,
                        return_width: 32,
                    })
                }
            }
            // Struct assignment pattern sebagai nilai utuh (inisialisasi var
            // struct / koneksi port). Tanpa layout typedef nilai tidak bisa
            // di-pack — evaluasi zero-fill (perilaku lama: pola bernama
            // di-discard menjadi FillLit 0). Member access tetap di-const-eval
            // benar lewat arm MemberAccess + key param_vals.
            Expr::StructLit { .. } => Ok(IrExpr::FillLit(mivon_ir::LogicVal::Zero)),
            // Semua varian Expr lain sudah ditangani `elaborate_expr` /
            // `elaborate_expr_deep` sebelum dirutekan ke sini, jadi arm ini
            // tidak tercapai (dulu keliru memakai pesan 'not supported').
            _ => unreachable!("elaborate_expr_rest: variant handled earlier"),
        }
    }
}
