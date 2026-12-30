use super::super::util::*;
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

// Substitusi identifier dalam ekspresi + resolve typename.

impl Elaborator {
    pub(crate) fn substitute_ident_in_expr(expr: Expr, target: &str, replacement: Expr) -> Expr {
        match expr {
            Expr::Ident { ref name, .. } if name == target => replacement,
            Expr::Ident { .. } => expr,
            Expr::Value(_) | Expr::String(_) | Expr::Null | Expr::FillLit(_) => expr,
            Expr::BinaryOp { op, lhs, rhs } => Expr::BinaryOp {
                op,
                lhs: Box::new(Self::substitute_ident_in_expr(
                    *lhs,
                    target,
                    replacement.clone(),
                )),
                rhs: Box::new(Self::substitute_ident_in_expr(
                    *rhs,
                    target,
                    replacement.clone(),
                )),
            },
            Expr::UnaryOp { op, expr: inner } => Expr::UnaryOp {
                op,
                expr: Box::new(Self::substitute_ident_in_expr(
                    *inner,
                    target,
                    replacement.clone(),
                )),
            },
            Expr::Paren(inner) => Expr::Paren(Box::new(Self::substitute_ident_in_expr(
                *inner,
                target,
                replacement.clone(),
            ))),
            Expr::IncDec {
                expr: inner,
                inc,
                pre,
            } => Expr::IncDec {
                expr: Box::new(Self::substitute_ident_in_expr(
                    *inner,
                    target,
                    replacement.clone(),
                )),
                inc,
                pre,
            },
            Expr::Concat(exprs) => Expr::Concat(
                exprs
                    .into_iter()
                    .map(|e| Self::substitute_ident_in_expr(e, target, replacement.clone()))
                    .collect(),
            ),
            Expr::Replicate { count, expr: inner } => Expr::Replicate {
                count: Box::new(Self::substitute_ident_in_expr(
                    *count,
                    target,
                    replacement.clone(),
                )),
                expr: Box::new(Self::substitute_ident_in_expr(
                    *inner,
                    target,
                    replacement.clone(),
                )),
            },
            Expr::RangeSelect {
                expr: inner,
                msb,
                lsb,
            } => Expr::RangeSelect {
                expr: Box::new(Self::substitute_ident_in_expr(
                    *inner,
                    target,
                    replacement.clone(),
                )),
                msb: Box::new(Self::substitute_ident_in_expr(
                    *msb,
                    target,
                    replacement.clone(),
                )),
                lsb: Box::new(Self::substitute_ident_in_expr(
                    *lsb,
                    target,
                    replacement.clone(),
                )),
            },
            Expr::BitSelect { expr: inner, index } => Expr::BitSelect {
                expr: Box::new(Self::substitute_ident_in_expr(
                    *inner,
                    target,
                    replacement.clone(),
                )),
                index: Box::new(Self::substitute_ident_in_expr(
                    *index,
                    target,
                    replacement.clone(),
                )),
            },
            Expr::PartSelect {
                expr: inner,
                base,
                width,
            } => Expr::PartSelect {
                expr: Box::new(Self::substitute_ident_in_expr(
                    *inner,
                    target,
                    replacement.clone(),
                )),
                base: Box::new(Self::substitute_ident_in_expr(
                    *base,
                    target,
                    replacement.clone(),
                )),
                width: Box::new(Self::substitute_ident_in_expr(
                    *width,
                    target,
                    replacement.clone(),
                )),
            },
            Expr::ScopedIdent {
                package,
                item,
                line,
                col,
            } => {
                if package == target {
                    match &replacement {
                        Expr::Ident { name, .. } => Expr::ScopedIdent {
                            package: *name,
                            item,
                            line,
                            col,
                        },
                        _ => Expr::ScopedIdent {
                            package,
                            item,
                            line,
                            col,
                        },
                    }
                } else {
                    Expr::ScopedIdent {
                        package,
                        item,
                        line,
                        col,
                    }
                }
            }
            Expr::Cast { dtype, expr: inner } => Expr::Cast {
                expr: Box::new(Self::substitute_ident_in_expr(
                    *inner,
                    target,
                    replacement.clone(),
                )),
                dtype,
            },
            Expr::CastWidth { width, expr: inner } => Expr::CastWidth {
                width: Box::new(Self::substitute_ident_in_expr(
                    *width,
                    target,
                    replacement.clone(),
                )),
                expr: Box::new(Self::substitute_ident_in_expr(*inner, target, replacement)),
            },
            Expr::MemberAccess { obj, field } => Expr::MemberAccess {
                obj: Box::new(Self::substitute_ident_in_expr(
                    *obj,
                    target,
                    replacement.clone(),
                )),
                field,
            },
            Expr::TernaryOp {
                cond,
                true_expr,
                false_expr,
            } => Expr::TernaryOp {
                cond: Box::new(Self::substitute_ident_in_expr(
                    *cond,
                    target,
                    replacement.clone(),
                )),
                true_expr: Box::new(Self::substitute_ident_in_expr(
                    *true_expr,
                    target,
                    replacement.clone(),
                )),
                false_expr: Box::new(Self::substitute_ident_in_expr(
                    *false_expr,
                    target,
                    replacement.clone(),
                )),
            },
            Expr::FuncCall {
                name: n,
                args: a,
                line,
                col,
            } => Expr::FuncCall {
                name: n,
                args: a
                    .into_iter()
                    .map(|e| Self::substitute_ident_in_expr(e, target, replacement.clone()))
                    .collect(),
                line,
                col,
            },
            Expr::MethodCall {
                obj,
                method,
                args,
                with_clause,
            } => Expr::MethodCall {
                obj: Box::new(Self::substitute_ident_in_expr(
                    *obj,
                    target,
                    replacement.clone(),
                )),
                method,
                args: args
                    .into_iter()
                    .map(|e| Self::substitute_ident_in_expr(e, target, replacement.clone()))
                    .collect(),
                with_clause,
            },
            Expr::Inside {
                expr: inner,
                range_list,
            } => Expr::Inside {
                expr: Box::new(Self::substitute_ident_in_expr(
                    *inner,
                    target,
                    replacement.clone(),
                )),
                range_list: range_list
                    .into_iter()
                    .map(|e| Self::substitute_ident_in_expr(e, target, replacement.clone()))
                    .collect(),
            },
            Expr::StreamingConcat {
                op,
                slice_size,
                slices,
            } => Expr::StreamingConcat {
                op,
                slice_size: slice_size.map(|ss| {
                    Box::new(Self::substitute_ident_in_expr(
                        *ss,
                        target,
                        replacement.clone(),
                    ))
                }),
                slices: slices
                    .into_iter()
                    .map(|e| Self::substitute_ident_in_expr(e, target, replacement.clone()))
                    .collect(),
            },
            Expr::Dist { expr: inner, items } => Expr::Dist {
                expr: Box::new(Self::substitute_ident_in_expr(
                    *inner,
                    target,
                    replacement.clone(),
                )),
                items,
            },
            Expr::StructLit { members } => Expr::StructLit {
                members: members
                    .into_iter()
                    .map(|m| match m {
                        mivon_ast::expr::StructLitMember::Named(n, e) => {
                            mivon_ast::expr::StructLitMember::Named(
                                n,
                                Self::substitute_ident_in_expr(e, target, replacement.clone()),
                            )
                        }
                        mivon_ast::expr::StructLitMember::Positional(e) => {
                            mivon_ast::expr::StructLitMember::Positional(
                                Self::substitute_ident_in_expr(e, target, replacement.clone()),
                            )
                        }
                        mivon_ast::expr::StructLitMember::Default(e) => {
                            mivon_ast::expr::StructLitMember::Default(
                                Self::substitute_ident_in_expr(e, target, replacement.clone()),
                            )
                        }
                    })
                    .collect(),
            },
        }
    }

