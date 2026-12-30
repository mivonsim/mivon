use super::stmt::*;
use super::Elaborator;
use super::*;

// Elaborasi statement (assign, always, initial, block, dll).

impl Elaborator {
    /// Periksa ketidakcocokan signedness antara LHS signal (signed) dan RHS
    /// expression (unsigned/non-signed) saat elaborasi. Emits
    /// `SignedMismatchWarning` bila RHS dapat ditentukan waktu kompilasi.
    fn check_signed_mismatch(
        &self,
        lhs_signal_id: Option<SignalId>,
        rhs: &IrExpr,
        signals: &[SignalInfo],
        line: usize,
        col: usize,
    ) {
        let Some(sid) = lhs_signal_id else { return };
        let Some(lhs_sig) = signals.get(sid) else {
            return;
        };
        let is_rhs_signed = matches!(rhs, IrExpr::Signed(_));
        if lhs_sig.is_signed && !is_rhs_signed {
            // LHS signed but RHS not a signed expression → implicit sign
            // extension/truncation may produce unexpected results. Only warn
            // when RHS is determinable at compile time (a Const or FillLit;
            // note `-1` parses as UnaryOp(Minus, Const), not Signed, so it is
            // intentionally NOT warned here). Variable RHS can't be judged
            // statically.
            let rhs_compile_time_determinable =
                matches!(rhs, IrExpr::Const(_) | IrExpr::FillLit(_));
            if rhs_compile_time_determinable {
                self.elab_warn_at(
                    DiagCode::SignedMismatchWarning,
                    format!(
                        "signedness mismatch in assignment to '{}' (signed LHS assigned from unsigned RHS)",
                        lhs_sig.name
                    ),
                    line,
                    col,
                );
            }
        }
    }

    /// Terapkan lebar konteks LHS ke RHS assignment (LRM §11.8.1):
    /// whole-RHS konstanta di-fold langsung pada lebar LHS; sisanya dapat
    /// propagasi konteks untuk operand context-determined.
    fn apply_lhs_context_width(
        &self,
        ir_lhs: &IrLValue,
        rhs_ast: &Expr,
        ir_rhs: &mut IrExpr,
        _signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) {
        let lhs_w = match ir_lhs {
            IrLValue::RangeSelect(_, hi, lo) => hi.saturating_sub(*lo).saturating_add(1),
            _ => lvalue_signal_id(ir_lhs)
                .and_then(|sid| signals.get(sid))
                .map(|s| s.width)
                .unwrap_or(0),
        };
        if lhs_w == 0 {
            return;
        }
        // Jangan fold RHS yang mereferensikan param SIGNED: try_fold_const_at_width
        // → const_eval memperlakukan Ident sbg unsigned, sehingga `lt = (N < 0)`
        // (N=localparam int -2) salah ter-fold jadi 0 (probe test_edge_signed_param_negative).
        if super::sign::expr_refs_signed_param(rhs_ast, &self.param_is_signed) {
            propagate_context_width(ir_rhs, lhs_w, signals);
            return;
        }
        if let Some(c) = try_fold_const_at_width(rhs_ast, &self.param_vals, lhs_w) {
            *ir_rhs = c;
        } else {
            propagate_context_width(ir_rhs, lhs_w, signals);
        }
    }

    /// Check width mismatch between LHS signal and RHS expression at elaboration.
    /// Lebar LHS dihitung dari bentuk `IrLValue` aktual (bukan width penuh
    /// signal) — mis. `RangeSelect(sid, msb, lsb)` lebarnya `msb-lsb+1`,
    /// `BitSelect` = 1. Tanpa ini `result[0][0][W-1:0] = ...` (64-bit)
    /// memicu false-positive "lhs=1600" karena memakai width signal penuh.
    fn check_width_mismatch(
        &self,
        lhs: &IrLValue,
        rhs: &IrExpr,
        signals: &[SignalInfo],
        line: usize,
        col: usize,
    ) {
        // Fill literal (`'0`, `'1`, `'x`, `'z`) menyesuaikan lebar konteks
        // LHS (dipanjangkan ke lebar target saat assign) — selalu kompatibel
        // dengan lebar apa pun, jadi jangan pernah warning.
        if matches!(rhs, IrExpr::FillLit(_)) {
            return;
        }
        let Some(sid) = lvalue_signal_id(lhs) else {
            return;
        };
        let Some(lhs_sig) = signals.get(sid) else {
            return;
        };
        // Signal sintetis dari inlining function (temp `__func_*`) atau tanpa
        // lokasi source (line==0): lebar temp best-effort dan runtime selalu
        // menyesuaikan lebar LHS saat assign — warning di sini false-positive.
        if line == 0 || lhs_sig.name.as_str().starts_with("__func_") {
            return;
        }
        let lhs_w = match lhs {
            IrLValue::RangeSelect(_, msb, lsb) => msb.saturating_sub(*lsb).saturating_add(1),
            IrLValue::BitSelect(_, _) => 1,
            IrLValue::ArrayIndex { elem_width, .. } => *elem_width,
            IrLValue::ArrayBitSelect { elem_width, .. } => *elem_width,
            // `mem[i][msb:lsb]` / `rf[i][0+:W]`: lebar seleksi = msb-lsb+1
            // (bukan elemen penuh) — `.max(elem_width)` memicu false-positive
            // mis. `rf[i][0+:ExtWLEN/2]` (lhs dihitung 312, harusnya 156).
            IrLValue::ArrayRangeSelect { msb, lsb, .. } => {
                msb.saturating_sub(*lsb).saturating_add(1)
            }
            _ => lhs_sig.width,
        };
        let rhs_w = expr_approx_width(rhs, signals);
        if lhs_w != rhs_w && rhs_w > 0 {
            // Jangan warning bila RHS konstanta yang nilainya muat di lebar
            // LHS (mis. `result = COEFFS[2]` di mana COEFFS[2] = 3 dalam
            // reg [7:0]; atau `reg signed [7:0] a; a = -1;` — `-1` berlebar
            // 32 sebagai ekspresi tapi nilainya muat). Nilai diekstrak dari
            // Const langsung maupun ekspresi konstanta sederhana
            // (`-1` = UnaryOp(Minus, Const), `-x*2+1`, dsb.) — konstanta
            // negatif hasil fold ROUND 36 dibungkus Signed.
            if let Some(v) = Self::ir_const_value(rhs) {
                let fits = if lhs_sig.is_signed && lhs_w > 0 && lhs_w < 64 {
                    let min = -(1i64 << (lhs_w - 1));
                    let max = (1i64 << (lhs_w - 1)) - 1;
                    v >= min && v <= max
                } else if lhs_w < 64 {
                    v >= 0 && (v as u64) < (1u64 << lhs_w)
                } else {
                    true
                };
                if fits {
                    return;
                }
            }
            self.elab_warn_at(
                DiagCode::WidthMismatchWarning,
                format!(
                    "width mismatch in assignment to '{}' (lhs={}, rhs={})",
                    lhs_sig.name, lhs_w, rhs_w
                ),
                line,
                col,
            );
        }
    }

