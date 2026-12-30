use super::*;

impl SimulationEngine {
    pub(crate) fn evaluate_ast_block_with_delay_fork(
        &mut self,
        stmts: &[mivon_ast::Stmt],
        fork_id: Option<usize>,
    ) -> Result<bool, SimError> {
        for (i, stmt) in stmts.iter().enumerate() {
            // Propagasi suspensi method call (counter): statement yang
            // memanggil task memblokir terdeteksi via perubahan counter
            // → blok BELUM selesai, hentikan eksekusi lanjutan (loop tanpa
            // delay = hang kelas bug_0029).
            let suspend_before = self.method_suspend_count;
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
            // F35: `return` AST menandai stop-blok lintas nested — iterasi
            // berikutnya (termasuk blok luar setelah if/case) berhenti.
            if self.ast_return_pending {
                return Ok(true);
            }
            match stmt {
                mivon_ast::Stmt::Block { stmts: inner }
                    if !self.evaluate_ast_block_with_delay_fork(inner, fork_id)? =>
                {
                    return Ok(false);
                }
                mivon_ast::Stmt::NamedBlock {
                    name,
                    stmts: inner,
                    decls: _,
                } => {
                    if self.disable_pending == Some(*name) {
                        self.disable_pending = None;
                        return Ok(true);
                    }
                    // F47: target disable_cross baru sampai sekarang (label
                    // belum masuk stack saat disable dieksekusi).
                    if self.consume_disable_cross_for(*name) {
                        return Ok(true);
                    }
                    let old = self.disable_pending.take();
                    self.known_named_labels.insert(*name);
                    self.active_named_labels.push(*name);
                    let completed = self.evaluate_ast_block_with_delay_fork(inner, fork_id);
                    self.active_named_labels.pop();
                    let completed = completed?;
                    if let Some(ref n) = self.disable_pending {
                        if *n == *name {
                            self.disable_pending = None;
                        }
                    }
                    self.disable_pending = self.disable_pending.take().or(old);
                    if !completed {
                        return Ok(false);
                    }
                }
                mivon_ast::Stmt::BlockingAssign { lhs, rhs, delay: _ } => {
                    // F17: `x = new(...)` — class di-resolve dari tipe LHS
                    // (helper bersama dgn evaluate_ast_stmt di eval/ast.rs).
                    let val = self.eval_ast_assign_rhs(rhs, lhs)?;
                    self.write_ast_lvalue(lhs, val)?;
                }
                mivon_ast::Stmt::NonBlockingAssign { lhs, rhs, delay: _ } => {
                    // F17: `x <= new(...)` — class dari tipe LHS.
                    let val = self.eval_ast_assign_rhs(rhs, lhs)?;
                    // Convert AST lvalue to IrLValue for nba tracking
                    if let Some(ir_lv) = self.ast_lvalue_to_ir(lhs) {
                        self.push_nba_pending(ir_lv, val);
                    } else {
                        self.write_ast_lvalue(lhs, val)?;
                    }
                }
                mivon_ast::Stmt::IfElse {
                    cond,
                    true_branch,
                    false_branch,
                } => {
                    let cond_val = self.evaluate_ast_expr(cond)?;
                    if cond_val.to_bool().unwrap_or(false) {
                        if !self
                            .evaluate_ast_block_with_delay_fork(&[*true_branch.clone()], fork_id)?
                        {
                            return Ok(false);
                        }
                    } else if let Some(fb) = false_branch {
                        if !self.evaluate_ast_block_with_delay_fork(&[*fb.clone()], fork_id)? {
                            return Ok(false);
                        }
                    }
                }
                mivon_ast::Stmt::Case {
                    expr,
                    items,
                    default,
                } => {
                    let case_val = self.evaluate_ast_expr(expr)?;
                    let mut matched = false;
                    for item in items {
                        let mut item_matched = false;
                        for pat in &item.labels {
                            let pat_val = self.evaluate_ast_expr(pat)?;
                            // LRM: case biasa membandingkan dgn zero-extension
                            // ke lebar terbesar (bukan PartialEq width-sensitive).
                            if case_val.case_val_eq(&pat_val) {
                                if !self.evaluate_ast_block_with_delay_fork(
                                    &[*item.stmt.clone()],
                                    fork_id,
                                )? {
                                    return Ok(false);
                                }
                                if self.disable_pending.is_some() {
                                    return Ok(true);
                                }
                                item_matched = true;
                                matched = true;
                                break;
                            }
                        }
                        if item_matched {
                            break;
                        }
                    }
                    if !matched {
                        if let Some(def) = default {
                            if !self.evaluate_ast_block_with_delay_fork(&[*def.clone()], fork_id)? {
                                return Ok(false);
                            }
                        }
                    }
                }
                mivon_ast::Stmt::CaseX {
                    expr,
                    items,
                    default,
                } => {
                    let case_val = self.evaluate_ast_expr(expr)?;
                    let mut matched = false;
                    for item in items {
                        for pat in &item.labels {
                            let pat_val = self.evaluate_ast_expr(pat)?;
                            if case_val.casex_eq(&pat_val) {
                                if !self.evaluate_ast_block_with_delay_fork(
                                    &[*item.stmt.clone()],
                                    fork_id,
                                )? {
                                    return Ok(false);
                                }
                                matched = true;
                                break;
                            }
                        }
                        if matched {
                            break;
                        }
                    }
                    if !matched {
                        if let Some(def) = default {
                            if !self.evaluate_ast_block_with_delay_fork(&[*def.clone()], fork_id)? {
                                return Ok(false);
                            }
                        }
                    }
                }
                mivon_ast::Stmt::CaseZ {
                    expr,
                    items,
                    default,
                } => {
                    let case_val = self.evaluate_ast_expr(expr)?;
                    let mut matched = false;
                    for item in items {
                        for pat in &item.labels {
                            let pat_val = self.evaluate_ast_expr(pat)?;
                            if case_val.casez_eq(&pat_val) {
                                if !self.evaluate_ast_block_with_delay_fork(
                                    &[*item.stmt.clone()],
                                    fork_id,
                                )? {
                                    return Ok(false);
                                }
                                matched = true;
                                break;
                            }
                        }
                        if matched {
                            break;
                        }
                    }
                    if !matched {
                        if let Some(def) = default {
                            if !self.evaluate_ast_block_with_delay_fork(&[*def.clone()], fork_id)? {
                                return Ok(false);
                            }
                        }
                    }
                }
                mivon_ast::Stmt::LoopForever { stmts: inner } => loop {
                    if self.disable_pending.is_some() {
                        break;
                    }
                    if self.control_flow.is_some() {
                        self.control_flow = None;
                        break;
                    }
                    self.ast_loop_iters += 1;
                    if self.ast_loop_iters > AST_LOOP_ITER_CAP {
                        self.emit_warning(
                            mivon_core::diagnostics::diagnostic::DiagCode::NotImplemented,
                            "AST while/forever loop exceeded iteration cap (blocking event in loop without time advance); breaking out to avoid hang",
                        );
                        break;
                    }
                    // F18: ast_loop_continuation agar blok yang suspend (delay /
                    // get_next_item blocking) di dalam forever loop tetap
                    // MENGULANG saat di-resume — sama seperti jalur IR.
                    let old_loop_cont = self.ast_loop_continuation.take();
                    self.ast_loop_continuation = Some(vec![mivon_ast::Stmt::LoopForever {
                        stmts: inner.clone(),
                    }]);
                    let completed = self.evaluate_ast_block_with_delay_fork(inner, fork_id)?;
                    self.ast_loop_continuation = old_loop_cont;
                    if !completed {
                        // F26: body suspend (delay/block) — beri tahu caller
                        // (fork arm / method body) bahwa blok BELUM selesai.
                        // Sebelumnya `break` internal → Ok(true) → fork
                        // decrement premature (join selesai saat task masih
                        // menunggu). Resume via ast_loop_continuation mengulang
                        // loop utuh.
                        return Ok(false);
                    }
                    let cf = self.control_flow.take();
                    if cf == Some(FlowControl::Break) {
                        break;
                    }
                    if cf == Some(FlowControl::Continue) {
                        continue;
                    }
                },
                mivon_ast::Stmt::LoopWhile { cond, stmts: inner } => loop {
                    if self.disable_pending.is_some() {
                        break;
                    }
                    if self.control_flow.is_some() {
                        self.control_flow = None;
                        break;
                    }
                    self.ast_loop_iters += 1;
                    if self.ast_loop_iters > AST_LOOP_ITER_CAP {
                        self.emit_warning(
                            mivon_core::diagnostics::diagnostic::DiagCode::NotImplemented,
                            "AST while loop exceeded iteration cap (blocking event in loop without time advance); breaking out to avoid hang",
                        );
                        break;
                    }
                    let cond_val = self.evaluate_ast_expr(cond)?;
                    if !cond_val.to_bool().unwrap_or(false) {
                        break;
                    }
                    // F18: ast_loop_continuation agar blok yang suspend (delay /
                    // get_next_item blocking) di dalam while loop tetap
                    // MENGULANG saat di-resume — sama seperti jalur IR.
                    let old_loop_cont = self.ast_loop_continuation.take();
                    self.ast_loop_continuation = Some(vec![mivon_ast::Stmt::LoopWhile {
                        cond: cond.clone(),
                        stmts: inner.clone(),
                    }]);
                    let completed = self.evaluate_ast_block_with_delay_fork(inner, fork_id)?;
                    self.ast_loop_continuation = old_loop_cont;
                    if !completed {
                        // F26: body suspend — blok BELUM selesai (lihat komentar
                        // LoopForever). Resume via ast_loop_continuation.
                        return Ok(false);
                    }
                    let cf = self.control_flow.take();
                    if cf == Some(FlowControl::Break) {
                        break;
                    }
                    if cf == Some(FlowControl::Continue) {
                        continue;
                    }
                },
                mivon_ast::Stmt::DoWhile { cond, stmts: inner } => loop {
                    if self.disable_pending.is_some() {
                        break;
                    }
                    if self.control_flow.is_some() {
                        self.control_flow = None;
                        break;
                    }
                    self.ast_loop_iters += 1;
                    if self.ast_loop_iters > AST_LOOP_ITER_CAP {
                        self.emit_warning(
                            mivon_core::diagnostics::diagnostic::DiagCode::NotImplemented,
                            "AST do-while loop exceeded iteration cap (blocking event in loop without time advance); breaking out to avoid hang",
                        );
                        break;
                    }
                    // F19: do-while dengan delay/block — resume lanjut iterasi
                    // berikutnya (continuation mengulang do-while, cond dicek
                    // ulang setelah body — perilaku do-while yang benar).
                    let old_loop_cont = self.ast_loop_continuation.take();
                    self.ast_loop_continuation = Some(vec![mivon_ast::Stmt::DoWhile {
                        cond: cond.clone(),
                        stmts: inner.clone(),
                    }]);
                    let completed = self.evaluate_ast_block_with_delay_fork(inner, fork_id)?;
                    self.ast_loop_continuation = old_loop_cont;
                    if !completed {
                        // F26: body suspend — blok BELUM selesai (lihat komentar
                        // LoopForever). Resume via ast_loop_continuation.
                        return Ok(false);
                    }
                    let cf = self.control_flow.take();
                    if cf == Some(FlowControl::Continue) {
                        continue;
                    }
                    if cf == Some(FlowControl::Break) {
                        break;
                    }
                    let cond_val = self.evaluate_ast_expr(cond)?;
                    if !cond_val.to_bool().unwrap_or(false) {
                        break;
                    }
                },
                mivon_ast::Stmt::LoopFor {
                    init,
                    cond,
                    step,
                    stmts: inner,
                } => {
                    if let Some(init_stmt) = init {
                        if !self
                            .evaluate_ast_block_with_delay_fork(&[*init_stmt.clone()], fork_id)?
                        {
                            // F26: init suspend — blok BELUM selesai.
                            return Ok(false);
                        }
                    }
                    loop {
                        if self.disable_pending.is_some() {
                            break;
                        }
                        if self.control_flow.is_some() {
                            self.control_flow = None;
                            break;
                        }
                        self.ast_loop_iters += 1;
                        if self.ast_loop_iters > AST_LOOP_ITER_CAP {
                            self.emit_warning(
                                mivon_core::diagnostics::diagnostic::DiagCode::NotImplemented,
                                "AST for loop exceeded iteration cap (blocking event in loop without time advance); breaking out to avoid hang",
                            );
                            break;
                        }
                        if let Some(ref c) = cond {
                            let cv = self.evaluate_ast_expr(c)?;
                            if !cv.to_bool().unwrap_or(false) {
                                break;
                            }
                        }
                        // F19: for loop dengan delay/block — continuation
                        // mempertahankan cond/step; init di-skip (variabel loop
                        // sudah di-set) sehingga resume lanjut iterasi berikutnya.
                        let old_loop_cont = self.ast_loop_continuation.take();
                        self.ast_loop_continuation = Some(vec![mivon_ast::Stmt::LoopFor {
                            init: None,
                            cond: cond.clone(),
                            step: step.clone(),
                            stmts: inner.clone(),
                        }]);
                        let completed = self.evaluate_ast_block_with_delay_fork(inner, fork_id)?;
                        self.ast_loop_continuation = old_loop_cont;
                        if !completed {
                            // F26: body suspend — blok BELUM selesai (lihat
                            // komentar LoopForever).
                            return Ok(false);
                        }
                        let cf = self.control_flow.take();
                        if cf == Some(FlowControl::Continue) {
                            if let Some(s) = step {
                                if !self
                                    .evaluate_ast_block_with_delay_fork(&[*s.clone()], fork_id)?
                                {
                                    return Ok(false);
                                }
                            }
                            continue;
                        }
                        if cf == Some(FlowControl::Break) {
                            break;
                        }
                        if self.disable_pending.is_some() {
                            break;
                        }
                        if let Some(s) = step {
                            if !self.evaluate_ast_block_with_delay_fork(&[*s.clone()], fork_id)? {
                                break;
                            }
                        }
                    }
                }
                mivon_ast::Stmt::Repeat {
                    count,
                    stmts: inner,
                } => {
                    let count_val = self.evaluate_ast_expr(count)?;
                    let n = count_val.to_u64() as usize;
                    // F19: repeat dengan delay/block di dalam body — suspensi
                    // harus MELANJUTKAN iterasi berikutnya (bukan mengulang
                    // dari awal). Continuation menyimpan sisa iterasi sebagai
                    // count literal (`repeat (sisa) begin ... end`).
                    let mut remaining_iters = n;
                    loop {
                        if remaining_iters == 0 {
                            break;
                        }
                        if self.disable_pending.is_some() {
                            break;
                        }
                        if self.control_flow.is_some() {
                            self.control_flow = None;
                            break;
                        }
                        self.ast_loop_iters += 1;
                        if self.ast_loop_iters > AST_LOOP_ITER_CAP {
                            self.emit_warning(
                                mivon_core::diagnostics::diagnostic::DiagCode::NotImplemented,
                                "AST repeat loop exceeded iteration cap (blocking event in loop without time advance); breaking out to avoid hang",
                            );
                            break;
                        }
                        remaining_iters -= 1;
                        let old_loop_cont = self.ast_loop_continuation.take();
                        self.ast_loop_continuation = Some(vec![mivon_ast::Stmt::Repeat {
                            count: mivon_ast::Expr::Value(mivon_ast::Value::Decimal(
                                remaining_iters as i64,
                            )),
                            stmts: inner.clone(),
                        }]);
                        let completed = self.evaluate_ast_block_with_delay_fork(inner, fork_id)?;
                        self.ast_loop_continuation = old_loop_cont;
                        if !completed {
                            // F26: body suspend — blok BELUM selesai (lihat
                            // komentar LoopForever).
                            return Ok(false);
                        }
                        let cf = self.control_flow.take();
                        if cf == Some(FlowControl::Continue) {
                            continue;
                        }
                        if cf == Some(FlowControl::Break) {
                            break;
                        }
                    }
                }
                mivon_ast::Stmt::Delay { delay, stmt: body } => {
                    let delay_val = self.evaluate_ast_expr(delay)?;
                    let d = delay_val.to_u64() as usize;
                    let delay_t = self.state.time as usize + d;
                    self.ensure_events(delay_t);
                    let remaining: Vec<mivon_ast::Stmt> = {
                        let mut v = Vec::new();
                        v.push(*body.clone());
                        if i + 1 < stmts.len() {
                            v.extend(stmts[i + 1..].iter().cloned());
                        }
                        // F18: delay di dalam loop AST (forever/while) harus
                        // mengulang saat resume — sama seperti jalur IR
                        // (IrStmt::Delay append loop_continuation) dan
                        // get_next_item blocking.
                        if let Some(lc) = &self.ast_loop_continuation {
                            v.extend(lc.clone());
                        }
                        v
                    };
                    let region = if d == 0 {
                        EventRegion::Inactive
                    } else {
                        EventRegion::Active
                    };
                    self.push_event(
                        delay_t,
                        RegionEvent {
                            region,
                            event: EventKind::ContinueAstBlock(
                                remaining,
                                fork_id,
                                self.current_this,
                                self.current_method,
                            ),
                        },
                    );
                    return Ok(false);
                }
                mivon_ast::Stmt::EventControl { events, stmt: body } => {
                    // Blocking event control di task/method UVM: daftarkan pending
                    // wake-up (dengan konteks method) lalu suspend. Event yang sudah
                    // lewat tidak dihitung. Signal yang tak ter-resolve (mis. vif
                    // tanpa clk di desain) → lanjut segera (tanpa block).
                    if events
                        .iter()
                        .any(|e| matches!(e, mivon_ast::SensitivityEvent::Wildcard))
                    {
                        if let Some(b) = body {
                            self.evaluate_ast_block_with_delay_fork(&[*b.clone()], fork_id)?;
                        }
                        if i + 1 < stmts.len() {
                            self.evaluate_ast_block_with_delay_fork(&stmts[i + 1..], fork_id)?;
                        }
                        return Ok(true);
                    }
                    let mut sigs: Vec<(SignalId, Option<ClockEdge>)> = Vec::new();
                    // LANG-27: guard `iff (cond)` pada event control di task/method.
                    let mut iff_ast: Option<mivon_ast::Expr> = None;
                    for event in events {
                        let inner = match event {
                            mivon_ast::SensitivityEvent::Iff { event, cond } => {
                                iff_ast = Some(cond.clone());
                                event.as_ref()
                            }
                            other => other,
                        };
                        match inner {
                            mivon_ast::SensitivityEvent::PosEdge(expr) => {
                                if let Some(id) = self.find_ast_signal_id(expr) {
                                    sigs.push((id, Some(ClockEdge::PosEdge(id))));
                                }
                            }
                            mivon_ast::SensitivityEvent::NegEdge(expr) => {
                                if let Some(id) = self.find_ast_signal_id(expr) {
                                    sigs.push((id, Some(ClockEdge::NegEdge(id))));
                                }
                            }
                            mivon_ast::SensitivityEvent::Level(expr) => {
                                if let Some(id) = self.find_ast_signal_id(expr) {
                                    sigs.push((id, None));
                                }
                            }
                            mivon_ast::SensitivityEvent::Wildcard => unreachable!("handled above"),
                            mivon_ast::SensitivityEvent::Iff { .. } => {}
                        }
                    }
                    if sigs.is_empty() {
                        return Ok(true);
                    }
                    let mut later: Vec<mivon_ast::Stmt> = Vec::new();
                    if let Some(b) = body {
                        later.push(*b.clone());
                    }
                    later.extend(stmts[i + 1..].iter().cloned());
                    let base_len = self.method_locals.len();
                    self.pending_ast_events.push(PendingAstEventControl {
                        sigs,
                        continuation: later,
                        this: self.current_this,
                        method: self.current_method,
                        locals: self.method_locals.clone(),
                        base_len,
                        iff: iff_ast,
                    });
                    return Ok(false);
                }
                mivon_ast::Stmt::Wait { cond, stmt: body } => {
                    let cond_val = self.evaluate_ast_expr(cond)?;
                    if cond_val.to_bool().unwrap_or(false) {
                        if let Some(b) = body {
                            self.evaluate_ast_block_with_delay_fork(&[*b.clone()], fork_id)?;
                        }
                        if i + 1 < stmts.len() {
                            self.evaluate_ast_block_with_delay_fork(&stmts[i + 1..], fork_id)?;
                        }
                    } else {
                        // LRM §9.4.3: `wait` MEMBLOKIR sampai cond benar —
                        // dulu "skip" (lanjut seolah selesai) membuat
                        // `forever collect_trans()` (wait palsu) berputar
                        // tanpa delay = HANG (bug_0029). Suspend: daftarkan
                        // pending AST wait dgn konteks method.
                        let mut later: Vec<mivon_ast::Stmt> = Vec::new();
                        if let Some(b) = body {
                            later.push(*b.clone());
                        }
                        later.extend(stmts[i + 1..].iter().cloned());
                        if let Some(lc) = &self.ast_loop_continuation {
                            later.extend(lc.iter().cloned());
                        }
                        let base_len = self.method_locals.len();
                        self.pending_ast_waits.push(PendingAstWait {
                            cond: cond.clone(),
                            continuation: later,
                            this: self.current_this,
                            method: self.current_method,
                            locals: self.method_locals.clone(),
                            base_len,
                        });
                        return Ok(false);
                    }
                }
                mivon_ast::Stmt::WaitFork => {
                    // LANG-29 (jalur AST task/method): sama dengan jalur IR —
                    // tunggu group fork milik proses ini, resume via
                    // check_wait_forks dengan konteks method yang disimpan.
                    let fids = self.active_fork_groups_for_current_process();
                    if fids.is_empty() {
                        if i + 1 < stmts.len() {
                            self.evaluate_ast_block_with_delay_fork(&stmts[i + 1..], fork_id)?;
                        }
                        return Ok(true);
                    }
                    let mut later: Vec<mivon_ast::Stmt> = if i + 1 < stmts.len() {
                        stmts[i + 1..].to_vec()
                    } else {
                        Vec::new()
                    };
                    if let Some(lc) = &self.ast_loop_continuation {
                        later.extend(lc.clone());
                    }
                    let base_len = self.method_locals.len();
                    self.pending_wait_forks.push(WaitForkState {
                        fids,
                        continuation: Vec::new(),
                        ast_continuation: later,
                        this: self.current_this,
                        method: self.current_method,
                        locals: self.method_locals.clone(),
                        base_len,
                        process_name: self.current_process_name.clone(),
                    });
                    return Ok(true);
                }
                mivon_ast::Stmt::SysCall {
                    name,
                    args,
                    line,
                    col,
                } => {
                    // F20: catat posisi syscall agar warning runtime punya lokasi.
                    self.set_cur_src_pos(*line, *col);
                    // For task context, delegate to SysCall handler
                    self.handle_ast_syscall(name.as_str(), args)?;
                }
                mivon_ast::Stmt::SysFinish => {
                    self.running = false;
                    return Ok(true);
                }
                mivon_ast::Stmt::Expr { expr } => {
                    // F18/F24: `get_next_item` blocking — driver UVM memakai pola
                    // `forever begin get_next_item(it); ...; item_done(); end`.
                    // Semantics UVM: blokir sampai item tersedia (grant).
                    // F24 upgrade: waiter-based (bukan polling 1ns) keyed by
                    // sequencer (label "get_next_item"), release oleh start_item.
                    // Saat resume, statement get_next_item dieksekusi ULANG →
                    // proceed path: pop + grant + tulis lvalue (sebelumnya
                    // lvalue `it` TIDAK pernah ditulis — item tak sampai driver).
                    if let mivon_ast::Expr::FuncCall {
                        name,
                        args,
                        line: _,
                        col: _,
                    } = expr
                    {
                        let nm = name.as_str();
                        if nm == "get_next_item" || nm == "try_next_item" {
                            if let Some(obj_id) = self.current_this {
                                let seqr = self.uvm_seqr_for(obj_id);
                                if seqr != 0 {
                                    if self.uvm_queue_empty(obj_id) {
                                        // F24 review: `try_next_item` NON-blocking
                                        // (semantik UVM) — kosong → tulis null (0),
                                        // tanpa suspend. Hanya get_next_item yang block.
                                        if nm == "try_next_item" {
                                            if let Some(lhs) = args.first() {
                                                self.write_ast_lvalue(
                                                    lhs,
                                                    LogicVec::from_u64(0, 64),
                                                )?;
                                            }
                                            continue;
                                        }
                                        let mut wait_stmts: Vec<mivon_ast::Stmt> =
                                            vec![mivon_ast::Stmt::Expr { expr: expr.clone() }];
                                        wait_stmts.extend(stmts[i + 1..].to_vec());
                                        if let Some(lc) = &self.ast_loop_continuation {
                                            wait_stmts.extend(lc.clone());
                                        }
                                        self.uvm_seq_try_wait(
                                            seqr,
                                            "get_next_item".to_string(),
                                            wait_stmts,
                                            fork_id,
                                            self.current_this,
                                            self.current_method,
                                        )?;
                                        return Ok(false);
                                    }
                                    // Proceed: pop item + grant + tulis lvalue.
                                    if let Some(item) = self.uvm_seq_pop(seqr) {
                                        if let Some(lhs) = args.first() {
                                            self.write_ast_lvalue(
                                                lhs,
                                                LogicVec::from_u64(item as u64, 64),
                                            )?;
                                        }
                                    }
                                    continue;
                                }
                            }
                        }
                        // F24: `finish_item(it)` FuncCall di body sequence
                        // (pola `start_item(it); finish_item(it);` — tanpa obj).
                        // Block sampai driver item_done utk item tsb (waiter
                        // label "finish_item:{item}"). Saat resume, statement
                        // dieksekusi ulang → done → dikonsumsi.
                        if nm == "finish_item" {
                            if let Some(obj_id) = self.current_this {
                                let cls = self
                                    .state
                                    .get_object(obj_id)
                                    .map(|o| o.class_name)
                                    .unwrap_or_default();
                                if self.is_uvm_sequence_hierarchy(cls.as_str()) {
                                    let seqr = self
                                        .state
                                        .get_object(obj_id)
                                        .and_then(|o| o.fields.get(&Symbol::intern("__sequencer")))
                                        .map(|v| v.to_u64() as ObjId)
                                        .unwrap_or(0);
                                    let item_id = args
                                        .first()
                                        .map(|a| self.evaluate_ast_expr(a))
                                        .transpose()?
                                        .map(|v| v.to_u64() as ObjId)
                                        .unwrap_or(0);
                                    if seqr != 0 && self.uvm_seq_finish_blocks(seqr, item_id) {
                                        let mut wait_stmts: Vec<mivon_ast::Stmt> =
                                            vec![mivon_ast::Stmt::Expr { expr: expr.clone() }];
                                        wait_stmts.extend(stmts[i + 1..].to_vec());
                                        if let Some(lc) = &self.ast_loop_continuation {
                                            wait_stmts.extend(lc.clone());
                                        }
                                        let label = format!("finish_item:{}", item_id);
                                        self.uvm_seq_try_wait(
                                            seqr,
                                            label,
                                            wait_stmts,
                                            fork_id,
                                            self.current_this,
                                            self.current_method,
                                        )?;
                                        return Ok(false);
                                    }
                                    // Item selesai → statement dikonsumsi.
                                    continue;
                                }
                            }
                        }
                        // VERIF-06: `uvm_config_db::wait_modified(inst, field)`
                        // BLOCKING — menunggu `set` berikutnya utk key tsb.
                        // Waiter keyed by (inst, field) di
                        // `uvm_config_db_waiters`; release oleh set (ast.rs/
                        // expr.rs → config_db_release_waiters →
                        // ContinueAstBlock t+1). Saat resume, statement
                        // wait_modified DIULANG → kali ini key sudah ada →
                        // kondisi terpenuhi → dikonsumsi.
                        if nm == "uvm_config_db::wait_modified" {
                            let arg_vals: Vec<LogicVec> = args
                                .iter()
                                .map(|a| self.evaluate_ast_expr(a))
                                .collect::<Result<_, _>>()?;
                            let inst_name = if arg_vals.len() > 1 {
                                logicvec_to_string(&arg_vals[1])
                            } else {
                                String::new()
                            };
                            let field_name = if arg_vals.len() > 2 {
                                logicvec_to_string(&arg_vals[2])
                            } else {
                                String::new()
                            };
                            // Sudah ada nilai → kondisi terpenuhi seketika.
                            if self.config_db_exists(&inst_name, &field_name, "") {
                                continue;
                            }
                            let mut wait_stmts: Vec<mivon_ast::Stmt> =
                                vec![mivon_ast::Stmt::Expr { expr: expr.clone() }];
                            wait_stmts.extend(stmts[i + 1..].to_vec());
                            if let Some(lc) = &self.ast_loop_continuation {
                                wait_stmts.extend(lc.clone());
                            }
                            let key = (inst_name, field_name);
                            self.uvm_config_db_waiters.entry(key).or_default().push(
                                crate::simulator::types::UvmSyncWaiter {
                                    continuation: wait_stmts,
                                    fork_id,
                                    this: self.current_this,
                                    method: self.current_method,
                                    wait_label: "wait_modified".to_string(),
                                },
                            );
                            return Ok(false);
                        }
                    }
                    // F21/F23: blocking wait uvm_event/uvm_barrier (`wait_*`)
                    // + blocking put/get/peek uvm_tlm_fifo. Eval obj SEKALI
                    // (sebelumnya arm fifo dan arm wait_* mengevaluasi obj
                    // dua kali utk MethodCall yang cocok). MethodCall lain
                    // (write, start, dll) tidak tersentuh — jalur normal.
                    if let mivon_ast::Expr::MethodCall {
                        obj,
                        method,
                        args,
                        with_clause: _,
                    } = expr
                    {
                        let m = method.as_str();
                        let is_wait = m == "wait_trigger"
                            || m == "wait_on"
                            || m == "wait_for"
                            || m == "wait_for_count";
                        let is_fifo_op = m == "put" || m == "get" || m == "peek";
                        let is_seq_get = m == "get_next_item" || m == "try_next_item";
                        let is_finish = m == "finish_item";
                        if is_wait || is_fifo_op || is_seq_get || is_finish {
                            let obj_val = self.evaluate_ast_expr(obj)?;
                            let eid = obj_val.to_u64() as ObjId;
                            let is_fifo = self
                                .state
                                .get_object(eid)
                                .map(|o| self.is_uvm_tlm_fifo_hierarchy(o.class_name.as_str()))
                                .unwrap_or(false);
                            // ── F23: uvm_tlm_fifo ──
                            // `fifo.get(item);` / `fifo.put(item);` — hanya utk
                            // objek hierarchy fifo (class biasa dgn method
                            // get/put tetap via execute_method). `get`/`peek`
                            // menulis item ke lvalue arg setelah pop.
                            if is_fifo && is_fifo_op {
                                let mut remaining: Vec<mivon_ast::Stmt> = stmts[i + 1..].to_vec();
                                if let Some(lc) = &self.ast_loop_continuation {
                                    remaining.extend(lc.clone());
                                }
                                // Statement get/put ini PREPEND ke continuation
                                // — saat resume dieksekusi ULANG (proceed path:
                                // pop + tulis lvalue utk get; push utk put).
                                // Tanpa ini get yang suspend tak pernah
                                // pop/tulis lvalue (item diambil get berikutnya).
                                let mut wait_stmts: Vec<mivon_ast::Stmt> =
                                    vec![mivon_ast::Stmt::Expr { expr: expr.clone() }];
                                wait_stmts.extend(remaining);
                                let blocked = self.uvm_try_fifo_wait(
                                    eid,
                                    m,
                                    wait_stmts,
                                    fork_id,
                                    self.current_this,
                                    self.current_method,
                                )?;
                                if blocked {
                                    return Ok(false);
                                }
                                match m {
                                    "get" | "peek" => {
                                        let item_id = if m == "get" {
                                            let got = self
                                                .uvm_tlm_fifo_data
                                                .get_mut(&eid)
                                                .and_then(|fd| fd.queue.pop_front());
                                            self.uvm_fifo_release_waiters(eid, false)?;
                                            got
                                        } else {
                                            self.uvm_tlm_fifo_data
                                                .get(&eid)
                                                .and_then(|fd| fd.queue.front().copied())
                                        };
                                        if let Some(it) = item_id {
                                            if let Some(lhs) = args.first() {
                                                self.write_ast_lvalue(
                                                    lhs,
                                                    LogicVec::from_u64(it as u64, 64),
                                                )?;
                                            }
                                        }
                                    }
                                    "put" => {
                                        if let Some(item_arg) = args.first() {
                                            let item = self.evaluate_ast_expr(item_arg)?;
                                            let item_id = item.to_u64() as ObjId;
                                            if let Some(fd) = self.uvm_tlm_fifo_data.get_mut(&eid) {
                                                if fd.queue.len() < fd.capacity {
                                                    fd.queue.push_back(item_id);
                                                }
                                            }
                                            self.uvm_fifo_release_waiters(eid, true)?;
                                        }
                                    }
                                    _ => {}
                                }
                                // Statement wait dikonsumsi (tidak diulang).
                                continue;
                            }
                            // ── LANG-24: mailbox bounded ──
                            // `m.get(x)` / `m.put(x)` pada objek __mailbox.
                            // Bounded mode: put block bila penuh, get block bila
                            // kosong (waiter label "put"/"get", release oleh
                            // get/put yang membebaskan). proceed path: pop/push
                            // + tulis lvalue arg utk get.
                            let is_mailbox = self
                                .state
                                .get_object(eid)
                                .map(|o| o.class_name == "__mailbox")
                                .unwrap_or(false);
                            if is_mailbox && is_fifo_op {
                                let mut remaining: Vec<mivon_ast::Stmt> = stmts[i + 1..].to_vec();
                                if let Some(lc) = &self.ast_loop_continuation {
                                    remaining.extend(lc.clone());
                                }
                                let mut wait_stmts: Vec<mivon_ast::Stmt> =
                                    vec![mivon_ast::Stmt::Expr { expr: expr.clone() }];
                                wait_stmts.extend(remaining);
                                let blocked = self.uvm_try_mailbox_wait(
                                    eid,
                                    m,
                                    wait_stmts,
                                    fork_id,
                                    self.current_this,
                                    self.current_method,
                                )?;
                                if blocked {
                                    return Ok(false);
                                }
                                match m {
                                    "get" => {
                                        let got = self
                                            .mailbox_queues
                                            .get_mut(&eid)
                                            .and_then(|q| q.pop_front());
                                        self.uvm_mailbox_release_waiters(eid, true)?;
                                        if let (Some(val), Some(lhs)) = (got, args.first()) {
                                            self.write_ast_lvalue(lhs, val)?;
                                        }
                                    }
                                    "put" => {
                                        if let Some(item_arg) = args.first() {
                                            let item = self.evaluate_ast_expr(item_arg)?;
                                            self.mailbox_queues
                                                .entry(eid)
                                                .or_default()
                                                .push_back(item);
                                            self.uvm_mailbox_release_waiters(eid, false)?;
                                        }
                                    }
                                    _ => {}
                                }
                                continue;
                            }
                            // ── F24: sequence/sequencer/driver handshake ──
                            // `drv.get_next_item(req)` / `port.get_next_item(req)`
                            // pada obj driver/sequencer/seq_item_port — block
                            // bila queue sequencer kosong (waiter label
                            // "get_next_item", release oleh start_item); proceed:
                            // pop + grant + tulis item ke lvalue arg. Dan
                            // `seq.finish_item(it)` pada obj sequence — block
                            // sampai driver item_done (waiter label
                            // "finish_item:{item}", release oleh item_done).
                            let eid_class = self
                                .state
                                .get_object(eid)
                                .map(|o| o.class_name)
                                .unwrap_or_default();
                            if is_seq_get && self.uvm_seqr_for(eid) != 0 {
                                let seqr = self.uvm_seqr_for(eid);
                                let queue_empty = self
                                    .uvm_sequencer_data
                                    .get(&seqr)
                                    .map(|sd| sd.item_queue.is_empty())
                                    .unwrap_or(true);
                                if queue_empty {
                                    // F24 review: `try_next_item` NON-blocking
                                    // (semantik UVM) — kosong → tulis null (0),
                                    // tanpa suspend. Hanya get_next_item yang block.
                                    if m == "try_next_item" {
                                        if let Some(lhs) = args.first() {
                                            self.write_ast_lvalue(lhs, LogicVec::from_u64(0, 64))?;
                                        }
                                        continue;
                                    }
                                    let mut wait_stmts: Vec<mivon_ast::Stmt> =
                                        vec![mivon_ast::Stmt::Expr { expr: expr.clone() }];
                                    wait_stmts.extend(stmts[i + 1..].to_vec());
                                    if let Some(lc) = &self.ast_loop_continuation {
                                        wait_stmts.extend(lc.clone());
                                    }
                                    self.uvm_seq_try_wait(
                                        seqr,
                                        "get_next_item".to_string(),
                                        wait_stmts,
                                        fork_id,
                                        self.current_this,
                                        self.current_method,
                                    )?;
                                    return Ok(false);
                                }
                                if let Some(item) = self.uvm_seq_pop(seqr) {
                                    if let Some(lhs) = args.first() {
                                        self.write_ast_lvalue(
                                            lhs,
                                            LogicVec::from_u64(item as u64, 64),
                                        )?;
                                    }
                                }
                                continue;
                            }
                            if is_finish && self.is_uvm_sequence_hierarchy(eid_class.as_str()) {
                                let seqr = self
                                    .state
                                    .get_object(eid)
                                    .and_then(|o| o.fields.get(&Symbol::intern("__sequencer")))
                                    .map(|v| v.to_u64() as ObjId)
                                    .unwrap_or(0);
                                let item_id = args
                                    .first()
                                    .map(|a| self.evaluate_ast_expr(a))
                                    .transpose()?
                                    .map(|v| v.to_u64() as ObjId)
                                    .unwrap_or(0);
                                if seqr != 0 && self.uvm_seq_finish_blocks(seqr, item_id) {
                                    let mut wait_stmts: Vec<mivon_ast::Stmt> =
                                        vec![mivon_ast::Stmt::Expr { expr: expr.clone() }];
                                    wait_stmts.extend(stmts[i + 1..].to_vec());
                                    if let Some(lc) = &self.ast_loop_continuation {
                                        wait_stmts.extend(lc.clone());
                                    }
                                    let label = format!("finish_item:{}", item_id);
                                    self.uvm_seq_try_wait(
                                        seqr,
                                        label,
                                        wait_stmts,
                                        fork_id,
                                        self.current_this,
                                        self.current_method,
                                    )?;
                                    return Ok(false);
                                }
                                // Item sudah done → statement dikonsumsi.
                                continue;
                            }
                            // ── F21: uvm_event/uvm_barrier ──
                            // Semantics UVM: blokir sampai event di-trigger /
                            // barrier penuh. uvm_try_wait register waiter +
                            // suspend (side effect count wait_for SEKALI —
                            // statement wait TIDAK diulang). Resume via
                            // uvm_release_waiters → ContinueAstBlock.
                            if is_wait {
                                let arg_vals: Vec<LogicVec> = args
                                    .iter()
                                    .map(|a| self.evaluate_ast_expr(a))
                                    .collect::<Result<_, _>>()?;
                                let mut remaining: Vec<mivon_ast::Stmt> = stmts[i + 1..].to_vec();
                                if let Some(lc) = &self.ast_loop_continuation {
                                    remaining.extend(lc.clone());
                                }
                                let blocked = self.uvm_try_wait(
                                    eid,
                                    m,
                                    &arg_vals,
                                    remaining,
                                    fork_id,
                                    self.current_this,
                                    self.current_method,
                                )?;
                                if blocked {
                                    return Ok(false);
                                }
                                // Kondisi sudah terpenuhi — statement wait
                                // dikonsumsi, lanjut statement berikut.
                                continue;
                            }
                        }
                    }
                    self.evaluate_ast_expr(expr)?;
                }
                mivon_ast::Stmt::Break => {
                    self.control_flow = Some(FlowControl::Break);
                    return Ok(true);
                }
                mivon_ast::Stmt::Continue => {
                    self.control_flow = Some(FlowControl::Continue);
                    return Ok(true);
                }
                mivon_ast::Stmt::Return(Some(expr)) => {
                    // F35: `return expr` menulis nilai ke slot current_method
                    // (`__func_ret` utk module function, nama method utk task)
                    // lalu menandai ast_return_pending agar SELURUH blok
                    // berhenti (bukan cuma blok if — bug: statement setelah
                    // return tetap jalan → rekursi tak berujung). Sebelumnya
                    // no-op: ANSI `return n` di body function tak pernah
                    // menulis `__func_ret` → helper baca slot 0 → return 0.
                    let val = self.evaluate_ast_expr(expr)?;
                    if let Some(ref method) = self.current_method {
                        self.set_local(method.as_str(), val);
                    }
                    self.ast_return_pending = true;
                    return Ok(true);
                }
                mivon_ast::Stmt::Return(None) => {
                    self.ast_return_pending = true;
                    return Ok(true);
                }
                mivon_ast::Stmt::Null => {}
                mivon_ast::Stmt::Force { lhs, rhs } => {
                    let val = self.evaluate_ast_expr(rhs)?;
                    self.write_ast_lvalue(lhs, val)?;
                }
                mivon_ast::Stmt::Release { expr: _ } => {
                    // Release variable — just a no-op in AST context
                }
                mivon_ast::Stmt::EventTrigger { name } => {
                    // Find signal by name and toggle it
                    if let Some(id) = self.find_signal(name.as_str()) {
                        let val = self.state.read_signal(id);
                        let toggled = if val.to_bool().unwrap_or(false) {
                            LogicVec::from_u64(0, val.width.max(1))
                        } else {
                            LogicVec::from_u64(1, val.width.max(1))
                        };
                        self.state.write_signal(id, toggled);
                    }
                }
                mivon_ast::Stmt::Disable { name } => {
                    // LANG-30: `disable fork` (jalur AST task/method) —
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
                        return Ok(true);
                    } else if self.mark_disable_label(*name) {
                        return Ok(true);
                    }
                }
                mivon_ast::Stmt::Fork {
                    processes,
                    join_type,
                    label,
                } => {
                    let mut remaining: Vec<mivon_ast::Stmt> = if i + 1 < stmts.len() {
                        stmts[i + 1..].to_vec()
                    } else {
                        Vec::new()
                    };
                    // F21 review: fork di dalam loop AST (forever/while) harus
                    // mengulang saat join selesai — pola sama dengan Delay dan
                    // wait_* blocking (append ast_loop_continuation).
                    if let Some(lc) = &self.ast_loop_continuation {
                        remaining.extend(lc.clone());
                    }
                    let count = processes.len();
                    // F21: fork AST (task/method UVM) kini memakai ForkGroup yang
                    // benar — continuation AST disimpan di `ast_fork_cont`
                    // (ForkGroup.continuation hanya Vec<IrStmt>) dan dieksekusi
                    // di fork_finish saat SEMUA branch selesai. Branch yang
                    // suspend (delay/wait_*) di-resume via
                    // ContinueAstBlock(fork_id) → event.rs fork_decrement.
                    // Sebelumnya remaining dieksekusi LANGSUNG (join selalu
                    // dilewati — salah bila branch menunggu trigger/barrier).
                    let reclaimable = !matches!(join_type, mivon_ast::JoinType::JoinAny);
                    // F47: `fork : <label>` — daftarkan label agar `disable <label>`
                    // men-terminate seluruh fork group (lihat `disable_fork_by_label`).
                    if let Some(name) = label {
                        self.known_named_labels.insert(*name);
                    }
                    let fid = self.alloc_fork_group(count, Vec::new(), reclaimable, *label);
                    match join_type {
                        mivon_ast::JoinType::Join => {
                            self.ast_fork_cont.insert(fid, remaining);
                            for p in processes {
                                self.fork_branch_begin(fid);
                                let all_consumed = self.evaluate_ast_block_with_delay_fork(
                                    std::slice::from_ref(p),
                                    Some(fid),
                                )?;
                                self.fork_branch_end(fid, all_consumed)?;
                            }
                        }
                        mivon_ast::JoinType::JoinAny => {
                            self.fork_groups[fid].remaining = 1;
                            self.ast_fork_cont.insert(fid, remaining);
                            let mut any_immediate = false;
                            for p in processes {
                                self.fork_branch_begin(fid);
                                let all_consumed = self.evaluate_ast_block_with_delay_fork(
                                    std::slice::from_ref(p),
                                    Some(fid),
                                )?;
                                if all_consumed && !self.task_suspended {
                                    any_immediate = true;
                                }
                                self.fork_branch_end(fid, all_consumed)?;
                            }
                            if any_immediate {
                                self.fork_decrement(fid)?;
                            }
                        }
                        mivon_ast::JoinType::JoinNone => {
                            for p in processes {
                                self.fork_branch_begin(fid);
                                let all_consumed = self.evaluate_ast_block_with_delay_fork(
                                    std::slice::from_ref(p),
                                    Some(fid),
                                )?;
                                self.fork_branch_end(fid, all_consumed)?;
                            }
                            self.fork_groups[fid].fired = true;
                            if !remaining.is_empty() {
                                self.evaluate_ast_block_with_delay_fork(&remaining, None)?;
                            }
                            self.fork_finish(fid)?;
                        }
                    }
                    return Ok(true);
                }
                mivon_ast::Stmt::Assert {
                    cond,
                    pass_stmt,
                    fail_stmt,
                    ..
                } => {
                    let ok = self.evaluate_ast_expr(cond)?.to_bool().unwrap_or(false);
                    if ok {
                        if let Some(ps) = pass_stmt {
                            self.evaluate_ast_block_with_delay_fork(&[*ps.clone()], fork_id)?;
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
                        if let Some(fs) = fail_stmt {
                            self.evaluate_ast_block_with_delay_fork(&[*fs.clone()], fork_id)?;
                        }
                    }
                }
                mivon_ast::Stmt::Assume {
                    cond,
                    pass_stmt,
                    fail_stmt,
                    ..
                } => {
                    let ok = self.evaluate_ast_expr(cond)?.to_bool().unwrap_or(false);
                    if ok {
                        if let Some(ps) = pass_stmt {
                            self.evaluate_ast_block_with_delay_fork(&[*ps.clone()], fork_id)?;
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
                        if let Some(fs) = fail_stmt {
                            self.evaluate_ast_block_with_delay_fork(&[*fs.clone()], fork_id)?;
                        }
                    }
                }
                mivon_ast::Stmt::Cover {
                    cond, pass_stmt, ..
                } => {
                    let ok = self.evaluate_ast_expr(cond)?.to_bool().unwrap_or(false);
                    if ok {
                        if let Some(ps) = pass_stmt {
                            self.evaluate_ast_block_with_delay_fork(&[*ps.clone()], fork_id)?;
                        }
                    }
                }
                _ => {
                    // Unhandled statement types in task method context
                }
            }
            // Statement ini memanggil task yang suspend? → blok belum selesai.
            if self.method_suspend_count != suspend_before {
                return Ok(false);
            }
        }
        Ok(true)
    }

}
