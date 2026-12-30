use super::*;

impl SimulationEngine {
    pub(crate) fn evaluate_stmt_block(&mut self, stmts: &[IrStmt]) -> Result<(), SimError> {
        for (i, stmt) in stmts.iter().enumerate() {
            if self.fatal_hit {
                return Ok(());
            }
            if self.disable_pending.is_some() {
                return Ok(());
            }
            if self.control_flow.is_some() {
                return Ok(());
            }
            // Line coverage: record every statement execution
            // Clone pname first to avoid borrow conflict with self.record_line_hit
            if self.coverage_enabled {
                if let Some(pname) = self.current_process_name.clone() {
                    self.record_line_hit(stmt, &pname);
                }
            }
            match stmt {
                IrStmt::BlockingAssign { lhs, rhs, delay } => {
                    if !self.is_forced(lhs) {
                        // Intra-assignment delay di konteks zero-time (fungsi/
                        // task body non-suspend) tidak bisa di-suspend — apply
                        // segera (konstruk ilegal di fungsi; fallback aman).
                        let _ = delay;
                        // JIT-01 Stage 2: try statement-level JIT for blocking assign
                        if self.use_jit_stmt {
                            if let Ok(used) = self.try_jit_stmt_blocking_assign(lhs, rhs) {
                                if used {
                                    continue; // JIT executed, skip interpreted path
                                }
                            }
                        }
                        let val = self.eval_assign_rhs(rhs, lhs)?;
                        self.write_lvalue(lhs, val, true)?;
                    }
                }
                IrStmt::NonBlockingAssign { lhs, rhs, delay } => {
                    if !self.is_forced(lhs) {
                        let _ = delay;
                        let val = self.eval_assign_rhs(rhs, lhs)?;
                        self.push_nba_pending(lhs.clone(), val);
                    }
                }
                IrStmt::Force { lvalue, rhs } => {
                    // LRM §10.6.2: wire → restore; reg → keep forced.
                    if let Some(id) = self.signal_id_from_lvalue(lvalue) {
                        if !self.forced_signals.contains(&id) {
                            let is_wire = self
                                .design
                                .top
                                .signals
                                .get(id)
                                .map(|s| {
                                    matches!(
                                        s.kind,
                                        mivon_ir::SignalKind::Wire | mivon_ir::SignalKind::Logic
                                    )
                                })
                                .unwrap_or(false);
                            if is_wire {
                                if let Some(sig) = self.state.signals.get(id) {
                                    self.pre_force_values.insert(id, sig.clone());
                                }
                            }
                        }
                    }
                    let val = self.eval_assign_rhs(rhs, lvalue)?;
                    self.write_lvalue(lvalue, val, true)?;
                    if let Some(id) = self.signal_id_from_lvalue(lvalue) {
                        self.forced_signals.insert(id);
                    }
                }
                IrStmt::If {
                    cond,
                    true_branch: then_stmts,
                    false_branch: else_stmts,
                } => {
                    self.evaluate_if_stmt(cond, then_stmts, else_stmts)?;
                }
                IrStmt::Block { stmts: inner } => {
                    self.evaluate_block_stmt(inner)?;
                }
                IrStmt::NamedBlock {
                    name, stmts: inner, ..
                } => {
                    self.evaluate_named_block_stmt(*name, inner)?;
                }
                IrStmt::SysCall {
                    name,
                    args: ir_args,
                    line,
                    col,
                } => {
                    // F20: catat posisi syscall agar warning runtime punya lokasi.
                    self.set_cur_src_pos(*line, *col);
                    if name.is_empty() {
                        if let Some(IrExpr::SysFunc {
                            name: fn_name,
                            args: fn_args,
                            ..
                        }) = ir_args.first()
                        {
                            self.evaluate_syscall_stmt(
                                fn_name.as_str().trim_start_matches('$'),
                                fn_args,
                            )?;
                        }
                        continue;
                    }
                    self.evaluate_syscall_stmt(name.as_str(), ir_args)?;
                }
                IrStmt::SysFinish => {
                    self.running = false;
                    return Ok(());
                }
                IrStmt::Case {
                    case_type,
                    expr: case_expr,
                    items,
                    default,
                } => {
                    self.evaluate_case_stmt(case_type, case_expr, items, default)?;
                }
                IrStmt::Null => {}
                IrStmt::Assert {
                    cond,
                    pass_stmt,
                    fail_stmt,
                    clock_event,
                    disable_iff,
                    sequence,
                    line,
                    col,
                } => {
                    // F20: posisi assertion utk diagnostic file:line:col.
                    self.set_cur_src_pos(*line, *col);
                    let should_check = match clock_event {
                        Some(ref ce) => self.check_concurrent_clock_event(ce),
                        None => true,
                    };
                    if should_check {
                        let disabled = match disable_iff {
                            Some(ref di) => self.evaluate_expr(di)?.to_bool().unwrap_or(false),
                            None => false,
                        };
                        if !disabled && !self.assert_kill_all {
                            if let Some(seq) = &sequence {
                                // Concurrent assertion with temporal sequence:
                                // start a new attempt (same as evaluate_block_with_delay_fork).
                                self.sequence_attempts.push(SequenceAttempt {
                                    sequence: seq.clone(),
                                    cycles: 0,
                                    pass_stmt: pass_stmt.clone(),
                                    fail_stmt: fail_stmt.clone(),
                                    clock_event: clock_event.clone().unwrap(),
                                    line: *line,
                                    col: *col,
                                    ante_matched: None,
                                });
                                // VERIF-32: sequence coverage — attempt dimulai.
                                self.record_sequence_attempt(*line, *col);
                            } else {
                                let ok = self.evaluate_expr(cond)?.to_bool().unwrap_or(false);
                                // VERIF-27: assertion coverage metrics.
                                self.record_assertion(*line, *col, ok);
                                if ok {
                                    if !pass_stmt.is_empty() {
                                        self.evaluate_stmt_block(pass_stmt)?;
                                    }
                                } else {
                                    // F20: via DiagSink agar punya file:line:col.
                                    let (a_l, a_c) = self.cur_src_pos();
                                    let _ = self.diag_error_at(
                                        mivon_core::diagnostics::DiagCode::AssertionFailed,
                                        "assertion failed",
                                        a_l,
                                        a_c,
                                    );
                                    if !fail_stmt.is_empty() {
                                        self.evaluate_stmt_block(fail_stmt)?;
                                    }
                                }
                            }
                        }
                    }
                }
                // LANG-14: `expect (cond) else stmt` — jalur evaluate_stmt_block
                // (sama dengan Assert immediate, tanpa assert-off/disable).
                IrStmt::Expect {
                    cond,
                    pass_stmt,
                    fail_stmt,
                    line,
                    col,
                } => {
                    self.set_cur_src_pos(*line, *col);
                    let ok = self.evaluate_expr(cond)?.to_bool().unwrap_or(false);
                    // VERIF-27: assertion coverage metrics.
                    self.record_assertion(*line, *col, ok);
                    if ok {
                        if !pass_stmt.is_empty() {
                            self.evaluate_stmt_block(pass_stmt)?;
                        }
                    } else {
                        let (a_l, a_c) = self.cur_src_pos();
                        let _ = self.diag_error_at(
                            mivon_core::diagnostics::DiagCode::AssertionFailed,
                            "expect failed",
                            a_l,
                            a_c,
                        );
                        if !fail_stmt.is_empty() {
                            self.evaluate_stmt_block(fail_stmt)?;
                        }
                    }
                }
                IrStmt::Assume {
                    cond,
                    pass_stmt,
                    fail_stmt,
                    clock_event,
                    disable_iff,
                    sequence: _,
                    line,
                    col,
                } => {
                    // F20: posisi assumption utk diagnostic file:line:col.
                    self.set_cur_src_pos(*line, *col);
                    let should_check = match clock_event {
                        Some(ref ce) => self.check_concurrent_clock_event(ce),
                        None => true,
                    };
                    if should_check {
                        let disabled = match disable_iff {
                            Some(ref di) => self.evaluate_expr(di)?.to_bool().unwrap_or(false),
                            None => false,
                        };
                        if !disabled {
                            let ok = self.evaluate_expr(cond)?.to_bool().unwrap_or(false);
                            // VERIF-27: assumption violation = fail metric.
                            self.record_assertion(*line, *col, ok);
                            if ok {
                                if !pass_stmt.is_empty() {
                                    self.evaluate_stmt_block(pass_stmt)?;
                                }
                            } else {
                                // F20: via DiagSink agar punya file:line:col.
                                let (a_l, a_c) = self.cur_src_pos();
                                self.diag_warn_at(
                                    mivon_core::diagnostics::DiagCode::AssertionFailed,
                                    "assumption violated",
                                    a_l,
                                    a_c,
                                );
                                if !fail_stmt.is_empty() {
                                    self.evaluate_stmt_block(fail_stmt)?;
                                }
                            }
                        }
                    }
                }
                IrStmt::Cover {
                    cond,
                    pass_stmt,
                    clock_event,
                    disable_iff,
                    sequence: _,
                } => {
                    let should_check = match clock_event {
                        Some(ref ce) => self.check_concurrent_clock_event(ce),
                        None => true,
                    };
                    if should_check {
                        let disabled = match disable_iff {
                            Some(ref di) => self.evaluate_expr(di)?.to_bool().unwrap_or(false),
                            None => false,
                        };
                        if !disabled {
                            let ok = self.evaluate_expr(cond)?.to_bool().unwrap_or(false);
                            if ok {
                                // LANG-13: catat hit cover property ke
                                // cover_hits (key line:col).
                                let (cl, cc) = self.cur_src_pos();
                                let key = format!("cover@{}:{}", cl, cc);
                                let sym = Symbol::intern(&key);
                                *self.cover_hits.entry(sym).or_insert(0) += 1;
                                eprintln!("cover point hit");
                                if !pass_stmt.is_empty() {
                                    self.evaluate_stmt_block(pass_stmt)?;
                                }
                            }
                        }
                    }
                }
                IrStmt::Break => {
                    self.evaluate_break_stmt()?;
                    return Ok(());
                }
                IrStmt::Continue => {
                    self.evaluate_continue_stmt()?;
                    return Ok(());
                }
                IrStmt::LoopFor {
                    init,
                    cond,
                    step,
                    body,
                } => {
                    self.evaluate_loop_for_stmt(init, cond, step, body)?;
                }
                IrStmt::LoopWhile { cond, body } => {
                    self.evaluate_loop_while_stmt(cond, body)?;
                }
                IrStmt::LoopDoWhile { cond, body } => {
                    self.evaluate_loop_do_while_stmt(cond, body)?;
                }
                IrStmt::Repeat { count, body } => {
                    self.evaluate_repeat_stmt(count, body)?;
                }
                IrStmt::RandCase { items } => {
                    let total: u64 = items
                        .iter()
                        .map(|(w_expr, _)| {
                            self.evaluate_expr(w_expr)
                                .unwrap_or(LogicVec::from_u64(1, 32))
                                .to_u64()
                        })
                        .sum();
                    if total > 0 {
                        let r = self.rng.gen::<u64>() % total;
                        let mut cumulative = 0u64;
                        for (w_expr, body) in items {
                            let weight = self
                                .evaluate_expr(w_expr)
                                .unwrap_or(LogicVec::from_u64(1, 32))
                                .to_u64();
                            cumulative += weight;
                            if r < cumulative {
                                self.evaluate_stmt_block(body)?;
                                break;
                            }
                        }
                    }
                }
                IrStmt::RandSequence { productions } => {
                    if let Some((_, items)) = productions.first() {
                        let total: u64 = items
                            .iter()
                            .map(|(w, _)| {
                                self.evaluate_expr(w)
                                    .unwrap_or(LogicVec::from_u64(1, 32))
                                    .to_u64()
                            })
                            .sum();
                        if total > 0 {
                            let r = self.rng.gen::<u64>() % total;
                            let mut acc = 0u64;
                            for (w, body) in items {
                                acc += self
                                    .evaluate_expr(w)
                                    .unwrap_or(LogicVec::from_u64(1, 32))
                                    .to_u64();
                                if r < acc {
                                    self.evaluate_stmt_block(body)?;
                                    break;
                                }
                            }
                        }
                    }
                }
                IrStmt::Foreach {
                    array_var,
                    index_var,
                    body,
                } => {
                    self.evaluate_foreach_stmt(array_var, index_var, body)?;
                }
                IrStmt::MethodCallStmt {
                    obj,
                    method,
                    args,
                    with_clause,
                } => {
                    // LANG-33: `obj.<constraint_block>.constraint_mode(0/1)`
                    // sebagai statement — set mode constraint block. Di-
                    // intercept SEBELUM evaluasi obj (field block bukan data
                    // field, evaluasi MemberAccess akan error/no-op).
                    if method.as_str() == "constraint_mode" {
                        if let IrExpr::MemberAccess { obj: inner, field } = obj {
                            let obj_val = self.evaluate_expr(inner)?;
                            let obj_id = obj_val.to_u64() as ObjId;
                            if let Some(arg) = args.first() {
                                let mode = self.evaluate_expr(arg)?.to_u64() != 0;
                                // LANG-32: block STATIC — mode global per-class
                                // (berlaku semua instance, §18.5.10).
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
                                    .map(|cd| {
                                        cd.constraints.iter().any(|(bn, st, _)| bn == field && *st)
                                    })
                                    .unwrap_or(false);
                                if is_static {
                                    self.static_constraint_modes
                                        .insert((class_sym, *field), mode);
                                } else {
                                    self.constraint_modes.insert((obj_id, *field), mode);
                                }
                            }
                            continue;
                        }
                    }
                    if let IrExpr::Signal(id, _) = obj {
                        let sig_info = self.design.top.signals.get(*id).cloned();
                        if let Some(ref sig) = sig_info {
                            if sig.is_dynamic || sig.is_queue || sig.is_associative {
                                let _ = self.evaluate_array_method(
                                    *id,
                                    sig,
                                    method.as_str(),
                                    args,
                                    with_clause.as_deref(),
                                )?;
                                continue;
                            }
                            // LRM 1800 §6.16.1 — method string pada signal string
                            // (getc/ato*/atoreal non-mutating; itoa/hextoa/bintoa/
                            // octtoa/putc/realtoa MUTATING → write-back receiver).
                            if sig.is_string {
                                let lv = self.state.read_signal(*id);
                                let s = logicvec_to_string(lv);
                                // LANG-54: psprintf — receiver string = format
                                // spec; di konteks statement nilai dibuang
                                // (LRM psprintf non-mutating).
                                if method.as_str() == "psprintf" {
                                    let _ = self.psprintf_string(s.as_str(), args)?;
                                    continue;
                                }
                                let arg_vals: Vec<LogicVec> = args
                                    .iter()
                                    .map(|a| self.evaluate_expr(a))
                                    .collect::<Result<_, _>>()?;
                                let result =
                                    evaluate_string_method(&s, method.as_str(), &arg_vals)?;
                                if is_mutating_string_method(method.as_str()) {
                                    self.state.write_signal(*id, result.clone());
                                }
                                continue;
                            }
                            if let Some(ref cn) = sig.class_name {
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
                                        self.execute_method(new_id, method.as_str(), &arg_vals)?;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    // F36: method call pada instance interface / hier instance
                    // yang tak punya method tersimulasi (receiver HierRef tak
                    // resolve ke signal) → no-op.
                    if let IrExpr::HierRef(name) = obj {
                        if self.find_signal(name.as_str()).is_none() {
                            let _: Vec<LogicVec> = args
                                .iter()
                                .map(|a| self.evaluate_expr(a))
                                .collect::<Result<_, _>>()?;
                            continue;
                        }
                    }
                    let obj_val = self.evaluate_expr(obj)?;
                    let obj_id = obj_val.to_u64() as ObjId;
                    let arg_vals: Vec<LogicVec> = args
                        .iter()
                        .map(|a| self.evaluate_expr(a))
                        .collect::<Result<_, _>>()?;
                    self.execute_method(obj_id, method.as_str(), &arg_vals)?;
                }
                IrStmt::Delay { delay, body } => {
                    let delay_val = *delay as usize;
                    let delay_t = self.state.time as usize + delay_val;
                    self.ensure_events(delay_t);
                    let mut later: Vec<IrStmt> = body.clone();
                    let remaining: Vec<IrStmt> = stmts[i + 1..].to_vec();
                    later.extend(remaining);
                    if !later.is_empty() {
                        let region = if delay_val == 0 {
                            EventRegion::Inactive
                        } else {
                            EventRegion::Active
                        };
                        let pid = self.current_process_id;
                        self.push_event(
                            delay_t,
                            RegionEvent {
                                region,
                                event: EventKind::ContinueBlock(Continuation {
                                    stmts_to_exec: later,
                                    stmts_remaining: vec![],
                                    fork_id: None,
                                    process_id: pid,
                                    process_name: self.current_process_name.clone(),
                                    named_labels: self.active_named_labels.clone(),
                                }),
                            },
                        );
                    }
                    return Ok(());
                }
                IrStmt::EventControl { sigs, body, iff } => {
                    // Blocking event control (evaluate_stmt_block context):
                    // daftarkan pending wake-up dan berhenti memproses blok ini.
                    // SATU entry mewakili SATU `@(...)` — fire sekali.
                    let mut later: Vec<IrStmt> = body.clone();
                    later.extend(stmts[i + 1..].to_vec());
                    if let Some(lc) = &self.loop_continuation {
                        later.extend(lc.clone());
                    }
                    // F27: resolve ClockEdge::*Hier (event `@(posedge b.clk)`
                    // lewat port interface) ke SignalId via hier_signal_map.
                    let sigs = self.normalize_event_sigs(sigs);
                    self.pending_events.push(PendingEventControl {
                        sigs,
                        continuation: later,
                        // LANG-27: guard `iff (cond)`.
                        iff: iff.clone(),
                        // Konteks tanpa param fork_id eksplisit — pakai aktif.
                        fork_id: self.active_fork_id,
                        named_labels: self.active_named_labels.clone(),
                    });
                    return Ok(());
                }
                IrStmt::EventTrigger { sig_id } => {
                    let val = self.state.read_signal(*sig_id);
                    let toggled = if val.to_bool().unwrap_or(false) {
                        LogicVec::from_u64(0, val.width.max(1))
                    } else {
                        LogicVec::from_u64(1, val.width.max(1))
                    };
                    self.state.write_signal(*sig_id, toggled);
                }
                IrStmt::Wait { cond, body } => {
                    let cond_val = self.evaluate_expr(cond)?;
                    if cond_val.to_bool().unwrap_or(false) {
                        self.evaluate_stmt_block(body)?;
                    } else {
                        // LRM §9.4.3: wait memblokir sampai cond benar. Dulu
                        // jatuh-lanjut (loop tanpa delay = hang kelas 0029).
                        let deps = extract_signal_deps(cond);
                        if !deps.is_empty() {
                            let mut later: Vec<IrStmt> = body.clone();
                            later.extend(stmts[i + 1..].to_vec());
                            if !later.is_empty() {
                                self.pending_waits.push((deps, later));
                            }
                        }
                        return Ok(());
                    }
                }
                IrStmt::WaitFork => {
                    // LANG-29 (konteks evaluate_stmt_block): tanpa group aktif
                    // milik proses ini → lanjut; ada → suspend via wait_forks.
                    let fids = self.active_fork_groups_for_current_process();
                    if fids.is_empty() {
                        if i + 1 < stmts.len() {
                            self.evaluate_stmt_block(&stmts[i + 1..])?;
                        }
                        return Ok(());
                    }
                    let later: Vec<IrStmt> = if i + 1 < stmts.len() {
                        stmts[i + 1..].to_vec()
                    } else {
                        Vec::new()
                    };
                    self.pending_wait_forks.push(WaitForkState {
                        fids,
                        continuation: later,
                        ast_continuation: Vec::new(),
                        this: None,
                        method: None,
                        locals: Vec::new(),
                        base_len: 0,
                        process_name: self.current_process_name.clone(),
                    });
                    return Ok(());
                }
                IrStmt::WaitOrder {
                    events,
                    failure_stmts,
                } => {
                    let continuation: Vec<IrStmt> = stmts[i + 1..].to_vec();
                    self.pending_wait_orders.push(WaitOrderState {
                        events: events.clone(),
                        expected_idx: 0,
                        continuation,
                        failure_stmts: failure_stmts.clone(),
                    });
                    return Ok(());
                }
                IrStmt::Disable { name } => {
                    // LANG-30: `disable fork` (jalur evaluate_stmt_block) —
                    // terminate child processes milik proses ini, lanjut.
                    if name.as_str() == "fork" {
                        let fids = self.active_fork_groups_for_current_process();
                        for fid in fids {
                            if let Some(g) = self.fork_groups.get_mut(fid) {
                                g.disabled = true;
                            }
                        }
                    } else if self.disable_fork_by_label(*name) {
                        // F47: `disable <label>` atas fork berlabel — seluruh
                        // branch group di-terminate; pemanggil juga berhenti.
                        return Ok(());
                    } else if self.mark_disable_label(*name) {
                        return Ok(());
                    }
                }
                IrStmt::Release { lvalue } => {
                    if let Some(id) = self.signal_id_from_lvalue(lvalue) {
                        self.forced_signals.remove(&id);
                        // LRM §10.6.2: wire kembali ke driver asli setelah
                        // release — restore nilai yang tersimpan saat force.
                        if let Some(saved) = self.pre_force_values.remove(&id) {
                            if let Some(sig) = self.state.signals.get_mut(id) {
                                *sig = saved;
                            }
                        }
                        // Driver bisa berubah SELAMA forced (write ditahan) —
                        // hitung ulang dari driver kini (bukan snapshot basi).
                        self.redrive_after_release(id)?;
                    }
                }
                IrStmt::Deassign { lvalue } => {
                    if let Some(id) = self.signal_id_from_lvalue(lvalue) {
                        self.forced_signals.remove(&id);
                        if let Some(saved) = self.pre_force_values.remove(&id) {
                            if let Some(sig) = self.state.signals.get_mut(id) {
                                *sig = saved;
                            }
                        }
                        self.redrive_after_release(id)?;
                    }
                }
                IrStmt::Fork {
                    processes,
                    join_type,
                    label,
                } => {
                    let remaining: Vec<IrStmt> = stmts[i + 1..].to_vec();
                    let count = processes.len();
                    let cont = if matches!(join_type, IrJoinType::JoinNone) {
                        Vec::new()
                    } else {
                        remaining.clone()
                    };
                    // F47: `fork : <label>` — daftarkan label agar `disable <label>`
                    // men-terminate seluruh fork group (lihat `disable_fork_by_label`).
                    if let Some(name) = label {
                        self.known_named_labels.insert(*name);
                    }
                    let reclaimable = !matches!(join_type, IrJoinType::JoinAny);
                    let fid = self.alloc_fork_group(count, cont, reclaimable, *label);
                    match join_type {
                        IrJoinType::Join => {
                            for p in processes {
                                if p.is_empty() {
                                    self.fork_decrement(fid)?;
                                } else {
                                    self.fork_branch_begin(fid);
                                    let all_consumed =
                                        self.evaluate_block_with_delay_fork(p, Some(fid))?;
                                    self.fork_branch_end(fid, all_consumed)?;
                                }
                            }
                            if self.fork_groups[fid].active
                                && self.fork_groups[fid].remaining == 0
                                && !remaining.is_empty()
                            {
                                self.fork_groups[fid].fired = true;
                                let cont = std::mem::take(&mut self.fork_groups[fid].continuation);
                                self.evaluate_stmt_block(&cont)?;
                                self.retire_fork_group(fid);
                            }
                        }
                        IrJoinType::JoinAny => {
                            self.fork_groups[fid].remaining = 1;
                            let mut any_immediate = false;
                            for p in processes {
                                if p.is_empty() {
                                    any_immediate = true;
                                } else {
                                    self.fork_branch_begin(fid);
                                    let all_consumed =
                                        self.evaluate_block_with_delay_fork(p, Some(fid))?;
                                    if all_consumed && !self.task_suspended {
                                        any_immediate = true;
                                    }
                                    self.fork_branch_end(fid, all_consumed)?;
                                }
                            }
                            if any_immediate {
                                self.fork_decrement(fid)?;
                            }
                            if self.fork_groups[fid].active
                                && self.fork_groups[fid].remaining == 0
                                && !remaining.is_empty()
                            {
                                self.fork_groups[fid].fired = true;
                                let cont = std::mem::take(&mut self.fork_groups[fid].continuation);
                                self.evaluate_stmt_block(&cont)?;
                            }
                            self.fork_groups[fid].continuation.clear();
                        }
                        IrJoinType::JoinNone => {
                            for p in processes {
                                if p.is_empty() {
                                    self.fork_decrement(fid)?;
                                } else {
                                    self.fork_branch_begin(fid);
                                    let all_consumed =
                                        self.evaluate_block_with_delay_fork(p, Some(fid))?;
                                    self.fork_branch_end(fid, all_consumed)?;
                                }
                            }
                            self.fork_groups[fid].fired = true;
                            if !remaining.is_empty() {
                                self.evaluate_stmt_block(&remaining)?;
                            }
                            self.fork_finish(fid)?;
                        }
                    }
                    return Ok(());
                }
            }
        }
        Ok(())
}
}