    /// Ekstrak nilai konstanta dari IrExpr sederhana: `Const`/`Signed(Const)`
    /// langsung, atau operasi unary/binary aritmetika di atas konstanta
    /// (`-1`, `~5`, `(2*3-1)`, …). `None` bila ada sinyal/X/Z/op tak didukung.
    fn ir_const_value(e: &IrExpr) -> Option<i64> {
        match e {
            IrExpr::Const(lv) if lv.width <= 64 => {
                let has_xz = lv.bits.iter().any(|b| {
                    matches!(
                        b,
                        mivon_core::logic::LogicVal::X | mivon_core::logic::LogicVal::Z
                    )
                });
                if has_xz {
                    None
                } else {
                    Some(lv.to_i64())
                }
            }
            // Konstanta negatif hasil fold ROUND 36 dibungkus Signed.
            IrExpr::Signed(inner) => Self::ir_const_value(inner),
            IrExpr::UnaryOp(op, inner) => match op {
                UnaryIrOp::Minus => Self::ir_const_value(inner)?.checked_neg(),
                UnaryIrOp::BitNot => {
                    let v = Self::ir_const_value(inner)?;
                    Some(!v)
                }
                UnaryIrOp::Plus => Self::ir_const_value(inner),
                _ => None,
            },
            IrExpr::BinaryOp(op, a, b) => {
                let (l, r) = (Self::ir_const_value(a)?, Self::ir_const_value(b)?);
                match op {
                    BinaryIrOp::Add => l.checked_add(r),
                    BinaryIrOp::Sub => l.checked_sub(r),
                    BinaryIrOp::Mul => l.checked_mul(r),
                    BinaryIrOp::Div if r != 0 => l.checked_div(r),
                    BinaryIrOp::Mod if r != 0 => l.checked_rem(r),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(crate) fn elaborate_stmt_block(
        &self,
        stmts: &[Stmt],
        signal_map: &HashMap<Symbol, SignalId>,
        _known_modules: &[Symbol],
        signals: &[SignalInfo],
    ) -> Result<Vec<IrStmt>, SimError> {
        let mut ir_stmts = Vec::new();
        for stmt in stmts {
            ir_stmts.push(self.elaborate_stmt(stmt, signal_map, _known_modules, signals)?);
        }
        Ok(ir_stmts)
    }

    /// Elaborasi case dengan CaseType tertentu tanpa const-fold (struktur
    /// dipertahankan). Dipakai qualifier unique/unique0/priority (LANG-16/17).
    #[allow(clippy::too_many_arguments)]
    fn elaborate_case_raw(
        &self,
        expr: &Expr,
        items: &[mivon_ast::CaseItem],
        default: &Option<Box<Stmt>>,
        case_type: CaseType,
        signal_map: &HashMap<Symbol, SignalId>,
        known_modules: &[Symbol],
        signals: &[SignalInfo],
    ) -> Result<IrStmt, SimError> {
        let mut ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
        let mut ir_items = Vec::new();
        for item in items {
            let mut labels = Vec::new();
            for label in &item.labels {
                labels.push(self.elaborate_expr(label, signal_map, signals)?);
            }
            let body = match &*item.stmt {
                Stmt::Block { stmts } => {
                    self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?
                }
                other => self.elaborate_stmt_block(
                    std::slice::from_ref(other),
                    signal_map,
                    known_modules,
                    signals,
                )?,
            };
            ir_items.push(IrCaseItem { labels, body });
        }
        let ir_default = match default {
            Some(d) => vec![self.elaborate_stmt(d, signal_map, known_modules, signals)?],
            None => vec![],
        };
        apply_case_context_width(&mut ir_expr, &mut ir_items, signals);
        Ok(IrStmt::Case {
            case_type,
            expr: ir_expr,
            items: ir_items,
            default: ir_default,
        })
    }

    /// SIM-29: wrapper `elaborate_stmt` — memanggil inner lalu mencatat baris
    /// statement ke `stmt_lines` (key `format!("{}.{:?}", proc, discriminant)`
    /// SAMA dengan `record_line_hit` di engine). Line diekstrak dari AST via
    /// `stmt_source_line` (expr_location); statement tanpa line (0) tidak
    /// dicatat sehingga tidak ikut ter-exclude.
    fn elaborate_stmt(
        &self,
        stmt: &Stmt,
        signal_map: &HashMap<Symbol, SignalId>,
        known_modules: &[Symbol],
        signals: &[SignalInfo],
    ) -> Result<IrStmt, SimError> {
        let ir = self.elaborate_stmt_inner(stmt, signal_map, known_modules, signals)?;
        if let Some(proc) = self.current_proc_name.borrow().as_ref() {
            let line = stmt_source_line(stmt);
            if line > 0 {
                let key = Symbol::intern(&format!("{}.{:?}", proc, std::mem::discriminant(&ir)));
                self.stmt_lines.borrow_mut().entry(key).or_insert(line);
            }
        }
        Ok(ir)
    }

    /// Konst-eval intra-assignment delay (`= #(d) rhs`, `<= #d rhs`) menjadi
    /// `Option<u64>`. Gagal konst-eval → warning + fallback 1 (sama dengan
    /// `Stmt::Delay`): engine hanya mendukung delay konstan.
    fn elab_intra_assign_delay(&self, delay: &Option<mivon_ast::types::Delay>) -> Option<u64> {
        let d = delay.as_ref()?;
        let expr = d.rise.as_ref().or(d.fall.as_ref()).or(d.turnoff.as_ref())?;
        match const_eval_with_params(expr, &self.param_vals) {
            Ok(v) => Some(v.max(0) as u64),
            Err(e) => {
                let (l, c) = crate::util::generate::expr_location(expr);
                self.elab_warn_at(
                    DiagCode::SimulationError,
                    format!("non-constant intra-assignment delay evaluated as 1: {}", e),
                    l,
                    c,
                );
                Some(1)
            }
        }
    }

    fn elaborate_stmt_inner(
        &self,
        stmt: &Stmt,
        signal_map: &HashMap<Symbol, SignalId>,
        known_modules: &[Symbol],
        signals: &[SignalInfo],
    ) -> Result<IrStmt, SimError> {
        // ── Instrumentasi DBG_STMT (profiling, non-persistent): hitung total
        // statement node + waktu per konstruk. Dipakai untuk menemukan
        // bottleneck statement elaboration (bukan bagian dari build). ──
        let dbg_stmt = std::env::var("DBG_STMT").is_ok();
        let stmt_t0 = if dbg_stmt {
            Some(std::time::Instant::now())
        } else {
            None
        };
        let stmt_kind = stmt_kind_name(stmt);
        let out = match stmt {
            Stmt::Block { stmts } => {
                let body = self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?;
                Ok(IrStmt::Block { stmts: body })
            }
            Stmt::BlockingAssign { lhs, rhs, delay } => {
                let ir_lhs = self.elaborate_lvalue(lhs, signal_map, signals)?;
                // Check if LHS is a virtual interface signal
                let is_vif_lhs = match &ir_lhs {
                    IrLValue::Signal(sid, _) => signals
                        .get(*sid)
                        .map(|s| s.iface_type.is_some())
                        .unwrap_or(false),
                    // LANG-44: field class bertipe virtual interface -
                    // RHS berupa NAMA INSTANCE interface (bukan signal), jadi
                    // harus jadi VifBinding. Tanpa ini elaborasi gagal dan
                    // seluruh blok initial dibuang tanpa diagnostik.
                    IrLValue::ObjectField { .. } => matches!(
                        rhs,
                        Expr::Ident { name, .. }
                            if !signal_map.contains_key(name)
                                && self.is_interface_instance(name.as_str())
                    ),
                    _ => false,
                };
                let mut ir_rhs = if is_vif_lhs {
                    // For vif binding, RHS might be an instance name (not a signal)
                    match rhs {
                        Expr::Ident { name, .. } if !signal_map.contains_key(name) => {
                            // Vif binding: store instance name for runtime resolution
                            IrExpr::VifBinding {
                                instance_name: *name,
                            }
                        }
                        _ => self.elaborate_expr(rhs, signal_map, signals)?,
                    }
                } else {
                    self.elaborate_expr(rhs, signal_map, signals)?
                };
                // Struct assignment pattern `p = '{hi: 4'hA, lo: 4'h5}` —
                // layout struct hanya diketahui di level statement (LHS),
                // sedangkan arm `Expr::StructLit` di `elaborate_expr` tak bisa
                // me-resolve tipe (jadi FillLit 0 = silent wrong).
                // `matches!(StructLit)` tetap men-skip const-fold utk pola
                // struct yang tak bisa di-pack (LHS non-signal); `pattern_used`
                // menandai jalur pack queue/array (Concat/StructLit) juga.
                let mut pattern_used = matches!(rhs, Expr::StructLit { .. });
                if let Some(ir_pattern) =
                    self.elaborate_struct_pattern(&ir_lhs, rhs, signal_map, signals)?
                {
                    ir_rhs = ir_pattern;
                    pattern_used = true;
                }
                // Konversi implisit real→integer saat assignment (LRM 1800
                // §6.24.3: nilai real dibulatkan ke integer terdekat ketika
                // disimpan ke variabel integer). PRA-FIX hanya resize bit →
                // `integer k = 7.9` menjadi bit-pattern f64 (2576980378).
                if let Some(sid) = lvalue_signal_id(&ir_lhs) {
                    let lhs_is_real = signals.get(sid).map(|s| s.is_real).unwrap_or(false);
                    if !lhs_is_real && ir_expr_is_real_ty(&ir_rhs, signals) {
                        ir_rhs = IrExpr::SysFunc {
                            name: Symbol::intern("$rtoi"),
                            args: vec![ir_rhs],
                            line: 0,
                            col: 0,
                        };
                    }
                }
                // `apply_lhs_context_width` (lihat arm NonBlockingAssign):
                // pola struct tak boleh dilewatkan const-fold `Expr::StructLit`
                // (tak tahu layout → 0), lebar pola sudah pas.
                // Fill in class name for new() calls from LHS signal info
                if let IrExpr::NewCall {
                    ref mut class_name, ..
                } = ir_rhs
                {
                    if class_name.is_empty() {
                        if let IrLValue::Signal(sid, _) = ir_lhs {
                            if let Some(sig) = signals.get(sid) {
                                if let Some(cn) = &sig.class_name {
                                    *class_name = *cn;
                                }
                            }
                        }
                    }
                }
                let lhs_sid = lvalue_signal_id(&ir_lhs);
                // Propagasi lebar konteks LHS → operand context-determined
                // RHS (LRM §11.8.1) sebelum evaluasi runtime.
                let _at = std::time::Instant::now();
                let _at = std::time::Instant::now();
                if !pattern_used {
                    self.apply_lhs_context_width(&ir_lhs, rhs, &mut ir_rhs, signal_map, signals);
                }
                self.dbg_apply_us
                    .set(self.dbg_apply_us.get() + _at.elapsed().as_micros() as u64);
                self.dbg_apply_n.set(self.dbg_apply_n.get() + 1);
                self.dbg_apply_us
                    .set(self.dbg_apply_us.get() + _at.elapsed().as_micros() as u64);
                self.dbg_apply_n.set(self.dbg_apply_n.get() + 1);
                let (lhs_line, lhs_col) = expr_location(lhs);
                self.check_width_mismatch(&ir_lhs, &ir_rhs, signals, lhs_line, lhs_col);
                self.check_signed_mismatch(lhs_sid, &ir_rhs, signals, lhs_line, lhs_col);
                // FIX: Unpacked array literal init — `arr = '{e0, e1, ...}`.
                // Concat membangun value MSB-first `{e0, e1, e2, e3}` tapi
                // unpacked array storage punya element 0 di bit terendah.
                // Decompose di AST level sebelum ir_rhs di-fold jadi Const:
                //   arr[0] = e0; arr[1] = e1; arr[2] = e2; arr[3] = e3;
                if let IrLValue::Signal(sid, _) = &ir_lhs {
                    if let Some(sig) = signals.get(*sid) {
                        if sig.array_depth > 1 {
                            // Check if RHS is AST-level Concat (array literal '{...}')
                            if let Expr::Concat(elems) = rhs {
                                if elems.len() == sig.array_depth {
                                    let mut stmts: Vec<IrStmt> = Vec::new();
                                    for (i, elem) in elems.iter().enumerate() {
                                        let ir_elem =
                                            self.elaborate_expr(elem, signal_map, signals)?;
                                        let idx_expr =
                                            IrExpr::Const(LogicVec::from_u64(i as u64, 32));
                                        let elem_lvalue = IrLValue::ArrayIndex {
                                            sig_id: *sid,
                                            index: Box::new(idx_expr),
                                            elem_width: sig.elem_width.max(1),
                                        };
                                        stmts.push(IrStmt::BlockingAssign {
                                            lhs: elem_lvalue,
                                            rhs: ir_elem,
                                            delay: None,
                                        });
                                    }
                                    return Ok(IrStmt::Block { stmts });
                                }
                            }
                        }
                    }
                }
                Ok(IrStmt::BlockingAssign {
                    lhs: ir_lhs,
                    rhs: ir_rhs,
                    delay: self.elab_intra_assign_delay(delay),
                })
            }
            Stmt::NonBlockingAssign { lhs, rhs, delay } => {
                let ir_lhs = self.elaborate_lvalue(lhs, signal_map, signals)?;
                let ir_is_vif = match &ir_lhs {
                    IrLValue::Signal(sid, _) => signals
                        .get(*sid)
                        .map(|s| s.iface_type.is_some())
                        .unwrap_or(false),
                    _ => false,
                };
                let mut ir_rhs = if ir_is_vif {
                    match rhs {
                        Expr::Ident { name, .. } if !signal_map.contains_key(name) => {
                            IrExpr::VifBinding {
                                instance_name: *name,
                            }
                        }
                        _ => self.elaborate_expr(rhs, signal_map, signals)?,
                    }
                } else {
                    self.elaborate_expr(rhs, signal_map, signals)?
                };
                // Assignment pattern struct/queue/array — lihat arm BlockingAssign.
                let mut pattern_used = matches!(rhs, Expr::StructLit { .. });
                if let Some(ir_pattern) =
                    self.elaborate_struct_pattern(&ir_lhs, rhs, signal_map, signals)?
                {
                    ir_rhs = ir_pattern;
                    pattern_used = true;
                }
                if let IrExpr::NewCall {
                    ref mut class_name, ..
                } = ir_rhs
                {
                    if class_name.is_empty() {
                        if let IrLValue::Signal(sid, _) = ir_lhs {
                            if let Some(sig) = signals.get(sid) {
                                if let Some(cn) = &sig.class_name {
                                    *class_name = *cn;
                                }
                            }
                        }
                    }
                }
                let lhs_sid = lvalue_signal_id(&ir_lhs);
                // Propagasi lebar konteks LHS (lihat arm BlockingAssign).
                let _at = std::time::Instant::now();
                if !pattern_used {
                    self.apply_lhs_context_width(&ir_lhs, rhs, &mut ir_rhs, signal_map, signals);
                }
                self.dbg_apply_us
                    .set(self.dbg_apply_us.get() + _at.elapsed().as_micros() as u64);
                self.dbg_apply_n.set(self.dbg_apply_n.get() + 1);
                let (lhs_line, lhs_col) = expr_location(lhs);
                self.check_width_mismatch(&ir_lhs, &ir_rhs, signals, lhs_line, lhs_col);
                self.check_signed_mismatch(lhs_sid, &ir_rhs, signals, lhs_line, lhs_col);
                Ok(IrStmt::NonBlockingAssign {
                    lhs: ir_lhs,
                    rhs: ir_rhs,
                    delay: self.elab_intra_assign_delay(delay),
                })
            }
            Stmt::IfElse {
                cond,
                true_branch,
                false_branch,
            } => {
                // Constant-fold condition — if known at compile time, eliminate dead branch.
                // JANGAN fold bila kondisi mereferensikan param SIGNED:
                // const_eval_with_params memperlakukan Ident sbg unsigned
                // sehingga `PD < 0` (PD = localparam int -2) salah ter-fold
                // jadi false; biarkan runtime mengevaluasi dgn IrExpr::Signed
                // (probe p12f/p12g — signedness hilang).
                let can_fold = !super::sign::expr_refs_signed_param(cond, &self.param_is_signed);
                if can_fold {
                    if let Ok(val) = const_eval_with_params(cond, &self.param_vals) {
                        if val != 0 {
                            // Condition is always true — keep only true branch
                            Ok(self.elaborate_stmt(
                                true_branch,
                                signal_map,
                                known_modules,
                                signals,
                            )?)
                        } else {
                            // Condition is always false — keep only false branch
                            match false_branch {
                                Some(fb) => {
                                    self.elaborate_stmt(fb, signal_map, known_modules, signals)
                                }
                                None => Ok(IrStmt::Block { stmts: vec![] }),
                            }
                        }
                    } else {
                        let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                        let true_stmt = vec![self.elaborate_stmt(
                            true_branch,
                            signal_map,
                            known_modules,
                            signals,
                        )?];
                        let false_stmt = match false_branch {
                            Some(fb) => {
                                vec![self.elaborate_stmt(fb, signal_map, known_modules, signals)?]
                            }
                            None => vec![],
                        };
                        Ok(IrStmt::If {
                            cond: ir_cond,
                            true_branch: true_stmt,
                            false_branch: false_stmt,
                        })
                    }
                } else {
                    let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                    let true_stmt = vec![self.elaborate_stmt(
                        true_branch,
                        signal_map,
                        known_modules,
                        signals,
                    )?];
                    let false_stmt = match false_branch {
                        Some(fb) => {
                            vec![self.elaborate_stmt(fb, signal_map, known_modules, signals)?]
                        }
                        None => vec![],
                    };
                    Ok(IrStmt::If {
                        cond: ir_cond,
                        true_branch: true_stmt,
                        false_branch: false_stmt,
                    })
                }
            }
            Stmt::Case {
                expr,
                items,
                default,
            } => {
                // BUG FIX (case const-fold): `case (1'b1)` / `case (KONST)` dengan
                // label SINYAL (idiom `(* parallel_case *) case (1'b1) sel: ...`)
                // TIDAK boleh di-const-fold — nilai label berubah di runtime.
                // Sebelumnya: case expr konstanta membuat elaborator memilih branch
                // secara STATIS; label sinyal gagal const_eval → tidak match → jatuh
                // ke `default` → cabang yang dipilih sinyal TIDAK PERNAH dieksekusi
                // (mis. picorv32 `decoded_imm` selalu X). Fold hanya aman bila case
                // expr KONSTAN dan SEMUA label KONSTAN.
                let all_labels_const = items.iter().all(|item| {
                    item.labels.iter().all(|l| {
                        (const_eval_with_params(l, &self.param_vals).is_ok()
                            || matches!(l, Expr::Value(_)))
                            && !literal_has_unknown_bits(l)
                    })
                });
                let case_const = const_eval_with_params(expr, &self.param_vals);
                // Digit X/Z/? tak bisa di-fold ke i64 (jadi 0) → `case (2'b1x)`
                // vs label `2'b1?` akan SALAH match bila di-fold. Jalankan
                // runtime (4-state) kalau case expr atau label memuat unknown.
                if case_const.is_err() || !all_labels_const || literal_has_unknown_bits(expr) {
                    // ── Evaluasi RUNTIME: case expr / label memakai sinyal ──
                    let mut ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
                    let mut ir_items = Vec::new();
                    for item in items {
                        let mut labels = Vec::new();
                        for label in &item.labels {
                            labels.push(self.elaborate_expr(label, signal_map, signals)?);
                        }
                        let body = match &*item.stmt {
                            Stmt::Block { stmts } => self.elaborate_stmt_block(
                                stmts,
                                signal_map,
                                known_modules,
                                signals,
                            )?,
                            other => self.elaborate_stmt_block(
                                std::slice::from_ref(other),
                                signal_map,
                                known_modules,
                                signals,
                            )?,
                        };
                        ir_items.push(IrCaseItem { labels, body });
                    }
                    let ir_default = match default {
                        Some(d) => {
                            vec![self.elaborate_stmt(d, signal_map, known_modules, signals)?]
                        }
                        None => vec![],
                    };
                    apply_case_context_width(&mut ir_expr, &mut ir_items, signals);
                    Ok(IrStmt::Case {
                        case_type: CaseType::Normal,
                        expr: ir_expr,
                        items: ir_items,
                        default: ir_default,
                    })
                } else {
                    // ── Fold aman: case expr + semua label konstanta ──
                    // Cari branch pertama yang match (prioritas Verilog).
                    let Ok(case_val) = case_const else {
                        unreachable!("case_const Ok karena is_err() sudah di-guard di atas");
                    };
                    let mut matched_body: Option<&Stmt> = None;
                    for item in items {
                        for label in &item.labels {
                            let label_val = const_eval_with_params(label, &self.param_vals);
                            if let Ok(lv) = label_val {
                                if lv == case_val {
                                    matched_body = Some(&item.stmt);
                                    break;
                                }
                            } else if let Expr::Value(v) = label {
                                let lv = match v {
                                    Value::Decimal(d) => *d,
                                    Value::Hex { bits, .. } => {
                                        mivon_ast::const_eval::parse_literal(
                                            bits.trim_start_matches("0x").trim_start_matches("0X"),
                                            16,
                                        )
                                        .unwrap_or(0)
                                    }
                                    Value::Binary { bits, .. } => {
                                        mivon_ast::const_eval::parse_literal(
                                            bits.trim_start_matches("0b").trim_start_matches("0B"),
                                            2,
                                        )
                                        .unwrap_or(0)
                                    }
                                    Value::Octal { bits, .. } => {
                                        mivon_ast::const_eval::parse_literal(
                                            bits.trim_start_matches("0o").trim_start_matches("0O"),
                                            8,
                                        )
                                        .unwrap_or(0)
                                    }
                                    Value::Real(_) => 0,
                                };
                                if lv == case_val {
                                    matched_body = Some(&item.stmt);
                                    break;
                                }
                            }
                        }
                        if matched_body.is_some() {
                            break;
                        }
                    }
                    match matched_body {
                        Some(body) => self.elaborate_stmt(body, signal_map, known_modules, signals),
                        None => {
                            if let Some(def) = default {
                                self.elaborate_stmt(def, signal_map, known_modules, signals)
                            } else {
                                Ok(IrStmt::Block { stmts: vec![] })
                            }
                        }
                    }
                }
            }
            Stmt::StmtAssign { lhs, rhs } => {
                let ir_lhs = self.elaborate_lvalue(lhs, signal_map, signals)?;
                let mut ir_rhs = self.elaborate_expr(rhs, signal_map, signals)?;
                let _at = std::time::Instant::now();
                self.apply_lhs_context_width(&ir_lhs, rhs, &mut ir_rhs, signal_map, signals);
                self.dbg_apply_us
                    .set(self.dbg_apply_us.get() + _at.elapsed().as_micros() as u64);
                self.dbg_apply_n.set(self.dbg_apply_n.get() + 1);
                Ok(IrStmt::BlockingAssign {
                    lhs: ir_lhs,
                    rhs: ir_rhs,
                    delay: None,
                })
            }
            Stmt::Expr { expr } => {
                match expr {
                    Expr::MethodCall {
                        obj,
                        method,
                        args,
                        with_clause,
                    } => {
                        // F36: receiver instance (interface instance seperti
                        // `clk_if.set_active()`) — emit MethodCallStmt dengan
                        // obj HierRef; engine no-op bila instance tak punya
                        // method tersimulasi.
                        if let Expr::Ident { name, .. } = obj.as_ref() {
                            if self.is_current_module_instance(name) {
                                let ir_args: Vec<IrExpr> = args
                                    .iter()
                                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                                    .collect::<Result<_, _>>()?;
                                let ir_with = self.elaborate_with_clause(
                                    obj,
                                    method,
                                    with_clause.as_deref(),
                                    signal_map,
                                    signals,
                                )?;
                                return Ok(IrStmt::MethodCallStmt {
                                    obj: IrExpr::HierRef(*name),
                                    method: *method,
                                    args: ir_args,
                                    with_clause: ir_with,
                                });
                            }
                        }
                        let ir_obj = self.elaborate_expr(obj, signal_map, signals)?;
                        let ir_args: Vec<IrExpr> = args
                            .iter()
                            .map(|a| self.elaborate_expr(a, signal_map, signals))
                            .collect::<Result<_, _>>()?;
                        let ir_with = self.elaborate_with_clause(
                            obj,
                            method,
                            with_clause.as_deref(),
                            signal_map,
                            signals,
                        )?;
                        Ok(IrStmt::MethodCallStmt {
                            obj: ir_obj,
                            method: *method,
                            args: ir_args,
                            with_clause: ir_with,
                        })
                    }
                    Expr::FuncCall {
                        name, line, col, ..
                    } if name.starts_with("$") => {
                        let ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
                        Ok(IrStmt::SysCall {
                            name: Symbol::intern(""),
                            args: vec![ir_expr],
                            line: *line,
                            col: *col,
                        })
                    }
                    Expr::FuncCall {
                        name, line, col, ..
                    } if name.ends_with("::new") => {
                        let ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
                        Ok(IrStmt::SysCall {
                            name: Symbol::intern(""),
                            args: vec![ir_expr],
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
                    } if name == "run_test" => {
                        // F18: run_test("name") adalah statement BER-Efek (bukan
                        // side-effect-free) — tanpa special-case ini ia di-
                        // eliminasi diam-diam oleh arm generic di bawah.
                        let ir_args: Result<Vec<IrExpr>, SimError> = args
                            .iter()
                            .map(|a| self.elaborate_expr(a, signal_map, signals))
                            .collect();
                        Ok(IrStmt::SysCall {
                            name: Symbol::intern("run_test"),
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
                    } => {
                        // VERIF-07: UVM DB calls (`uvm_config_db::set`, `uvm_resource_db::set`/
                        // get/exists/write_by_name/read_by_name, uvm_cmdline_processor::*) adalah
                        // statement BER-Efek — jangan eliminasi sebagai side-effect-free.
                        // BUG SEBELUMNYA: `uvm_resource_db::set(...)` sebagai bare statement di
                        // initial/always block di-eliminasi di sini → map tidak pernah terisi →
                        // get selalu 0 (nilai tak pernah tersimpan).
                        if name.starts_with("uvm_config_db::")
                            || name.starts_with("uvm_resource_db::")
                            || name.starts_with("uvm_cmdline_processor::")
                            || name.starts_with("uvm_root::")
                            || name.starts_with("uvm_tr_database::")
                        {
                            let ir_args: Result<Vec<IrExpr>, SimError> = args
                                .iter()
                                .map(|a| self.elaborate_expr(a, signal_map, signals))
                                .collect();
                            return Ok(IrStmt::SysCall {
                                name: *name,
                                args: ir_args?,
                                line: *line,
                                col: *col,
                            });
                        }
                        // Check if this is a DPI function call used as a statement
                        let is_dpi = self.dpi_import_names.contains(name);
                        if is_dpi {
                            let ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
                            Ok(IrStmt::SysCall {
                                name: Symbol::intern("__dpi_stmt"),
                                args: vec![ir_expr],
                                line: *line,
                                col: *col,
                            })
                        } else {
                            // Side-effect-free expression statement — eliminate it
                            Ok(IrStmt::Block { stmts: vec![] })
                        }
                    }
                    _ => {
                        // Side-effect-free expression statement — eliminate it
                        Ok(IrStmt::Block { stmts: vec![] })
                    }
                }
            }
            Stmt::SysCall {
                name,
                args,
                line,
                col,
            } => {
                // F42: syscall waveform dump ($dumpvars/$dumpall/$dumpfile/...) —
                // argumen berupa path hierarkis module (`$dumpvars(0, tb_top)`)
                // yang bukan signal. Toleransi: arg tak ter-resolve menjadi
                // konstanta 0 + warning, bukan E2001 yang memblokir modul.
                let dump_syscalls = [
                    "dumpvars",
                    "dumpall",
                    "dumpoff",
                    "dumpon",
                    "dumpfile",
                    "dumpflush",
                    "dumplimit",
                    "wlfdumpvars",
                    "wlfdumpall",
                    "wlfopen",
                ];
                if dump_syscalls.contains(&name.as_str()) {
                    let ir_args: Vec<IrExpr> = args
                        .iter()
                        .map(|a| match self.elaborate_expr(a, signal_map, signals) {
                            Ok(ir) => ir,
                            Err(e) => {
                                self.elab_warn_at(
                                    DiagCode::ModuleNotFound,
                                    format!(
                                        "$({}) argument not resolvable — treated as 0: {}",
                                        name.as_str(),
                                        e
                                    ),
                                    expr_location(a).0,
                                    expr_location(a).1,
                                );
                                IrExpr::Const(LogicVec::from_u64(0, 32))
                            }
                        })
                        .collect();
                    return Ok(IrStmt::SysCall {
                        name: *name,
                        args: ir_args,
                        line: *line,
                        col: *col,
                    });
                }
                let ir_args: Vec<IrExpr> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect::<Result<_, _>>()?;
                Ok(IrStmt::SysCall {
                    name: *name,
                    args: ir_args,
                    line: *line,
                    col: *col,
                })
            }
            Stmt::SysFinish => Ok(IrStmt::SysFinish),
            Stmt::Null => Ok(IrStmt::Null),
            Stmt::Return(_) => Ok(IrStmt::Null),
            Stmt::EventControl { events, stmt } => {
                if events.is_empty() {
                    return Ok(IrStmt::Null);
                }
                let body = match stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                // @(*) — wildcard: treat as immediate (block), bukan blocking event.
                if events
                    .iter()
                    .any(|e| matches!(e, SensitivityEvent::Wildcard))
                {
                    return Ok(IrStmt::Block { stmts: body });
                }
                // Dukung multi-event `@(a or b)` / `@(posedge a or posedge b)`:
                // kumpulkan SEMUA (sig_id, edge), bukan hanya event pertama.
                // LANG-27: `iff (cond)` pada event disimpan sebagai guard
                // IrStmt::EventControl.iff — continuation hanya lanjut bila cond true.
                let mut sigs = Vec::with_capacity(events.len());
                let mut iff = None;
                for event in events {
                    let inner = match event {
                        SensitivityEvent::Iff { event, cond } => {
                            let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                            if iff.is_none() {
                                iff = Some(ir_cond);
                            }
                            event.as_ref()
                        }
                        other => other,
                    };
                    match inner {
                        SensitivityEvent::PosEdge(expr) => {
                            if let Some(sig_id) = resolve_expr_signal(expr, signal_map) {
                                sigs.push((sig_id, Some(ClockEdge::PosEdge(sig_id))));
                            } else {
                                match self.hier_event_edge(expr, signal_map, signals, true) {
                                    Some((sid, edge)) => sigs.push((sid, Some(edge))),
                                    None => {
                                        // F38: event tak ter-resolve (clocking block
                                        // interface `@(sck_clk.cbn)`, hier path) —
                                        // degrade warning + skip, bukan hard error.
                                        self.elab_warn_at(
                                            DiagCode::NotImplemented,
                                            "cannot resolve signal in @(...) — event skipped"
                                                .to_string(),
                                            expr_location(expr).0,
                                            expr_location(expr).1,
                                        );
                                        continue;
                                    }
                                }
                            }
                        }
                        SensitivityEvent::NegEdge(expr) => {
                            if let Some(sig_id) = resolve_expr_signal(expr, signal_map) {
                                sigs.push((sig_id, Some(ClockEdge::NegEdge(sig_id))));
                            } else {
                                match self.hier_event_edge(expr, signal_map, signals, false) {
                                    Some((sid, edge)) => sigs.push((sid, Some(edge))),
                                    None => {
                                        self.elab_warn_at(
                                            DiagCode::NotImplemented,
                                            "cannot resolve signal in @(...) — event skipped"
                                                .to_string(),
                                            expr_location(expr).0,
                                            expr_location(expr).1,
                                        );
                                        continue;
                                    }
                                }
                            }
                        }
                        SensitivityEvent::Level(expr) => {
                            match resolve_expr_signal(expr, signal_map) {
                                Some(sig_id) => sigs.push((sig_id, None)),
                                None => {
                                    self.elab_warn_at(
                                        DiagCode::NotImplemented,
                                        "cannot resolve signal in @(...) — event skipped"
                                            .to_string(),
                                        expr_location(expr).0,
                                        expr_location(expr).1,
                                    );
                                    continue;
                                }
                            }
                        }
                        SensitivityEvent::Wildcard => unreachable!("handled above"),
                        // Iff sudah dibuka di atas — arm ini tidak akan tercapai.
                        SensitivityEvent::Iff { .. } => {}
                    }
                }
                Ok(IrStmt::EventControl { sigs, body, iff })
            }
            Stmt::EventTrigger { name } => {
                if let Some(sig_id) = signal_map.get(name) {
                    Ok(IrStmt::EventTrigger { sig_id: *sig_id })
                } else {
                    Ok(IrStmt::Null)
                }
            }
            Stmt::Force { lhs, rhs } => {
                let ir_lhs = self.elaborate_lvalue(lhs, signal_map, signals)?;
                let ir_rhs = self.elaborate_expr(rhs, signal_map, signals)?;
                Ok(IrStmt::Force {
                    lvalue: ir_lhs,
                    rhs: ir_rhs,
                })
            }
            Stmt::Release { expr } => {
                let ir_lhs = self.elaborate_lvalue(expr, signal_map, signals)?;
                Ok(IrStmt::Release { lvalue: ir_lhs })
            }
            Stmt::Deassign { expr } => {
                let ir_lhs = self.elaborate_lvalue(expr, signal_map, signals)?;
                Ok(IrStmt::Deassign { lvalue: ir_lhs })
            }
            Stmt::CaseX {
                expr,
                items,
                default,
            } => {
                let mut ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
                let mut ir_items = Vec::new();
                for item in items {
                    let mut labels = Vec::new();
                    for label in &item.labels {
                        labels.push(self.elaborate_expr(label, signal_map, signals)?);
                    }
                    let body = match &*item.stmt {
                        Stmt::Block { stmts } => {
                            self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?
                        }
                        other => self.elaborate_stmt_block(
                            std::slice::from_ref(other),
                            signal_map,
                            known_modules,
                            signals,
                        )?,
                    };
                    ir_items.push(IrCaseItem { labels, body });
                }
                let ir_default = match default {
                    Some(d) => vec![self.elaborate_stmt(d, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                apply_case_context_width(&mut ir_expr, &mut ir_items, signals);
                Ok(IrStmt::Case {
                    case_type: CaseType::CaseX,
                    expr: ir_expr,
                    items: ir_items,
                    default: ir_default,
                })
            }
            Stmt::CaseZ {
                expr,
                items,
                default,
            } => {
                let mut ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
                let mut ir_items = Vec::new();
                for item in items {
                    let mut labels = Vec::new();
                    for label in &item.labels {
                        labels.push(self.elaborate_expr(label, signal_map, signals)?);
                    }
                    let body = match &*item.stmt {
                        Stmt::Block { stmts } => {
                            self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?
                        }
                        other => self.elaborate_stmt_block(
                            std::slice::from_ref(other),
                            signal_map,
                            known_modules,
                            signals,
                        )?,
                    };
                    ir_items.push(IrCaseItem { labels, body });
                }
                let ir_default = match default {
                    Some(d) => vec![self.elaborate_stmt(d, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                apply_case_context_width(&mut ir_expr, &mut ir_items, signals);
                Ok(IrStmt::Case {
                    case_type: CaseType::CaseZ,
                    expr: ir_expr,
                    items: ir_items,
                    default: ir_default,
                })
            }
            Stmt::NamedBlock { name, stmts, decls } => {
                let body = self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?;
                Ok(IrStmt::NamedBlock {
                    name: *name,
                    stmts: body,
                    decls: decls.clone(),
                })
            }
            Stmt::Delay { delay, stmt } => {
                // Delay dinamis (`#(CLK_PERIOD/2)` dengan CLK_PERIOD real
                // signal, bukan parameter) tidak bisa di-const-eval — engine
                // hanya mendukung delay konstan. Jangan gagalkan elaborasi
                // (modul AST oscillator OpenTitan seperti io_osc/sys_osc/rng
                // memakai pola ini): emit warning + fallback delay 1 agar
                // modul tetap bisa dielaborasi dan disimulasikan.
                let d_raw = match const_eval_params(delay, &self.param_vals) {
                    Ok(v) => v as u64,
                    Err(e) => {
                        let (l, c) = crate::util::generate::expr_location(delay);
                        self.elab_warn_at(
                            DiagCode::SimulationError,
                            format!("non-constant delay evaluated as 1: {}", e),
                            l,
                            c,
                        );
                        1
                    }
                };
                // F84 (LRM §19.8): `#N` punya satuan `timescale module INI`.
                // Tick basis design = satuan TERHALUS design, jadi delay module
                // `1us` dikali 1000 saat basis `1ns` (`#5` = 5us, bukan 5ns).
                // `#0` TIDAK dinaikkan ke 1: itu delta cycle asli (golden
                // `iverilog`: `#0`\;`#0`\;`#1` → posedge pertama di t=1),
                // memaksa 1 membuat jam maju 4 tick dan test regress.
                let d = d_raw.saturating_mul(self.current_delay_scale());
                let body = vec![self.elaborate_stmt(stmt, signal_map, known_modules, signals)?];
                Ok(IrStmt::Delay { delay: d, body })
            }
            Stmt::Wait { cond, stmt } => {
                let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                let body = match stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                Ok(IrStmt::Wait {
                    cond: ir_cond,
                    body,
                })
            }
            Stmt::WaitFork => Ok(IrStmt::WaitFork),
            Stmt::LoopFor {
                init,
                cond,
                step,
                stmts,
            } => {
                // Try to unroll constant-bounded for loops at elaboration time
                let unroll_result = try_unroll_for_loop(
                    init.as_deref(),
                    cond.as_ref(),
                    step.as_deref(),
                    stmts,
                    &|stmts, var_name, iter_val| {
                        let subst_stmts = substitute_loop_var_in_stmts(stmts, var_name, iter_val);
                        if std::env::var("DBG_LOOP").is_ok() {
                            eprintln!(
                                "[DBG-LOOP] iter {}={} body={:?}",
                                var_name, iter_val, subst_stmts
                            );
                        }
                        self.elaborate_stmt_block(&subst_stmts, signal_map, known_modules, signals)
                            .map_err(|e| e.to_string())
                    },
                    &self.param_vals,
                );
                if std::env::var("DBG_LOOP").is_ok() {
                    match &unroll_result {
                        Ok(Some(u)) => eprintln!("[DBG-LOOP] unrolled {} stmts", u.len()),
                        Ok(None) => eprintln!("[DBG-LOOP] unroll None (fallback runtime)"),
                        Err(e) => eprintln!("[DBG-LOOP] unroll Err: {}", e),
                    }
                }
                if let Ok(Some(unrolled)) = unroll_result {
                    // Statistik cache pipeline (db.md "6. optimize/"): loop
                    // for yang berhasil di-unroll + jumlah statement hasilnya.
                    self.opt_stats.record_loop_unroll(unrolled.len());
                    // Enum-iterasi fallback: `for (... t = t.first(); i <
                    // t.num(); ... t = t.next())` di prim_sparse_fsm_flop —
                    // body di-elide (loop var enum tak ter-resolve; hanya
                    // menandai assertion/FIP `unused_err_o`, bukan datapath).
                    if unrolled.is_empty()
                        && !stmts.is_empty()
                        && crate::util::loop_unroll::is_enum_iteration_loop(
                            init.as_deref(),
                            cond.as_ref(),
                            step.as_deref(),
                        )
                    {
                        let loc = cond
                            .as_ref()
                            .map(crate::util::generate::expr_location)
                            .unwrap_or((0, 0));
                        self.elab_warn_at(
                            DiagCode::SimulationError,
                            "enum-iteration loop (t.first()/t.num()/t.next()) elided — mivon belum men-resolve parameter-type enum per-instance; signal assertion/FIP di-degradasi (non-fatal, datapath tidak terpengaruh)".to_string(),
                            loc.0,
                            loc.1,
                        );
                    }
                    return Ok(IrStmt::Block { stmts: unrolled });
                }
                // Fallback: generate runtime LoopFor. Loop var (`for (int j = 0 ...)`)
                // sudah didaftarkan sebagai signal sintetis oleh pre-pass
                // `ensure_loop_var_signals` di module elaboration (lihat mod.rs),
                // jadi init/cond/step/body bisa di-resolve di sini.
                let ir_init = match init {
                    Some(s) => Some(Box::new(self.elaborate_stmt(
                        s,
                        signal_map,
                        known_modules,
                        signals,
                    )?)),
                    None => None,
                };
                let ir_cond = if let Some(c) = cond {
                    self.elaborate_expr(c, signal_map, signals)?
                } else {
                    IrExpr::Const(LogicVec::from_u64(1, 1))
                };
                let ir_step = match step {
                    Some(s) => Some(Box::new(self.elaborate_stmt(
                        s,
                        signal_map,
                        known_modules,
                        signals,
                    )?)),
                    None => None,
                };
                let ir_body =
                    self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?;
                Ok(IrStmt::LoopFor {
                    init: ir_init,
                    cond: ir_cond,
                    step: ir_step,
                    body: ir_body,
                })
            }
            Stmt::LoopWhile { cond, stmts } => {
                let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                let ir_body =
                    self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?;
                Ok(IrStmt::LoopWhile {
                    cond: ir_cond,
                    body: ir_body,
                })
            }
            Stmt::DoWhile { cond, stmts } => {
                let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                let ir_body =
                    self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?;
                Ok(IrStmt::LoopDoWhile {
                    cond: ir_cond,
                    body: ir_body,
                })
            }
            Stmt::LoopForever { stmts } => {
                let ir_body =
                    self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?;
                Ok(IrStmt::LoopWhile {
                    cond: IrExpr::Const(LogicVec::from_u64(1, 1)),
                    body: ir_body,
                })
            }
            Stmt::ForeachLoop {
                array_var,
                index_vars,
                stmts,
                line,
                col,
            } => {
                // F44: array foreach tak ter-resolve (queue port task yang
                // tidak di-rename saat inline, array milik UVM/class, dll) —
                // degrade warning + skip body, bukan hard error.
                let Some(sig_id) = signal_map.get(array_var) else {
                    self.elab_warn_at(
                        DiagCode::NotImplemented,
                        format!("array '{}' not found for foreach — loop skipped", array_var),
                        *line,
                        *col,
                    );
                    return Ok(IrStmt::Null);
                };
                let sig_info = signals.get(*sig_id).ok_or_else(|| {
                    self.elab_diag_at(
                        DiagCode::ModuleNotFound,
                        format!("signal info not found for '{}'", array_var),
                        *line,
                        *col,
                    )
                })?;
                if sig_info.is_dynamic || sig_info.is_queue {
                    let ir_body =
                        self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?;
                    let iv = index_vars
                        .first()
                        .cloned()
                        .unwrap_or_else(|| Symbol::intern("i"));
                    Ok(IrStmt::Foreach {
                        array_var: IrExpr::Signal(*sig_id, sig_info.width),
                        index_var: iv,
                        body: ir_body,
                    })
                } else {
                    let n = sig_info.array_depth;
                    if n == 0 {
                        // F44: array scalar / tak dikenal — degrade warning +
                        // skip, bukan hard error (pola foreach DV/task).
                        let (l, c) = (0, 0);
                        self.elab_warn_at(
                            DiagCode::NotImplemented,
                            format!(
                                "'{}' is not an array, cannot use foreach — loop skipped",
                                array_var
                            ),
                            l,
                            c,
                        );
                        return Ok(IrStmt::Null);
                    }
                    let mut all_stmts = Vec::new();
                    let iv = index_vars
                        .first()
                        .cloned()
                        .unwrap_or_else(|| Symbol::intern("i"));
                    for i in 0..n {
                        let subst_stmts =
                            substitute_loop_var_in_stmts(stmts, iv.as_str(), i as i64);
                        all_stmts.extend(self.elaborate_stmt_block(
                            &subst_stmts,
                            signal_map,
                            known_modules,
                            signals,
                        )?);
                    }
                    Ok(IrStmt::Block { stmts: all_stmts })
                }
            }
            Stmt::StmtCase {
                expr,
                items,
                default,
            } => {
                let mut ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
                let mut ir_items = Vec::new();
                for item in items {
                    let mut labels = Vec::new();
                    for label in &item.labels {
                        labels.push(self.elaborate_expr(label, signal_map, signals)?);
                    }
                    let body = match &*item.stmt {
                        Stmt::Block { stmts } => {
                            self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?
                        }
                        other => self.elaborate_stmt_block(
                            std::slice::from_ref(other),
                            signal_map,
                            known_modules,
                            signals,
                        )?,
                    };
                    ir_items.push(IrCaseItem { labels, body });
                }
                let ir_default = match default {
                    Some(d) => vec![self.elaborate_stmt(d, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                apply_case_context_width(&mut ir_expr, &mut ir_items, signals);
                Ok(IrStmt::Case {
                    case_type: CaseType::Normal,
                    expr: ir_expr,
                    items: ir_items,
                    default: ir_default,
                })
            }
            Stmt::Break => Ok(IrStmt::Break),
            Stmt::Continue => Ok(IrStmt::Continue),
            Stmt::Disable { name } => Ok(IrStmt::Disable { name: *name }),
            Stmt::Repeat { count, stmts } => {
                // Unroll HANYA bila kecil (<=256, sejajar guard loop_unroll):
                // `repeat (10_000_000) @(posedge clk)` di-unroll penuh = 10jt
                // IR node + GB/gantung (temuan fuzz bug_0667 cb_filter_tb).
                // Besar/non-konstan → runtime IrStmt::Repeat (engine
                // menanganinya).
                if let Ok(n) = const_eval_params(count, &self.param_vals) {
                    if n > 256 {
                        let ir_count = self.elaborate_expr(count, signal_map, signals)?;
                        let ir_body =
                            self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?;
                        return Ok(IrStmt::Repeat {
                            count: ir_count,
                            body: ir_body,
                        });
                    }
                    let mut all = Vec::new();
                    for _ in 0..n {
                        all.extend(self.elaborate_stmt_block(
                            stmts,
                            signal_map,
                            known_modules,
                            signals,
                        )?);
                    }
                    Ok(IrStmt::Block { stmts: all })
                } else {
                    let ir_count = self.elaborate_expr(count, signal_map, signals)?;
                    let ir_body =
                        self.elaborate_stmt_block(stmts, signal_map, known_modules, signals)?;
                    Ok(IrStmt::Repeat {
                        count: ir_count,
                        body: ir_body,
                    })
                }
            }
            // LANG-16/17: qualifier unique/unique0/priority dipertahankan ke IR
            // (CaseType::Unique/Unique0/Priority) — engine menegakkan semantik
            // (warning multiple-match / no-match). Tidak di-const-fold agar
            // struktur case tetap ada untuk pemeriksaan runtime.
            Stmt::UniqueCase {
                expr,
                items,
                default,
                kind,
            }
            | Stmt::PriorityCase {
                expr,
                items,
                default,
                kind,
            }
            | Stmt::Unique0Case {
                expr,
                items,
                default,
                kind,
            } => {
                use mivon_ast::CaseKind;
                let is_unique0 = matches!(stmt, Stmt::Unique0Case { .. });
                let is_unique = matches!(stmt, Stmt::UniqueCase { .. });
                // Qualifier & kind ortogonal (LRM 1800 §12.5): kind X/Z
                // memakai pencocokan wildcard, qualifier untuk warning.
                let ct = match (is_unique, is_unique0, kind) {
                    (true, _, CaseKind::X) => CaseType::UniqueX,
                    (true, _, CaseKind::Z) => CaseType::UniqueZ,
                    (true, _, _) => CaseType::Unique,
                    (_, true, CaseKind::X) => CaseType::Unique0X,
                    (_, true, CaseKind::Z) => CaseType::Unique0Z,
                    (_, true, _) => CaseType::Unique0,
                    (_, _, CaseKind::X) => CaseType::PriorityX,
                    (_, _, CaseKind::Z) => CaseType::PriorityZ,
                    _ => CaseType::Priority,
                };
                self.elaborate_case_raw(
                    expr,
                    items,
                    default,
                    ct,
                    signal_map,
                    known_modules,
                    signals,
                )
            }
            Stmt::CaseInside {
                expr,
                items,
                default,
            } => {
                // `case (x) inside`: label bisa berupa nilai tunggal (equality)
                // atau rentang `[lo:hi]` (di-parse sebagai RangeSelect ber-base 0).
                // Jalankan dulu const-fold dengan pola yang sama seperti Case;
                // jika gagal, buat IrStmt::Case dengan CaseType::Inside.
                if let Ok(case_val) = const_eval_with_params(expr, &self.param_vals) {
                    let mut matched_body: Option<&Stmt> = None;
                    for item in items {
                        for label in &item.labels {
                            if let Some((lo, hi)) = inside_range_bounds(label) {
                                // Label rentang: cocok jika lo <= case_val <= hi.
                                if let (Ok(lo_v), Ok(hi_v)) = (
                                    const_eval_with_params(lo, &self.param_vals),
                                    const_eval_with_params(hi, &self.param_vals),
                                ) {
                                    let (l, h) = (lo_v.min(hi_v), lo_v.max(hi_v));
                                    if case_val >= l && case_val <= h {
                                        matched_body = Some(&item.stmt);
                                        break;
                                    }
                                }
                                continue;
                            }
                            let label_val = const_eval_with_params(label, &self.param_vals);
                            if let Ok(lv) = label_val {
                                if lv == case_val {
                                    matched_body = Some(&item.stmt);
                                    break;
                                }
                            } else if let Expr::Value(v) = label {
                                let lv = value_to_i64(v);
                                if lv == case_val {
                                    matched_body = Some(&item.stmt);
                                    break;
                                }
                            }
                        }
                        if matched_body.is_some() {
                            break;
                        }
                    }
                    match matched_body {
                        Some(body) => self.elaborate_stmt(body, signal_map, known_modules, signals),
                        None => {
                            if let Some(def) = default {
                                self.elaborate_stmt(def, signal_map, known_modules, signals)
                            } else {
                                Ok(IrStmt::Block { stmts: vec![] })
                            }
                        }
                    }
                } else {
                    let mut ir_expr = self.elaborate_expr(expr, signal_map, signals)?;
                    let mut ir_items = Vec::new();
                    for item in items {
                        let mut labels = Vec::new();
                        for label in &item.labels {
                            if let Some((lo, hi)) = inside_range_bounds(label) {
                                // Rentang `[lo:hi]` → IrExpr::InsideRange agar runtime
                                // mencocokkan dengan perbandingan rentang.
                                labels.push(IrExpr::InsideRange {
                                    expr: Box::new(ir_expr.clone()),
                                    lo: Box::new(self.elaborate_expr(lo, signal_map, signals)?),
                                    hi: Box::new(self.elaborate_expr(hi, signal_map, signals)?),
                                });
                            } else {
                                labels.push(self.elaborate_expr(label, signal_map, signals)?);
                            }
                        }
                        let body = match &*item.stmt {
                            Stmt::Block { stmts } => self.elaborate_stmt_block(
                                stmts,
                                signal_map,
                                known_modules,
                                signals,
                            )?,
                            other => self.elaborate_stmt_block(
                                std::slice::from_ref(other),
                                signal_map,
                                known_modules,
                                signals,
                            )?,
                        };
                        ir_items.push(IrCaseItem { labels, body });
                    }
                    let ir_default = match default {
                        Some(d) => {
                            vec![self.elaborate_stmt(d, signal_map, known_modules, signals)?]
                        }
                        None => vec![],
                    };
                    apply_case_context_width(&mut ir_expr, &mut ir_items, signals);
                    Ok(IrStmt::Case {
                        case_type: CaseType::Inside,
                        expr: ir_expr,
                        items: ir_items,
                        default: ir_default,
                    })
                }
            }
            Stmt::UniqueIf {
                cond,
                true_branch,
                false_branch,
            } => self.elaborate_stmt(
                &Stmt::IfElse {
                    cond: cond.clone(),
                    true_branch: true_branch.clone(),
                    false_branch: false_branch.clone(),
                },
                signal_map,
                known_modules,
                signals,
            ),
            Stmt::PriorityIf {
                cond,
                true_branch,
                false_branch,
            } => self.elaborate_stmt(
                &Stmt::IfElse {
                    cond: cond.clone(),
                    true_branch: true_branch.clone(),
                    false_branch: false_branch.clone(),
                },
                signal_map,
                known_modules,
                signals,
            ),
            Stmt::PropertySeq {
                sequence,
                pass_stmt,
                fail_stmt,
                clock_event,
                disable_iff,
            } => {
                // LANG-06: concurrent assertion dengan sequence temporal —
                // terjemahkan AST Sequence → IrSequence, kondisikan dummy true
                // (sequence dievaluasi engine via SequenceAttempt per clock).
                // line/col diambil dari ekspresi pertama sequence (untuk
                // record_assertion / assertion_stats).
                let (a_line, a_col) = sequence_first_loc(sequence);
                let ir_seq = self.elaborate_sequence(sequence, signal_map, signals)?;
                let pass = match pass_stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                let fail = match fail_stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                let ir_disable = match disable_iff {
                    Some(e) => Some(Box::new(self.elaborate_expr(e, signal_map, signals)?)),
                    None => None,
                };
                let ir_cond = IrExpr::Const(mivon_ir::LogicVec::from_u64(1, 1));
                Ok(IrStmt::Assert {
                    cond: ir_cond,
                    pass_stmt: pass,
                    fail_stmt: fail,
                    clock_event: clock_event.clone(),
                    disable_iff: ir_disable,
                    sequence: Some(Box::new(ir_seq)),
                    line: a_line,
                    col: a_col,
                })
            }
            Stmt::Assert {
                cond,
                pass_stmt,
                fail_stmt,
                clock_event,
                disable_iff,
            } => {
                let (a_line, a_col) = expr_location(cond);
                let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                let pass = match pass_stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                let fail = match fail_stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                let ir_disable = match disable_iff {
                    Some(e) => Some(Box::new(self.elaborate_expr(e, signal_map, signals)?)),
                    None => None,
                };
                // ELAB-12: assertion dengan kondisi parameter-dependent yang
                // bisa di-eval saat elab-time (seluruh operand konstanta /
                // parameter) dievaluasi SEKARANG — melaporkan kegagalan lebih
                // awal daripada menunggu simulasi. Hanya assertion tanpa
                // clock_event (immediate, bukan concurrent SVA) yang di-eval;
                // assertion concurrent butuh semantik waktu simulasi.
                if clock_event.is_none() {
                    if let Ok(val) =
                        mivon_ast::types::const_eval_with_params(cond, &self.param_vals)
                    {
                        if val == 0 {
                            self.elab_warn_at(
                                mivon_core::diagnostics::DiagCode::AssertionFailed,
                                format!("elaboration-time assertion failed (condition evaluates to 0 at elaboration)\n  condition: {:?}", cond),
                                a_line,
                                a_col,
                            );
                        }
                    }
                }
                Ok(IrStmt::Assert {
                    cond: ir_cond,
                    pass_stmt: pass,
                    fail_stmt: fail,
                    clock_event: clock_event.clone(),
                    disable_iff: ir_disable,
                    sequence: None,
                    line: a_line,
                    col: a_col,
                })
            }
            Stmt::Assume {
                cond,
                pass_stmt,
                fail_stmt,
                clock_event,
                disable_iff,
            } => {
                let (a_line, a_col) = expr_location(cond);
                let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                let pass = match pass_stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                let fail = match fail_stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                let ir_disable = match disable_iff {
                    Some(e) => Some(Box::new(self.elaborate_expr(e, signal_map, signals)?)),
                    None => None,
                };
                Ok(IrStmt::Assume {
                    cond: ir_cond,
                    pass_stmt: pass,
                    fail_stmt: fail,
                    clock_event: clock_event.clone(),
                    disable_iff: ir_disable,
                    sequence: None,
                    line: a_line,
                    col: a_col,
                })
            }
            Stmt::Cover {
                cond,
                pass_stmt,
                clock_event,
                disable_iff,
            } => {
                let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                let pass = match pass_stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                let ir_disable = match disable_iff {
                    Some(e) => Some(Box::new(self.elaborate_expr(e, signal_map, signals)?)),
                    None => None,
                };
                Ok(IrStmt::Cover {
                    cond: ir_cond,
                    pass_stmt: pass,
                    clock_event: clock_event.clone(),
                    disable_iff: ir_disable,
                    sequence: None,
                })
            }
            Stmt::Expect {
                cond,
                pass_stmt,
                fail_stmt,
            } => {
                // LANG-14: `expect (property) else stmt` — assertion dalam
                // procedural code (IEEE 1800-2017 §17.16.2). Kondisi
                // dievaluasi seketika saat statement dijangkau (subset
                // immediate, tanpa clock_event/disable_iff di AST Expect).
                let (a_line, a_col) = expr_location(cond);
                let ir_cond = self.elaborate_expr(cond, signal_map, signals)?;
                let pass = match pass_stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                let fail = match fail_stmt {
                    Some(s) => vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?],
                    None => vec![],
                };
                Ok(IrStmt::Expect {
                    cond: ir_cond,
                    pass_stmt: pass,
                    fail_stmt: fail,
                    line: a_line,
                    col: a_col,
                })
            }
            Stmt::WaitOrder {
                events,
                fail_stmt,
                line,
                col,
            } => {
                let mut sig_ids = Vec::new();
                for name in events {
                    if let Some(idx) = signal_map.get(name) {
                        sig_ids.push(*idx);
                    } else {
                        return Err(self.elab_diag_at(
                            DiagCode::ModuleNotFound,
                            format!("wait_order: signal '{}' not found", name),
                            *line,
                            *col,
                        ));
                    }
                }
                let failure = match fail_stmt {
                    Some(s) => {
                        vec![self.elaborate_stmt(s, signal_map, known_modules, signals)?]
                    }
                    None => vec![],
                };
                Ok(IrStmt::WaitOrder {
                    events: sig_ids,
                    failure_stmts: failure,
                })
            }
            Stmt::Fork {
                processes,
                join_type,
                label,
            } => {
                let mut ir_processes = Vec::new();
                for proc_stmt in processes {
                    let ir = self.elaborate_stmt(proc_stmt, signal_map, known_modules, signals)?;
                    ir_processes.push(vec![ir]);
                }
                let ir_join = match join_type {
                    JoinType::Join => IrJoinType::Join,
                    JoinType::JoinAny => IrJoinType::JoinAny,
                    JoinType::JoinNone => IrJoinType::JoinNone,
                };
                Ok(IrStmt::Fork {
                    processes: ir_processes,
                    join_type: ir_join,
                    label: *label,
                })
            }
            Stmt::RandCase { items } => {
                let new_items: Result<Vec<(IrExpr, Vec<IrStmt>)>, SimError> = items
                    .iter()
                    .map(|rc| {
                        let weight_expr = IrExpr::Const(LogicVec::from_u64(rc.weight, 32));
                        let body = self.elaborate_stmt_block(
                            &[*rc.stmt.clone()],
                            signal_map,
                            known_modules,
                            signals,
                        )?;
                        Ok((weight_expr, body))
                    })
                    .collect();
                Ok(IrStmt::RandCase { items: new_items? })
            }
            Stmt::RandSequence { productions } => {
                let mut ir_productions = Vec::new();
                for prod in productions {
                    let mut ir_items = Vec::new();
                    for item in &prod.items {
                        let weight_expr = if let Some(w) = item.weight {
                            IrExpr::Const(LogicVec::from_u64(w, 32))
                        } else {
                            IrExpr::Const(LogicVec::from_u64(1, 32))
                        };
                        let body = self.elaborate_stmt_block(
                            &[(*item.value).clone()],
                            signal_map,
                            known_modules,
                            signals,
                        )?;
                        ir_items.push((weight_expr, body));
                    }
                    ir_productions.push((prod.name, ir_items));
                }
                Ok(IrStmt::RandSequence {
                    productions: ir_productions,
                })
            }
        };
        // ── Akhir instrumentasi DBG_STMT: catat waktu per konstruk. ──
        if let Some(t0) = stmt_t0 {
            // AtomicU64/Ordering removed: unused
            thread_local! {
                static DBG_STMT_TIME: std::cell::RefCell<std::collections::HashMap<&'static str, (u64, u64)>> =
                    std::cell::RefCell::new(std::collections::HashMap::new());
            }
            let dt = t0.elapsed().as_nanos() as u64;
            DBG_STMT_TIME.with(|cell| {
                let mut m = cell.borrow_mut();
                let e = m.entry(stmt_kind).or_insert((0, 0));
                e.0 += 1;
                e.1 += dt;
            });
        }
        out
    }

    /// F27: event edge hierarkis (`@(posedge b.clk)` di blok prosedural) —
    /// bangun (base_sid, ClockEdge::*Hier(Symbol)) untuk member access pada
    /// port interface. Engine me-resolve Symbol via hier_signal_map saat
    /// meng-arm EventControl (normalize_event_sigs). None bila base BUKAN port
    /// interface (iface_type tanpa class_name) — pemanggil meneruskan error
    /// "cannot resolve signal" seperti perilaku lama.
    fn hier_event_edge(
        &self,
        expr: &Expr,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
        is_pos: bool,
    ) -> Option<(SignalId, ClockEdge)> {
        let hier_full = match expr {
            Expr::MemberAccess { obj, field } => Self::build_hier_name(obj, field.as_str()),
            _ => return None,
        };
        if hier_full.is_empty() {
            return None;
        }
        let base_sid = match expr {
            Expr::MemberAccess { obj, .. } => resolve_expr_signal(obj, signal_map),
            _ => None,
        };
        // Verifikasi base: port interface (signal iface_type tanpa class_name)
        // ATAU instance interface di module ini (`bus_if b(); ... @(posedge b.clk)`
        // di module yang sama). Bukan struct field biasa / vif variabel.
        let is_iface_port = base_sid
            .and_then(|sid| signals.get(sid))
            .map(|s| s.iface_type.is_some() && s.class_name.is_none())
            .unwrap_or(false);
        let is_iface_inst = match expr {
            Expr::MemberAccess { obj, .. } => match obj.as_ref() {
                Expr::Ident { name, .. } => self.is_interface_instance(name.as_str()),
                _ => false,
            },
            _ => false,
        };
        if !is_iface_port && !is_iface_inst {
            return None;
        }
        let edge = if is_pos {
            ClockEdge::PosEdgeHier(Symbol::intern(&hier_full))
        } else {
            ClockEdge::NegEdgeHier(Symbol::intern(&hier_full))
        };
        // base_sid placeholder 0 hanya utk sigs tuple — normalize_event_sigs
        // menggantinya dgn SignalId nyata (resolve hier via hier_signal_map).
        Some((base_sid.unwrap_or(0), edge))
    }

    /// LANG-06: terjemahkan AST `Sequence` (SVA temporal) → `IrSequence`
    /// untuk evaluasi ber-clock oleh engine. Struktur 1:1 — Expr dievaluasi
    /// tiap cycle, Delay/DelayRange tunggu N cycle, Concat/Or/And/Repeat
    /// sesuai semantik sequence.
    fn elaborate_sequence(
        &self,
        seq: &mivon_ast::types::Sequence,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Result<mivon_ir::IrSequence, SimError> {
        use mivon_ast::types::Sequence;
        use mivon_ir::IrSequence;
        Ok(match seq {
            Sequence::Expr(e) => IrSequence::Expr(self.elaborate_expr(e, signal_map, signals)?),
            Sequence::Delay(n) => IrSequence::Delay(*n),
            Sequence::DelayRange(a, b) => IrSequence::DelayRange(*a, *b),
            Sequence::Concat(l, r) => IrSequence::Concat(
                Box::new(self.elaborate_sequence(l, signal_map, signals)?),
                Box::new(self.elaborate_sequence(r, signal_map, signals)?),
            ),
            Sequence::Or(l, r) => IrSequence::Or(
                Box::new(self.elaborate_sequence(l, signal_map, signals)?),
                Box::new(self.elaborate_sequence(r, signal_map, signals)?),
            ),
            Sequence::And(l, r) => IrSequence::And(
                Box::new(self.elaborate_sequence(l, signal_map, signals)?),
                Box::new(self.elaborate_sequence(r, signal_map, signals)?),
            ),
            Sequence::Repeat(s, n) => IrSequence::Repeat(
                Box::new(self.elaborate_sequence(s, signal_map, signals)?),
                *n,
            ),
            Sequence::GotoRepeat(s) => {
                IrSequence::GotoRepeat(Box::new(self.elaborate_sequence(s, signal_map, signals)?))
            }
            Sequence::GotoRepeatPlus(s) => IrSequence::GotoRepeatPlus(Box::new(
                self.elaborate_sequence(s, signal_map, signals)?,
            )),
            Sequence::Implication(ante, cons) => IrSequence::Implication(
                Box::new(self.elaborate_sequence(ante, signal_map, signals)?),
                Box::new(self.elaborate_sequence(cons, signal_map, signals)?),
            ),
        })
    }
}