    pub(crate) fn elaborate_expr_to_signal(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
    ) -> Result<SignalId, SimError> {
        match expr {
            Expr::Ident { name, line, col } => signal_map
                .get(name)
                .ok_or_else(|| {
                    self.elab_diag_at(
                        DiagCode::UndefinedSignal,
                        format!("signal '{}' not found", name),
                        *line,
                        *col,
                    )
                })
                .copied(),
            Expr::MethodCall { .. } => Err(self.elab_diag_at(
                DiagCode::ModuleNotFound,
                "method calls cannot resolve to a signal",
                // Posisi dari chain obj (ident paling dalam — lihat
                // expr_location); (0,0) diperbolehkan → fallback nama.
                expr_location(expr).0,
                expr_location(expr).1,
            )),
            Expr::MemberAccess { .. } => Err(self.elab_diag_at(
                DiagCode::ModuleNotFound,
                "member access cannot resolve to a signal",
                expr_location(expr).0,
                expr_location(expr).1,
            )),
            _ => Err(self.elab_diag_at(
                DiagCode::ModuleNotFound,
                "expected simple signal identifier",
                expr_location(expr).0,
                expr_location(expr).1,
            )),
        }
    }

    //     Create a signal from a port connection expression.
    //     For simple identifiers, resolves directly.
    //     For compound expressions (e.g. ~clk_i), creates an implicit wire + continuous assign.
    ///
    //     `is_output`: arah koneksi. Untuk port OUTPUT/INOUT yang diconnect ke
    //     ekspresi non-trivial (bit/range-select, concat — mis. `.q(s[0])` atau
    //     `.cout (b[72:0])`), synth wire adalah signal port child (didorong child
    //     via flatten). Proses copy harus MENDORONG ekspresi parent dari synth
    //     (`assign <expr> = __port_*`), BUKAN backflow `assign __port_* = <expr>`
    //     yang membaca parent slice yang belum ter-drive (sebelumnya: parent
    //     slice tak pernah dapat nilai child — `s = xxxx`; ditemukan mivon-fuzz).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn instance_port_expr_to_signal(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &mut Vec<SignalInfo>,
        next_id: &mut SignalId,
        processes: &mut Vec<Process>,
        hint_name: &str,
        is_output: bool,
    ) -> Result<SignalId, SimError> {
        // Try simple signal resolution first
        if let Ok(sid) = self.elaborate_expr_to_signal(expr, signal_map) {
            return Ok(sid);
        }
        // F27: koneksi instance interface (`dut u_dut (.b(b))` di parent — `b`
        // adalah nama instance interface, bukan signal). Buat handle wire
        // 64-bit (lebar = port interface) agar flatten bisa mencocokkan port;
        // field diakses lewat hier_signal_map, handle ini tak pernah dibaca.
        // Juga handle `b.master` (MemberAccess modport): `master u_m(b.master)`
        // — obj `b` interface instance, modport `.master`.
        if let Expr::MemberAccess { obj, .. } = expr {
            if let Expr::Ident { name, line, col } = obj.as_ref() {
                if !signal_map.contains_key(name) && self.is_interface_instance(name.as_str()) {
                    let iface_hint = hint_name.replace('.', "_");
                    let sig_name = format!("__iface_{}", iface_hint);
                    if !signal_map.contains_key(&Symbol::intern(&sig_name)) {
                        let class_name = Some(*name);
                        let sid = *next_id;
                        *next_id += 1;
                        signals.push(SignalInfo {
                            name: Symbol::intern(&sig_name),
                            width: 64,
                            kind: SignalKind::Wire,
                            net_type: NetType::Wire,
                            multi_driver: false,
                            init_val: mivon_ir::LogicVec::new(64),
                            array_depth: 1,
                            elem_width: 64,
                            array_dims: vec![],
                            class_name,
                            is_string: false,
                            is_mailbox: false,
                            is_semaphore: false,
                            is_real: false,
                            is_2state: true,
                            is_dynamic: false,
                            is_queue: false,
                            is_associative: false,
                            is_signed: false,
                            is_const: false,
                            msb: 63,
                            lsb: 0,
                            struct_fields: vec![],
                            packed_dims: vec![],
                            delay_rise: None,
                            delay_fall: None,
                            iface_type: None,
                            iface_modport: None,
                        });
                        return Ok(sid);
                    }
                    return signal_map
                        .get(&Symbol::intern(&sig_name))
                        .copied()
                        .ok_or_else(|| {
                            self.elab_diag_at(
                                mivon_core::diagnostics::diagnostic::DiagCode::UndefinedSignal,
                                format!("interface handle '{}' not found", sig_name),
                                *line,
                                *col,
                            )
                        });
                }
            }
        }
        if let Expr::Ident { name, .. } = expr {
            if !signal_map.contains_key(name) && self.is_interface_instance(name.as_str()) {
                // Nama unik per koneksi (hint = `inst.port`) agar dua koneksi
                // ke instance interface yang sama tidak menabrak nama signal.
                let sig_name = format!(
                    "__iface_{}",
                    if hint_name.is_empty() {
                        name.as_str().to_string()
                    } else {
                        hint_name.replace('.', "_")
                    }
                );
                // F28: simpan NAMA INSTANCE interface di class_name — dipakai
                // flatten utk membuat alias hier `port.<field> -> inst.<field>`
                // (nama port child bisa berbeda dari nama instance parent).
                // class_name handle interface tidak dipakai sebagai object.
                let class_name = Some(Symbol::intern(name.as_str()));
                let sid = *next_id;
                *next_id += 1;
                signals.push(SignalInfo {
                    name: Symbol::intern(&sig_name),
                    width: 64,
                    kind: SignalKind::Wire,
                    net_type: NetType::Wire,
                    multi_driver: false,
                    init_val: mivon_ir::LogicVec::new(64),
                    array_depth: 1,
                    elem_width: 64,
                    array_dims: vec![],
                    class_name,
                    is_string: false,
                    is_mailbox: false,
                    is_semaphore: false,
                    is_real: false,
                    is_2state: true,
                    is_dynamic: false,
                    is_queue: false,
                    is_associative: false,
                    is_signed: false,
                    is_const: false,
                    msb: 63,
                    lsb: 0,
                    struct_fields: vec![],
                    packed_dims: vec![],
                    delay_rise: None,
                    delay_fall: None,
                    iface_type: None,
                    iface_modport: None,
                });
                return Ok(sid);
            }
        }
        // For compound expressions, create an implicit wire
        let width_val = match compute_expr_width(
            expr,
            signal_map,
            signals,
            &self.param_vals,
            &self.package_symbols,
        ) {
            Ok(w) => w,
            // Referensi hierarkis ke port instance (`id_stage_i.fetch_entry_valid_i`)
            // — lebar dari koneksi port instance di module induk.
            Err(e) => match self.resolve_hier_member_width(expr, signal_map, signals) {
                Some(w) => w,
                // Fallback terakhir: lebar port module anak (`instr_tracer_i.ld_valid`).
                None => match self.child_port_width_from_hint(hint_name, signal_map, signals) {
                    Some(w) => w,
                    None => {
                        // Lokasi dari ekspresi koneksi port (port 'i.L' di baris instance)
                        // agar E2003 punya snippet — dulu elab_diag tanpa lokasi lalu
                        // fallback find_name_in_source gagal untuk nama dotted yang
                        // terpisah spasi di source (`i .L`) → diagnostik tanpa lokasi
                        // (temuan fuzzer O2 diag_missing). (0,0) tetap fallback lama.
                        let (e_l, e_c) = expr_location(expr);
                        return Err(self.elab_diag_at(
                            mivon_core::diagnostics::diagnostic::DiagCode::WidthMismatch,
                            format!("width computation failed for port '{}': {}", hint_name, e),
                            e_l,
                            e_c,
                        ));
                    }
                },
            },
        };
        let width = if width_val > 0 { width_val } else { 1 };
        if width > 1_000_000 {
            eprintln!(
                "[DBG-WIDTH] port '{}' huge width {} expr={:?} in module {}",
                hint_name,
                width,
                expr,
                self.current_module.map(|s| s.as_str()).unwrap_or("?")
            );
            if let Expr::Concat(items) = expr {
                for it in items {
                    let w = compute_expr_width(
                        it,
                        signal_map,
                        signals,
                        &self.param_vals,
                        &self.package_symbols,
                    )
                    .unwrap_or(0);
                    eprintln!("[DBG-WIDTH]   item {:?} width={}", it, w);
                }
            }
        }
        // Create a unique implicit signal name
        let sig_name = format!("__port_{}", hint_name.replace('.', "_"));
        let sid = *next_id;
        *next_id += 1;
        signals.push(SignalInfo {
            name: Symbol::intern(&sig_name),
            width,
            kind: SignalKind::Wire,
            net_type: NetType::Wire,
            multi_driver: false,
            init_val: mivon_ir::LogicVec::fill(mivon_ir::LogicVal::Z, width),
            array_depth: 1,
            elem_width: width,
            array_dims: vec![],
            class_name: None,
            is_string: false,
            is_mailbox: false,
            is_semaphore: false,
            is_real: false,
            is_2state: false,
            is_dynamic: false,
            is_queue: false,
            is_associative: false,
            is_signed: false,
            is_const: false,
            msb: width - 1,
            lsb: 0,
            struct_fields: vec![],
            packed_dims: vec![],
            delay_rise: None,
            delay_fall: None,
            iface_type: None,
            iface_modport: None,
        });
        // Tambah proses. Arah tergantung port direction:
        // - INPUT: `assign __port_* = <expr>` — ekspresi parent → synth wire
        //   (child membaca nilai tersebut).
        // - OUTPUT/INOUT: `assign <expr-lvalue> = __port_*` — synth wire (yang
        //   didorong child via flatten remap) MENDORONG ekspresi parent.
        //   Tanpa proses ini, slice parent (mis. `s[0]`, `b[72:0]`) TIDAK
        //   pernah menerima nilai child → `sum = xxxx` (ditemukan mivon-fuzz).
        let port_name = Symbol::intern(&format!("port_assign_{}", hint_name.replace('.', "_")));
        if is_output {
            // Jalur lvalue: `expr` yang sama kini menjadi target tulis
            // (bit/range select/concat dari signal parent). Gagal elaborate
            // (mis. index dinamis) → fallback no-op (tulis synth ke sintas
            // sendiri); jangan blokir desain.
            let lv = self
                .elaborate_lvalue(expr, signal_map, signals)
                .unwrap_or(IrLValue::Signal(sid, 0));
            processes.push(Process::Combinational {
                name: port_name,
                sensitivity: vec![SignalSensitivity::whole(sid)],
                body: vec![IrStmt::BlockingAssign {
                    lhs: lv,
                    rhs: IrExpr::Signal(sid, 0),
                    delay: None,
                }],
            });
        } else {
            let ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
            let sensitivity = collect_sensitivity(expr, signal_map)
                .into_iter()
                .map(SignalSensitivity::whole)
                .collect();
            processes.push(Process::Combinational {
                name: port_name,
                sensitivity,
                body: vec![IrStmt::BlockingAssign {
                    lhs: IrLValue::Signal(sid, 0),
                    rhs: ir_expr,
                    delay: None,
                }],
            });
        }
        Ok(sid)
    }

    //     F27: apakah `name` adalah nama instance interface di module yang sedang
    //     dielaborasi (bukan signal). Dipakai koneksi port `.b(b)` agar instance
    //     interface bisa disambungkan ke port interface child module.
    //     Verilog-2001 implicit net: identifier TAK DIKENAL yang dipakai sebagai
    //     koneksi port instance otomatis menjadi wire 1-bit (aturan implicit net
    //     untuk koneksi output/inout). Contoh OpenTitan: `prim_sec_anchor_buf u
    //     (.out_o({diff_n_buf, diff_p_buf}))` — `diff_n_buf`/`diff_p_buf` tidak
    //     dideklarasikan di module tapi sah; pola sama untuk `scanmode` di
    //     chip_earlgrey_cw340 dan `es_rng_fips` di chip_darjeeling_asic. Tidak
    //     menyentuh: konstanta (param_vals/pkg_param_ctx), system `$`, `this`,
    //     `uvm_test_top`, nama instance interface (ditangani terpisah), dan
    //     hier-ref (nama mengandung `.`).
    pub(crate) fn implicit_declare_port_idents(
        &self,
        expr: &Expr,
        signal_map: &mut HashMap<Symbol, SignalId>,
        signals: &mut Vec<SignalInfo>,
        next_id: &mut SignalId,
    ) {
        fn walk(e: &Expr, out: &mut Vec<&str>) {
            match e {
                Expr::Ident { name, .. } => out.push(name.as_str()),
                Expr::MemberAccess { obj, .. } => walk(obj, out),
                Expr::BitSelect { expr, .. }
                | Expr::RangeSelect { expr, .. }
                | Expr::PartSelect { expr, .. }
                | Expr::Paren(expr) => walk(expr, out),
                Expr::Concat(parts) => {
                    for p in parts {
                        walk(p, out);
                    }
                }
                Expr::Replicate { expr, .. } => walk(expr, out),
                Expr::UnaryOp { expr, .. } => walk(expr, out),
                Expr::BinaryOp { lhs, rhs, .. } => {
                    walk(lhs, out);
                    walk(rhs, out);
                }
                Expr::TernaryOp {
                    cond,
                    true_expr,
                    false_expr,
                    ..
                } => {
                    walk(cond, out);
                    walk(true_expr, out);
                    walk(false_expr, out);
                }
                _ => {}
            }
        }
        let mut names = Vec::new();
        walk(expr, &mut names);
        for name in names {
            if name.starts_with('$')
                || name == "this"
                || name == "uvm_test_top"
                || name.contains('.')
                || name.contains('[')
            {
                continue;
            }
            let sym = Symbol::intern(name);
            if signal_map.contains_key(&sym) {
                continue;
            }
            if self.param_vals.contains_key(&sym) || self.pkg_param_ctx.contains_key(&sym) {
                continue;
            }
            if self.is_interface_instance(name) {
                continue;
            }
            let sid = *next_id;
            *next_id += 1;
            signal_map.insert(sym, sid);
            signals.push(SignalInfo {
                name: sym,
                width: 1,
                kind: SignalKind::Wire,
                net_type: NetType::Wire,
                multi_driver: false,
                init_val: mivon_ir::LogicVec::fill(mivon_ir::LogicVal::Z, 1),
                array_depth: 1,
                elem_width: 1,
                array_dims: vec![],
                class_name: None,
                is_string: false,
                is_mailbox: false,
                is_semaphore: false,
                is_real: false,
                is_2state: false,
                is_dynamic: false,
                is_queue: false,
                is_associative: false,
                is_signed: false,
                is_const: false,
                msb: 0,
                lsb: 0,
                struct_fields: vec![],
                packed_dims: vec![],
                delay_rise: None,
                delay_fall: None,
                iface_type: None,
                iface_modport: None,
            });
        }
    }

    pub(crate) fn is_interface_instance(&self, name: &str) -> bool {
        let Some(cur) = self.current_module else {
            return false;
        };
        let sym = Symbol::intern(name);
        let Some(m) = self.design.modules.iter().find(|m| m.name == cur) else {
            return false;
        };
        m.items.iter().any(|it| match it {
            ModuleItem::Instance(inst) => {
                inst.instance_name == sym
                    && self
                        .design
                        .interfaces
                        .iter()
                        .any(|i| i.name == inst.module_name)
            }
            _ => false,
        })
    }

    pub(crate) fn resolve_typedef_width(
        &self,
        dtype: &DataType,
        range: Option<&ExprRange>,
    ) -> usize {
        self.resolve_typedef_width_dims(dtype, range, &[], &self.param_vals)
    }

    //     Tandai nama typedef sebagai queue (`[$]`) / dynamic (`[]`) agar saat
    //     membuat signal var/port bertipe `UserDefined(name)` bisa dimodelkan
    //     sebagai queue/dynamic (bukan skalar). Dipanggil di setiap situs
    //     registrasi typedef (package import / module item / $unit).
    pub(crate) fn register_typedef_kind(&mut self, td: &mivon_ast::types::TypedefDecl) {
        if td.is_queue {
            self.typedef_queue.insert(td.name);
        }
        if td.is_dynamic {
            self.typedef_dynamic.insert(td.name);
        }
    }

    //     Apakah nama tipe merujuk typedef queue/dynamic. Menerima nama polos
    //     maupun berkualifikasi (`pkg::Q`, `pkg.Q`) — fallback ke nama dasar
    //     setelah `::`/`.`. Catatan: set-nya GLOBAL per nama (sama seperti
    //     `typedef_map`); desain yang memakai nama typedef sama untuk tipe
    //     berbeda di dua unit sudah di luar asumsi (lihat komentar typedef_map).
    pub(crate) fn typedef_kind(&self, name: Symbol) -> (bool, bool) {
        let base = name
            .as_str()
            .rsplit([':', '.'])
            .next()
            .unwrap_or(name.as_str());
        let base_sym = Symbol::intern(base);
        (
            self.typedef_queue.contains(&name) || self.typedef_queue.contains(&base_sym),
            self.typedef_dynamic.contains(&name) || self.typedef_dynamic.contains(&base_sym),
        )
    }

    //     Resolve lebar typedef, mengalikan semua packed dimensions (range
    //     pertama + `extra_packed_dims`). Untuk `[4:0][4:0][W-1:0]` hasilnya
    //     5 * 5 * W. `const_eval_params` dipakai agar batas yang memakai
    //     parameter modul (mis. `W`) bisa di-resolve.
    pub(crate) fn resolve_typedef_width_dims(
        &self,
        dtype: &DataType,
        range: Option<&ExprRange>,
        extra_packed_dims: &[ExprRange],
        params: &HashMap<Symbol, i64>,
    ) -> usize {
        let mut total = 1usize;
        let mut any = false;
        let eval = |er: &ExprRange, total: &mut usize, any: &mut bool| {
            let msb = const_eval_params(&er.msb, params).or_else(|_| const_eval_simple(&er.msb));
            let lsb = const_eval_params(&er.lsb, params).or_else(|_| const_eval_simple(&er.lsb));
            if let (Ok(msb), Ok(lsb)) = (msb, lsb) {
                let w = if msb >= lsb {
                    (msb - lsb + 1) as usize
                } else {
                    (lsb - msb + 1) as usize
                };
                if w > 0 {
                    *total *= w;
                    *any = true;
                }
            }
        };
        if let Some(er) = range {
            eval(er, &mut total, &mut any);
        }
        for er in extra_packed_dims {
            eval(er, &mut total, &mut any);
        }
        if any {
            return total;
        }
        match dtype {
            DataType::UserDefined(name) => self.typedef_map.get(name).copied().unwrap_or(64),
            DataType::Signed(inner) => self.resolve_typedef_width(inner, None),
            DataType::StructType { .. } | DataType::UnionType { .. } => {
                // Lebar typedef struct/union harus dihitung dari MEMBER, bukan
                // `dtype.width()` — yang menganggap member tanpa range eksplisit
                // (termasuk nested typedef struct seperti `phy_status_t
                // phy_status;`) sebagai 1-bit. Akibatnya `typedef struct {
                // phy_status_t phy_status; logic [7:0] other; } hw2reg_t;`
                // di-size 1+8=9 (harus 5+8=13) → bit-select member struct
                // bersarang OOB / salah. `compute_struct_fields` menghitung
                // lebar per member via `struct_field_from_member` (range →
                // typedef → nested struct), jadi konsisten dgn struct_fields
                // yang dipakai member access.
                let fields = self.compute_struct_fields(dtype);
                if fields.is_empty() {
                    dtype.width()
                } else if matches!(dtype, DataType::UnionType { .. }) {
                    fields.iter().map(|f| f.width).max().unwrap_or(1)
                } else {
                    fields.iter().map(|f| f.width).sum()
                }
            }
            _ => dtype.width(),
        }
    }

    //     Untuk `pkg::ARR[idx]` dengan `ARR` array param package (tersimpan di
    //     `pkg_const_arrays`) dan index dinamis/konstan yang tidak ter-fold:
    //     bangun ulang konstanta array penuh dari elemen-elemennya + lebar
    //     elemen (`total_width / jumlah_elemen`). Mengembalikan None bila bukan
    //     array param package atau lebarnya tidak bisa ditentukan → fallback ke
    //     bit-select biasa.
    ///
    //     Konteks bug: `parameter logic [15:0][3:0] PRESENT_SBOX4 = {...}` di
    //     prim_cipher_pkg dipakai `PRESENT_SBOX4[x[k*4 +: 4]]`. `pkg::SBOX`
    //     ter-flatten ke ELEMEN PERTAMA di param context, sehingga bit-select
    //     dinamis menghasilkan part-select lebar 1 pada nilai yang salah — sbox
    //     bernilai salah + WR0102 `lhs=4, rhs=1` (496x per desain).
    pub(crate) fn pkg_array_param_element(
        &self,
        inner_ast: &Expr,
        _inner_ir: &IrExpr,
    ) -> Option<(IrExpr, usize)> {
        let Expr::ScopedIdent { package, item, .. } = inner_ast else {
            return None;
        };
        let qualified = Symbol::intern(&format!("{}::{}", package.as_str(), item.as_str()));
        let elems = self.pkg_const_arrays.get(&qualified)?;
        if elems.is_empty() {
            return None;
        }
        // Total width dari default expression param (struktur AST): untuk
        // `{4'h2, 4'h1, ...}` → 64. Nilai hasil eval tidak bisa dipakai
        // (i64 tanpa info lebar; `pkg::name` malah berisi elemen pertama).
        let total_w = (|| {
            let pkg_items = self.package_symbols.get(package)?;
            let mivon_ast::types::PackageItem::Param(p) = pkg_items.get(item)? else {
                return None;
            };
            let default = p.default.as_ref()?;
            const_fold_width(default, &self.param_vals)
        })()?;
        if total_w == 0 || total_w > 64 || total_w % elems.len() != 0 {
            return None;
        }
        let elem_w = total_w / elems.len();
        if elem_w == 0 {
            return None;
        }
        let mask = if elem_w >= 64 {
            u64::MAX
        } else {
            (1u64 << elem_w) - 1
        };
        let mut acc: u64 = 0;
        for (i, v) in elems.iter().enumerate() {
            acc |= (*v as u64 & mask) << (i * elem_w);
        }
        Some((IrExpr::Const(LogicVec::from_u64(acc, total_w)), elem_w))
    }

    pub(crate) fn resolve_typename_for_expr(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> String {
        match expr {
            Expr::Ident { name, .. } => {
                if let Some(sig_id) = signal_map.get(name) {
                    let info = &signals[*sig_id];
                    let type_str = match info.kind {
                        SignalKind::Logic => "logic",
                        SignalKind::Reg => "reg",
                        SignalKind::Wire => "wire",
                        SignalKind::Input => "input",
                        SignalKind::Output => "output",
                        SignalKind::Inout => "inout",
                    };
                    let signed_str = if info.is_signed { " signed" } else { "" };
                    format!("{}{} [{}:{}]", type_str, signed_str, info.msb, info.lsb)
                } else if self.param_vals.contains_key(name) {
                    "parameter".to_string()
                } else {
                    "unknown".to_string()
                }
            }
            Expr::Value(v) => match v {
                mivon_ast::Value::Decimal(_) => "int".to_string(),
                mivon_ast::Value::Real(_) => "real".to_string(),
                mivon_ast::Value::Binary { .. }
                | mivon_ast::Value::Hex { .. }
                | mivon_ast::Value::Octal { .. } => "logic".to_string(),
            },
            Expr::String(_) => "string".to_string(),
            Expr::BitSelect { expr: inner, .. } | Expr::RangeSelect { expr: inner, .. } => {
                self.resolve_typename_for_expr(inner, signal_map, signals)
            }
            Expr::Paren(inner) => self.resolve_typename_for_expr(inner, signal_map, signals),
            Expr::Cast { dtype, .. } => format!("{}", dtype),
            Expr::ScopedIdent { package, item, .. } => {
                format!("{}::{}", package, item)
            }
            Expr::Concat(items) => {
                if items.is_empty() {
                    "logic".to_string()
                } else {
                    let first = self.resolve_typename_for_expr(&items[0], signal_map, signals);
                    format!("{} (concat)", first)
                }
            }
            Expr::Replicate { expr: inner, .. } => {
                self.resolve_typename_for_expr(inner, signal_map, signals)
            }
            _ => "unknown".to_string(),
        }
    }
}
