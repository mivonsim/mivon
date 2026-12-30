use super::*;

impl SimulationEngine {
    pub(crate) fn mark_disable_label(&mut self, name: Symbol) -> bool {
        if std::env::var("DBG_DIS").is_ok() {
            eprintln!(
                "[DBG-DIS] mark '{}' active={:?} known={} cross={:?}",
                name.as_str(),
                self.active_named_labels
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>(),
                self.known_named_labels.contains(&name),
                self.disable_cross.map(|s| s.as_str().to_string())
            );
        }
        if self.active_named_labels.contains(&name) {
            self.disable_pending = Some(name);
            true
        } else if self.known_named_labels.contains(&name) {
            // Label dikenal design tapi TIDAK di stack proses ini — target
            // di branch/proses lain yang sedang suspend (atau belum masuk).
            self.disable_cross = Some(name);
            false
        } else {
            // Label bukan NamedBlock (dibuang parser / typo) — fallback
            // perilaku lama: bunuh sisa proses pemanggil.
            self.disable_pending = Some(name);
            true
        }
    }

    /// F47: konsumsi `disable_cross` bila target cocok dengan label blok
    /// yang baru dievaluasi (target belum sempat masuk saat disable).
    pub(crate) fn consume_disable_cross_for(&mut self, name: Symbol) -> bool {
        if self.disable_cross == Some(name) {
            self.disable_cross = None;
            true
        } else {
            false
        }
    }

    /// F26: mulai eksekusi branch fork — aktifkan fork id utk task body
    /// (execute_method_body memakainya supaya continuation resume decrement
    /// fork yang benar) + reset flag suspend task utk branch ini.
    pub(crate) fn fork_branch_begin(&mut self, fid: usize) {
        self.active_fork_id = Some(fid);
        self.task_suspended = false;
    }

    /// F26: selesai eksekusi branch fork — decrement HANYA bila branch selesai
    /// langsung (all_consumed) DAN tidak men-suspend task method. Branch yang
    /// men-suspend task (task_suspended) di-decrement oleh resume
    /// (ContinueAstBlock dgn fork_id → event.rs fork_decrement) — tanpa ini,
    /// `fork drv.run(); ...; join` di module initial selesai premature
    /// (F24 limitation: HANDSHAKE tercetak sebelum driver selesai).
    pub(crate) fn fork_branch_end(
        &mut self,
        fid: usize,
        all_consumed: bool,
    ) -> Result<(), SimError> {
        self.active_fork_id = None;
        if std::env::var("DBG_UVM").is_ok() {
            eprintln!(
                "[DBG-F26] branch_end fid={} consumed={} suspended={}",
                fid, all_consumed, self.task_suspended
            );
        }
        if self.task_suspended {
            self.task_suspended = false;
            Ok(())
        } else if all_consumed {
            self.fork_decrement(fid)
        } else {
            Ok(())
        }
    }

    pub(crate) fn evaluate_block_with_delay(&mut self, stmts: &[IrStmt]) -> Result<bool, SimError> {
        self.evaluate_block_with_delay_fork(stmts, None)
    }

    /// Eksekusi `f` dengan `loop_continuation` sementara = tail + old_cont.
    /// F31 fix: saat inner block/if/case mengandung delay/event dan suspend,
    /// continuation yang dibuat delay handler (`later = body + sisa + loop_cont`)
    /// otomatis menyertakan statement SETELAH konstruksi ini (tail) — tanpa
    /// ini statement setelah `begin #1; end $display` hilang (sim hang).
    /// Setelah `f` selesai, loop_continuation di-restore (tanpa efek samping
    /// bila inner tidak suspend).
    pub(crate) fn with_tail_continuation(
        &mut self,
        tail: &[IrStmt],
        f: impl FnOnce(&mut Self) -> Result<bool, SimError>,
    ) -> Result<bool, SimError> {
        let old_loop_cont = self.loop_continuation.clone();
        let mut lc = tail.to_vec();
        if let Some(cont) = &old_loop_cont {
            lc.extend(cont.clone());
        }
        self.loop_continuation = Some(lc);
        let r = f(self);
        self.loop_continuation = old_loop_cont;
        r
    }

    /// LRM §10.6.2: setelah `release`/`deassign`, wire kembali ke NILAI
    /// DRIVER SAAT INI. Driver bisa berubah selama forced (write ditahan
    /// `forced_signals`), jadi snapshot pra-force basi — jalankan ulang
    /// proses kombinasional yang menulis sinyal (idempoten bila tak ada
    /// perubahan). Tanpa ini release mengembalikan nilai basi (probe:
    /// d=1 saat forced, release → 0 padahal driver 1; iverilog: 1).
    pub(crate) fn redrive_after_release(&mut self, id: SignalId) -> Result<(), SimError> {
        let bodies: Vec<Vec<IrStmt>> = self
            .design
            .top
            .processes
            .iter()
            .filter_map(|p| match p {
                mivon_ir::Process::Combinational { body, .. }
                | mivon_ir::Process::CombReactive { body, .. } => {
                    if crate::scheduler::cdc::collect_writes_from_stmts(body).contains(&id) {
                        Some(body.clone())
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .collect();
        // Atribusi netral: tulis driver jangan dicatat sbg race dgn proses
        // testbench yang memanggil release.
        let saved_pid = self.current_process_id;
        self.current_process_id = None;
        for body in &bodies {
            self.evaluate_block_with_delay_fork(body, None)?;
        }
        self.current_process_id = saved_pid;
        Ok(())
    }

}
