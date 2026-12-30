use super::super::util::*;
use super::expr::sub_elem_width_from_packed;
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::diagnostics::suggest::suggest_name;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

// Elaborasi ekspresi dalam-dalam (recursive).

impl Elaborator {
    pub(crate) fn elaborate_expr_deep(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Result<IrExpr, SimError> {
        match expr {
            Expr::Ident { name, .. } if name == "this" => Ok(IrExpr::This),
            Expr::Value(v) => {
                let lv = value_to_logicvec(v);
                // ROUND 36 (LRM §6.8.1 + §11.8.2): literal desimal UNSIZED
                // (`5`, `2`) bersifat SIGNED di SV. Tanpa ini `a < 0` dan
                // `a / 2` (a int) bergantung pada aturan `||` yang salah utk
                // operand unsigned (`a < 8'hFF` jadi signed padahal LRM
                // bilang unsigned). Sized literal tetap unsigned kecuali
                // suffix `s` (is_signed: true).
                let is_signed = matches!(v, Value::Decimal(_))
                    || matches!(
                        v,
                        Value::Binary {
                            is_signed: true,
                            ..
                        } | Value::Hex {
                            is_signed: true,
                            ..
                        } | Value::Octal {
                            is_signed: true,
                            ..
                        }
                    );
                if matches!(v, Value::Real(_)) {
                    // Literal real → `RealConst` (penanda tipe real; nilai
                    // bit identik Const 64-bit). Tanpa penanda, `%f` dari
                    // `1.5` membaca bit-pattern sebagai integer (4.6e18).
                    return Ok(IrExpr::RealConst(lv));
                }
                if is_signed {
                    Ok(IrExpr::Signed(Box::new(IrExpr::Const(lv))))
                } else {
                    Ok(IrExpr::Const(lv))
                }
            }
            Expr::FillLit(val) => Ok(IrExpr::FillLit(*val)),
            Expr::Ident { name, line, col } => {
                if name.starts_with("$") {
                    return Ok(IrExpr::SysFunc {
                        name: *name,
                        args: vec![],
                        line: *line,
                        col: *col,
                    });
                }
                // F18: `uvm_test_top` — handle global ke root test UVM (dibuat
                // oleh run_test/execute_phases). Di-resolve di evaluator ke
                // root_test_obj_id; 0 (null) bila tidak ada test.
                if name.as_str() == "uvm_test_top" {
                    return Ok(IrExpr::SysFunc {
                        name: *name,
                        args: vec![],
                        line: *line,
                        col: *col,
                    });
                }
                // LANG-40: ident yang merupakan `let` tanpa parameter —
                // elaborate body let (alias ekspresi, IEEE 1800-2017 §11.12.2).
                if let Some(ld) = self.let_decls.get(name) {
                    if ld.params.is_empty() {
                        return self.elaborate_expr(&ld.expr, signal_map, signals);
                    }
                }
                // Iterator implisit `item` di dalam `with` clause array method
                // (`q.find with (item > 3)`, LRM 1800 §7.12.1) — di-bind
                // evaluator ke `method_locals` (lihat check_with_clause /
                // eval_with_value). Di-emit sebagai HierRef agar name-keyed.
                if self.with_item_bound.get() && name.as_str() == "item" {
                    return Ok(IrExpr::HierRef(*name));
                }
                // Check if this ident is a parameter (from param_vals or effective_params)
                if let Some(&val) = self.param_vals.get(name) {
                    // ELAB-13: pakai lebar deklarasi param (range/tipe/literal);
                    // tanpa itu param 8'd1 menjadi Const 64 bit dan ~(a + P)
                    // melebar ke 64 bit. Fallback 64 bit = perilaku lama.
                    let width = self.param_widths.get(name).copied().unwrap_or(64);
                    return Ok(super::sign::const_or_signed(
                        LogicVec::from_u64(val as u64, width),
                        self.param_is_signed.contains(name),
                    ));
                }
                // Enum member plain dari package (di-build oleh build_pkg_param_ctx
                // dengan nilai sequential). Case label seperti `DmaXfer1BperTxn:`
                // atau `MuBi4True:` di-resolve ke konstanta, bukan E2001.
                if let Some(&val) = self.pkg_param_ctx.get(name) {
                    return Ok(IrExpr::Const(LogicVec::from_u64(val as u64, 64)));
                }
                let sig_id = signal_map.get(name).ok_or_else(|| {
                    let mut candidates: Vec<&str> = signal_map.keys().map(|s| s.as_str()).collect();
                    for k in self.param_vals.keys() {
                        candidates.push(k.as_str());
                    }
                    for k in self.pkg_param_ctx.keys() {
                        candidates.push(k.as_str());
                    }
                    let hint = suggest_name(name.as_str(), candidates.into_iter())
                        .map(|(s, _)| format!(" — did you mean '{}'?", s))
                        .unwrap_or_default();
                    self.elab_diag_at(
                        DiagCode::UndefinedSignal,
                        format!("signal '{}' not found{}", name, hint),
                        *line,
                        *col,
                    )
                })?;
                Ok(IrExpr::Signal(*sig_id, 0))
            }
            Expr::ScopedIdent {
                package,
                item,
                line,
                col,
            } => {
                // Enum member atau konstanta lain yang sudah di-flatten ke
                // param_vals sebagai qualified name `pkg::member` oleh
                // build_pkg_param_ctx (enum member TIDAK terdaftar sebagai
                // PackageItem, jadi tidak ada di package_symbols).
                let qualified = Symbol::intern(&format!("{}::{}", package.as_str(), item.as_str()));
                if let Some(&val) = self.param_vals.get(&qualified) {
                    // Param package terdaftar qualified di param_widths /
                    // param_is_signed (module_param_meta) — pakai lebar &
                    // signedness deklarasinya (ELAB-13 (11)); enum member
                    // tetap 64 bit unsigned seperti sebelumnya.
                    let (width, signed) = match self.param_widths.get(&qualified).copied() {
                        Some(w) => (w, self.param_is_signed.contains(&qualified)),
                        // Referensi `pkg::NAME` penuh TANPA import: nama
                        // qualified tidak disemai module_param_meta, jadi
                        // lebar/signedness diambil dari deklarasi param.
                        None => match self.package_symbols.get(package).and_then(|m| m.get(item)) {
                            Some(PackageItem::Param(p)) => (
                                crate::util::param_util::param_static_width(p, &self.param_vals)
                                    .unwrap_or(64),
                                super::sign::param_decl_is_signed(p),
                            ),
                            _ => (64, false),
                        },
                    };
                    return Ok(super::sign::const_or_signed(
                        LogicVec::from_u64(val as u64, width),
                        signed,
                    ));
                }
                // Context package global (build_pkg_param_ctx) — qualified
                // `pkg::member` untuk enum member & konstanta package. Contoh
                // nyata OpenTitan DV: `dv_utils_pkg::Device` (member enum
                // `if_mode_e`) dipakai di `push_pull_if`.
                if let Some(&val) = self.pkg_param_ctx.get(&qualified) {
                    return Ok(IrExpr::Const(LogicVec::from_u64(val as u64, 64)));
                }
                if let Some(pkg_items) = self.package_symbols.get(package) {
                    if let Some(pkg_item) = pkg_items.get(item) {
                        match pkg_item {
                            PackageItem::Param(p) => {
                                if let Some(expr) = &p.default {
                                    if let Ok(val) = const_eval_with_params(expr, &self.param_vals)
                                    {
                                        // Signed bila tipe param signed (sama
                                        // dgn jalur plain param di atas), dan
                                        // lebar deklarasi (ELAB-13 (11)).
                                        let psign = super::sign::param_decl_is_signed(p);
                                        let w = crate::util::param_util::param_static_width(
                                            p,
                                            &self.param_vals,
                                        )
                                        .unwrap_or(64);
                                        let val = crate::util::param_util::normalize_param_value(
                                            p,
                                            val,
                                            &self.param_vals,
                                        );
                                        return Ok(super::sign::const_or_signed(
                                            LogicVec::from_u64(val as u64, w),
                                            psign,
                                        ));
                                    }
                                }
                                return Err(self.elab_diag_at(
                                    DiagCode::ParamMismatch,
                                    format!("package param '{}.{}' has no default", package, item),
                                    *line,
                                    *col,
                                ));
                            }
                            PackageItem::Typedef(td) => {
                                // `pkg::TypeName` dipakai sebagai ekspresi (mis. cast atau
                                // type-param). Kembalikan lebar typedef sebagai konstanta
                                // sehingga ekspresi yang memakai hasil ini masih valid.
                                let w = self.resolve_typedef_width_dims(
                                    &td.dtype,
                                    td.range.as_ref(),
                                    &td.extra_packed_dims,
                                    &self.param_vals,
                                );
                                return Ok(IrExpr::Const(LogicVec::from_u64(w as u64, 32)));
                            }
                            // Package variable (mis. `sec_cm_pkg::sec_cm_if_proxy_q`
                            // — queue of class handles di DV). Dipakai sebagai
                            // receiver method (`pkg::var.push_back(...)`) atau
                            // referensi objek. Bukan konstanta — kembalikan
                            // handle 0 (null) + warning agar elaborasi interface
                            // DV tidak gagal total; runtime method-call pada
                            // objek 0 menjadi no-op.
                            PackageItem::Decl(_) => {
                                self.elab_warn_at(
                                    DiagCode::ModuleNotFound,
                                    format!(
                                        "package variable '{}.{}' treated as null handle (0) in expression context",
                                        package, item
                                    ),
                                    *line,
                                    *col,
                                );
                                return Ok(IrExpr::Const(LogicVec::from_u64(0, 64)));
                            }
                            _ => {
                                return Err(self.elab_diag_at(
                                    DiagCode::ModuleNotFound,
                                    format!(
                                        "'{}' is not a constant in package '{}'",
                                        item, package
                                    ),
                                    *line,
                                    *col,
                                ))
                            }
                        }
                    }
                }
                Err(self.elab_diag_at(
                    DiagCode::ModuleNotFound,
                    format!("'{}' not found in package '{}'", item, package),
                    *line,
                    *col,
                ))
            }
            Expr::RangeSelect {
                expr: inner,
                msb,
                lsb,
            } => {
                // Const-fold array/param range select (e.g. `pkg::ARR[3:0]`)
                if let Some(folded) = self.try_fold_const(expr, signal_map)? {
                    return Ok(folded);
                }
                let inner_expr = self.elaborate_expr(inner, signal_map, signals)?;
                if let (Ok(msb_c), Ok(lsb_c)) = (
                    const_eval_params(msb, &self.param_vals),
                    const_eval_params(lsb, &self.param_vals),
                ) {
                    let msb_c = msb_c.max(0) as usize;
                    let lsb_c = lsb_c.max(0) as usize;
                    // `q[a:b]` pada QUEUE/dynamic array (atau hasil method yang
                    // mengembalikan queue, `q.unique()[a:b]`) = potongan ELEMEN
                    // (LRM 1800 §7.12.1), bukan potongan BIT. Tanpa ini
                    // `q[0:1]` = bit 0..1 → queue hasil kosong/salah.
                    // Rentang ASCENDING (a<=b) → potongan elemen a..b, di-encode
                    // sebagai bit-range ber-align elemen (`a*ew .. (b+1)*ew-1`);
                    // runtime meng-clamp ke size aktual (batas atas) & memotong
                    // elemen di luar batas (§7.12.1). Rentang DESCENDING (a>b) →
                    // queue KOSONG (§7.12.1), bukan bit-range.
                    if let Some(ew) = self.array_method_result_elem_width(&inner_expr, signals) {
                        if ew > 0 {
                            if msb_c > lsb_c {
                                return Ok(IrExpr::Const(LogicVec::new(0)));
                            }
                            let bit_lsb = msb_c.saturating_mul(ew);
                            let bit_msb = (lsb_c + 1).saturating_mul(ew) - 1;
                            return Ok(if let IrExpr::Signal(sid, _) = &inner_expr {
                                IrExpr::RangeSelect(*sid, bit_msb, bit_lsb)
                            } else {
                                IrExpr::ExprRangeSelect(Box::new(inner_expr), bit_msb, bit_lsb)
                            });
                        }
                    }
                    if let IrExpr::Signal(sid, _) = &inner_expr {
                        // Indeks deklarasi (`a[hi:lo]`) → POSISI bit fisik
                        // (rentang menaik `[0:3]` & lsb != 0 `[7:4]` terbalik/geser).
                        let sig = &signals[*sid];
                        let msb_p = index_to_bitpos(msb_c, sig.msb, sig.lsb);
                        let lsb_p = index_to_bitpos(lsb_c, sig.msb, sig.lsb);
                        Ok(IrExpr::RangeSelect(*sid, msb_p, lsb_p))
                    } else {
                        Ok(IrExpr::ExprRangeSelect(Box::new(inner_expr), msb_c, lsb_c))
                    }
                } else {
                    // Fallback width-aware: bound memakai `$bits(typedef)` dsb yang
                    // tidak bisa const-eval skalar tapi lebar typenya diketahui.
                    let msb_v = width::eval_width_aware_param(
                        msb,
                        signal_map,
                        signals,
                        &self.param_vals,
                        &self.package_symbols,
                    );
                    let lsb_v = width::eval_width_aware_param(
                        lsb,
                        signal_map,
                        signals,
                        &self.param_vals,
                        &self.package_symbols,
                    );
                    match (msb_v, lsb_v) {
                        (Some(m), Some(l)) => {
                            let (msb_c, lsb_c) = (m.max(0) as usize, l.max(0) as usize);
                            if let IrExpr::Signal(sid, _) = &inner_expr {
                                // Indeks deklarasi → posisi bit fisik (lihat arm
                                // di atas: rentang menaik / lsb != 0).
                                let sig = &signals[*sid];
                                let msb_p = index_to_bitpos(msb_c, sig.msb, sig.lsb);
                                let lsb_p = index_to_bitpos(lsb_c, sig.msb, sig.lsb);
                                Ok(IrExpr::RangeSelect(*sid, msb_p, lsb_p))
                            } else {
                                Ok(IrExpr::ExprRangeSelect(Box::new(inner_expr), msb_c, lsb_c))
                            }
                        }
                        _ => {
                            // Fallback: try to get width from signal info
                            // when bounds can't be const-evaluated.
                            if let Some(msb_v) = msb_v {
                                if let Some(lsb_v) = lsb_v {
                                    let (msb_c, lsb_c) =
                                        (msb_v.max(0) as usize, lsb_v.max(0) as usize);
                                    if let IrExpr::Signal(sid, _) = &inner_expr {
                                        let sig = &signals[*sid];
                                        let msb_p = index_to_bitpos(msb_c, sig.msb, sig.lsb);
                                        let lsb_p = index_to_bitpos(lsb_c, sig.msb, sig.lsb);
                                        return Ok(IrExpr::RangeSelect(*sid, msb_p, lsb_p));
                                    } else {
                                        return Ok(IrExpr::ExprRangeSelect(
                                            Box::new(inner_expr),
                                            msb_c,
                                            lsb_c,
                                        ));
                                    }
                                }
                            }
                            // Bounds tidak konstan → range-select dinamis
                            // `[msb:lsb]` diturunkan ke ExprPartSelect
                            // (base=lsb, width=msb-lsb+1) yang dievaluasi
                            // runtime oleh engine.
                            let msb_ir = self.elaborate_expr(msb, signal_map, signals)?;
                            let lsb_ir = self.elaborate_expr(lsb, signal_map, signals)?;
                            let width_ir = IrExpr::BinaryOp(
                                BinaryIrOp::Add,
                                Box::new(IrExpr::BinaryOp(
                                    BinaryIrOp::Sub,
                                    Box::new(msb_ir),
                                    Box::new(lsb_ir.clone()),
                                )),
                                Box::new(IrExpr::Const(LogicVec::from_u64(1, 32))),
                            );
                            Ok(IrExpr::ExprPartSelect(
                                Box::new(inner_expr),
                                Box::new(lsb_ir),
                                Box::new(width_ir),
                            ))
                        }
                    }
                }
            }
            Expr::BitSelect { expr: inner, index } => {
                // Const-fold array/param element select (e.g. `pkg::ARR[2]` via
                // flattened param_vals key `ARR[2]`). Falls through if not constant.
                if let Some(folded) = self.try_fold_const(expr, signal_map)? {
                    return Ok(folded);
                }
                let inner_expr = self.elaborate_expr(inner, signal_map, signals)?;
                // Array param package dengan index dinamis/konstan yang tidak
                // ter-fold: `pkg::ARR[idx]` harus memilih ELEMEN (lebar elem_w),
                // bukan bit tunggal. Tanpa ini `PRESENT_SBOX4[x[k*4 +: 4]]`
                // menjadi part-select lebar 1 → nilai sbox salah + WR0102 palsu.
                if let Some((arr_const, elem_w)) = self.pkg_array_param_element(inner, &inner_expr)
                {
                    let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                    let base_expr = IrExpr::BinaryOp(
                        BinaryIrOp::Mul,
                        Box::new(index_expr),
                        Box::new(IrExpr::Const(LogicVec::from_u64(elem_w as u64, 32))),
                    );
                    return Ok(IrExpr::ExprPartSelect(
                        Box::new(arr_const),
                        Box::new(base_expr),
                        Box::new(IrExpr::Const(LogicVec::from_u64(elem_w as u64, 32))),
                    ));
                }
                // `q.unique()[i]` / `q.find with (…)[i]`: base adalah METHOD yang
                // mengembalikan queue → indeks = indeks ELEMEN (potong
                // elem_width bit), bukan bit tunggal (LRM §7.12.1). Tanpa ini
                // `q.unique()[1]` membaca bit ke-1 → nilai salah (0).
                if matches!(inner_expr, IrExpr::MethodCall { .. }) {
                    if let Some(ew) = self.array_method_result_elem_width(&inner_expr, signals) {
                        if ew > 0 {
                            if let Ok(idx) = const_eval_params(index, &self.param_vals) {
                                let lsb = (idx.max(0) as usize).saturating_mul(ew);
                                let msb = lsb + ew - 1;
                                return Ok(IrExpr::ExprRangeSelect(Box::new(inner_expr), msb, lsb));
                            }
                            let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                            let base_expr = IrExpr::BinaryOp(
                                BinaryIrOp::Mul,
                                Box::new(index_expr),
                                Box::new(IrExpr::Const(LogicVec::from_u64(ew as u64, 32))),
                            );
                            return Ok(IrExpr::ExprPartSelect(
                                Box::new(inner_expr),
                                Box::new(base_expr),
                                Box::new(IrExpr::Const(LogicVec::from_u64(ew as u64, 32))),
                            ));
                        }
                    }
                }
                if let IrExpr::Signal(sid, _) = &inner_expr {
                    let sig = &signals[*sid];
                    // String `s[i]` memilih BYTE ke-i (karakter, LRM 1800
                    // §6.16.2) — bukan bit tunggal. Storage flat byte-per-byte
                    // (`string_to_logicvec`), jadi offset = i*8, lebar 8.
                    // Sebelumnya BitSelect 1-bit → bit LSB char (selalu 0/1
                    // ngawur; probe `s[0]`="h" → 0, harusnya 104).
                    if sig.is_string {
                        if let Ok(idx) = const_eval_params(index, &self.param_vals) {
                            let idx = idx.max(0) as usize;
                            let lsb = idx.saturating_mul(8);
                            return Ok(IrExpr::RangeSelect(*sid, lsb + 7, lsb));
                        }
                        let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                        let base_expr = IrExpr::BinaryOp(
                            BinaryIrOp::Mul,
                            Box::new(index_expr),
                            Box::new(IrExpr::Const(LogicVec::from_u64(8, 32))),
                        );
                        return Ok(IrExpr::ExprPartSelect(
                            Box::new(IrExpr::Signal(*sid, sig.width)),
                            Box::new(base_expr),
                            Box::new(IrExpr::Const(LogicVec::from_u64(8, 32))),
                        ));
                    }
                    // Multi-dim packed array: `mem[i]` memilih ELEMEN (sub-array),
                    // bukan bit tunggal — `logic [3:0][7:0] mem; mem[2]` = 8 bit
                    // (bit 23:16), bukan bit 2. Jalur tulis (elaborate_lvalue)
                    // sudah benar; jalur baca dulu BitSelect 1-bit → `mem[k]`
                    // jadi 0/1 (probe t05b: flat benar tapi mem[2]=0).
                    // Lebar elemen = width / packed_dims[0] (dim terluar).
                    if sig.packed_dims.len() > 1 {
                        let elem_w =
                            sub_elem_width_from_packed(signals, *sid, sig.width).unwrap_or(1);
                        if elem_w > 1 {
                            if let Ok(idx) = const_eval_params(index, &self.param_vals) {
                                let lsb = (idx.max(0) as usize).saturating_mul(elem_w);
                                let msb = lsb.saturating_add(elem_w.saturating_sub(1));
                                Ok(IrExpr::RangeSelect(*sid, msb, lsb))
                            } else {
                                let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                                let base_expr = IrExpr::BinaryOp(
                                    BinaryIrOp::Mul,
                                    Box::new(index_expr),
                                    Box::new(IrExpr::Const(LogicVec::from_u64(elem_w as u64, 32))),
                                );
                                Ok(IrExpr::ExprPartSelect(
                                    Box::new(IrExpr::Signal(*sid, sig.width)),
                                    Box::new(base_expr),
                                    Box::new(IrExpr::Const(LogicVec::from_u64(elem_w as u64, 32))),
                                ))
                            }
                        } else if let Ok(idx) = const_eval_params(index, &self.param_vals) {
                            Ok(IrExpr::BitSelect(*sid, idx.max(0) as usize))
                        } else {
                            let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                            Ok(IrExpr::ExprPartSelect(
                                Box::new(IrExpr::Signal(*sid, sig.width)),
                                Box::new(index_expr),
                                Box::new(IrExpr::Const(LogicVec::from_u64(1, 32))),
                            ))
                        }
                    } else if sig.array_depth > 1
                        || sig.is_dynamic
                        || sig.is_queue
                        || sig.is_associative
                    {
                        // `$` = indeks elemen TERAKHIR (LRM 1800 §7.5) —
                        // `size-1` runtime via MethodCall (engine hitung dari
                        // lebar aktual). Sebelumnya `$` jadi SysFunc tak
                        // dikenal → 0 → elemen PERTAMA (bug vs iverilog).
                        let index_expr =
                            if Self::is_dollar_index(index) && (sig.is_dynamic || sig.is_queue) {
                                Self::dollar_last_index(*sid, sig.width)
                            } else {
                                self.elaborate_expr(index, signal_map, signals)?
                            };
                        // F39: multi-dim unpacked — index pertama memilih ROW
                        // (sub-array): lebar = elem_width × Π dims[1..].
                        // ArrayIndex engine: start = idx × elem_width → row
                        // terbaca utuh (bit offset i × row_w).
                        let ew = if sig.array_dims.len() > 1 {
                            sig.array_dims[1..]
                                .iter()
                                .product::<usize>()
                                .saturating_mul(sig.elem_width)
                        } else {
                            sig.elem_width
                        };
                        Ok(IrExpr::ArrayIndex {
                            sig_id: *sid,
                            index: Box::new(index_expr),
                            elem_width: ew,
                        })
                    } else if let Ok(idx) = const_eval_params(index, &self.param_vals) {
                        // Indeks deklarasi → posisi bit fisik (rentang menaik
                        // `[0:3]` / lsb != 0 `[7:4]`). Indeks negatif dikonversi
                        // ke usize besar → helper mengembalikan posisi di luar
                        // lebar → engine mengembalikan X.
                        let pos = index_to_bitpos(idx as usize, sig.msb, sig.lsb);
                        Ok(IrExpr::BitSelect(*sid, pos))
                    } else {
                        // Index DINAMIS pada sinyal flat → bit-select runtime,
                        // BUKAN ArrayIndex (elem_width sinyal flat = lebar
                        // penuh → ArrayIndex membaca selebar sinyal per index).
                        // Indeks deklarasi → posisi bit fisik (rentang menaik
                        // `[0:3]` / lsb != 0 `[7:4]`).
                        let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                        let base_expr = decl_index_to_pos_expr(index_expr, sig.msb, sig.lsb);
                        Ok(IrExpr::ExprPartSelect(
                            Box::new(IrExpr::Signal(*sid, sig.width)),
                            Box::new(base_expr),
                            Box::new(IrExpr::Const(LogicVec::from_u64(1, 32))),
                        ))
                    }
                } else if let IrExpr::RangeSelect(sid, outer_msb, outer_lsb) = &inner_expr {
                    // Bit-select bertingkat pada chunk packed multi-dimensi:
                    // `state[0]` → RangeSelect(319:0) (320-bit), lalu `[0]`
                    // memilih ELEMEN (64-bit), bukan bit tunggal. Hitung lebar
                    // sub-elemen dari packed_dims.
                    let chunk_w = outer_msb.abs_diff(*outer_lsb) + 1;
                    let elem_w = sub_elem_width_from_packed(signals, *sid, chunk_w);
                    if let Some(elem_w) = elem_w {
                        if let Ok(idx) = const_eval_params(index, &self.param_vals) {
                            let base = (*outer_msb).min(*outer_lsb);
                            let lsb =
                                base.saturating_add((idx.max(0) as usize).saturating_mul(elem_w));
                            let msb = lsb.saturating_add(elem_w.saturating_sub(1));
                            Ok(IrExpr::RangeSelect(*sid, msb, lsb))
                        } else {
                            let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                            let base_expr = IrExpr::BinaryOp(
                                BinaryIrOp::Mul,
                                Box::new(index_expr),
                                Box::new(IrExpr::Const(LogicVec::from_u64(elem_w as u64, 32))),
                            );
                            Ok(IrExpr::ExprPartSelect(
                                Box::new(IrExpr::RangeSelect(*sid, *outer_msb, *outer_lsb)),
                                Box::new(base_expr),
                                Box::new(IrExpr::Const(LogicVec::from_u64(elem_w as u64, 32))),
                            ))
                        }
                    } else if let Ok(idx) = const_eval_params(index, &self.param_vals) {
                        Ok(IrExpr::ExprBitSelect(Box::new(inner_expr), idx as usize))
                    } else {
                        let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                        Ok(IrExpr::ExprPartSelect(
                            Box::new(inner_expr),
                            Box::new(index_expr),
                            Box::new(IrExpr::Const(LogicVec::from_u64(1, 32))),
                        ))
                    }
                } else if let IrExpr::ArrayIndex {
                    sig_id,
                    index: inner_idx,
                    elem_width: inner_ew,
                } = &inner_expr
                {
                    // F39: index berantai pada array unpacked multi-dimensi
                    // `mat[i][j]` — fold ke SATU ArrayIndex dengan index
                    // gabungan (unit elemen relatif thd elem_width baru).
                    // inner membaca row selebar inner_ew = ew × Π dims[c..];
                    // index saat ini mengkonsumsi dims[c]:
                    //   combined_index = inner_idx × dims[c] + current
                    //   new_ew         = inner_ew / dims[c]
                    // Engine ArrayIndex: start = idx × ew → bit offset
                    // (i×row_w + j×elem_w) benar.
                    let mut folded: Option<(SignalId, IrExpr, usize)> = None;
                    if let Some(sig) = signals.get(*sig_id) {
                        let dims = &sig.array_dims;
                        let ew = sig.elem_width;
                        if dims.len() > 1 && *inner_ew > ew && ew > 0 {
                            let remaining = *inner_ew / ew;
                            let mut c = dims.len();
                            let mut prod = 1usize;
                            while c > 0 {
                                c -= 1;
                                prod *= dims[c];
                                if prod == remaining {
                                    break;
                                }
                            }
                            if prod == remaining && c < dims.len() {
                                let new_ew = *inner_ew / dims[c];
                                let idx_expr = self.elaborate_expr(index, signal_map, signals)?;
                                let combined = IrExpr::BinaryOp(
                                    BinaryIrOp::Add,
                                    Box::new(IrExpr::BinaryOp(
                                        BinaryIrOp::Mul,
                                        Box::new((**inner_idx).clone()),
                                        Box::new(IrExpr::Const(LogicVec::from_u64(
                                            dims[c] as u64,
                                            32,
                                        ))),
                                    )),
                                    Box::new(idx_expr),
                                );
                                folded = Some((*sig_id, combined, new_ew));
                            }
                        }
                    }
                    match folded {
                        Some((sid2, combined, new_ew)) => Ok(IrExpr::ArrayIndex {
                            sig_id: sid2,
                            index: Box::new(combined),
                            elem_width: new_ew,
                        }),
                        None => {
                            // Bukan fold valid (`mat[i][j]` dgn semua dim habis
                            // = bit-select; bukan multi-dim) — perilaku lama.
                            if let Ok(idx) = const_eval_params(index, &self.param_vals) {
                                Ok(IrExpr::ExprBitSelect(
                                    Box::new(inner_expr.clone()),
                                    idx as usize,
                                ))
                            } else {
                                let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                                Ok(IrExpr::ExprPartSelect(
                                    Box::new(inner_expr.clone()),
                                    Box::new(index_expr),
                                    Box::new(IrExpr::Const(LogicVec::from_u64(1, 32))),
                                ))
                            }
                        }
                    }
                } else if let Ok(idx) = const_eval_params(index, &self.param_vals) {
                    Ok(IrExpr::ExprBitSelect(Box::new(inner_expr), idx as usize))
                } else {
                    // Index dinamis pada ekspresi non-signal (mis. hasil
                    // `c[idx_x][idx_z]` dengan `idx_z` variabel lokal). Simulator
                    // mengevaluasi `ExprPartSelect` dengan base dinamis, jadi
                    // bit-select dinamis cukup diterjemahkan ke part-select
                    // lebar 1 dengan base = index.
                    let index_expr = self.elaborate_expr(index, signal_map, signals)?;
                    Ok(IrExpr::ExprPartSelect(
                        Box::new(inner_expr),
                        Box::new(index_expr),
                        Box::new(IrExpr::Const(LogicVec::from_u64(1, 32))),
                    ))
                }
            }
            Expr::Concat(exprs) => {
                if let Some(folded) = self.try_fold_const(expr, signal_map)? {
                    return Ok(folded);
                }
                let parts: Result<Vec<IrExpr>, SimError> = exprs
                    .iter()
                    .map(|e| self.elaborate_expr(e, signal_map, signals))
                    .collect();
                Ok(IrExpr::Concat(parts?))
            }
            Expr::Replicate { count, expr: inner } => {
                if let Some(folded) = self.try_fold_const(expr, signal_map)? {
                    return Ok(folded);
                }
                let c = const_eval_params(count, &self.param_vals).map_err(|e| {
                    let (l, c) = expr_location(count);
                    self.elab_diag_at(
                        DiagCode::SimulationError,
                        format!("cannot evaluate replication count: {}", e),
                        l,
                        c,
                    )
                })? as usize;
                let inner_expr = self.elaborate_expr(inner, signal_map, signals)?;
                Ok(IrExpr::Replicate(c, Box::new(inner_expr)))
            }
            Expr::TernaryOp {
                cond,
                true_expr,
                false_expr,
            } => {
                if let Some(folded) = self.try_fold_const(expr, signal_map)? {
                    return Ok(folded);
                }
                let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                let ir_true = self.elaborate_expr(true_expr, signal_map, signals)?;
                let ir_false = self.elaborate_expr(false_expr, signal_map, signals)?;
                Ok(IrExpr::Cond(
                    Box::new(ir_cond),
                    Box::new(ir_true),
                    Box::new(ir_false),
                ))
            }
            Expr::PartSelect {
                expr: inner,
                base,
                width,
            } => {
                let inner_expr = self.elaborate_expr(inner, signal_map, signals)?;
                if let IrExpr::Signal(sid, _) = &inner_expr {
                    if let (Ok(base_c), Ok(width_c)) = (
                        const_eval_params(base, &self.param_vals),
                        const_eval_params(width, &self.param_vals),
                    ) {
                        let base = base_c as usize;
                        let width = width_c as usize;
                        let sig = &signals[*sid];
                        if width > 0 {
                            // `sig[base +: width]` memilih indeks base..base+width-1
                            // (bentuk `-:` sudah di-rewrite parser ke `+:`).
                            // MSB hasil = indeks yang muncul PERTAMA dalam urutan
                            // deklarasi: menurun (`[msb:lsb]`) → base+width-1,
                            // menaik (`msb<lsb`) → base. RangeSelect memakai
                            // POSISI bit fisik → konversi indeks (lsb != 0 /
                            // rentang menaik). Evaluator RangeSelect menerapkan
                            // §11.5.1: bit OOB → X, bit dalam batas → nilai asli.
                            // (Dulu indeks dipakai langsung sebagai posisi →
                            // `[7:4]` OOB/X, ditemukan probe fuzz diferensial.)
                            let hi_idx = base.checked_add(width - 1).unwrap_or(base);
                            let (msb_idx, lsb_idx) = if sig.msb >= sig.lsb {
                                (hi_idx, base)
                            } else {
                                (base, hi_idx)
                            };
                            let pos_msb = index_to_bitpos(msb_idx, sig.msb, sig.lsb);
                            let pos_lsb = index_to_bitpos(lsb_idx, sig.msb, sig.lsb);
                            Ok(IrExpr::RangeSelect(*sid, pos_msb, pos_lsb))
                        } else {
                            // width 0 (degenerate) → select 1-bit pada posisi base.
                            let pos = index_to_bitpos(base, sig.msb, sig.lsb);
                            Ok(IrExpr::RangeSelect(*sid, pos, pos))
                        }
                    } else {
                        let base_expr = self.elaborate_expr(base, signal_map, signals)?;
                        let width_expr = self.elaborate_expr(width, signal_map, signals)?;
                        Ok(IrExpr::ExprPartSelect(
                            Box::new(inner_expr),
                            Box::new(base_expr),
                            Box::new(width_expr),
                        ))
                    }
                } else if let (Ok(base_c), Ok(width_c)) = (
                    const_eval_params(base, &self.param_vals),
                    const_eval_params(width, &self.param_vals),
                ) {
                    let base = base_c as usize;
                    let width = width_c as usize;
                    if width > 0 {
                        // Anti-wrap seperti cabang signal di atas.
                        match base.checked_add(width - 1) {
                            Some(msb) => {
                                Ok(IrExpr::ExprRangeSelect(Box::new(inner_expr), msb, base))
                            }
                            None => Ok(IrExpr::ExprPartSelect(
                                Box::new(inner_expr),
                                Box::new(IrExpr::Const(LogicVec::from_u64(base_c as u64, 64))),
                                Box::new(IrExpr::Const(LogicVec::from_u64(width_c as u64, 32))),
                            )),
                        }
                    } else {
                        Ok(IrExpr::ExprRangeSelect(Box::new(inner_expr), base, base))
                    }
                } else {
                    let base_expr = self.elaborate_expr(base, signal_map, signals)?;
                    let width_expr = self.elaborate_expr(width, signal_map, signals)?;
                    Ok(IrExpr::ExprPartSelect(
                        Box::new(inner_expr),
                        Box::new(base_expr),
                        Box::new(width_expr),
                    ))
                }
            }
            Expr::Paren(inner) => self.elaborate_expr(inner, signal_map, signals),
            // `i++`/`++i` dalam ekspresi: baca nilai sekarang, tulis balik
            // ±1 ke lvalue yang sama saat runtime (LRM 1800 §11.4.1).
            Expr::IncDec {
                expr: inner,
                inc,
                pre,
            } => {
                let read = self.elaborate_expr(inner, signal_map, signals)?;
                let lv = self.elaborate_lvalue(inner, signal_map, signals)?;
                Ok(IrExpr::IncDec {
                    read: Box::new(read),
                    lv: Box::new(lv),
                    inc: *inc,
                    pre: *pre,
                })
            }
            Expr::FuncCall {
                name,
                args,
                line,
                col,
                ..
            } if name.starts_with("$") => {
                self.elaborate_sys_func_call(name, args, line, col, signal_map, signals)
            }
            _ => self.elaborate_expr_tail(expr, signal_map, signals),
        }
    }

    //     Arm ekor `elaborate_expr` (FuncCall non-sistem, String, MethodCall,
    //     MemberAccess, Inside, dst.). Dipisah dari `elaborate_expr` supaya
    //     binggkai stack tiap fungsi tetap kecil: bingkai versi monolitik
    //     ~163 KB pada build debug membuat rekursi ekspresi bersarang
    //     melebihi stack thread 2 MB (stack overflow, metamorphic fuzz).
    //     Ikat blok `with` randomize ke receiver object (scope class LRM 1800 §18.7).
    //
    //     `p.randomize() with { addr == 8'hAA }` — `addr` field class, bukan
    //     signal scope enclosing. Tanpa pengikatan, elaborate_expr gagal E2001
    //     "signal not found" (temuan verify tb_22_class). Konservatif: hanya
    //     Ident yang TAK ter-resolve di scope enclosing (signal/param/package/
    //     let) TAPI ada di field class receiver yang di-rewrite jadi
    //     `MemberAccess{obj, field}` (runtime sudah sanggup: engine eval
    //     MemberAccess di object handle). Kasus yang jalan hari ini tak berubah.
    //     Batas slice: receiver harus Ident signal ber-class (bukan `this`/chain)
    //     — di luar itu with dielaborasi seperti dulu (bisa tetap E2001, bukan
    //     regresi). `extends` di-traverse (sejajar runtime); typedef-alias
    //     class_name yang miss tetap fallback lama.
}
