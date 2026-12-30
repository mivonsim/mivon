use super::*;

impl SimulationEngine {
    pub(crate) fn evaluate_block_with_delay_fork(
        &mut self,
        stmts: &[IrStmt],
        fork_id: Option<usize>,
    ) -> Result<bool, SimError> {
        for (i, stmt) in stmts.iter().enumerate() {
            // $fatal menghentikan blok seketika (final block tetap jalan
            // setelah $finish/$fatal — hanya flag fatal_hit yang abort).
            if self.fatal_hit {
                return Ok(true);
            }
            if self.disable_pending.is_some() {
                return Ok(true);
            }
            if self.control_flow.is_some() {
                return Ok(true);
            }
            // Line coverage: record every statement execution (also covers fork path)
            if self.coverage_enabled {
                if let Some(pname) = self.current_process_name.clone() {
                    self.record_line_hit(stmt, &pname);
                }
            }
            match stmt {
                IrStmt::Block { stmts: inner } => {
                    // F31: tail statement setelah block harus ikut continuation
                    // saat inner suspend (block ber-delay).
                    if !self.with_tail_continuation(&stmts[i + 1..], |s| {
                        s.evaluate_block_fork(inner, fork_id)
                    })? {
                        return Ok(false);
                    }
                }
                IrStmt::NamedBlock {
                    name, stmts: inner, ..
                } => {
                    // F31: sama seperti Block — tail ikut continuation.
                    if !self.with_tail_continuation(&stmts[i + 1..], |s| {
                        s.evaluate_named_block_fork(*name, inner, fork_id)
                    })? {
                        return Ok(false);
                    }
                }
                IrStmt::If {
                    cond,
                    true_branch: then_stmts,
                    false_branch: else_stmts,
                } => {
                    // F31: cabang if bisa suspend (delay) — tail ikut continuation.
                    if !self.with_tail_continuation(&stmts[i + 1..], |s| {
                        s.evaluate_if_fork(cond, then_stmts, else_stmts, fork_id)
                    })? {
                        return Ok(false);
                    }
                }
                IrStmt::Case {
                    case_type,
                    expr: case_expr,
                    items,
                    default,
                } => {
                    // F31: item case bisa suspend — tail ikut continuation.
                    if !self.with_tail_continuation(&stmts[i + 1..], |s| {
                        s.evaluate_case_fork(case_type, case_expr, items, default, fork_id)
                    })? {
                        return Ok(false);
                    }
                }
                IrStmt::BlockingAssign { lhs, rhs, delay } => {
                    if !self.is_forced(lhs) {
                        let val = self.eval_assign_rhs(rhs, lhs)?;
                        if let Some(d) = delay {
                            if *d > 0 {
                                // Intra-assignment delay `lhs = #d rhs`: RHS
                                // di-sampling SEKARANG, write dilakukan saat
                                // t+d (≡ `#d; lhs = rhs_sampled;`).
                                let delay_t = self.state.time as usize + *d as usize;
                                self.ensure_events(delay_t);
                                let mut later: Vec<IrStmt> = vec![IrStmt::BlockingAssign {
                                    lhs: lhs.clone(),
                                    rhs: IrExpr::Const(val),
                                    delay: None,
                                }];
                                later.extend(stmts[i + 1..].to_vec());
                                if let Some(loop_cont) = &self.loop_continuation {
                                    later.extend(loop_cont.clone());
                                }
                                if !later.is_empty() {
                                    let pid = self.current_process_id;
                                    self.push_event(
                                        delay_t,
                                        RegionEvent {
                                            region: EventRegion::Active,
                                            event: EventKind::ContinueBlock(Continuation {
                                                stmts_to_exec: later,
                                                stmts_remaining: vec![],
                                                fork_id,
                                                process_id: pid,
                                                process_name: self.current_process_name.clone(),
                                                named_labels: self.active_named_labels.clone(),
                                            }),
                                        },
                                    );
                                }
                                return Ok(false);
                            }
                        }
                        self.write_lvalue(lhs, val, true)?;
                    }
                }
                IrStmt::NonBlockingAssign { lhs, rhs, delay } => {
                    if !self.is_forced(lhs) {
                        let val = self.eval_assign_rhs(rhs, lhs)?;
                        if let Some(d) = delay {
                            if *d > 0 {
                                // Intra-assignment delay `lhs <= #d rhs`: RHS
                                // di-sampling SEKARANG, NBA di-queue saat t+d
                                // (≡ `#d; lhs <= rhs_sampled;`).
                                let delay_t = self.state.time as usize + *d as usize;
                                self.ensure_events(delay_t);
                                let mut later: Vec<IrStmt> = vec![IrStmt::NonBlockingAssign {
                                    lhs: lhs.clone(),
                                    rhs: IrExpr::Const(val),
                                    delay: None,
                                }];
                                later.extend(stmts[i + 1..].to_vec());
                                if let Some(loop_cont) = &self.loop_continuation {
                                    later.extend(loop_cont.clone());
                                }
                                if !later.is_empty() {
                                    let pid = self.current_process_id;
                                    self.push_event(
                                        delay_t,
                                        RegionEvent {
                                            region: EventRegion::Active,
                                            event: EventKind::ContinueBlock(Continuation {
                                                stmts_to_exec: later,
                                                stmts_remaining: vec![],
                                                fork_id,
                                                process_id: pid,
                                                process_name: self.current_process_name.clone(),
                                                named_labels: self.active_named_labels.clone(),
                                            }),
                                        },
                                    );
                                }
                                return Ok(false);
                            }
                        }
                        self.push_nba_pending(lhs.clone(), val);
                    }
                }
                IrStmt::Force { lvalue, rhs } => {
                    // LRM §10.6.2: wire kembali ke driver saat release;
                    // reg TETAP di nilai forced. Simpan hanya untuk wire.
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
                IrStmt::Delay { delay, body } => {
                    let delay_val = *delay as usize;
                    let delay_t = self.state.time as usize + delay_val;
                    // ── Guard #0 churn (BUG FIX fuZZ; requirement <10s/<1s) ──
                    // `#0` dalam loop = re-schedule Inactive sambil kloning
                    // body — delta-limit 100k baru kena puluhan detik (debug).
                    // Hitung `#0` SAMA-WAKTU per time step → abort cepat.
                    if delay_val == 0 {
                        if self.state.time != self.zero_delay_seen_t {
                            self.zero_delay_seen_t = self.state.time;
                            self.zero_delay_same_time = 0;
                        }
                        self.zero_delay_same_time += 1;
                        if self.zero_delay_same_time
                            > crate::simulator::engine::scheduler::block::ZERO_DELAY_EVENT_CAP
                        {
                            return Err(SimError::with_diag(
                                DiagCode::InfiniteDelta,
                                format!(
                                    "#0-zero-delay churn: {} zero-delay events tanpa time advance di t={} — kemungkinan loop `#0` (mis. `forever #0 clk = ~clk`). Abort cepat (limit {}).",
                                    self.zero_delay_same_time,
                                    self.state.time,
                                    crate::simulator::engine::scheduler::block::ZERO_DELAY_EVENT_CAP
                                ),
                            ));
                        }
                    }
                    self.ensure_events(delay_t);
                    let mut later: Vec<IrStmt> = body.clone();
                    let remaining: Vec<IrStmt> = stmts[i + 1..].to_vec();
                    later.extend(remaining);
                    if let Some(loop_cont) = &self.loop_continuation {
                        later.extend(loop_cont.clone());
                    }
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
                                    fork_id,
                                    process_id: pid,
                                    process_name: self.current_process_name.clone(),
                                    named_labels: self.active_named_labels.clone(),
                                }),
                            },
                        );
                    }
                    return Ok(false);
                }
                IrStmt::EventControl { sigs, body, iff } => {
                    // Blocking event control `@(a or posedge b)`:
                    // SELALU suspend — tunggu perubahan/edge berikutnya. Event
                    // yang sudah lewat (mis. clk sudah high) TIDAK dihitung.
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
                        // LANG-27: guard `iff (cond)` — continuation hanya
                        // dilanjutkan bila kondisi benar saat event terpenuhi.
                        iff: iff.clone(),
                        // Branch fork tempat @(...) berada — dipakai decrement
                        // ForkGroup saat resume (cegah join menggantung).
                        fork_id,
                        named_labels: self.active_named_labels.clone(),
                    });
                    return Ok(false);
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
                IrStmt::Disable { name } => {
                    // LANG-30: `disable fork` men-terminate SEMUA child process
                    // milik proses ini (IEEE 1800-2017 §9.6.4) — group di-tandai
                    // disabled, branch tertunda di-skip saat resume. Proses
                    // pemanggil LANJUT. `disable <label>` membunuh blok bernama
                    // (disable_pending → hentikan blok saat ini).
                    if name.as_str() == "fork" {
                        let fids = self.active_fork_groups_for_current_process();
                        for fid in fids {
                            if let Some(g) = self.fork_groups.get_mut(fid) {
                                g.disabled = true;
                            }
                        }
                    } else if self.disable_fork_by_label(*name) {
                        // F47: `disable <label>` atas fork berlabel — SELURUH
                        // branch group di-terminate. Pemanggil ada DI DALAM
                        // group → blok ini juga berhenti.
                        return Ok(true);
                    } else if self.mark_disable_label(*name) {
                        return Ok(true);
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
                IrStmt::Wait { cond, body } => {
                    let cond_val = self.evaluate_expr(cond)?;
                    if cond_val.to_bool().unwrap_or(false) {
                        self.evaluate_block_with_delay_fork(body, fork_id)?;
                        if i + 1 < stmts.len() {
                            self.evaluate_block_with_delay_fork(&stmts[i + 1..], fork_id)?;
                        }
                    } else {
                        let deps = extract_signal_deps(cond);
                        if !deps.is_empty() {
                            let later: Vec<IrStmt> = stmts[i..].to_vec();
                            if !later.is_empty() {
                                self.pending_waits.push((deps, later));
                            }
                        }
                    }
                    return Ok(true);
                }
                IrStmt::WaitFork => {
                    // LANG-29: blokir sampai semua fork process milik proses ini
                    // selesai. Tanpa group aktif → lanjut segera.
                    let fids = self.active_fork_groups_for_current_process();
                    if fids.is_empty() {
                        if i + 1 < stmts.len() {
                            self.evaluate_block_with_delay_fork(&stmts[i + 1..], fork_id)?;
                        }
                        return Ok(true);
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
                    return Ok(true);
                }
                IrStmt::WaitOrder {
                    events,
                    failure_stmts,
                } => {
                    let remaining = stmts[i + 1..].to_vec();
                    self.pending_wait_orders.push(WaitOrderState {
                        events: events.clone(),
                        expected_idx: 0,
                        continuation: remaining,
                        failure_stmts: failure_stmts.clone(),
                    });
                    return Ok(false);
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
                                let completed =
                                    self.evaluate_block_with_delay_fork(body, fork_id)?;
                                if !completed {
                                    return Ok(false);
                                }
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
                                    let completed =
                                        self.evaluate_block_with_delay_fork(body, fork_id)?;
                                    if !completed {
                                        return Ok(false);
                                    }
                                    break;
                                }
                            }
                        }
                    }
                }
                IrStmt::SysCall {
                    name,
                    args: ir_args,
                    line,
                    col,
                } => {
                    // F20: catat posisi syscall agar warning runtime punya lokasi.
                    self.set_cur_src_pos(*line, *col);
                    // Handle wrapped $value$plusargs / $test$plusargs from elaborator
                    if name.is_empty() {
                        if let Some(IrExpr::SysFunc {
                            name: fn_name,
                            args: fn_args,
                            ..
                        }) = ir_args.first()
                        {
                            if fn_name == "value$plusargs" {
                                if let Ok(pat_val) = self.evaluate_expr(
                                    fn_args.first().unwrap_or(&IrExpr::Const(LogicVec::new(0))),
                                ) {
                                    let pattern = logicvec_to_string(&pat_val);
                                    let plusarg_name = pattern
                                        .split('%')
                                        .next()
                                        .unwrap_or(&pattern)
                                        .trim_end_matches('=');
                                    let plusargs = self.plusargs.clone();
                                    for (key, val) in &plusargs {
                                        if key == plusarg_name {
                                            if let Some(var_arg) = fn_args.get(1) {
                                                let num = if let Some(hex) = val
                                                    .strip_prefix("0x")
                                                    .or_else(|| val.strip_prefix("0X"))
                                                {
                                                    u64::from_str_radix(hex, 16).unwrap_or(0)
                                                } else {
                                                    val.parse::<u64>().unwrap_or(0)
                                                };
                                                if let IrExpr::Signal(id, _) = var_arg {
                                                    self.state.write_signal(
                                                        *id,
                                                        LogicVec::from_u64(num, 32),
                                                    );
                                                }
                                            }
                                            break;
                                        }
                                    }
                                }
                                continue;
                            }
                            // System function lain (mis. $display/$write) yang
                            // dibungkus elaborator sbg SysCall{name:"", args:[...]}:
                            // dispatch dgn nama asli (tanpa '$') biar tak tercecer.
                            let dispatch_name = fn_name.as_str().trim_start_matches('$');
                            self.evaluate_syscall(dispatch_name, fn_args, fork_id, stmts, i)?;
                            continue;
                        }
                        continue;
                    }
                    self.evaluate_syscall(name.as_str(), ir_args, fork_id, stmts, i)?;
                }
                IrStmt::SysFinish => {
                    // Flush all pending await continuations before stopping
                    for pi in self.process_map.values_mut() {
                        if pi.status == ProcessStatus::Running
                            || pi.status == ProcessStatus::Waiting
                        {
                            pi.status = ProcessStatus::Finished;
                        }
                        pi.await_continuations.clear();
                    }
                    self.running = false;
                    return Ok(true);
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
                        None => !self.assert_off_all,
                    };
                    if should_check {
                        let disabled = match disable_iff {
                            Some(ref di) => self.evaluate_expr(di)?.to_bool().unwrap_or(false),
                            None => false,
                        };
                        if !disabled && !self.assert_kill_all {
                            if let Some(seq) = &sequence {
                                // Concurrent assertion with temporal sequence: start a new attempt
                                self.sequence_attempts.push(SequenceAttempt {
                                    sequence: seq.clone(),
                                    cycles: 0,
                                    pass_stmt: pass_stmt.clone(),
                                    fail_stmt: fail_stmt.clone(),
                                    clock_event: clock_event.clone().unwrap(),
                                    // VERIF-27: posisi utk assertion stats.
                                    line: *line,
                                    col: *col,
                                    ante_matched: None,
                                });
                                // VERIF-32: sequence coverage — attempt dimulai.
                                self.record_sequence_attempt(*line, *col);
                            } else {
                                // Immediate assertion: evaluate condition now
                                let ok = self.evaluate_expr(cond)?.to_bool().unwrap_or(false);
                                // VERIF-27: assertion coverage metrics.
                                self.record_assertion(*line, *col, ok);
                                if ok {
                                    if !pass_stmt.is_empty() {
                                        self.evaluate_block_with_delay_fork(pass_stmt, fork_id)?;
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
                                        self.evaluate_block_with_delay_fork(fail_stmt, fork_id)?;
                                    }
                                }
                            }
                        }
                    }
                }
                // LANG-14: `expect (cond) else stmt` — assertion dalam
                // procedural code (IEEE 1800-2017 §17.16.2). Kondisi
                // dievaluasi SEKETIKA saat statement dijangkau (subset
                // immediate); false → fail_stmt + report "expect failed".
                // Tidak dipengaruhi $assertoff/$assertkill (berbeda dari
                // assert immediate) — expect selalu dievaluasi.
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
                            self.evaluate_block_with_delay_fork(pass_stmt, fork_id)?;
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
                            self.evaluate_block_with_delay_fork(fail_stmt, fork_id)?;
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
                        None => !self.assert_off_all,
                    };
                    if should_check {
                        let disabled = match disable_iff {
                            Some(ref di) => self.evaluate_expr(di)?.to_bool().unwrap_or(false),
                            None => false,
                        };
                        if !disabled && !self.assert_kill_all {
                            let ok = self.evaluate_expr(cond)?.to_bool().unwrap_or(false);
                            // VERIF-27: assumption violation = fail metric.
                            self.record_assertion(*line, *col, ok);
                            if ok {
                                if !pass_stmt.is_empty() {
                                    self.evaluate_block_with_delay_fork(pass_stmt, fork_id)?;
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
                                    self.evaluate_block_with_delay_fork(fail_stmt, fork_id)?;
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
                        None => !self.assert_off_all,
                    };
                    if should_check {
                        let disabled = match disable_iff {
                            Some(ref di) => self.evaluate_expr(di)?.to_bool().unwrap_or(false),
                            None => false,
                        };
                        if !disabled && !self.assert_kill_all {
                            let ok = self.evaluate_expr(cond)?.to_bool().unwrap_or(false);
                            if ok {
                                // LANG-13: catat hit cover property ke
                                // cover_hits (key line:col) — coverage summary.
                                let (cl, cc) = self.cur_src_pos();
                                let key = format!("cover@{}:{}", cl, cc);
                                let sym = Symbol::intern(&key);
                                *self.cover_hits.entry(sym).or_insert(0) += 1;
                                eprintln!("cover point hit");
                                if !pass_stmt.is_empty() {
                                    self.evaluate_block_with_delay_fork(pass_stmt, fork_id)?;
                                }
                            }
                        }
                    }
                }
                IrStmt::Break => {
                    self.evaluate_break_fork()?;
                    return Ok(true);
                }
                IrStmt::Continue => {
                    self.evaluate_continue_fork()?;
                    return Ok(true);
                }
                IrStmt::LoopFor {
                    init,
                    cond,
                    step,
                    body,
                } => {
                    // F31: set post_loop_tail seperti LoopWhile agar statement
                    // setelah loop tetap dieksekusi setelah resume (body/step
                    // ber-delay). LoopFor di-evaluasi via continuation yang
                    // menyertakan tail — restore di sini agar tidak dobel.
                    let saved_tail = std::mem::take(&mut self.post_loop_tail);
                    self.post_loop_tail = stmts[i + 1..].to_vec();
                    let completed = self.evaluate_loop_for_fork(init, cond, step, body, fork_id)?;
                    if !completed {
                        self.post_loop_tail = saved_tail;
                        return Ok(false);
                    }
                    self.post_loop_tail = saved_tail;
                }
                IrStmt::LoopWhile { cond, body } => {
                    let saved_tail = std::mem::take(&mut self.post_loop_tail);
                    self.post_loop_tail = stmts[i + 1..].to_vec();
                    let completed = self.evaluate_loop_while_fork(cond, body, fork_id)?;
                    if !completed {
                        self.post_loop_tail = saved_tail;
                        return Ok(false);
                    }
                    self.post_loop_tail = saved_tail;
                }
                IrStmt::LoopDoWhile { cond, body } => {
                    let saved_tail = std::mem::take(&mut self.post_loop_tail);
                    self.post_loop_tail = stmts[i + 1..].to_vec();
                    let completed = self.evaluate_loop_do_while_fork(cond, body, fork_id)?;
                    if !completed {
                        self.post_loop_tail = saved_tail;
                        return Ok(false);
                    }
                    self.post_loop_tail = saved_tail;
                }
                IrStmt::Repeat { count, body } => {
                    // F31: set post_loop_tail seperti LoopWhile agar statement
                    // setelah repeat tetap dieksekusi setelah resume (body
                    // ber-delay/event). evaluate_repeat_fork kini menyertakan
                    // tail dalam loop_continuation.
                    let saved_tail = std::mem::take(&mut self.post_loop_tail);
                    self.post_loop_tail = stmts[i + 1..].to_vec();
                    let completed = self.evaluate_repeat_fork(count, body, fork_id)?;
                    if !completed {
                        self.post_loop_tail = saved_tail;
                        return Ok(false);
                    }
                    self.post_loop_tail = saved_tail;
                }
                IrStmt::Foreach {
                    array_var,
                    index_var,
                    body,
                } => {
                    if !self.evaluate_foreach_fork(array_var, index_var, body, fork_id)? {
                        return Ok(false);
                    }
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
                            // Auto-create object for class/covergroup variables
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
                IrStmt::Fork {
                    processes,
                    join_type,
                    label,
                } => {
                    let remaining: Vec<IrStmt> = stmts[i + 1..].to_vec();
                    let count = processes.len();
                    // JoinNone tidak perlu menyimpan continuation (dieksekusi
                    // sekali di sini) → hindari clone sisa statement.
                    let cont = if matches!(join_type, IrJoinType::JoinNone) {
                        Vec::new()
                    } else {
                        remaining.clone()
                    };
                    // F47: `fork : <label>` — daftarkan label sbg known agar
                    // `disable <label>` menemukan & men-terminate SELURUH fork
                    // group ini (ForkGroup.label → `disabled`; lihat
                    // `mark_disable_label`). Tidak di-push ke active_named_labels
                    // (itu utk NamedBlock `begin : label`); group-disable dipakai
                    // agar SEMUA branch mati, bukan hanya branch pemanggil.
                    if let Some(name) = label {
                        self.known_named_labels.insert(*name);
                    }
                    let reclaimable = !matches!(join_type, IrJoinType::JoinAny);
                    let fid = self.alloc_fork_group(count, cont, reclaimable, *label);
                    match join_type {
                        IrJoinType::Join => {
                            for p in processes {
                                // F47: group di-terminate oleh `disable <label>`
                                // di branch sebelumnya → jangan mulai branch ini,
                                // cukup decrement agar fork bisa finish.
                                if self.fork_groups[fid].disabled {
                                    self.fork_decrement(fid)?;
                                    continue;
                                }
                                if p.is_empty() {
                                    self.fork_decrement(fid)?;
                                } else {
                                    self.fork_branch_begin(fid);
                                    let all_consumed =
                                        self.evaluate_block_with_delay_fork(p, Some(fid))?;
                                    self.fork_branch_end(fid, all_consumed)?;
                                }
                            }
                            self.fork_finish(fid)?;
                        }
                        IrJoinType::JoinAny => {
                            self.fork_groups[fid].remaining = 1;
                            let mut any_immediate = false;
                            for p in processes {
                                if self.fork_groups[fid].disabled {
                                    continue;
                                }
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
                            self.fork_finish(fid)?;
                        }
                        IrJoinType::JoinNone => {
                            for p in processes {
                                if self.fork_groups[fid].disabled {
                                    self.fork_decrement(fid)?;
                                    continue;
                                }
                                if p.is_empty() {
                                    self.fork_decrement(fid)?;
                                } else {
                                    self.fork_branch_begin(fid);
                                    let all_consumed =
                                        self.evaluate_block_with_delay_fork(p, Some(fid))?;
                                    self.fork_branch_end(fid, all_consumed)?;
                                }
                            }
                            // continuation join_none dieksekusi sekali sekarang
                            self.fork_groups[fid].fired = true;
                            if !remaining.is_empty() {
                                self.evaluate_block_with_delay_fork(&remaining, None)?;
                            }
                            self.fork_finish(fid)?;
                        }
                    }
                    return Ok(true);
                }
            }
            // Post-statement check: if process::await() was called on a running process,
            // capture remaining statements as await continuation and yield
            if let Some(target_id) = self.pending_await_target.take() {
                let remaining: Vec<IrStmt> = stmts[i + 1..].to_vec();
                let mut cont = remaining;
                if let Some(lc) = &self.loop_continuation {
                    cont.extend(lc.clone());
                }
                if let Some(pi) = self.process_map.get_mut(&target_id) {
                    pi.await_continuations.push(cont);
                }
                return Ok(false);
            }
        }
        Ok(true)
    }

}
