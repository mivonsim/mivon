use super::super::engine_utils::{
    edge_matches_abbrev, evaluate_string_method, is_mutating_string_method, sym_char_matches,
};

use super::super::SimulationEngine;

use crate::simulator::types::*;

use crate::simulator::value::*;

use mivon_ast::*;

use mivon_core::error::SimError;

use mivon_core::Symbol;

use crate::simulator::engine::eval::expr::clamp_queue_element_slice;
use crate::simulator::util::value::logicvec_to_string;
use crate::simulator::util::{is_signed_expr, sanitize_for_2state};
use mivon_ir::*;

use rand::Rng;

use std::collections::VecDeque;

// Evaluasi ekspresi dalam-dalam (rekursif).

impl SimulationEngine {
    pub(crate) fn evaluate_expr_deep(&mut self, expr: &IrExpr) -> Result<LogicVec, SimError> {
        match expr {
            IrExpr::Const(val) | IrExpr::RealConst(val) => Ok(val.clone()),
            IrExpr::FillLit(val) => Ok(LogicVec::fill(*val, 1)),
            IrExpr::Signal(id, _) => {
                let mut val = self.state.read_signal(*id).clone();
                // UPF power-aware: if signal's domain is OFF, force to X (or isolation clamp)
                if let Some(ref pi) = self.power_intent {
                    if pi.enabled {
                        if let Some(sig) = self.design.top.signals.get(*id) {
                            if pi.is_signal_powered_off(sig.name.as_str()) {
                                // Check for isolation cell: clamp to specified value instead of X
                                if let Some(clamp) = pi.get_isolation_clamp(sig.name.as_str()) {
                                    val = LogicVec::fill(clamp, val.width);
                                } else {
                                    val = LogicVec::fill(LogicVal::X, val.width);
                                }
                            }
                        }
                    }
                }
                sanitize_for_2state(&self.design.top.signals, *id, &mut val);
                Ok(val)
            }
            IrExpr::RangeSelect(sig_id, msb, lsb) => {
                let val = self.state.read_signal(*sig_id);
                let (start, end) = if *msb > *lsb {
                    (*lsb, *msb)
                } else {
                    (*msb, *lsb)
                };
                // Queue/dynamic array: `q[a:b]` = potongan ELEMEN (LRM §7.12.1) —
                // clamp ke size aktual (batas atas) & kosong bila indeks awal di
                // luar batas. Elaborator meng-encode elemen sebagai bit-range
                // ber-align `elem_width` (lihat `Expr::RangeSelect`). Gate
                // ALIGNMENT: rentang tak ber-align (mis. `+:`/`-:` yang TIDAK
                // valid pada queue, atau jalur fallback) TIDAK di-clamp —
                // biarkan jalur bit lama agar tak salah-decode.
                if let Some(sig) = self.design.top.signals.get(*sig_id) {
                    if sig.is_queue || sig.is_dynamic {
                        let ew = sig.elem_width.max(1);
                        if start % ew == 0 && end.saturating_add(1) % ew == 0 {
                            return Ok(clamp_queue_element_slice(val, sig.elem_width, start, end));
                        }
                    }
                }
                // Out-of-range select → bit luar batas X, bit dalam batas
                // tetap NILAI ASLI (LRM 1800 §11.5.1). Dulu seluruh hasil
                // X bila sebagian di luar batas — menghilangkan bit known-0
                // yang seharusnya mendominasi reduction (&(b[14:1]) pada
                // reg 2-bit harus 0, bukan X; ditemukan guided_fuzz
                // seed=111666772; emas + Icarus).
                let n = val.bits.len();
                if start > end || n == 0 {
                    let w = (end - start + 1).max(1);
                    return Ok(LogicVec::fill(LogicVal::X, w));
                }
                let w = end - start + 1;
                let mut bits = Vec::with_capacity(w);
                for i in start..=end {
                    bits.push(val.bits.get(i).copied().unwrap_or(LogicVal::X));
                }
                Ok(LogicVec { width: w, bits })
            }
            IrExpr::BitSelect(sig_id, idx) => {
                let val = self.state.read_signal(*sig_id);
                let bit = val.bits.get(*idx).copied().unwrap_or(LogicVal::X);
                Ok(LogicVec {
                    bits: vec![bit],
                    width: 1,
                })
            }
            IrExpr::ExprRangeSelect(inner, msb, lsb) => {
                let val = self.evaluate_expr(inner)?;
                let (start, end) = if *msb > *lsb {
                    (*lsb, *msb)
                } else {
                    (*msb, *lsb)
                };
                // Hasil method ber-queue (`q.unique()[a:b]`, `q.find with (…)[a:b]`):
                // potongan ELEMEN dgn clamping ke size aktual (LRM §7.12.1).
                // Gate ALIGNMENT (lihat arm RangeSelect): hanya rentang ber-align.
                if matches!(inner.as_ref(), IrExpr::MethodCall { .. }) {
                    if let Some(ew) = self.array_method_result_elem_width(inner) {
                        if ew > 0 && start % ew == 0 && end.saturating_add(1) % ew == 0 {
                            return Ok(clamp_queue_element_slice(&val, ew, start, end));
                        }
                    }
                }
                // Out-of-range select → bit luar batas X, bit dalam batas
                // tetap nilai asli (LRM §11.5.1 — sama dgn RangeSelect).
                if start > end {
                    let w = (end - start + 1).max(1);
                    return Ok(LogicVec::fill(LogicVal::X, w));
                }
                let w = end - start + 1;
                let mut bits = Vec::with_capacity(w);
                for i in start..=end {
                    bits.push(val.bits.get(i).copied().unwrap_or(LogicVal::X));
                }
                Ok(LogicVec { width: w, bits })
            }
            IrExpr::ExprBitSelect(inner, idx) => {
                let val = self.evaluate_expr(inner)?;
                let bit = val.bits.get(*idx).copied().unwrap_or(LogicVal::X);
                Ok(LogicVec {
                    bits: vec![bit],
                    width: 1,
                })
            }
            IrExpr::ExprPartSelect(inner, base_expr, width_expr) => {
                let val = self.evaluate_expr(inner)?;
                let base_lv = self.evaluate_expr(base_expr)?;
                let width = self.evaluate_expr(width_expr)?;
                let base_w = base_lv.width;
                let base = base_lv.to_u64() as usize;
                let width = width.to_u64() as usize;
                if width == 0 {
                    return Ok(LogicVec::new(1));
                }
                // LRM 1800 §11.5.1 + realita Icarus: indexed part-select
                // sebagian di luar batas → bit luar batas x, bit dalam
                // batas tetap nilai asli (`a[0 +: 6]` pada reg [3:0] =
                // xx1010). Dulu seluruh hasil x (ditemukan saat verifikasi
                // fix guided_fuzz seed=111666772).
                let mut bits = Vec::with_capacity(width);
                // Reinterpretasi base ter-wrap NEGATIF: hasil rewrite parser
                // `a[b -: ws]` → base = b-(ws-1) yang bisa wrap two's-
                // complement (mis. 0xFFFFFFFB @32 = -5). HANYA bentuk
                // Const/Sub yang direinterpretasi — base unsigned murni
                // (mis. reg 17-bit bernilai besar pada `a[b +: ws]`) tetap
                // unsigned sehingga seluruhnya OOB→X sesuai Icarus
                // (LRM §11.5.1; guided_fuzz partsel).
                let neg_ok = matches!(
                    base_expr.as_ref(),
                    IrExpr::Const(_) | IrExpr::BinaryOp(BinaryIrOp::Sub, ..)
                );
                let neg_base: i128 = if neg_ok
                    && base >= val.bits.len()
                    && base_w > 0
                    && base_w < 64
                    && ((base as u64) >> (base_w - 1)) & 1 == 1
                {
                    ((base as u64) as i64).wrapping_sub(1i64 << base_w) as i128
                } else {
                    base as i128
                };
                for k in 0..width {
                    let idx = neg_base + k as i128;
                    if idx >= 0 {
                        bits.push(val.bits.get(idx as usize).copied().unwrap_or(LogicVal::X));
                    } else {
                        bits.push(LogicVal::X);
                    }
                }
                Ok(LogicVec {
                    width: bits.len(),
                    bits,
                })
            }
            IrExpr::ArrayIndex {
                sig_id,
                index,
                elem_width,
            } => {
                let key_val = self.evaluate_expr(index)?;
                // Check if this is an associative array
                let sig_info = self.design.top.signals.get(*sig_id);
                if sig_info.map(|s| s.is_associative).unwrap_or(false) {
                    let assoc_map = self.assoc_data.entry(*sig_id).or_default();
                    if let Some(val) = assoc_map.get(&key_val) {
                        return Ok(val.clone());
                    }
                    return Ok(LogicVec::new(*elem_width));
                }
                // Baca slot LANGSUNG dari state (borrow) — jangan clone seluruh
                // array (1e9 bit/GB) utk mengambil elem_width bit (OOM).
                let idx = key_val.to_u64() as usize;
                let start = idx * elem_width;
                Ok(self.state.read_signal_slice(*sig_id, start, *elem_width))
            }
            IrExpr::Concat(exprs) => {
                // String concat (`{s1, s2}` / `{"a", s}`) mempertahankan urutan
                // operan kiri→kanan — string bukan bit-vector (IEEE 1800 §6.16.2).
                // Bit concat: operan source MSB-first → bangun LSB-first (rev)
                // karena `extend` menambahkan part sebagai bit rendah.
                let is_string_concat = exprs.iter().any(|e| match e {
                    IrExpr::String(_) => true,
                    IrExpr::Signal(id, _) => self
                        .design
                        .top
                        .signals
                        .get(*id)
                        .map(|s| s.is_string)
                        .unwrap_or(false),
                    _ => false,
                });
                let mut result = LogicVec::new(0);
                if is_string_concat {
                    for e in exprs.iter() {
                        let part = self.evaluate_expr(e)?;
                        result = result.extend(&part);
                    }
                } else {
                    for e in exprs.iter().rev() {
                        let part = self.evaluate_expr(e)?;
                        result = result.extend(&part);
                    }
                }
                Ok(result)
            }
            IrExpr::Replicate(count, inner) => {
                let val = self.evaluate_expr(inner)?;
                let mut result = LogicVec::new(0);
                for _ in 0..*count {
                    result = result.extend(&val);
                }
                Ok(result)
            }
            // Bug #37: body dipindah ke `eval_unary_op` (dipanggil dispatcher
            // `evaluate_expr_impl`) agar frame fungsi ini tidak dialokasikan
            // per level rekursi rantai ekspresi.
            IrExpr::UnaryOp(op, inner) => self.eval_unary_op(op, inner),
            // Bug #37: body dipindah ke `eval_binary_op` (dipanggil dispatcher
            // `evaluate_expr_impl`) agar frame fungsi ini tidak dialokasikan
            // per level rekursi rantai ekspresi.
            IrExpr::BinaryOp(op, lhs, rhs) => self.eval_binary_op(op, lhs, rhs),
            IrExpr::Cond(cond, true_expr, false_expr) => {
                let cval = self.evaluate_expr(cond)?;
                let tv = self.evaluate_expr(true_expr)?;
                let fv = self.evaluate_expr(false_expr)?;
                let w = tv.width.max(fv.width);
                let tv = if tv.width < w { tv.resize(w) } else { tv };
                let fv = if fv.width < w { fv.resize(w) } else { fv };
                match cval.to_bool() {
                    Some(true) => Ok(tv),
                    Some(false) => Ok(fv),
                    // IEEE 1800-2017 §11.4.11: kondisi unknown/z → hasil
                    // kombinasi bitwise per Tabel 11-22 (bit kedua-branch
                    // sama → nilai itu; berbeda/x/z → X). Sebelumnya jatuh ke
                    // cabang else (perilaku if-statement §12.4) — salah untuk
                    // operator kondisional: `x ? a : b` harus menghasilkan X,
                    // bukan b (ditemukan probe p04 ternary-x).
                    None => {
                        let mut bits = Vec::with_capacity(w);
                        for i in 0..w {
                            let out = match (tv.bits.get(i), fv.bits.get(i)) {
                                (Some(LogicVal::Zero), Some(LogicVal::Zero)) => LogicVal::Zero,
                                (Some(LogicVal::One), Some(LogicVal::One)) => LogicVal::One,
                                _ => LogicVal::X,
                            };
                            bits.push(out);
                        }
                        Ok(LogicVec { bits, width: w })
                    }
                }
            }
            IrExpr::Signed(inner) => self.evaluate_expr(inner),
            IrExpr::String(s) => {
                let mut bits = Vec::with_capacity(s.len() * 8);
                for c in s.chars() {
                    let byte = c as u8;
                    for i in 0..8 {
                        bits.push(if (byte >> i) & 1 == 1 {
                            LogicVal::One
                        } else {
                            LogicVal::Zero
                        });
                    }
                }
                Ok(LogicVec {
                    width: bits.len(),
                    bits,
                })
            }
            IrExpr::SysFunc {
                name,
                args,
                line,
                col,
            } => self.eval_sysfunc(name, args, *line, *col),
            IrExpr::NewCall { class_name, args } => {
                let arg_vals: Vec<LogicVec> = args
                    .iter()
                    .map(|a| self.evaluate_expr(a))
                    .collect::<Result<_, _>>()?;
                // Check if this is a covergroup instantiation
                let is_cg = self
                    .design
                    .covergroups
                    .iter()
                    .any(|c| c.name == *class_name);
                let effective_name = if is_cg {
                    format!("__covergroup_{}", class_name)
                } else if let Some(override_type) =
                    self.factory_type_overrides.get(class_name.as_str())
                {
                    override_type.to_string()
                } else {
                    class_name.to_string()
                };
                let obj_id = self.state.alloc_object(Symbol::intern(&effective_name));
                if class_name == "__mailbox" {
                    self.mailbox_queues.insert(obj_id, VecDeque::new());
                    // LANG-24: `new(bound)` — simpan batas kapasitas bila argumen
                    // pertama diberikan (bounded mode). Absen = unbounded.
                    if let Some(bound) = arg_vals.first() {
                        let b = bound.to_u64() as usize;
                        if b > 0 {
                            self.mailbox_bounds.insert(obj_id, b);
                        }
                    }
                } else if class_name == "__semaphore" {
                    let init = if !arg_vals.is_empty() {
                        arg_vals[0].to_u64() as u32
                    } else {
                        0
                    };
                    self.semaphore_counts.insert(obj_id, init);
                } else if is_cg {
                    // Auto-sample covergroup immediately on new() — VERIF-28:
                    // instance obj id diteruskan utk per-instance tracking.
                    self.sample_covergroup(class_name.as_str(), Some(obj_id))?;
                } else if !class_name.is_empty() {
                    if let Some(cls) = self.design.classes.get(class_name) {
                        if let Some(obj) = self.state.get_object_mut(obj_id) {
                            for field in &cls.fields {
                                obj.fields
                                    .entry(field.name)
                                    .or_insert_with(|| LogicVec::from_u64(0, field.width));
                            }
                        }
                    }
                    if self.is_uvm_object_hierarchy(class_name.as_str()) {
                        self.uvm_object_data
                            .entry(obj_id)
                            .or_insert_with(|| UvmObjectData {
                                name: String::new(),
                            });
                    }
                    if self.is_uvm_analysis_port_hierarchy(class_name.as_str()) {
                        let pname = if !arg_vals.is_empty() {
                            logicvec_to_string(&arg_vals[0])
                        } else {
                            String::new()
                        };
                        self.uvm_analysis_port_data
                            .entry(obj_id)
                            .or_insert_with(|| UvmAnalysisPortData {
                                connections: Vec::new(),
                                name: pname.clone(),
                            });
                        self.uvm_object_data
                            .entry(obj_id)
                            .or_insert_with(|| UvmObjectData { name: pname });
                    }
                    if self.is_uvm_analysis_imp_hierarchy(class_name.as_str()) {
                        let pname = if !arg_vals.is_empty() {
                            logicvec_to_string(&arg_vals[0])
                        } else {
                            String::new()
                        };
                        let parent_obj = arg_vals.get(1).map(|a| a.to_u64() as ObjId).unwrap_or(0);
                        self.uvm_analysis_imp_data.entry(obj_id).or_insert_with(|| {
                            UvmAnalysisImpData {
                                parent: if parent_obj != 0 {
                                    Some(parent_obj)
                                } else {
                                    None
                                },
                                name: pname.clone(),
                            }
                        });
                        self.uvm_object_data
                            .entry(obj_id)
                            .or_insert_with(|| UvmObjectData { name: pname });
                    }
                    if self.is_uvm_component_hierarchy(class_name.as_str()) {
                        let name = logicvec_to_string(&arg_vals[0]);
                        let parent_obj = arg_vals.get(1).map(|a| a.to_u64() as ObjId).unwrap_or(0);
                        self.uvm_object_data
                            .insert(obj_id, UvmObjectData { name: name.clone() });
                        let mut cd = UvmComponentData {
                            parent: None,
                            children: Vec::new(),
                            report_verbosity: crate::simulator::engine::uvm::object::UVM_MEDIUM,
                        };
                        if parent_obj != 0 {
                            cd.parent = Some(parent_obj);
                            if let Some(pd) = self.uvm_component_data.get_mut(&parent_obj) {
                                pd.children.push(obj_id);
                            }
                        }
                        self.uvm_component_data.insert(obj_id, cd);
                    }
                    // F24: guard hierarchy UVM di jalur IR (module initial) —
                    // helper sama dengan jalur AST (F21-F24). Builtin UVM punya
                    // `methods: vec![]` → find_method_in_hierarchy("new") gagal
                    // → data tak pernah di-insert. Tanpa ini `drv = new(...)`
                    // di module initial membuat driver tanpa uvm_driver_data.
                    if self.uvm_needs_new_dispatch(class_name.as_str()) {
                        self.execute_method(obj_id, "new", &arg_vals)?;
                    }
                }
                Ok(LogicVec::from_u64(obj_id as u64, 64))
            }
            IrExpr::This => {
                if let Some(obj_id) = self.current_this {
                    Ok(LogicVec::from_u64(obj_id as u64, 64))
                } else {
                    Err(self.diag_error(
                        mivon_core::diagnostics::DiagCode::NullHandle,
                        "'this' used outside of class method",
                    ))
                }
            }
            IrExpr::MethodCall {
                obj,
                method,
                args,
                with_clause,
            } => {
                // LANG-33: `obj.<constraint_block>.constraint_mode(0/1)` —
                // set/query mode constraint block (IEEE 1800-2017 §18.5.12).
                // Di-intercept SEBELUM evaluasi obj (field block bukan data
                // field — evaluasi sebagai MemberAccess akan error).
                if method.as_str() == "constraint_mode" {
                    if let IrExpr::MemberAccess { obj: inner, field } = obj.as_ref() {
                        let obj_val = self.evaluate_expr(inner)?;
                        let obj_id = obj_val.to_u64() as ObjId;
                        // LANG-32: block STATIC — constraint_mode() berlaku
                        // global untuk SEMUA instance class (§18.5.10), jadi
                        // set/query di static_constraint_modes (key class+block).
                        let class_sym = self
                            .state
                            .objects
                            .get(obj_id)
                            .map(|o| o.class_name)
                            .unwrap_or(Symbol::EMPTY);
                        let is_static = self
                            .design
                            .classes
                            .get(&class_sym)
                            .map(|cd| cd.constraints.iter().any(|(bn, st, _)| bn == field && *st))
                            .unwrap_or(false);
                        if let Some(arg) = args.first() {
                            let mode = self.evaluate_expr(arg)?.to_u64() != 0;
                            if is_static {
                                self.static_constraint_modes
                                    .insert((class_sym, *field), mode);
                            } else {
                                self.constraint_modes.insert((obj_id, *field), mode);
                            }
                            return Ok(LogicVec::from_u64(1, 1));
                        }
                        // Tanpa argumen: query mode saat ini (default enabled).
                        let mode =
                            self.constraint_block_enabled(obj_id, class_sym, *field, is_static);
                        return Ok(LogicVec::from_u64(if mode { 1 } else { 0 }, 1));
                    }
                }
                if let IrExpr::String(s) = obj.as_ref() {
                    // LANG-54: psprintf — format spec utk arg IR full
                    // (%d/%f/%t via format_display).
                    if method.as_str() == "psprintf" {
                        return self.psprintf_string(s.as_str(), args);
                    }
                    let arg_vals: Vec<LogicVec> = args
                        .iter()
                        .map(|a| self.evaluate_expr(a))
                        .collect::<Result<_, _>>()?;
                    let result = evaluate_string_method(s.as_str(), method.as_str(), &arg_vals)?;
                    return Ok(result);
                }
                if let IrExpr::Signal(id, _) = obj.as_ref() {
                    let is_string = self
                        .design
                        .top
                        .signals
                        .get(*id)
                        .map(|sig| sig.is_string)
                        .unwrap_or(false);
                    if is_string {
                        let lv = self.state.read_signal(*id);
                        let s = logicvec_to_string(lv);
                        // LANG-54: psprintf — receiver string = format spec.
                        if method.as_str() == "psprintf" {
                            return self.psprintf_string(s.as_str(), args);
                        }
                        let arg_vals: Vec<LogicVec> = args
                            .iter()
                            .map(|a| self.evaluate_expr(a))
                            .collect::<Result<_, _>>()?;
                        let result = evaluate_string_method(&s, method.as_str(), &arg_vals)?;
                        // Method MUTATING (itoa/hextoa/bintoa/octtoa/putc/
                        // realtoa) — write-back hasil ke receiver string.
                        if is_mutating_string_method(method.as_str()) {
                            self.state.write_signal(*id, result.clone());
                        }
                        return Ok(result);
                    }
                    if let Some(sig) = self.design.top.signals.get(*id) {
                        if let Some(ref cn) = sig.class_name {
                            let is_arr = sig.is_dynamic || sig.is_queue;
                            if !is_arr && !sig.is_string {
                                // Check if this class_name matches a covergroup or class
                                let is_cg = self.design.covergroups.iter().any(|c| c.name == *cn);
                                if is_cg || self.design.classes.contains_key(cn) {
                                    let obj_val = self.state.read_signal(*id);
                                    let obj_id = obj_val.to_u64() as ObjId;
                                    if obj_id == 0
                                        && !self.state.objects.is_empty()
                                        && self.state.objects[0].class_name.is_empty()
                                    {
                                        let class_for_obj = if is_cg {
                                            format!("__covergroup_{}", cn)
                                        } else {
                                            cn.to_string()
                                        };
                                        let new_id =
                                            self.state.alloc_object(Symbol::intern(&class_for_obj));
                                        self.state.write_signal(
                                            *id,
                                            LogicVec::from_u64(new_id as u64, 64),
                                        );
                                        let arg_vals: Vec<LogicVec> = args
                                            .iter()
                                            .map(|a| self.evaluate_expr(a))
                                            .collect::<Result<_, _>>()?;
                                        return self.execute_method(
                                            new_id,
                                            method.as_str(),
                                            &arg_vals,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    let is_arr = self
                        .design
                        .top
                        .signals
                        .get(*id)
                        // Associative array juga punya method (`num`, `exists`,
                        // `delete`, `first`, `next`) — PRA-FIX hanya dynamic/
                        // queue yang masuk, sehingga `m.num()` jatuh ke
                        // "cannot call method on unknown class".
                        .map(|s| s.is_dynamic || s.is_queue || s.is_associative)
                        .unwrap_or(false);
                    if is_arr {
                        let sig_info = self
                            .design
                            .top
                            .signals
                            .get(*id)
                            .cloned()
                            .unwrap_or_default();
                        return self.evaluate_array_method(
                            *id,
                            &sig_info,
                            method.as_str(),
                            args,
                            with_clause.as_deref(),
                        );
                    }
                }
                // Method array BERTAUT pada hasil temporer (`q.unique().size()`,
                // `q.find with (…) .sum()`): receiver `obj` adalah MethodCall
                // yang menghasilkan queue. Evaluasi hasil dalam, simpan ke slot
                // scratch (state-only, LIFO), lalu dispatch method luar lewat
                // `evaluate_array_method` yang sama (membaca receiver via
                // `read_signal`). PRA-FIX jatuh ke arm objek-handle → RT0001
                // "cannot call method 'size' on object with unknown class".
                if matches!(obj.as_ref(), IrExpr::MethodCall { .. }) {
                    if let Some(ew) = self.array_method_result_elem_width(obj) {
                        if ew > 0 {
                            let inner = self.evaluate_expr(obj)?;
                            let scratch_id = self.state.push_scratch_signal(inner);
                            let scratch_sig = SignalInfo {
                                elem_width: ew,
                                is_queue: true,
                                ..Default::default()
                            };
                            let r = self.evaluate_array_method(
                                scratch_id,
                                &scratch_sig,
                                method.as_str(),
                                args,
                                with_clause.as_deref(),
                            );
                            self.state.pop_scratch_signal();
                            return r;
                        }
                    }
                }
                // F36: method call pada instance interface / hier instance yang
                // tidak punya method tersimulasi (`clk_if.set_period_ps(...)`,
                // `sck_clk.set_active()`) — receiver berupa HierRef yang tidak
                // resolve ke signal → no-op (return 0). Interface method DV
                // tidak di-model.
                if let IrExpr::HierRef(name) = obj.as_ref() {
                    if self.find_signal(name.as_str()).is_none() {
                        let _: Vec<LogicVec> = args
                            .iter()
                            .map(|a| self.evaluate_expr(a))
                            .collect::<Result<_, _>>()?;
                        return Ok(LogicVec::from_u64(0, 1));
                    }
                }
                let obj_val = self.evaluate_expr(obj)?;
                let obj_id = obj_val.to_u64() as ObjId;
                let arg_vals: Vec<LogicVec> = args
                    .iter()
                    .map(|a| self.evaluate_expr(a))
                    .collect::<Result<_, _>>()?;
                // Handle randomize() with inline constraint
                if method == "randomize" && with_clause.is_some() {
                    let class_name = self
                        .state
                        .get_object(obj_id)
                        .map(|o| o.class_name)
                        .unwrap_or_default();
                    return self.execute_randomize_with(
                        obj_id,
                        class_name.as_str(),
                        with_clause.as_deref(),
                    );
                }
                let result = self.execute_method(obj_id, method.as_str(), &arg_vals)?;
                Ok(result)
            }
            IrExpr::MemberAccess { obj, field } => {
                let obj_val = self.evaluate_expr(obj)?;
                let obj_id = obj_val.to_u64() as ObjId;
                // Handle OOB (stale id) → null default, bukan error (konsisten
                // dgn jalur AST; sim tidak boleh abort utk bug handle).
                let Some(obj_data) = self.state.get_object(obj_id) else {
                    return Ok(LogicVec::new(1));
                };
                let val = obj_data
                    .fields
                    .get(field)
                    .cloned()
                    .unwrap_or_else(|| LogicVec::new(1));
                Ok(val)
            }
            IrExpr::DpiCall {
                name,
                args,
                return_width,
            } => self.evaluate_dpi_call(name.as_str(), args, *return_width),
            IrExpr::HierRef(name) => {
                // Local frame dulu: `item` (iterator `with` clause array
                // method, LRM 1800 §7.12.1) di-push evaluator ke
                // `method_locals` sebelum mengevaluasi clause.
                if let Some(v) = self.get_local(name.as_str()) {
                    return Ok(v);
                }
                if let Some(sig_id) = self.find_signal(name.as_str()) {
                    let mut val = self.state.read_signal(sig_id).clone();
                    sanitize_for_2state(&self.design.top.signals, sig_id, &mut val);
                    Ok(val)
                } else if let Some((sig_id, msb, lsb)) =
                    self.resolve_hier_struct_field(name.as_str())
                {
                    let mut val = self.state.read_signal(sig_id).clone();
                    sanitize_for_2state(&self.design.top.signals, sig_id, &mut val);
                    let w = msb - lsb + 1;
                    let mut out = LogicVec::new(w);
                    for i in 0..w {
                        let bit = val.bits.get(lsb + i).copied().unwrap_or(LogicVal::X);
                        if i < out.bits.len() {
                            out.bits[i] = bit;
                        }
                    }
                    Ok(out)
                } else {
                    // Lokasi: posisi terekam terakhir; bila kosong (ekspresi
                    // IR HierRef tanpa posisi) → cari baris yang memuat nama
                    // (segmen terakhir) sbg fallback — diagnostik runtime
                    // wajib ber-lokasi (hakim LRM SV-SYN-DIAG-001).
                    let (mut l, c) = self.cur_src_pos();
                    if l == 0 {
                        let leaf = name
                            .as_str()
                            .rsplit('.')
                            .next()
                            .unwrap_or(name.as_str())
                            .to_string();
                        l = self.find_source_line_containing(&leaf);
                    }
                    Err(self.diag_error_at(
                        mivon_core::diagnostics::DiagCode::NullHandle,
                        format!("hierarchical signal '{}' not found", name),
                        l,
                        c,
                    ))
                }
            }
            IrExpr::InsideRange { expr, lo, hi } => {
                let val = self.evaluate_expr(expr)?;
                let lo_v = self.evaluate_expr(lo)?;
                let hi_v = self.evaluate_expr(hi)?;
                let v = val.to_u64();
                if v >= lo_v.to_u64() && v <= hi_v.to_u64() {
                    Ok(LogicVec::from_u64(1, 1))
                } else {
                    Ok(LogicVec::from_u64(0, 1))
                }
            }
            IrExpr::Inside { expr, list } => {
                let val = self.evaluate_expr(expr)?;
                for item in list {
                    // Range inside `{[a:b]}` — periksa lo <= val <= hi.
                    if let IrExpr::InsideRange { lo, hi, .. } = item {
                        let lo_v = self.evaluate_expr(lo)?;
                        let hi_v = self.evaluate_expr(hi)?;
                        let v = val.to_u64();
                        let lo_u = lo_v.to_u64();
                        let hi_u = hi_v.to_u64();
                        if v >= lo_u && v <= hi_u {
                            return Ok(LogicVec::from_u64(1, 1));
                        }
                        continue;
                    }
                    let item_val = self.evaluate_expr(item)?;
                    // Normalisasi lebar sebelum case_eq: `a[7:0] inside {20}`
                    // (8-bit vs literal 32-bit) — bits tidak sama walau nilai
                    // sama tanpa resize (sama seperti evaluator AST F12).
                    let w = val.width.max(item_val.width);
                    let eq = val.resize(w).case_eq(&item_val.resize(w));
                    if eq == LogicVec::from_u64(1, 1) {
                        return Ok(LogicVec::from_u64(1, 1));
                    }
                }
                Ok(LogicVec::from_u64(0, 1))
            }
            IrExpr::Dist { expr: _expr, items } => {
                // Dist expression in randomize context: use weighted random selection
                if self.current_method == Some(Symbol::intern("randomize")) {
                    let total_weight: i64 = items
                        .iter()
                        .map(|item| {
                            let count = match (item.range_lo, item.range_hi) {
                                (Some(lo), Some(hi)) if hi >= lo => (hi - lo + 1).max(1),
                                _ => 1,
                            };
                            match item.weight_type {
                                DistWeightType::Item => item.weight * count,
                                DistWeightType::Range => item.weight,
                            }
                        })
                        .sum();
                    if total_weight > 0 {
                        let r = (self.rng.gen::<u64>() % total_weight as u64) as i64;
                        let mut cumulative = 0i64;
                        for item in items {
                            let count = match (item.range_lo, item.range_hi) {
                                (Some(lo), Some(hi)) if hi >= lo => (hi - lo + 1).max(1),
                                _ => 1,
                            };
                            let step = match item.weight_type {
                                DistWeightType::Item => item.weight * count,
                                DistWeightType::Range => item.weight,
                            };
                            cumulative += step;
                            if r < cumulative {
                                let v = match (item.range_lo, item.range_hi) {
                                    (Some(lo), Some(hi)) if hi >= lo => {
                                        lo + (self.rng.gen::<u64>() % ((hi - lo + 1) as u64)) as i64
                                    }
                                    (Some(v), _) | (_, Some(v)) => v,
                                    _ => 0i64,
                                };
                                return Ok(LogicVec::from_u64(v as u64, 32));
                            }
                        }
                    }
                }
                Ok(LogicVec::from_u64(1, 1))
            }
            IrExpr::Cast { width, expr } => {
                let val = self.evaluate_expr(expr)?;
                // Size-cast mempertahankan signedness operand (LRM §6.24.1):
                // widening operand SIGNED → sign-extend; unsigned → zero-extend.
                // Dulu selalu `resize` (zero-extend) → `sn + 1` (sn signed
                // [7:0]) mem-bungkus operand jadi Cast{32} 0x000000FC → Add
                // jadi 253 padahal -3 (probe q15).
                if *width > val.width && is_signed_expr(expr, &self.design.top.signals) {
                    let msb = val.bits.last().copied().unwrap_or(LogicVal::Zero);
                    let mut out = val;
                    out.bits.resize(*width, msb);
                    out.width = *width;
                    Ok(out)
                } else {
                    Ok(val.resize(*width))
                }
            }
            IrExpr::StreamingConcat {
                op,
                slice_size,
                slices,
            } => {
                let mut vals = Vec::new();
                for sl in slices {
                    vals.push(self.evaluate_expr(sl)?);
                }
                // Bit stream MSB-first: `bits` LSB-first → balik.
                let msb_first: Vec<LogicVal> = vals
                    .iter()
                    .flat_map(|v| v.bits.iter().rev().copied())
                    .collect();
                let slen = slice_size.unwrap_or(1);
                if slen == 0 {
                    return Err(self.diag_error(
                        mivon_core::diagnostics::DiagCode::MemoryOutOfBounds,
                        "streaming slice size must be > 0",
                    ));
                }
                // LRM 1800 §11.4.14: `>>` pack slice urutan sama (identitas
                // utk packed); `<<` balik urutan slice, bit dalam slice tetap.
                let packed_msb: Vec<LogicVal> = if op == ">>" {
                    msb_first
                } else {
                    msb_first
                        .chunks(slen)
                        .rev()
                        .flat_map(|c| c.iter().copied())
                        .collect()
                };
                let result: Vec<LogicVal> = packed_msb.into_iter().rev().collect();
                Ok(LogicVec {
                    width: result.len(),
                    bits: result,
                })
            }
            IrExpr::UdpLookup { udp_name, args } => {
                let udp = self
                    .design
                    .udp_defs
                    .iter()
                    .find(|u| u.name == *udp_name)
                    .cloned()
                    .ok_or_else(|| format!("UDP '{}' not found", udp_name))?;
                let arg_vals: Vec<LogicVec> = args
                    .iter()
                    .map(|a| self.evaluate_expr(a))
                    .collect::<Result<_, _>>()?;

                // Get previous arg values for edge detection
                let prev_vals = self.udp_prev_args.get(udp_name);
                let current_bits: Vec<LogicVal> = arg_vals
                    .iter()
                    .map(|v| v.bits.first().copied().unwrap_or(LogicVal::X))
                    .collect();
                let prev_bits: Option<Vec<LogicVal>> = prev_vals.map(|pv| {
                    pv.iter()
                        .map(|v| v.bits.first().copied().unwrap_or(LogicVal::X))
                        .collect()
                });

                // Scan table entries for first match
                'table: for entry in &udp.table {
                    for (i, sym) in entry.inputs.iter().enumerate() {
                        let bit = current_bits.get(i).copied().unwrap_or(LogicVal::X);
                        let matched = match sym {
                            UdpSymbol::Zero => bit == LogicVal::Zero,
                            UdpSymbol::One => bit == LogicVal::One,
                            UdpSymbol::X => bit == LogicVal::X,
                            UdpSymbol::DontCare => true,
                            UdpSymbol::Edge(edge_str) => {
                                // Edge detection: compare prev vs current
                                if let Some(ref pb) = prev_bits {
                                    let prev_bit = pb.get(i).copied().unwrap_or(LogicVal::X);
                                    let chars: Vec<char> = edge_str.chars().collect();
                                    if chars.len() == 2 {
                                        sym_char_matches(chars[0], prev_bit)
                                            && sym_char_matches(chars[1], bit)
                                    } else {
                                        // Abbreviated edge: r, f, p, n, *
                                        edge_matches_abbrev(edge_str.as_str(), prev_bit, bit)
                                    }
                                } else {
                                    // No previous value — can't detect edge
                                    false
                                }
                            }
                            UdpSymbol::NoChange => true,
                        };
                        if !matched {
                            continue 'table;
                        }
                    }
                    // All inputs matched — determine output
                    let result = match &entry.output {
                        UdpSymbol::Zero => LogicVec::fill(LogicVal::Zero, 1),
                        UdpSymbol::One => LogicVec::fill(LogicVal::One, 1),
                        UdpSymbol::X => LogicVec::fill(LogicVal::X, 1),
                        UdpSymbol::DontCare => LogicVec::fill(LogicVal::X, 1),
                        UdpSymbol::NoChange => {
                            // For sequential UDP, return the current output value (last arg = state)
                            arg_vals
                                .last()
                                .cloned()
                                .unwrap_or(LogicVec::fill(LogicVal::X, 1))
                        }
                        UdpSymbol::Edge(s) => {
                            let v = s
                                .chars()
                                .last()
                                .map(|c| match c {
                                    '0' => LogicVal::Zero,
                                    '1' => LogicVal::One,
                                    _ => LogicVal::X,
                                })
                                .unwrap_or(LogicVal::X);
                            LogicVec::fill(v, 1)
                        }
                    };
                    // Store current arg values for next evaluation
                    self.udp_prev_args.insert(*udp_name, arg_vals.clone());
                    return Ok(result);
                }
                // No match — return X (or retain current value for sequential)
                let result = if udp.is_sequential {
                    arg_vals
                        .last()
                        .cloned()
                        .unwrap_or(LogicVec::fill(LogicVal::X, 1))
                } else {
                    LogicVec::fill(LogicVal::X, 1)
                };
                self.udp_prev_args.insert(*udp_name, arg_vals.clone());
                Ok(result)
            }
            IrExpr::FuncCall { func_name, args } => {
                // F35: dispatch ke helper runtime function bersama — dipakai
                // juga oleh jalur AST (ast.rs) sehingga pemanggilan REKURSIF
                // di dalam body function (yang dieksekusi via AST eval) tetap
                // mengenali module function. Sebelumnya jalur AST fallback
                // → RT9003 "unknown function" → hasil 0 (siluman).
                let arg_vals: Vec<LogicVec> = args
                    .iter()
                    .map(|a| self.evaluate_expr(a))
                    .collect::<Result<_, _>>()?;
                self.execute_module_function_call(func_name, &arg_vals)
            }
            IrExpr::VifBinding { instance_name } => {
                // Look up the instance in the signal hierarchy
                // Find the first signal belonging to this instance and return its SignalId as binding handle
                let mut binding_handle: Option<usize> = None;
                let prefix = format!("{instance_name}.");
                for (sid, sig) in self.design.top.signals.iter().enumerate() {
                    if sig.name.starts_with(&prefix) || sig.name == *instance_name {
                        binding_handle = Some(sid);
                        break;
                    }
                }
                if let Some(handle) = binding_handle {
                    return Ok(LogicVec::from_u64(handle as u64, 64));
                }
                // Fallback: match instance name as any path component: top.instance.sig
                let target = instance_name.as_str();
                for (sid, sig) in self.design.top.signals.iter().enumerate() {
                    let parts: Vec<&str> = sig.name.as_str().split('.').collect();
                    if parts.contains(&target) {
                        binding_handle = Some(sid);
                        break;
                    }
                }
                match binding_handle {
                    Some(handle) => Ok(LogicVec::from_u64(handle as u64, 64)),
                    None => Ok(LogicVec::fill(LogicVal::X, 64)),
                }
            }
            IrExpr::VirtualIfaceAccess {
                vif_name,
                field,
                field_width,
            } => {
                // Find the vif signal and read its binding handle (SignalId of a signal in the bound instance)
                let mut result = LogicVec::fill(LogicVal::X, *field_width);
                for (sid, sig) in self.design.top.signals.iter().enumerate() {
                    if sig.iface_type.is_some() && sig.name == *vif_name {
                        let binding_val = self.state.read_signal(sid);
                        let handle = binding_val.to_u64() as usize;
                        if handle > 0 && handle < self.design.top.signals.len() {
                            // Bound — extract instance path from the bound signal's name
                            let bound_sig_name = self
                                .design
                                .top
                                .signals
                                .get(handle)
                                .map(|s| s.name.as_str())
                                .unwrap_or("<out-of-bounds>");
                            // Strip the signal name to get instance path: top.inst.sig -> top.inst
                            if let Some(dot_pos) = bound_sig_name.rfind('.') {
                                let inst_path = &bound_sig_name[..dot_pos];
                                let sig_key = format!("{}.{}", inst_path, field);
                                if let Some(&field_sid) =
                                    self.design.hier_signal_map.get(&Symbol::intern(&sig_key))
                                {
                                    result = self.state.read_signal(field_sid).clone();
                                }
                            }
                        }
                        break;
                    }
                }
                Ok(result)
            }
            // `i++` / `++i` (LRM 1800 §11.4.1): baca nilai operand, tulis
            // balik ±1 ke lvalue yang sama (side-effect), hasil = nilai baru
            // (prefix) atau nilai lama (postfix).
            IrExpr::IncDec { read, lv, inc, pre } => {
                let old = self.evaluate_expr(read)?;
                let one = LogicVec::from_u64(1, old.width);
                let new = eval_binary(
                    if *inc {
                        BinaryIrOp::Add
                    } else {
                        BinaryIrOp::Sub
                    },
                    &old,
                    &one,
                );
                self.write_lvalue(lv, new.clone(), true)?;
                if *pre {
                    Ok(new)
                } else {
                    Ok(old)
                }
            }
        }
    }
}
